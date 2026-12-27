#ifndef RASTRA_WIN_UTIL_H
#define RASTRA_WIN_UTIL_H

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#ifdef _WIN32
#include "bp_win_private.h"
#include <dwmapi.h>
#include <shellapi.h>
#include <wchar.h>

void bp_win_shared_device_invalidate(ID3D11Device *dead);
bool bp_win_session_locked(void);
void bp_win_supervisor_sync(void);
bool bp_win_json_uint_token(const char *raw);
BpErr bp_win_json_fx_fields(const char *json, const uint8_t *base, size_t base_len,
    char **src, size_t *src_len, uint8_t **params, size_t *params_len, bool *has);
BpErr bp_win_json_policy(BpWinDaemon *daemon, const char *json, bool stage);
BpErr bp_win_json_apply(BpWinDaemon *daemon, const char *json);

static inline bool bp_win_is_shell_or_desktop_window(HWND hwnd) {
    if (!hwnd || hwnd == GetDesktopWindow() || hwnd == GetShellWindow()) return true;
    wchar_t cls[64] = {0};
    if (GetClassNameW(hwnd, cls, 64) <= 0) return false;
    return !wcscmp(cls, L"Progman") || !wcscmp(cls, L"WorkerW") ||
        !wcscmp(cls, L"SHELLDLL_DefView") || !wcscmp(cls, L"Shell_TrayWnd") ||
        !wcscmp(cls, L"Shell_SecondaryTrayWnd") || !wcscmp(cls, L"RastraDisplayHost") ||
        !wcscmp(cls, L"RastraSupervisor");
}

static inline bool bp_win_window_covers_monitor(HWND fg, HMONITOR target_mon, HWND ignore_hwnd) {
    if (!fg || fg == ignore_hwnd || bp_win_is_shell_or_desktop_window(fg)) return false;
    if (!IsWindowVisible(fg) || IsIconic(fg)) return false;
    int cloak = 0;
    if (bp_win_dll_ready(L"dwmapi.dll") && SUCCEEDED(DwmGetWindowAttribute(fg, DWMWA_CLOAKED, &cloak, sizeof(cloak))) && cloak != 0) {
        return false;
    }
    LONG_PTR ex = GetWindowLongPtrW(fg, GWL_EXSTYLE);
    if ((ex & WS_EX_TRANSPARENT) && (ex & WS_EX_LAYERED)) return false;
    if (ex & WS_EX_LAYERED) {
        BYTE alpha = 255;
        DWORD flags = 0;
        if (GetLayeredWindowAttributes(fg, NULL, &alpha, &flags) && (flags & LWA_ALPHA) && alpha == 0) {
            return false;
        }
    }
    HMONITOR mon = target_mon ? target_mon : MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
    if (!mon) return false;
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    RECT rc;
    if (!GetMonitorInfoW(mon, &mi) || !GetWindowRect(fg, &rc)) return false;
    return rc.left <= mi.rcMonitor.left && rc.top <= mi.rcMonitor.top &&
        rc.right >= mi.rcMonitor.right && rc.bottom >= mi.rcMonitor.bottom;
}

static inline bool bp_win_exclusive_fullscreen_active(void) {
    if (bp_win_session_locked()) return true;
    HWND fg = GetForegroundWindow();
    if (bp_win_is_shell_or_desktop_window(fg)) return false;
    QUERY_USER_NOTIFICATION_STATE qns = QUNS_ACCEPTS_NOTIFICATIONS;
    return SUCCEEDED(SHQueryUserNotificationState(&qns)) &&
        (qns == QUNS_RUNNING_D3D_FULL_SCREEN || qns == QUNS_PRESENTATION_MODE);
}

#endif

static inline bool bp_win_fgt(float x, float t) { return isfinite(x) && x > t; }
static inline bool bp_win_fge(float x, float t) { return isfinite(x) && x >= t; }
static inline bool bp_win_fne1(float x) { return isfinite(x) && fabsf(x - 1.0f) > 0.0001f; }

static inline bool bp_win_fx_v2_motion(const float *v) {
    // Slot 58 is living_horizon for legacy effects.
    if (bp_win_fge(v[35], 0.5f) && isfinite(v[0]) && floorf(v[0] + 0.5f) >= 31.0f &&
        bp_win_fgt(v[58], 0.001f)) return true;
    for (uint32_t i = 52u; i <= 57u; i++) if (bp_win_fgt(v[i], 0.0001f)) return true;
    return false;
}

static inline bool bp_win_fx_values_active(const float v[64]) {
    if (bp_win_fgt(v[0], 0.5f) || bp_win_fgt(v[4], 0.5f) || bp_win_fgt(v[5], 0.0001f) ||
        bp_win_fgt(v[6], 0.0001f) || bp_win_fgt(v[7], 0.0001f) || bp_win_fge(v[8], 0.5f) ||
        bp_win_fgt(v[15], 0.5f) || bp_win_fne1(v[11]) || bp_win_fne1(v[12]) ||
        bp_win_fne1(v[13]) || bp_win_fne1(v[14])) return true;
    if (bp_win_fge(v[35], 0.5f)) {
        return bp_win_fgt(v[16], 0.0001f) || bp_win_fgt(v[17], 0.0001f) || bp_win_fgt(v[18], 0.0001f) ||
            bp_win_fgt(v[19], 0.5f) || bp_win_fgt(v[20], 0.0001f) || bp_win_fgt(v[21], 0.0001f) ||
            bp_win_fgt(v[23], 0.0001f) || bp_win_fgt(v[24], 0.0001f) || bp_win_fgt(v[25], 0.0001f) ||
            bp_win_fgt(v[26], 0.0001f) || bp_win_fgt(v[28], 0.0001f) || bp_win_fgt(v[29], 0.0001f) ||
            bp_win_fgt(v[31], 0.0001f) || bp_win_fgt(v[32], 0.0001f) || bp_win_fx_v2_motion(v);
    }
    return false;
}

static inline bool bp_win_fx_bytes_active(const uint8_t *params, size_t len) {
    if (!params || (len != 64u && len != 256u)) return false;
    float v[64] = {0};
    memcpy(v, params, len);
    return bp_win_fx_values_active(v);
}

static inline bool bp_win_fx_bytes_spatial_animated(const uint8_t *params, size_t len) {
    if (!params || len < 64u) return false;
    float v[16];
    memcpy(v, params, 64u);
    if (isfinite(v[15]) && floorf(v[15] / 65536.0f) >= 1.0f) return true;
    int mode = isfinite(v[0]) ? (int)floorf(v[0] + 0.5f) : 0;
    if (mode == 9 || (mode >= 21 && mode <= 30)) return true;
    if (len >= 256u) {
        float ext[64];
        memcpy(ext, params, 256u);
        if (isfinite(ext[35]) && ext[35] >= 0.5f) {
            return (isfinite(ext[17]) && ext[17] > 0.0001f) || (isfinite(ext[19]) && ext[19] > 0.5f)
                || (isfinite(ext[26]) && ext[26] > 0.0001f) || (isfinite(ext[28]) && ext[28] > 0.0001f)
                || bp_win_fx_v2_motion(ext);
        }
    }
    return false;
}

static inline bool bp_win_fx_bytes_animated(const uint8_t *params, size_t len) {
    if (!params || len < 64u) return false;
    if (bp_win_fx_bytes_spatial_animated(params, len)) return true;
    float v[16];
    memcpy(v, params, 64u);
    if (isfinite(v[7]) && v[7] > 0.0001f) return true;
    float has_v2 = 0.0f;
    if (len >= 256u) { float ext[64]; memcpy(ext, params, 256u); has_v2 = ext[35]; }
    if (!(len >= 256u && isfinite(has_v2) && has_v2 >= 0.5f) &&
        isfinite(v[15]) && floorf(v[15] / 256.0f) >= 1.0f) return true;
    return false;
}

#ifdef _WIN32
static inline bool bp_win_daemon_fx_animated(const BpWinDaemon *daemon) {
    if (!daemon || daemon->display_count <= 0) return false;
    int n = daemon->display_count < BP_WIN_MAX_MONITORS ? daemon->display_count : BP_WIN_MAX_MONITORS;
    bool any_active = false;
    for (int i = 0; i < n; i++) {
        if (bp_win_fx_is_active(daemon->displays[i].fx)) any_active = true;
        if (bp_win_fx_has_grain(daemon->displays[i].fx)) return true;
    }
    return any_active && bp_win_fx_bytes_animated(daemon->fx_params, daemon->fx_params_len);
}

#endif
#endif
