#ifndef RASTRA_WIN_WEB_COM_H
#define RASTRA_WIN_WEB_COM_H
#include "bp_win_internal.h"
#include <stdlib.h>
#include <string.h>

typedef struct BpWebIUnknown { const void **vtbl; } BpWebIUnknown;
typedef struct BpWebUnknownVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpWebIUnknown *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(BpWebIUnknown *);
    ULONG (STDMETHODCALLTYPE *Release)(BpWebIUnknown *);
} BpWebUnknownVtbl;
typedef HRESULT (STDMETHODCALLTYPE *BpWebProc)(void);
typedef struct BpWebCompletionVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *Invoke)(BpWebIUnknown *, HRESULT, void *);
} BpWebCompletionVtbl;
typedef struct BpWebEventVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *Invoke)(BpWebIUnknown *, void *, void *);
} BpWebEventVtbl;
typedef struct BpWebToken { int64_t value; } BpWebToken;
typedef struct BpWebHandler {
    const void *vtbl; LONG refs; SRWLOCK lock; void *owner; const GUID *iid;
} BpWebHandler;

static const GUID bp_web_iid_env_done = { 0x4e8a3389, 0xc9d8, 0x4bd2, { 0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d } };
static const GUID bp_web_iid_ctrl_done = { 0x6c4819f3, 0xc9b7, 0x4260, { 0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c } };
static const GUID bp_web_iid_nav = { 0x9adbe429, 0xf36d, 0x432b, { 0x9d, 0xdc, 0xf8, 0x88, 0x1f, 0xbd, 0x76, 0xe3 } };
static const GUID bp_web_iid_window = { 0xd4c185fe, 0xc81c, 0x4989, { 0x97, 0xaf, 0x2d, 0x3f, 0xa7, 0xab, 0x56, 0x51 } };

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
    BpWebProc slots[3];
    HRESULT (STDMETHODCALLTYPE *put_IsWebMessageEnabled)(void *, BOOL);
    BpWebProc slot_dlg_get;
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
    HRESULT (STDMETHODCALLTYPE *remove_NavigationStarting)(void *, BpWebToken);
    BpWebProc slots_mid[6];
    HRESULT (STDMETHODCALLTYPE *add_NavigationCompleted)(void *, BpWebHandler *, BpWebToken *);
    HRESULT (STDMETHODCALLTYPE *remove_NavigationCompleted)(void *, BpWebToken);
    HRESULT (STDMETHODCALLTYPE *add_FrameNavigationStarting)(void *, BpWebHandler *, BpWebToken *);
    HRESULT (STDMETHODCALLTYPE *remove_FrameNavigationStarting)(void *, BpWebToken);
    BpWebProc slots_mid2[8];
    HRESULT (STDMETHODCALLTYPE *AddScriptToExecuteOnDocumentCreated)(void *, const wchar_t *, void *);
    BpWebProc RemoveScriptToExecuteOnDocumentCreated;
    HRESULT (STDMETHODCALLTYPE *ExecuteScript)(void *, const wchar_t *, void *);
    BpWebProc slots3_pre[7];
    HRESULT (STDMETHODCALLTYPE *get_BrowserProcessId)(void *, UINT32 *);
    BpWebProc slots3_post[6];
    HRESULT (STDMETHODCALLTYPE *add_NewWindowRequested)(void *, BpWebHandler *, BpWebToken *);
    HRESULT (STDMETHODCALLTYPE *remove_NewWindowRequested)(void *, BpWebToken);
} BpWebCoreVtbl;
typedef struct BpWebCompletedArgsVtbl {
    BpWebUnknownVtbl base;
    HRESULT (STDMETHODCALLTYPE *get_IsSuccess)(void *, BOOL *);
} BpWebCompletedArgsVtbl;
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

static ULONG STDMETHODCALLTYPE bp_web_addref(BpWebIUnknown *This) {
    return (ULONG)InterlockedIncrement(&((BpWebHandler *)This)->refs);
}
static ULONG STDMETHODCALLTYPE bp_web_release(BpWebIUnknown *This) {
    ULONG n = (ULONG)InterlockedDecrement(&((BpWebHandler *)This)->refs);
    if (n == 0u) free(This);
    return n;
}
static HRESULT STDMETHODCALLTYPE bp_web_qi(BpWebIUnknown *This, REFIID riid, void **out) {
    if (!out) return E_POINTER;
    const GUID *iid = ((const BpWebHandler *)This)->iid;
    if (IsEqualIID(riid, &IID_IUnknown) || (iid && IsEqualIID(riid, iid))) {
        *out = This; bp_web_addref(This); return S_OK;
    }
    *out = NULL; return E_NOINTERFACE;
}
static BpWebHandler *bp_web_handler_new(const void *vtbl, void *owner, const GUID *iid) {
    BpWebHandler *h = (BpWebHandler *)calloc(1, sizeof(*h));
    if (!h) return NULL;
    h->vtbl = vtbl; h->refs = 1; h->owner = owner; h->iid = iid;
    InitializeSRWLock(&h->lock); return h;
}
static void bp_web_handler_detach(BpWebHandler **slot) {
    if (!slot || !*slot) return;
    BpWebHandler *h = *slot; *slot = NULL;
    AcquireSRWLockExclusive(&h->lock); h->owner = NULL; ReleaseSRWLockExclusive(&h->lock);
    bp_web_release((BpWebIUnknown *)h);
}
static bool bp_web_final_path(const wchar_t *path, wchar_t *out, size_t cap) {
    HANDLE f = CreateFileW(path, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    if (f == INVALID_HANDLE_VALUE) return false;
    DWORD n = GetFinalPathNameByHandleW(f, out, (DWORD)cap, FILE_NAME_NORMALIZED);
    CloseHandle(f);
    return n > 0 && n < cap;
}
static bool bp_web_file_path_from_uri(const wchar_t *uri, wchar_t *out, size_t cap) {
    if (!uri || _wcsnicmp(uri, L"file:///", 8)) return false;
    const wchar_t *p = uri + 8, *end = p;
    while (*end && *end != L'?' && *end != L'#') end++;
    if (end == p) return false;
    int bytes = WideCharToMultiByte(CP_UTF8, 0, p, (int)(end - p), NULL, 0, NULL, NULL);
    if (bytes <= 0) return false;
    char *enc = (char *)malloc((size_t)bytes + 1u), *dec = (char *)malloc((size_t)bytes + 1u);
    if (!enc || !dec) { free(enc); free(dec); return false; }
    WideCharToMultiByte(CP_UTF8, 0, p, (int)(end - p), enc, bytes, NULL, NULL); enc[bytes] = 0;
    size_t n = 0; bool bad = false;
    for (int i = 0; enc[i]; i++) {
        unsigned char c = (unsigned char)enc[i];
        if (c == '%' && enc[i + 1] && enc[i + 2]) {
            int hi = (enc[i+1]>='0'&&enc[i+1]<='9')?enc[i+1]-'0':((enc[i+1]|32)>='a'&&(enc[i+1]|32)<='f'?(enc[i+1]|32)-'a'+10:-1);
            int lo = (enc[i+2]>='0'&&enc[i+2]<='9')?enc[i+2]-'0':((enc[i+2]|32)>='a'&&(enc[i+2]|32)<='f'?(enc[i+2]|32)-'a'+10:-1);
            if (hi >= 0 && lo >= 0) {
                unsigned char v = (unsigned char)((hi << 4) | lo);
                if (v == 0) { bad = true; break; }
                dec[n++] = v == '\\' ? '/' : (char)v; i += 2; continue;
            }
        }
        dec[n++] = c == '\\' ? '/' : (char)c;
    }
    dec[n] = 0;
    int wide = bad ? 0 : MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, dec, -1, NULL, 0);
    bool ok = !bad && wide > 0 && (size_t)wide < cap;
    if (ok) {
        MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, dec, -1, out, wide);
        for (int i = 0; out[i]; i++) if (out[i] == L'/') out[i] = L'\\';
        wchar_t c0 = out[0];
        ok = ((c0 >= L'A' && c0 <= L'Z') || (c0 >= L'a' && c0 <= L'z')) && out[1] == L':' && out[2] == L'\\';
    }
    free(enc); free(dec); return ok;
}
#endif
