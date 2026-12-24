// IMFMediaEngineEx frame-server renderer for Bloodpaper.
#include "bp_win_internal.h"
#include <d3dcompiler.h>
#include <mfmediaengine.h>
#include <combaseapi.h>
#include <objbase.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct BpWinMediaRenderer BpWinMediaRenderer;
typedef struct BpMediaNotify {
    IMFMediaEngineNotify base;
    BpWinMediaRenderer *owner;
    LONG refs;
} BpMediaNotify;

struct BpWinMediaRenderer {
    BpWinDisplay *display;
    IMFMediaEngineEx *engine;
    IMFDXGIDeviceManager *manager;
    ID3D11Texture2D *texture;
    ID3D11ShaderResourceView *srv;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11SamplerState *sampler;
    BpMediaNotify notify;
    UINT reset_token;
    int32_t scale_mode;
    bool com_initialized;
    bool mf_initialized;
    bool has_frame;
    LONG paused;
    LONG failed;
    LONG wants_play;
};

static const char k_media_hlsl[] =
    "Texture2D tex : register(t0); SamplerState samp : register(s0);"
    "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };"
    "VOut shader_vs(uint id : SV_VertexID) { float2 p = float2((id == 1) ? 3.0 : -1.0, (id == 2) ? 3.0 : -1.0); "
    "VOut o; o.pos = float4(p, 0, 1); o.uv = p * 0.5 + 0.5; return o; }"
    "float4 shader_fs(VOut i) : SV_Target0 { return tex.Sample(samp, i.uv); }";
static LONG g_mf_refs;

static BpErr bp_media_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) return BP_ERR_DEVICE_LOST;
    if (hr == E_INVALIDARG) return BP_ERR_INVALID_ARG;
    if (hr == E_OUTOFMEMORY) return BP_ERR_INTERNAL;
    return BP_ERR_IO;
}

static BpErr bp_media_check_device(BpWinDisplay *d) {
    if (d->device_lost) return BP_ERR_DEVICE_LOST;
    ID3D11Device *dev = NULL;
    ID3D11DeviceContext_GetDevice(d->context, &dev);
    HRESULT hr = dev ? ID3D11Device_GetDeviceRemovedReason(dev) : E_POINTER;
    if (dev) ID3D11Device_Release(dev);
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) d->device_lost = true;
    return bp_media_hr(hr);
}

static HRESULT bp_media_mf_acquire(void) {
    if (InterlockedIncrement(&g_mf_refs) != 1) return S_OK;
    HRESULT hr = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    if (FAILED(hr)) InterlockedDecrement(&g_mf_refs);
    return hr;
}

static void bp_media_mf_release(void) {
    if (InterlockedDecrement(&g_mf_refs) == 0) MFShutdown();
}

static HRESULT STDMETHODCALLTYPE bp_media_qi(IMFMediaEngineNotify *This, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMFMediaEngineNotify)) {
        *ppv = This;
        IMFMediaEngineNotify_AddRef(This);
        return S_OK;
    }
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE bp_media_addref(IMFMediaEngineNotify *This) {
    return (ULONG)InterlockedIncrement(&((BpMediaNotify *)This)->refs);
}

static ULONG STDMETHODCALLTYPE bp_media_release(IMFMediaEngineNotify *This) {
    return (ULONG)InterlockedDecrement(&((BpMediaNotify *)This)->refs);
}

static HRESULT STDMETHODCALLTYPE bp_media_event(IMFMediaEngineNotify *This, DWORD event, DWORD_PTR param1, DWORD param2) {
    (void)param1;
    (void)param2;
    BpWinMediaRenderer *r = ((BpMediaNotify *)This)->owner;
    if (!r) return S_OK;
    if (event == MF_MEDIA_ENGINE_EVENT_ERROR || event == MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR) {
        InterlockedExchange(&r->failed, 1);
        return S_OK;
    }
    if (event == MF_MEDIA_ENGINE_EVENT_CANPLAY || event == MF_MEDIA_ENGINE_EVENT_LOADEDDATA ||
        event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY || event == MF_MEDIA_ENGINE_EVENT_ENDED) {
        if (!InterlockedCompareExchange(&r->paused, 0, 0) && InterlockedCompareExchange(&r->wants_play, 0, 0) && r->engine)
            IMFMediaEngineEx_Play(r->engine);
    }
    return S_OK;
}

static IMFMediaEngineNotifyVtbl g_notify_vtbl = { bp_media_qi, bp_media_addref, bp_media_release, bp_media_event };

static BSTR bp_media_url(const char *path, bool *missing) {
    *missing = false;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return NULL;
    bool remote = strncmp(path, "http://", 7) == 0 || strncmp(path, "https://", 8) == 0;
    if (!remote && GetFileAttributesW(wide) == INVALID_FILE_ATTRIBUTES) {
        *missing = true;
        free(wide);
        return NULL;
    }
    if (remote) {
        BSTR url = SysAllocString(wide);
        free(wide);
        return url;
    }
    size_t len = wcslen(wide);
    wchar_t *converted = (wchar_t *)malloc((len + 9u) * sizeof(wchar_t));
    if (!converted) {
        free(wide);
        return NULL;
    }
    bool unc = wide[0] == L'\\' && wide[1] == L'\\';
    if (unc) {
        wcscpy_s(converted, len + 9u, L"file://");
        for (size_t i = 2; i < len; i++) converted[i + 5] = (wide[i] == L'\\') ? L'/' : wide[i];
        converted[len + 5] = L'\0';
    } else {
        wcscpy_s(converted, len + 9u, L"file:///");
        for (size_t i = 0; i < len; i++) converted[i + 8] = (wide[i] == L'\\') ? L'/' : wide[i];
        converted[len + 8] = L'\0';
    }
    free(wide);
    BSTR url = SysAllocString(converted);
    free(converted);
    return url;
}

static HRESULT bp_media_create_shaders(BpWinMediaRenderer *r) {
    ID3DBlob *vs = NULL, *fs = NULL, *errors = NULL;
    HRESULT hr = D3DCompile(k_media_hlsl, sizeof(k_media_hlsl) - 1u, NULL, NULL, NULL, "shader_vs", "vs_5_0", D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &vs, &errors);
    if (FAILED(hr) && errors) fprintf(stderr, "bloodpaper: media vertex shader: %s\n", (const char *)errors->lpVtbl->GetBufferPointer(errors));
    if (errors) { ID3D10Blob_Release(errors); errors = NULL; }
    if (SUCCEEDED(hr)) hr = D3DCompile(k_media_hlsl, sizeof(k_media_hlsl) - 1u, NULL, NULL, NULL, "shader_fs", "ps_5_0", D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &fs, &errors);
    if (FAILED(hr) && errors) fprintf(stderr, "bloodpaper: media pixel shader: %s\n", (const char *)errors->lpVtbl->GetBufferPointer(errors));
    if (errors) ID3D10Blob_Release(errors);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateVertexShader(r->display->device, vs->lpVtbl->GetBufferPointer(vs), vs->lpVtbl->GetBufferSize(vs), NULL, &r->vs);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(r->display->device, fs->lpVtbl->GetBufferPointer(fs), fs->lpVtbl->GetBufferSize(fs), NULL, &r->fs);
    if (vs) ID3D10Blob_Release(vs);
    if (fs) ID3D10Blob_Release(fs);
    return hr;
}

void bp_win_media_destroy(BpWinMediaRenderer *r) {
    if (!r) return;
    if (r->display && r->display->media == r) r->display->media = NULL;
    if (r->engine) {
        IMFMediaEngineEx_Pause(r->engine);
        IMFMediaEngineEx_Shutdown(r->engine);
        IMFMediaEngineEx_Release(r->engine);
    }
    if (r->manager) IMFDXGIDeviceManager_Release(r->manager);
    IMFMediaEngineNotify_Release(&r->notify.base);
    if (r->srv) ID3D11ShaderResourceView_Release(r->srv);
    if (r->texture) ID3D11Texture2D_Release(r->texture);
    if (r->sampler) ID3D11SamplerState_Release(r->sampler);
    if (r->vs) ID3D11VertexShader_Release(r->vs);
    if (r->fs) ID3D11PixelShader_Release(r->fs);
    if (r->mf_initialized) bp_media_mf_release();
    if (r->com_initialized) CoUninitialize();
    free(r);
}

BpErr bp_win_media_attach(BpWinDisplay *display, const char *path, int32_t scale_mode,
    int32_t volume, bool muted, BpWinMediaRenderer **out) {
    if (out) *out = NULL;
    if (!display || !display->device || !display->context || !display->rtv || !path || !*path ||
        display->width == 0 || display->height == 0 || scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    BpErr err = bp_media_check_device(display);
    if (err != BP_OK) return err;
    bool missing = false;
    BSTR url = bp_media_url(path, &missing);
    if (!url) return missing ? BP_ERR_NOT_FOUND : BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    BpWinMediaRenderer *r = (BpWinMediaRenderer *)calloc(1, sizeof(*r));
    if (!r) { SysFreeString(url); if (SUCCEEDED(hr)) CoUninitialize(); return BP_ERR_INTERNAL; }
    r->display = display;
    r->scale_mode = scale_mode;
    r->com_initialized = SUCCEEDED(hr);
    r->notify.base.lpVtbl = &g_notify_vtbl;
    r->notify.owner = r;
    r->notify.refs = 1;
    r->wants_play = 1;
    IMFAttributes *attrs = NULL;
    IMFMediaEngineClassFactory *factory = NULL;
    IMFMediaEngine *engine = NULL;
    if (SUCCEEDED(hr)) {
        hr = bp_media_mf_acquire();
        if (SUCCEEDED(hr)) r->mf_initialized = true;
    }
    D3D11_TEXTURE2D_DESC td = { display->width, display->height, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT,
        D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateTexture2D(display->device, &td, NULL, &r->texture);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(display->device, (ID3D11Resource *)r->texture, NULL, &r->srv);
    if (SUCCEEDED(hr)) hr = bp_media_create_shaders(r);
    if (SUCCEEDED(hr)) {
        D3D11_SAMPLER_DESC sd = { D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_CLAMP,
            D3D11_TEXTURE_ADDRESS_CLAMP, 0.0f, 1, D3D11_COMPARISON_NEVER, 0, 0, 0, 0, 0.0f, D3D11_FLOAT32_MAX };
        hr = ID3D11Device_CreateSamplerState(display->device, &sd, &r->sampler);
    }
    if (SUCCEEDED(hr)) hr = MFCreateDXGIDeviceManager(&r->reset_token, &r->manager);
    if (SUCCEEDED(hr)) hr = IMFDXGIDeviceManager_ResetDevice(r->manager, (IUnknown *)display->device, r->reset_token);
    if (SUCCEEDED(hr)) hr = MFCreateAttributes(&attrs, 3);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_CALLBACK, (IUnknown *)&r->notify.base);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_DXGI_MANAGER, (IUnknown *)r->manager);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUINT32(attrs, &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM);
    if (SUCCEEDED(hr)) hr = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IMFMediaEngineClassFactory, (void **)&factory);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineClassFactory_CreateInstance(factory, 0, attrs, &engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngine_QueryInterface(engine, &IID_IMFMediaEngineEx, (void **)&r->engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetLoop(r->engine, TRUE);
    if (SUCCEEDED(hr)) hr = bp_win_media_set_audio(r, volume, muted);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetSource(r->engine, url);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_Load(r->engine);
    if (factory) IMFMediaEngineClassFactory_Release(factory);
    if (engine) IMFMediaEngine_Release(engine);
    if (attrs) IMFAttributes_Release(attrs);
    SysFreeString(url);
    if (FAILED(hr)) {
        bp_win_media_destroy(r);
        return bp_media_hr(hr);
    }
    if (display->media) bp_win_media_destroy(display->media);
    display->media = r;
    if (out) *out = r;
    return BP_OK;
}

BpErr bp_win_media_set_audio(BpWinMediaRenderer *renderer, int32_t volume, bool muted) {
    if (!renderer || !renderer->engine) return BP_ERR_INVALID_ARG;
    double v = (double)volume / 100.0;
    if (v < 0) v = 0;
    if (v > 1) v = 1;
    HRESULT hr = IMFMediaEngineEx_SetVolume(renderer->engine, v);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetMuted(renderer->engine, muted ? TRUE : FALSE);
    return bp_media_hr(hr);
}

BpErr bp_win_media_set_paused(BpWinMediaRenderer *renderer, bool paused) {
    if (!renderer || !renderer->engine) return BP_ERR_INVALID_ARG;
    InterlockedExchange(&renderer->paused, paused ? 1 : 0);
    HRESULT hr = paused ? IMFMediaEngineEx_Pause(renderer->engine) : IMFMediaEngineEx_Play(renderer->engine);
    return bp_media_hr(hr);
}

BpErr bp_win_media_draw(BpWinMediaRenderer *renderer) {
    if (!renderer || !renderer->display) return BP_ERR_INVALID_ARG;
    BpWinDisplay *d = renderer->display;
    BpErr err = bp_media_check_device(d);
    if (err != BP_OK) return err;
    if (InterlockedCompareExchange(&renderer->failed, 0, 0)) return BP_ERR_INTERNAL;
    if (!InterlockedCompareExchange(&renderer->paused, 0, 0)) {
        LONGLONG pts = 0;
        HRESULT hr = IMFMediaEngineEx_OnVideoStreamTick(renderer->engine, &pts);
        if (SUCCEEDED(hr)) {
            RECT dst = { 0, 0, (LONG)d->width, (LONG)d->height };
            DWORD vw = 0, vh = 0;
            if (SUCCEEDED(IMFMediaEngineEx_GetNativeVideoSize(renderer->engine, &vw, &vh)) && vw && vh) {
                double ratio = ((double)d->width / (double)d->height) / ((double)vw / (double)vh);
                if (renderer->scale_mode == BP_SCALE_FIT) {
                    if (ratio > 1) { LONG h = (LONG)((double)d->height / ratio); dst.top = ((LONG)d->height - h) / 2; dst.bottom = dst.top + h; }
                    else { LONG w = (LONG)((double)d->width * ratio); dst.left = ((LONG)d->width - w) / 2; dst.right = dst.left + w; }
                } else if (renderer->scale_mode == BP_SCALE_FILL) {
                    if (ratio > 1) { LONG w = (LONG)((double)d->width * ratio); dst.left = ((LONG)d->width - w) / 2; dst.right = dst.left + w; }
                    else { LONG h = (LONG)((double)d->height / ratio); dst.top = ((LONG)d->height - h) / 2; dst.bottom = dst.top + h; }
                }
            }
            MFARGB border = { 0, 0, 0, 255 };
            hr = IMFMediaEngineEx_TransferVideoFrame(renderer->engine, (IUnknown *)renderer->texture, NULL, &dst, &border);
            if (FAILED(hr)) return bp_media_hr(hr);
            renderer->has_frame = true;
        } else if (hr != S_FALSE) return bp_media_hr(hr);
    }
    float clear[4] = {0, 0, 0, 1};
    ID3D11RenderTargetView *rtv = d->rtv;
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &rtv, NULL);
    ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
    ID3D11DeviceContext_ClearRenderTargetView(d->context, rtv, clear);
    if (!renderer->has_frame) return BP_OK;
    ID3D11ShaderResourceView *srv = renderer->srv;
    ID3D11SamplerState *sampler = renderer->sampler;
    ID3D11DeviceContext_IASetInputLayout(d->context, NULL);
    ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(d->context, renderer->vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(d->context, renderer->fs, NULL, 0);
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &srv);
    ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &sampler);
    ID3D11DeviceContext_OMSetBlendState(d->context, NULL, NULL, 0xffffffffu);
    ID3D11DeviceContext_Draw(d->context, 3, 0);
    return BP_OK;
}
