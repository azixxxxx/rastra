#include "bp_win_internal.h"
#include <bcrypt.h>
#include <d3dcompiler.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define BP_MAX_CB_BYTES 65536u
#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)
#define BP_MAX_TEXTURE_DIM 16384u
typedef struct BpWinShaderRenderer {
    BpWinDisplay *display; ID3D11DeviceContext *context;
    ID3D11VertexShader *vs; ID3D11PixelShader *fs;
    ID3D11Buffer *frame_cb; ID3D11Buffer *params_cb;
    uint32_t kind;
} BpWinShaderRenderer;
static const char k_frame_hlsl[] = "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n";
static const char k_image_hlsl[] = "cbuffer Frame : register(b0) { float res_x; float res_y; float time; float dpr; float ptr_x; float ptr_y; float seed; float pad; };\n"
    "cbuffer Image : register(b1) { float width; float height; float mode; float image_pad; };\n"
    "Texture2D tex : register(t0); SamplerState samp : register(s0);\n"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };\n"
    "VOut shader_vs(uint id : SV_VertexID) { float2 p = float2((id == 1) ? 3.0 : -1.0, (id == 2) ? 3.0 : -1.0); VOut o; o.pos = float4(p, 0, 1); o.uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5); return o; }\n"
    "float4 shader_fs(VOut i) : SV_Target0 { float2 uv = i.uv; float r = (res_x / res_y) / (width / height); "
    "if (mode < 0.5) { if (r > 1.0) uv.y = (uv.y - 0.5) / r + 0.5; else uv.x = (uv.x - 0.5) / r + 0.5; } "
    "else if (mode < 1.5) { if (r > 1.0) { float s = 1.0 / r; if (uv.y < 0.5 - s * 0.5 || uv.y > 0.5 + s * 0.5) return float4(0, 0, 0, 1); uv.y = (uv.y - 0.5) / s + 0.5; } "
    "else { float s = r; if (uv.x < 0.5 - s * 0.5 || uv.x > 0.5 + s * 0.5) return float4(0, 0, 0, 1); uv.x = (uv.x - 0.5) / s + 0.5; } } return tex.Sample(samp, uv); }\n";
static bool bp_win_has_frame(const char *src, size_t len) {
    const char needle[] = "cbuffer Frame";
    if (len < sizeof(needle) - 1u) return false;
    for (size_t i = 0; i + sizeof(needle) - 1u <= len; i++)
        if (!memcmp(src + i, needle, sizeof(needle) - 1u)) return true;
    return false;
}
static BpErr bp_win_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) return BP_ERR_DEVICE_LOST; if (hr == E_INVALIDARG) return BP_ERR_INVALID_ARG; if (hr == E_OUTOFMEMORY) return BP_ERR_INTERNAL;
    return BP_ERR_IO;
}
static BpErr bp_win_check_device(BpWinDisplay *d) {
    if (d->device_lost) return BP_ERR_DEVICE_LOST;
    ID3D11Device *dev = NULL; ID3D11DeviceContext_GetDevice(d->context, &dev);
    HRESULT hr = dev ? ID3D11Device_GetDeviceRemovedReason(dev) : E_POINTER;
    if (dev) ID3D11Device_Release(dev); if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) d->device_lost = true;    return bp_win_hr(hr);
}
static ID3D11Buffer *bp_win_cbuffer(ID3D11Device *dev, size_t bytes) {
    size_t size = (bytes + 15u) & ~(size_t)15u;
    if (size < 16u) size = 16u; if (size > BP_MAX_CB_BYTES) return NULL;
    D3D11_BUFFER_DESC desc = { (UINT)size, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    ID3D11Buffer *buffer = NULL; return SUCCEEDED(ID3D11Device_CreateBuffer(dev, &desc, NULL, &buffer)) ? buffer : NULL;
}
static BpErr bp_win_set_cb(ID3D11DeviceContext *ctx, ID3D11Buffer *buffer, const void *data, size_t bytes) {
    D3D11_MAPPED_SUBRESOURCE mapped;
    HRESULT hr = ID3D11DeviceContext_Map(ctx, (ID3D11Resource *)buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mapped);
    if (FAILED(hr)) return bp_win_hr(hr);
    size_t zero = (bytes + 15u) & ~(size_t)15u; memset(mapped.pData, 0, zero);
    memcpy(mapped.pData, data, bytes); ID3D11DeviceContext_Unmap(ctx, (ID3D11Resource *)buffer, 0);
    return BP_OK;
}
static bool bp_win_sha256_hex(const void *data, size_t len, const char *target, char out[65]) {
    BCRYPT_ALG_HANDLE alg = NULL; BCRYPT_HASH_HANDLE hash = NULL; PUCHAR object = NULL;
    DWORD object_len = 0, written = 0; UCHAR digest[32]; bool ok = false;
    if (len > ULONG_MAX || BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0) < 0) return false;
    if (BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&object_len, sizeof(object_len), &written, 0) < 0) goto done;
    object = (PUCHAR)malloc(object_len);
    if (!object || BCryptCreateHash(alg, &hash, object, object_len, NULL, 0, 0) < 0) goto done;
    if (BCryptHashData(hash, (PUCHAR)data, (ULONG)len, 0) < 0) goto done; if (BCryptHashData(hash, (PUCHAR)target, (ULONG)strlen(target), 0) < 0) goto done; if (BCryptFinishHash(hash, digest, sizeof(digest), 0) < 0) goto done;
    for (DWORD i = 0; i < sizeof(digest); i++) snprintf(out + i * 2u, 3u, "%02x", digest[i]);
    ok = true;
done:
    if (hash) BCryptDestroyHash(hash); if (alg) BCryptCloseAlgorithmProvider(alg, 0); free(object); return ok;
}
static bool bp_win_cache_path(const char *source, size_t len, const char *target, wchar_t path[BP_WIN_MAX_PATH]) {
    char hex[65];
    wchar_t root[BP_WIN_MAX_PATH], base[BP_WIN_MAX_PATH], dir[BP_WIN_MAX_PATH];
    DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", root, BP_WIN_MAX_PATH);
    if (n == 0 || n >= BP_WIN_MAX_PATH || !bp_win_sha256_hex(source, len, target, hex)) return false;
    if (swprintf_s(base, BP_WIN_MAX_PATH, L"%s\\Bloodpaper", root) < 0 || swprintf_s(dir, BP_WIN_MAX_PATH, L"%s\\shader-cache", base) < 0) return false;
    CreateDirectoryW(base, NULL); if (GetLastError() != ERROR_ALREADY_EXISTS && GetLastError() != ERROR_SUCCESS) return false;
    CreateDirectoryW(dir, NULL); if (GetLastError() != ERROR_ALREADY_EXISTS && GetLastError() != ERROR_SUCCESS) return false;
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
            ID3D10Blob_Release(blob);
            blob = NULL;
        }
    }
    CloseHandle(file); return blob;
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
static ID3DBlob *bp_win_compile_blob(const char *source, size_t len, const char *entry, const char *profile) {
    char target[64];
    snprintf(target, sizeof(target), "%s:%s", profile, entry);
    ID3DBlob *blob = bp_win_cache_load(source, len, target);
    if (blob) return blob;
    ID3DBlob *errors = NULL;
    HRESULT hr = D3DCompile(source, len, NULL, NULL, NULL, entry, profile, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &blob, &errors);
    if (errors) { fprintf(stderr, "bloodpaper: HLSL %s: %s\n", entry, (const char *)errors->lpVtbl->GetBufferPointer(errors)); ID3D10Blob_Release(errors); }
    if (SUCCEEDED(hr)) bp_win_cache_store(source, len, target, blob);
    else { if (blob) ID3D10Blob_Release(blob); blob = NULL; }
    return blob;
}
void bp_win_shader_set_paused(BpWinShaderRenderer *renderer, bool paused) { (void)renderer; (void)paused; }
void bp_win_shader_rebind(BpWinShaderRenderer *r, BpWinDisplay *d) { if (r) r->display = d; }
void bp_win_shader_destroy(BpWinShaderRenderer *renderer) {
    if (!renderer) return;
    if (renderer->vs) ID3D11VertexShader_Release(renderer->vs); if (renderer->fs) ID3D11PixelShader_Release(renderer->fs);
    if (renderer->frame_cb) ID3D11Buffer_Release(renderer->frame_cb); if (renderer->params_cb) ID3D11Buffer_Release(renderer->params_cb);
    free(renderer);
}
BpErr bp_win_shader_attach(BpWinDisplay *display, const char *source, size_t source_len,
    const uint8_t *params, size_t params_len, BpWinShaderRenderer **out) {
    if (out) *out = NULL;
    if (!display || !display->device || !display->context || !source || source_len == 0 || source_len > BP_MAX_CACHE_BYTES ||
        (!params && params_len) || params_len > BP_MAX_CB_BYTES) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(display);
    if (err != BP_OK) return err;
    bp_win_image_clear(display);
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->shader = NULL;
    size_t prefix = bp_win_has_frame(source, source_len) ? 0u : sizeof(k_frame_hlsl) - 1u;
    if (source_len > SIZE_MAX - prefix - 1u) return BP_ERR_INVALID_ARG;
    char *full = (char *)malloc(prefix + source_len + 1u);
    if (!full) return BP_ERR_INTERNAL;
    memcpy(full, k_frame_hlsl, prefix);
    memcpy(full + prefix, source, source_len);
    full[prefix + source_len] = '\0';
    size_t full_len = prefix + source_len;
    ID3DBlob *vs_blob = bp_win_compile_blob(full, full_len, "shader_vs", "vs_5_0");
    ID3DBlob *fs_blob = bp_win_compile_blob(full, full_len, "shader_fs", "ps_5_0");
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
    r->frame_cb = bp_win_cbuffer(display->device, sizeof(BpShaderFrame)); r->params_cb = bp_win_cbuffer(display->device, params_len ? params_len : 16u);
    if (FAILED(hr) || !r->frame_cb || !r->params_cb) {
        bp_win_shader_destroy(r);
        return bp_win_hr(hr);
    }
    uint8_t empty[16] = {0};
    err = bp_win_set_cb(display->context, r->params_cb, params ? (const void *)params : (const void *)empty, params_len ? params_len : 16u);
    if (err != BP_OK) {
        bp_win_shader_destroy(r);
        return err;
    }
    display->shader = r;
    if (out) *out = r;
    return BP_OK;
}
BpErr bp_win_shader_update_params(BpWinShaderRenderer *renderer, const uint8_t *params, size_t params_len) {
    if (!renderer || (!params && params_len) || params_len > BP_MAX_CB_BYTES) return BP_ERR_INVALID_ARG;
    uint8_t empty[16] = {0};
    return bp_win_set_cb(renderer->context, renderer->params_cb, params ? (const void *)params : (const void *)empty, params_len ? params_len : 16u);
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
    err = bp_win_set_cb(d->context, renderer->frame_cb, &frame, sizeof(frame));
    if (err != BP_OK) return err;
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11RenderTargetView *rtv = d->rtv;
    ID3D11ShaderResourceView *srv = renderer->kind == BP_MODE_IMAGE ? d->image_srv : NULL;
    ID3D11SamplerState *sampler = renderer->kind == BP_MODE_IMAGE ? d->sampler : NULL;
    ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &rtv, NULL); ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
    ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
    ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(d->context, renderer->vs, NULL, 0); ID3D11DeviceContext_PSSetShader(d->context, renderer->fs, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &renderer->frame_cb); ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &renderer->frame_cb);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 1, 1, &renderer->params_cb); ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &srv);
    ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &sampler); ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
    ID3D11DeviceContext_Draw(d->context, 3, 0);
    return BP_OK;
}
void bp_win_image_clear(BpWinDisplay *display) {
    if (!display) return;
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv); if (display->image) ID3D11Texture2D_Release(display->image);
    display->image_srv = NULL; display->image = NULL;
    if (display->shader && display->shader->kind == BP_MODE_IMAGE) {
        bp_win_shader_destroy(display->shader);
        display->shader = NULL;
    }
}
BpErr bp_win_image_attach(BpWinDisplay *display, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode) {
    if (!display || !display->device || !display->context || !rgba || width <= 0 || height <= 0 ||
        (UINT)width > BP_MAX_TEXTURE_DIM || (UINT)height > BP_MAX_TEXTURE_DIM ||
        scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row || rgba_len < row * (size_t)height) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_check_device(display);
    if (err != BP_OK) return err;
    bp_win_image_clear(display);
    if (display->shader) bp_win_shader_destroy(display->shader);
    display->shader = NULL;
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { rgba, (UINT)row, 0 };
    HRESULT hr = ID3D11Device_CreateTexture2D(display->device, &td, &init, &display->image);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(display->device, (ID3D11Resource *)display->image, NULL, &display->image_srv);
    if (SUCCEEDED(hr) && !display->sampler) {
        D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR, .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP,
            .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP, .ComparisonFunc = D3D11_COMPARISON_NEVER, .MaxAnisotropy = 1 };
        hr = ID3D11Device_CreateSamplerState(display->device, &sd, &display->sampler);
    }
    ID3DBlob *vs_blob = NULL, *fs_blob = NULL;
    BpWinShaderRenderer *r = NULL;
    if (SUCCEEDED(hr)) {
        vs_blob = bp_win_compile_blob(k_image_hlsl, sizeof(k_image_hlsl) - 1u, "shader_vs", "vs_5_0");
        fs_blob = bp_win_compile_blob(k_image_hlsl, sizeof(k_image_hlsl) - 1u, "shader_fs", "ps_5_0");
        r = (BpWinShaderRenderer *)calloc(1, sizeof(*r));
        if (vs_blob && fs_blob && r) {
            r->kind = BP_MODE_IMAGE; r->display = display; r->context = display->context;
            hr = ID3D11Device_CreateVertexShader(display->device, vs_blob->lpVtbl->GetBufferPointer(vs_blob), vs_blob->lpVtbl->GetBufferSize(vs_blob), NULL, &r->vs);
            if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(display->device, fs_blob->lpVtbl->GetBufferPointer(fs_blob), fs_blob->lpVtbl->GetBufferSize(fs_blob), NULL, &r->fs);
        } else hr = E_OUTOFMEMORY;
    }
    if (vs_blob) ID3D10Blob_Release(vs_blob); if (fs_blob) ID3D10Blob_Release(fs_blob);
    if (SUCCEEDED(hr) && r) {
        r->frame_cb = bp_win_cbuffer(display->device, sizeof(BpShaderFrame));
        r->params_cb = bp_win_cbuffer(display->device, 16u);
        float image_params[4] = { (float)width, (float)height, (float)scale_mode, 0 };
        if (r->frame_cb && r->params_cb) err = bp_win_set_cb(display->context, r->params_cb, image_params, sizeof(image_params));
        else err = BP_ERR_INTERNAL;
    }
    if (err != BP_OK || FAILED(hr)) {
        bp_win_shader_destroy(r);
        bp_win_image_clear(display);
        return err != BP_OK ? err : bp_win_hr(hr);
    }
    display->scale_mode = scale_mode;
    display->shader = r;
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
static HRESULT bp_win_create_device(ID3D11Device **device, ID3D11DeviceContext **context) {
    static const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    D3D_FEATURE_LEVEL level;
    UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    HRESULT hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2, D3D11_SDK_VERSION, device, &level, context);
    if (FAILED(hr)) hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2, D3D11_SDK_VERSION, device, &level, context);
    return hr;
}
BpErr bp_host_render_shader_png(const char *msl_src, size_t msl_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, const char *out_png_path) {
    if (!msl_src || msl_len == 0 || !out_png_path || width <= 0 || height <= 0 ||
        (UINT)width > BP_MAX_TEXTURE_DIM || (UINT)height > BP_MAX_TEXTURE_DIM) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row) return BP_ERR_INVALID_ARG;
    ID3D11Device *device = NULL;
    ID3D11DeviceContext *context = NULL;
    HRESULT hr = bp_win_create_device(&device, &context);
    if (FAILED(hr)) return bp_win_hr(hr);
    BpWinDisplay display = {0};
    ID3D11Texture2D *target = NULL, *staging = NULL;
    ID3D11RenderTargetView *rtv = NULL;
    uint8_t *rgba = NULL;
    BpErr err = BP_OK;
    display.device = device;
    display.context = context;
    display.width = (UINT)width;
    display.height = (UINT)height;
    display.render_scale = 1.0f;
    display.monitor.scale_milli = 1000;
    D3D11_RASTERIZER_DESC raster = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE, .DepthClipEnable = TRUE };
    hr = ID3D11Device_CreateRasterizerState(device, &raster, &display.rasterizer);
    if (FAILED(hr)) { ID3D11DeviceContext_Release(context); ID3D11Device_Release(device); return bp_win_hr(hr); }
    D3D11_TEXTURE2D_DESC td = { (UINT)width, (UINT)height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0 };
    hr = ID3D11Device_CreateTexture2D(device, &td, NULL, &target);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)target, NULL, &rtv);
    display.rtv = rtv;
    if (SUCCEEDED(hr)) err = bp_win_shader_attach(&display, msl_src, msl_len, params, params_len, NULL);
    if (err == BP_OK) {
        float clear[4] = { 0, 0, 0, 1 };
        ID3D11DeviceContext_ClearRenderTargetView(context, rtv, clear);
        err = bp_win_shader_draw(display.shader, time_sec);
    }
    td.Usage = D3D11_USAGE_STAGING;
    td.BindFlags = 0;
    td.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (err == BP_OK && FAILED(hr = ID3D11Device_CreateTexture2D(device, &td, NULL, &staging))) err = bp_win_hr(hr);
    if (err == BP_OK) {
        ID3D11DeviceContext_CopyResource(context, (ID3D11Resource *)staging, (ID3D11Resource *)target);
        D3D11_MAPPED_SUBRESOURCE mapped;
        if (FAILED(hr = ID3D11DeviceContext_Map(context, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &mapped))) err = bp_win_hr(hr);
        else {
            rgba = (uint8_t *)malloc(row * (size_t)height);
            if (!rgba) err = BP_ERR_INTERNAL;
            else for (int32_t y = 0; y < height; y++) memcpy(rgba + (size_t)y * row, (const uint8_t *)mapped.pData + (size_t)y * mapped.RowPitch, row);
            ID3D11DeviceContext_Unmap(context, (ID3D11Resource *)staging, 0);
        }
    }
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
