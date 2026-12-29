#include "bp_win_private.h"

#include <stdio.h>
#include <string.h>

static BpErr bp_win_direct_monitor(int32_t monitor_idx, BpMonitorInfo *monitor,
    bool *com_init, DPI_AWARENESS_CONTEXT *prev_dpi) {
    *com_init = false;
    *prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    BpWinMonitorList monitors;
    bp_win_collect_monitors(&monitors);
    if (!monitors.count) {
        if (*prev_dpi) { SetThreadDpiAwarenessContext(*prev_dpi); *prev_dpi = NULL; }
        return BP_ERR_NOT_FOUND;
    }
    int32_t index = monitor_idx >= 0 && monitor_idx < monitors.count ? monitor_idx : 0;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) {
        if (*prev_dpi) { SetThreadDpiAwarenessContext(*prev_dpi); *prev_dpi = NULL; }
        return BP_ERR_IO;
    }
    *com_init = SUCCEEDED(hr);
    *monitor = monitors.items[index];
    return BP_OK;
}

static BpErr bp_win_direct_display(int32_t monitor_idx, float render_scale, int32_t scale_mode,
    bool video, BpWinDisplay *out, bool *com_init, DPI_AWARENESS_CONTEXT *prev_dpi) {
    BpMonitorInfo monitor;
    BpErr err = bp_win_direct_monitor(monitor_idx, &monitor, com_init, prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_display_create(out, &monitor, render_scale, scale_mode, video);
    if (err != BP_OK) {
        if (*com_init) { CoUninitialize(); *com_init = false; }
        if (*prev_dpi) { SetThreadDpiAwarenessContext(*prev_dpi); *prev_dpi = NULL; }
    }
    return err;
}

static BpErr bp_win_direct_loop(BpWinDisplay *display, int32_t mode, float time_sec,
    int32_t fps_limit, bool pause_fs, bool pause_bat, int32_t duration_sec) {
    uint64_t started = bp_win_now_us(), last = started, last_policy = started;
    bool paused = false;
    BpErr first = BP_OK;
    if (mode == BP_MODE_VIDEO) first = bp_win_media_prime(display->media);
    if (mode == BP_MODE_SHADER) {
        first = bp_win_shader_draw(display->shader, time_sec);
        if (first == BP_OK) first = bp_win_display_present(display);
    }
    if (first == BP_OK) first = bp_win_display_show(display);
    if (first != BP_OK) return first;
    MSG msg;
    while (true) {
        DWORD timeout = 1;
        if (bp_win_display_is_static(display)) {
            uint64_t elapsed = (bp_win_now_us() - started) / 1000ULL;
            uint64_t limit = duration_sec > 0 ? (uint64_t)duration_sec * 1000ULL : UINT64_MAX;
            if (elapsed >= limit) break;
            timeout = limit - elapsed >= INFINITE ? INFINITE - 1 : (DWORD)(limit - elapsed);
        }
        DWORD wait = MsgWaitForMultipleObjectsEx(0, NULL, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        if (wait == WAIT_FAILED) return BP_ERR_IO;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) goto done;
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        if (bp_win_display_is_static(display)) continue;
        if (now - last_policy >= 1000000ULL) {
            last_policy = now;
            paused = (pause_fs && bp_host_is_fullscreen_active()) ||
                (pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode()));
            if (display->media && bp_win_media_set_paused(display->media, paused) != BP_OK) return BP_ERR_IO;
        }
        int32_t clamped_fps = fps_limit <= 0 ? 60 : (fps_limit < 15 ? 15 : (fps_limit > 120 ? 120 : fps_limit));
        uint64_t interval = 1000000ULL / (uint64_t)clamped_fps;
        if (paused || (interval && now - last < interval)) continue;
        last = now;
        BpErr err = BP_OK;
        if (mode == BP_MODE_SHADER && display->shader) err = bp_win_shader_draw(display->shader, time_sec);
        else if (mode == BP_MODE_VIDEO && display->media) {
            bp_win_media_on_tick(display->media);
            err = bp_win_media_draw(display->media, time_sec, NULL);
        }
        if (err == BP_OK && mode != BP_MODE_VIDEO) err = bp_win_display_present(display);
        time_sec = (float)((now - started) / 1000000.0);
        if (err != BP_OK && err != BP_ERR_TIMEOUT) return err;
    }
done:
    return BP_OK;
}

BpErr bp_host_run_video(const char *path, int32_t monitor_idx, int32_t scale_mode, int32_t volume,
    int32_t muted, int32_t pause_fs, int32_t pause_bat, int32_t duration_sec) {
    if (!path || !path[0]) return BP_ERR_INVALID_ARG;
    BpWinDisplay display = {0};
    bool com_init = false;
    DPI_AWARENESS_CONTEXT prev_dpi = NULL;
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, scale_mode, true, &display, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_media_attach(&display, path, scale_mode, volume, muted != 0, &display.media);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_VIDEO, 0.0f, 60,
        pause_fs != 0, pause_bat != 0, duration_sec);
    bp_win_display_destroy(&display);
    bp_win_offscreen_host_destroy();
    if (com_init) CoUninitialize();
    if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}

BpErr bp_host_run_shader_msl(const char *source, size_t source_len, const uint8_t *params,
    size_t params_len, int32_t monitor_idx, int32_t fps_limit, int32_t pause_fs,
    int32_t pause_bat, int32_t duration_sec) {
    if (!source || !source_len || source_len >= BP_IPC_MAX_FRAME_BYTES) return BP_ERR_INVALID_ARG;
    char *text = (char *)malloc(source_len + 1u);
    if (!text) return BP_ERR_INTERNAL;
    memcpy(text, source, source_len); text[source_len] = '\0';
    if (!strstr(text, "shader_vs") || !strstr(text, "shader_fs")) { free(text); return BP_ERR_UNSUPPORTED; }
    BpWinDisplay display = {0};
    bool com_init = false;
    DPI_AWARENESS_CONTEXT prev_dpi = NULL;
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, BP_SCALE_FILL, false, &display, &com_init, &prev_dpi);
    if (err != BP_OK) { free(text); return err; }
    err = bp_win_shader_attach(&display, text, source_len, params, params_len, &display.shader);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_SHADER, 0.0f, fps_limit,
        pause_fs != 0, pause_bat != 0, duration_sec);
    free(text);
    bp_win_display_destroy(&display);
    bp_win_offscreen_host_destroy();
    if (com_init) CoUninitialize();
    if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}

BpErr bp_host_run_rgba_image(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    int32_t monitor_idx, int32_t scale_mode, int32_t duration_sec) {
    if (!rgba || width <= 0 || height <= 0 || (UINT)width > BP_WIN_MAX_TEXTURE_DIM ||
        (UINT)height > BP_WIN_MAX_TEXTURE_DIM || (size_t)height > SIZE_MAX / ((size_t)width * 4u) ||
        rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;
    BpWinDisplay display = {0};
    bool com_init = false;
    DPI_AWARENESS_CONTEXT prev_dpi = NULL;
    if (scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    BpMonitorInfo monitor;
    BpErr err = bp_win_direct_monitor(monitor_idx, &monitor, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_static_create(&display, &monitor, scale_mode, rgba, width, height, NULL);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_IMAGE, 0.0f, 60, false, false, duration_sec);
    bp_win_display_destroy(&display);
    bp_win_offscreen_host_destroy();
    if (com_init) CoUninitialize();
    if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}

BpErr bp_host_run_web(const char *url, const char *props, int32_t monitor_idx,
    int32_t pause_fs, int32_t pause_bat, int32_t duration_sec) {
    if (!url || !*url) return BP_ERR_INVALID_ARG;
    BpWinDisplay display = {0}; bool com_init = false; DPI_AWARENESS_CONTEXT prev_dpi = NULL;
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, BP_SCALE_FILL, false, &display, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_web_attach(&display, url, props ? props : "{}", &display.web);
    if (err == BP_OK) err = bp_win_display_show(&display);
    if (err == BP_OK) {
        uint64_t start = bp_win_now_us(), last_policy = 0; MSG msg;
        while (duration_sec <= 0 || bp_win_now_us() - start < (uint64_t)duration_sec * 1000000ULL) {
            while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
                if (msg.message == WM_QUIT) goto done;
                TranslateMessage(&msg); DispatchMessageW(&msg);
            }
            uint64_t now = bp_win_now_us();
            if (last_policy == 0 || now - last_policy >= 1000000ULL) {
                last_policy = now;
                bool paused = (pause_fs && bp_host_is_fullscreen_active()) ||
                    (pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode()));
                if (bp_win_web_update(display.web, props ? props : "{}", paused) != BP_OK)
                    fprintf(stderr, "rastra: web pause update failed\n");
            }
            Sleep(16);
        }
    }
done:
    bp_win_display_destroy(&display);
    bp_win_offscreen_host_destroy();
    if (com_init) CoUninitialize(); if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}
