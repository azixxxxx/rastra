#include "bp_win_internal.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_MAX_CB_BYTES 65536u
#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)

struct BpWinShaderRenderer {
    BpWinDisplay *display;
    ID3D11DeviceContext *context;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11Buffer *frame_cb;
    ID3D11Buffer *params_cb;
    size_t params_cap;
    int32_t img_w;
    int32_t img_h;
    uint32_t kind;
};

static const char k_frame_hlsl[] =
    "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n";

static const char k_image_hlsl[] =
    "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n"
    "cbuffer Image : register(b1) { float width; float height; float mode; float image_pad; };\n"
    "Texture2D tex : register(t0); SamplerState samp : register(s0);\n"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n"
    "VOut shader_vs(uint id : SV_VertexID) { float2 p = float2((id == 1) ? 3.0 : -1.0, (id == 2) ? 3.0 : -1.0); VOut o; o.pos = float4(p, 0, 1); o.uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5); return o; }\n"
    "float4 shader_fs(VOut i) : SV_Target0 { float2 uv = i.uv; float r = (res_x / res_y) / (width / height); "
    "if (mode < 0.5) { if (r > 1.0) uv.y = (uv.y - 0.5) / r + 0.5; else uv.x = (uv.x - 0.5) * r + 0.5; } "
    "else if (mode < 1.5) { if (r > 1.0) { float s = 1.0 / r; if (uv.x < 0.5 - s * 0.5 || uv.x > 0.5 + s * 0.5) return float4(0, 0, 0, 1); uv.x = (uv.x - 0.5) / s + 0.5; } "
    "else { float s = r; if (uv.y < 0.5 - s * 0.5 || uv.y > 0.5 + s * 0.5) return float4(0, 0, 0, 1); uv.y = (uv.y - 0.5) / s + 0.5; } } return tex.Sample(samp, uv); }\n";

static bool bp_win_has_frame(const char *src, size_t len) {
    const char needle[] = "cbuffer Frame";
    if (len < sizeof(needle) - 1u) return false;
    for (size_t i = 0; i + sizeof(needle) - 1u <= len; i++)
        if (!memcmp(src + i, needle, sizeof(needle) - 1u)) return true;
    return false;
}

static BpErr bp_win_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) return BP_ERR_DEVICE_LOST;
    if (hr == E_INVALIDARG) return BP_ERR_INVALID_ARG;
    if (hr == E_OUTOFMEMORY) return BP_ERR_INTERNAL;
    return BP_ERR_IO;
}

static BpErr bp_win_check_device(BpWinDisplay *d) {
    if (d->device_lost) return BP_ERR_DEVICE_LOST;
    ID3D11Device *dev = NULL;
    ID3D11DeviceContext_GetDevice(d->context, &dev);
    HRESULT hr = dev ? ID3D11Device_GetDeviceRemovedReason(dev) : E_POINTER;
    if (dev) ID3D11Device_Release(dev);
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) d->device_lost = true;
    return bp_win_hr(hr);
}

static size_t bp_win_cb_aligned(size_t bytes) {
    size_t size = (bytes + 15u) & ~(size_t)15u;
    return size < 16u ? 16u : size;
}

static ID3D11Buffer *bp_win_cbuffer(ID3D11Device *dev, size_t bytes, size_t *out_cap) {
    size_t size = bp_win_cb_aligned(bytes);
    if (size > BP_MAX_CB_BYTES) return NULL;
    D3D11_BUFFER_DESC desc = { (UINT)size, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    ID3D11Buffer *buffer = NULL;
    if (FAILED(ID3D11Device_CreateBuffer(dev, &desc, NULL, &buffer))) return NULL;
    if (out_cap) *out_cap = size;
    return buffer;
}

static BpErr bp_win_set_cb(ID3D11DeviceContext *ctx, ID3D11Buffer *buffer, size_t cap, const void *data, size_t bytes) {
    size_t zero = bp_win_cb_aligned(bytes);
    if (zero > cap) return BP_ERR_INVALID_ARG;
    D3D11_MAPPED_SUBRESOURCE mapped;
    HRESULT hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mapped);
    if (FAILED(hr)) return bp_win_hr(hr);
    memset(mapped.pData, 0, zero);
    if (data && bytes) memcpy(mapped.pData, data, bytes);
    ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)buffer, 0);
    return BP_OK;
}

void bp_win_shader_set_paused(BpWinShaderRenderer *renderer, bool paused) { (void)renderer; (void)paused; }
void bp_win_shader_rebind(BpWinShaderRenderer *r, BpWinDisplay *d) { if (r) r->display = d; }

void bp_win_shader_destroy(BpWinShaderRenderer *renderer) {
    if (!renderer) return;
    if (renderer->vs) ID3D11VertexShader_Release(renderer->vs);
    if (renderer->fs) ID3D11PixelShader_Release(renderer->fs);
    if (renderer->frame_cb) ID3D11Buffer_Release(renderer->frame_cb);
    if (renderer->params_cb) ID3D11Buffer_Release(renderer->params_cb);
    free(renderer);
}

BpErr bp_win_shader_attach(BpWinDisplay *display, const char *source, size_t source_len,
    const uint8_t *params, size_t params_len, BpWinShaderRenderer **out) {
    if (out) *out = NULL;
    if (!display || !display->device || !display->context || !source || source_len == 0 ||
        source_len > BP_MAX_CACHE_BYTES || (!params && params_len) || params_len > BP_MAX_CB_BYTES)
        return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(display);
    if (err != BP_OK) return err;
    size_t prefix = bp_win_has_frame(source, source_len) ? 0u : sizeof(k_frame_hlsl) - 1u;
    if (source_len > SIZE_MAX - prefix - 1u) return BP_ERR_INVALID_ARG;
    char *full = (char *)malloc(prefix + source_len + 1u);
    if (!full) return BP_ERR_INTERNAL;
    memcpy(full, k_frame_hlsl, prefix);
    memcpy(full + prefix, source, source_len);
    full[prefix + source_len] = '\0';
    ID3DBlob *vs_blob = bp_win_compile_blob(full, prefix + source_len, "shader_vs", "vs_5_0");
    ID3DBlob *fs_blob = bp_win_compile_blob(full, prefix + source_len, "shader_fs", "ps_5_0");
    free(full);
    BpWinShaderRenderer *r = (BpWinShaderRenderer *)calloc(1, sizeof(*r));
    if (!vs_blob || !fs_blob || !r) {
        if (vs_blob) ID3D10Blob_Release(vs_blob);
        if (fs_blob) ID3D10Blob_Release(fs_blob);
        bp_win_shader_destroy(r);
        return BP_ERR_COMPILE_FAILED;
    }
    r->kind = BP_MODE_SHADER; r->display = display; r->context = display->context;
    HRESULT hr = ID3D11Device_CreateVertexShader(display->device, vs_blob->lpVtbl->GetBufferPointer(vs_blob),
        vs_blob->lpVtbl->GetBufferSize(vs_blob), NULL, &r->vs);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(display->device, fs_blob->lpVtbl->GetBufferPointer(fs_blob),
        fs_blob->lpVtbl->GetBufferSize(fs_blob), NULL, &r->fs);
    ID3D10Blob_Release(vs_blob); ID3D10Blob_Release(fs_blob);
    size_t frame_cap = 0;
    r->frame_cb = bp_win_cbuffer(display->device, sizeof(BpShaderFrame), &frame_cap);
    r->params_cb = bp_win_cbuffer(display->device, params_len ? params_len : 16u, &r->params_cap);
    if (FAILED(hr) || !r->frame_cb || !r->params_cb) {
        bp_win_shader_destroy(r);
        return FAILED(hr) ? bp_win_hr(hr) : BP_ERR_INTERNAL;
    }
    uint8_t empty[16] = {0};
    const void *src_p = (params && params_len) ? (const void *)params : (const void *)empty;
    err = bp_win_set_cb(display->context, r->params_cb, r->params_cap, src_p, params_len ? params_len : 16u);
    if (err != BP_OK) { bp_win_shader_destroy(r); return err; }
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->shader = r;
    bp_win_display_bind_swapchain_root(display);
    if (out) *out = r;
    return BP_OK;
}

BpErr bp_win_shader_update_params(BpWinShaderRenderer *renderer, const uint8_t *params, size_t params_len) {
    if (!renderer || !renderer->display || !renderer->display->device ||
        renderer->kind != BP_MODE_SHADER || (!params && params_len) || params_len > BP_MAX_CB_BYTES)
        return BP_ERR_INVALID_ARG;
    size_t need = bp_win_cb_aligned(params_len ? params_len : 16u);
    if (need > renderer->params_cap) {
        size_t new_cap = 0;
        ID3D11Buffer *next = bp_win_cbuffer(renderer->display->device, need, &new_cap);
        if (!next) return BP_ERR_INTERNAL;
        if (renderer->params_cb) ID3D11Buffer_Release(renderer->params_cb);
        renderer->params_cb = next;
        renderer->params_cap = new_cap;
    }
    uint8_t empty[16] = {0};
    const void *src = (params && params_len) ? (const void *)params : (const void *)empty;
    return bp_win_set_cb(renderer->context, renderer->params_cb, renderer->params_cap, src, params_len ? params_len : 16u);
}

BpErr bp_win_shader_set_image_scale(BpWinShaderRenderer *renderer, int32_t scale_mode) {
    if (!renderer || renderer->kind != BP_MODE_IMAGE || scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH)
        return BP_ERR_INVALID_ARG;
    float image_params[4] = { (float)renderer->img_w, (float)renderer->img_h, (float)scale_mode, 0.0f };
    BpErr err = bp_win_set_cb(renderer->context, renderer->params_cb, renderer->params_cap, image_params, sizeof(image_params));
    if (err == BP_OK && renderer->display) renderer->display->image_dirty = true;
    return err;
}

BpErr bp_win_shader_draw(BpWinShaderRenderer *renderer, float time_sec) {
    if (!renderer || !renderer->display) return BP_ERR_INVALID_ARG;
    BpWinDisplay *d = renderer->display;
    BpErr err = bp_win_check_device(d);
    if (err != BP_OK) return err;
    if (!d->rtv) return BP_ERR_INVALID_ARG;
    BpShaderFrame frame = { (float)d->width, (float)d->height, time_sec,
        (d->monitor.scale_milli > 0 ? (float)d->monitor.scale_milli / 1000.0f : 1.0f) * (d->render_scale > 0 ? d->render_scale : 1.0f),
        0.5f, 0.5f, 0.0f, 0.0f };
    err = bp_win_set_cb(d->context, renderer->frame_cb, sizeof(BpShaderFrame), &frame, sizeof(frame));
    if (err != BP_OK) return err;
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11RenderTargetView *rtv = d->rtv;
    ID3D11ShaderResourceView *srv = renderer->kind == BP_MODE_IMAGE ? d->image_srv : NULL;
    ID3D11SamplerState *sampler = renderer->kind == BP_MODE_IMAGE ? d->sampler : NULL;
    ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &rtv, NULL);
    ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
    ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
    ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(d->context, renderer->vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(d->context, renderer->fs, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &renderer->frame_cb);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &renderer->frame_cb);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 1, 1, &renderer->params_cb);
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &srv);
    ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &sampler);
    ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
    ID3D11DeviceContext_Draw(d->context, 3, 0);
    return BP_OK;
}

void bp_win_image_clear(BpWinDisplay *display) {
    if (!display) return;
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv);
    if (display->image) ID3D11Texture2D_Release(display->image);
    display->image_srv = NULL; display->image = NULL;
    if (display->shader && display->shader->kind == BP_MODE_IMAGE) {
        bp_win_shader_destroy(display->shader);
        display->shader = NULL;
    }
}

BpErr bp_win_image_attach(BpWinDisplay *display, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode) {
    if (!display || !display->device || !display->context || !rgba || width <= 0 || height <= 0 ||
        (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM ||
        scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row || rgba_len < row * (size_t)height) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(display);
    if (err != BP_OK) return err;
    ID3D11Texture2D *tex = NULL; ID3D11ShaderResourceView *srv = NULL;
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { rgba, (UINT)row, 0 };
    HRESULT hr = ID3D11Device_CreateTexture2D(display->device, &td, &init, &tex);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(display->device, (ID3D11Resource *)tex, NULL, &srv);
    if (SUCCEEDED(hr) && !display->sampler) {
        D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR, .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP,
            .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP, .ComparisonFunc = D3D11_COMPARISON_NEVER, .MaxAnisotropy = 1 };
        hr = ID3D11Device_CreateSamplerState(display->device, &sd, &display->sampler);
    }
    ID3DBlob *vs_blob = NULL, *fs_blob = NULL; BpWinShaderRenderer *r = NULL;
    if (SUCCEEDED(hr)) {
        vs_blob = bp_win_compile_blob(k_image_hlsl, sizeof(k_image_hlsl) - 1u, "shader_vs", "vs_5_0");
        fs_blob = bp_win_compile_blob(k_image_hlsl, sizeof(k_image_hlsl) - 1u, "shader_fs", "ps_5_0");
        r = (BpWinShaderRenderer *)calloc(1, sizeof(*r));
        if (vs_blob && fs_blob && r) {
            r->kind = BP_MODE_IMAGE; r->display = display; r->context = display->context;
            r->img_w = width; r->img_h = height;
            hr = ID3D11Device_CreateVertexShader(display->device, vs_blob->lpVtbl->GetBufferPointer(vs_blob), vs_blob->lpVtbl->GetBufferSize(vs_blob), NULL, &r->vs);
            if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(display->device, fs_blob->lpVtbl->GetBufferPointer(fs_blob), fs_blob->lpVtbl->GetBufferSize(fs_blob), NULL, &r->fs);
        } else hr = E_OUTOFMEMORY;
    }
    if (vs_blob) ID3D10Blob_Release(vs_blob);
    if (fs_blob) ID3D10Blob_Release(fs_blob);
    if (SUCCEEDED(hr) && r) {
        size_t fcap = 0;
        r->frame_cb = bp_win_cbuffer(display->device, sizeof(BpShaderFrame), &fcap);
        r->params_cb = bp_win_cbuffer(display->device, 16u, &r->params_cap);
        float image_params[4] = { (float)width, (float)height, (float)scale_mode, 0.0f };
        if (r->frame_cb && r->params_cb) err = bp_win_set_cb(display->context, r->params_cb, r->params_cap, image_params, sizeof(image_params));
        else err = BP_ERR_INTERNAL;
    }
    if (err != BP_OK || FAILED(hr)) {
        bp_win_shader_destroy(r);
        if (srv) ID3D11ShaderResourceView_Release(srv);
        if (tex) ID3D11Texture2D_Release(tex);
        return err != BP_OK ? err : bp_win_hr(hr);
    }
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv);
    if (display->image) ID3D11Texture2D_Release(display->image);
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->image = tex; display->image_srv = srv; display->shader = r;
    display->scale_mode = scale_mode; display->image_dirty = true;
    bp_win_display_bind_swapchain_root(display);
    return BP_OK;
}

BpErr bp_win_image_draw(BpWinDisplay *display) {
    if (!display || !display->shader || display->shader->kind != BP_MODE_IMAGE) return BP_ERR_INVALID_ARG;
    return bp_win_shader_draw(display->shader, 0.0f);
}

BpErr bp_win_display_tick(BpWinDisplay *display, float time_sec) {
    if (!display) return BP_ERR_INVALID_ARG;
    if (display->media) return bp_win_media_draw(display->media);
    if (display->shader) return bp_win_shader_draw(display->shader, time_sec);
    if (display->image) return bp_win_image_draw(display);
    return BP_OK;
}
