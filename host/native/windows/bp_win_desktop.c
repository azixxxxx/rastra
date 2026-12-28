#include "bp_win_private.h"
#include "bp_win_util.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const wchar_t *BP_OFFSCREEN_CLASS = L"RastraOffscreenHost";
static HWND g_offscreen_host;

typedef struct BpWinDesktopProbe {
    HWND defview_host;
    HWND defview;
    HWND worker;
} BpWinDesktopProbe;

static bool bp_win_offscreen_host_enabled(void) {
    const char *env = getenv("RASTRA_TEST_OFFSCREEN_HOST");
    return env && strcmp(env, "1") == 0;
}

static HWND bp_win_offscreen_host_ensure(void) {
    int vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    int vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
    int vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
    int vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
    if (vw <= 0 || vh <= 0) {
        vx = 0; vy = 0;
        vw = GetSystemMetrics(SM_CXSCREEN);
        vh = GetSystemMetrics(SM_CYSCREEN);
    }
    if (vw <= 0) vw = 1920;
    if (vh <= 0) vh = 1080;
    if (g_offscreen_host && IsWindow(g_offscreen_host)) {
        if (!SetWindowPos(g_offscreen_host, NULL, vx, vy, vw, vh,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_HIDEWINDOW)) {
            fprintf(stderr, "rastra: offscreen host resize failed: %lu\n", GetLastError());
        }
        return g_offscreen_host;
    }
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = DefWindowProcW,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = BP_OFFSCREEN_CLASS };
    if (!RegisterClassExW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
        fprintf(stderr, "rastra: offscreen host class failed: %lu\n", GetLastError());
        return NULL;
    }
    g_offscreen_host = CreateWindowExW(
        WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        BP_OFFSCREEN_CLASS, L"RastraOffscreenHost", WS_POPUP,
        vx, vy, vw, vh, NULL, NULL, wc.hInstance, NULL);
    if (!g_offscreen_host) {
        fprintf(stderr, "rastra: offscreen host create failed: %lu\n", GetLastError());
    }
    return g_offscreen_host;
}

void bp_win_offscreen_host_destroy(void) {
    if (g_offscreen_host && IsWindow(g_offscreen_host)) {
        if (!DestroyWindow(g_offscreen_host)) {
            fprintf(stderr, "rastra: offscreen host destroy failed: %lu\n", GetLastError());
        }
    }
    g_offscreen_host = NULL;
}

static BOOL CALLBACK bp_win_find_desktop(HWND top, LPARAM param) {
    BpWinDesktopProbe *p = (BpWinDesktopProbe *)param;
    HWND view = FindWindowExW(top, NULL, L"SHELLDLL_DefView", NULL);
    if (!view) return TRUE;
    p->defview_host = top;
    p->defview = view;
    p->worker = FindWindowExW(NULL, top, L"WorkerW", NULL);
    return FALSE;
}

static bool bp_win_probe_desktop(HWND progman, HWND *out_parent, HWND *out_after, bool *out_raised) {
    HWND defview = FindWindowExW(progman, NULL, L"SHELLDLL_DefView", NULL);
    bool raised = (GetWindowLongPtrW(progman, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP) != 0;
    if (defview && raised) {
        *out_parent = progman;
        *out_after = defview;
        *out_raised = true;
        return true;
    }
    BpWinDesktopProbe probe = {0};
    EnumWindows(bp_win_find_desktop, (LPARAM)&probe);
    if (probe.worker) {
        *out_parent = probe.worker;
        *out_after = HWND_TOP;
        *out_raised = false;
        return true;
    }
    if (probe.defview_host && probe.defview &&
        (GetWindowLongPtrW(probe.defview_host, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP)) {
        *out_parent = probe.defview_host;
        *out_after = probe.defview;
        *out_raised = true;
        return true;
    }
    return false;
}

bool bp_win_desktop_probe_readonly(HWND *out_parent, HWND *out_after, bool *out_raised) {
    if (!out_parent || !out_after || !out_raised) return false;
    *out_parent = NULL;
    *out_after = HWND_TOP;
    *out_raised = false;
    if (bp_win_offscreen_host_enabled()) {
        if (!g_offscreen_host || !IsWindow(g_offscreen_host)) return false;
        *out_parent = g_offscreen_host;
        *out_after = HWND_TOP;
        *out_raised = true;
        return true;
    }
    HWND progman = FindWindowW(L"Progman", NULL);
    return progman != NULL && bp_win_probe_desktop(progman, out_parent, out_after, out_raised);
}

bool bp_win_desktop_target(HWND *out_parent, HWND *out_after, bool *out_raised) {
    if (!out_parent || !out_after || !out_raised) return false;
    *out_parent = NULL;
    *out_after = HWND_TOP;
    *out_raised = false;
    if (bp_win_offscreen_host_enabled()) {
        HWND host = bp_win_offscreen_host_ensure();
        if (!host) return false;
        *out_parent = host;
        *out_after = HWND_TOP;
        *out_raised = true;
        return true;
    }
    HWND progman = FindWindowW(L"Progman", NULL);
    if (!progman) return false;
    if (bp_win_probe_desktop(progman, out_parent, out_after, out_raised)) return true;
    DWORD_PTR result = 0;
    if (!SendMessageTimeoutW(progman, 0x052C, 0xD, 1, SMTO_NORMAL, 1000, &result)) {
        fprintf(stderr, "rastra: progman 0x052C failed: %lu\n", GetLastError());
        return false;
    }
    return bp_win_probe_desktop(progman, out_parent, out_after, out_raised);
}

bool bp_win_attach_to(HWND hwnd, const BpMonitorInfo *monitor, HWND parent, HWND after, bool raised) {
    if (!hwnd || !monitor || !parent || !IsWindow(hwnd) || !IsWindow(parent)) return false;
    LONG_PTR ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if (raised && !(ex & WS_EX_NOREDIRECTIONBITMAP)) {
        // Raised Progman has no redirection bitmap; GDI STATIC_DIB needs a layered child surface.
        SetLastError(ERROR_SUCCESS);
        if (!SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (LONG_PTR)WS_EX_LAYERED) && GetLastError())
            return false;
        if (!SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA)) return false;
    }
    LONG_PTR style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    SetLastError(ERROR_SUCCESS);
    if (!SetWindowLongPtrW(hwnd, GWL_STYLE, (style & ~(LONG_PTR)WS_POPUP) | (LONG_PTR)WS_CHILD) &&
        GetLastError()) return false;
    if (!SetParent(hwnd, parent) && GetAncestor(hwnd, GA_PARENT) != parent) return false;
    POINT pt = { monitor->x, monitor->y };
    if (!ScreenToClient(parent, &pt)) return false;
    return SetWindowPos(hwnd, after ? after : HWND_TOP, pt.x, pt.y, monitor->width, monitor->height,
        SWP_NOACTIVATE | SWP_FRAMECHANGED) != 0;
}

bool bp_win_display_attach_desktop(BpWinDisplay *display) {
    if (!display || !display->hwnd || !IsWindow(display->hwnd)) return false;
    HWND parent = NULL, after = HWND_TOP;
    bool raised = false;
    if (!bp_win_desktop_probe_readonly(&parent, &after, &raised)) return false;
    return bp_win_attach_to(display->hwnd, &display->monitor, parent, after, raised);
}

bool bp_win_display_set_userdata(BpWinDisplay *d) {
    if (!d || !d->hwnd || !IsWindow(d->hwnd)) return false;
    SetLastError(ERROR_SUCCESS);
    return SetWindowLongPtrW(d->hwnd, GWLP_USERDATA, (LONG_PTR)d) != 0 ||
        GetLastError() == ERROR_SUCCESS;
}

bool bp_win_daemon_check_static_health(BpWinDaemon *daemon) {
    if (!daemon) return true;
    int n = daemon->display_count < BP_WIN_MAX_MONITORS ? daemon->display_count : BP_WIN_MAX_MONITORS;
    bool healthy = true;
    for (int i = 0; i < n; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        if (d->static_dcomp && !bp_win_static_dcomp_healthy(d)) {
            d->device_lost = true;
            healthy = false;
        }
    }
    return healthy;
}

bool bp_win_daemon_topology_healthy(BpWinDaemon *daemon) {
    if (!daemon || daemon->display_count <= 0 || daemon->mode == BP_MODE_IDLE) return false;
    if (!bp_win_daemon_check_static_health(daemon)) {
        fprintf(stderr, "rastra: static WARP DComp device lost; recovering displays\n");
        return false;
    }
    BpWinMonitorList monitors;
    bp_win_collect_monitors(&monitors);
    int count = 0;
    for (int i = 0; i < monitors.count; i++) {
        if (bp_win_daemon_targets_monitor(daemon, &monitors.items[i]))
            monitors.items[count++] = monitors.items[i];
    }
    if (count != daemon->display_count) return false;
    HWND parent = NULL, after = HWND_TOP;
    bool raised = false;
    if (!bp_win_desktop_probe_readonly(&parent, &after, &raised)) return false;
    for (int i = 0; i < count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        const BpMonitorInfo *m = &monitors.items[i];
        if (strcmp(d->monitor.display_id, m->display_id) != 0 ||
            d->monitor.x != m->x || d->monitor.y != m->y ||
            d->monitor.width != m->width || d->monitor.height != m->height ||
            d->monitor.scale_milli != m->scale_milli) return false;
        if (d->device_lost || !d->hwnd || !IsWindow(d->hwnd)) return false;
        if (GetAncestor(d->hwnd, GA_PARENT) != parent) return false;
        if ((d->static_dcomp && !raised) || (d->dib && raised)) return false;
        if (!bp_win_display_is_static(d)) {
            if (!d->device || ID3D11Device_GetDeviceRemovedReason(d->device) != S_OK) {
                d->device_lost = true;
                return false;
            }
        }
        if (daemon->need_reattach) {
            POINT pt = { m->x, m->y };
            if (!ScreenToClient(parent, &pt) ||
                !SetWindowPos(d->hwnd, after ? after : HWND_TOP, pt.x, pt.y, m->width, m->height,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED)) return false;
        }
    }
    return true;
}

bool bp_win_daemon_targets_monitor(const BpWinDaemon *daemon, const BpMonitorInfo *monitor) {
    return !strcmp(daemon->target_display, "all") || !strcmp(daemon->target_display, monitor->display_id)
        || !_stricmp(monitor->name, daemon->target_display);
}

BpErr bp_win_daemon_sync_displays(BpWinDaemon *daemon) {
    if (!daemon) return BP_ERR_INVALID_ARG;
    if (daemon->mode == BP_MODE_IDLE && !daemon->active_target[0]) {
        for (int i = 0; i < daemon->display_count; i++) bp_win_display_destroy(&daemon->displays[i]);
        daemon->display_count = 0;
        daemon->need_reattach = false;
        return BP_OK;
    }
    if (bp_win_daemon_topology_healthy(daemon)) {
        daemon->need_reattach = false;
        bp_win_daemon_refresh_pause(daemon);
        return BP_OK;
    }
    return bp_win_daemon_apply(daemon);
}

BpErr bp_win_daemon_apply(BpWinDaemon *daemon) {
    if (!daemon || !daemon->active_target[0]) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_apply_candidate(daemon, daemon, "");
    if (err == BP_OK) {
        if (daemon->auto_scale && daemon->display_count > 0)
            daemon->render_scale = daemon->displays[0].render_scale;
        bp_win_daemon_refresh_pause(daemon);
        if (daemon->need_reattach) return BP_ERR_IO;
    }
    return err;
}

void bp_win_display_set_animated(BpWinDisplay *display, bool animated) {
    if (display) display->animated = animated;
}
