#include "bp_win_internal.h"

#include <bcrypt.h>
#include <d3dcompiler.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wincodec.h>

#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)

static bool bp_win_sha256_hex(const void *data, size_t len, const char *target, char out[65]) {
    BCRYPT_ALG_HANDLE alg = NULL; BCRYPT_HASH_HANDLE hash = NULL; PUCHAR object = NULL;
    DWORD object_len = 0, written = 0; UCHAR digest[32]; bool ok = false;
    if (len > ULONG_MAX || BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0) < 0) return false;
    if (BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&object_len, sizeof(object_len), &written, 0) < 0) goto done;
    object = (PUCHAR)malloc(object_len);
    if (!object || BCryptCreateHash(alg, &hash, object, object_len, NULL, 0, 0) < 0) goto done;
    if (BCryptHashData(hash, (PUCHAR)data, (ULONG)len, 0) < 0) goto done;
    if (BCryptHashData(hash, (PUCHAR)target, (ULONG)strlen(target), 0) < 0) goto done;
    if (BCryptFinishHash(hash, digest, sizeof(digest), 0) < 0) goto done;
    for (DWORD i = 0; i < sizeof(digest); i++) snprintf(out + i * 2u, 3u, "%02x", digest[i]);
    ok = true;
done:
    if (hash) BCryptDestroyHash(hash);
    if (alg) BCryptCloseAlgorithmProvider(alg, 0);
    free(object);
    return ok;
}

static bool bp_win_cache_path(const char *source, size_t len, const char *target, wchar_t path[BP_WIN_MAX_PATH]) {
    char hex[65];
    wchar_t root[BP_WIN_MAX_PATH], base[BP_WIN_MAX_PATH], dir[BP_WIN_MAX_PATH];
    DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", root, BP_WIN_MAX_PATH);
    if (n == 0 || n >= BP_WIN_MAX_PATH || !bp_win_sha256_hex(source, len, target, hex)) return false;
    if (swprintf_s(base, BP_WIN_MAX_PATH, L"%s\\Bloodpaper", root) < 0 ||
        swprintf_s(dir, BP_WIN_MAX_PATH, L"%s\\shader-cache", base) < 0) return false;
    if (!CreateDirectoryW(base, NULL) && GetLastError() != ERROR_ALREADY_EXISTS) return false;
    if (!CreateDirectoryW(dir, NULL) && GetLastError() != ERROR_ALREADY_EXISTS) return false;
    return swprintf_s(path, BP_WIN_MAX_PATH, L"%s\\%S.dxbc", dir, hex) >= 0;
}

static ID3DBlob *bp_win_cache_load(const char *source, size_t len, const char *target) {
    wchar_t path[BP_WIN_MAX_PATH];
    if (!bp_win_cache_path(source, len, target, path)) return NULL;
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return NULL;
    LARGE_INTEGER size; ID3DBlob *blob = NULL;
    if (GetFileSizeEx(file, &size) && size.QuadPart > 4 && size.QuadPart <= BP_MAX_CACHE_BYTES &&
        SUCCEEDED(D3DCreateBlob((SIZE_T)size.QuadPart, &blob))) {
        DWORD read = 0;
        void *bytes = blob->lpVtbl->GetBufferPointer(blob);
        if (!ReadFile(file, bytes, (DWORD)size.QuadPart, &read, NULL) || read != size.QuadPart || memcmp(bytes, "DXBC", 4) != 0) {
            ID3D10Blob_Release(blob); blob = NULL;
        }
    }
    CloseHandle(file);
    return blob;
}

static void bp_win_cache_store(const char *source, size_t len, const char *target, ID3DBlob *blob) {
    wchar_t path[BP_WIN_MAX_PATH], temp[BP_WIN_MAX_PATH];
    if (!bp_win_cache_path(source, len, target, path) ||
        swprintf_s(temp, BP_WIN_MAX_PATH, L"%s.%lu.%llu.tmp", path, GetCurrentProcessId(), GetTickCount64()) < 0) return;
    HANDLE file = CreateFileW(temp, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return;
    DWORD written = 0;
    SIZE_T size = blob->lpVtbl->GetBufferSize(blob);
    WriteFile(file, blob->lpVtbl->GetBufferPointer(blob), (DWORD)size, &written, NULL);
    CloseHandle(file);
    if (written == size) MoveFileExW(temp, path, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH);
    else DeleteFileW(temp);
}

ID3DBlob *bp_win_compile_blob(const char *source, size_t len, const char *entry, const char *profile) {
    char target[64];
    snprintf(target, sizeof(target), "%s:%s", profile, entry);
    ID3DBlob *blob = bp_win_cache_load(source, len, target);
    if (blob) return blob;
    ID3DBlob *errors = NULL;
    HRESULT hr = D3DCompile(source, len, NULL, NULL, NULL, entry, profile, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &blob, &errors);
    if (errors) {
        fprintf(stderr, "bloodpaper: HLSL %s: %s\n", entry, (const char *)errors->lpVtbl->GetBufferPointer(errors));
        ID3D10Blob_Release(errors);
    }
    if (SUCCEEDED(hr)) bp_win_cache_store(source, len, target, blob);
    else { if (blob) ID3D10Blob_Release(blob); blob = NULL; }
    return blob;
}

BpErr bp_win_load_image_rgba_bounded(const char *path, uint64_t max_bytes,
    uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    if (!path || !out_pixels || !out_width || !out_height) return BP_ERR_INVALID_ARG;
    *out_pixels = NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool uninit = SUCCEEDED(hr);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) { free(wide); return BP_ERR_IO; }
    IWICImagingFactory *factory = NULL;
    IWICBitmapDecoder *decoder = NULL;
    IWICBitmapFrameDecode *frame = NULL;
    IWICFormatConverter *converter = NULL;
    uint8_t *pixels = NULL;
    UINT width = 0, height = 0;
    hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IWICImagingFactory, (void **)&factory);
    if (SUCCEEDED(hr) && factory) hr = IWICImagingFactory_CreateDecoderFromFilename(factory,
        wide, NULL, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &decoder);
    if (SUCCEEDED(hr) && decoder) hr = IWICBitmapDecoder_GetFrame(decoder, 0, &frame);
    if (SUCCEEDED(hr) && frame) hr = IWICBitmapFrameDecode_GetSize(frame, &width, &height);
    if (SUCCEEDED(hr) && (!width || !height || width > BP_WIN_MAX_TEXTURE_DIM ||
        height > BP_WIN_MAX_TEXTURE_DIM || (uint64_t)width * (uint64_t)height * 4u > max_bytes)) hr = E_INVALIDARG;
    if (SUCCEEDED(hr) && frame) hr = IWICImagingFactory_CreateFormatConverter(factory, &converter);
    WICPixelFormatGUID rgba = GUID_WICPixelFormat32bppRGBA;
    if (SUCCEEDED(hr) && converter) hr = IWICFormatConverter_Initialize(converter,
        (IWICBitmapSource *)frame, &rgba, WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom);
    if (SUCCEEDED(hr) && converter) {
        size_t row = (size_t)width * 4u, total = row * (size_t)height;
        pixels = (uint8_t *)malloc(total);
        if (pixels) hr = IWICFormatConverter_CopyPixels(converter, NULL, (UINT)row, (UINT)total, pixels);
        else hr = E_OUTOFMEMORY;
    }
    if (converter) IWICFormatConverter_Release(converter);
    if (frame) IWICBitmapFrameDecode_Release(frame);
    if (decoder) IWICBitmapDecoder_Release(decoder);
    if (factory) IWICImagingFactory_Release(factory);
    if (uninit) CoUninitialize();
    free(wide);
    if (FAILED(hr) || !pixels) { free(pixels); return hr == E_INVALIDARG ? BP_ERR_INVALID_ARG : BP_ERR_IO; }
    *out_pixels = pixels; *out_width = (int32_t)width; *out_height = (int32_t)height;
    return BP_OK;
}

BpErr bp_win_load_image_rgba(const char *path, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    return bp_win_load_image_rgba_bounded(path, 256u * 1024u * 1024u, out_pixels, out_width, out_height);
}

static HRESULT bp_win_create_offscreen_device(ID3D11Device **device, ID3D11DeviceContext **context) {
    static const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    D3D_FEATURE_LEVEL level;
    UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    HRESULT hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2,
        D3D11_SDK_VERSION, device, &level, context);
    if (FAILED(hr)) hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2,
        D3D11_SDK_VERSION, device, &level, context);
    return hr;
}

BpErr bp_host_render_shader_png(const char *msl_src, size_t msl_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, const char *out_png_path) {
    if (!msl_src || msl_len == 0 || !out_png_path || width <= 0 || height <= 0 ||
        (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM) return BP_ERR_INVALID_ARG;
    if (msl_len >= 14u && msl_len < BP_WIN_MAX_PATH &&
        _strnicmp(msl_src + msl_len - 14u, ".bp-scene.json", 14u) == 0) {
        char scene_path[BP_WIN_MAX_PATH];
        memcpy(scene_path, msl_src, msl_len); scene_path[msl_len] = '\0';
        const uint8_t *fxp = (params && params_len >= 64u) ? params : NULL;
        size_t fxpl = fxp ? 64u : 0u;
        const char *fxs = (fxp && params_len > 64u) ? (const char *)(params + 64u) : NULL;
        size_t fxsl = fxs ? (params_len - 64u) : 0u;
        return bp_win_render_scene_png(scene_path, fxs, fxsl, fxp, fxpl, time_sec, width, height, out_png_path);
    }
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
        if (FAILED(hr)) err = BP_ERR_IO;
        if (err == BP_OK) err = bp_win_shader_attach(&display, msl_src, msl_len, params, params_len, NULL);
        if (err == BP_OK) {
            float clear[4] = { 0, 0, 0, 1 };
            ID3D11DeviceContext_ClearRenderTargetView(context, rtv, clear);
            err = bp_win_shader_draw(display.shader, time_sec);
        }
        td.Usage = D3D11_USAGE_STAGING; td.BindFlags = 0; td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (err == BP_OK && FAILED(hr = ID3D11Device_CreateTexture2D(device, &td, NULL, &staging))) err = BP_ERR_IO;
        if (err == BP_OK) {
            ID3D11DeviceContext_CopyResource(context, (ID3D11Resource *)staging, (ID3D11Resource *)target);
            D3D11_MAPPED_SUBRESOURCE mapped;
            if (FAILED(ID3D11DeviceContext_Map(context, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &mapped))) err = BP_ERR_IO;
            else {
                rgba = (uint8_t *)malloc(row * (size_t)height);
                if (!rgba) err = BP_ERR_INTERNAL;
                else for (int32_t y = 0; y < height; y++)
                    memcpy(rgba + (size_t)y * row, (const uint8_t *)mapped.pData + (size_t)y * mapped.RowPitch, row);
                ID3D11DeviceContext_Unmap(context, (ID3D11Resource *)staging, 0);
            }
        }
    } else err = BP_ERR_IO;
    if (err == BP_OK && !bp_win_write_png_rgba(rgba, width, height, out_png_path)) err = BP_ERR_IO;
    free(rgba);
    bp_win_image_clear(&display);
    if (display.shader) bp_win_shader_destroy(display.shader);
    if (staging) ID3D11Texture2D_Release(staging);
    if (rtv) ID3D11RenderTargetView_Release(rtv);
    if (display.rasterizer) ID3D11RasterizerState_Release(display.rasterizer);
    if (target) ID3D11Texture2D_Release(target);
    if (context) ID3D11DeviceContext_Release(context);
    if (device) ID3D11Device_Release(device);
    return err;
}
