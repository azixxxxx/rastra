#include "bp_win_internal.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct BpFxFrame { float res_x, res_y, time, dt, mouse_x, mouse_y, speed, pad; } BpFxFrame;
_Static_assert(sizeof(BpFxFrame) == 32, "FX Frame must be 32 bytes");

struct BpWinFx {
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11Buffer *frame_cb;
    ID3D11Buffer *params_cb;
    ID3D11SamplerState *sampler;
    uint8_t params[64];
    uint64_t hash;
    SRWLOCK lock;
};

static volatile LONG g_fx_tmp_seq = 0;

static void bp_fx_default_params(uint8_t out[64]) {
    const float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(out, v, 64);
}

static uint64_t bp_fx_hash(const char *src, size_t len) {
    uint64_t h = 14695981039346656037ULL;
    for (size_t i = 0; i < len; i++) { h ^= (uint8_t)src[i]; h *= 1099511628211ULL; }
    return h ^ len;
}

static BpErr bp_fx_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) return BP_ERR_DEVICE_LOST;
    if (hr == E_INVALIDARG) return BP_ERR_INVALID_ARG;
    if (hr == E_OUTOFMEMORY) return BP_ERR_INTERNAL;
    return BP_ERR_IO;
}

static BpErr bp_fx_cb(ID3D11Device *dev, ID3D11DeviceContext *ctx, ID3D11Buffer **cb, const void *data, size_t len) {
    D3D11_BUFFER_DESC d = { 64, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    uint8_t bytes[64] = {0};
    memcpy(bytes, data, len);
    if (!*cb) {
        D3D11_SUBRESOURCE_DATA init = { bytes, 64, 64 };
        return bp_fx_hr(ID3D11Device_CreateBuffer(dev, &d, &init, cb));
    }
    D3D11_MAPPED_SUBRESOURCE m;
    HRESULT hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)*cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &m);
    if (FAILED(hr)) return bp_fx_hr(hr);
    memcpy(m.pData, bytes, 64);
    ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)*cb, 0);
    return BP_OK;
}

static BpErr bp_fx_compile(BpWinDisplay *d, BpWinFx *fx, const char *src, size_t len) {
    uint64_t hash = bp_fx_hash(src, len);
    AcquireSRWLockExclusive(&fx->lock);
    if (fx->hash == hash && fx->vs && fx->fs) { ReleaseSRWLockExclusive(&fx->lock); return BP_OK; }
    ID3DBlob *vb = NULL, *fb = NULL;
    BpErr err = BP_ERR_COMPILE_FAILED;
    if (len <= 1024u * 1024u) {
        vb = bp_win_compile_blob(src, len, "fx_vs", "vs_5_0");
        fb = bp_win_compile_blob(src, len, "fx_fs", "ps_5_0");
    }
    ID3D11VertexShader *vs = NULL; ID3D11PixelShader *fs = NULL;
    HRESULT hr = vb && fb ? S_OK : E_FAIL;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateVertexShader(d->device, vb->lpVtbl->GetBufferPointer(vb), vb->lpVtbl->GetBufferSize(vb), NULL, &vs);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(d->device, fb->lpVtbl->GetBufferPointer(fb), fb->lpVtbl->GetBufferSize(fb), NULL, &fs);
    if (vb) ID3D10Blob_Release(vb);
    if (fb) ID3D10Blob_Release(fb);
    if (SUCCEEDED(hr)) {
        if (fx->vs) ID3D11VertexShader_Release(fx->vs);
        if (fx->fs) ID3D11PixelShader_Release(fx->fs);
        fx->vs = vs; fx->fs = fs; fx->hash = hash; err = BP_OK;
    } else {
        if (vs) ID3D11VertexShader_Release(vs);
        if (fs) ID3D11PixelShader_Release(fs);
    }
    ReleaseSRWLockExclusive(&fx->lock);
    return err;
}

bool bp_win_fx_is_active(const BpWinFx *fx) {
    if (!fx) return false;
    float v[16];
    memcpy(v, fx->params, 64);
    return v[0] > 0.5f || v[4] > 0.5f || v[5] > 0.0001f || v[6] > 0.0001f || v[7] > 0.0001f
        || fabsf(v[11] - 1.0f) > 0.0001f || fabsf(v[12] - 1.0f) > 0.0001f
        || fabsf(v[13] - 1.0f) > 0.0001f || fabsf(v[14] - 1.0f) > 0.0001f;
}

bool bp_win_fx_has_grain(const BpWinFx *fx) {
    if (!fx) return false;
    float v[16];
    memcpy(v, fx->params, 64);
    return v[7] > 0.0001f;
}

void bp_win_fx_clear(BpWinDisplay *d) {
    if (!d) return;
    BpWinFx *fx = d->fx; d->fx = NULL;
    if (!fx) return;
    if (fx->vs) ID3D11VertexShader_Release(fx->vs);
    if (fx->fs) ID3D11PixelShader_Release(fx->fs);
    if (fx->frame_cb) ID3D11Buffer_Release(fx->frame_cb);
    if (fx->params_cb) ID3D11Buffer_Release(fx->params_cb);
    if (fx->sampler) ID3D11SamplerState_Release(fx->sampler);
    free(fx);
}

BpErr bp_win_fx_attach(BpWinDisplay *d, const char *src, size_t len, const uint8_t *params, size_t plen) {
    if (!d || !d->device || !d->context || !src || !len || len > 1024u * 1024u) return BP_ERR_INVALID_ARG;
    if (params ? plen != 64u : plen != 0u) return BP_ERR_INVALID_ARG;
    bool created_new = d->fx == NULL;
    if (created_new) { d->fx = calloc(1, sizeof(*d->fx)); if (d->fx) { InitializeSRWLock(&d->fx->lock); bp_fx_default_params(d->fx->params); } }
    BpWinFx *fx = d->fx;
    if (!fx) return BP_ERR_INTERNAL;
    BpErr err = bp_fx_compile(d, fx, src, len);
    if (err != BP_OK) { if (created_new) bp_win_fx_clear(d); return err; }
    if (!fx->frame_cb || !fx->params_cb) {
        err = bp_fx_cb(d->device, d->context, &fx->frame_cb, fx->params, 64);
        BpErr pe = bp_fx_cb(d->device, d->context, &fx->params_cb, fx->params, 64);
        if (err == BP_OK) err = pe;
        if (err != BP_OK) { if (created_new) bp_win_fx_clear(d); return err; }
    }
    if (!fx->sampler) {
        D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR, .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP,
            .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP, .ComparisonFunc = D3D11_COMPARISON_NEVER, .MaxAnisotropy = 1 };
        HRESULT hr = ID3D11Device_CreateSamplerState(d->device, &sd, &fx->sampler);
        if (FAILED(hr)) { if (created_new) bp_win_fx_clear(d); return bp_fx_hr(hr); }
    }
    return params ? bp_win_fx_update_params(d, params, plen) : bp_win_fx_update_params(d, NULL, 0);
}

BpErr bp_win_fx_update_params(BpWinDisplay *d, const uint8_t *params, size_t len) {
    if (!d || !d->fx || (params ? len != 64u : len != 0u)) return BP_ERR_INVALID_ARG;
    BpWinFx *fx = d->fx;
    AcquireSRWLockExclusive(&fx->lock);
    if (params) memcpy(fx->params, params, 64);
    else if (!fx->hash) bp_fx_default_params(fx->params);
    BpErr err = bp_fx_cb(d->device, d->context, &fx->params_cb, fx->params, 64);
    ReleaseSRWLockExclusive(&fx->lock);
    return err;
}

BpErr bp_win_fx_ensure_rt(BpWinDisplay *d) {
    if (!d || !d->device || !d->width || !d->height) return BP_ERR_INVALID_ARG;
    if (d->fx_rt_tex && d->fx_rt && d->fx_rt_srv) return BP_OK;
    if (d->fx_rt) { ID3D11RenderTargetView_Release(d->fx_rt); d->fx_rt = NULL; }
    if (d->fx_rt_srv) { ID3D11ShaderResourceView_Release(d->fx_rt_srv); d->fx_rt_srv = NULL; }
    if (d->fx_rt_tex) { ID3D11Texture2D_Release(d->fx_rt_tex); d->fx_rt_tex = NULL; }
    D3D11_TEXTURE2D_DESC td = { d->width, d->height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1,0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    HRESULT hr = ID3D11Device_CreateTexture2D(d->device, &td, NULL, &d->fx_rt_tex);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(d->device, (ID3D11Resource *)d->fx_rt_tex, NULL, &d->fx_rt);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(d->device, (ID3D11Resource *)d->fx_rt_tex, NULL, &d->fx_rt_srv);
    if (FAILED(hr)) {
        if (d->fx_rt) { ID3D11RenderTargetView_Release(d->fx_rt); d->fx_rt = NULL; }
        if (d->fx_rt_srv) { ID3D11ShaderResourceView_Release(d->fx_rt_srv); d->fx_rt_srv = NULL; }
        if (d->fx_rt_tex) { ID3D11Texture2D_Release(d->fx_rt_tex); d->fx_rt_tex = NULL; }
    }
    return bp_fx_hr(hr);
}

static BpErr bp_fx_bind_pass(BpWinDisplay *d, BpWinFx *fx, ID3D11VertexShader *vs, ID3D11PixelShader *fs,
    ID3D11RenderTargetView *rtv, ID3D11ShaderResourceView *srv, float time_sec) {
    BpFxFrame frame = { (float)d->width, (float)d->height, time_sec, 0, .5f, .5f, 1, 0 };
    BpErr err = bp_fx_cb(d->device, d->context, &fx->frame_cb, &frame, sizeof(frame));
    if (err != BP_OK) return err;
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &rtv, NULL);
    ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
    ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
    ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(d->context, vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(d->context, fs, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &fx->frame_cb);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &fx->frame_cb);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 1, 1, &fx->params_cb);
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &srv);
    ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &fx->sampler);
    ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
    ID3D11DeviceContext_Draw(d->context, 3, 0);
    ID3D11ShaderResourceView *null_srv = NULL;
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &null_srv);
    return BP_OK;
}

BpErr bp_win_fx_draw(BpWinDisplay *d, ID3D11ShaderResourceView *input, float time_sec) {
    if (!d || !d->fx || !input || !d->rtv) return BP_ERR_INVALID_ARG;
    return bp_fx_bind_pass(d, d->fx, d->fx->vs, d->fx->fs, d->rtv, input, time_sec);
}

static HRESULT bp_fx_device(ID3D11Device **dev, ID3D11DeviceContext **ctx) {
    const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT; D3D_FEATURE_LEVEL level;
    const char *force_warp = getenv("BP_FX_FORCE_WARP");
    if (force_warp && *force_warp) return D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2, D3D11_SDK_VERSION, dev, &level, ctx);
    HRESULT hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2, D3D11_SDK_VERSION, dev, &level, ctx);
    if (FAILED(hr)) hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2, D3D11_SDK_VERSION, dev, &level, ctx);
    return hr;
}

BpErr bp_host_render_image_fx_png(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len, float time_sec, const char *out_png_path) {
    if (!rgba || !out_png_path || !out_png_path[0] || (!fx_src && fx_len) || width <= 0 || height <= 0 ||
        (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM ||
        (fx_params ? fx_params_len != 64u : fx_params_len != 0u)) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row || rgba_len < row * (size_t)height || row * (size_t)height > 256u * 1024u * 1024u) return BP_ERR_INVALID_ARG;
    if (!fx_len || !fx_params) return bp_win_write_png_rgba(rgba, width, height, out_png_path) ? BP_OK : BP_ERR_IO;
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL;
    if (FAILED(bp_fx_device(&dev, &ctx))) return BP_ERR_DEVICE_LOST;
    BpWinDisplay d = {0}; d.device = dev; d.context = ctx; d.width = (UINT)width; d.height = (UINT)height;
    ID3D11Texture2D *input = NULL, *staging = NULL; ID3D11ShaderResourceView *srv = NULL;
    uint8_t *pixels = NULL; BpErr err = BP_OK;
    D3D11_RASTERIZER_DESC rd = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE, .DepthClipEnable = TRUE };
    HRESULT hr = ID3D11Device_CreateRasterizerState(dev, &rd, &d.rasterizer);
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1,0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { rgba, (UINT)row, 0 };
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateTexture2D(dev, &td, &init, &input);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(dev, (ID3D11Resource *)input, NULL, &srv);
    if (SUCCEEDED(hr)) err = bp_win_fx_attach(&d, fx_src, fx_len, fx_params, fx_params_len);
    if (SUCCEEDED(hr)) {
        td.Usage = D3D11_USAGE_DEFAULT; td.BindFlags = D3D11_BIND_RENDER_TARGET;
        hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &d.fx_rt_tex);
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(dev, (ID3D11Resource *)d.fx_rt_tex, NULL, &d.rtv);
    }
    if (err == BP_OK && SUCCEEDED(hr)) err = bp_win_fx_draw(&d, srv, time_sec);
    if (err == BP_OK && SUCCEEDED(hr)) {
        td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &staging);
        if (SUCCEEDED(hr)) {
            ID3D11DeviceContext_CopyResource(ctx, (ID3D11Resource *)staging, (ID3D11Resource *)d.fx_rt_tex);
            D3D11_MAPPED_SUBRESOURCE m;
            if (SUCCEEDED(ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &m))) {
                pixels = malloc(row * (size_t)height);
                if (pixels) for (int32_t y = 0; y < height; y++) memcpy(pixels + (size_t)y * row, (uint8_t *)m.pData + (size_t)y * m.RowPitch, row);
                else err = BP_ERR_INTERNAL;
                ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)staging, 0);
            } else err = BP_ERR_IO;
        } else err = BP_ERR_IO;
    } else if (err == BP_OK) err = bp_fx_hr(hr);
    if (err == BP_OK) {
        size_t n = strlen(out_png_path); char *tmp = malloc(n + 64);
        if (!tmp) err = BP_ERR_INTERNAL;
        else {
            LONG seq = InterlockedIncrement(&g_fx_tmp_seq);
            snprintf(tmp, n + 64, "%s.%lu.%llu.%ld.tmp", out_png_path, (unsigned long)GetCurrentProcessId(),
                (unsigned long long)GetTickCount64(), (long)seq);
            wchar_t *a = bp_win_utf8_to_wide(tmp), *b = bp_win_utf8_to_wide(out_png_path);
            HANDLE h = a ? CreateFileW(a, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT, NULL) : INVALID_HANDLE_VALUE;
            if (h == INVALID_HANDLE_VALUE || !b) err = BP_ERR_IO;
            else {
                CloseHandle(h);
                if (!bp_win_write_png_rgba(pixels, width, height, tmp) ||
                    !MoveFileExW(a, b, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
                    DeleteFileW(a);
                    err = BP_ERR_IO;
                }
            }
            free(a); free(b); free(tmp);
        }
    }
    free(pixels); bp_win_fx_clear(&d);
    if (d.rtv) ID3D11RenderTargetView_Release(d.rtv);
    if (d.fx_rt) ID3D11RenderTargetView_Release(d.fx_rt);
    if (d.fx_rt_tex) ID3D11Texture2D_Release(d.fx_rt_tex);
    if (srv) ID3D11ShaderResourceView_Release(srv);
    if (input) ID3D11Texture2D_Release(input);
    if (staging) ID3D11Texture2D_Release(staging);
    if (d.rasterizer) ID3D11RasterizerState_Release(d.rasterizer);
    if (ctx) ID3D11DeviceContext_Release(ctx);
    if (dev) ID3D11Device_Release(dev);
    return err;
}
