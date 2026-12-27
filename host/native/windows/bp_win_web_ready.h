#ifndef RASTRA_WIN_WEB_READY_H
#define RASTRA_WIN_WEB_READY_H

static HRESULT STDMETHODCALLTYPE bp_web_completed(BpWebIUnknown *self, void *sender, void *args) {
    (void)sender;
    BpWebHandler *h = (BpWebHandler *)self;
    BOOL success = FALSE;
    HRESULT hr = args ? (*(const BpWebCompletedArgsVtbl **)args)->get_IsSuccess(args, &success) : E_POINTER;
    AcquireSRWLockShared(&h->lock);
    BpWinWeb *w = (BpWinWeb *)h->owner;
    if (w) {
        w->failed = FAILED(hr) || !success;
        SetEvent(w->step_ready);
    }
    ReleaseSRWLockShared(&h->lock);
    return S_OK;
}

// Navigate only queues a request. Keep the desktop host hidden until the
// WebView STA receives the first successful top-level completion.
static bool bp_web_navigate_ready(BpWinWeb *w, const BpWebCoreVtbl *core, const wchar_t *url) {
    static const GUID iid = { 0xd33a35bf, 0x1c49, 0x4f98, {0x93,0xab,0x00,0x6e,0x05,0x33,0xfe,0x1c} };
    static const BpWebEventVtbl vtbl = { { bp_web_qi, bp_web_addref, bp_web_release }, bp_web_completed };
    BpWebHandler *handler = bp_web_handler_new(&vtbl, w, &iid);
    if (!handler) return false;
    BpWebToken token = {0};
    bool ok = ResetEvent(w->step_ready) && SUCCEEDED(core->add_NavigationCompleted(w->core, handler, &token));
    if (ok) {
        ok = SUCCEEDED(core->Navigate(w->core, url)) && bp_web_pump_wait(w->step_ready, w->stop, 10000, false) && !w->failed;
        if (FAILED(core->remove_NavigationCompleted(w->core, token))) ok = false;
    }
    bp_web_handler_detach(&handler);
    return ok;
}

static bool bp_web_configure_core(BpWinWeb *w, const BpWebCoreVtbl *core, HANDLE *browser_proc) {
    UINT32 bpid = 0;
    if (SUCCEEDED(core->get_BrowserProcessId(w->core, &bpid)) && bpid)
        *browser_proc = bp_web_open_browser_proc(bpid);
    bool locked = SUCCEEDED(core->get_Settings(w->core, &w->settings)) && w->settings;
    if (locked) {
        const BpWebSettingsVtbl *sv = *(const BpWebSettingsVtbl **)w->settings;
        locked = SUCCEEDED(sv->put_IsWebMessageEnabled(w->settings, FALSE)) &&
            SUCCEEDED(sv->put_AreDefaultScriptDialogsEnabled(w->settings, FALSE)) &&
            SUCCEEDED(sv->put_AreDevToolsEnabled(w->settings, FALSE)) &&
            SUCCEEDED(sv->put_AreDefaultContextMenusEnabled(w->settings, FALSE));
    }
    w->nav_h = bp_web_handler_new(&g_nav_vtbl, w, &bp_web_iid_nav);
    w->win_h = bp_web_handler_new(&g_window_vtbl, w, &bp_web_iid_window);
    locked = locked && w->nav_h && w->win_h &&
        SUCCEEDED(core->add_NavigationStarting(w->core, w->nav_h, &w->nav_tok)) &&
        SUCCEEDED(core->add_FrameNavigationStarting(w->core, w->nav_h, &w->frame_tok)) &&
        SUCCEEDED(core->add_NewWindowRequested(w->core, w->win_h, &w->win_tok));
    wchar_t *init_js = locked ? bp_web_build_props_js(w->props) : NULL;
    if (locked) locked = init_js && SUCCEEDED(core->AddScriptToExecuteOnDocumentCreated(w->core, init_js, NULL));
    free(init_js);
    wchar_t *url = locked ? bp_win_utf8_to_wide(w->init_url) : NULL;
    bool ok = locked && url && bp_web_navigate_ready(w, core, url);
    free(url);
    return ok;
}
#endif
