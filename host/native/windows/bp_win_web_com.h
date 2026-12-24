#ifndef BLOODPAPER_WIN_WEB_COM_H
#define BLOODPAPER_WIN_WEB_COM_H
#include "bp_win_internal.h"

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
typedef struct BpWebHandler { const BpWebEventVtbl *vtbl; LONG refs; void *owner; } BpWebHandler;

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
    *out = IsEqualIID(riid, &IID_IUnknown) ? (void *)This : NULL;
    return *out ? S_OK : E_NOINTERFACE;
}
static ULONG STDMETHODCALLTYPE bp_web_addref(BpWebIUnknown *This) {
    return (ULONG)InterlockedIncrement(&((BpWebHandler *)This)->refs);
}
static ULONG STDMETHODCALLTYPE bp_web_release(BpWebIUnknown *This) {
    return (ULONG)InterlockedDecrement(&((BpWebHandler *)This)->refs);
}
#endif
