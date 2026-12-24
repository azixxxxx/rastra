#ifndef BLOODPAPER_WIN_WEB_COM_H
#define BLOODPAPER_WIN_WEB_COM_H
#include "bp_win_internal.h"
#include <string.h>

typedef struct BpWebIUnknown { const void **vtbl; } BpWebIUnknown;
typedef struct BpWebUnknownVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpWebIUnknown *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(BpWebIUnknown *);
    ULONG (STDMETHODCALLTYPE *Release)(BpWebIUnknown *);
} BpWebUnknownVtbl;
typedef HRESULT (STDMETHODCALLTYPE *BpWebProc)(void);
typedef struct BpWebCompletionVtbl { BpWebUnknownVtbl base; BpWebProc Invoke; } BpWebCompletionVtbl;
typedef struct BpWebEventVtbl { BpWebUnknownVtbl base; BpWebProc Invoke; } BpWebEventVtbl;
typedef struct BpWebToken { int64_t value; } BpWebToken;
typedef struct BpWebHandler { const BpWebEventVtbl *vtbl; LONG refs; void *owner; const GUID *iid; } BpWebHandler;

static const GUID bp_web_iid_env_done = { 0x4e8a3389, 0xc9d8, 0x4bd2, { 0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d } };
static const GUID bp_web_iid_ctrl_done = { 0x6c4819f3, 0xc9b7, 0x4260, { 0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c } };
static const GUID bp_web_iid_nav = { 0x9adbe429, 0xf36d, 0x432b, { 0x9d, 0xdc, 0xf8, 0x88, 0x1f, 0xbd, 0x76, 0xe3 } };
static const GUID bp_web_iid_window = { 0xd4c185fe, 0xc81c, 0x4989, { 0x97, 0xaf, 0x2d, 0x3f, 0xa7, 0xab, 0x56, 0x51 } };

static int bp_web_hex(unsigned char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static bool bp_web_file_path_from_uri(const wchar_t *uri, wchar_t *out, size_t cap) {
    if (_wcsnicmp(uri, L"file:", 5)) return false;
    const wchar_t *p = uri + 5; while (*p == '/' || *p == '\\') p++;
    int bytes = WideCharToMultiByte(CP_UTF8, 0, p, -1, NULL, 0, NULL, NULL);
    if (bytes <= 0) return false;
    char *encoded = (char *)malloc((size_t)bytes);
    char *decoded = (char *)malloc((size_t)bytes);
    if (!encoded || !decoded) { free(encoded); free(decoded); return false; }
    WideCharToMultiByte(CP_UTF8, 0, p, -1, encoded, bytes, NULL, NULL);
    size_t n = 0;
    for (int i = 0; encoded[i]; i++) {
        unsigned char c = (unsigned char)encoded[i];
        if (c == '%' && encoded[i + 1] && encoded[i + 2]) {
            int hi = bp_web_hex((unsigned char)encoded[i + 1]);
            int lo = bp_web_hex((unsigned char)encoded[i + 2]);
            if (hi >= 0 && lo >= 0) { decoded[n++] = (char)((hi << 4) | lo); i += 2; continue; }
        }
        decoded[n++] = c == '\\' ? '/' : (char)c;
    }
    decoded[n] = 0;
    int wide = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, decoded, -1, NULL, 0);
    bool ok = wide > 0 && (size_t)wide < cap;
    if (ok) {
        MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, decoded, -1, out, wide);
        for (int i = 0; out[i]; i++) if (out[i] == '/') out[i] = '\\';
    }
    free(encoded); free(decoded);
    return ok;
}

typedef struct BpWebEnvironmentVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *CreateController)(void *, HWND, BpWebHandler *);
    BpWebProc slots[4];
} BpWebEnvironmentVtbl;
typedef struct BpWebControllerVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *get_IsVisible)(void *, BOOL *);
    HRESULT (STDMETHODCALLTYPE *put_IsVisible)(void *, BOOL);
    HRESULT (STDMETHODCALLTYPE *get_Bounds)(void *, RECT *);
    HRESULT (STDMETHODCALLTYPE *put_Bounds)(void *, RECT);
    BpWebProc slots[14];
    HRESULT (STDMETHODCALLTYPE *get_ParentWindow)(void *, HWND *);
    HRESULT (STDMETHODCALLTYPE *put_ParentWindow)(void *, HWND);
    HRESULT (STDMETHODCALLTYPE *NotifyParentWindowPositionChanged)(void *);
    HRESULT (STDMETHODCALLTYPE *Close)(void *);
    HRESULT (STDMETHODCALLTYPE *get_CoreWebView2)(void *, void **);
} BpWebControllerVtbl;
typedef struct BpWebSettingsVtbl {
    BpWebUnknownVtbl base;
    BpWebProc slots[5];
    HRESULT (STDMETHODCALLTYPE *put_AreDefaultScriptDialogsEnabled)(void *, BOOL);
    BpWebProc slots2[3];
    HRESULT (STDMETHODCALLTYPE *put_AreDevToolsEnabled)(void *, BOOL);
    BpWebProc slot_ctx_get;
    HRESULT (STDMETHODCALLTYPE *put_AreDefaultContextMenusEnabled)(void *, BOOL);
} BpWebSettingsVtbl;
typedef struct BpWebCoreVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *get_Settings)(void *, void **);
    BpWebProc get_Source;
    HRESULT (STDMETHODCALLTYPE *Navigate)(void *, const wchar_t *);
    BpWebProc NavigateToString;
    HRESULT (STDMETHODCALLTYPE *add_NavigationStarting)(void *, BpWebHandler *, BpWebToken *);
    BpWebProc slots2[21];
    HRESULT (STDMETHODCALLTYPE *ExecuteScript)(void *, const wchar_t *, void *);
    BpWebProc slots3[14];
    HRESULT (STDMETHODCALLTYPE *add_NewWindowRequested)(void *, BpWebHandler *, BpWebToken *);
    BpWebProc slots4[13];
} BpWebCoreVtbl;
typedef struct BpWebNavArgsVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *get_Uri)(void *, wchar_t **);
    BpWebProc slots[4];
    HRESULT (STDMETHODCALLTYPE *put_Cancel)(void *, BOOL);
} BpWebNavArgsVtbl;
typedef struct BpWebNewWindowArgsVtbl {
    BpWebUnknownVtbl base;
    BpWebProc slots[3];
    HRESULT (STDMETHODCALLTYPE *put_Handled)(void *, BOOL);
} BpWebNewWindowArgsVtbl;

static HRESULT STDMETHODCALLTYPE bp_web_qi(BpWebIUnknown *This, REFIID riid, void **out) {
    if (!out) return E_POINTER;
    const GUID *iid = ((const BpWebHandler *)This)->iid;
    *out = IsEqualIID(riid, &IID_IUnknown) || (iid && IsEqualIID(riid, iid)) ? (void *)This : NULL;
    return *out ? S_OK : E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE bp_web_addref(BpWebIUnknown *This) {
    return (ULONG)InterlockedIncrement(&((BpWebHandler *)This)->refs);
}
static ULONG STDMETHODCALLTYPE bp_web_release(BpWebIUnknown *This) {
    return (ULONG)InterlockedDecrement(&((BpWebHandler *)This)->refs);
}
#endif
