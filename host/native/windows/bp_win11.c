// Native Windows 11 desktop wallpaper host for Bloodpaper.
// Supports both:
//   - Windows 11 24H2+ raised desktop (Progman + WS_EX_NOREDIRECTIONBITMAP + WS_EX_LAYERED behind SHELLDLL_DefView)
//   - Pre-24H2 sibling WorkerW embedding fallback
//   - Explorer restart recovery via TaskbarCreated
//   - Media Foundation MFPlay video playback with seamless looping
//   - Direct3D 11 flip-discard presenter for RGBA image/scene frames
// Zero external DLL dependencies (links only inbox Windows SDK libraries).

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif

#include <windows.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <shobjidl.h>
#include <objbase.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <d3dcompiler.h>
#include <mfplay.h>
#include <mfapi.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "bp_host.h"

#ifndef WS_EX_NOREDIRECTIONBITMAP
#define WS_EX_NOREDIRECTIONBITMAP 0x00200000L
#endif
#ifndef DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
#define DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 ((DPI_AWARENESS_CONTEXT)-4)
#endif

#define BP_MAX_MONITORS 16
#define BP_TIMER_POLICY 101u
#define BP_TIMER_EXIT   102u

static UINT g_msg_taskbar_created = 0;

typedef struct BpWinMonitorList {
    BpMonitorInfo items[BP_MAX_MONITORS];
    int32_t       count;
} BpWinMonitorList;

static void bp_win_enable_dpi(void) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
}

static wchar_t *bp_utf8_to_wide(const char *src) {
    if (!src) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, 0, src, -1, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *out = (wchar_t *)calloc((size_t)need, sizeof(wchar_t));
    if (!out) return NULL;
    MultiByteToWideChar(CP_UTF8, 0, src, -1, out, need);
    return out;
}

static BOOL CALLBACK bp_enum_mon_proc(HMONITOR hmon, HDC hdc, LPRECT rect, LPARAM lparam) {
    (void)hdc;
    (void)rect;
    BpWinMonitorList *list = (BpWinMonitorList *)lparam;
    if (list->count >= BP_MAX_MONITORS) return FALSE;

    MONITORINFOEXW mi;
    ZeroMemory(&mi, sizeof(mi));
    mi.cbSize = sizeof(mi);
    if (!GetMonitorInfoW(hmon, (MONITORINFO *)&mi)) return TRUE;

    UINT dpi_x = 96, dpi_y = 96;
    if (FAILED(GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &dpi_x, &dpi_y))) {
        dpi_x = 96;
    }

    BpMonitorInfo *dst = &list->items[list->count];
    dst->index = list->count;
    dst->x = (int32_t)mi.rcMonitor.left;
    dst->y = (int32_t)mi.rcMonitor.top;
    dst->width = (int32_t)(mi.rcMonitor.right - mi.rcMonitor.left);
    dst->height = (int32_t)(mi.rcMonitor.bottom - mi.rcMonitor.top);
    dst->scale_milli = (int32_t)((dpi_x * 1000u) / 96u);
    dst->is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) ? 1 : 0;
    WideCharToMultiByte(CP_UTF8, 0, mi.szDevice, -1, dst->name, (int)sizeof(dst->name), NULL, NULL);
    list->count++;
    return TRUE;
}

static void bp_collect_monitors(BpWinMonitorList *out) {
    ZeroMemory(out, sizeof(*out));
    EnumDisplayMonitors(NULL, NULL, bp_enum_mon_proc, (LPARAM)out);
}

// -----------------------------------------------------------------------------
// Dual-mode Windows 11 desktop layer attachment (24H2+ & pre-24H2 fallback)
// -----------------------------------------------------------------------------

typedef struct BpWorkerSearch {
    HWND shell_def_view;
    HWND worker_w;
    bool found_def_view_parent;
} BpWorkerSearch;

static BOOL CALLBACK bp_find_legacy_worker_cb(HWND hwnd, LPARAM lparam) {
    BpWorkerSearch *ctx = (BpWorkerSearch *)lparam;
    HWND def_view = FindWindowExW(hwnd, NULL, L"SHELLDLL_DefView", NULL);
    if (def_view != NULL) {
        ctx->shell_def_view = def_view;
        ctx->worker_w = FindWindowExW(NULL, hwnd, L"WorkerW", NULL);
        ctx->found_def_view_parent = true;
        return FALSE;
    }
    return TRUE;
}

static bool bp_win_is_raised_desktop(HWND progman, HWND *out_shell_view, HWND *out_bg_worker) {
    HWND shell_view = FindWindowExW(progman, NULL, L"SHELLDLL_DefView", NULL);
    LONG_PTR ex = GetWindowLongPtrW(progman, GWL_EXSTYLE);
    if (shell_view != NULL && (ex & WS_EX_NOREDIRECTIONBITMAP) != 0) {
        *out_shell_view = shell_view;
        HWND child_worker = FindWindowExW(progman, NULL, L"WorkerW", NULL);
        *out_bg_worker = child_worker;
        return true;
    }
    return false;
}

static bool bp_win_attach_desktop(HWND hwnd, int32_t x, int32_t y, int32_t w, int32_t h) {
    HWND progman = FindWindowW(L"Progman", NULL);
    if (!progman) return false;

    DWORD_PTR res = 0;
    SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &res);

    int32_t vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    int32_t vy = GetSystemMetrics(SM_YVIRTUALSCREEN);

    HWND shell_view = NULL;
    HWND bg_worker = NULL;
    if (bp_win_is_raised_desktop(progman, &shell_view, &bg_worker)) {
        // Windows 11 24H2+ raised desktop composition hierarchy:
        //   Progman -> SHELLDLL_DefView (icons) -> our layered window -> child WorkerW
        LONG_PTR ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        ex |= WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        LONG_PTR st = GetWindowLongPtrW(hwnd, GWL_STYLE);
        st = (st & ~(WS_POPUP | WS_OVERLAPPEDWINDOW)) | WS_CHILD | WS_VISIBLE;
        SetWindowLongPtrW(hwnd, GWL_STYLE, st);

        SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        SetParent(hwnd, progman);
        SetWindowPos(hwnd, shell_view, x - vx, y - vy, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        if (bg_worker) {
            SetWindowPos(bg_worker, hwnd, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
        return true;
    }

    // Pre-24H2 legacy sibling WorkerW fallback.
    BpWorkerSearch search;
    ZeroMemory(&search, sizeof(search));
    EnumWindows(bp_find_legacy_worker_cb, (LPARAM)&search);
    HWND parent = search.worker_w ? search.worker_w : progman;
    SetParent(hwnd, parent);
    SetWindowPos(hwnd, NULL, x - vx, y - vy, w, h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
    return true;
}

static bool bp_win_is_fullscreen(void) {
    QUERY_USER_NOTIFICATION_STATE qns = QUNS_ACCEPTS_NOTIFICATIONS;
    if (SUCCEEDED(SHQueryUserNotificationState(&qns))) {
        if (qns == QUNS_RUNNING_D3D_FULL_SCREEN || qns == QUNS_PRESENTATION_MODE) {
            return true;
        }
    }
    HWND fg = GetForegroundWindow();
    if (!fg || fg == GetDesktopWindow() || fg == GetShellWindow()) return false;
    wchar_t class_name[64];
    if (GetClassNameW(fg, class_name, (DWORD)(sizeof(class_name) / sizeof(class_name[0]))) > 0) {
        if (wcscmp(class_name, L"WorkerW") == 0 ||
            wcscmp(class_name, L"Progman") == 0 ||
            wcscmp(class_name, L"SHELLDLL_DefView") == 0) {
            return false;
        }
    }
    RECT rc;
    if (!GetWindowRect(fg, &rc)) return false;
    HMONITOR hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
    MONITORINFO mi;
    mi.cbSize = sizeof(mi);
    if (!GetMonitorInfoW(hmon, &mi)) return false;
    return rc.left <= mi.rcMonitor.left && rc.top <= mi.rcMonitor.top &&
           rc.right >= mi.rcMonitor.right && rc.bottom >= mi.rcMonitor.bottom;
}

static bool bp_win_on_battery(void) {
    SYSTEM_POWER_STATUS sps;
    if (!GetSystemPowerStatus(&sps)) return false;
    return (sps.ACLineStatus == 0) || (sps.SystemStatusFlag == 1);
}

// -----------------------------------------------------------------------------
// Query APIs
// -----------------------------------------------------------------------------

int32_t bp_host_platform_os(void) {
    return BP_OS_WINDOWS;
}

int32_t bp_host_monitor_count(void) {
    bp_win_enable_dpi();
    BpWinMonitorList list;
    bp_collect_monitors(&list);
    return list.count;
}

int32_t bp_host_monitor_info(int32_t index, BpMonitorInfo *out) {
    if (!out || index < 0) return -1;
    bp_win_enable_dpi();
    BpWinMonitorList list;
    bp_collect_monitors(&list);
    if (index >= list.count) return -1;
    *out = list.items[index];
    return 0;
}

int32_t bp_host_is_fullscreen_active(void) {
    return bp_win_is_fullscreen() ? 1 : 0;
}

int32_t bp_host_is_on_battery(void) {
    return bp_win_on_battery() ? 1 : 0;
}

int32_t bp_host_current_exe_path(uint8_t *out_buf, size_t out_cap) {
    if (!out_buf || out_cap == 0) return -1;
    wchar_t wide[MAX_PATH * 4];
    DWORD n = GetModuleFileNameW(NULL, wide, (DWORD)(sizeof(wide) / sizeof(wide[0])));
    if (n == 0) return -1;
    int bytes = WideCharToMultiByte(CP_UTF8, 0, wide, (int)n, (char *)out_buf, (int)out_cap - 1, NULL, NULL);
    if (bytes <= 0) return -1;
    out_buf[bytes] = '\0';
    return (int32_t)bytes;
}

int32_t bp_host_render_shader_png(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        width,
    int32_t        height,
    float          time_sec,
    const char    *out_png_path
) {
    // Metal MSL is macOS-only; Windows uses Blood's pure-Blood CPU renderer (`--cpu`) or D3D11 live host.
    (void)msl_src; (void)msl_len; (void)params; (void)params_len;
    (void)width; (void)height; (void)time_sec; (void)out_png_path;
    return -100;
}

int32_t bp_host_save_rgba_png(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height, const char *out_png_path) {
    (void)rgba; (void)rgba_len; (void)width; (void)height; (void)out_png_path;
    return -100;
}

// -----------------------------------------------------------------------------
// Process lifecycle
// -----------------------------------------------------------------------------

static size_t bp_win_quoted_arg_size(const char *arg, size_t len) {
    size_t out = 2u;
    size_t backslashes = 0u;
    for (size_t i = 0; i < len; i++) {
        if (arg[i] == '\\') {
            backslashes += 1u;
        } else {
            if (arg[i] == '"') out += backslashes * 2u + 2u;
            else out += backslashes + 1u;
            backslashes = 0u;
        }
    }
    out += backslashes * 2u;
    return out;
}

static void bp_win_append_quoted_arg(char *dst, size_t cap, size_t *off, const char *arg, size_t len) {
    size_t at = *off;
    dst[at++] = '"';
    size_t backslashes = 0u;
    for (size_t i = 0; i < len; i++) {
        if (arg[i] == '\\') {
            backslashes += 1u;
        } else {
            if (arg[i] == '"') {
                for (size_t k = 0; k < backslashes * 2u + 1u; k++) dst[at++] = '\\';
                dst[at++] = '"';
            } else {
                for (size_t k = 0; k < backslashes; k++) dst[at++] = '\\';
                dst[at++] = arg[i];
            }
            backslashes = 0u;
        }
    }
    for (size_t k = 0; k < backslashes * 2u; k++) dst[at++] = '\\';
    dst[at++] = '"';
    dst[at] = '\0';
    *off = at;
    (void)cap;
}

int32_t bp_host_spawn_detached(const char *exe_path, const char *args_nul_sep, size_t args_len, int64_t *out_pid) {
    if (!exe_path || !out_pid) return -1;
    *out_pid = 0;

    size_t exe_len = strlen(exe_path);
    size_t cmd_cap = bp_win_quoted_arg_size(exe_path, exe_len) + 1u;
    size_t pos = 0;
    while (args_nul_sep && pos < args_len) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        size_t quoted = bp_win_quoted_arg_size(args_nul_sep + pos, len);
        if (quoted > SIZE_MAX - cmd_cap - 1u) return -2;
        cmd_cap += 1u + quoted;
        pos += len + 1u;
    }
    char *cmd_utf8 = (char *)calloc(cmd_cap, 1);
    if (!cmd_utf8) return -2;

    size_t off = 0;
    bp_win_append_quoted_arg(cmd_utf8, cmd_cap, &off, exe_path, exe_len);
    pos = 0;
    while (args_nul_sep && pos < args_len) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        cmd_utf8[off++] = ' ';
        bp_win_append_quoted_arg(cmd_utf8, cmd_cap, &off, args_nul_sep + pos, len);
        pos += len + 1u;
    }

    wchar_t *cmd_wide = bp_utf8_to_wide(cmd_utf8);
    free(cmd_utf8);
    if (!cmd_wide) return -2;

    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    ZeroMemory(&pi, sizeof(pi));
    si.cb = sizeof(si);

    BOOL ok = CreateProcessW(
        NULL, cmd_wide, NULL, NULL, FALSE,
        DETACHED_PROCESS | CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
        NULL, NULL, &si, &pi
    );
    free(cmd_wide);
    if (!ok) return -(int32_t)GetLastError();

    *out_pid = (int64_t)pi.dwProcessId;
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return 0;
}

int32_t bp_host_terminate_pid(int64_t pid) {
    if (pid <= 0 || pid > 0xffffffffLL || (DWORD)pid == GetCurrentProcessId()) return -(int32_t)ERROR_BAD_ARGUMENTS;
    HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, FALSE, (DWORD)pid);
    if (!h) {
        DWORD err = GetLastError();
        if (err == ERROR_INVALID_PARAMETER) return 0;
        return -(int32_t)err;
    }

    wchar_t current_path[MAX_PATH * 4];
    DWORD current_len = (DWORD)(sizeof(current_path) / sizeof(current_path[0]));
    if (!QueryFullProcessImageNameW(GetCurrentProcess(), 0, current_path, &current_len)) {
        DWORD err = GetLastError();
        CloseHandle(h);
        return -(int32_t)err;
    }

    wchar_t target_path[MAX_PATH * 4];
    DWORD target_len = (DWORD)(sizeof(target_path) / sizeof(target_path[0]));
    if (!QueryFullProcessImageNameW(h, 0, target_path, &target_len)) {
        DWORD err = GetLastError();
        CloseHandle(h);
        return -(int32_t)err;
    }
    if (CompareStringOrdinal(current_path, (int)current_len, target_path, (int)target_len, TRUE) != CSTR_EQUAL) {
        CloseHandle(h);
        return -(int32_t)ERROR_ACCESS_DENIED;
    }

    BOOL ok = TerminateProcess(h, 0);
    DWORD err = ok ? ERROR_SUCCESS : GetLastError();
    if (!ok && WaitForSingleObject(h, 0) == WAIT_OBJECT_0) {
        CloseHandle(h);
        return 0;
    }
    CloseHandle(h);
    return ok ? 0 : -(int32_t)err;
}

// -----------------------------------------------------------------------------
// Shared wallpaper window context
// -----------------------------------------------------------------------------

typedef struct BpWinContext {
    HWND            hwnd;
    int32_t         mon_x;
    int32_t         mon_y;
    int32_t         mon_w;
    int32_t         mon_h;
    bool            pause_fs;
    bool            pause_bat;
    bool            paused;
    IMFPMediaPlayer *player;
} BpWinContext;

static LRESULT CALLBACK bp_wallpaper_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinContext *ctx = (BpWinContext *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (g_msg_taskbar_created != 0 && msg == g_msg_taskbar_created && ctx) {
        bp_win_attach_desktop(hwnd, ctx->mon_x, ctx->mon_y, ctx->mon_w, ctx->mon_h);
        return 0;
    }
    switch (msg) {
    case WM_TIMER:
        if (wp == BP_TIMER_EXIT) {
            PostQuitMessage(0);
            return 0;
        }
        if (wp == BP_TIMER_POLICY && ctx && ctx->player) {
            bool should_pause = (ctx->pause_fs && bp_win_is_fullscreen()) ||
                                (ctx->pause_bat && bp_win_on_battery());
            if (should_pause && !ctx->paused) {
                IMFPMediaPlayer_Pause(ctx->player);
                ctx->paused = true;
            } else if (!should_pause && ctx->paused) {
                IMFPMediaPlayer_Play(ctx->player);
                ctx->paused = false;
            }
            return 0;
        }
        break;
    case WM_SIZE:
        if (ctx && ctx->player) {
            IMFPMediaPlayer_UpdateVideo(ctx->player);
        }
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    default:
        break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

static HWND bp_create_win_wallpaper_hwnd(BpWinContext *ctx, const wchar_t *cls_name) {
    g_msg_taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    WNDCLASSEXW wc;
    ZeroMemory(&wc, sizeof(wc));
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = bp_wallpaper_wnd_proc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = cls_name;
    wc.hbrBackground = (HBRUSH)GetStockObject(BLACK_BRUSH);
    RegisterClassExW(&wc);

    HWND hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        cls_name, L"Bloodpaper",
        WS_CHILD | WS_VISIBLE,
        0, 0, ctx->mon_w, ctx->mon_h,
        GetDesktopWindow(), NULL, wc.hInstance, NULL
    );
    if (!hwnd) return NULL;
    ctx->hwnd = hwnd;
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)ctx);
    bp_win_attach_desktop(hwnd, ctx->mon_x, ctx->mon_y, ctx->mon_w, ctx->mon_h);
    return hwnd;
}

// -----------------------------------------------------------------------------
// MFPlay COM callback (seamless video loop)
// -----------------------------------------------------------------------------

typedef struct BpMediaCallback {
    IMFPMediaPlayerCallback iface;
    LONG                    ref_count;
    IMFPMediaPlayer        *player;
} BpMediaCallback;

static HRESULT STDMETHODCALLTYPE bp_cb_query(IMFPMediaPlayerCallback *self, REFIID riid, void **ppv) {
    if (!ppv) return E_POINTER;
    if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMFPMediaPlayerCallback)) {
        *ppv = self;
        self->lpVtbl->AddRef(self);
        return S_OK;
    }
    *ppv = NULL;
    return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE bp_cb_addref(IMFPMediaPlayerCallback *self) {
    BpMediaCallback *cb = (BpMediaCallback *)self;
    return (ULONG)InterlockedIncrement(&cb->ref_count);
}

static ULONG STDMETHODCALLTYPE bp_cb_release(IMFPMediaPlayerCallback *self) {
    BpMediaCallback *cb = (BpMediaCallback *)self;
    LONG n = InterlockedDecrement(&cb->ref_count);
    if (n == 0) free(cb);
    return (ULONG)n;
}

static void STDMETHODCALLTYPE bp_cb_event(IMFPMediaPlayerCallback *self, MFP_EVENT_HEADER *hdr) {
    BpMediaCallback *cb = (BpMediaCallback *)self;
    if (!hdr || !cb->player) return;
    if (hdr->eEventType == MFP_EVENT_TYPE_MEDIAITEM_SET) {
        IMFPMediaPlayer_Play(cb->player);
    } else if (hdr->eEventType == MFP_EVENT_TYPE_PLAYBACK_ENDED) {
        PROPVARIANT pos;
        PropVariantInit(&pos);
        pos.vt = VT_I8;
        pos.hVal.QuadPart = 0;
        IMFPMediaPlayer_SetPosition(cb->player, &MFP_POSITIONTYPE_100NS, &pos);
        IMFPMediaPlayer_Play(cb->player);
    }
}

static IMFPMediaPlayerCallbackVtbl g_bp_cb_vtbl = {
    bp_cb_query,
    bp_cb_addref,
    bp_cb_release,
    bp_cb_event,
};

int32_t bp_host_run_video(
    const char *path,
    int32_t     monitor_idx,
    int32_t     scale_mode,
    int32_t     volume,
    int32_t     muted,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
) {
    if (!path || path[0] == '\0') return -1;
    bp_win_enable_dpi();
    BpWinMonitorList mons;
    bp_collect_monitors(&mons);
    if (mons.count <= 0) return -2;

    int32_t idx = (monitor_idx >= 0 && monitor_idx < mons.count) ? monitor_idx : 0;
    BpWinContext ctx;
    ZeroMemory(&ctx, sizeof(ctx));
    ctx.mon_x = mons.items[idx].x;
    ctx.mon_y = mons.items[idx].y;
    ctx.mon_w = mons.items[idx].width;
    ctx.mon_h = mons.items[idx].height;
    ctx.pause_fs = (pause_fs != 0);
    ctx.pause_bat = (pause_bat != 0);

    HWND hwnd = bp_create_win_wallpaper_hwnd(&ctx, L"BloodpaperVideoHost");
    if (!hwnd) return -3;

    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    MFStartup(MF_VERSION, MFSTARTUP_FULL);

    BpMediaCallback *cb = (BpMediaCallback *)calloc(1, sizeof(BpMediaCallback));
    cb->iface.lpVtbl = &g_bp_cb_vtbl;
    cb->ref_count = 1;

    wchar_t *wide_path = bp_utf8_to_wide(path);
    IMFPMediaPlayer *player = NULL;
    HRESULT hr = MFPCreateMediaPlayer(wide_path, FALSE, 0, &cb->iface, hwnd, &player);
    free(wide_path);
    if (FAILED(hr) || !player) {
        cb->iface.lpVtbl->Release(&cb->iface);
        MFShutdown();
        CoUninitialize();
        return -4;
    }
    cb->player = player;
    ctx.player = player;

    DWORD ar = MFVideoARMode_PreservePicture;
    if (scale_mode == BP_SCALE_STRETCH) ar = MFVideoARMode_None;
    IMFPMediaPlayer_SetAspectRatioMode(player, ar);
    IMFPMediaPlayer_SetMute(player, muted ? TRUE : FALSE);
    float vol = (float)volume / 100.0f;
    if (vol < 0.0f) vol = 0.0f;
    if (vol > 1.0f) vol = 1.0f;
    IMFPMediaPlayer_SetVolume(player, vol);

    if (ctx.pause_fs || ctx.pause_bat) SetTimer(hwnd, BP_TIMER_POLICY, 1000, NULL);
    if (duration_sec > 0) SetTimer(hwnd, BP_TIMER_EXIT, (UINT)(duration_sec * 1000), NULL);

    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    IMFPMediaPlayer_Shutdown(player);
    IMFPMediaPlayer_Release(player);
    cb->iface.lpVtbl->Release(&cb->iface);
    MFShutdown();
    CoUninitialize();
    return 0;
}

// -----------------------------------------------------------------------------
// Direct3D 11 RGBA image / scene presenter
// -----------------------------------------------------------------------------

static const char *BP_QUAD_HLSL =
    "Texture2D tex0 : register(t0);\n"
    "SamplerState smp0 : register(s0);\n"
    "struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };\n"
    "VSOut vs_main(uint id : SV_VertexID) {\n"
    "    float2 uv = float2((id << 1) & 2, id & 2);\n"
    "    VSOut o;\n"
    "    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);\n"
    "    o.uv = uv;\n"
    "    return o;\n"
    "}\n"
    "float4 ps_main(VSOut i) : SV_TARGET { return tex0.Sample(smp0, i.uv); }\n";

int32_t bp_host_run_rgba_image(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    int32_t        monitor_idx,
    int32_t        scale_mode,
    int32_t        duration_sec
) {
    (void)scale_mode;
    if (!rgba || width <= 0 || height <= 0 || rgba_len < (size_t)width * (size_t)height * 4u) return -1;
    bp_win_enable_dpi();
    BpWinMonitorList mons;
    bp_collect_monitors(&mons);
    if (mons.count <= 0) return -2;

    int32_t idx = (monitor_idx >= 0 && monitor_idx < mons.count) ? monitor_idx : 0;
    BpWinContext ctx;
    ZeroMemory(&ctx, sizeof(ctx));
    ctx.mon_x = mons.items[idx].x;
    ctx.mon_y = mons.items[idx].y;
    ctx.mon_w = mons.items[idx].width;
    ctx.mon_h = mons.items[idx].height;

    HWND hwnd = bp_create_win_wallpaper_hwnd(&ctx, L"BloodpaperD3D11Host");
    if (!hwnd) return -3;

    int32_t rc = 0;
    DXGI_SWAP_CHAIN_DESC sd;
    ZeroMemory(&sd, sizeof(sd));
    sd.BufferCount = 2;
    sd.BufferDesc.Width = (UINT)ctx.mon_w;
    sd.BufferDesc.Height = (UINT)ctx.mon_h;
    sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.OutputWindow = hwnd;
    sd.SampleDesc.Count = 1;
    sd.Windowed = TRUE;
    sd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;

    ID3D11Device *dev = NULL;
    ID3D11DeviceContext *dctx = NULL;
    IDXGISwapChain *sc = NULL;
    ID3D11Texture2D *back = NULL;
    ID3D11RenderTargetView *rtv = NULL;
    ID3D11Texture2D *tex = NULL;
    ID3D11ShaderResourceView *srv = NULL;
    ID3D11SamplerState *smp = NULL;
    ID3DBlob *vsb = NULL, *psb = NULL;
    ID3D11VertexShader *vs = NULL;
    ID3D11PixelShader *ps = NULL;
    D3D_FEATURE_LEVEL fl;
    HRESULT hr = D3D11CreateDeviceAndSwapChain(
        NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0,
        D3D11_SDK_VERSION, &sd, &sc, &dev, &fl, &dctx
    );
    if (FAILED(hr)) { rc = -4; goto cleanup; }

    hr = IDXGISwapChain_GetBuffer(sc, 0, &IID_ID3D11Texture2D, (void **)&back);
    if (FAILED(hr)) { rc = -5; goto cleanup; }
    hr = ID3D11Device_CreateRenderTargetView(dev, (ID3D11Resource *)back, NULL, &rtv);
    ID3D11Texture2D_Release(back);
    back = NULL;
    if (FAILED(hr)) { rc = -6; goto cleanup; }

    D3D11_TEXTURE2D_DESC td;
    ZeroMemory(&td, sizeof(td));
    td.Width = (UINT)width;
    td.Height = (UINT)height;
    td.MipLevels = 1;
    td.ArraySize = 1;
    td.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    td.SampleDesc.Count = 1;
    td.Usage = D3D11_USAGE_IMMUTABLE;
    td.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    D3D11_SUBRESOURCE_DATA init_data = { rgba, (UINT)(width * 4), 0 };
    hr = ID3D11Device_CreateTexture2D(dev, &td, &init_data, &tex);
    if (FAILED(hr)) { rc = -7; goto cleanup; }

    hr = ID3D11Device_CreateShaderResourceView(dev, (ID3D11Resource *)tex, NULL, &srv);
    if (FAILED(hr)) { rc = -8; goto cleanup; }

    D3D11_SAMPLER_DESC smpd;
    ZeroMemory(&smpd, sizeof(smpd));
    smpd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    smpd.AddressU = D3D11_TEXTURE_ADDRESS_CLAMP;
    smpd.AddressV = D3D11_TEXTURE_ADDRESS_CLAMP;
    smpd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    hr = ID3D11Device_CreateSamplerState(dev, &smpd, &smp);
    if (FAILED(hr)) { rc = -9; goto cleanup; }

    hr = D3DCompile(BP_QUAD_HLSL, strlen(BP_QUAD_HLSL), NULL, NULL, NULL, "vs_main", "vs_5_0", 0, 0, &vsb, NULL);
    if (FAILED(hr)) { rc = -10; goto cleanup; }
    hr = D3DCompile(BP_QUAD_HLSL, strlen(BP_QUAD_HLSL), NULL, NULL, NULL, "ps_main", "ps_5_0", 0, 0, &psb, NULL);
    if (FAILED(hr)) { rc = -11; goto cleanup; }

    hr = ID3D11Device_CreateVertexShader(dev, ID3D10Blob_GetBufferPointer(vsb), ID3D10Blob_GetBufferSize(vsb), NULL, &vs);
    if (FAILED(hr)) { rc = -12; goto cleanup; }
    hr = ID3D11Device_CreatePixelShader(dev, ID3D10Blob_GetBufferPointer(psb), ID3D10Blob_GetBufferSize(psb), NULL, &ps);
    if (FAILED(hr)) { rc = -13; goto cleanup; }

    D3D11_VIEWPORT vp = { 0.0f, 0.0f, (float)ctx.mon_w, (float)ctx.mon_h, 0.0f, 1.0f };
    ID3D11DeviceContext_RSSetViewports(dctx, 1, &vp);
    ID3D11DeviceContext_OMSetRenderTargets(dctx, 1, &rtv, NULL);
    ID3D11DeviceContext_IASetPrimitiveTopology(dctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(dctx, vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(dctx, ps, NULL, 0);
    ID3D11DeviceContext_PSSetShaderResources(dctx, 0, 1, &srv);
    ID3D11DeviceContext_PSSetSamplers(dctx, 0, 1, &smp);
    ID3D11DeviceContext_Draw(dctx, 3, 0);
    hr = IDXGISwapChain_Present(sc, 1, 0);
    if (FAILED(hr)) { rc = -14; goto cleanup; }

    if (duration_sec > 0) SetTimer(hwnd, BP_TIMER_EXIT, (UINT)(duration_sec * 1000), NULL);
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

cleanup:
    if (dctx) ID3D11DeviceContext_ClearState(dctx);
    if (vs) ID3D11VertexShader_Release(vs);
    if (ps) ID3D11PixelShader_Release(ps);
    if (vsb) ID3D10Blob_Release(vsb);
    if (psb) ID3D10Blob_Release(psb);
    if (smp) ID3D11SamplerState_Release(smp);
    if (srv) ID3D11ShaderResourceView_Release(srv);
    if (tex) ID3D11Texture2D_Release(tex);
    if (rtv) ID3D11RenderTargetView_Release(rtv);
    if (sc) IDXGISwapChain_Release(sc);
    if (dctx) ID3D11DeviceContext_Release(dctx);
    if (dev) ID3D11Device_Release(dev);
    DestroyWindow(hwnd);
    return rc;
}

int32_t bp_host_run_shader_msl(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        monitor_idx,
    int32_t        fps_limit,
    int32_t        pause_fs,
    int32_t        pause_bat,
    int32_t        duration_sec
) {
    // Live MSL compilation requires Metal (macOS). Windows shader playback falls back to Blood CPU frames + D3D11.
    (void)msl_src; (void)msl_len; (void)params; (void)params_len;
    (void)monitor_idx; (void)fps_limit; (void)pause_fs; (void)pause_bat; (void)duration_sec;
    return -100;
}

int32_t bp_host_run_web(
    const char *url_or_path,
    const char *props_json,
    int32_t     monitor_idx,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
) {
    // WebView2 requires WebView2Loader.dll at runtime; keep link surface zero-external-DLL.
    (void)url_or_path; (void)props_json; (void)monitor_idx;
    (void)pause_fs; (void)pause_bat; (void)duration_sec;
    return -101;
}
