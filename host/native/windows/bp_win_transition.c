#include "bp_win_private.h"
#include <d3dcompiler.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

const char bp_transition_hlsl[] =
    "cbuffer C : register(b0) { float progress; float kind; float width; float height; };"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };"
    "VOut vs(uint id : SV_VertexID) { float2 p = float2(id == 1 ? 3 : -1, id == 2 ? 3 : -1);"
    " VOut o; o.pos = float4(p,0,1); o.uv = float2(p.x*.5+.5,.5-p.y*.5); return o; }"
    "static const uint BP_BAYER8[64] = {0,48,12,60,3,51,15,63,32,16,44,28,35,19,47,31,"
    "8,56,4,52,11,59,7,55,40,24,36,20,43,27,39,23,2,50,14,62,1,49,13,61,34,18,46,30,"
    "33,17,45,29,10,58,6,54,9,57,5,53,42,26,38,22,41,25,37,21};"
    "Texture2D old_tex : register(t0); SamplerState samp : register(s0);"
    "float4 fs(VOut i) : SV_Target0 { float p = saturate(progress); if (p >= 1.0) discard;"
    " float4 old = old_tex.Sample(samp, i.uv); if (p <= 0.0) return old; uint k = (uint)(kind + 0.5);"
    " float thr = 0.0; if (k == 2u) { thr = i.uv.x; } else if (k == 3u) {"
    "  uint x = ((uint)i.pos.x) & 7u; uint y = ((uint)i.pos.y) & 7u; thr = ((float)BP_BAYER8[y * 8u + x] + 0.5) / 64.0;"
    " } else { thr = frac(sin(dot(floor(i.pos.xy / 3.0), float2(12.9898, 78.233))) * 43758.5453); }"
    " if (p >= thr) discard; return old; }";

static BpWinTransitionState g_transition_config = { BP_TRANSITION_DEW, 350u, 200u, 0, 0 };
static SRWLOCK g_transition_lock;

static struct BpTransitionGpu {
    ID3D11Device *device;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11SamplerState *sampler;
    ID3D11Buffer *cb;
    ID3D11Texture2D *snapshot;
    ID3D11ShaderResourceView *srv;
} g_transition_gpu;

static BpErr bp_transition_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ||
        hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR) return BP_ERR_DEVICE_LOST;
    return hr == E_OUTOFMEMORY ? BP_ERR_INTERNAL : BP_ERR_IO;
}

void bp_win_transition_shutdown(void) {
    if (g_transition_gpu.vs) ID3D11VertexShader_Release(g_transition_gpu.vs);
    if (g_transition_gpu.fs) ID3D11PixelShader_Release(g_transition_gpu.fs);
    if (g_transition_gpu.sampler) ID3D11SamplerState_Release(g_transition_gpu.sampler);
    if (g_transition_gpu.cb) ID3D11Buffer_Release(g_transition_gpu.cb);
    if (g_transition_gpu.srv) ID3D11ShaderResourceView_Release(g_transition_gpu.srv);
    ZeroMemory(&g_transition_gpu, sizeof(g_transition_gpu));
}

static void bp_transition_release(BpWinDisplay *d) {
    d->transition_capture = false;
    if (d->transition_snapshot && g_transition_gpu.snapshot == d->transition_snapshot) {
        if (g_transition_gpu.srv) ID3D11ShaderResourceView_Release(g_transition_gpu.srv);
        g_transition_gpu.srv = NULL;
        g_transition_gpu.snapshot = NULL;
    }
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

// Capture into the candidate only. A failed stage must not mutate a
// transition that is still running on the live display.
BpErr bp_win_transition_capture(BpWinDisplay *d, const BpWinDisplay *old, uint32_t kind) {
    if (!d || !old || !d->device || !d->context) return BP_ERR_INVALID_ARG;
    bp_transition_release(d);
    if (old->dib && (!old->dib_bits || !old->width || !old->height)) return BP_OK;
    D3D11_TEXTURE2D_DESC desc = { old->width, old->height, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { old->dib_bits, old->width * 4u, 0 };
    ID3D11Resource *back = NULL;
    if (!old->dib) {
        if (!old->rtv || (!old->scene && !old->shader)) return BP_OK;
        if (old->device != d->device) {
            fprintf(stderr, "rastra: skipping transition capture across device generations\n");
            return BP_OK;
        }
        // After a flip the writable buffer may still be empty (single-frame
        // scenes). Rebuild the last presented frame without flipping it.
        BpErr draw = old->scene ? bp_win_scene_draw(old->scene, old->presented_time)
                                : bp_win_shader_draw(old->shader, old->presented_time);
        if (draw != BP_OK) return draw;
        if (old->transition_snapshot) {
            BpWinDisplay overlay = *old;
            draw = bp_win_transition_draw(&overlay);
            if (draw != BP_OK) return draw;
        }
        ID3D11RenderTargetView_GetResource(old->rtv, &back);
        if (!back) return BP_ERR_DEVICE_LOST;
        ID3D11Texture2D *back_tex = NULL;
        if (SUCCEEDED(ID3D11Resource_QueryInterface(back, &IID_ID3D11Texture2D, (void **)&back_tex)) && back_tex) {
            D3D11_TEXTURE2D_DESC bdesc;
            ID3D11Texture2D_GetDesc(back_tex, &bdesc);
            desc.Width = bdesc.Width; desc.Height = bdesc.Height; desc.Format = bdesc.Format;
            ID3D11Texture2D_Release(back_tex);
        }
    }
    HRESULT hr = ID3D11Device_CreateTexture2D(d->device, &desc, old->dib ? &init : NULL, &d->transition_snapshot);
    if (SUCCEEDED(hr) && back)
        ID3D11DeviceContext_CopyResource(d->context, (ID3D11Resource *)d->transition_snapshot, back);
    if (back) ID3D11Resource_Release(back);
    if (FAILED(hr)) return bp_transition_hr(hr);
    d->transition_capture = true;
    d->transition_kind = kind;
    d->transition_progress = 0.0f;
    return BP_OK;
}

BpErr bp_win_transition_draw(BpWinDisplay *d) {
    if (!d || !d->transition_snapshot || !d->rtv || !d->device || !d->context || !d->width || !d->height) return BP_OK;
    BpErr dev_err = bp_win_check_device(d);
    if (dev_err != BP_OK) {
        if (dev_err == BP_ERR_DEVICE_LOST) bp_win_transition_shutdown();
        return dev_err;
    }
    if (g_transition_gpu.device != d->device) {
        bp_win_transition_shutdown();
        g_transition_gpu.device = d->device;
    }
    ID3DBlob *vb = NULL, *fb = NULL;
    HRESULT hr = S_OK;
    if (!g_transition_gpu.vs || !g_transition_gpu.fs || !g_transition_gpu.sampler || !g_transition_gpu.cb) {
        bp_win_transition_shutdown();
        g_transition_gpu.device = d->device;
        vb = bp_win_compile_blob(bp_transition_hlsl, sizeof(bp_transition_hlsl) - 1u, "vs", "vs_5_0");
        fb = bp_win_compile_blob(bp_transition_hlsl, sizeof(bp_transition_hlsl) - 1u, "fs", "ps_5_0");
        if (!vb || !fb) hr = E_FAIL;
        if (SUCCEEDED(hr)) {
            hr = ID3D11Device_CreateVertexShader(d->device,
                vb->lpVtbl->GetBufferPointer(vb), vb->lpVtbl->GetBufferSize(vb), NULL, &g_transition_gpu.vs);
        }
        if (SUCCEEDED(hr)) {
            hr = ID3D11Device_CreatePixelShader(d->device,
                fb->lpVtbl->GetBufferPointer(fb), fb->lpVtbl->GetBufferSize(fb), NULL, &g_transition_gpu.fs);
        }
        D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR, .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP,
            .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP };
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateSamplerState(d->device, &sd, &g_transition_gpu.sampler);
        D3D11_BUFFER_DESC bd = { 16, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBuffer(d->device, &bd, NULL, &g_transition_gpu.cb);
        if (FAILED(hr)) bp_win_transition_shutdown();
    }
    if (SUCCEEDED(hr) && (g_transition_gpu.snapshot != d->transition_snapshot || !g_transition_gpu.srv)) {
        if (g_transition_gpu.srv) { ID3D11ShaderResourceView_Release(g_transition_gpu.srv); g_transition_gpu.srv = NULL; }
        hr = ID3D11Device_CreateShaderResourceView(d->device, (ID3D11Resource *)d->transition_snapshot, NULL, &g_transition_gpu.srv);
        if (SUCCEEDED(hr)) g_transition_gpu.snapshot = d->transition_snapshot;
    }
    BpErr err = bp_transition_hr(hr);
    if (err == BP_OK && g_transition_gpu.cb && g_transition_gpu.srv) {
        float values[4] = { d->transition_progress, (float)d->transition_kind, (float)d->width, (float)d->height };
        D3D11_MAPPED_SUBRESOURCE m;
        hr = ID3D11DeviceContext_Map(d->context, (ID3D11Resource *)g_transition_gpu.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &m);
        if (FAILED(hr)) err = bp_transition_hr(hr);
        else {
            memcpy(m.pData, values, sizeof(values));
            ID3D11DeviceContext_Unmap(d->context, (ID3D11Resource *)g_transition_gpu.cb, 0);
            D3D11_VIEWPORT vp = {0, 0, (float)d->width, (float)d->height, 0, 1};
            ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &d->rtv, NULL);
            ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
            ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
            ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ID3D11DeviceContext_VSSetShader(d->context, g_transition_gpu.vs, NULL, 0);
            ID3D11DeviceContext_PSSetShader(d->context, g_transition_gpu.fs, NULL, 0);
            ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &g_transition_gpu.cb);
            ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &g_transition_gpu.cb);
            ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &g_transition_gpu.srv);
            ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &g_transition_gpu.sampler);
            ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
            ID3D11DeviceContext_Draw(d->context, 3, 0);
            ID3D11ShaderResourceView *null_srv = NULL;
            ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &null_srv);
        }
    }
    if (vb) ID3D10Blob_Release(vb);
    if (fb) ID3D10Blob_Release(fb);
    if (err == BP_ERR_DEVICE_LOST) { d->device_lost = true; bp_win_transition_shutdown(); }
    return err;
}

BpErr bp_host_daemon_set_transition(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    if (kind > BP_TRANSITION_BAYER) return BP_ERR_INVALID_ARG;
    AcquireSRWLockExclusive(&g_transition_lock);
    g_transition_config.kind = kind;
    g_transition_config.duration_ms = duration_ms > 350u ? 350u : duration_ms;
    g_transition_config.flywheel_ms = pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms;
    ReleaseSRWLockExclusive(&g_transition_lock);
    return BP_OK;
}

bool bp_win_transition_ready(BpWinDaemon *daemon) {
    if (!daemon || !daemon->transition.started_us) return true;
    uint64_t now = bp_win_now_us();
    uint32_t elapsed = now >= daemon->transition.started_us ? (uint32_t)((now - daemon->transition.started_us) / 1000u) : 0u;
    uint32_t flywheel = daemon->transition.flywheel_ms;
    uint32_t dur = daemon->transition.duration_ms ? daemon->transition.duration_ms : 1u;
    float p = elapsed <= flywheel ? 0.0f : (float)(elapsed - flywheel) / (float)dur;
    if (p > 1.0f) p = 1.0f;
    int n = daemon->display_count < BP_WIN_MAX_MONITORS ? daemon->display_count : BP_WIN_MAX_MONITORS;
    for (int i = 0; i < n; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        if (!d->transition_snapshot) continue;
        d->transition_progress = p;
        if (p >= 1.0f) {
            bp_transition_release(d);
            d->image_dirty = true;
            bp_win_static_finish(d);
        }
    }
    if (elapsed >= flywheel + dur) {
        daemon->transition.started_us = 0;
        bp_win_transition_shutdown();
        return true;
    }
    return false;
}
