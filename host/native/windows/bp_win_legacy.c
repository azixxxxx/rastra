#include "bp_win_internal.h"
#include "bp_win_web.c"

#include <stdio.h>
#include <string.h>

static BpErr bp_win_direct_display(int32_t monitor_idx, float render_scale, int32_t scale_mode,
    BpWinDisplay *out, bool *com_init, DPI_AWARENESS_CONTEXT *prev_dpi) {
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
    BpErr err = bp_win_display_create(out, &monitors.items[index], render_scale, scale_mode);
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
    MSG msg;
    while (true) {
        DWORD wait = MsgWaitForMultipleObjectsEx(0, NULL, 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        if (wait == WAIT_FAILED) break;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) goto done;
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        uint64_t now = bp_win_now_us();
        if (duration_sec > 0 && now - started >= (uint64_t)duration_sec * 1000000ULL) break;
        if (now - last_policy >= 1000000ULL) {
            last_policy = now;
            paused = (pause_fs && bp_host_is_fullscreen_active()) ||
                (pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode()));
            if (display->media) bp_win_media_set_paused(display->media, paused);
        }
        uint64_t interval = fps_limit > 0 ? 1000000ULL / (uint64_t)fps_limit : 0;
        if (paused || (interval && now - last < interval)) continue;
        last = now;
        BpErr err = BP_OK;
        if (mode == BP_MODE_SHADER && display->shader) err = bp_win_shader_draw(display->shader, time_sec);
        else if (mode == BP_MODE_VIDEO && display->media) {
            bp_win_media_on_tick(display->media);
            err = bp_win_media_draw(display->media, time_sec, NULL);
        } else if (mode == BP_MODE_IMAGE) err = bp_win_image_draw(display);
        if (err == BP_OK && mode != BP_MODE_VIDEO) err = bp_win_display_present(display);
        time_sec = (float)((now - started) / 1000000.0);
        if (err != BP_OK) return err;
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
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, scale_mode, &display, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    MFStartup(MF_VERSION, MFSTARTUP_FULL);
    err = bp_win_media_attach(&display, path, scale_mode, volume, muted != 0, &display.media);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_VIDEO, 0.0f, 60,
        pause_fs != 0, pause_bat != 0, duration_sec);
    bp_win_display_destroy(&display);
    MFShutdown(); if (com_init) CoUninitialize();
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
    BpErr err = bp_win_direct_display(monitor_idx, 0.75f, BP_SCALE_FILL, &display, &com_init, &prev_dpi);
    if (err != BP_OK) { free(text); return err; }
    err = bp_win_shader_attach(&display, text, source_len, params, params_len, &display.shader);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_SHADER, 0.0f, fps_limit,
        pause_fs != 0, pause_bat != 0, duration_sec);
    free(text);
    bp_win_display_destroy(&display);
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
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, scale_mode, &display, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_image_attach(&display, rgba, rgba_len, width, height, scale_mode);
    if (err == BP_OK) err = bp_win_direct_loop(&display, BP_MODE_IMAGE, 0.0f, 60, false, false, duration_sec);
    bp_win_display_destroy(&display);
    if (com_init) CoUninitialize();
    if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}

BpErr bp_host_run_web(const char *url, const char *props, int32_t monitor_idx,
    int32_t pause_fs, int32_t pause_bat, int32_t duration_sec) {
    if (!url || !*url) return BP_ERR_INVALID_ARG;
    BpWinDisplay display = {0}; bool com_init = false; DPI_AWARENESS_CONTEXT prev_dpi = NULL;
    BpErr err = bp_win_direct_display(monitor_idx, 1.0f, BP_SCALE_FILL, &display, &com_init, &prev_dpi);
    if (err != BP_OK) return err;
    err = bp_win_web_attach(&display, url, props ? props : "{}", &display.web);
    if (err == BP_OK) {
        uint64_t start = bp_win_now_us(); MSG msg;
        while (duration_sec <= 0 || bp_win_now_us() - start < (uint64_t)duration_sec * 1000000ULL) {
            while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
                if (msg.message == WM_QUIT) goto done;
                TranslateMessage(&msg); DispatchMessageW(&msg);
            }
            if (pause_fs && bp_host_is_fullscreen_active()) (void)bp_win_web_update(display.web, props, true);
            else if (pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode()))
                (void)bp_win_web_update(display.web, props, true);
            Sleep(16);
        }
    }
done:
    bp_win_display_destroy(&display);
    if (com_init) CoUninitialize(); if (prev_dpi) SetThreadDpiAwarenessContext(prev_dpi);
    return err;
}
