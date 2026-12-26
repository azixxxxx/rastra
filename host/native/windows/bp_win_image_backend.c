#include "bp_win_private.h"
#include <stdlib.h>

BpErr bp_win_upload_bc_immutable(BpWinDisplay *d, uint32_t format, const uint8_t *data,
    size_t len, int32_t width, int32_t height) {
    if (!d || !d->device || !d->context || !data || width <= 0 || height <= 0 ||
        (width % 4) || (height % 4) || width > BP_WIN_MAX_TEXTURE_DIM || height > BP_WIN_MAX_TEXTURE_DIM ||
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
    if (d->image_srv) ID3D11ShaderResourceView_Release(d->image_srv);
    if (d->image) ID3D11Texture2D_Release(d->image);
    d->image = texture; d->image_srv = srv; d->image_dirty = true;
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
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv);
    if (display->image) ID3D11Texture2D_Release(display->image);
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->image = tex; display->image_srv = srv; display->shader = r;
    display->scale_mode = scale_mode; display->image_dirty = true;
    bp_win_display_bind_swapchain_root(display);
    return BP_OK;
}
