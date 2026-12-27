#include "bp_win_internal.h"

#include <bcrypt.h>
#include <d3dcompiler.h>
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wincodec.h>

#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)

#define BP_SHADER_CACHE_SLOTS 64u
#define BP_FX_CACHE_SLOTS 32u
typedef struct BpShaderCache { uint64_t hash; ID3DBlob *blob; volatile LONG64 used_seq; } BpShaderCache;
static BpShaderCache g_shader_cache[BP_SHADER_CACHE_SLOTS];
static BpShaderCache g_fx_cache[BP_FX_CACHE_SLOTS];
static volatile LONG64 g_shader_cache_seq = 0;
static SRWLOCK g_shader_cache_lock;

static uint64_t bp_shader_cache_hash(const char *src, size_t len, const char *target) {
    uint64_t h = 14695981039346656037ULL;
    for (size_t i = 0; i < len; i++) { h ^= (uint8_t)src[i]; h *= 1099511628211ULL; }
    h ^= 0xffULL; h *= 1099511628211ULL;
    for (size_t i = 0; target[i]; i++) { h ^= (uint8_t)target[i]; h *= 1099511628211ULL; }
    return h;
}

typedef struct BpShaderBlob {
    ID3DBlob base;
    uint8_t *bytes;
    SIZE_T size;
    LONG refs;
} BpShaderBlob;

static HRESULT STDMETHODCALLTYPE bp_blob_query(ID3DBlob *This, REFIID iid, void **out) {
    if (!out) return E_POINTER;
    *out = NULL;
    if (IsEqualIID(iid, &IID_IUnknown) || IsEqualIID(iid, &IID_ID3DBlob)) {
        *out = This; IUnknown_AddRef((IUnknown *)This); return S_OK;
    }
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE bp_blob_add(ID3DBlob *This) { return (ULONG)InterlockedIncrement(&((BpShaderBlob *)This)->refs); }
static ULONG STDMETHODCALLTYPE bp_blob_release(ID3DBlob *This) {
    BpShaderBlob *blob = (BpShaderBlob *)This;
    LONG left = InterlockedDecrement(&blob->refs);
    if (left != 0) return (ULONG)left;
    free(blob->bytes); free(blob); return 0u;
}
static LPVOID STDMETHODCALLTYPE bp_blob_pointer(ID3DBlob *This) { return ((BpShaderBlob *)This)->bytes; }
static SIZE_T STDMETHODCALLTYPE bp_blob_size(ID3DBlob *This) { return ((BpShaderBlob *)This)->size; }
static ID3D10BlobVtbl bp_blob_vtbl = { bp_blob_query, bp_blob_add, bp_blob_release, bp_blob_pointer, bp_blob_size };

static ID3DBlob *bp_blob_copy(ID3DBlob *source) {
    SIZE_T size = ID3D10Blob_GetBufferSize(source);
    BpShaderBlob *copy = (BpShaderBlob *)calloc(1, sizeof(*copy));
    if (!copy) return NULL;
    copy->bytes = (uint8_t *)malloc(size);
    if (!copy->bytes) { free(copy); return NULL; }
    memcpy(copy->bytes, ID3D10Blob_GetBufferPointer(source), size);
    copy->size = size; copy->base.lpVtbl = &bp_blob_vtbl; copy->refs = 1;
    return &copy->base;
}

typedef HRESULT (WINAPI *BpD3DCompileFn)(LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO *, ID3DInclude *,
    LPCSTR, LPCSTR, UINT, UINT, ID3DBlob **, ID3DBlob **);
static SRWLOCK g_compiler_lock;
static HMODULE g_compiler_mod;
static BpD3DCompileFn g_d3d_compile;

static BpD3DCompileFn bp_win_get_d3d_compile(void) {
    AcquireSRWLockShared(&g_compiler_lock);
    BpD3DCompileFn fn = g_d3d_compile;
    ReleaseSRWLockShared(&g_compiler_lock);
    if (fn) return fn;
    AcquireSRWLockExclusive(&g_compiler_lock);
    if (!g_compiler_mod) {
        g_compiler_mod = LoadLibraryExW(L"d3dcompiler_47.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (g_compiler_mod) g_d3d_compile = (BpD3DCompileFn)GetProcAddress(g_compiler_mod, "D3DCompile");
    }
    fn = g_d3d_compile;
    ReleaseSRWLockExclusive(&g_compiler_lock);
    return fn;
}

ID3DBlob *bp_win_compile_blob(const char *source, size_t len, const char *entry, const char *profile) {
    if (!source || !entry || !profile) return NULL;
    char target[64];
    if (snprintf(target, sizeof(target), "%s:%s", profile, entry) < 0) return NULL;
    uint64_t hash = bp_shader_cache_hash(source, len, target);
    bool is_fx = strncmp(entry, "fx_", 3u) == 0;
    BpShaderCache *slots = is_fx ? g_fx_cache : g_shader_cache;
    UINT count = is_fx ? BP_FX_CACHE_SLOTS : BP_SHADER_CACHE_SLOTS;
    AcquireSRWLockShared(&g_shader_cache_lock);
    ID3DBlob *cached = NULL;
    for (UINT i = 0; i < count; i++) if (slots[i].hash == hash && slots[i].blob) {
        cached = slots[i].blob;
        ID3D10Blob_AddRef(cached);
        InterlockedExchange64(&slots[i].used_seq, InterlockedIncrement64(&g_shader_cache_seq));
        break;
    }
    ReleaseSRWLockShared(&g_shader_cache_lock);
    if (cached) return cached;
    BpD3DCompileFn compile = bp_win_get_d3d_compile();
    if (!compile) return NULL;
    ID3DBlob *blob = NULL, *errors = NULL;
    HRESULT hr = compile(source, len, NULL, NULL, NULL, entry, profile,
        D3DCOMPILE_OPTIMIZATION_LEVEL1, 0, &blob, &errors);
    if (errors) {
        fprintf(stderr, "rastra: HLSL %s: %s\n", entry, (const char *)errors->lpVtbl->GetBufferPointer(errors));
        ID3D10Blob_Release(errors);
    }
    ID3DBlob *owned = SUCCEEDED(hr) && blob ? bp_blob_copy(blob) : NULL;
    if (blob) ID3D10Blob_Release(blob);
    blob = owned;
    if (FAILED(hr) || !blob) {
        if (blob) ID3D10Blob_Release(blob);
        return NULL;
    }
    AcquireSRWLockExclusive(&g_shader_cache_lock);
    UINT match = count, empty = count, victim = 0;
    LONG64 oldest = LLONG_MAX;
    for (UINT i = 0; i < count; i++) {
        if (slots[i].blob && slots[i].hash == hash) { match = i; break; }
        if (!slots[i].blob) { if (empty == count) empty = i; }
        else if (slots[i].used_seq < oldest) { oldest = slots[i].used_seq; victim = i; }
    }
    UINT slot = match < count ? match : (empty < count ? empty : victim);
    if (slots[slot].blob) ID3D10Blob_Release(slots[slot].blob);
    slots[slot].hash = hash;
    slots[slot].blob = blob;
    slots[slot].used_seq = InterlockedIncrement64(&g_shader_cache_seq);
    ID3D10Blob_AddRef(blob);
    ReleaseSRWLockExclusive(&g_shader_cache_lock);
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
    return bp_win_shared_device(device, context, false);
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
    if (device) { ID3D11Device_Release(device); bp_win_shared_device_release(); }
    return err;
}
