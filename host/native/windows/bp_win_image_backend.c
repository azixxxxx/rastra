#include "bp_win_private.h"
#include <math.h>
#include <stdlib.h>
#include <string.h>

BpErr bp_win_upload_bc_immutable(BpWinDisplay *d, uint32_t format, const uint8_t *data,
    size_t len, int32_t width, int32_t height) {
    if (!d || !d->device || !d->context || !data || width <= 0 || height <= 0 ||
        (width % 4) || (height % 4) || (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM ||
        (format != DXGI_FORMAT_BC1_UNORM && format != DXGI_FORMAT_BC2_UNORM && format != DXGI_FORMAT_BC3_UNORM))
        return BP_ERR_INVALID_ARG;
    size_t blocks = format == DXGI_FORMAT_BC1_UNORM ? 8u : 16u;
    size_t expected = (size_t)(width / 4) * (size_t)(height / 4) * blocks;
    if (len != expected || expected > BP_HOST_MAX_ALLOC_BYTES) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(d);
    if (err != BP_OK) return err;
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, (DXGI_FORMAT)format,
        {1,0}, D3D11_USAGE_IMMUTABLE, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { data, (UINT)((size_t)(width / 4) * blocks), (UINT)expected };
    ID3D11Texture2D *texture = NULL; ID3D11ShaderResourceView *srv = NULL;
    HRESULT hr = ID3D11Device_CreateTexture2D(d->device, &td, &init, &texture);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(d->device, (ID3D11Resource *)texture, NULL, &srv);
    if (FAILED(hr)) {
        if (srv) ID3D11ShaderResourceView_Release(srv);
        if (texture) ID3D11Texture2D_Release(texture);
        return bp_win_hr(hr);
    }
    if (d->context && d->image_srv) {
        ID3D11ShaderResourceView *ns = NULL;
        ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &ns);
    }
    if (d->image_srv) ID3D11ShaderResourceView_Release(d->image_srv);
    if (d->image) ID3D11Texture2D_Release(d->image);
    d->image = texture; d->image_srv = srv; d->image_dirty = true;
    return BP_OK;
}

void bp_win_image_clear(BpWinDisplay *display) {
    if (!display) return;
    if (display->context && display->image_srv) {
        ID3D11ShaderResourceView *ns = NULL;
        ID3D11DeviceContext_PSSetShaderResources(display->context, 0, 1, &ns);
    }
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
        vs_blob = bp_win_compile_blob(bp_win_k_image_hlsl, bp_win_k_image_hlsl_len(), "shader_vs", "vs_5_0");
        fs_blob = bp_win_compile_blob(bp_win_k_image_hlsl, bp_win_k_image_hlsl_len(), "shader_fs", "ps_5_0");
        r = (BpWinShaderRenderer *)calloc(1, sizeof(*r));
        if (vs_blob && fs_blob && r) {
            r->kind = BP_MODE_IMAGE; r->display = display; r->context = display->context;
            r->img_w = width; r->img_h = height;
            hr = ID3D11Device_CreateVertexShader(display->device,
                vs_blob->lpVtbl->GetBufferPointer(vs_blob), vs_blob->lpVtbl->GetBufferSize(vs_blob), NULL, &r->vs);
            if (SUCCEEDED(hr)) {
                hr = ID3D11Device_CreatePixelShader(display->device,
                    fs_blob->lpVtbl->GetBufferPointer(fs_blob), fs_blob->lpVtbl->GetBufferSize(fs_blob), NULL, &r->fs);
            }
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
    if (display->context && display->image_srv) {
        ID3D11ShaderResourceView *ns = NULL;
        ID3D11DeviceContext_PSSetShaderResources(display->context, 0, 1, &ns);
    }
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv);
    if (display->image) ID3D11Texture2D_Release(display->image);
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->image = tex; display->image_srv = srv; display->shader = r;
    display->scale_mode = scale_mode; display->image_dirty = true;
    bp_win_display_bind_swapchain_root(display);
    return BP_OK;
}

static HRESULT bp_win_create_offscreen_device(ID3D11Device **device, ID3D11DeviceContext **context) {
    return bp_fx_device(device, context);
}

BpErr bp_host_render_shader_png(const char *msl_src, size_t msl_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, const char *out_png_path) {
    if (!msl_src || msl_len == 0 || msl_len > BP_HOST_MAX_SHADER_BYTES ||
        !out_png_path || out_png_path[0] == '\0' || (!params && params_len > 0) ||
        !isfinite(time_sec) || width <= 0 || height <= 0 ||
        (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM ||
        (uint64_t)width * (uint64_t)height > 67108864ULL) return BP_ERR_INVALID_ARG;
    if (msl_len >= 14u && msl_len < BP_WIN_MAX_PATH &&
        _strnicmp(msl_src + msl_len - 14u, ".bp-scene.json", 14u) == 0) {
        if (params_len > 0 && (params_len < 64u || params_len > 64u + BP_HOST_MAX_SHADER_BYTES)) {
            return BP_ERR_INVALID_ARG;
        }
        char scene_path[BP_WIN_MAX_PATH];
        memcpy(scene_path, msl_src, msl_len); scene_path[msl_len] = '\0';
        const uint8_t *fxp = (params && params_len >= 64u) ? params : NULL;
        size_t fxpl = fxp ? 64u : 0u;
        const char *fxs = (fxp && params_len > 64u) ? (const char *)(params + 64u) : NULL;
        size_t fxsl = fxs ? (params_len - 64u) : 0u;
        return bp_win_render_scene_png(scene_path, fxs, fxsl, fxp, fxpl, time_sec, width, height, out_png_path);
    }
    if (params_len > BP_HOST_MAX_PARAMS_BYTES) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row) return BP_ERR_INVALID_ARG;
    ID3D11Device *device = NULL; ID3D11DeviceContext *context = NULL;
    HRESULT hr = bp_win_create_offscreen_device(&device, &context);
    if (FAILED(hr)) return BP_ERR_DEVICE_LOST;
    BpWinDisplay display = {0};
    ID3D11Texture2D *target = NULL, *staging = NULL;
    ID3D11RenderTargetView *rtv = NULL;
    uint8_t *rgba = NULL;
    BpErr err = BP_OK;
    display.device = device; display.context = context;
    display.width = (UINT)width; display.height = (UINT)height;
    display.render_scale = 1.0f; display.monitor.scale_milli = 1000;
    D3D11_RASTERIZER_DESC raster = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE, .DepthClipEnable = TRUE };
    hr = ID3D11Device_CreateRasterizerState(device, &raster, &display.rasterizer);
    if (SUCCEEDED(hr)) {
        D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0},
            D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0 };
        hr = ID3D11Device_CreateTexture2D(device, &td, NULL, &target);
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)target, NULL, &rtv);
        display.rtv = rtv;
        if (FAILED(hr)) err = bp_win_hr(hr);
        if (err == BP_OK) err = bp_win_shader_attach(&display, msl_src, msl_len, params, params_len, NULL);
        if (err == BP_OK) {
            float clear[4] = { 0, 0, 0, 1 };
            ID3D11DeviceContext_ClearRenderTargetView(context, rtv, clear);
            err = bp_win_shader_draw(display.shader, time_sec);
        }
        td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (err == BP_OK && FAILED(hr = ID3D11Device_CreateTexture2D(device, &td, NULL, &staging))) err = bp_win_hr(hr);
        if (err == BP_OK) {
            ID3D11DeviceContext_CopyResource(context, (ID3D11Resource *)staging, (ID3D11Resource *)target);
            D3D11_MAPPED_SUBRESOURCE mapped;
            hr = ID3D11DeviceContext_Map(context, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &mapped);
            if (FAILED(hr)) err = bp_win_hr(hr);
            else {
                if (!mapped.pData || (size_t)mapped.RowPitch < row) err = BP_ERR_IO;
                else if ((rgba = (uint8_t *)malloc(row * (size_t)height)) == NULL) err = BP_ERR_INTERNAL;
                else for (int32_t y = 0; y < height; y++)
                    memcpy(rgba + (size_t)y * row, (const uint8_t *)mapped.pData + (size_t)y * mapped.RowPitch, row);
                ID3D11DeviceContext_Unmap(context, (ID3D11Resource *)staging, 0);
            }
        }
    } else err = bp_win_hr(hr);
    if (err == BP_OK && !bp_win_write_png_rgba(rgba, width, height, out_png_path)) err = BP_ERR_IO;
    free(rgba);
    bp_win_image_clear(&display);
    if (display.shader) bp_win_shader_destroy(display.shader);
    if (context) ID3D11DeviceContext_ClearState(context);
    if (staging) ID3D11Texture2D_Release(staging);
    if (rtv) ID3D11RenderTargetView_Release(rtv);
    if (display.rasterizer) ID3D11RasterizerState_Release(display.rasterizer);
    if (target) ID3D11Texture2D_Release(target);
    if (context) ID3D11DeviceContext_Release(context);
    if (device) ID3D11Device_Release(device);
    return err;
}
