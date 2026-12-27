#include "bp_win_internal.h"
#include "bp_win_util.h"
#include <d3dcompiler.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wincodec.h>

typedef struct BpPreviewRing {
    ID3D11Device *device;
    ID3D11Texture2D *staging[BP_PREVIEW_SLOTS];
    UINT width, height;
    SRWLOCK lock;
} BpPreviewRing;

static BpPreviewRing g_preview;
static void bp_preview_release_staging(void);

static void bp_preview_release_staging(void) {
    for (uint32_t i = 0; i < BP_PREVIEW_SLOTS; i++) {
        if (g_preview.staging[i]) ID3D11Texture2D_Release(g_preview.staging[i]);
        g_preview.staging[i] = NULL;
    }
    if (g_preview.device) {
        bp_win_shared_device_release(g_preview.device);
        g_preview.device = NULL;
    }
    g_preview.width = 0; g_preview.height = 0;
}

static BpErr bp_preview_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ||
        hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR) return BP_ERR_DEVICE_LOST;
    return hr == E_OUTOFMEMORY ? BP_ERR_INTERNAL : BP_ERR_IO;
}

static void bp_preview_unbind(ID3D11DeviceContext *ctx) {
    if (!ctx) return;
    ID3D11Buffer *nb[2] = { NULL, NULL };
    ID3D11ShaderResourceView *ns[2] = { NULL, NULL };
    ID3D11SamplerState *nsamp = NULL;
    ID3D11DeviceContext_OMSetRenderTargets(ctx, 0, NULL, NULL);
    ID3D11DeviceContext_RSSetState(ctx, NULL);
    ID3D11DeviceContext_VSSetShader(ctx, NULL, NULL, 0);
    ID3D11DeviceContext_PSSetShader(ctx, NULL, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(ctx, 0, 1, nb);
    ID3D11DeviceContext_PSSetConstantBuffers(ctx, 0, 2, nb);
    ID3D11DeviceContext_PSSetShaderResources(ctx, 0, 2, ns);
    ID3D11DeviceContext_PSSetSamplers(ctx, 0, 1, &nsamp);
}

BpErr bp_host_render_preview_rgba(const char *shader_src, size_t shader_len, const uint8_t *params,
    size_t params_len, int32_t width, int32_t height, float time_sec, uint32_t slot,
    uint8_t *out_rgba, size_t out_cap, size_t *out_len) {
    if (!out_len || slot >= BP_PREVIEW_SLOTS || !shader_len || shader_len > BP_HOST_MAX_SHADER_BYTES ||
        width <= 0 || height <= 0 || (UINT)width > BP_HOST_MAX_PREVIEW_DIM || (UINT)height > BP_HOST_MAX_PREVIEW_DIM ||
        params_len > BP_HOST_MAX_PARAMS_BYTES || (params == NULL && params_len != 0) || !isfinite(time_sec))
        return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u, bytes = row * (size_t)height;
    *out_len = bytes;
    if (bytes > BP_HOST_MAX_ALLOC_BYTES || !out_rgba) return BP_ERR_INVALID_ARG;
    if (bytes > out_cap) return BP_ERR_TOO_LARGE;
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL;
    HRESULT dev_hr = bp_win_shared_device(&dev, &ctx, false);
    if (FAILED(dev_hr)) return bp_preview_hr(dev_hr);
    bool retained = false;
    AcquireSRWLockExclusive(&g_preview.lock);
    BpWinDisplay d = {0}; ID3D11Texture2D *target = NULL;
    d.device = dev; d.context = ctx; d.width = (UINT)width; d.height = (UINT)height;
    d.monitor.scale_milli = 1000; d.render_scale = 1.0f;
    BpErr err = BP_OK;
    D3D11_RASTERIZER_DESC rd = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE, .DepthClipEnable = TRUE };
    HRESULT hr = ID3D11Device_CreateRasterizerState(dev, &rd, &d.rasterizer);
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM,
        {1,0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0 };
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &target);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(dev, (ID3D11Resource *)target, NULL, &d.rtv);
    err = bp_preview_hr(hr);
    if (err == BP_OK) err = bp_win_shader_attach(&d, shader_src, shader_len, params, params_len, NULL);
    if (err == BP_OK) {
        float clear[4] = {0,0,0,1};
        ID3D11DeviceContext_ClearRenderTargetView(ctx, d.rtv, clear);
        err = bp_win_shader_draw(d.shader, time_sec);
    }
    if (err == BP_OK && (g_preview.device != dev || !g_preview.staging[slot] ||
        g_preview.width != (UINT)width || g_preview.height != (UINT)height)) {
        bp_preview_release_staging();
        for (uint32_t i = 0; i < BP_PREVIEW_SLOTS; i++) {
            td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
            hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &g_preview.staging[i]);
            if (FAILED(hr)) break;
        }
        if (SUCCEEDED(hr)) {
            retained = true; // Transfer this generation lease to the staging ring.
            g_preview.device = dev;
            g_preview.width = (UINT)width; g_preview.height = (UINT)height;
        } else bp_preview_release_staging();
        err = bp_preview_hr(hr);
    }
    if (err == BP_OK) {
        ID3D11DeviceContext_CopyResource(ctx, (ID3D11Resource *)g_preview.staging[slot], (ID3D11Resource *)target);
        D3D11_MAPPED_SUBRESOURCE m;
        hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)g_preview.staging[slot], 0, D3D11_MAP_READ, 0, &m);
        err = bp_preview_hr(hr);
        if (err == BP_OK) {
            if (!m.pData || (size_t)m.RowPitch < row) err = BP_ERR_IO;
            else {
                for (int32_t y = 0; y < height; y++)
                    memcpy(out_rgba + (size_t)y * row, (uint8_t *)m.pData + (size_t)y * m.RowPitch, row);
                *out_len = bytes;
            }
            ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)g_preview.staging[slot], 0);
        }
    }
    bp_preview_unbind(ctx);
    if (d.shader) bp_win_shader_destroy(d.shader);
    if (d.rasterizer) ID3D11RasterizerState_Release(d.rasterizer);
    if (d.rtv) ID3D11RenderTargetView_Release(d.rtv);
    if (target) ID3D11Texture2D_Release(target);
    if (ctx) ID3D11DeviceContext_Release(ctx);
    if (err == BP_ERR_DEVICE_LOST) {
        bp_win_shared_device_invalidate(dev);
        bp_preview_release_staging();
    }
    if (!retained) bp_win_shared_device_release(dev);
    ReleaseSRWLockExclusive(&g_preview.lock);
    return err;
}

static BpErr bp_preview_orient(uint8_t *pixels, UINT w, UINT h, UINT orientation) {
    if (orientation <= 1) return BP_OK;
    size_t row = (size_t)w * 4u, bytes = row * h;
    uint8_t *out = (uint8_t *)malloc(bytes);
    if (!out) return BP_ERR_INTERNAL;
    UINT dst_w = orientation >= 5 ? h : w;
    for (UINT y = 0; y < h; y++) for (UINT x = 0; x < w; x++) {
        UINT dx = x, dy = y;
        if (orientation == 2) dx = w - 1u - x;
        else if (orientation == 3) { dx = w - 1u - x; dy = h - 1u - y; }
        else if (orientation == 4) dy = h - 1u - y;
        else if (orientation == 5) { dx = y; dy = x; }
        else if (orientation == 6) { dx = h - 1u - y; dy = x; }
        else if (orientation == 7) { dx = h - 1u - y; dy = w - 1u - x; }
        else if (orientation == 8) { dx = y; dy = w - 1u - x; }
        memcpy(out + ((size_t)dy * dst_w + dx) * 4u, pixels + (size_t)y * row + (size_t)x * 4u, 4);
    }
    memcpy(pixels, out, bytes); free(out); return BP_OK;
}

BpErr bp_host_decode_scaled_rgba(const char *path, uint32_t max_width, uint32_t max_height,
    uint8_t **out_rgba, size_t *out_len, int32_t *out_width, int32_t *out_height) {
    if (out_rgba) *out_rgba = NULL;
    if (out_len) *out_len = 0;
    if (out_width) *out_width = 0;
    if (out_height) *out_height = 0;
    if (!path || !max_width || !max_height || max_width > BP_HOST_MAX_IMAGE_DIM ||
        max_height > BP_HOST_MAX_IMAGE_DIM || (!out_rgba && !out_len && !out_width && !out_height) ||
        (out_rgba && (!out_len || !out_width || !out_height))) return BP_ERR_INVALID_ARG;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    DWORD attrs = wide ? GetFileAttributesW(wide) : INVALID_FILE_ATTRIBUTES;
    if (!wide || attrs == INVALID_FILE_ATTRIBUTES || (attrs & FILE_ATTRIBUTE_DIRECTORY)) {
        free(wide); return BP_ERR_NOT_FOUND;
    }
    HRESULT ci = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool uninit = SUCCEEDED(ci);
    if (FAILED(ci) && ci != RPC_E_CHANGED_MODE) { free(wide); return BP_ERR_IO; }
    IWICImagingFactory *factory = NULL; IWICBitmapDecoder *decoder = NULL; IWICBitmapFrameDecode *frame = NULL;
    IWICBitmapScaler *scaler = NULL; IWICFormatConverter *converter = NULL;
    IWICMetadataQueryReader *reader = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&factory);
    UINT width = 0, height = 0;
    bool too_large = false;
    if (SUCCEEDED(hr)) hr = IWICImagingFactory_CreateDecoderFromFilename(factory, wide, NULL,
        GENERIC_READ, WICDecodeMetadataCacheOnDemand, &decoder);
    if (SUCCEEDED(hr)) hr = IWICBitmapDecoder_GetFrame(decoder, 0, &frame);
    if (SUCCEEDED(hr)) hr = IWICBitmapFrameDecode_GetSize(frame, &width, &height);
    if (SUCCEEDED(hr) && (!width || !height)) hr = E_INVALIDARG;
    if (SUCCEEDED(hr) && (width > BP_HOST_MAX_IMAGE_DIM || height > BP_HOST_MAX_IMAGE_DIM)) { too_large = true; hr = E_FAIL; }
    UINT orientation = 1;
    if (SUCCEEDED(hr)) {
        hr = IWICBitmapFrameDecode_GetMetadataQueryReader(frame, &reader);
        if (FAILED(hr)) hr = S_OK;
    }
    if (SUCCEEDED(hr) && reader) {
        const wchar_t *keys[] = { L"/app1/ifd/{ushort=274}", L"/ifd/{ushort=274}", L"/xmp/tiff:Orientation" };
        PROPVARIANT value; PropVariantInit(&value);
        for (UINT k = 0; k < 3 && SUCCEEDED(hr); k++) {
            if (SUCCEEDED(IWICMetadataQueryReader_GetMetadataByName(reader, keys[k], &value))) {
                if (value.vt == VT_UI2) orientation = value.uiVal;
                else if (value.vt == VT_UI4) orientation = value.ulVal;
                else if (value.vt == VT_LPSTR && value.pszVal) orientation = (UINT)strtoul(value.pszVal, NULL, 10);
                else if (value.vt == VT_LPWSTR && value.pwszVal) orientation = (UINT)wcstoul(value.pwszVal, NULL, 10);
                PropVariantClear(&value); break;
            }
            PropVariantClear(&value);
        }
        if (orientation < 1 || orientation > 8) hr = WINCODEC_ERR_UNSUPPORTEDOPERATION;
    }
    double scale = 1.0;
    bool rotated = orientation >= 5 && orientation <= 8;
    UINT fit_width = rotated ? max_height : max_width, fit_height = rotated ? max_width : max_height;
    if (width > fit_width) scale = (double)fit_width / width;
    if (height > fit_height && (double)fit_height / height < scale) scale = (double)fit_height / height;
    UINT sw = (UINT)(width * scale), sh = (UINT)(height * scale);
    if (sw == 0 && width > 0) sw = 1;
    if (sh == 0 && height > 0) sh = 1;
    UINT ow = (orientation >= 5 && orientation <= 8) ? sh : sw;
    UINT oh = (orientation >= 5 && orientation <= 8) ? sw : sh;
    if (SUCCEEDED(hr) && (!sw || !sh)) hr = E_INVALIDARG;
    if (SUCCEEDED(hr) && (uint64_t)ow * oh * 4u > BP_HOST_MAX_ALLOC_BYTES) { too_large = true; hr = E_FAIL; }
    if (SUCCEEDED(hr) && !out_rgba) {
        if (out_len) *out_len = (size_t)ow * oh * 4u;
        if (out_width) *out_width = (int32_t)ow;
        if (out_height) *out_height = (int32_t)oh;
        hr = S_FALSE;
    }
    if (SUCCEEDED(hr) && hr != S_FALSE) hr = IWICImagingFactory_CreateBitmapScaler(factory, &scaler);
    if (SUCCEEDED(hr) && hr != S_FALSE) hr = IWICBitmapScaler_Initialize(scaler, (IWICBitmapSource *)frame, sw, sh, WICBitmapInterpolationModeFant);
    if (SUCCEEDED(hr) && hr != S_FALSE) hr = IWICImagingFactory_CreateFormatConverter(factory, &converter);
    WICPixelFormatGUID rgba = GUID_WICPixelFormat32bppRGBA;
    if (SUCCEEDED(hr) && hr != S_FALSE) hr = IWICFormatConverter_Initialize(converter, (IWICBitmapSource *)scaler,
        &rgba, WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom);
    size_t row = (size_t)sw * 4u, bytes = row * sh;
    uint8_t *pixels = (SUCCEEDED(hr) && hr != S_FALSE && out_rgba) ? (uint8_t *)malloc(bytes) : NULL;
    if (SUCCEEDED(hr) && hr != S_FALSE && out_rgba && pixels) hr = IWICFormatConverter_CopyPixels(converter, NULL, (UINT)row, (UINT)bytes, pixels);
    else if (SUCCEEDED(hr) && hr != S_FALSE && out_rgba) hr = E_OUTOFMEMORY;
    if (SUCCEEDED(hr) && hr != S_FALSE && out_rgba && orientation > 1) {
        BpErr orient_err = bp_preview_orient(pixels, sw, sh, orientation);
        if (orient_err != BP_OK) hr = E_OUTOFMEMORY;
    }
    if (scaler) IWICBitmapScaler_Release(scaler); if (converter) IWICFormatConverter_Release(converter);
    if (reader) IWICMetadataQueryReader_Release(reader);
    if (frame) IWICBitmapFrameDecode_Release(frame); if (decoder) IWICBitmapDecoder_Release(decoder);
    if (factory) IWICImagingFactory_Release(factory); if (uninit) CoUninitialize(); free(wide);
    if (hr == S_FALSE) return BP_OK;
    if (FAILED(hr) || (out_rgba && !pixels)) {
        free(pixels);
        return too_large ? BP_ERR_TOO_LARGE : (hr == E_INVALIDARG ? BP_ERR_INVALID_ARG : BP_ERR_IO);
    }
    if (out_rgba) { *out_rgba = pixels; *out_len = (size_t)ow * oh * 4u; }
    if (out_width) *out_width = (int32_t)ow;
    if (out_height) *out_height = (int32_t)oh;
    return BP_OK;
}

void bp_host_preview_release(void) {
    AcquireSRWLockExclusive(&g_preview.lock);
    bp_preview_release_staging();
    g_preview.width = 0; g_preview.height = 0;
    ReleaseSRWLockExclusive(&g_preview.lock);
}

void bp_host_free(void *ptr) { free(ptr); }
