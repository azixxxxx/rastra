// IMFMediaEngineEx rendering-mode backend for Rastra.
#include "bp_win_private.h"
#include <mfmediaengine.h>
#include <combaseapi.h>
#include <objbase.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct BpMediaNotify { IMFMediaEngineNotify base; SRWLOCK lock; BpWinMediaRenderer *owner; LONG refs; } BpMediaNotify;
struct BpWinMediaRenderer {
    BpWinDisplay *display; IMFMediaEngineEx *engine; IMFDXGIDeviceManager *manager;
    IDCompositionVisual *visual; IDCompositionVisual *container; BpMediaNotify *notify;
    UINT reset_token; int32_t scale_mode;
    bool mf_initialized, root_bound, frame_server;
    LONG fail_hr, ready, layout_dirty;
    HANDLE ready_event;
    ID3D11Texture2D *video_tex; ID3D11ShaderResourceView *video_srv;
    UINT video_w, video_h; uint64_t last_draw_us;
};
static SRWLOCK g_mf_lock = SRWLOCK_INIT;
static uint32_t g_mf_refs;
static BpErr bp_media_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_OK;
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET ||
        hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR) return BP_ERR_DEVICE_LOST;
    return hr == E_INVALIDARG ? BP_ERR_INVALID_ARG : (hr == E_OUTOFMEMORY ? BP_ERR_INTERNAL : BP_ERR_IO);
}
static BpErr bp_media_err(BpWinDisplay *d, HRESULT hr) {
    BpErr err = bp_media_hr(hr);
    if (err == BP_ERR_DEVICE_LOST && d) d->device_lost = true;
    return err;
}
static BpErr bp_media_check_device(BpWinDisplay *d) {
    if (!d) return BP_ERR_INVALID_ARG;
    if (d->device_lost || !d->context) { d->device_lost = true; return BP_ERR_DEVICE_LOST; }
    ID3D11Device *dev = NULL;
    ID3D11DeviceContext_GetDevice(d->context, &dev);
    HRESULT hr = dev ? ID3D11Device_GetDeviceRemovedReason(dev) : E_POINTER;
    if (dev) ID3D11Device_Release(dev);
    return bp_media_err(d, hr);
}
static HRESULT bp_media_mf_acquire(void) {
    if (!bp_win_dll_ready(L"mfplat.dll")) return E_FAIL;
    AcquireSRWLockExclusive(&g_mf_lock);
    HRESULT hr = S_OK;
    if (g_mf_refs == 0u) hr = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    if (SUCCEEDED(hr)) g_mf_refs++;
    else fprintf(stderr, "rastra: MFStartup failed: 0x%08lx\n", (unsigned long)hr);
    ReleaseSRWLockExclusive(&g_mf_lock);
    return hr;
}
static void bp_media_mf_release(void) {
    AcquireSRWLockExclusive(&g_mf_lock);
    if (g_mf_refs > 0u && --g_mf_refs == 0u) MFShutdown();
    ReleaseSRWLockExclusive(&g_mf_lock);
}
static HRESULT STDMETHODCALLTYPE bp_media_qi(IMFMediaEngineNotify *This, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMFMediaEngineNotify)) {
        *ppv = This; IMFMediaEngineNotify_AddRef(This); return S_OK;
    }
    return E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE bp_media_addref(IMFMediaEngineNotify *This) { return (ULONG)InterlockedIncrement(&((BpMediaNotify *)This)->refs); }
static ULONG STDMETHODCALLTYPE bp_media_release(IMFMediaEngineNotify *This) {
    BpMediaNotify *n = (BpMediaNotify *)This;
    LONG left = InterlockedDecrement(&n->refs);
    if (left == 0) free(n);
    return (ULONG)left;
}
static HRESULT STDMETHODCALLTYPE bp_media_event(IMFMediaEngineNotify *This, DWORD event, DWORD_PTR param1, DWORD param2) {
    (void)param1;
    BpMediaNotify *n = (BpMediaNotify *)This;
    AcquireSRWLockShared(&n->lock);
    BpWinMediaRenderer *r = n->owner;
    if (r) {
        if (event == MF_MEDIA_ENGINE_EVENT_ERROR) {
            InterlockedExchange(&r->fail_hr, (LONG)(param2 ? (HRESULT)param2 : E_FAIL));
            if (r->ready_event) SetEvent(r->ready_event);
        } else if (event == MF_MEDIA_ENGINE_EVENT_FORMATCHANGE ||
                 event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA ||
                 event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY) {
            InterlockedExchange(&r->layout_dirty, 1);
            if (event == MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY) {
                InterlockedExchange(&r->ready, 1);
                if (r->ready_event) SetEvent(r->ready_event);
            }
        }
    }
    ReleaseSRWLockShared(&n->lock);
    return S_OK;
}
static IMFMediaEngineNotifyVtbl g_notify_vtbl = { bp_media_qi, bp_media_addref, bp_media_release, bp_media_event };
static BSTR bp_media_url(const char *path, bool *missing) {
    *missing = false;
    if (!bp_win_dll_ready(L"oleaut32.dll")) return NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return NULL;
    bool remote = strncmp(path, "http://", 7) == 0 || strncmp(path, "https://", 8) == 0;
    if (!remote && GetFileAttributesW(wide) == INVALID_FILE_ATTRIBUTES) {
        *missing = true; free(wide); return NULL;
    }
    if (remote) { BSTR url = SysAllocString(wide); free(wide); return url; }
    size_t len = wcslen(wide);
    size_t cap = len * 3u + 16u;
    wchar_t *converted = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!converted) { free(wide); return NULL; }
    bool verb_unc = !wcsncmp(wide, L"\\\\?\\UNC\\", 8);
    bool unc = verb_unc || (wide[0] == L'\\' && wide[1] == L'\\' && wcsncmp(wide, L"\\\\?\\", 4) != 0);
    size_t out = 0, i = verb_unc ? 8u : (!wcsncmp(wide, L"\\\\?\\", 4) ? 4u : (unc ? 2u : 0u));
    const wchar_t *prefix = unc ? L"file://" : L"file:///";
    while (prefix[out]) { converted[out] = prefix[out]; out++; }
    for (; i < len && out + 4u < cap; i++) {
        wchar_t ch = wide[i] == L'\\' ? L'/' : wide[i];
        if (ch == L'%' || ch == L'#' || ch == L'?' || ch == L' ') out += (size_t)swprintf(converted + out, cap - out, L"%%%02X", (unsigned)ch);
        else converted[out++] = ch;
    }
    converted[out] = L'\0'; free(wide);
    BSTR url = SysAllocString(converted); free(converted);
    return url;
}
BpErr bp_win_media_update_layout(BpWinMediaRenderer *r, int32_t scale_mode) {
    if (!r || !r->engine || !r->display) return BP_ERR_INVALID_ARG;
    r->scale_mode = scale_mode;
    if (r->frame_server) return BP_OK; // TransferVideoFrame computes its own rectangles.
    DWORD vw = 0, vh = 0;
    if (FAILED(IMFMediaEngineEx_GetNativeVideoSize(r->engine, &vw, &vh)) || !vw || !vh) return BP_OK;
    int32_t dw = r->display->monitor.width, dh = r->display->monitor.height;
    if (dw <= 0 || dh <= 0) return BP_OK;
    MFVideoNormalizedRect src = { 0.0f, 0.0f, 1.0f, 1.0f };
    RECT dst = { 0, 0, dw, dh };
    float screen_r = (float)dw / (float)dh;
    float video_r = (float)vw / (float)vh;
    if (scale_mode == BP_SCALE_FILL) {
        if (screen_r > video_r) {
            float keep = video_r / screen_r;
            src.top = (1.0f - keep) * 0.5f; src.bottom = 1.0f - src.top;
        } else if (video_r > screen_r) {
            float keep = screen_r / video_r;
            src.left = (1.0f - keep) * 0.5f; src.right = 1.0f - src.left;
        }
    } else if (scale_mode == BP_SCALE_FIT) {
        if (screen_r > video_r) {
            int32_t w = (int32_t)((float)dh * video_r);
            dst.left = (dw - w) / 2; dst.right = dst.left + w;
        } else if (video_r > screen_r) {
            int32_t h = (int32_t)((float)dw / video_r);
            dst.top = (dh - h) / 2; dst.bottom = dst.top + h;
        }
    }
    MFARGB border = { 0, 0, 0, 255 };
    HRESULT hr = IMFMediaEngineEx_UpdateVideoStream(r->engine, &src, &dst, &border);
    if (SUCCEEDED(hr) && r->display->dcomp) hr = IDCompositionDevice_Commit(r->display->dcomp);
    return bp_media_err(r->display, hr);
}
void bp_win_media_on_tick(BpWinMediaRenderer *r) {
    if (!r) return;
    if (InterlockedExchange(&r->layout_dirty, 0) != 0) {
        r->video_w = 0; r->video_h = 0; r->last_draw_us = 0;
        BpErr err = bp_win_media_update_layout(r, r->scale_mode);
        if (err != BP_OK) {
            if (err == BP_ERR_DEVICE_LOST && r->display) r->display->device_lost = true;
            InterlockedExchange(&r->fail_hr, (LONG)(err == BP_ERR_DEVICE_LOST ? DXGI_ERROR_DEVICE_REMOVED : E_FAIL));
            if (r->ready_event) SetEvent(r->ready_event);
        }
    }
}
bool bp_win_media_frame_server(const BpWinMediaRenderer *r) { return r && r->frame_server; }
BpErr bp_win_media_draw(BpWinMediaRenderer *r, float time_sec, bool *out_drawn) {
    if (out_drawn) *out_drawn = false;
    if (!r || !r->display) return BP_ERR_INVALID_ARG;
    BpErr err = bp_media_check_device(r->display);
    if (err != BP_OK) return err;
    LONG fhr = InterlockedCompareExchange(&r->fail_hr, 0, 0);
    if (fhr) return bp_media_err(r->display, (HRESULT)fhr);
    if (!r->frame_server) return BP_OK;
    bool fx_active = r->display->fx && bp_win_fx_is_active(r->display->fx);
    DWORD vw = 0, vh = 0;
    HRESULT hr = IMFMediaEngineEx_GetNativeVideoSize(r->engine, &vw, &vh);
    if (FAILED(hr) || !vw || !vh) return BP_OK;
    UINT tw = r->display->width ? r->display->width : (UINT)vw;
    UINT th = r->display->height ? r->display->height : (UINT)vh;
    ID3D11Device *dev = r->display->device;
    if (!r->video_tex || !r->video_srv || r->video_w != tw || r->video_h != th) {
        r->last_draw_us = 0; r->video_w = 0; r->video_h = 0;
        if (r->video_srv) { ID3D11ShaderResourceView_Release(r->video_srv); r->video_srv = NULL; }
        if (r->video_tex) { ID3D11Texture2D_Release(r->video_tex); r->video_tex = NULL; }
        D3D11_TEXTURE2D_DESC td = { tw, th, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT,
            D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET, 0, 0 };
        hr = ID3D11Device_CreateTexture2D(dev, &td, NULL, &r->video_tex);
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(dev, (ID3D11Resource *)r->video_tex, NULL, &r->video_srv);
        if (FAILED(hr)) {
            if (r->video_srv) { ID3D11ShaderResourceView_Release(r->video_srv); r->video_srv = NULL; }
            if (r->video_tex) { ID3D11Texture2D_Release(r->video_tex); r->video_tex = NULL; }
            return bp_media_err(r->display, hr);
        }
        r->video_w = tw; r->video_h = th;
    }
    LONGLONG pts = 0;
    hr = IMFMediaEngineEx_OnVideoStreamTick(r->engine, &pts);
    if (FAILED(hr)) return bp_media_err(r->display, hr);
    if (hr == S_OK) {
        MFVideoNormalizedRect src_rect = { 0.0f, 0.0f, 1.0f, 1.0f };
        RECT dst_rect = { 0, 0, (LONG)tw, (LONG)th };
        double vr = (double)vw / (double)vh, tr = (double)tw / (double)th;
        if (r->scale_mode == BP_SCALE_FILL) {
            if (vr > tr) { float keep = (float)(tr / vr); src_rect.left = (1.0f - keep) * 0.5f; src_rect.right = 1.0f - src_rect.left; }
            else if (vr < tr) { float keep = (float)(vr / tr); src_rect.top = (1.0f - keep) * 0.5f; src_rect.bottom = 1.0f - src_rect.top; }
        } else if (r->scale_mode == BP_SCALE_FIT) {
            if (vr > tr) { LONG h = (LONG)((double)tw / vr); dst_rect.top = ((LONG)th - h) / 2; dst_rect.bottom = dst_rect.top + h; }
            else if (vr < tr) { LONG w = (LONG)((double)th * vr); dst_rect.left = ((LONG)tw - w) / 2; dst_rect.right = dst_rect.left + w; }
        }
        MFARGB border = { 0, 0, 0, 255 };
        hr = IMFMediaEngineEx_TransferVideoFrame(r->engine, (IUnknown *)r->video_tex, &src_rect, &dst_rect, &border);
        if (FAILED(hr)) return bp_media_err(r->display, hr);
        r->last_draw_us = 1;
        if (!fx_active) return BP_OK;
    } else if (!r->last_draw_us || !fx_active || !bp_win_fx_has_grain(r->display->fx)) {
        return BP_OK;
    }
    err = bp_win_fx_draw(r->display, r->video_srv, time_sec);
    if (err == BP_OK && out_drawn) *out_drawn = true;
    return err;
}
void bp_win_media_rebind(BpWinMediaRenderer *r, BpWinDisplay *display) { if (r) r->display = display; }
BpErr bp_win_media_prime(BpWinMediaRenderer *r) {
    if (!r || !r->display) return BP_ERR_INVALID_ARG;
    uint64_t deadline = GetTickCount64() + 5000u;
    for (;;) {
        LONG fhr = InterlockedCompareExchange(&r->fail_hr, 0, 0);
        if (fhr) return bp_media_err(r->display, (HRESULT)fhr);
        if (InterlockedCompareExchange(&r->ready, 0, 0)) {
            bp_win_media_on_tick(r);
            fhr = InterlockedCompareExchange(&r->fail_hr, 0, 0);
            if (fhr) return bp_media_err(r->display, (HRESULT)fhr);
            if (!r->frame_server) return BP_OK;
            bool drawn = false; BpErr err = bp_win_media_draw(r, 0, &drawn);
            if (err != BP_OK) return err;
            if (drawn) return bp_win_display_present(r->display);
            uint64_t now = GetTickCount64(); if (now >= deadline) return BP_ERR_TIMEOUT;
            Sleep((DWORD)(deadline - now < 5u ? deadline - now : 5u)); continue;
        }
        uint64_t now = GetTickCount64(); if (now >= deadline) return BP_ERR_TIMEOUT;
        DWORD rem = (DWORD)(deadline - now);
        DWORD wr = r->ready_event ? WaitForSingleObject(r->ready_event, rem) : (Sleep(rem < 5u ? rem : 5u), WAIT_OBJECT_0);
        if (wr == WAIT_FAILED) { fprintf(stderr, "rastra: media prime wait failed: %lu\n", (unsigned long)GetLastError()); return BP_ERR_IO; }
        if (wr == WAIT_TIMEOUT) return BP_ERR_TIMEOUT;
    }
}
void bp_win_media_destroy(BpWinMediaRenderer *r) {
    if (!r) return;
    if (r->notify) { AcquireSRWLockExclusive(&r->notify->lock); r->notify->owner = NULL; ReleaseSRWLockExclusive(&r->notify->lock); }
    bool was_active = r->display && r->display->media == r;
    if (was_active) r->display->media = NULL;
    if (r->engine) IMFMediaEngineEx_Pause(r->engine);
    if ((was_active || r->root_bound) && r->display && !r->display->media) bp_win_display_bind_swapchain_root(r->display);
    if (r->display && r->display->context && r->video_srv) {
        ID3D11ShaderResourceView *ns = NULL;
        ID3D11DeviceContext_PSSetShaderResources(r->display->context, 0, 1, &ns);
    }
    if (r->engine) { IMFMediaEngineEx_Shutdown(r->engine); IMFMediaEngineEx_Release(r->engine); }
    if (r->notify) IMFMediaEngineNotify_Release(&r->notify->base);
    if (r->manager) IMFDXGIDeviceManager_Release(r->manager);
    if (r->video_srv) ID3D11ShaderResourceView_Release(r->video_srv);
    if (r->video_tex) ID3D11Texture2D_Release(r->video_tex);
    if (r->visual) IDCompositionVisual_Release(r->visual);
    if (r->container) IDCompositionVisual_Release(r->container);
    if (r->ready_event && !CloseHandle(r->ready_event))
        fprintf(stderr, "rastra: media ready_event close failed: %lu\n", (unsigned long)GetLastError());
    if (r->mf_initialized) bp_media_mf_release();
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
    BpWinMediaRenderer *r = (BpWinMediaRenderer *)calloc(1, sizeof(*r));
    BpMediaNotify *notify = (BpMediaNotify *)calloc(1, sizeof(*notify));
    if (!r || !notify) { free(r); free(notify); SysFreeString(url); return BP_ERR_INTERNAL; }
    notify->base.lpVtbl = &g_notify_vtbl; InitializeSRWLock(&notify->lock);
    notify->owner = r; notify->refs = 1;
    r->display = display; r->scale_mode = scale_mode; r->notify = notify; r->layout_dirty = 1;
    r->frame_server = display->fx != NULL && bp_win_fx_is_active(display->fx);
    if (r->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL), !r->ready_event) {
        fprintf(stderr, "rastra: media ready_event create failed: %lu\n", (unsigned long)GetLastError());
        SysFreeString(url); bp_win_media_destroy(r); return BP_ERR_INTERNAL;
    }
    IMFAttributes *attrs = NULL; IMFMediaEngineClassFactory *factory = NULL; IMFMediaEngine *engine = NULL;
    HRESULT hr = bp_media_mf_acquire();
    if (SUCCEEDED(hr)) r->mf_initialized = true;
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(display->dcomp, &r->container);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(display->dcomp, &r->visual);
    if (SUCCEEDED(hr)) hr = IDCompositionVisual_AddVisual(r->container, r->visual, TRUE, NULL);
    if (SUCCEEDED(hr)) hr = MFCreateDXGIDeviceManager(&r->reset_token, &r->manager);
    if (SUCCEEDED(hr)) hr = IMFDXGIDeviceManager_ResetDevice(r->manager, (IUnknown *)display->device, r->reset_token);
    if (SUCCEEDED(hr)) hr = MFCreateAttributes(&attrs, 3);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_CALLBACK, (IUnknown *)&notify->base);
    if (SUCCEEDED(hr)) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_DXGI_MANAGER, (IUnknown *)r->manager);
    if (SUCCEEDED(hr) && r->frame_server) hr = IMFAttributes_SetUINT32(attrs, &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM);
    if (SUCCEEDED(hr) && !r->frame_server) hr = IMFAttributes_SetUnknown(attrs, &MF_MEDIA_ENGINE_PLAYBACK_VISUAL, (IUnknown *)r->visual);
    if (SUCCEEDED(hr)) hr = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IMFMediaEngineClassFactory, (void **)&factory);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineClassFactory_CreateInstance(factory, 0, attrs, &engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngine_QueryInterface(engine, &IID_IMFMediaEngineEx, (void **)&r->engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetLoop(r->engine, TRUE);
    if (SUCCEEDED(hr)) hr = bp_win_media_set_audio(r, volume, muted) == BP_OK ? S_OK : E_FAIL;
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetSource(r->engine, url);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_Load(r->engine);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_Play(r->engine);
    if (SUCCEEDED(hr)) {
        if (r->frame_server) { r->root_bound = true; bp_win_display_bind_swapchain_root(display); }
        else {
            hr = IDCompositionTarget_SetRoot(display->dcomp_target, r->container);
            if (SUCCEEDED(hr)) { r->root_bound = true; hr = IDCompositionDevice_Commit(display->dcomp); }
        }
    }
    if (SUCCEEDED(hr) && display->media) {
        BpWinMediaRenderer *prev = display->media; display->media = r; bp_win_media_destroy(prev);
    }
    if (factory) IMFMediaEngineClassFactory_Release(factory);
    if (engine) IMFMediaEngine_Release(engine);
    if (attrs) IMFAttributes_Release(attrs);
    SysFreeString(url);
    if (FAILED(hr)) { bp_win_media_destroy(r); return bp_media_err(display, hr); }
    display->media = r; if (out) *out = r; return BP_OK;
}
BpErr bp_win_media_set_audio(BpWinMediaRenderer *renderer, int32_t volume, bool muted) {
    if (!renderer || !renderer->engine) return BP_ERR_INVALID_ARG;
    double v = volume < 0 ? 0.0 : (volume > 100 ? 1.0 : (double)volume / 100.0);
    HRESULT hr = IMFMediaEngineEx_SetVolume(renderer->engine, v);
    if (SUCCEEDED(hr)) hr = IMFMediaEngineEx_SetMuted(renderer->engine, muted ? TRUE : FALSE);
    return bp_media_hr(hr);
}
BpErr bp_win_media_set_paused(BpWinMediaRenderer *renderer, bool paused) {
    if (!renderer || !renderer->engine) return BP_ERR_INVALID_ARG;
    HRESULT hr = paused ? IMFMediaEngineEx_Pause(renderer->engine) : IMFMediaEngineEx_Play(renderer->engine);
    return bp_media_hr(hr);
}
