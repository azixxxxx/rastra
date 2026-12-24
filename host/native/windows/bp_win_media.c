// IMFMediaEngineEx rendering-mode backend for Bloodpaper.
#include "bp_win_internal.h"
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
    IDCompositionVisual *visual;
    IDCompositionVisual *container;
    UINT reset_token;
    int32_t scale_mode;
    bool com_initialized;
    bool mf_initialized;
    LONG failed;
};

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
    (void)This; (void)event; (void)param1; (void)param2;
    return S_OK;
}

static IMFMediaEngineNotifyVtbl g_notify_vtbl = { bp_media_qi, bp_media_addref, bp_media_release, bp_media_event };
// Process-lifetime callback: Media Engine may deliver a final event during Shutdown.
static BpMediaNotify g_notify = { .base.lpVtbl = &g_notify_vtbl, .refs = 1 };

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
    if (!converted) { free(wide); return NULL; }
    bool unc = wide[0] == L'\\' && wide[1] == L'\\';
    if (unc) {
        wcscpy_s(converted, len + 9u, L"file://");
        for (size_t i = 2; i < len; i++) converted[i + 5] = wide[i] == L'\\' ? L'/' : wide[i];
        converted[len + 5] = L'\0';
    } else {
        wcscpy_s(converted, len + 9u, L"file:///");
        for (size_t i = 0; i < len; i++) converted[i + 8] = wide[i] == L'\\' ? L'/' : wide[i];
        converted[len + 8] = L'\0';
    }
    free(wide);
    BSTR url = SysAllocString(converted);
    free(converted);
    return url;
}

void bp_win_media_on_tick(BpWinMediaRenderer *renderer) { (void)renderer; }
BpErr bp_win_media_draw(BpWinMediaRenderer *renderer) {
    if (!renderer || !renderer->display) return BP_ERR_INVALID_ARG;
    return InterlockedCompareExchange(&renderer->failed, 0, 0) ? BP_ERR_INTERNAL : BP_OK;
}

void bp_win_media_rebind(BpWinMediaRenderer *renderer, BpWinDisplay *display) {
    if (renderer) renderer->display = display;
}

void bp_win_media_destroy(BpWinMediaRenderer *r) {
    if (!r) return;
    bool was_active = r->display && r->display->media == r;
    if (was_active) r->display->media = NULL;
    if (r->engine) IMFMediaEngineEx_Pause(r->engine);
    if (was_active && r->display && r->display->dcomp_target && r->display->visual) {
        IDCompositionTarget_SetRoot(r->display->dcomp_target, r->display->visual);
        if (r->display->dcomp) IDCompositionDevice_Commit(r->display->dcomp);
    }
    if (r->engine) {
        IMFMediaEngineEx_Shutdown(r->engine);
        IMFMediaEngineEx_Release(r->engine);
    }
    if (r->manager) IMFDXGIDeviceManager_Release(r->manager);
    if (r->visual) IDCompositionVisual_Release(r->visual);
    if (r->container) IDCompositionVisual_Release(r->container);
    if (r->mf_initialized) bp_media_mf_release();
    if (r->com_initialized) CoUninitialize();
    free(r);
}

BpErr bp_win_media_attach(BpWinDisplay *display, const char *path, int32_t scale_mode,
    int32_t volume, bool muted, BpWinMediaRenderer **out) {
    if (out) *out = NULL;
    if (!display || !display->device || !display->context || !display->dcomp || !display->dcomp_target ||
        !display->visual || !path || !*path || scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH)
        return BP_ERR_INVALID_ARG;
    BpErr err = bp_media_check_device(display);
    if (err != BP_OK) return err;
    bool missing = false;
    BSTR url = bp_media_url(path, &missing);
    if (!url) return missing ? BP_ERR_NOT_FOUND : BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool com_init = SUCCEEDED(hr);
    if (hr == RPC_E_CHANGED_MODE) hr = S_OK;
    BpWinMediaRenderer *r = (BpWinMediaRenderer *)calloc(1, sizeof(*r));
    if (!r) { SysFreeString(url); if (com_init) CoUninitialize(); return BP_ERR_INTERNAL; }
    r->display = display; r->scale_mode = scale_mode; r->com_initialized = com_init;
    IMFAttributes *attrs = NULL;
    IMFMediaEngineClassFactory *factory = NULL;
    IMFMediaEngine *engine = NULL;
    if (SUCCEEDED(hr)) { hr = bp_media_mf_acquire(); if (SUCCEEDED(hr)) r->mf_initialized = true; }
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(display->dcomp, &r->container);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(display->dcomp, &r->visual);
    if (SUCCEEDED(hr)) hr = IDCompositionVisual_AddVisual(r->container, r->visual, TRUE, NULL);
    if (SUCCEEDED(hr)) hr = MFCreateDXGIDeviceManager(&r->reset_token, &r->manager);
    if (SUCCEEDED(hr)) hr = IMFDXGIDeviceManager_ResetDevice(r->manager, (IUnknown *)display->device, r->reset_token);
    if (SUCCEEDED(hr)) hr = MFCreateAttributes(&attrs, 3);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_CALLBACK, (IUnknown *)&g_notify.base);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_DXGI_MANAGER, (IUnknown *)r->manager);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_PLAYBACK_VISUAL, (IUnknown *)r->visual);
    if (SUCCEEDED(hr)) hr = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IMFMediaEngineClassFactory, (void **)&factory);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineClassFactory_CreateInstance(factory, 0, attrs, &engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngine_QueryInterface(engine, &IID_IMFMediaEngineEx, (void **)&r->engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetLoop(r->engine, TRUE);
    if (SUCCEEDED(hr)) hr = bp_win_media_set_audio(r, volume, muted);
    if (SUCCEEDED(hr)) hr = IDCompositionTarget_SetRoot(display->dcomp_target, r->container);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_Commit(display->dcomp);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetSource(r->engine, url);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_Load(r->engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_Play(r->engine);
    if (factory) IMFMediaEngineClassFactory_Release(factory);
    if (engine) IMFMediaEngine_Release(engine);
    if (attrs) IMFAttributes_Release(attrs);
    SysFreeString(url);
    if (FAILED(hr)) { bp_win_media_destroy(r); return bp_media_hr(hr); }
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
    HRESULT hr = paused ? IMFMediaEngineEx_Pause(renderer->engine) : IMFMediaEngineEx_Play(renderer->engine);
    return bp_media_hr(hr);
}
