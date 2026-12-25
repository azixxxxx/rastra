#include "bp_win_private.h"
#include <dwmapi.h>
#include <powrprof.h>
static const GUID BP_GUID_SYSTEM_AWAKEN = { 0x41853071, 0xa3fa, 0x4aab, { 0xbe, 0xc0, 0x60, 0x2e, 0xe1, 0xf0, 0x36, 0x1f } };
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
static bool bp_win_targets(const BpWinDaemon *daemon, const BpMonitorInfo *monitor) {
    return !strcmp(daemon->target_display, "all") || !strcmp(daemon->target_display, monitor->display_id);
}
BpErr bp_win_daemon_sync_displays(BpWinDaemon *daemon) {
    BpWinMonitorList monitors;
    bp_win_collect_monitors(&monitors);
    bool selected = false;
    for (int i = 0; i < monitors.count; i++) if (bp_win_targets(daemon, &monitors.items[i])) selected = true;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        bool keep = false;
        for (int m = 0; m < monitors.count; m++) {
            BpMonitorInfo *mi = &monitors.items[m];
            if (!strcmp(display->monitor.display_id, mi->display_id) && bp_win_targets(daemon, mi)) {
                if (!IsWindow(display->hwnd)) break;
                if (display->device_lost && !bp_win_display_recover(display)) break;
                keep = true;
                bool geom = display->monitor.width != mi->width || display->monitor.height != mi->height ||
                    display->monitor.x != mi->x || display->monitor.y != mi->y ||
                    display->monitor.scale_milli != mi->scale_milli;
                if (geom) {
                    display->monitor = *mi;
                    bp_win_display_attach_desktop(display);
                    if (bp_win_display_resize(display, daemon->render_scale) != BP_OK) {
                        display->device_lost = true;
                        keep = false;
                    }
                } else if (daemon->need_reattach) {
                    bp_win_display_attach_desktop(display);
                }
                break;
            }
        }
        if (!keep) {
            bp_win_display_destroy(display);
            ZeroMemory(display, sizeof(*display));
        }
    }
    int32_t count = 0;
    for (int i = 0; i < daemon->display_count; i++) {
        if (daemon->displays[i].hwnd) {
            if (count != i) {
                daemon->displays[count] = daemon->displays[i];
                BpWinDisplay *moved = &daemon->displays[count];
                SetWindowLongPtrW(moved->hwnd, GWLP_USERDATA, (LONG_PTR)moved);
                if (moved->shader) bp_win_shader_rebind(moved->shader, moved); if (moved->media) bp_win_media_rebind(moved->media, moved);
                if (moved->scene) bp_win_scene_rebind(moved->scene, moved); if (moved->web) bp_win_web_rebind(moved->web, moved);
            }
            count++;
        }
    }
    daemon->display_count = count;
    daemon->need_reattach = false;
    if (!monitors.count || !selected) return BP_ERR_NOT_FOUND;
    for (int m = 0; m < monitors.count; m++) {
        BpMonitorInfo *monitor = &monitors.items[m];
        if (!bp_win_targets(daemon, monitor)) continue;
        bool exists = false;
        for (int i = 0; i < daemon->display_count; i++) {
            if (!strcmp(daemon->displays[i].monitor.display_id, monitor->display_id)) exists = true;
        }
        if (!exists && count < BP_WIN_MAX_MONITORS) {
            BpErr err = bp_win_display_create(&daemon->displays[count], monitor,
                daemon->render_scale, daemon->scale_mode);
            if (err != BP_OK) { daemon->display_count = count; return err; }
            daemon->displays[count++].scale_mode = daemon->scale_mode;
            daemon->display_count = count;
        }
    }
    return BP_OK;
}
BpErr bp_win_daemon_apply(BpWinDaemon *daemon) {
    if (!daemon || !daemon->active_target[0]) return BP_ERR_INVALID_ARG;
    const char *target = daemon->active_target;
    char lower[BP_WIN_MAX_PATH];
    bp_win_copy_cstr(lower, sizeof(lower), target);
    size_t target_len = strlen(lower);
    for (size_t i = 0; i < target_len; i++) lower[i] = (char)tolower((unsigned char)lower[i]);
    int32_t mode;
    if (daemon->shader_len > 0) mode = BP_MODE_SHADER;
    else if (!strncmp(lower, "https://", 8) || !strncmp(lower, "http://", 7) ||
             bp_ends_with(lower, target_len, ".html") || bp_ends_with(lower, target_len, ".htm")) mode = BP_MODE_WEB;
    else if (bp_ends_with(lower, target_len, ".mp4") || bp_ends_with(lower, target_len, ".mov") ||
             bp_ends_with(lower, target_len, ".mkv") || bp_ends_with(lower, target_len, ".webm")) mode = BP_MODE_VIDEO;
    else if (bp_ends_with(lower, target_len, ".bp-scene.json")) mode = BP_MODE_SCENE;
    else if (bp_ends_with(lower, target_len, ".png") || bp_ends_with(lower, target_len, ".jpg") ||
             bp_ends_with(lower, target_len, ".jpeg") || bp_ends_with(lower, target_len, ".bmp") ||
             bp_ends_with(lower, target_len, ".webp")) mode = BP_MODE_IMAGE;
    else return BP_ERR_UNSUPPORTED;
    if (mode == BP_MODE_VIDEO) {
        wchar_t *wvid = bp_win_utf8_to_wide(target);
        DWORD va = wvid ? GetFileAttributesW(wvid) : INVALID_FILE_ATTRIBUTES; free(wvid);
        if (va == INVALID_FILE_ATTRIBUTES || (va & FILE_ATTRIBUTE_DIRECTORY)) return BP_ERR_NOT_FOUND;
        ID3D11Device *video_device = NULL; ID3D11DeviceContext *video_context = NULL;
        HRESULT vhr = bp_win_shared_device(&video_device, &video_context, true);
        if (FAILED(vhr)) return BP_ERR_UNSUPPORTED;
        ID3D11Device_Release(video_device); ID3D11DeviceContext_Release(video_context);
        bp_win_shared_device_release();
        for (int i = 0; i < daemon->display_count; i++) daemon->displays[i].device_lost = true;
    }
    if (mode != BP_MODE_VIDEO) bp_win_transition_begin(daemon);
    BpErr err = bp_win_daemon_sync_displays(daemon);
    if (err != BP_OK || !daemon->display_count) return err;
    if (daemon->fx_len) {
        for (int i = 0; i < daemon->display_count; i++) {
            err = bp_win_fx_attach(&daemon->displays[i], daemon->fx_source, daemon->fx_len,
                daemon->fx_params, daemon->fx_params_len);
            if (err != BP_OK) {
                for (int j = 0; j < daemon->display_count; j++) bp_win_fx_clear(&daemon->displays[j]);
                return err;
            }
        }
    } else {
        for (int i = 0; i < daemon->display_count; i++) bp_win_fx_clear(&daemon->displays[i]);
    }
    BpWinShaderRenderer *old_shaders[BP_WIN_MAX_MONITORS] = { 0 };
    BpWinMediaRenderer *old_media[BP_WIN_MAX_MONITORS] = { 0 };
    BpWinSceneRenderer *old_scenes[BP_WIN_MAX_MONITORS] = { 0 };
    BpWinWeb *old_webs[BP_WIN_MAX_MONITORS] = { 0 };
    ID3D11Texture2D *old_img[BP_WIN_MAX_MONITORS] = { 0 };
    ID3D11ShaderResourceView *old_srv[BP_WIN_MAX_MONITORS] = { 0 };
    int32_t old_scale[BP_WIN_MAX_MONITORS] = { 0 };
    uint8_t *pixels = NULL; int32_t width = 0, height = 0;
    if (mode == BP_MODE_IMAGE) {
        err = bp_win_load_image_rgba(target, &pixels, &width, &height);
        if (err != BP_OK) return err;
    }
    int32_t changed = 0;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        old_shaders[i] = d->shader; old_media[i] = d->media;
        old_img[i] = d->image; old_srv[i] = d->image_srv; old_scale[i] = d->scale_mode;
        old_scenes[i] = d->scene; old_webs[i] = d->web;
        d->shader = NULL; d->media = NULL; d->image = NULL; d->image_srv = NULL;
        d->scene = NULL; d->web = NULL;
        if (mode == BP_MODE_SHADER) {
            err = bp_win_shader_attach(d, daemon->shader_source, daemon->shader_len,
                daemon->params, daemon->params_len, &d->shader);
        } else if (mode == BP_MODE_VIDEO) {
            err = bp_win_media_attach(d, target, daemon->scale_mode, daemon->volume,
                daemon->muted, &d->media);
        } else if (mode == BP_MODE_SCENE) {
            err = bp_win_scene_attach(d, target, &d->scene);
        } else if (mode == BP_MODE_WEB) {
            if (!bp_win_web_available()) { err = BP_ERR_UNSUPPORTED; break; }
            char props[65537] = "{}";
            if (daemon->params_len && daemon->params) {
                size_t n = daemon->params_len < 65536u ? daemon->params_len : 65536u;
                memcpy(props, daemon->params, n); props[n] = 0;
            }
            err = bp_win_web_attach(d, target, props, &d->web);
        } else {
            err = bp_win_image_attach(d, pixels, (size_t)width * (size_t)height * 4u,
                width, height, daemon->scale_mode);
        }
        if (err != BP_OK) break;
        changed++;
    }
    free(pixels);
    if (err != BP_OK) {
        for (int i = 0; i <= changed && i < daemon->display_count; i++) {
            BpWinDisplay *d = &daemon->displays[i];
            if (d->shader) { bp_win_shader_destroy(d->shader); d->shader = NULL; }
            if (d->media) { bp_win_media_destroy(d->media); d->media = NULL; }
            if (d->scene) { bp_win_scene_destroy(d->scene); d->scene = NULL; }
            if (d->web) { bp_win_web_destroy(d->web); d->web = NULL; }
            if (d->image_srv) { ID3D11ShaderResourceView_Release(d->image_srv); d->image_srv = NULL; }
            if (d->image) { ID3D11Texture2D_Release(d->image); d->image = NULL; }
            d->shader = old_shaders[i]; d->media = old_media[i];
            d->scene = old_scenes[i]; d->web = old_webs[i];
            d->image = old_img[i]; d->image_srv = old_srv[i]; d->scale_mode = old_scale[i];
            if (d->media) bp_win_media_bind_root(d->media);
            else bp_win_display_bind_swapchain_root(d);
            d->image_dirty = true;
        }
        return err;
    }
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        ID3D11ShaderResourceView *null_srv = NULL;
        ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &null_srv);
        if (old_shaders[i]) bp_win_shader_destroy(old_shaders[i]);
        if (old_media[i]) bp_win_media_destroy(old_media[i]);
        if (old_scenes[i]) bp_win_scene_destroy(old_scenes[i]);
        if (old_webs[i]) bp_win_web_destroy(old_webs[i]);
        if (old_srv[i]) ID3D11ShaderResourceView_Release(old_srv[i]);
        if (old_img[i]) ID3D11Texture2D_Release(old_img[i]);
        if (mode != BP_MODE_VIDEO) bp_win_display_bind_swapchain_root(d);
        d->scale_mode = daemon->scale_mode; d->paused = false; d->image_dirty = true;
    }
    daemon->mode = mode;
    for (int i = 0; i < daemon->display_count; i++)
        bp_win_display_set_animated(&daemon->displays[i], mode == BP_MODE_SHADER || mode == BP_MODE_VIDEO);
    bp_win_daemon_refresh_pause(daemon);
    return BP_OK;
}
void bp_win_display_set_animated(BpWinDisplay *display, bool animated) {
    if (display) display->animated = animated;
}
static bool bp_win_display_fullscreen(const BpWinDisplay *display) {
    HWND fg = GetForegroundWindow();
    if (!fg || fg == display->hwnd) return false;
    MONITORINFO mi = { .cbSize = sizeof(mi) };
    if (!GetMonitorInfoW(MonitorFromWindow(display->hwnd, MONITOR_DEFAULTTONEAREST), &mi)) return false;
    RECT rc;
    if (!GetWindowRect(fg, &rc)) return false;
    int cloak = 0; DWORD bytes = sizeof(cloak);
    DwmGetWindowAttribute(fg, DWMWA_CLOAKED, &cloak, bytes);
    return !cloak && rc.left <= mi.rcMonitor.left && rc.top <= mi.rcMonitor.top &&
        rc.right >= mi.rcMonitor.right && rc.bottom >= mi.rcMonitor.bottom;
}
void bp_win_daemon_refresh_pause(BpWinDaemon *daemon) {
    bool power = daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode());
    bool global = daemon->manual_paused || power || (daemon->pause_fs && bp_host_is_fullscreen_active());
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        display->paused = global || (daemon->pause_fs && bp_win_display_fullscreen(display));
        if (display->shader) bp_win_shader_set_paused(display->shader, global);
        if (display->media) bp_win_media_set_paused(display->media, global);
        if (display->web) (void)bp_win_web_update(display->web,
            daemon->params_len ? (const char *)daemon->params : "{}", global);
    }
    for (int i = 0; i < daemon->display_count; i++) if (daemon->displays[i].paused) { bp_win_device_trim(); break; }
}
static bool bp_win_write_lock(BpWinDaemon *daemon) {
    wchar_t wexe[BP_WIN_MAX_PATH];
    DWORD wlen = BP_WIN_MAX_PATH;
    char exe[BP_WIN_MAX_PATH] = "";
    if (QueryFullProcessImageNameW(GetCurrentProcess(), 0, wexe, &wlen)) {
        WideCharToMultiByte(CP_UTF8, 0, wexe, (int)wlen, exe, sizeof(exe) - 1, NULL, NULL);
    } else {
        bp_host_current_exe_path((uint8_t *)exe, sizeof(exe));
    }
    char esc_exe[BP_WIN_MAX_PATH * 2], esc_pipe[512];
    bp_win_json_escape(esc_exe, sizeof(esc_exe), exe);
    bp_win_json_escape(esc_pipe, sizeof(esc_pipe), daemon->pipe_path);
    wchar_t *wlock = bp_win_utf8_to_wide(daemon->lock_path);
    if (!wlock) return false;
    wchar_t *slash = wcsrchr(wlock, L'\\');
    if (slash) { *slash = L'\0'; CreateDirectoryW(wlock, NULL); *slash = L'\\'; }
    FILE *file = _wfopen(wlock, L"wb");
    free(wlock);
    if (!file) return false;
    fprintf(file, "{\"v\":1,\"pid\":%lu,\"start_us\":%llu,\"exe\":\"%s\",\"socket\":\"%s\"}\n",
        GetCurrentProcessId(), (unsigned long long)bp_win_process_start_us(GetCurrentProcess()),
        esc_exe, esc_pipe);
    return fclose(file) == 0;
}
static void bp_win_delete_lock(const char *lock_path) {
    wchar_t *wlock = bp_win_utf8_to_wide(lock_path);
    if (wlock) { DeleteFileW(wlock); free(wlock); }
}
static BOOL CALLBACK bp_win_supervisor_find(HWND hwnd, LPARAM param);
static void CALLBACK bp_win_foreground_event(HWINEVENTHOOK hook, DWORD event, HWND hwnd, LONG object,
    LONG child, DWORD thread, DWORD time) {
    (void)hook; (void)event; (void)hwnd; (void)object; (void)child; (void)thread; (void)time;
    BpWinDaemon *daemon = NULL;
    EnumWindows(bp_win_supervisor_find, (LPARAM)&daemon);
    if (daemon) { daemon->need_policy = true; SetEvent(daemon->wake_event); }
}

static BOOL CALLBACK bp_win_supervisor_find(HWND hwnd, LPARAM param) {
    wchar_t name[64] = {0}; GetClassNameW(hwnd, name, 64);
    if (wcscmp(name, L"BloodpaperSupervisor")) return TRUE;
    *(BpWinDaemon **)param = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    return FALSE;
}

BpErr bp_host_run_daemon(const char *socket_path, int32_t duration_sec) {
    BpWinDaemon *daemon = (BpWinDaemon *)calloc(1, sizeof(*daemon));
    if (!daemon) return BP_ERR_INTERNAL;
    InitializeSRWLock(&daemon->lock);
    daemon->mode = BP_MODE_IDLE; daemon->scale_mode = BP_SCALE_FILL;
    daemon->fps_limit = 60; daemon->render_scale = 0.75f;
    daemon->volume = 50; daemon->muted = true;
    daemon->pause_fs = true; daemon->pause_bat = true;
    bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), "all");
    if (bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path)) != BP_OK ||
        bp_win_default_lock_path(daemon->lock_path, sizeof(daemon->lock_path)) != BP_OK) {
        free(daemon); return BP_ERR_IO;
    }
    if (socket_path && socket_path[0]) bp_win_copy_cstr(daemon->pipe_path, sizeof(daemon->pipe_path), socket_path);
    DPI_AWARENESS_CONTEXT prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) {
        if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
        free(daemon); return BP_ERR_IO;
    }
    bool com_init = SUCCEEDED(hr);
    bool lock_written = false;
    daemon->frame_timer = CreateWaitableTimerExW(NULL, NULL, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    daemon->wake_event = CreateEventW(NULL, FALSE, FALSE, NULL);
    daemon->supervisor = bp_win_supervisor_create(daemon);
    if (daemon->supervisor) daemon->power_notify = RegisterPowerSettingNotification(daemon->supervisor,
        &BP_GUID_SYSTEM_AWAKEN, DEVICE_NOTIFY_WINDOW_HANDLE);
    else daemon->power_notify = NULL;
    daemon->foreground_hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
        NULL, bp_win_foreground_event, 0, 0, WINEVENT_OUTOFCONTEXT);
    bp_win_transition_defaults(daemon);
    if (daemon->supervisor && bp_win_tray_should_enable()) daemon->tray_enabled = bp_win_tray_set(daemon, true) == BP_OK;
    uint64_t started = bp_win_now_us();
    daemon->start_us = started;
    daemon->ipc = (BpWinIpcServer *)calloc(1, sizeof(*daemon->ipc));
    BpErr result = daemon->wake_event && daemon->supervisor && daemon->ipc ?
        bp_win_ipc_start(daemon->ipc, daemon) : BP_ERR_INTERNAL;
    if (result == BP_OK) {
        lock_written = bp_win_write_lock(daemon);
        if (!lock_written) result = BP_ERR_IO;
    }
    if (result == BP_OK) result = bp_win_daemon_run_loop(daemon, started, duration_sec);
    if (daemon->ipc) bp_win_ipc_stop(daemon->ipc);
    for (int i = 0; i < daemon->display_count; i++) bp_win_display_destroy(&daemon->displays[i]);
    bp_win_transition_shutdown();
    bp_win_tray_destroy(daemon);
    bp_win_supervisor_destroy(daemon->supervisor);
    if (daemon->foreground_hook) UnhookWinEvent(daemon->foreground_hook);
    if (daemon->power_notify) UnregisterPowerSettingNotification(daemon->power_notify);
    if (daemon->frame_timer) CloseHandle(daemon->frame_timer);
    if (daemon->wake_event) CloseHandle(daemon->wake_event);
    if (daemon->mutex) { ReleaseMutex(daemon->mutex); CloseHandle(daemon->mutex); }
    if (com_init) CoUninitialize();
    if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    free(daemon->shader_source); free(daemon->params);
    free(daemon->fx_source); free(daemon->fx_params); free(daemon->ipc);
    if (lock_written) bp_win_delete_lock(daemon->lock_path);
    free(daemon);
    return result;
}
