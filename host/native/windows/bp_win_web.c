#include "bp_win_internal.h"
#include "bp_win_web_com.h"
#include <winreg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_WEB_MSG (WM_APP + 0x521)
#define BP_WEB_UPDATE 1

typedef HRESULT (STDAPICALLTYPE *BpWebCreateLoaderFn)(PCWSTR, PCWSTR, IUnknown *, BpWebHandler *);
typedef HRESULT (STDAPICALLTYPE *BpWebCreateInternalFn)(bool, int, PCWSTR, IUnknown *, BpWebHandler *);

typedef struct BpWinWeb {
    BpWinDisplay *display;
    HANDLE thread, stop, step_ready, init_done;
    HWND hwnd, host_hwnd;
    DWORD tid;
    void *env, *controller, *core, *settings;
    HMODULE module;
    BpWebCreateLoaderFn create_loader;
    BpWebCreateInternalFn create_internal;
    wchar_t root[BP_WIN_MAX_PATH];
    char props[65537];
    bool local, paused, failed;
    BpWebHandler nav_handler, window_handler;
} BpWinWeb;

static bool bp_web_locate(wchar_t *dll, size_t cap, wchar_t *runtime, size_t rcap) {
    dll[0] = 0; runtime[0] = 0;
    wchar_t path[BP_WIN_MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, path, BP_WIN_MAX_PATH);
    if (n && n < BP_WIN_MAX_PATH) {
        wchar_t *s = wcsrchr(path, L'\\'); if (s) *s = 0;
        if (swprintf(dll, cap, L"%ls\\WebView2Loader.dll", path) > 0 &&
            GetFileAttributesW(dll) != INVALID_FILE_ATTRIBUTES) return true;
        dll[0] = 0;
    }
    if (GetFileAttributesW(L"C:\\Windows\\System32\\WebView2Loader.dll") != INVALID_FILE_ATTRIBUTES) {
        wcscpy(dll, L"C:\\Windows\\System32\\WebView2Loader.dll"); return true;
    }
    const wchar_t *keys[] = {
        L"SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        L"SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    };
    for (int k = 0; k < 2; k++) for (int h = 0; h < 2; h++) {
        HKEY key = NULL; wchar_t pv[128] = L"", loc[BP_WIN_MAX_PATH] = L"";
        DWORD cb = sizeof(pv), lb = sizeof(loc);
        if (RegOpenKeyExW(h == 0 ? HKEY_LOCAL_MACHINE : HKEY_CURRENT_USER,
            keys[k], 0, KEY_READ | KEY_WOW64_32KEY, &key) == ERROR_SUCCESS) {
            RegQueryValueExW(key, L"pv", NULL, NULL, (BYTE *)pv, &cb);
            RegQueryValueExW(key, L"location", NULL, NULL, (BYTE *)loc, &lb);
            RegCloseKey(key);
        }
        if (pv[0] && loc[0]) {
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
    if (out_loader) *out_loader = NULL;
    if (out_internal) *out_internal = NULL;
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

bool bp_win_web_available(void) {
    wchar_t dll[BP_WIN_MAX_PATH], runtime[BP_WIN_MAX_PATH];
    if (!bp_web_locate(dll, BP_WIN_MAX_PATH, runtime, BP_WIN_MAX_PATH)) return false;
    BpWebCreateLoaderFn loader = NULL; BpWebCreateInternalFn internal = NULL;
    HMODULE m = bp_web_load_module(dll, runtime, &loader, &internal);
    if (!m) return false;
    FreeLibrary(m);
    return loader != NULL || internal != NULL;
}

static bool bp_web_canon_local(const char *url, wchar_t *full_out, size_t cap) {
    const char *raw = !_strnicmp(url, "file://", 7) ? url + 7 : url;
    char path[BP_WIN_MAX_PATH]; bp_win_copy_cstr(path, sizeof(path), raw);
    for (char *p = path; *p; p++) if (*p == '/') *p = '\\';
    if (path[0] == '\\' && path[1] && path[2] == ':') memmove(path, path + 1, strlen(path));
    wchar_t *wraw = bp_win_utf8_to_wide(path);
    if (!wraw) return false;
    DWORD n = GetFullPathNameW(wraw, (DWORD)cap, full_out, NULL);
    free(wraw);
    return n > 0 && n < cap;
}

static bool bp_web_allowed(BpWinWeb *w, const wchar_t *uri) {
    if (!uri || !*uri) return false;
    if (!_wcsnicmp(uri, L"file:", 5)) {
        if (!w->local || wcsstr(uri, L"..")) return false;
        wchar_t cand[BP_WIN_MAX_PATH], canonical[BP_WIN_MAX_PATH];
        if (!bp_web_file_path_from_uri(uri, cand, BP_WIN_MAX_PATH)) return false;
        DWORD n = GetFullPathNameW(cand, BP_WIN_MAX_PATH, canonical, NULL);
        if (!n || n >= BP_WIN_MAX_PATH) return false;
        size_t rn = wcslen(w->root);
        return _wcsnicmp(canonical, w->root, rn) == 0 && (canonical[rn] == L'\\' || canonical[rn] == 0);
    }
    return !_wcsnicmp(uri, L"https://", 8) || !_wcsnicmp(uri, L"http://localhost", 16) ||
        !_wcsnicmp(uri, L"http://127.0.0.1", 16);
}

static HRESULT STDMETHODCALLTYPE bp_web_nav(BpWebIUnknown *This, void *sender, void *args) {
    (void)sender; BpWinWeb *w = (BpWinWeb *)((BpWebHandler *)This)->owner;
    const BpWebNavArgsVtbl *vtbl = *(const BpWebNavArgsVtbl **)args;
    wchar_t *uri = NULL;
    bool allow = SUCCEEDED(vtbl->get_Uri(args, &uri)) && bp_web_allowed(w, uri);
    if (!allow) (void)vtbl->put_Cancel(args, TRUE);
    if (uri) CoTaskMemFree(uri);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE bp_web_window(BpWebIUnknown *This, void *sender, void *args) {
    (void)This; (void)sender;
    (void)(*(const BpWebNewWindowArgsVtbl **)args)->put_Handled(args, TRUE);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE bp_web_env_done(BpWebIUnknown *This, HRESULT hr, void *env) {
    BpWinWeb *w = (BpWinWeb *)((BpWebHandler *)This)->owner;
    if (SUCCEEDED(hr) && env) { w->env = env; IUnknown_AddRef((IUnknown *)env); } else w->failed = true;
    SetEvent(w->step_ready); return S_OK;
}
static HRESULT STDMETHODCALLTYPE bp_web_ctrl_done(BpWebIUnknown *This, HRESULT hr, void *controller) {
    BpWinWeb *w = (BpWinWeb *)((BpWebHandler *)This)->owner;
    if (SUCCEEDED(hr) && controller) { w->controller = controller; IUnknown_AddRef((IUnknown *)controller); } else w->failed = true;
    SetEvent(w->step_ready); return S_OK;
}
static const BpWebEventVtbl g_nav_vtbl = { { bp_web_qi, bp_web_addref, bp_web_release }, (BpWebProc)bp_web_nav };
static const BpWebEventVtbl g_window_vtbl = { { bp_web_qi, bp_web_addref, bp_web_release }, (BpWebProc)bp_web_window };
static const BpWebCompletionVtbl g_env_done = { { bp_web_qi, bp_web_addref, bp_web_release }, (BpWebProc)bp_web_env_done };
static const BpWebCompletionVtbl g_ctrl_done = { { bp_web_qi, bp_web_addref, bp_web_release }, (BpWebProc)bp_web_ctrl_done };

static void bp_web_script(BpWinWeb *w, const wchar_t *script) {
    if (w->core && script) (void)(*(const BpWebCoreVtbl **)w->core)->ExecuteScript(w->core, script, NULL);
}

static void bp_web_js(BpWinWeb *w, const char *json) {
    size_t cap = strlen(json) * 10u + 256u, n = 0;
    wchar_t *js = (wchar_t *)calloc(cap, sizeof(wchar_t));
    if (!js) return;
    #define BP_PUT(s) do { const wchar_t *z = (s); while (*z && n + 2 < cap) js[n++] = *z++; } while (0)
    BP_PUT(L"(function(){try{var p=JSON.parse('");
    const unsigned char *p = (const unsigned char *)json;
    while (*p && n + 10 < cap) {
        unsigned char c = *p++;
        if (c == '\\' || c == '\'' || c == '"') { js[n++] = L'\\'; js[n++] = c; }
        else if (c == '\n') BP_PUT(L"\\n"); else if (c == '\r') BP_PUT(L"\\r");
        else if (c == '\t') BP_PUT(L"\\t"); else if (c == '<') BP_PUT(L"\\u003c");
        else if (c == '>') BP_PUT(L"\\u003e"); else if (c == '&') BP_PUT(L"\\u0026");
        else if (c == 0xe2 && p[0] == 0x80 && (p[1] == 0xa8 || p[1] == 0xa9)) {
            BP_PUT(p[1] == 0xa8 ? L"\\u2028" : L"\\u2029"); p += 2;
        } else if (c < 0x20) { wchar_t esc[7]; swprintf(esc, 7, L"\\u%04x", c); BP_PUT(esc); }
        else js[n++] = c;
    }
    BP_PUT(L"');window.__BP_PROPS__=p;window.__BLOODPAPER_PROPS__=p;var l=window.wallpaperPropertyListener;if(l&&typeof l.applyUserProperties==='function'){l.applyUserProperties(p);}}catch(_){}})();");
    js[n] = 0; bp_web_script(w, js); free(js);
    #undef BP_PUT
}

static bool bp_web_pump_wait(HANDLE ev, DWORD timeout_ms) {
    uint64_t end = GetTickCount64() + timeout_ms; MSG msg;
    while (WaitForSingleObject(ev, 0) != WAIT_OBJECT_0) {
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); }
        if (GetTickCount64() >= end) return false;
        MsgWaitForMultipleObjectsEx(1, &ev, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    return true;
}

static DWORD WINAPI bp_web_thread(void *arg) {
    BpWinWeb *w = (BpWinWeb *)arg;
    if (FAILED(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED))) { w->failed = true; SetEvent(w->init_done); return 1; }
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .hInstance = GetModuleHandleW(NULL), .lpfnWndProc = DefWindowProcW, .lpszClassName = L"BloodpaperWebHost" };
    RegisterClassExW(&wc);
    int ww = w->display->monitor.width > 0 ? w->display->monitor.width : 640;
    int wh = w->display->monitor.height > 0 ? w->display->monitor.height : 360;
    HWND parent = w->display->hwnd;
    if (!parent) {
        parent = CreateWindowExW(WS_EX_NOACTIVATE, wc.lpszClassName, L"Bloodpaper Web Host",
            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, 0, 0, ww, wh, NULL, NULL, wc.hInstance, NULL);
        w->host_hwnd = parent; if (parent) ShowWindow(parent, SW_SHOWNOACTIVATE);
    }
    w->hwnd = CreateWindowExW(0, wc.lpszClassName, L"Bloodpaper Web",
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, 0, 0, ww, wh, parent, NULL, wc.hInstance, NULL);
    wchar_t dll[BP_WIN_MAX_PATH], runtime[BP_WIN_MAX_PATH], data[BP_WIN_MAX_PATH];
    if (w->hwnd && bp_web_locate(dll, BP_WIN_MAX_PATH, runtime, BP_WIN_MAX_PATH))
        w->module = bp_web_load_module(dll, runtime, &w->create_loader, &w->create_internal);
    if (!w->module || (!w->create_loader && !w->create_internal)) {
        w->failed = true; SetEvent(w->init_done); CoUninitialize(); return 1;
    }
    DWORD dn = GetEnvironmentVariableW(L"LOCALAPPDATA", data, BP_WIN_MAX_PATH - 48u);
    if (!dn || dn >= BP_WIN_MAX_PATH - 48u) { w->failed = true; SetEvent(w->init_done); CoUninitialize(); return 1; }
    swprintf(data + dn, BP_WIN_MAX_PATH - dn, L"\\Bloodpaper"); CreateDirectoryW(data, NULL);
    swprintf(data + dn, BP_WIN_MAX_PATH - dn, L"\\Bloodpaper\\WebView2"); CreateDirectoryW(data, NULL);
    BpWebHandler eh = { .vtbl = (const BpWebEventVtbl *)&g_env_done, .refs = 1, .owner = w, .iid = &bp_web_iid_env_done };
    HRESULT ehr = w->create_loader ? w->create_loader(NULL, data, NULL, &eh)
        : (w->create_internal ? w->create_internal(false, 0, data, NULL, &eh) : E_FAIL);
    if (SUCCEEDED(ehr) && bp_web_pump_wait(w->step_ready, 10000) && w->env && !w->failed) {
        BpWebHandler ch = { .vtbl = (const BpWebEventVtbl *)&g_ctrl_done, .refs = 1, .owner = w, .iid = &bp_web_iid_ctrl_done };
        ResetEvent(w->step_ready);
        HRESULT chr = (*(const BpWebEnvironmentVtbl **)w->env)->CreateController(w->env, w->hwnd, &ch);
        if (SUCCEEDED(chr) && bp_web_pump_wait(w->step_ready, 10000) && w->controller && !w->failed) {
            const BpWebControllerVtbl *cv = *(const BpWebControllerVtbl **)w->controller;
            RECT rc = { 0, 0, ww, wh };
            cv->put_IsVisible(w->controller, TRUE); cv->put_Bounds(w->controller, rc);
            if (SUCCEEDED(cv->get_CoreWebView2(w->controller, &w->core)) && w->core) {
                const BpWebCoreVtbl *core = *(const BpWebCoreVtbl **)w->core;
                if (SUCCEEDED(core->get_Settings(w->core, &w->settings)) && w->settings) {
                    const BpWebSettingsVtbl *sv = *(const BpWebSettingsVtbl **)w->settings;
                    sv->put_AreDefaultScriptDialogsEnabled(w->settings, FALSE);
                    sv->put_AreDevToolsEnabled(w->settings, FALSE);
                    sv->put_AreDefaultContextMenusEnabled(w->settings, FALSE);
                }
                w->nav_handler = (BpWebHandler){ .vtbl = &g_nav_vtbl, .refs = 1, .owner = w, .iid = &bp_web_iid_nav };
                w->window_handler = (BpWebHandler){ .vtbl = &g_window_vtbl, .refs = 1, .owner = w, .iid = &bp_web_iid_window };
                BpWebToken token = {0};
                core->add_NavigationStarting(w->core, &w->nav_handler, &token);
                core->add_NewWindowRequested(w->core, &w->window_handler, &token);
                wchar_t *url = bp_win_utf8_to_wide(w->display->web_url);
                if (url) { core->Navigate(w->core, url); free(url); }
                bp_web_js(w, w->props);
            } else w->failed = true;
        } else w->failed = true;
    } else w->failed = true;
    SetEvent(w->init_done);
    MSG msg;
    while (!w->failed && WaitForSingleObject(w->stop, 0) != WAIT_OBJECT_0 && GetMessageW(&msg, NULL, 0, 0) > 0) {
        if (msg.message == BP_WEB_MSG) {
            if (msg.wParam == BP_WEB_UPDATE) { bp_web_js(w, (const char *)msg.lParam); free((void *)msg.lParam); }
            else if (msg.wParam == 2) bp_web_script(w, L"(function(){window.__BP_PAUSED__=true;var l=window.wallpaperPropertyListener;if(l&&typeof l.setPaused==='function')l.setPaused(true);})();");
            else if (msg.wParam == 3) bp_web_script(w, L"(function(){window.__BP_PAUSED__=false;var l=window.wallpaperPropertyListener;if(l&&typeof l.setPaused==='function')l.setPaused(false);})();");
        } else { TranslateMessage(&msg); DispatchMessageW(&msg); }
    }
    if (w->controller) (*(const BpWebControllerVtbl **)w->controller)->Close(w->controller);
    if (w->settings) IUnknown_Release((IUnknown *)w->settings);
    if (w->core) IUnknown_Release((IUnknown *)w->core);
    if (w->controller) IUnknown_Release((IUnknown *)w->controller);
    if (w->env) IUnknown_Release((IUnknown *)w->env);
    if (w->hwnd) DestroyWindow(w->hwnd);
    if (w->host_hwnd) DestroyWindow(w->host_hwnd);
    if (w->module) FreeLibrary(w->module);
    CoUninitialize(); return 0;
}

BpErr bp_win_web_attach(BpWinDisplay *d, const char *url, const char *props, BpWinWeb **out) {
    if (out) *out = NULL;
    if (!d || !url || !*url || strlen(props ? props : "{}") > 65536u) return BP_ERR_INVALID_ARG;
    bool local = _strnicmp(url, "http://", 7) != 0 && _strnicmp(url, "https://", 8) != 0;
    wchar_t full[BP_WIN_MAX_PATH] = L"";
    if (local) {
        if (!bp_web_canon_local(url, full, BP_WIN_MAX_PATH)) return BP_ERR_INVALID_ARG;
        DWORD attrs = GetFileAttributesW(full);
        if (attrs == INVALID_FILE_ATTRIBUTES) return BP_ERR_NOT_FOUND;
        if (attrs & FILE_ATTRIBUTE_DIRECTORY) return BP_ERR_INVALID_ARG;
    }
    BpWinWeb *w = (BpWinWeb *)calloc(1, sizeof(*w));
    if (!w) return BP_ERR_INTERNAL;
    w->display = d; w->local = local;
    if (local) {
        wcscpy(w->root, full);
        wchar_t *slash = wcsrchr(w->root, L'\\'); if (slash) *slash = 0;
        char utf8[BP_WIN_MAX_PATH];
        int n = WideCharToMultiByte(CP_UTF8, 0, full, -1, utf8, (int)sizeof(utf8), NULL, NULL);
        if (n <= 0) { free(w); return BP_ERR_INVALID_ARG; }
        static const char hex[] = "0123456789ABCDEF";
        char uri[BP_WIN_MAX_PATH * 3u + 16u]; size_t k = 8u; memcpy(uri, "file:///", 8u);
        int i = utf8[0] == '/' ? 1 : 0;
        for (; utf8[i] && k + 4u < sizeof(uri); i++) {
            unsigned char c = (unsigned char)utf8[i]; if (c == '\\') c = '/';
            bool safe = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                (c >= '0' && c <= '9') || c == '/' || c == ':' || c == '-' || c == '_' || c == '.' || c == '~';
            if (safe) uri[k++] = (char)c;
            else { uri[k++] = '%'; uri[k++] = hex[c >> 4]; uri[k++] = hex[c & 15u]; }
        }
        uri[k] = 0;
        if (utf8[i] || k >= BP_WIN_MAX_PATH) { free(w); return BP_ERR_INVALID_ARG; }
        bp_win_copy_cstr(d->web_url, sizeof(d->web_url), uri);
    } else bp_win_copy_cstr(d->web_url, sizeof(d->web_url), url);
    bp_win_copy_cstr(w->props, sizeof(w->props), props && *props ? props : "{}");
    w->stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->step_ready = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->init_done = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!w->stop || !w->step_ready || !w->init_done) { bp_win_web_destroy(w); return BP_ERR_INTERNAL; }
    w->thread = CreateThread(NULL, 0, bp_web_thread, w, 0, &w->tid);
    if (!w->thread) { bp_win_web_destroy(w); return BP_ERR_IO; }
    if (!bp_web_pump_wait(w->init_done, 12000) || w->failed || !w->core) {
        bp_win_web_destroy(w); return BP_ERR_UNSUPPORTED;
    }
    *out = w; return BP_OK;
}

void bp_win_web_destroy(BpWinWeb *w) {
    if (!w) return;
    if (w->thread) {
        SetEvent(w->stop); PostThreadMessageW(w->tid, WM_QUIT, 0, 0);
        (void)bp_web_pump_wait(w->thread, 5000); CloseHandle(w->thread);
    }
    if (w->stop) CloseHandle(w->stop);
    if (w->step_ready) CloseHandle(w->step_ready);
    if (w->init_done) CloseHandle(w->init_done);
    free(w);
}

BpErr bp_win_web_update(BpWinWeb *w, const char *props, bool paused) {
    if (!w || !props || strlen(props) > 65536u) return BP_ERR_INVALID_ARG;
    if (!strcmp(w->props, props) && w->paused == paused) return BP_OK;
    char *copy = _strdup(props); if (!copy) return BP_ERR_INTERNAL;
    bp_win_copy_cstr(w->props, sizeof(w->props), props); w->paused = paused;
    if (!PostThreadMessageW(w->tid, BP_WEB_MSG, BP_WEB_UPDATE, (LPARAM)copy)) free(copy);
    PostThreadMessageW(w->tid, BP_WEB_MSG, paused ? 2 : 3, 0);
    return BP_OK;
}
