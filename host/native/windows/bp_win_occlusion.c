#include "bp_win_private.h"
#include "bp_win_util.h"
#include <dwmapi.h>
#include <stdio.h>

#define BP_WIN_OCCL_EDGE_TOL 4L
#define BP_WIN_OCCL_MIN_ALPHA 230u
#define BP_WIN_OCCL_MAX_DIM 1000000LL
#define BP_WIN_OCCL_MAX_WINDOWS 4096u
#define BP_WIN_POLICY_FAST_DEBOUNCE_US 50000ULL

typedef struct BpWinEventSpec {
    DWORD min_event;
    DWORD max_event;
} BpWinEventSpec;

static const BpWinEventSpec k_occl_events[BP_WIN_OCCLUSION_HOOK_COUNT] = {
    { EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND },
    { EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND },
    { EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND },
    { EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE },
    { EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE },
};

static SRWLOCK g_occl_lock = SRWLOCK_INIT;
static BpWinDaemon *g_occl_daemon = NULL;

static bool bp_win_is_desktop_host(HWND hwnd) {
    return hwnd && FindWindowExW(hwnd, NULL, L"SHELLDLL_DefView", NULL) != NULL;
}

static bool bp_win_window_qualifies(HWND hwnd, HWND ignore_hwnd, bool dwm_ok) {
    if (!hwnd || hwnd == ignore_hwnd || bp_win_is_shell_or_desktop_window(hwnd)) return false;
    if (!IsWindowVisible(hwnd) || IsIconic(hwnd)) return false;
    wchar_t cls[64] = {0};
    if (GetClassNameW(hwnd, cls, 64) > 0 && !wcscmp(cls, L"RastraUiWindow") && !IsZoomed(hwnd)) {
        return false;
    }
    DWORD cloak = 0;
    if (dwm_ok &&
        SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloak, sizeof(cloak))) &&
        cloak != 0u) {
        return false;
    }
    LONG_PTR ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if (ex & WS_EX_TOOLWINDOW) return false;
    if ((ex & WS_EX_TRANSPARENT) && (ex & (WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP))) return false;
    if (ex & WS_EX_LAYERED) {
        BYTE alpha = 255u;
        DWORD flags = 0u;
        if (GetLayeredWindowAttributes(hwnd, NULL, &alpha, &flags) &&
            (flags & LWA_ALPHA) && alpha < BP_WIN_OCCL_MIN_ALPHA) {
            return false;
        }
    }
    return true;
}

static bool bp_win_window_bounds(HWND hwnd, bool dwm_ok, RECT *out) {
    if (!hwnd || !out) return false;
    if (dwm_ok &&
        SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, out, sizeof(*out))) &&
        out->right > out->left && out->bottom > out->top) {
        return true;
    }
    return GetWindowRect(hwnd, out) && out->right > out->left && out->bottom > out->top;
}

static bool bp_win_rect_occludes_monitor(HWND hwnd, HMONITOR mon, const MONITORINFO *mi, const RECT *rc) {
    if (!mi || !rc) return false;
    if (mi->rcMonitor.right <= mi->rcMonitor.left || mi->rcMonitor.bottom <= mi->rcMonitor.top) return false;
    if (rc->left <= mi->rcMonitor.left + BP_WIN_OCCL_EDGE_TOL &&
        rc->top <= mi->rcMonitor.top + BP_WIN_OCCL_EDGE_TOL &&
        rc->right >= mi->rcMonitor.right - BP_WIN_OCCL_EDGE_TOL &&
        rc->bottom >= mi->rcMonitor.bottom - BP_WIN_OCCL_EDGE_TOL) {
        return true;
    }
    int64_t work_w = (int64_t)mi->rcWork.right - (int64_t)mi->rcWork.left;
    int64_t work_h = (int64_t)mi->rcWork.bottom - (int64_t)mi->rcWork.top;
    if (work_w <= 0 || work_h <= 0 || work_w > BP_WIN_OCCL_MAX_DIM || work_h > BP_WIN_OCCL_MAX_DIM) {
        return false;
    }
    LONG il = rc->left > mi->rcWork.left ? rc->left : mi->rcWork.left;
    LONG it = rc->top > mi->rcWork.top ? rc->top : mi->rcWork.top;
    LONG ir = rc->right < mi->rcWork.right ? rc->right : mi->rcWork.right;
    LONG ib = rc->bottom < mi->rcWork.bottom ? rc->bottom : mi->rcWork.bottom;
    if (ir <= il || ib <= it) return false;
    if (rc->left <= mi->rcWork.left + BP_WIN_OCCL_EDGE_TOL &&
        rc->top <= mi->rcWork.top + BP_WIN_OCCL_EDGE_TOL &&
        rc->right >= mi->rcWork.right - BP_WIN_OCCL_EDGE_TOL &&
        rc->bottom >= mi->rcWork.bottom - BP_WIN_OCCL_EDGE_TOL) {
        return true;
    }
    int64_t overlap_area = ((int64_t)ir - (int64_t)il) * ((int64_t)ib - (int64_t)it);
    int64_t work_area = work_w * work_h;
    if (overlap_area * 100LL >= work_area * 95LL) return true;
    return IsZoomed(hwnd) && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == mon;
}

static bool bp_win_scan_zorder(HMONITOR target_mon, const MONITORINFO *target_mi, HWND ignore_hwnd) {
    bool dwm_ok = bp_win_dll_ready(L"dwmapi.dll");
    uint32_t steps = 0u;
    for (HWND hwnd = GetTopWindow(NULL); hwnd && steps < BP_WIN_OCCL_MAX_WINDOWS; steps++) {
        // Stop at the desktop host so Win+D ("Show Desktop") does not match windows behind it.
        if (bp_win_is_desktop_host(hwnd)) break;
        if (bp_win_window_qualifies(hwnd, ignore_hwnd, dwm_ok)) {
            RECT rc;
            if (bp_win_window_bounds(hwnd, dwm_ok, &rc)) {
                if (target_mon && target_mi) {
                    if (bp_win_rect_occludes_monitor(hwnd, target_mon, target_mi, &rc)) return true;
                } else {
                    HMONITOR mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
                    MONITORINFO mi = { .cbSize = sizeof(mi) };
                    if (mon && GetMonitorInfoW(mon, &mi) &&
                        bp_win_rect_occludes_monitor(hwnd, mon, &mi, &rc)) {
                        return true;
                    }
                }
            }
        }
        HWND next = GetWindow(hwnd, GW_HWNDNEXT);
        if (next == hwnd) break;
        hwnd = next;
    }
    return false;
}

bool bp_win_monitor_is_occluded(HMONITOR mon, HWND ignore_hwnd) {
    if (!mon) return false;
    DPI_AWARENESS_CONTEXT prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    bool occluded = GetMonitorInfoW(mon, &mi) && bp_win_scan_zorder(mon, &mi, ignore_hwnd);
    if (prev) SetThreadDpiAwarenessContext(prev);
    return occluded;
}

bool bp_win_any_monitor_occluded(HWND ignore_hwnd) {
    DPI_AWARENESS_CONTEXT prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    bool occluded = bp_win_scan_zorder(NULL, NULL, ignore_hwnd);
    if (prev) SetThreadDpiAwarenessContext(prev);
    return occluded;
}

static bool bp_win_event_window_relevant(DWORD event, HWND hwnd) {
    if (event == EVENT_SYSTEM_FOREGROUND) return true;
    if (!hwnd) return false;
    if (event == EVENT_OBJECT_DESTROY) return true;
    if (GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_CHILD) return false;
    if (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) return false;
    if (bp_win_is_shell_or_desktop_window(hwnd)) return false;
    if ((event == EVENT_OBJECT_LOCATIONCHANGE || event == EVENT_OBJECT_SHOW) &&
        !IsWindowVisible(hwnd)) {
        return false;
    }
    return true;
}

static void CALLBACK bp_win_occl_event_cb(HWINEVENTHOOK hook, DWORD event, HWND hwnd,
    LONG id_object, LONG id_child, DWORD thread_id, DWORD event_time) {
    (void)hook; (void)thread_id; (void)event_time;
    bool fast = true;
    if (event == EVENT_OBJECT_LOCATIONCHANGE || event == EVENT_OBJECT_DESTROY ||
        event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_HIDE) {
        if (id_object != OBJID_WINDOW || id_child != CHILDID_SELF) return;
        fast = false;
    }
    if (!bp_win_event_window_relevant(event, hwnd)) return;
    AcquireSRWLockShared(&g_occl_lock);
    BpWinDaemon *daemon = g_occl_daemon;
    if (daemon && !daemon->stopping) {
        uint64_t delay = fast ? BP_WIN_POLICY_FAST_DEBOUNCE_US : BP_WIN_POLICY_DEBOUNCE_US;
        uint64_t due = bp_win_now_us() + delay;
        if (!daemon->need_policy) {
            daemon->need_policy = true;
            daemon->policy_due_us = due;
            if (daemon->wake_event && !SetEvent(daemon->wake_event)) {
                fprintf(stderr, "rastra: occlusion wake event failed: %lu\n",
                    (unsigned long)GetLastError());
            }
        } else if (fast && daemon->policy_due_us > due) {
            daemon->policy_due_us = due;
        }
    }
    ReleaseSRWLockShared(&g_occl_lock);
}

void bp_win_occlusion_hooks_install(BpWinDaemon *daemon) {
    if (!daemon) return;
    AcquireSRWLockExclusive(&g_occl_lock);
    g_occl_daemon = daemon;
    ReleaseSRWLockExclusive(&g_occl_lock);
    DWORD flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    for (int i = 0; i < BP_WIN_OCCLUSION_HOOK_COUNT; i++) {
        daemon->occlusion_hooks[i] = SetWinEventHook(k_occl_events[i].min_event,
            k_occl_events[i].max_event, NULL, bp_win_occl_event_cb, 0, 0, flags);
        if (!daemon->occlusion_hooks[i]) {
            fprintf(stderr, "rastra: SetWinEventHook(0x%lx..0x%lx) failed: %lu\n",
                (unsigned long)k_occl_events[i].min_event,
                (unsigned long)k_occl_events[i].max_event,
                (unsigned long)GetLastError());
        }
    }
}

void bp_win_occlusion_hooks_uninstall(BpWinDaemon *daemon) {
    AcquireSRWLockExclusive(&g_occl_lock);
    if (!daemon || g_occl_daemon == daemon) g_occl_daemon = NULL;
    ReleaseSRWLockExclusive(&g_occl_lock);
    if (!daemon) return;
    for (int i = 0; i < BP_WIN_OCCLUSION_HOOK_COUNT; i++) {
        if (daemon->occlusion_hooks[i]) {
            if (!UnhookWinEvent(daemon->occlusion_hooks[i])) {
                fprintf(stderr, "rastra: UnhookWinEvent[%d] failed: %lu\n",
                    i, (unsigned long)GetLastError());
            }
            daemon->occlusion_hooks[i] = NULL;
        }
    }
}
