#include "bp_win_private.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_MAX_CB_BYTES 65536u
#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)

static const char k_frame_hlsl[] =
    "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n";

const char bp_win_k_image_hlsl[] =
    "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n"
    "cbuffer Image : register(b1) { float width; float height; float mode; float image_pad; };\n"
    "Texture2D tex : register(t0); SamplerState samp : register(s0);\n"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n"
    "VOut shader_vs(uint id : SV_VertexID) { "
    "float2 p = float2((id == 1) ? 3.0 : -1.0, (id == 2) ? 3.0 : -1.0); VOut o; "
    "o.pos = float4(p, 0, 1); o.uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5); return o; }\n"
    "float4 shader_fs(VOut i) : SV_Target0 { float2 uv = i.uv; float r = (res_x / res_y) / (width / height); "
    "if (mode < 0.5) { if (r > 1.0) uv.y = (uv.y - 0.5) / r + 0.5; else uv.x = (uv.x - 0.5) * r + 0.5; } "
    "else if (mode < 1.5) { if (r > 1.0) { float s = 1.0 / r; "
    "if (uv.x < 0.5 - s * 0.5 || uv.x > 0.5 + s * 0.5) return float4(0, 0, 0, 1); "
    "uv.x = (uv.x - 0.5) / s + 0.5; } "
    "else { float s = r; if (uv.y < 0.5 - s * 0.5 || uv.y > 0.5 + s * 0.5) return float4(0, 0, 0, 1); "
    "uv.y = (uv.y - 0.5) / s + 0.5; } } return tex.Sample(samp, uv); }\n";

size_t bp_win_k_image_hlsl_len(void) { return sizeof(bp_win_k_image_hlsl) - 1u; }

static bool bp_win_has_frame(const char *src, size_t len) {
    const char needle[] = "cbuffer Frame";
    if (len < sizeof(needle) - 1u) return false;
    for (size_t i = 0; i + sizeof(needle) - 1u <= len; i++)
        if (!memcmp(src + i, needle, sizeof(needle) - 1u)) return true;
    return false;
}

BpErr bp_win_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ||
        hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR) return BP_ERR_DEVICE_LOST;
    if (hr == E_INVALIDARG) return BP_ERR_INVALID_ARG;
    if (hr == E_OUTOFMEMORY) return BP_ERR_INTERNAL;
    return BP_ERR_IO;
}

BpErr bp_win_check_device(BpWinDisplay *d) {
    if (!d) return BP_ERR_INVALID_ARG;
    if (d->device_lost || !d->context) { d->device_lost = true; return BP_ERR_DEVICE_LOST; }
    ID3D11Device *dev = NULL;
    ID3D11DeviceContext_GetDevice(d->context, &dev);
    HRESULT hr = dev ? ID3D11Device_GetDeviceRemovedReason(dev) : E_POINTER;
    if (dev) ID3D11Device_Release(dev);
    BpErr err = bp_win_hr(hr);
    if (err == BP_ERR_DEVICE_LOST) d->device_lost = true;
    return err;
}

static size_t bp_win_cb_aligned(size_t bytes) {
    size_t size = (bytes + 15u) & ~(size_t)15u;
    return size < 16u ? 16u : size;
}

ID3D11Buffer *bp_win_cbuffer(ID3D11Device *dev, size_t bytes, size_t *out_cap) {
    size_t size = bp_win_cb_aligned(bytes);
    if (size > BP_MAX_CB_BYTES) return NULL;
    D3D11_BUFFER_DESC desc = { (UINT)size, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    ID3D11Buffer *buffer = NULL;
    if (FAILED(ID3D11Device_CreateBuffer(dev, &desc, NULL, &buffer))) return NULL;
    if (out_cap) *out_cap = size;
    return buffer;
}

BpErr bp_win_set_cb(ID3D11DeviceContext *ctx, ID3D11Buffer *buffer, size_t cap, const void *data, size_t bytes) {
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
void bp_win_shader_rebind(BpWinShaderRenderer *r, BpWinDisplay *d) {
    if (r) { r->display = d; r->context = d ? d->context : NULL; }
}

void bp_win_shader_destroy(BpWinShaderRenderer *renderer) {
    if (!renderer) return;
    if (renderer->context) {
        ID3D11Buffer *nb[2] = { NULL, NULL };
        ID3D11ShaderResourceView *ns = NULL;
        ID3D11SamplerState *nsamp = NULL;
        ID3D11DeviceContext_VSSetShader(renderer->context, NULL, NULL, 0);
        ID3D11DeviceContext_PSSetShader(renderer->context, NULL, NULL, 0);
        ID3D11DeviceContext_VSSetConstantBuffers(renderer->context, 0, 1, nb);
        ID3D11DeviceContext_PSSetConstantBuffers(renderer->context, 0, 2, nb);
        ID3D11DeviceContext_PSSetShaderResources(renderer->context, 0, 1, &ns);
        ID3D11DeviceContext_PSSetSamplers(renderer->context, 0, 1, &nsamp);
    }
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
        BpErr fail = (!vs_blob || !fs_blob) ? BP_ERR_COMPILE_FAILED : BP_ERR_INTERNAL;
        if (vs_blob) ID3D10Blob_Release(vs_blob);
        if (fs_blob) ID3D10Blob_Release(fs_blob);
        bp_win_shader_destroy(r);
        return fail;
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
    if (!renderer || !renderer->display || !renderer->display->device || !renderer->context ||
        renderer->kind != BP_MODE_SHADER || (!params && params_len) || params_len > BP_MAX_CB_BYTES)
        return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(renderer->display);
    if (err != BP_OK) return err;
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
    err = bp_win_set_cb(renderer->context, renderer->params_cb, renderer->params_cap, src, params_len ? params_len : 16u);
    if (err == BP_ERR_DEVICE_LOST) renderer->display->device_lost = true;
    return err;
}

BpErr bp_win_shader_set_image_scale(BpWinShaderRenderer *renderer, int32_t scale_mode) {
    if (!renderer || !renderer->display || !renderer->context || renderer->kind != BP_MODE_IMAGE ||
        scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH)
        return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(renderer->display);
    if (err != BP_OK) return err;
    float image_params[4] = { (float)renderer->img_w, (float)renderer->img_h, (float)scale_mode, 0.0f };
    err = bp_win_set_cb(renderer->context, renderer->params_cb, renderer->params_cap, image_params, sizeof(image_params));
    if (err == BP_ERR_DEVICE_LOST) renderer->display->device_lost = true;
    if (err == BP_OK) renderer->display->image_dirty = true;
    return err;
}

BpErr bp_win_shader_draw_to(BpWinShaderRenderer *renderer, float time_sec, ID3D11RenderTargetView *target) {
    if (!renderer || !renderer->display) return BP_ERR_INVALID_ARG;
    BpWinDisplay *d = renderer->display;
    BpErr err = bp_win_check_device(d);
    if (err != BP_OK) return err;
    if (!target || !d->width || !d->height) return BP_ERR_INVALID_ARG;
    BpShaderFrame frame = { (float)d->width, (float)d->height, time_sec,
        bp_win_display_dpr(d),
        0.5f, 0.5f, 0.0f, 0.0f };
    err = bp_win_set_cb(d->context, renderer->frame_cb, sizeof(BpShaderFrame), &frame, sizeof(frame));
    if (err != BP_OK) { if (err == BP_ERR_DEVICE_LOST) d->device_lost = true; return err; }
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11RenderTargetView *rtv = target;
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
    ID3D11ShaderResourceView *null_srv = NULL;
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &null_srv);
    return BP_OK;
}

BpErr bp_win_shader_draw(BpWinShaderRenderer *renderer, float time_sec) {
    if (!renderer || !renderer->display) return BP_ERR_INVALID_ARG;
    BpWinDisplay *d = renderer->display;
    if (d->fx && bp_win_fx_is_active(d->fx)) {
        BpErr err = bp_win_fx_ensure_rt(d);
        if (err != BP_OK) return err;
        err = bp_win_shader_draw_to(renderer, time_sec, d->fx_rt);
        if (err != BP_OK) return err;
        return bp_win_fx_draw(d, d->fx_rt_srv, time_sec);
    }
    if (d->fx_rt_tex || d->fx_rt || d->fx_rt_srv) bp_win_fx_release_rt(d);
    return bp_win_shader_draw_to(renderer, time_sec, d->rtv);
}

BpErr bp_win_render_scene_png(const char *path, const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len, float time_sec, int32_t width, int32_t height,
    const char *out_png_path) {
    if (!path || !out_png_path || width <= 0 || height <= 0 || (UINT)width > BP_WIN_MAX_TEXTURE_DIM ||
        (UINT)height > BP_WIN_MAX_TEXTURE_DIM || (uint64_t)width * (uint64_t)height * 4u > 256u * 1024u * 1024u ||
        (fx_params ? (fx_params_len != 64u && fx_params_len != 256u) : fx_params_len != 0u)) return BP_ERR_INVALID_ARG;
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL;
    if (FAILED(bp_fx_device(&dev, &ctx))) return BP_ERR_DEVICE_LOST;
    BpWinDisplay d = {0}; d.device = dev; d.context = ctx; d.width = (UINT)width; d.height = (UINT)height;
    d.render_scale = 1.0f; d.monitor.scale_milli = 1000;
    D3D11_RASTERIZER_DESC rd = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE, .DepthClipEnable = TRUE };
    HRESULT hr = ID3D11Device_CreateRasterizerState(dev, &rd, &d.rasterizer);
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1,0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0 };
    ID3D11Texture2D *target = NULL, *staging = NULL; BpWinSceneRenderer *scene = NULL;
    uint8_t *pixels = NULL; BpErr err = BP_OK;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &target);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(dev, (ID3D11Resource *)target, NULL, &d.rtv);
    if (SUCCEEDED(hr)) err = bp_win_scene_attach(&d, path, &scene);
    if (SUCCEEDED(hr) && err == BP_OK && fx_len) err = bp_win_fx_attach(&d, fx_src, fx_len, fx_params, fx_params_len);
    if (SUCCEEDED(hr) && err == BP_OK && fx_len) err = bp_win_fx_ensure_rt(&d);
    if (SUCCEEDED(hr) && err == BP_OK) err = bp_win_scene_draw(scene, time_sec);
    ID3D11Texture2D *read_tex = target;
    if (err == BP_OK && SUCCEEDED(hr)) {
        td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &staging);
        if (SUCCEEDED(hr)) {
            ID3D11DeviceContext_CopyResource(ctx, (ID3D11Resource *)staging, (ID3D11Resource *)read_tex);
            D3D11_MAPPED_SUBRESOURCE m;
            hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &m);
            if (SUCCEEDED(hr)) {
                size_t row = (size_t)width * 4u;
                if (!m.pData || (size_t)m.RowPitch < row) err = BP_ERR_IO;
                else {
                    pixels = (uint8_t *)malloc(row * (size_t)height);
                    if (pixels) for (int32_t y = 0; y < height; y++)
                        memcpy(pixels + (size_t)y * row, (uint8_t *)m.pData + (size_t)y * m.RowPitch, row);
                    else err = BP_ERR_INTERNAL;
                }
                ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)staging, 0);
            } else err = bp_fx_hr(hr);
        } else err = bp_fx_hr(hr);
    } else if (err == BP_OK) err = bp_fx_hr(hr);
    if (err == BP_OK) err = bp_win_write_png_atomic(pixels, width, height, out_png_path);
    free(pixels); bp_win_scene_destroy(scene); bp_win_fx_clear(&d);
    bp_win_fx_release_rt(&d);
    if (ctx) ID3D11DeviceContext_ClearState(ctx);
    if (d.rtv) ID3D11RenderTargetView_Release(d.rtv);
    if (target) ID3D11Texture2D_Release(target); if (staging) ID3D11Texture2D_Release(staging);
    if (d.rasterizer) ID3D11RasterizerState_Release(d.rasterizer);
    if (ctx) ID3D11DeviceContext_Release(ctx); if (dev) ID3D11Device_Release(dev);
    return err;
}

BpErr bp_win_image_draw_time(BpWinDisplay *display, float time_sec) {
    if (!display || !display->shader || display->shader->kind != BP_MODE_IMAGE) return BP_ERR_INVALID_ARG;
    return bp_win_shader_draw(display->shader, time_sec);
}

BpErr bp_win_image_draw(BpWinDisplay *display) {
    return bp_win_image_draw_time(display, 0.0f);
}

BpErr bp_win_display_tick(BpWinDisplay *display, float time_sec) {
    if (!display) return BP_ERR_INVALID_ARG;
    if (display->media) return bp_win_media_draw(display->media, time_sec, NULL);
    if (display->shader) return bp_win_shader_draw(display->shader, time_sec);
    if (display->image) return bp_win_image_draw(display);
    return BP_OK;
}
