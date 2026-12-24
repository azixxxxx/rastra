#include "bp_win_internal.h"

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
    default: return "idle";
    }
}

static bool bp_win_targets(const BpWinDaemon *daemon, const BpMonitorInfo *monitor) {
    return !strcmp(daemon->target_display, "all") || !strcmp(daemon->target_display, monitor->display_id);
}

BpErr bp_win_daemon_sync_displays(BpWinDaemon *daemon) {
    BpWinMonitorList monitors;
    bp_win_collect_monitors(&monitors);
    if (!monitors.count) return BP_ERR_NOT_FOUND;
    bool selected = false;
    for (int i = 0; i < monitors.count; i++) if (bp_win_targets(daemon, &monitors.items[i])) selected = true;
    if (!selected) return BP_ERR_NOT_FOUND;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        bool keep = false;
        for (int m = 0; m < monitors.count; m++) {
            if (!strcmp(display->monitor.display_id, monitors.items[m].display_id) &&
                bp_win_targets(daemon, &monitors.items[m])) {
                keep = true;
                if (display->monitor.width != monitors.items[m].width ||
                    display->monitor.height != monitors.items[m].height) {
                    display->monitor = monitors.items[m];
                    bp_win_display_resize(display, daemon->render_scale);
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
                if (moved->shader) bp_win_shader_rebind(moved->shader, moved);
                if (moved->media) bp_win_media_rebind(moved->media, moved);
            }
            count++;
        }
    }
    daemon->display_count = count;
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
            if (err != BP_OK) return err;
            daemon->displays[count++].scale_mode = daemon->scale_mode;
        }
    }
    daemon->display_count = count;
    return BP_OK;
}

BpErr bp_win_daemon_apply(BpWinDaemon *daemon) {
    if (!daemon || !daemon->active_target[0]) return BP_ERR_INVALID_ARG;
    BpErr err = bp_win_daemon_sync_displays(daemon);
    if (err != BP_OK || !daemon->display_count) return err;
    const char *target = daemon->active_target;
    size_t target_len = strlen(target);
    char lower[BP_WIN_MAX_PATH];
    bp_win_copy_cstr(lower, sizeof(lower), target);
    for (size_t i = 0; lower[i]; i++) lower[i] = (char)tolower((unsigned char)lower[i]);
    int32_t mode;
    if (daemon->shader_len > 0) mode = BP_MODE_SHADER;
    else if (target_len >= 4 && (!strcmp(lower + target_len - 4, ".mp4") ||
        !strcmp(lower + target_len - 4, ".mov") || !strcmp(lower + target_len - 4, ".mkv") ||
        !strcmp(lower + target_len - 5, ".webm"))) mode = BP_MODE_VIDEO;
    else if (target_len >= 4 && (!strcmp(lower + target_len - 4, ".png") ||
        !strcmp(lower + target_len - 4, ".jpg") || !strcmp(lower + target_len - 5, ".jpeg") ||
        !strcmp(lower + target_len - 4, ".bmp") || !strcmp(lower + target_len - 5, ".webp"))) mode = BP_MODE_IMAGE;
    else return BP_ERR_UNSUPPORTED;

    BpWinShaderRenderer *old_shaders[BP_WIN_MAX_MONITORS] = { 0 };
    BpWinMediaRenderer *old_media[BP_WIN_MAX_MONITORS] = { 0 };
    uint8_t *pixels = NULL;
    int32_t width = 0, height = 0;
    if (mode == BP_MODE_IMAGE) {
        err = bp_win_load_image_rgba(target, &pixels, &width, &height);
        if (err != BP_OK) return err;
    }
    int32_t changed = 0;
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        old_shaders[i] = display->shader;
        old_media[i] = display->media;
        display->shader = NULL;
        display->media = NULL;
        if (mode == BP_MODE_SHADER) {
            BpWinShaderRenderer *renderer = NULL;
            err = bp_win_shader_attach(display, daemon->shader_source, daemon->shader_len,
                daemon->params, daemon->params_len, &renderer);
            if (err != BP_OK) break;
            display->shader = renderer;
        } else if (mode == BP_MODE_VIDEO) {
            BpWinMediaRenderer *renderer = NULL;
            err = bp_win_media_attach(display, target, daemon->scale_mode, daemon->volume,
                daemon->muted, &renderer);
            if (err != BP_OK) break;
            display->media = renderer;
        } else {
            err = bp_win_image_attach(display, pixels, (size_t)width * height * 4u,
                width, height, daemon->scale_mode);
            if (err != BP_OK) break;
        }
        changed++;
    }
    free(pixels);
    if (err == BP_OK && changed != daemon->display_count) err = BP_ERR_INTERNAL;
    if (err != BP_OK) {
        for (int i = 0; i <= changed && i < daemon->display_count; i++) {
            BpWinDisplay *display = &daemon->displays[i];
            if (display->shader) { bp_win_shader_destroy(display->shader); display->shader = NULL; }
            if (display->media) { bp_win_media_destroy(display->media); display->media = NULL; }
            display->shader = old_shaders[i];
            display->media = old_media[i];
        }
        return err;
    }
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        if (old_shaders[i]) bp_win_shader_destroy(old_shaders[i]);
        if (old_media[i]) bp_win_media_destroy(old_media[i]);
        if (mode != BP_MODE_SHADER && mode != BP_MODE_IMAGE && display->shader) { bp_win_shader_destroy(display->shader); display->shader = NULL; }
        if (mode != BP_MODE_VIDEO && display->media) { bp_win_media_destroy(display->media); display->media = NULL; }
        display->scale_mode = daemon->scale_mode;
        display->paused = false;
    }
    daemon->mode = mode;
    bp_win_daemon_refresh_pause(daemon);
    return BP_OK;
}

void bp_win_daemon_refresh_pause(BpWinDaemon *daemon) {
    bool power = daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode());
    bool global = daemon->manual_paused || power || (daemon->pause_fs && bp_host_is_fullscreen_active());
    for (int i = 0; i < daemon->display_count; i++) {
        BpWinDisplay *display = &daemon->displays[i];
        display->paused = global;
        if (display->shader) bp_win_shader_set_paused(display->shader, global);
        if (display->media) bp_win_media_set_paused(display->media, global);
    }
}

static bool bp_win_write_lock(BpWinDaemon *daemon) {
    char exe[BP_WIN_MAX_PATH] = "";
    bp_host_current_exe_path((uint8_t *)exe, sizeof(exe));
    char esc_exe[BP_WIN_MAX_PATH * 2], esc_pipe[512];
    bp_win_json_escape(esc_exe, sizeof(esc_exe), exe);
    bp_win_json_escape(esc_pipe, sizeof(esc_pipe), daemon->pipe_path);
    FILE *file = fopen(daemon->lock_path, "wb");
    if (!file) return false;
    fprintf(file, "{\"v\":1,\"pid\":%lu,\"start_us\":%llu,\"exe\":\"%s\",\"socket\":\"%s\"}\n",
        GetCurrentProcessId(), (unsigned long long)bp_win_process_start_us(GetCurrentProcess()),
        esc_exe, esc_pipe);
    return fclose(file) == 0;
}

BpErr bp_host_run_daemon(const char *socket_path, int32_t duration_sec) {
    BpWinDaemon *daemon = (BpWinDaemon *)calloc(1, sizeof(*daemon));
    if (!daemon) return BP_ERR_INTERNAL;
    InitializeSRWLock(&daemon->lock);
    daemon->mode = BP_MODE_IDLE;
    daemon->scale_mode = BP_SCALE_FILL;
    daemon->fps_limit = 60;
    daemon->render_scale = 0.75f;
    daemon->volume = 50;
    daemon->muted = true;
    daemon->pause_fs = true;
    daemon->pause_bat = true;
    bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), "all");
    if (bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path)) != BP_OK ||
        bp_win_default_lock_path(daemon->lock_path, sizeof(daemon->lock_path)) != BP_OK) {
        free(daemon); return BP_ERR_IO;
    }
    if (socket_path && socket_path[0]) bp_win_copy_cstr(daemon->pipe_path, sizeof(daemon->pipe_path), socket_path);
    char directory[BP_WIN_MAX_PATH];
    bp_win_copy_cstr(directory, sizeof(directory), daemon->lock_path);
    char *slash = strrchr(directory, '\\');
    if (slash) { *slash = 0; CreateDirectoryA(directory, NULL); }
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) { free(daemon); return BP_ERR_IO; }
    bool com_init = SUCCEEDED(hr);
    MFStartup(MF_VERSION, MFSTARTUP_FULL);
    daemon->wake_event = CreateEventW(NULL, FALSE, FALSE, NULL);
    daemon->supervisor = bp_win_supervisor_create(daemon);
    daemon->ipc = (BpWinIpcServer *)calloc(1, sizeof(*daemon->ipc));
    BpErr result = daemon->wake_event && daemon->supervisor && daemon->ipc ?
        bp_win_ipc_start(daemon->ipc, daemon) : BP_ERR_INTERNAL;
    if (result == BP_OK && !bp_win_write_lock(daemon)) result = BP_ERR_IO;
    uint64_t started = bp_win_now_us(), last_policy = started, last_frame = started;
    while (result == BP_OK && !daemon->stopping) {
        DWORD wait = MsgWaitForMultipleObjectsEx(1, &daemon->wake_event,
            daemon->mode == BP_MODE_IDLE ? 100 : 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        if (wait == WAIT_OBJECT_0) {
            if (daemon->mode != BP_MODE_IDLE) {
                AcquireSRWLockExclusive(&daemon->lock);
                result = bp_win_daemon_sync_displays(daemon);
                if (result == BP_OK) result = bp_win_daemon_apply(daemon);
                ReleaseSRWLockExclusive(&daemon->lock);
            }
            continue;
        }
        if (wait == WAIT_FAILED) { result = BP_ERR_IO; break; }
        MSG msg;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) { daemon->stopping = true; break; }
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        if (now - last_policy >= 1000000ULL) {
            last_policy = now;
            AcquireSRWLockExclusive(&daemon->lock);
            bp_win_daemon_refresh_pause(daemon);
            ReleaseSRWLockExclusive(&daemon->lock);
        }
        if (daemon->mode == BP_MODE_IDLE) continue;
        uint64_t interval = daemon->fps_limit > 0 ? 1000000ULL / (uint64_t)daemon->fps_limit : 0;
        if (interval && now - last_frame < interval) continue;
        last_frame = now;
        AcquireSRWLockExclusive(&daemon->lock);
        float time_sec = (float)((now - started) / 1000000.0);
        for (int i = 0; i < daemon->display_count; i++) {
            BpWinDisplay *display = &daemon->displays[i];
            if (display->paused) continue;
            uint64_t render_start = bp_win_now_us();
            BpErr draw = BP_OK;
            if (daemon->mode == BP_MODE_SHADER && display->shader) draw = bp_win_shader_draw(display->shader, time_sec);
            else if (daemon->mode == BP_MODE_VIDEO && display->media) {
                bp_win_media_on_tick(display->media);
                draw = bp_win_media_draw(display->media);
            } else if (daemon->mode == BP_MODE_IMAGE) draw = bp_win_image_draw(display);
            if (draw == BP_OK && daemon->mode != BP_MODE_VIDEO) draw = bp_win_display_present(display);
            daemon->render_us += bp_win_now_us() - render_start;
            daemon->frames++;
            if (draw == BP_ERR_DEVICE_LOST) result = bp_win_daemon_apply(daemon);
        }
        ReleaseSRWLockExclusive(&daemon->lock);
    }
    if (daemon->ipc) bp_win_ipc_stop(daemon->ipc);
    for (int i = 0; i < daemon->display_count; i++) bp_win_display_destroy(&daemon->displays[i]);
    bp_win_supervisor_destroy(daemon->supervisor);
    if (daemon->wake_event) CloseHandle(daemon->wake_event);
    if (daemon->mutex) ReleaseMutex(daemon->mutex);
    if (daemon->mutex) CloseHandle(daemon->mutex);
    MFShutdown(); if (com_init) CoUninitialize();
    free(daemon->shader_source); free(daemon->params); free(daemon->ipc);
    DeleteFileA(daemon->lock_path);
    free(daemon);
    return result;
}
