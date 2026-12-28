#include "bp_win_internal.h"
#include "bp_win_web_com.h"
#include "bp_win_web_util.h"
#include <winreg.h>

#define BP_WEB_MSG (WM_APP + 0x521)
#define BP_WEB_UPDATE 1
static volatile LONG g_web_active = 0;

typedef HRESULT (STDAPICALLTYPE *BpWebCreateLoaderFn)(PCWSTR, PCWSTR, IUnknown *, BpWebHandler *);
typedef HRESULT (STDAPICALLTYPE *BpWebCreateInternalFn)(bool, int, PCWSTR, IUnknown *, BpWebHandler *);

typedef struct BpWinWeb {
    BpWinDisplay *display;
    HANDLE thread, stop, step_ready, init_done;
    HWND hwnd, host_hwnd, parent_hwnd;
    int init_w, init_h;
    DWORD tid;
    LONG w_refs;
    void *env, *controller, *core, *settings;
    HMODULE module;
    BpWebCreateLoaderFn create_loader;
    BpWebCreateInternalFn create_internal;
    wchar_t root[BP_WIN_MAX_PATH], init_scheme[12], init_host[256];
    int init_port;
    char init_url[BP_WIN_MAX_PATH], props[65537];
    bool local, paused, failed, pending_pause_set, pending_pause, update_posted;
    SRWLOCK prop_lock; char *pending_props;
    BpWebHandler *nav_h, *win_h;
    BpWebToken nav_tok, frame_tok, win_tok;
} BpWinWeb;

static void bp_web_unref(BpWinWeb *w) {
    if (!w || InterlockedDecrement(&w->w_refs) > 0) return;
    free(w->pending_props); w->pending_props = NULL;
    if (w->stop) CloseHandle(w->stop);
    if (w->step_ready) CloseHandle(w->step_ready);
    if (w->init_done) CloseHandle(w->init_done);
    free(w);
}

static bool bp_web_locate(wchar_t *dll, size_t cap, wchar_t *runtime, size_t rcap) {
    dll[0] = 0; runtime[0] = 0;
    wchar_t path[BP_WIN_MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, path, BP_WIN_MAX_PATH);
    if (n && n < BP_WIN_MAX_PATH) {
        wchar_t *s = wcsrchr(path, L'\\'); if (s) *s = 0;
        if (swprintf(dll, cap, L"%ls\\WebView2Loader.dll", path) > 0 && GetFileAttributesW(dll) != INVALID_FILE_ATTRIBUTES) return true;
        dll[0] = 0;
    }
    UINT sn = GetSystemDirectoryW(path, BP_WIN_MAX_PATH);
    if (sn && sn < BP_WIN_MAX_PATH && swprintf(dll, cap, L"%ls\\WebView2Loader.dll", path) > 0 &&
        GetFileAttributesW(dll) != INVALID_FILE_ATTRIBUTES) return true;
    dll[0] = 0;
    const wchar_t *keys[] = {
        L"SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        L"SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    };
    for (int k = 0; k < 2; k++) for (int h = 0; h < 2; h++) {
        HKEY hive = h == 0 ? HKEY_LOCAL_MACHINE : HKEY_CURRENT_USER;
        wchar_t pv[128] = L"", loc[BP_WIN_MAX_PATH] = L"";
        DWORD cb = sizeof(pv), lb = sizeof(loc);
        if (RegGetValueW(hive, keys[k], L"pv", RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY, NULL, pv, &cb) == ERROR_SUCCESS &&
            RegGetValueW(hive, keys[k], L"location", RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY, NULL, loc, &lb) == ERROR_SUCCESS &&
            bp_web_valid_pv(pv) && loc[0]) {
            if (swprintf(runtime, rcap, L"%ls\\%ls\\EBWebView\\x64\\EmbeddedBrowserWebView.dll", loc, pv) > 0 &&
                GetFileAttributesW(runtime) != INVALID_FILE_ATTRIBUTES) return true;
            if (swprintf(runtime, rcap, L"%ls\\EBWebView\\x64\\EmbeddedBrowserWebView.dll", loc) > 0 &&
                GetFileAttributesW(runtime) != INVALID_FILE_ATTRIBUTES) return true;
            runtime[0] = 0;
        }
    }
    return false;
}

static HMODULE bp_web_load_module(const wchar_t *dll, const wchar_t *runtime,
    BpWebCreateLoaderFn *out_loader, BpWebCreateInternalFn *out_internal) {
    if (out_loader) *out_loader = NULL; if (out_internal) *out_internal = NULL;
    DWORD flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
    if (dll && dll[0]) {
        HMODULE m = LoadLibraryExW(dll, NULL, flags);
        if (m) {
            BpWebCreateLoaderFn fn = (BpWebCreateLoaderFn)GetProcAddress(m, "CreateCoreWebView2EnvironmentWithOptions");
            if (fn) { if (out_loader) *out_loader = fn; return m; }
            FreeLibrary(m);
        }
    }
    if (runtime && runtime[0]) {
        HMODULE m = LoadLibraryExW(runtime, NULL, flags);
        if (m) {
            BpWebCreateInternalFn fn = (BpWebCreateInternalFn)GetProcAddress(m, "CreateWebViewEnvironmentWithOptionsInternal");
            if (fn) { if (out_internal) *out_internal = fn; return m; }
            FreeLibrary(m);
        }
    }
    return NULL;
}
static INIT_ONCE g_web_avail_once = INIT_ONCE_STATIC_INIT;
static bool g_web_avail_val = false;
static BOOL CALLBACK bp_web_avail_init(PINIT_ONCE o, PVOID p, PVOID *ctx) {
    (void)o; (void)p; (void)ctx;
    wchar_t dll[BP_WIN_MAX_PATH], runtime[BP_WIN_MAX_PATH];
    if (bp_web_locate(dll, BP_WIN_MAX_PATH, runtime, BP_WIN_MAX_PATH)) {
        BpWebCreateLoaderFn l = NULL; BpWebCreateInternalFn in = NULL;
        HMODULE m = bp_web_load_module(dll, runtime, &l, &in);
        if (m) { g_web_avail_val = (l != NULL || in != NULL); FreeLibrary(m); }
    }
    return TRUE;
}
bool bp_win_web_available(void) { InitOnceExecuteOnce(&g_web_avail_once, bp_web_avail_init, NULL, NULL); return g_web_avail_val; }

static bool bp_web_allowed(BpWinWeb *w, const wchar_t *uri) {
    if (!uri || !*uri) return false;
    if (w->local) {
        wchar_t cand[BP_WIN_MAX_PATH], canonical[BP_WIN_MAX_PATH];
        if (!bp_web_file_path_from_uri(uri, cand, BP_WIN_MAX_PATH)) return false;
        if (!bp_web_final_path(cand, canonical, BP_WIN_MAX_PATH)) return false;
        return bp_web_under_root(canonical, w->root);
    }
    wchar_t sch[12], host[256]; int port = 0;
    return bp_web_parse_origin(uri, sch, 12, host, 256, &port) &&
        !wcscmp(sch, w->init_scheme) && !wcscmp(host, w->init_host) && port == w->init_port;
}

static HRESULT STDMETHODCALLTYPE bp_web_nav(BpWebIUnknown *This, void *sender, void *args) {
    (void)sender; BpWebHandler *h = (BpWebHandler *)This;
    AcquireSRWLockShared(&h->lock); BpWinWeb *w = (BpWinWeb *)h->owner;
    const BpWebNavArgsVtbl *vtbl = *(const BpWebNavArgsVtbl **)args;
    wchar_t *uri = NULL;
    bool allow = w && SUCCEEDED(vtbl->get_Uri(args, &uri)) && bp_web_allowed(w, uri);
    ReleaseSRWLockShared(&h->lock);
    if (!allow) (void)vtbl->put_Cancel(args, TRUE);
    if (uri) CoTaskMemFree(uri);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE bp_web_window(BpWebIUnknown *This, void *sender, void *args) {
    (void)This; (void)sender;
    (void)(*(const BpWebNewWindowArgsVtbl **)args)->put_Handled(args, TRUE); return S_OK;
}
static HRESULT STDMETHODCALLTYPE bp_web_env_done(BpWebIUnknown *This, HRESULT hr, void *env) {
    BpWebHandler *h = (BpWebHandler *)This; AcquireSRWLockShared(&h->lock);
    BpWinWeb *w = (BpWinWeb *)h->owner;
    if (w) { if (SUCCEEDED(hr) && env) { w->env = env; IUnknown_AddRef((IUnknown *)env); } else w->failed = true; SetEvent(w->step_ready); }
    ReleaseSRWLockShared(&h->lock); return S_OK;
}
static HRESULT STDMETHODCALLTYPE bp_web_ctrl_done(BpWebIUnknown *This, HRESULT hr, void *controller) {
    BpWebHandler *h = (BpWebHandler *)This; AcquireSRWLockShared(&h->lock);
    BpWinWeb *w = (BpWinWeb *)h->owner;
    if (w) {
        if (SUCCEEDED(hr) && controller) { w->controller = controller; IUnknown_AddRef((IUnknown *)controller); }
        else w->failed = true;
        SetEvent(w->step_ready);
    }
    ReleaseSRWLockShared(&h->lock); return S_OK;
}
static const BpWebEventVtbl g_nav_vtbl = { { bp_web_qi, bp_web_addref, bp_web_release }, bp_web_nav };
static const BpWebEventVtbl g_window_vtbl = { { bp_web_qi, bp_web_addref, bp_web_release }, bp_web_window };
static const BpWebCompletionVtbl g_env_done = { { bp_web_qi, bp_web_addref, bp_web_release }, bp_web_env_done };
static const BpWebCompletionVtbl g_ctrl_done = { { bp_web_qi, bp_web_addref, bp_web_release }, bp_web_ctrl_done };

static bool bp_web_pump_wait(HANDLE ev, HANDLE stop, DWORD timeout_ms, bool defer_quit) {
    HANDLE hs[2] = { ev, stop }; DWORD cnt = stop ? 2u : 1u;
    uint64_t end = GetTickCount64() + timeout_ms; MSG msg;
    bool saw_quit = false; int quit_code = 0;
    while (WaitForSingleObject(ev, 0) != WAIT_OBJECT_0) {
        if (stop && WaitForSingleObject(stop, 0) == WAIT_OBJECT_0) break;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) {
                saw_quit = true; quit_code = (int)msg.wParam;
                if (!defer_quit) { PostQuitMessage(quit_code); return false; }
                continue;
            }
            TranslateMessage(&msg); DispatchMessageW(&msg);
            if (WaitForSingleObject(ev, 0) == WAIT_OBJECT_0) break;
        }
        if (GetTickCount64() >= end) break;
        if (MsgWaitForMultipleObjectsEx(cnt, hs, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_FAILED) {
            fprintf(stderr, "rastra: web pump wait failed: %lu\n", (unsigned long)GetLastError()); break;
        }
    }
    bool done = WaitForSingleObject(ev, 0) == WAIT_OBJECT_0;
    if (saw_quit) PostQuitMessage(quit_code);
    return done;
}

#include "bp_win_web_ready.h"
static DWORD WINAPI bp_web_thread(void *arg) {
    BpWinWeb *w = (BpWinWeb *)arg;
    if (FAILED(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED))) { w->failed = true; SetEvent(w->init_done); bp_web_unref(w); return 1; }
    BpWebHandler *eh = NULL, *ch = NULL;
    HANDLE browser_proc = NULL;
    bool counted = false;
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .hInstance = GetModuleHandleW(NULL), .lpfnWndProc = DefWindowProcW, .lpszClassName = L"RastraWebHost" };
    RegisterClassExW(&wc);
    int ww = w->init_w > 0 ? w->init_w : 640, wh = w->init_h > 0 ? w->init_h : 360;
    HWND parent = w->parent_hwnd;
    if (!parent) {
        parent = CreateWindowExW(WS_EX_NOACTIVATE, wc.lpszClassName, L"Rastra Web Host",
            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, 0, 0, ww, wh, NULL, NULL, wc.hInstance, NULL);
        w->host_hwnd = parent; if (parent) ShowWindow(parent, SW_SHOWNOACTIVATE);
    }
    w->hwnd = CreateWindowExW(0, wc.lpszClassName, L"Rastra Web",
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, 0, 0, ww, wh, parent, NULL, wc.hInstance, NULL);
    wchar_t dll[BP_WIN_MAX_PATH], runtime[BP_WIN_MAX_PATH], data[BP_WIN_MAX_PATH];
    if (w->hwnd && bp_web_locate(dll, BP_WIN_MAX_PATH, runtime, BP_WIN_MAX_PATH))
        w->module = bp_web_load_module(dll, runtime, &w->create_loader, &w->create_internal);
    DWORD dn = GetEnvironmentVariableW(L"LOCALAPPDATA", data, BP_WIN_MAX_PATH - 48u);
    if (w->module && dn && dn < BP_WIN_MAX_PATH - 48u) {
        swprintf(data + dn, BP_WIN_MAX_PATH - dn, L"\\Rastra"); CreateDirectoryW(data, NULL);
        swprintf(data + dn, BP_WIN_MAX_PATH - dn, L"\\Rastra\\WebView2"); CreateDirectoryW(data, NULL);
        eh = bp_web_handler_new(&g_env_done, w, &bp_web_iid_env_done);
        HRESULT ehr = eh ? (w->create_loader ? w->create_loader(NULL, data, NULL, eh)
            : (w->create_internal ? w->create_internal(false, 0, data, NULL, eh) : E_FAIL)) : E_OUTOFMEMORY;
        if (SUCCEEDED(ehr) && bp_web_pump_wait(w->step_ready, w->stop, 10000, false) && w->env && !w->failed) {
            ResetEvent(w->step_ready);
            ch = bp_web_handler_new(&g_ctrl_done, w, &bp_web_iid_ctrl_done);
            HRESULT chr = ch ? (*(const BpWebEnvironmentVtbl **)w->env)->CreateController(w->env, w->hwnd, ch) : E_OUTOFMEMORY;
            if (SUCCEEDED(chr) && bp_web_pump_wait(w->step_ready, w->stop, 10000, false) && w->controller && !w->failed) {
                const BpWebControllerVtbl *cv = *(const BpWebControllerVtbl **)w->controller;
                RECT rc = { 0, 0, ww, wh }; cv->put_IsVisible(w->controller, TRUE); cv->put_Bounds(w->controller, rc);
                if (SUCCEEDED(cv->get_CoreWebView2(w->controller, &w->core)) && w->core) {
                    const BpWebCoreVtbl *core = *(const BpWebCoreVtbl **)w->core;
                    InterlockedIncrement(&g_web_active); counted = true;
                    w->failed = !bp_web_configure_core(w, core, &browser_proc);
                } else w->failed = true;
            } else w->failed = true;
        } else w->failed = true;
    } else w->failed = true;
    bp_web_handler_detach(&eh); bp_web_handler_detach(&ch);
    SetEvent(w->init_done);
    MSG msg;
    while (!w->failed && WaitForSingleObject(w->stop, 0) != WAIT_OBJECT_0 && GetMessageW(&msg, NULL, 0, 0) > 0) {
        if (msg.message == BP_WEB_MSG && msg.wParam == BP_WEB_UPDATE && w->core) {
            const BpWebCoreVtbl *core = *(const BpWebCoreVtbl **)w->core;
            AcquireSRWLockExclusive(&w->prop_lock);
            char *pjs = w->pending_props; w->pending_props = NULL;
            bool has_pause = w->pending_pause_set, do_pause = w->pending_pause;
            w->pending_pause_set = false; w->update_posted = false;
            ReleaseSRWLockExclusive(&w->prop_lock);
            if (pjs) { wchar_t *js = bp_web_build_props_js(pjs); free(pjs); if (js) { core->ExecuteScript(w->core, js, NULL); free(js); } }
            if (has_pause) core->ExecuteScript(w->core, bp_web_pause_js(do_pause), NULL);
        } else { TranslateMessage(&msg); DispatchMessageW(&msg); }
    }
    AcquireSRWLockExclusive(&w->prop_lock);
    char *leftover = w->pending_props; w->pending_props = NULL; w->pending_pause_set = false;
    ReleaseSRWLockExclusive(&w->prop_lock);
    free(leftover);
    if (w->core) {
        const BpWebCoreVtbl *core = *(const BpWebCoreVtbl **)w->core;
        if (w->nav_tok.value) core->remove_NavigationStarting(w->core, w->nav_tok);
        if (w->frame_tok.value) core->remove_FrameNavigationStarting(w->core, w->frame_tok);
        if (w->win_tok.value) core->remove_NewWindowRequested(w->core, w->win_tok);
    }
    bp_web_handler_detach(&w->nav_h); bp_web_handler_detach(&w->win_h);
    if (w->controller) (*(const BpWebControllerVtbl **)w->controller)->Close(w->controller);
    if (w->settings) IUnknown_Release((IUnknown *)w->settings);
    if (w->core) IUnknown_Release((IUnknown *)w->core);
    if (w->controller) IUnknown_Release((IUnknown *)w->controller);
    if (w->env) IUnknown_Release((IUnknown *)w->env);
    if (w->hwnd) DestroyWindow(w->hwnd); if (w->host_hwnd) DestroyWindow(w->host_hwnd);
    if (counted && InterlockedDecrement(&g_web_active) == 0) bp_web_wait_browser_exit(&browser_proc);
    if (browser_proc) CloseHandle(browser_proc);
    CoUninitialize(); if (w->module) FreeLibrary(w->module); bp_web_unref(w); return 0;
}

BpErr bp_win_web_attach(BpWinDisplay *d, const char *url, const char *props, BpWinWeb **out) {
    if (out) *out = NULL;
    if (!d || !url || !*url || strlen(props ? props : "{}") > 65536u) return BP_ERR_INVALID_ARG;
    bool local = _strnicmp(url, "http://", 7) != 0 && _strnicmp(url, "https://", 8) != 0;
    wchar_t full[BP_WIN_MAX_PATH] = L"", root_final[BP_WIN_MAX_PATH] = L"", sch[12] = L"", host[256] = L"";
    int port = 0;
    if (local) {
        if (!_strnicmp(url, "file:", 5) || url[0] == '\\' || (url[0] == '/' && url[1] == '/')) return BP_ERR_INVALID_ARG;
        wchar_t *wraw = bp_win_utf8_to_wide(url); if (!wraw) return BP_ERR_INVALID_ARG;
        wchar_t abs_p[BP_WIN_MAX_PATH]; DWORD n = GetFullPathNameW(wraw, BP_WIN_MAX_PATH, abs_p, NULL); free(wraw);
        if (!n || n >= BP_WIN_MAX_PATH) return BP_ERR_INVALID_ARG;
        DWORD attrs = GetFileAttributesW(abs_p);
        if (attrs == INVALID_FILE_ATTRIBUTES) return BP_ERR_NOT_FOUND;
        if (attrs & FILE_ATTRIBUTE_DIRECTORY) return BP_ERR_INVALID_ARG;
        if (!bp_web_final_path(abs_p, full, BP_WIN_MAX_PATH)) return BP_ERR_IO;
        wchar_t *sl = wcsrchr(abs_p, L'\\'); if (!sl) return BP_ERR_INVALID_ARG;
        if (sl == abs_p + 2 && abs_p[1] == L':') sl[1] = 0; else *sl = 0;
        if (!bp_web_final_path(abs_p, root_final, BP_WIN_MAX_PATH)) return BP_ERR_IO;
        if (!bp_web_under_root(full, root_final)) return BP_ERR_INVALID_ARG;
    } else {
        wchar_t *wurl = bp_win_utf8_to_wide(url);
        bool ok = wurl && bp_web_parse_origin(wurl, sch, 12, host, 256, &port) &&
            (!wcscmp(sch, L"https") || !wcscmp(host, L"localhost") || !wcscmp(host, L"127.0.0.1"));
        free(wurl); if (!ok) return BP_ERR_INVALID_ARG;
    }
    BpWinWeb *w = (BpWinWeb *)calloc(1, sizeof(*w)); if (!w) return BP_ERR_INTERNAL;
    InitializeSRWLock(&w->prop_lock);
    w->display = d; w->local = local; w->w_refs = 2;
    w->init_w = d->monitor.width; w->init_h = d->monitor.height; w->parent_hwnd = d->hwnd;
    if (local) {
        wcscpy_s(w->root, BP_WIN_MAX_PATH, root_final);
        if (!bp_web_encode_file_uri(full, d->web_url, sizeof(d->web_url))) { free(w); return BP_ERR_INVALID_ARG; }
    } else {
        wcscpy_s(w->init_scheme, 12, sch); wcscpy_s(w->init_host, 256, host); w->init_port = port;
        bp_win_copy_cstr(d->web_url, sizeof(d->web_url), url);
    }
    bp_win_copy_cstr(w->init_url, sizeof(w->init_url), d->web_url);
    bp_win_copy_cstr(w->props, sizeof(w->props), props && *props ? props : "{}");
    w->stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->step_ready = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->init_done = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!w->stop || !w->step_ready || !w->init_done) { w->w_refs = 1; bp_web_unref(w); return BP_ERR_INTERNAL; }
    w->thread = CreateThread(NULL, 0, bp_web_thread, w, 0, &w->tid);
    if (!w->thread) { w->w_refs = 1; bp_web_unref(w); return BP_ERR_IO; }
    if (!bp_web_pump_wait(w->init_done, NULL, 12000, false) || w->failed || !w->core) { bp_win_web_destroy(w); return BP_ERR_UNSUPPORTED; }
    *out = w; return BP_OK;
}
void bp_win_web_rebind(BpWinWeb *w, BpWinDisplay *d) { if (w) w->display = d; }
void bp_win_web_destroy(BpWinWeb *w) {
    if (!w) return;
    if (w->thread) {
        SetEvent(w->stop);
        if (!PostThreadMessageW(w->tid, WM_QUIT, 0, 0) && GetLastError() != ERROR_INVALID_THREAD_ID)
            fprintf(stderr, "rastra: web quit post failed: %lu\n", (unsigned long)GetLastError());
        if (!bp_web_pump_wait(w->thread, NULL, 10000, true)) {
            DWORD wr = WaitForSingleObject(w->thread, 0);
            if (wr == WAIT_FAILED) fprintf(stderr, "rastra: web thread wait failed: %lu\n", (unsigned long)GetLastError());
            else if (wr != WAIT_OBJECT_0) fprintf(stderr, "rastra: web thread shutdown timed out (%lu)\n", (unsigned long)wr);
        }
        CloseHandle(w->thread); w->thread = NULL;
    }
    bp_web_unref(w);
}
BpErr bp_win_web_update(BpWinWeb *w, const char *props, bool paused) {
    if (!w || !props || strlen(props) > 65536u) return BP_ERR_INVALID_ARG;
    bool props_diff = strcmp(w->props, props) != 0, pause_diff = w->paused != paused;
    if (!props_diff && !pause_diff) return BP_OK;
    char *copy = props_diff ? _strdup(props) : NULL;
    if (props_diff && !copy) return BP_ERR_INTERNAL;
    AcquireSRWLockExclusive(&w->prop_lock);
    char *old_props = w->pending_props;
    bool old_ps = w->pending_pause_set, old_p = w->pending_pause;
    if (props_diff) w->pending_props = copy;
    if (pause_diff) { w->pending_pause = paused; w->pending_pause_set = true; }
    bool ok = w->update_posted || PostThreadMessageW(w->tid, BP_WEB_MSG, BP_WEB_UPDATE, 0) != FALSE;
    DWORD err = ok ? 0u : GetLastError();
    if (ok) w->update_posted = true;
    else { w->pending_props = old_props; w->pending_pause_set = old_ps; w->pending_pause = old_p; }
    ReleaseSRWLockExclusive(&w->prop_lock);
    if (!ok) { free(copy); fprintf(stderr, "rastra: web update post failed: %lu\n", (unsigned long)err); return BP_ERR_IO; }
    if (props_diff) { free(old_props); bp_win_copy_cstr(w->props, sizeof(w->props), props); }
    if (pause_diff) w->paused = paused;
    return BP_OK;
}
