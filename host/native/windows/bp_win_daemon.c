#include "bp_win_private.h"
#include "bp_win_util.h"
#include <dwmapi.h>
#include <powrprof.h>
static const GUID BP_GUID_POWER_SAVING = { 0xe00958c0, 0xc213, 0x4ace, { 0xbf, 0xec, 0xfe, 0xcc, 0xed, 0x2e, 0xee, 0xa5 } };
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
const char *bp_win_mode_name(int32_t mode) {
    switch (mode) {
    case BP_MODE_SHADER: return "shader";
    case BP_MODE_VIDEO: return "video";
    case BP_MODE_IMAGE: return "image";
    case BP_MODE_WEB: return "web";
    case BP_MODE_SCENE: return "scene";
    default: return "idle";
    }
}
static bool bp_ends_with(const char *s, size_t len, const char *suf) {
    size_t slen = strlen(suf);
    return len >= slen && strcmp(s + len - slen, suf) == 0;
}
static BpErr bp_attach_content(BpWinDisplay *d, const BpWinDaemon *cfg, int32_t mode,
    int display_idx, const uint8_t *pixels, int32_t width, int32_t height) {
    if (cfg->fx_len && (mode != BP_MODE_IMAGE || bp_win_fx_bytes_active(cfg->fx_params, cfg->fx_params_len))) {
        BpErr err = bp_win_fx_attach(d, cfg->fx_source, cfg->fx_len, cfg->fx_params, cfg->fx_params_len);
        if (err != BP_OK) return err;
    }
    const char *target = cfg->active_target;
    switch (mode) {
    case BP_MODE_IDLE: return BP_OK;
    case BP_MODE_SHADER:
        return bp_win_shader_attach(d, cfg->shader_source, cfg->shader_len, cfg->params, cfg->params_len, &d->shader);
    case BP_MODE_VIDEO:
        return bp_win_media_attach(d, target, cfg->scale_mode, cfg->volume, cfg->muted || display_idx > 0, &d->media);
    case BP_MODE_SCENE: return bp_win_scene_attach(d, target, &d->scene);
    case BP_MODE_WEB:
        return bp_win_web_attach(d, target, cfg->params_len ? (const char *)cfg->params : "{}", &d->web);
    case BP_MODE_IMAGE:
        return bp_win_image_attach(d, pixels, (size_t)width * (size_t)height * 4u, width, height, cfg->scale_mode);
    default: return BP_ERR_UNSUPPORTED;
    }
}

static BpErr bp_target_mode(const BpWinDaemon *daemon, int32_t *out) {
    const char *target = daemon->active_target;
    char lower[BP_WIN_MAX_PATH];
    bp_win_copy_cstr(lower, sizeof(lower), target);
    size_t target_len = strlen(lower);
    for (size_t i = 0; i < target_len; i++) lower[i] = (char)tolower((unsigned char)lower[i]);
    int32_t mode;
    if (!target_len) mode = BP_MODE_IDLE;
    else if (daemon->shader_len > 0) mode = BP_MODE_SHADER;
    else if (!strncmp(lower, "https://", 8) || !strncmp(lower, "http://", 7) ||
             bp_ends_with(lower, target_len, ".html") || bp_ends_with(lower, target_len, ".htm")) mode = BP_MODE_WEB;
    else if (bp_ends_with(lower, target_len, ".mp4") || bp_ends_with(lower, target_len, ".mov") ||
             bp_ends_with(lower, target_len, ".mkv") || bp_ends_with(lower, target_len, ".webm")) mode = BP_MODE_VIDEO;
    else if (bp_ends_with(lower, target_len, ".bp-scene.json")) mode = BP_MODE_SCENE;
    else if (bp_ends_with(lower, target_len, ".png") || bp_ends_with(lower, target_len, ".jpg") ||
             bp_ends_with(lower, target_len, ".jpeg") || bp_ends_with(lower, target_len, ".bmp") ||
             bp_ends_with(lower, target_len, ".webp")) mode = BP_MODE_IMAGE;
    else return BP_ERR_UNSUPPORTED;
    *out = mode;
    return BP_OK;
}

static BpErr bp_stage_display(BpWinDisplay *d, const BpMonitorInfo *m, const BpWinDisplay *old,
    const BpWinDaemon *cfg, int32_t mode, int index, float time, const uint8_t *pixels, int width, int height,
    HWND parent, HWND after, bool raised) {
    bool fx = cfg->fx_len && bp_win_fx_bytes_active(cfg->fx_params, cfg->fx_params_len);
    bool still = mode == BP_MODE_IMAGE && !(fx && bp_win_fx_bytes_animated(cfg->fx_params, cfg->fx_params_len));
    if (still && !fx && !old)
        return bp_win_static_create_target(d, m, cfg->scale_mode, pixels, width, height, NULL, parent, after, raised);

    float scale = cfg->auto_scale ? (mode == BP_MODE_SHADER && m->width >= 2560 ? 0.75f : 1.0f) : cfg->render_scale;
    BpErr err = bp_win_display_create_target(d, m, still ? 1.0f : scale, cfg->scale_mode,
        mode == BP_MODE_VIDEO, parent, after, raised);
    if (err != BP_OK) return err;
    err = bp_attach_content(d, cfg, mode, index, pixels, width, height);
    if (err != BP_OK || mode == BP_MODE_WEB || mode == BP_MODE_IDLE) return err;
    if (mode == BP_MODE_VIDEO) return bp_win_media_prime(d->media);
    if (old) err = bp_win_transition_capture(d, old, cfg->transition.kind);
    if (err != BP_OK) return err;
    err = mode == BP_MODE_SCENE ? bp_win_scene_draw(d->scene, time) : bp_win_shader_draw(d->shader, time);
    if (err != BP_OK) return err;
    if (still) {
        // Read back before applying the transition overlay or flipping the back buffer.
        BpWinDisplay *final = calloc(1, sizeof(*final));
        if (!final) return BP_ERR_INTERNAL;
        d->after_transition = final;
        err = bp_win_static_create_target(final, m, cfg->scale_mode, NULL, 0, 0, d, parent, after, raised);
        if (err != BP_OK) return err;
        if (!d->transition_snapshot) {
            d->after_transition = NULL;
            bp_win_display_destroy(d);
            *d = *final;
            ZeroMemory(final, sizeof(*final));
            if (!bp_win_display_set_userdata(d)) {
                fprintf(stderr, "rastra: static stage userdata failed: %lu\n", GetLastError());
                bp_win_display_destroy(d);
                free(final);
                return BP_ERR_IO;
            }
            free(final);
            return BP_OK;
        }
    }
    err = bp_win_display_present(d);
    if (err == BP_OK) { d->image_dirty = false; d->presented_time = time; }
    return err;
}

BpErr bp_win_apply_candidate(BpWinDaemon *live, const BpWinDaemon *cfg, const char *requested) {
    int32_t mode;
    BpErr err = bp_target_mode(cfg, &mode);
    if (err != BP_OK) return err;
    if (*requested && strcmp(requested, bp_win_mode_name(mode))) return BP_ERR_INVALID_ARG;
    BpWinMonitorList monitors;
    bp_win_collect_monitors(&monitors);
    int count = 0;
    for (int i = 0; i < monitors.count; i++) {
        if (bp_win_daemon_targets_monitor(cfg, &monitors.items[i])) monitors.items[count++] = monitors.items[i];
    }
    if (!count) return BP_ERR_NOT_FOUND;

    const char *target = cfg->active_target;
    if (mode == BP_MODE_WEB && !bp_win_web_available()) return BP_ERR_UNSUPPORTED;
    if (mode == BP_MODE_VIDEO) {
        wchar_t *wvid = bp_win_utf8_to_wide(target);
        DWORD va = wvid ? GetFileAttributesW(wvid) : INVALID_FILE_ATTRIBUTES; free(wvid);
        if (va == INVALID_FILE_ATTRIBUTES || (va & FILE_ATTRIBUTE_DIRECTORY)) return BP_ERR_NOT_FOUND;
    }
    uint8_t *pixels = NULL;
    int32_t width = 0, height = 0;
    if (mode == BP_MODE_IMAGE) {
        uint32_t max_w = 0, max_h = 0;
        for (int i = 0; i < count; i++) {
            if (monitors.items[i].width > 0 && (uint32_t)monitors.items[i].width > max_w) max_w = (uint32_t)monitors.items[i].width;
            if (monitors.items[i].height > 0 && (uint32_t)monitors.items[i].height > max_h) max_h = (uint32_t)monitors.items[i].height;
        }
        err = bp_win_load_image_rgba_scaled(target, max_w, max_h, cfg->scale_mode, &pixels, &width, &height);
        if (err != BP_OK) return err;
    }

    HWND parent = NULL, after = HWND_TOP;
    bool raised = false;
    if (!bp_win_desktop_target(&parent, &after, &raised)) { free(pixels); return BP_ERR_IO; }
    BpWinDisplay *next = (BpWinDisplay *)calloc((size_t)count, sizeof(*next));
    if (!next) { free(pixels); return BP_ERR_INTERNAL; }
    bool transition = cfg != live && live->mode != BP_MODE_IDLE && live->mode != BP_MODE_WEB && live->mode != BP_MODE_VIDEO &&
        mode != BP_MODE_VIDEO && mode != BP_MODE_WEB && cfg->transition.kind != BP_TRANSITION_NONE &&
        cfg->transition.duration_ms && !bp_host_prefers_reduced_motion();
    bool captured = false;
    float time = (float)((bp_win_now_us() - live->start_us) / 1000000.0);
    for (int i = 0; i < count; i++) {
        BpMonitorInfo *m = &monitors.items[i];
        const BpWinDisplay *prior = NULL;
        for (int j = 0; transition && j < live->display_count; j++) {
            const BpWinDisplay *old = &live->displays[j];
            if (!old->paused && !old->device_lost && !old->static_dcomp && !strcmp(old->monitor.display_id, m->display_id)) { prior = old; break; }
        }
        err = bp_stage_display(&next[i], m, prior, cfg, mode, i, time, pixels, width, height, parent, after, raised);
        if (err != BP_OK) break;
        if (next[i].transition_snapshot) captured = true;
    }
    free(pixels);
    for (int i = 0; err == BP_OK && i < count; i++) {
        err = bp_win_display_show(&next[i]);
        if (err == BP_OK && (!next[i].hwnd || !IsWindow(next[i].hwnd))) err = BP_ERR_IO;
    }
    if (err == BP_OK && cfg->tray_enabled != live->tray_enabled) err = bp_win_tray_set(live, cfg->tray_enabled);
    if (err != BP_OK) {
        for (int i = 0; i < count; i++) bp_win_display_destroy(&next[i]);
        free(next);
        return err;
    }

    live->tray_enabled = cfg->tray_enabled;
    live->transition = cfg->transition;
    live->transition.started_us = captured ? bp_win_now_us() : 0;
    for (int i = 0; i < live->display_count; i++) bp_win_display_destroy(&live->displays[i]);
    live->display_epoch++;
    live->mode = mode;
    int committed = 0;
    for (int i = 0; i < count; i++) {
        BpWinDisplay *d = &live->displays[committed];
        *d = next[i];
        ZeroMemory(&next[i], sizeof(next[i]));
        if (!bp_win_display_set_userdata(d)) {
            fprintf(stderr, "rastra: display userdata rebind failed: %lu\n", GetLastError());
            bp_win_display_destroy(d);
            continue;
        }
        if (bp_win_display_is_static(d) || d->shader || d->scene || bp_win_media_frame_server(d->media)) live->frames++;
        if (d->shader) bp_win_shader_rebind(d->shader, d);
        if (d->media) bp_win_media_rebind(d->media, d);
        if (d->scene) bp_win_scene_rebind(d->scene, d);
        if (d->web) bp_win_web_rebind(d->web, d);
        bp_win_display_set_animated(d, mode == BP_MODE_SHADER || mode == BP_MODE_VIDEO);
        committed++;
    }
    free(next);
    live->display_count = committed;
    live->need_reattach = (committed != count);
    if (committed == count) live->sync_due_us = 0;
    else live->sync_due_us = bp_win_now_us() + BP_WIN_SYNC_DEBOUNCE_US;
    return committed > 0 ? BP_OK : BP_ERR_IO;
}

static bool bp_win_display_fullscreen(const BpWinDisplay *display) {
    if (!display || !display->hwnd) return false;
    HMONITOR mon = MonitorFromWindow(display->hwnd, MONITOR_DEFAULTTONEAREST);
    return bp_win_window_covers_monitor(GetForegroundWindow(), mon, display->hwnd);
}
void bp_win_daemon_refresh_pause(BpWinDaemon *daemon) {
    bool power = daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode());
    bool global = daemon->manual_paused || power || (daemon->pause_fs && bp_win_exclusive_fullscreen_active());
    const char *web_props = daemon->params_len ? (const char *)daemon->params : "{}";
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        display->paused = global || (daemon->pause_fs && bp_win_display_fullscreen(display));
        if (display->shader) bp_win_shader_set_paused(display->shader, display->paused);
        if (display->media && bp_win_media_set_paused(display->media, display->paused) != BP_OK)
            fprintf(stderr, "rastra: video pause update failed on display %d\n", i);
        if (display->web && bp_win_web_update(display->web, web_props, display->paused) != BP_OK) {
            fprintf(stderr, "rastra: web pause update failed on display %d\n", i);
        }
    }
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        if (!d->paused && !bp_win_display_is_static(d) && (d->animated || d->transition_snapshot || d->image_dirty ||
            bp_win_fx_has_grain(d->fx) || (d->scene && bp_win_scene_is_animated(d->scene)))) return;
    }
    bp_win_device_trim();
}
static bool bp_win_write_lock(BpWinDaemon *daemon) {
    wchar_t wexe[BP_WIN_MAX_PATH]; DWORD wlen = BP_WIN_MAX_PATH; char exe[BP_WIN_MAX_PATH] = "";
    if (QueryFullProcessImageNameW(GetCurrentProcess(), 0, wexe, &wlen))
        WideCharToMultiByte(CP_UTF8, 0, wexe, (int)wlen, exe, sizeof(exe) - 1, NULL, NULL);
    else bp_host_current_exe_path((uint8_t *)exe, sizeof(exe));
    char esc_exe[BP_WIN_MAX_PATH * 2], esc_pipe[512];
    bp_win_json_escape(esc_exe, sizeof(esc_exe), exe);
    bp_win_json_escape(esc_pipe, sizeof(esc_pipe), daemon->pipe_path);
    wchar_t *wlock = bp_win_utf8_to_wide(daemon->lock_path);
    if (!wlock) return false;
    wchar_t *slash = wcsrchr(wlock, L'\\');
    if (slash) { *slash = L'\0'; CreateDirectoryW(wlock, NULL); *slash = L'\\'; }
    FILE *file = _wfopen(wlock, L"wb"); free(wlock);
    if (!file) return false;
    fprintf(file, "{\"v\":1,\"pid\":%lu,\"start_us\":%llu,\"exe\":\"%s\",\"socket\":\"%s\"}\n",
        GetCurrentProcessId(), (unsigned long long)bp_win_process_start_us(GetCurrentProcess()), esc_exe, esc_pipe);
    return fclose(file) == 0;
}
static void bp_win_delete_lock(const char *lock_path) {
    wchar_t *wlock = bp_win_utf8_to_wide(lock_path); if (wlock) { DeleteFileW(wlock); free(wlock); }
}
static SRWLOCK g_ctrl_lock = SRWLOCK_INIT;
static BpWinDaemon *g_ctrl_daemon = NULL;
static WNDPROC g_base_supervisor_proc = NULL;
static BOOL WINAPI bp_win_console_ctrl(DWORD ctrl) {
    if (ctrl != CTRL_C_EVENT && ctrl != CTRL_BREAK_EVENT && ctrl != CTRL_CLOSE_EVENT &&
        ctrl != CTRL_LOGOFF_EVENT && ctrl != CTRL_SHUTDOWN_EVENT) return FALSE;
    AcquireSRWLockShared(&g_ctrl_lock);
    if (g_ctrl_daemon) { g_ctrl_daemon->stopping = true; SetEvent(g_ctrl_daemon->wake_event); }
    ReleaseSRWLockShared(&g_ctrl_lock); return TRUE;
}
static LRESULT CALLBACK bp_win_daemon_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDaemon *daemon = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (msg == WM_QUERYENDSESSION) return TRUE;
    if (msg == WM_ENDSESSION) {
        if (wp && daemon) { daemon->stopping = true; bp_win_tray_destroy(daemon); SetEvent(daemon->wake_event); }
        return 0;
    }
    return g_base_supervisor_proc ? CallWindowProcW(g_base_supervisor_proc, hwnd, msg, wp, lp)
        : DefWindowProcW(hwnd, msg, wp, lp);
}
static BOOL CALLBACK bp_win_supervisor_find(HWND hwnd, LPARAM param);
static void CALLBACK bp_win_foreground_event(HWINEVENTHOOK h, DWORD e, HWND w, LONG o, LONG c, DWORD t, DWORD tm) {
    (void)h; (void)e; (void)w; (void)o; (void)c; (void)t; (void)tm;
    BpWinDaemon *daemon = NULL; EnumWindows(bp_win_supervisor_find, (LPARAM)&daemon);
    if (daemon) { daemon->need_policy = true; SetEvent(daemon->wake_event); }
}
static BOOL CALLBACK bp_win_supervisor_find(HWND hwnd, LPARAM param) {
    wchar_t name[64] = {0}; GetClassNameW(hwnd, name, 64);
    DWORD pid = 0; GetWindowThreadProcessId(hwnd, &pid);
    if (pid != GetCurrentProcessId() || wcscmp(name, L"RastraSupervisor")) return TRUE;
    *(BpWinDaemon **)param = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA); return FALSE;
}
BpErr bp_host_run_daemon(const char *socket_path, int32_t duration_sec) {
    BpWinDaemon *daemon = (BpWinDaemon *)calloc(1, sizeof(*daemon));
    if (!daemon) return BP_ERR_INTERNAL;
    InitializeSRWLock(&daemon->lock);
    daemon->mode = BP_MODE_IDLE; daemon->scale_mode = BP_SCALE_FILL;
    daemon->fps_limit = 60; daemon->render_scale = 1.0f;
    daemon->volume = 50; daemon->muted = true; daemon->pause_fs = true; daemon->pause_bat = true;
    bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), "all");
    if (bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path)) != BP_OK ||
        bp_win_default_lock_path(daemon->lock_path, sizeof(daemon->lock_path)) != BP_OK) { free(daemon); return BP_ERR_IO; }
    if (socket_path && socket_path[0]) bp_win_copy_cstr(daemon->pipe_path, sizeof(daemon->pipe_path), socket_path);
    DPI_AWARENESS_CONTEXT prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) {
        if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
        free(daemon); return BP_ERR_IO;
    }
    bool com_init = SUCCEEDED(hr), lock_written = false, ctrl_installed = false;
    daemon->frame_timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    daemon->wake_event = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (daemon->wake_event) {
        AcquireSRWLockExclusive(&g_ctrl_lock); g_ctrl_daemon = daemon; ReleaseSRWLockExclusive(&g_ctrl_lock);
        ctrl_installed = SetConsoleCtrlHandler(bp_win_console_ctrl, TRUE) != FALSE;
    }
    daemon->supervisor = bp_win_supervisor_create(daemon);
    if (daemon->supervisor) {
        g_base_supervisor_proc = (WNDPROC)SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)bp_win_daemon_wnd_proc);
        daemon->power_notify = RegisterPowerSettingNotification(daemon->supervisor, &BP_GUID_POWER_SAVING, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
    daemon->foreground_hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
        NULL, bp_win_foreground_event, 0, 0, WINEVENT_OUTOFCONTEXT);
    bp_win_transition_defaults(daemon);
    if (daemon->supervisor && bp_win_tray_should_enable()) daemon->tray_enabled = bp_win_tray_set(daemon, true) == BP_OK;
    uint64_t started = bp_win_now_us(); daemon->start_us = started;
    daemon->ipc = (BpWinIpcServer *)calloc(1, sizeof(*daemon->ipc));
    BpErr result = daemon->wake_event && daemon->supervisor && daemon->ipc ?
        bp_win_ipc_start(daemon->ipc, daemon) : BP_ERR_INTERNAL;
    if (result == BP_OK && !(lock_written = bp_win_write_lock(daemon))) result = BP_ERR_IO;
    if (result == BP_OK) result = bp_win_daemon_run_loop(daemon, started, duration_sec);
    if (lock_written) bp_win_delete_lock(daemon->lock_path);
    if (daemon->ipc) bp_win_ipc_stop(daemon->ipc);
    for (int i = 0; i < daemon->display_count; i++) bp_win_display_destroy(&daemon->displays[i]);
    bp_win_offscreen_host_destroy();
    bp_win_graphics_expire(true); bp_win_image_cache_trim();
    bp_win_transition_shutdown(); bp_win_tray_destroy(daemon);
    if (daemon->supervisor && g_base_supervisor_proc) {
        SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)g_base_supervisor_proc); g_base_supervisor_proc = NULL;
    }
    bp_win_supervisor_destroy(daemon->supervisor);
    if (ctrl_installed) SetConsoleCtrlHandler(bp_win_console_ctrl, FALSE);
    AcquireSRWLockExclusive(&g_ctrl_lock); if (g_ctrl_daemon == daemon) g_ctrl_daemon = NULL; ReleaseSRWLockExclusive(&g_ctrl_lock);
    if (daemon->foreground_hook) UnhookWinEvent(daemon->foreground_hook);
    if (daemon->power_notify) UnregisterPowerSettingNotification(daemon->power_notify);
    if (daemon->frame_timer) CloseHandle(daemon->frame_timer);
    if (daemon->wake_event) CloseHandle(daemon->wake_event);
    if (daemon->mutex) { ReleaseMutex(daemon->mutex); CloseHandle(daemon->mutex); }
    if (com_init) CoUninitialize(); if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    free(daemon->shader_source); free(daemon->params); free(daemon->fx_source); free(daemon->fx_params);
    free(daemon->ipc); free(daemon); return result;
}
