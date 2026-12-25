#include "bp_win_internal.h"
#include <d3dcompiler.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char bp_transition_hlsl[] =
    "cbuffer C : register(b0) { float progress; float kind; float pad0; float pad1; };"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };"
    "VOut vs(uint id : SV_VertexID) { float2 p = float2(id == 1 ? 3 : -1, id == 2 ? 3 : -1);"
    " VOut o; o.pos = float4(p,0,1); o.uv = float2(p.x*.5+.5,.5-p.y*.5); return o; }"
    "Texture2D old_tex : register(t0); SamplerState samp : register(s0);"
    "float4 fs(VOut i) : SV_Target0 { float2 uv=i.uv; float p=clamp(progress,0,1);"
    " float edge=kind<.5?p:kind<1.5?uv.y:frac((uv.x+uv.y)*8);"
    " if(p<edge) discard; float4 old=old_tex.Sample(samp,uv); return old; }";

static BpWinTransitionState g_transition_config = { BP_TRANSITION_DEW, 350u, 200u, 0, 0 };
static SRWLOCK g_transition_lock;

static BpErr bp_transition_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    return hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ? BP_ERR_DEVICE_LOST : BP_ERR_IO;
}

static void bp_transition_release(BpWinDisplay *d) {
    d->transition_capture = false;
    if (d->transition_snapshot) ID3D11Texture2D_Release(d->transition_snapshot);
    d->transition_snapshot = NULL;
}

void bp_win_transition_defaults(BpWinDaemon *daemon) {
    if (!daemon) return;
    AcquireSRWLockShared(&g_transition_lock);
    daemon->transition.kind = g_transition_config.kind;
    daemon->transition.duration_ms = g_transition_config.duration_ms;
    daemon->transition.flywheel_ms = g_transition_config.flywheel_ms;
    ReleaseSRWLockShared(&g_transition_lock);
}

void bp_win_transition_begin(BpWinDaemon *daemon) {
    if (!daemon || daemon->mode == BP_MODE_IDLE || daemon->transition.kind == BP_TRANSITION_NONE ||
        !daemon->transition.duration_ms || bp_host_prefers_reduced_motion()) return;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        bp_transition_release(d);
        if (d->paused || !d->rtv) continue;
        ID3D11Texture2D *texture = NULL; ID3D11Texture2D *snapshot = NULL;
        HRESULT hr = S_OK;
        ID3D11RenderTargetView_GetResource(d->rtv, (ID3D11Resource **)&texture);
        D3D11_TEXTURE2D_DESC desc;
        if (!texture) hr = E_POINTER;
        if (SUCCEEDED(hr)) ID3D11Texture2D_GetDesc(texture, &desc);
        if (SUCCEEDED(hr)) {
            desc.Usage = D3D11_USAGE_DEFAULT; desc.BindFlags = 0; desc.CPUAccessFlags = 0;
            desc.MiscFlags = 0;
            hr = ID3D11Device_CreateTexture2D(d->device, &desc, NULL, &snapshot);
        }
        if (texture) { ID3D11DeviceContext_CopyResource(d->context, (ID3D11Resource *)snapshot, (ID3D11Resource *)texture); ID3D11Texture2D_Release(texture); }
        if (FAILED(hr)) { if (snapshot) ID3D11Texture2D_Release(snapshot); continue; }
        d->transition_snapshot = snapshot;
        d->transition_capture = true;
        d->transition_kind = daemon->transition.kind;
        d->transition_progress = 0.0f;
    }
    daemon->transition.started_us = bp_win_now_us();
}

static struct BpTransitionGpu {
    ID3D11Device *device;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11SamplerState *sampler;
    ID3D11Buffer *cb;
    ID3D11Texture2D *snapshot;
    ID3D11ShaderResourceView *srv;
} g_transition_gpu;

BpErr bp_win_transition_draw(BpWinDisplay *d) {
    if (!d || !d->transition_snapshot || !d->rtv || !d->device || !d->context) return BP_OK;
    if (g_transition_gpu.device != d->device) {
        if (g_transition_gpu.device) {
            ID3D11VertexShader_Release(g_transition_gpu.vs); ID3D11PixelShader_Release(g_transition_gpu.fs);
            ID3D11SamplerState_Release(g_transition_gpu.sampler); ID3D11Buffer_Release(g_transition_gpu.cb);
            if (g_transition_gpu.srv) ID3D11ShaderResourceView_Release(g_transition_gpu.srv);
        }
        ZeroMemory(&g_transition_gpu, sizeof(g_transition_gpu));
        g_transition_gpu.device = d->device;
    }
    ID3DBlob *vb = NULL, *fb = NULL;
    HRESULT hr = S_OK;
    if (!g_transition_gpu.vs) {
        vb = bp_win_compile_blob(bp_transition_hlsl, sizeof(bp_transition_hlsl)-1u, "vs", "vs_5_0");
        fb = bp_win_compile_blob(bp_transition_hlsl, sizeof(bp_transition_hlsl)-1u, "fs", "ps_5_0");
        if (!vb || !fb) hr = E_FAIL;
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateVertexShader(d->device, vb->lpVtbl->GetBufferPointer(vb), vb->lpVtbl->GetBufferSize(vb), NULL, &g_transition_gpu.vs);
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(d->device, fb->lpVtbl->GetBufferPointer(fb), fb->lpVtbl->GetBufferSize(fb), NULL, &g_transition_gpu.fs);
        D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR, .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP,
            .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP };
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateSamplerState(d->device, &sd, &g_transition_gpu.sampler);
        D3D11_BUFFER_DESC bd = { 16, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0 };
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBuffer(d->device, &bd, NULL, &g_transition_gpu.cb);
    }
    if (g_transition_gpu.snapshot != d->transition_snapshot) {
        if (g_transition_gpu.srv) { ID3D11ShaderResourceView_Release(g_transition_gpu.srv); g_transition_gpu.srv = NULL; }
        hr = ID3D11Device_CreateShaderResourceView(d->device, (ID3D11Resource *)d->transition_snapshot, NULL, &g_transition_gpu.srv);
        if (SUCCEEDED(hr)) g_transition_gpu.snapshot = d->transition_snapshot;
    }
    ID3D11VertexShader *vs = g_transition_gpu.vs; ID3D11PixelShader *fs = g_transition_gpu.fs;
    ID3D11ShaderResourceView *srv = g_transition_gpu.srv; ID3D11SamplerState *sampler = g_transition_gpu.sampler;
    ID3D11Buffer *cb = g_transition_gpu.cb;
    BpErr err = bp_transition_hr(hr);
    if (err == BP_OK) {
        float values[4] = { d->transition_progress, (float)d->transition_kind, 0, 0 };
        D3D11_MAPPED_SUBRESOURCE m;
        if (FAILED(ID3D11DeviceContext_Map(d->context, (ID3D11Resource *)cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &m))) err = BP_ERR_IO;
        else {
            memcpy(m.pData, values, sizeof(values)); ID3D11DeviceContext_Unmap(d->context, (ID3D11Resource *)cb, 0);
            D3D11_VIEWPORT vp = {0,0,(float)d->width,(float)d->height,0,1};
            ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &d->rtv, NULL);
            ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
            ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
            ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ID3D11DeviceContext_VSSetShader(d->context, vs, NULL, 0);
            ID3D11DeviceContext_PSSetShader(d->context, fs, NULL, 0);
            ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &cb);
            ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &cb);
            ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &srv);
            ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &sampler);
            ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
            ID3D11DeviceContext_Draw(d->context, 3, 0);
        }
    }
    if (vb) ID3D10Blob_Release(vb); if (fb) ID3D10Blob_Release(fb);
    return err;
}

BpErr bp_host_daemon_set_transition(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    if (kind > BP_TRANSITION_BAYER) return BP_ERR_INVALID_ARG;
    AcquireSRWLockExclusive(&g_transition_lock);
    g_transition_config.kind = bp_host_prefers_reduced_motion() ? BP_TRANSITION_NONE : kind;
    g_transition_config.duration_ms = duration_ms > 350u ? 350u : duration_ms;
    g_transition_config.flywheel_ms = pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms;
    ReleaseSRWLockExclusive(&g_transition_lock);
    return BP_OK;
}

bool bp_win_transition_ready(BpWinDaemon *daemon) {
    if (!daemon || !daemon->transition.started_us) return true;
    uint32_t elapsed = (uint32_t)((bp_win_now_us() - daemon->transition.started_us) / 1000u);
    if (elapsed < daemon->transition.duration_ms) return false;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        if (!d->transition_snapshot) continue;
        d->transition_progress = (float)(elapsed - daemon->transition.duration_ms) /
            (float)(daemon->transition.flywheel_ms ? daemon->transition.flywheel_ms : 1u);
        if (d->transition_progress >= 1.0f) bp_transition_release(d);
    }
    if (elapsed >= daemon->transition.duration_ms + daemon->transition.flywheel_ms) {
        daemon->transition.started_us = 0;
        return true;
    }
    return false;
}
