#include "bp_win_private.h"

#include <bcrypt.h>
#include <d3dcompiler.h>
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wincodec.h>
#ifdef BP_WIN_HAS_DXBC
#include "bp_win_dxbc_gen.h"
#endif

#define BP_MAX_CACHE_BYTES (64u * 1024u * 1024u)

#define BP_SHADER_CACHE_SLOTS 8u
#define BP_FX_CACHE_SLOTS 8u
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

static const IID BP_IID_ID3DBlob = {
    0x8ba5fb08, 0x5195, 0x40e2, { 0xac, 0x58, 0x0d, 0x98, 0x9c, 0x3a, 0x01, 0x02 }
};

static HRESULT STDMETHODCALLTYPE bp_blob_query(ID3DBlob *This, REFIID iid, void **out) {
    if (!out) return E_POINTER;
    *out = NULL;
    if (IsEqualIID(iid, &IID_IUnknown) || IsEqualIID(iid, &BP_IID_ID3DBlob)) {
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

static ID3DBlob *bp_blob_copy(const void *source, SIZE_T size) {
    if (!size) return NULL;
    BpShaderBlob *copy = (BpShaderBlob *)calloc(1, sizeof(*copy));
    if (!copy) return NULL;
    copy->bytes = (uint8_t *)malloc(size);
    if (!copy->bytes) { free(copy); return NULL; }
    memcpy(copy->bytes, source, size);
    copy->size = size; copy->base.lpVtbl = &bp_blob_vtbl; copy->refs = 1;
    return &copy->base;
}

typedef HRESULT (WINAPI *BpD3DCompileFn)(LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO *, ID3DInclude *,
    LPCSTR, LPCSTR, UINT, UINT, ID3DBlob **, ID3DBlob **);
static SRWLOCK g_compiler_lock;
static HMODULE g_compiler_mod;
static BpD3DCompileFn g_d3d_compile;
static uint32_t g_compiler_active;
static uint64_t g_compiler_last_ms;

static BpD3DCompileFn bp_win_compiler_acquire(void) {
    AcquireSRWLockExclusive(&g_compiler_lock);
    if (!g_compiler_mod) {
        g_compiler_mod = LoadLibraryExW(L"d3dcompiler_47.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (g_compiler_mod) {
            g_d3d_compile = (BpD3DCompileFn)GetProcAddress(g_compiler_mod, "D3DCompile");
            if (!g_d3d_compile) { FreeLibrary(g_compiler_mod); g_compiler_mod = NULL; }
        }
    }
    BpD3DCompileFn fn = g_d3d_compile;
    if (fn) g_compiler_active++;
    ReleaseSRWLockExclusive(&g_compiler_lock);
    return fn;
}

static void bp_win_compiler_release(void) {
    AcquireSRWLockExclusive(&g_compiler_lock);
    if (g_compiler_active > 0u) {
        g_compiler_active--;
        g_compiler_last_ms = GetTickCount64();
    }
    ReleaseSRWLockExclusive(&g_compiler_lock);
}

uint64_t bp_win_compiler_unload_wait_ms(uint64_t idle_ms) {
    AcquireSRWLockShared(&g_compiler_lock);
    uint64_t wait = UINT64_MAX;
    if (g_compiler_mod) {
        if (g_compiler_active > 0u) wait = idle_ms;
        else {
            uint64_t now = GetTickCount64();
            uint64_t elapsed = now >= g_compiler_last_ms ? (now - g_compiler_last_ms) : 0u;
            wait = elapsed >= idle_ms ? 0u : (idle_ms - elapsed);
        }
    }
    ReleaseSRWLockShared(&g_compiler_lock);
    return wait;
}

bool bp_win_compiler_maybe_unload(uint64_t idle_ms) {
    AcquireSRWLockExclusive(&g_compiler_lock);
    bool unloaded = false;
    if (g_compiler_mod && g_compiler_active == 0u) {
        uint64_t now = GetTickCount64();
        if (now >= g_compiler_last_ms && (now - g_compiler_last_ms) >= idle_ms) {
            FreeLibrary(g_compiler_mod);
            g_compiler_mod = NULL; g_d3d_compile = NULL; g_compiler_last_ms = 0u;
            unloaded = true;
        }
    }
    ReleaseSRWLockExclusive(&g_compiler_lock);
    return unloaded;
}

ID3DBlob *bp_win_compile_blob(const char *source, size_t len, const char *entry, const char *profile) {
    if (!source || !entry || !profile) return NULL;
#ifdef BP_WIN_HAS_DXBC
    if (source == bp_win_k_image_hlsl) {
        if (!strcmp(entry, "shader_vs")) return bp_blob_copy(bp_image_vs, sizeof(bp_image_vs));
        if (!strcmp(entry, "shader_fs")) return bp_blob_copy(bp_image_fs, sizeof(bp_image_fs));
    } else if (source == bp_transition_hlsl) {
        if (!strcmp(entry, "vs")) return bp_blob_copy(bp_transition_vs, sizeof(bp_transition_vs));
        if (!strcmp(entry, "fs")) return bp_blob_copy(bp_transition_fs, sizeof(bp_transition_fs));
    }
#endif
    char target[64];
    int tn = snprintf(target, sizeof(target), "%s:%s", profile, entry);
    if (tn < 0 || (size_t)tn >= sizeof(target)) return NULL;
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
    BpD3DCompileFn compile = bp_win_compiler_acquire();
    if (!compile) return NULL;
    ID3DBlob *blob = NULL, *errors = NULL;
    HRESULT hr = compile(source, len, NULL, NULL, NULL, entry, profile,
        D3DCOMPILE_OPTIMIZATION_LEVEL1, 0, &blob, &errors);
    if (errors) {
        fprintf(stderr, "rastra: HLSL %s: %s\n", entry, (const char *)errors->lpVtbl->GetBufferPointer(errors));
        ID3D10Blob_Release(errors);
    }
    ID3DBlob *owned = SUCCEEDED(hr) && blob ? bp_blob_copy(ID3D10Blob_GetBufferPointer(blob), ID3D10Blob_GetBufferSize(blob)) : NULL;
    if (blob) ID3D10Blob_Release(blob);
    bp_win_compiler_release();
    blob = owned;
    if (FAILED(hr) || !blob) { if (blob) ID3D10Blob_Release(blob); return NULL; }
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
    slots[slot].hash = hash; slots[slot].blob = blob;
    slots[slot].used_seq = InterlockedIncrement64(&g_shader_cache_seq);
    ID3D10Blob_AddRef(blob);
    ReleaseSRWLockExclusive(&g_shader_cache_lock);
    return blob;
}

static UINT bp_wic_read_orientation(IWICBitmapFrameDecode *frame) {
    IWICMetadataQueryReader *reader = NULL;
    if (FAILED(IWICBitmapFrameDecode_GetMetadataQueryReader(frame, &reader)) || !reader) return 1u;
    static const wchar_t *const keys[3] = {
        L"/app1/ifd/{ushort=274}", L"/ifd/{ushort=274}", L"/xmp/tiff:Orientation"
    };
    UINT orient = 1u;
    PROPVARIANT val; PropVariantInit(&val);
    for (UINT k = 0; k < 3u; k++) {
        if (SUCCEEDED(IWICMetadataQueryReader_GetMetadataByName(reader, keys[k], &val))) {
            if (val.vt == VT_UI2) orient = val.uiVal;
            else if (val.vt == VT_UI4) orient = val.ulVal;
            else if (val.vt == VT_LPSTR && val.pszVal) orient = (UINT)strtoul(val.pszVal, NULL, 10);
            else if (val.vt == VT_LPWSTR && val.pwszVal) orient = (UINT)wcstoul(val.pwszVal, NULL, 10);
            PropVariantClear(&val); break;
        }
        PropVariantClear(&val);
    }
    IWICMetadataQueryReader_Release(reader);
    return (orient >= 1u && orient <= 8u) ? orient : 1u;
}

static WICBitmapTransformOptions bp_wic_orient_transform(UINT orient) {
    switch (orient) {
    case 2u: return WICBitmapTransformFlipHorizontal;
    case 3u: return WICBitmapTransformRotate180;
    case 4u: return WICBitmapTransformFlipVertical;
    case 5u: return (WICBitmapTransformOptions)(WICBitmapTransformFlipHorizontal | WICBitmapTransformRotate270);
    case 6u: return WICBitmapTransformRotate90;
    case 7u: return (WICBitmapTransformOptions)(WICBitmapTransformFlipHorizontal | WICBitmapTransformRotate90);
    case 8u: return WICBitmapTransformRotate270;
    default: return WICBitmapTransformRotate0;
    }
}

static void bp_wic_scaled_dims(UINT raw_w, UINT raw_h, UINT orient, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, UINT *out_sw, UINT *out_sh) {
    bool rotated = orient >= 5u && orient <= 8u;
    UINT vis_w = rotated ? raw_h : raw_w, vis_h = rotated ? raw_w : raw_h;
    UINT ow = vis_w, oh = vis_h;
    if (target_w > 0u && target_h > 0u) {
        if (scale_mode == BP_SCALE_STRETCH) {
            ow = vis_w > target_w ? target_w : vis_w;
            oh = vis_h > target_h ? target_h : vis_h;
        } else {
            double sx = (double)target_w / (double)vis_w, sy = (double)target_h / (double)vis_h;
            double s = (scale_mode == BP_SCALE_FIT) ? (sx < sy ? sx : sy) : (sx > sy ? sx : sy);
            if (s < 1.0) { ow = (UINT)ceil((double)vis_w * s); oh = (UINT)ceil((double)vis_h * s); }
        }
        if (ow == 0u) ow = 1u; else if (ow > vis_w) ow = vis_w;
        if (oh == 0u) oh = 1u; else if (oh > vis_h) oh = vis_h;
    }
    *out_sw = rotated ? oh : ow; *out_sh = rotated ? ow : oh;
}

static BpErr bp_win_wic_decode(const char *path, uint64_t max_bytes, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, bool apply_exif, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    if (!path || !out_pixels || !out_width || !out_height) return BP_ERR_INVALID_ARG;
    *out_pixels = NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool uninit = SUCCEEDED(hr);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) { free(wide); return BP_ERR_IO; }
    IWICImagingFactory *factory = NULL; IWICBitmapDecoder *decoder = NULL;
    IWICBitmapFrameDecode *frame = NULL; IWICBitmapScaler *scaler = NULL;
    IWICBitmapFlipRotator *rotator = NULL; IWICFormatConverter *converter = NULL;
    uint8_t *pixels = NULL;
    UINT raw_w = 0, raw_h = 0, final_w = 0, final_h = 0;
    hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IWICImagingFactory, (void **)&factory);
    if (SUCCEEDED(hr) && factory) hr = IWICImagingFactory_CreateDecoderFromFilename(factory,
        wide, NULL, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &decoder);
    if (SUCCEEDED(hr) && decoder) hr = IWICBitmapDecoder_GetFrame(decoder, 0, &frame);
    if (SUCCEEDED(hr) && frame) hr = IWICBitmapFrameDecode_GetSize(frame, &raw_w, &raw_h);
    if (SUCCEEDED(hr) && (!raw_w || !raw_h || raw_w > BP_WIN_MAX_TEXTURE_DIM || raw_h > BP_WIN_MAX_TEXTURE_DIM))
        hr = E_INVALIDARG;
    UINT orient = (SUCCEEDED(hr) && apply_exif) ? bp_wic_read_orientation(frame) : 1u;
    UINT sw = raw_w, sh = raw_h;
    if (SUCCEEDED(hr)) bp_wic_scaled_dims(raw_w, raw_h, orient, target_w, target_h, scale_mode, &sw, &sh);
    IWICBitmapSource *src = (IWICBitmapSource *)frame;
    if (SUCCEEDED(hr) && (sw < raw_w || sh < raw_h)) {
        hr = IWICImagingFactory_CreateBitmapScaler(factory, &scaler);
        if (SUCCEEDED(hr) && scaler) hr = IWICBitmapScaler_Initialize(scaler, src, sw, sh, WICBitmapInterpolationModeFant);
        if (SUCCEEDED(hr)) src = (IWICBitmapSource *)scaler;
    }
    if (SUCCEEDED(hr) && orient > 1u) {
        hr = IWICImagingFactory_CreateBitmapFlipRotator(factory, &rotator);
        if (SUCCEEDED(hr) && rotator) hr = IWICBitmapFlipRotator_Initialize(rotator, src, bp_wic_orient_transform(orient));
        if (SUCCEEDED(hr)) src = (IWICBitmapSource *)rotator;
    }
    if (SUCCEEDED(hr)) hr = IWICImagingFactory_CreateFormatConverter(factory, &converter);
    WICPixelFormatGUID rgba = GUID_WICPixelFormat32bppRGBA;
    if (SUCCEEDED(hr) && converter) hr = IWICFormatConverter_Initialize(converter,
        src, &rgba, WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom);
    if (SUCCEEDED(hr) && converter) hr = IWICFormatConverter_GetSize(converter, &final_w, &final_h);
    if (SUCCEEDED(hr) && (!final_w || !final_h || final_w > BP_WIN_MAX_TEXTURE_DIM || final_h > BP_WIN_MAX_TEXTURE_DIM ||
        (uint64_t)final_w * (uint64_t)final_h * 4u > max_bytes || (uint64_t)final_w * (uint64_t)final_h * 4u > UINT_MAX))
        hr = E_INVALIDARG;
    if (SUCCEEDED(hr) && converter) {
        size_t row = (size_t)final_w * 4u, total = row * (size_t)final_h;
        pixels = (uint8_t *)malloc(total);
        if (pixels) hr = IWICFormatConverter_CopyPixels(converter, NULL, (UINT)row, (UINT)total, pixels);
        else hr = E_OUTOFMEMORY;
    }
    if (converter) IWICFormatConverter_Release(converter);
    if (rotator) IWICBitmapFlipRotator_Release(rotator);
    if (scaler) IWICBitmapScaler_Release(scaler);
    if (frame) IWICBitmapFrameDecode_Release(frame);
    if (decoder) IWICBitmapDecoder_Release(decoder);
    if (factory) IWICImagingFactory_Release(factory);
    if (uninit) CoUninitialize();
    free(wide);
    if (FAILED(hr) || !pixels) { free(pixels); return hr == E_INVALIDARG ? BP_ERR_INVALID_ARG : BP_ERR_IO; }
    *out_pixels = pixels; *out_width = (int32_t)final_w; *out_height = (int32_t)final_h;
    return BP_OK;
}

BpErr bp_win_load_image_rgba_bounded(const char *path, uint64_t max_bytes,
    uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    return bp_win_wic_decode(path, max_bytes, 0u, 0u, BP_SCALE_FILL, false, out_pixels, out_width, out_height);
}

BpErr bp_win_load_image_rgba_scaled(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    if (!path || !out_pixels || !out_width || !out_height) return BP_ERR_INVALID_ARG;
    if (bp_win_image_cache_get(path, target_w, target_h, scale_mode, out_pixels, out_width, out_height))
        return BP_OK;
    uint64_t fsize = 0, mtime = 0;
    bool has_stat = bp_win_image_cache_stat(path, &fsize, &mtime);
    BpErr err = bp_win_wic_decode(path, 256u * 1024u * 1024u, target_w, target_h, scale_mode, true,
        out_pixels, out_width, out_height);
    if (err == BP_OK && has_stat) {
        bp_win_image_cache_put(path, target_w, target_h, scale_mode, fsize, mtime,
            *out_pixels, *out_width, *out_height);
    }
    return err;
}

BpErr bp_win_load_image_rgba(const char *path, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    return bp_win_load_image_rgba_bounded(path, 256u * 1024u * 1024u, out_pixels, out_width, out_height);
}
