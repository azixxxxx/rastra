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
#endif
