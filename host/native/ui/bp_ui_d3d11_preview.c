#define _WIN32_WINNT 0x0A00u
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <d3d11.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "bp_ui.h"
#include "../bp_host.h"
#include "bp_ui_d3d11_compiler.h"
#include "bp_ui_d3d11_preview.h"
#define BP_D3D_PV_SHADER_CAP 6u
#define BP_D3D_PV_FX_CAP 8u
#define BP_D3D_PV_FX_V1 64u
#define BP_D3D_PV_FX_V2 256u
typedef struct { float res[2], time, dpr, mouse[2], seed, pad; } BpD3dPvFrame;
typedef struct { uint64_t hash; size_t len; ID3D11VertexShader *vs; ID3D11PixelShader *ps; } BpD3dPvProg;
typedef struct BpD3dPreview {
    ID3D11Device *dev;
    BpUiDxbcPool *pool;
    ID3D11Texture2D *base_tex, *out_tex, *luma_tex, *luma_stage, *depth_tex, *def_depth_tex;
    ID3D11RenderTargetView *base_rtv, *out_rtv, *luma_rtv;
    ID3D11ShaderResourceView *base_srv, *out_srv, *depth_srv, *def_depth_srv;
    ID3D11Buffer *frame_cb, *shader_cb, *fx_cb;
    ID3D11SamplerState *lin;
    ID3D11RasterizerState *raster;
    ID3D11VertexShader *helper_vs;
    ID3D11PixelShader *copy_ps, *luma_ps;
    BpD3dPvProg shaders[BP_D3D_PV_SHADER_CAP], fxs[BP_D3D_PV_FX_CAP];
    UINT shader_next, fx_next, width, height, depth_w, depth_h;
    uint64_t bytes, depth_bytes, last_luma_ms;
    float luma;
    bool has_luma, luma_pending, compile_pending;
    BpD3dPvProg *last_fx; uint8_t last_params[BP_D3D_PV_FX_V2];
} BpD3dPreview;

static const char *bp_d3d_pv_helper_hlsl =
    "Texture2D src_tex : register(t0);\nSamplerState src_smp : register(s0);\n"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n"
    "VOut pv_vs(uint vid : SV_VertexID) {\n"
    "  float2 p = float2(float((vid << 1u) & 2u), float(vid & 2u));\n"
    "  VOut o; o.pos = float4(p * 2.0 - 1.0, 0.0, 1.0); o.uv = float2(p.x, 1.0 - p.y); return o;\n}\n"
    "float4 copy_ps(VOut i) : SV_Target { return float4(src_tex.Sample(src_smp, clamp(i.uv, 0.0, 1.0)).rgb, 1.0); }\n"
    "float4 luma_ps(VOut i) : SV_Target {\n"
    "  uint w = 1u, h = 1u; src_tex.GetDimensions(w, h);\n"
    "  float2 inv = float2(1.0 / max((float)w, 1.0), 1.0 / max((float)h, 1.0)); float sum = 0.0;\n"
    "  for (int y = 0; y < 4; ++y) for (int x = 0; x < 4; ++x) {\n"
    "    float2 uv = clamp(i.uv + (float2((float)x, (float)y) - 1.5) * inv, 0.0, 1.0);\n"
    "    sum += dot(src_tex.Sample(src_smp, uv).rgb, float3(0.2126, 0.7152, 0.0722));\n"
    "  }\n  return float4(sum / 16.0, 0.0, 0.0, 1.0);\n}\n";

static void bp_d3d_pv_release_targets(BpD3dPreview *pv) {
    REL(pv->base_tex); REL(pv->base_rtv); REL(pv->base_srv);
    REL(pv->out_tex); REL(pv->out_rtv); REL(pv->out_srv);
    REL(pv->luma_tex); REL(pv->luma_rtv); REL(pv->luma_stage);
    pv->width = pv->height = 0; pv->bytes = 0; pv->last_luma_ms = 0;
    pv->has_luma = false; pv->luma_pending = false; pv->luma = 0.0f;
}
static void bp_d3d_pv_release_all(BpD3dPreview *pv) {
    bp_ui_dxbc_pool_invalidate(pv->pool);
    bp_d3d_pv_release_targets(pv); pv->compile_pending = false;
    REL(pv->depth_tex); REL(pv->depth_srv); REL(pv->def_depth_tex); REL(pv->def_depth_srv);
    pv->depth_w = pv->depth_h = 0; pv->depth_bytes = 0;
    for (UINT i = 0; i < BP_D3D_PV_SHADER_CAP; ++i) { REL(pv->shaders[i].vs); REL(pv->shaders[i].ps); pv->shaders[i].hash = 0; }
    for (UINT i = 0; i < BP_D3D_PV_FX_CAP; ++i) { REL(pv->fxs[i].vs); REL(pv->fxs[i].ps); pv->fxs[i].hash = 0; }
    REL(pv->frame_cb); REL(pv->shader_cb); REL(pv->fx_cb);
    REL(pv->lin); REL(pv->raster); REL(pv->helper_vs); REL(pv->copy_ps); REL(pv->luma_ps);
    pv->last_fx = NULL; pv->dev = NULL; pv->shader_next = pv->fx_next = 0;
}
void *bp_ui_d3d11_preview_create(void) {
    BpD3dPreview *pv = (BpD3dPreview *)calloc(1u, sizeof(*pv)); if (!pv) return NULL;
    pv->pool = bp_ui_dxbc_pool_create(); if (!pv->pool) { free(pv); return NULL; } return pv;
}
void bp_ui_d3d11_preview_clear(void *state) {
    if (!state) return; BpD3dPreview *pv = (BpD3dPreview *)state; pv->last_fx = NULL; pv->compile_pending = false; bp_d3d_pv_release_targets(pv); }
void bp_ui_d3d11_preview_destroy(void *state) {
    if (!state) return; BpD3dPreview *pv = (BpD3dPreview *)state;
    bp_d3d_pv_release_all(pv); bp_ui_dxbc_pool_destroy(pv->pool); pv->pool = NULL; free(pv);
}
ID3D11ShaderResourceView *bp_ui_d3d11_preview_srv(void *state) { return state ? ((BpD3dPreview *)state)->out_srv : NULL; }
uint64_t bp_ui_d3d11_preview_bytes(void *state) { return state ? (((BpD3dPreview *)state)->bytes + ((BpD3dPreview *)state)->depth_bytes) : 0; }
bool bp_ui_d3d11_preview_pending(const void *state) { return state && ((const BpD3dPreview *)state)->compile_pending; }
void bp_ui_d3d11_preview_set_wake_hwnd(void *state, HWND hwnd) { if (state) bp_ui_dxbc_pool_set_wake_hwnd(((BpD3dPreview *)state)->pool, hwnd); }
static BpD3dPreview *bp_d3d_pv_get(BpUiPresenter *p) {
    if (!p->preview) { p->preview = bp_ui_d3d11_preview_create(); bp_ui_d3d11_preview_set_wake_hwnd(p->preview, p->hwnd); }
    return (BpD3dPreview *)p->preview;
}
static HRESULT bp_d3d_pv_create_shaders(ID3D11Device *dev, const uint8_t *vb, size_t vl,
    const uint8_t *pb, size_t pl, ID3D11VertexShader **ovs, ID3D11PixelShader **ops) {
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *ps = NULL;
    HRESULT hr = ID3D11Device_CreateVertexShader(dev, vb, vl, NULL, &vs);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(dev, pb, pl, NULL, &ps);
    if (SUCCEEDED(hr)) { *ovs = vs; *ops = ps; } else { REL(vs); REL(ps); }
    return hr;
}
static HRESULT bp_d3d_pv_compile(ID3D11Device *dev, const char *src, size_t len,
    const char *vs_e, const char *ps_e, ID3D11VertexShader **ovs, ID3D11PixelShader **ops) {
    uint8_t *vb = NULL, *pb = NULL; size_t vl = 0u, pl = 0u;
    HRESULT hr = bp_ui_d3d_compile_owned(src, len, "preview.hlsl", vs_e, "vs_5_0", &vb, &vl);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_compile_owned(src, len, "preview.hlsl", ps_e, "ps_5_0", &pb, &pl);
    if (SUCCEEDED(hr)) hr = bp_d3d_pv_create_shaders(dev, vb, vl, pb, pl, ovs, ops);
    free(vb); free(pb); return hr;
}
static BpD3dPvProg *bp_d3d_pv_prog(BpD3dPreview *pv, ID3D11Device *dev, bool is_fx, bool sync_mode,
    const char *src, size_t len, const char *vs_e, const char *ps_e, bool *out_pending) {
    if (out_pending) *out_pending = false;
    uint64_t hash = bp_ui_dxbc_hash(src, len, vs_e, ps_e, "vs_5_0", "ps_5_0");
    BpD3dPvProg *tab = is_fx ? pv->fxs : pv->shaders;
    UINT cap = is_fx ? BP_D3D_PV_FX_CAP : BP_D3D_PV_SHADER_CAP;
    for (UINT i = 0; i < cap; ++i) {
        if (tab[i].vs && tab[i].ps && tab[i].hash == hash && tab[i].len == len) return &tab[i];
    }
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *ps = NULL;
    if (sync_mode) { if (FAILED(bp_d3d_pv_compile(dev, src, len, vs_e, ps_e, &vs, &ps))) return NULL; }
    else {
        uint8_t *vb = NULL, *pb = NULL; size_t vl = 0u, pl = 0u;
        BpUiDxbcStatus st = bp_ui_dxbc_pool_poll_or_start(pv->pool, is_fx, hash, src, len, vs_e, ps_e, &vb, &vl, &pb, &pl);
        if (st == BP_UI_DXBC_PENDING) { if (out_pending) *out_pending = true; return NULL; }
        if (st != BP_UI_DXBC_READY) return NULL;
        HRESULT hr = bp_d3d_pv_create_shaders(dev, vb, vl, pb, pl, &vs, &ps); free(vb); free(pb);
        if (FAILED(hr)) return NULL;
    }
    UINT slot = is_fx ? (pv->fx_next++ % cap) : (pv->shader_next++ % cap);
    REL(tab[slot].vs); REL(tab[slot].ps); if (is_fx && pv->last_fx == &tab[slot]) pv->last_fx = NULL; tab[slot] = (BpD3dPvProg){ hash, len, vs, ps };
    return &tab[slot];
}
static HRESULT bp_d3d_pv_cb_write(ID3D11DeviceContext *ctx, ID3D11Buffer *cb, const void *data, size_t len, size_t cap) {
    D3D11_MAPPED_SUBRESOURCE m; HRESULT hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &m);
    if (FAILED(hr)) return hr; memset(m.pData, 0, cap);
    if (data && len) memcpy(m.pData, data, len <= cap ? len : cap); ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)cb, 0); return S_OK;
}
static HRESULT bp_d3d_pv_mk_r8(ID3D11Device *dev, const uint8_t *r8, UINT w, UINT h,
    ID3D11Texture2D **tex, ID3D11ShaderResourceView **srv) {
    D3D11_TEXTURE2D_DESC d = { w, h, 1, 1, DXGI_FORMAT_R8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { r8, w, w * h }; ID3D11Texture2D *t = NULL; ID3D11ShaderResourceView *s = NULL;
    HRESULT hr = ID3D11Device_CreateTexture2D(dev, &d, &init, &t);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(dev, (ID3D11Resource *)t, NULL, &s);
    if (SUCCEEDED(hr)) { *tex = t; *srv = s; } else { REL(t); REL(s); } return hr;
}
static BpUiErr bp_d3d_pv_ensure_common(BpD3dPreview *pv, ID3D11Device *dev) {
    if (pv->dev != dev) bp_d3d_pv_release_all(pv); pv->dev = dev; HRESULT hr = S_OK;
    D3D11_BUFFER_DESC bd = { 32u, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    if (!pv->frame_cb) hr = ID3D11Device_CreateBuffer(dev, &bd, NULL, &pv->frame_cb);
    bd.ByteWidth = BP_HOST_MAX_PARAMS_BYTES;
    if (SUCCEEDED(hr) && !pv->shader_cb) hr = ID3D11Device_CreateBuffer(dev, &bd, NULL, &pv->shader_cb);
    bd.ByteWidth = BP_D3D_PV_FX_V2;
    if (SUCCEEDED(hr) && !pv->fx_cb) hr = ID3D11Device_CreateBuffer(dev, &bd, NULL, &pv->fx_cb);
    if (SUCCEEDED(hr) && !pv->lin) {
        D3D11_SAMPLER_DESC sd = {0}; sd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
        sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
        sd.ComparisonFunc = D3D11_COMPARISON_NEVER; sd.MaxLOD = D3D11_FLOAT32_MAX;
        hr = ID3D11Device_CreateSamplerState(dev, &sd, &pv->lin);
    }
    if (SUCCEEDED(hr) && !pv->raster) {
        D3D11_RASTERIZER_DESC rd = {0}; rd.FillMode = D3D11_FILL_SOLID;
        rd.CullMode = D3D11_CULL_NONE; rd.DepthClipEnable = TRUE; rd.ScissorEnable = FALSE;
        hr = ID3D11Device_CreateRasterizerState(dev, &rd, &pv->raster);
    }
    if (SUCCEEDED(hr) && !pv->def_depth_srv) {
        uint8_t mid = 0x80u; hr = bp_d3d_pv_mk_r8(dev, &mid, 1u, 1u, &pv->def_depth_tex, &pv->def_depth_srv);
    }
    if (SUCCEEDED(hr) && (!pv->copy_ps || !pv->luma_ps)) {
        size_t hl = strlen(bp_d3d_pv_helper_hlsl); REL(pv->helper_vs); REL(pv->copy_ps); REL(pv->luma_ps);
        hr = bp_d3d_pv_compile(dev, bp_d3d_pv_helper_hlsl, hl, "pv_vs", "copy_ps", &pv->helper_vs, &pv->copy_ps);
        if (SUCCEEDED(hr)) {
            ID3D11VertexShader *tv = NULL;
            hr = bp_d3d_pv_compile(dev, bp_d3d_pv_helper_hlsl, hl, "pv_vs", "luma_ps", &tv, &pv->luma_ps); REL(tv);
        }
        if (FAILED(hr)) { REL(pv->helper_vs); REL(pv->copy_ps); REL(pv->luma_ps); }
    }
    return bp_hr(hr);
}
BpUiErr bp_ui_presenter_upload_depth_r8(BpUiPresenter *p, const uint8_t *r8, uint32_t width, uint32_t height) {
    if (!p) return BP_UI_ERR_INVALID_ARG;
    if (!r8) {
        BpD3dPreview *pv = (BpD3dPreview *)p->preview;
        if (pv) { REL(pv->depth_tex); REL(pv->depth_srv); pv->depth_w = pv->depth_h = 0; pv->depth_bytes = 0; bp_account(p); }
        return BP_UI_OK;
    }
    if (!width || !height || width > 4096u || height > 4096u) return BP_UI_ERR_INVALID_ARG;
    for (int attempt = 0; attempt < 2; ++attempt) {
        if (!p->dev || !p->ctx || ID3D11Device_GetDeviceRemovedReason(p->dev) != S_OK) {
            if (attempt == 0 && bp_ui_win_check_device_lost(p, DXGI_ERROR_DEVICE_REMOVED)) continue;
            return BP_UI_ERR_DEVICE;
        }
        BpD3dPreview *pv = bp_d3d_pv_get(p); if (!pv) return BP_UI_ERR_OOM;
        BpUiErr e = bp_d3d_pv_ensure_common(pv, p->dev);
        if (e != BP_UI_OK) { if (attempt == 0 && bp_ui_win_check_device_lost(p, S_OK)) continue; return e; }
        if (pv->depth_tex && pv->depth_w == width && pv->depth_h == height) {
            D3D11_BOX box = {0, 0, 0, width, height, 1};
            ID3D11DeviceContext_UpdateSubresource(p->ctx, (ID3D11Resource *)pv->depth_tex, 0, &box, r8, width, width * height); return BP_UI_OK;
        }
        ID3D11Texture2D *nt = NULL; ID3D11ShaderResourceView *ns = NULL;
        HRESULT hr = bp_d3d_pv_mk_r8(p->dev, r8, width, height, &nt, &ns);
        if (FAILED(hr)) { if (attempt == 0 && bp_ui_win_check_device_lost(p, hr)) continue; return bp_hr(hr); }
        REL(pv->depth_tex); REL(pv->depth_srv); pv->depth_tex = nt; pv->depth_srv = ns; pv->depth_w = width; pv->depth_h = height;
        pv->depth_bytes = (uint64_t)width * (uint64_t)height; bp_account(p); return BP_UI_OK;
    }
    return BP_UI_ERR_DEVICE;
}
static BpUiErr bp_d3d_pv_ensure_targets(BpUiPresenter *p, BpD3dPreview *pv, UINT w, UINT h, bool need_base) {
    if (pv->out_tex && pv->width == w && pv->height == h && (!need_base || pv->base_tex) && pv->luma_tex) return BP_UI_OK;
    if (pv->width != w || pv->height != h) bp_d3d_pv_release_targets(pv);
    HRESULT hr = S_OK; UINT bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
    if (!pv->out_tex) hr = bp_rt(p, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, bind, &pv->out_tex, &pv->out_rtv, &pv->out_srv);
    if (SUCCEEDED(hr) && need_base && !pv->base_tex) {
        hr = bp_rt(p, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, bind, &pv->base_tex, &pv->base_rtv, &pv->base_srv);
    }
    if (SUCCEEDED(hr) && !pv->luma_tex) {
        hr = bp_rt(p, 8u, 8u, DXGI_FORMAT_R8_UNORM, D3D11_BIND_RENDER_TARGET, &pv->luma_tex, &pv->luma_rtv, NULL);
        if (SUCCEEDED(hr)) {
            D3D11_TEXTURE2D_DESC sd = { 8u, 8u, 1, 1, DXGI_FORMAT_R8_UNORM, {1, 0},
                D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0 };
            hr = ID3D11Device_CreateTexture2D(p->dev, &sd, NULL, &pv->luma_stage);
        }
    }
    if (FAILED(hr)) { bp_d3d_pv_release_targets(pv); return bp_hr(hr); }
    pv->width = w; pv->height = h; pv->bytes = (uint64_t)w * h * 4u * (pv->base_tex ? 2u : 1u) + 128u;
    return BP_UI_OK;
}
static bool bp_d3d_pv_try_read_luma(BpUiPresenter *p, BpD3dPreview *pv, UINT map_flags) {
    D3D11_MAPPED_SUBRESOURCE m;
    if (FAILED(ID3D11DeviceContext_Map(p->ctx, (ID3D11Resource *)pv->luma_stage, 0, D3D11_MAP_READ, map_flags, &m))) return false;
    uint32_t sum = 0;
    for (UINT y = 0; y < 8u; ++y) { const uint8_t *row = (const uint8_t *)m.pData + (size_t)y * m.RowPitch; for (UINT x = 0; x < 8u; ++x) sum += row[x]; }
    ID3D11DeviceContext_Unmap(p->ctx, (ID3D11Resource *)pv->luma_stage, 0);
    pv->luma = (float)sum / (64.0f * 255.0f); pv->has_luma = true; pv->luma_pending = false; return true;
}
static void bp_d3d_pv_sample_luma(BpUiPresenter *p, BpD3dPreview *pv, bool sync_mode, uint64_t now) {
    if (!sync_mode && pv->luma_pending) {
        if (bp_d3d_pv_try_read_luma(p, pv, D3D11_MAP_FLAG_DO_NOT_WAIT)) pv->last_luma_ms = now;
        return;
    }
    if (pv->has_luma && now - pv->last_luma_ms < 500u) return;
    D3D11_VIEWPORT vp = { 0, 0, 8.0f, 8.0f, 0, 1 }; ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &pv->luma_rtv, NULL);
    ID3D11DeviceContext_RSSetViewports(p->ctx, 1, &vp); ID3D11DeviceContext_VSSetShader(p->ctx, pv->helper_vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(p->ctx, pv->luma_ps, NULL, 0); ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &pv->out_srv);
    ID3D11DeviceContext_PSSetSamplers(p->ctx, 0, 1, &pv->lin); ID3D11DeviceContext_Draw(p->ctx, 3, 0);
    ID3D11ShaderResourceView *null_srv = NULL; ID3D11RenderTargetView *null_rtv = NULL;
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &null_srv);
    ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &null_rtv, NULL);
    ID3D11DeviceContext_CopyResource(p->ctx, (ID3D11Resource *)pv->luma_stage, (ID3D11Resource *)pv->luma_tex);
    if (sync_mode) { if (bp_d3d_pv_try_read_luma(p, pv, 0u)) pv->last_luma_ms = now; }
    else { pv->luma_pending = true; if (bp_d3d_pv_try_read_luma(p, pv, D3D11_MAP_FLAG_DO_NOT_WAIT)) pv->last_luma_ms = now; }
}
static BpUiErr bp_d3d_pv_recover_or(BpUiPresenter *p, HRESULT hr, BpUiErr fallback, float *out_luma) {
    if (bp_ui_win_check_device_lost(p, hr)) {
        BpD3dPreview *npv = bp_d3d_pv_get(p); if (!npv) return BP_UI_ERR_OOM;
        npv->compile_pending = true; if (out_luma) *out_luma = 0.0f; bp_ui_d3d_compiler_trim(false); return BP_UI_OK;
    }
    return fallback;
}
BpUiErr bp_ui_presenter_render_preview_ex(BpUiPresenter *p, const char *shader_src, size_t shader_len,
    const uint8_t *params, size_t params_len, uint32_t source_image_id, const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len, uint32_t width, uint32_t height, float time_sec, float *out_luma) {
    if (!p) return BP_UI_ERR_UNSUPPORTED;
    if (!p->dev || !p->ctx || ID3D11Device_GetDeviceRemovedReason(p->dev) != S_OK)
        return bp_d3d_pv_recover_or(p, DXGI_ERROR_DEVICE_REMOVED, BP_UI_ERR_DEVICE, out_luma);
    bool has_sh = shader_src && shader_len > 0, has_fx = fx_src && fx_len > 0;
    bool ok_fxp = fx_params ? (fx_params_len == BP_D3D_PV_FX_V1 || fx_params_len == BP_D3D_PV_FX_V2) : (fx_params_len == 0u);
    if (source_image_id > BP_UI_MAX_IMAGES || (!has_sh && !source_image_id) || (shader_len && !shader_src)
        || shader_len > BP_HOST_MAX_SHADER_BYTES || (fx_len && !fx_src) || fx_len > BP_HOST_MAX_SHADER_BYTES
        || (params_len && !params) || params_len > BP_HOST_MAX_PARAMS_BYTES || !ok_fxp
        || !width || !height || width > BP_HOST_MAX_PREVIEW_DIM || height > BP_HOST_MAX_PREVIEW_DIM
        || (uint64_t)width * height * 4u > BP_HOST_MAX_ALLOC_BYTES || !isfinite(time_sec)) return BP_UI_ERR_INVALID_ARG;
    ID3D11ShaderResourceView *src_srv = source_image_id ? p->images[source_image_id].srv : NULL;
    if (source_image_id && !src_srv) return BP_UI_ERR_INVALID_ARG;
    BpD3dPreview *pv = bp_d3d_pv_get(p); if (!pv) return BP_UI_ERR_OOM;
    BpUiErr e = bp_d3d_pv_ensure_common(pv, p->dev);
    if (e != BP_UI_OK) { bp_ui_d3d11_preview_clear(pv); bp_account(p); return bp_d3d_pv_recover_or(p, S_OK, e, out_luma); }
    bool sh_pend = false, fx_pend = false;
    BpD3dPvProg *sh_prog = has_sh
        ? bp_d3d_pv_prog(pv, p->dev, false, p->headless, shader_src, shader_len, "shader_vs", "shader_fs", &sh_pend) : NULL;
    if (has_sh && !sh_prog && !sh_pend) { bp_ui_d3d11_preview_clear(pv); bp_account(p); return bp_d3d_pv_recover_or(p, S_OK, BP_UI_ERR_COMPILE, out_luma); }
    BpD3dPvProg *fx_prog = has_fx
        ? bp_d3d_pv_prog(pv, p->dev, true, p->headless, fx_src, fx_len, "fx_vs", "fx_fs", &fx_pend) : NULL;
    if (has_fx && !fx_prog && !fx_pend) { bp_ui_d3d11_preview_clear(pv); bp_account(p); return bp_d3d_pv_recover_or(p, S_OK, BP_UI_ERR_COMPILE, out_luma); }
    pv->compile_pending = sh_pend || fx_pend;
    bool copy_fb = fx_pend && !has_sh && src_srv && !pv->out_srv;
    if (!has_fx || !has_sh) pv->last_fx = NULL;
    if (copy_fb) has_fx = false;
    if (fx_pend && sh_prog) { fx_prog = pv->last_fx; has_fx = fx_prog != NULL; }
    bool need_base = has_sh && has_fx;
    if (!need_base && pv->base_tex) {
        REL(pv->base_srv); REL(pv->base_rtv); REL(pv->base_tex);
        pv->bytes = (uint64_t)pv->width * pv->height * 4u + 128u; bp_account(p);
    }
    if (sh_pend || (fx_pend && !sh_prog && !copy_fb)) { if (out_luma) *out_luma = pv->luma; bp_ui_d3d_compiler_trim(false); return BP_UI_OK; }
    e = bp_d3d_pv_ensure_targets(p, pv, width, height, need_base);
    if (e != BP_UI_OK) { bp_account(p); return bp_d3d_pv_recover_or(p, S_OK, e, out_luma); }
    float dpr = p->scale > 0.0f ? p->scale : 1.0f;
    BpD3dPvFrame fr = { {(float)width, (float)height}, time_sec, dpr, {0.5f, 0.5f}, 0.0f, 0.0f };
    HRESULT cb_hr = bp_d3d_pv_cb_write(p->ctx, pv->frame_cb, &fr, sizeof(fr), 32u);
    if (FAILED(cb_hr)) return bp_d3d_pv_recover_or(p, cb_hr, BP_UI_ERR_DEVICE, out_luma);
    D3D11_VIEWPORT vp = { 0, 0, (float)width, (float)height, 0, 1 };
    ID3D11DeviceContext_RSSetViewports(p->ctx, 1, &vp); ID3D11DeviceContext_RSSetState(p->ctx, pv->raster);
    ID3D11DeviceContext_IASetPrimitiveTopology(p->ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_OMSetBlendState(p->ctx, NULL, NULL, 0xFFFFFFFFu);
    ID3D11ShaderResourceView *null2[2] = { NULL, NULL }; ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 2, null2);
    if (has_sh) {
        cb_hr = bp_d3d_pv_cb_write(p->ctx, pv->shader_cb, params, params_len, BP_HOST_MAX_PARAMS_BYTES);
        if (FAILED(cb_hr)) return bp_d3d_pv_recover_or(p, cb_hr, BP_UI_ERR_DEVICE, out_luma);
        ID3D11RenderTargetView *rtv = need_base ? pv->base_rtv : pv->out_rtv; float clr[4] = {0, 0, 0, 1};
        ID3D11DeviceContext_ClearRenderTargetView(p->ctx, rtv, clr);
        ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &rtv, NULL);
        ID3D11DeviceContext_VSSetShader(p->ctx, sh_prog->vs, NULL, 0); ID3D11DeviceContext_PSSetShader(p->ctx, sh_prog->ps, NULL, 0);
        ID3D11Buffer *scb[2] = { pv->frame_cb, pv->shader_cb };
        ID3D11DeviceContext_VSSetConstantBuffers(p->ctx, 0, 2, scb); ID3D11DeviceContext_PSSetConstantBuffers(p->ctx, 0, 2, scb);
        ID3D11DeviceContext_Draw(p->ctx, 3, 0);
    }
    ID3D11ShaderResourceView *p2_in = has_sh ? pv->base_srv : src_srv;
    if (has_fx || (!has_sh && src_srv)) {
        ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &pv->out_rtv, NULL);
        if (has_fx) {
            uint8_t fxp[BP_D3D_PV_FX_V2] = {0};
            if (fx_pend) memcpy(fxp, pv->last_params, sizeof(fxp));
            else if (fx_params && fx_params_len) memcpy(fxp, fx_params, fx_params_len);
            else { const float d[16] = {0,64,0.75f,4,0,0,0,0,0,0.5f,0.85f,1,1,1,1,0}; memcpy(fxp, d, 64u); }
            cb_hr = bp_d3d_pv_cb_write(p->ctx, pv->fx_cb, fxp, BP_D3D_PV_FX_V2, BP_D3D_PV_FX_V2);
            if (FAILED(cb_hr)) {
                ID3D11RenderTargetView *nrtv = NULL; ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &nrtv, NULL);
                return bp_d3d_pv_recover_or(p, cb_hr, BP_UI_ERR_DEVICE, out_luma);
            }
            if (has_sh && !fx_pend) { pv->last_fx = fx_prog; memcpy(pv->last_params, fxp, sizeof(fxp)); }
            ID3D11DeviceContext_VSSetShader(p->ctx, fx_prog->vs, NULL, 0); ID3D11DeviceContext_PSSetShader(p->ctx, fx_prog->ps, NULL, 0);
            ID3D11Buffer *fcb[2] = { pv->frame_cb, pv->fx_cb };
            ID3D11DeviceContext_VSSetConstantBuffers(p->ctx, 0, 2, fcb); ID3D11DeviceContext_PSSetConstantBuffers(p->ctx, 0, 2, fcb);
            ID3D11ShaderResourceView *dsrv = pv->depth_srv ? pv->depth_srv : pv->def_depth_srv;
            ID3D11DeviceContext_PSSetShaderResources(p->ctx, 1, 1, &dsrv);
        } else {
            ID3D11DeviceContext_VSSetShader(p->ctx, pv->helper_vs, NULL, 0); ID3D11DeviceContext_PSSetShader(p->ctx, pv->copy_ps, NULL, 0);
        }
        ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &p2_in); ID3D11DeviceContext_PSSetSamplers(p->ctx, 0, 1, &pv->lin);
        ID3D11DeviceContext_Draw(p->ctx, 3, 0); ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 2, null2);
    }
    ID3D11RenderTargetView *null_rtv = NULL;
    ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &null_rtv, NULL);
    bp_d3d_pv_sample_luma(p, pv, p->headless, (uint64_t)GetTickCount64());
    if (out_luma) *out_luma = pv->luma;
    if (source_image_id != 1u) {
        REL(p->images[1].tex); REL(p->images[1].srv); memset(&p->images[1], 0, sizeof(p->images[1]));
    }
    bp_account(p); bp_ui_d3d_compiler_trim(false); return BP_UI_OK;
}
