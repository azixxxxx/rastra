#ifndef BLOODPAPER_HOST_H
#define BLOODPAPER_HOST_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Platform identifiers aligned with Blood std.os.Os.
#define BP_OS_UNKNOWN (-1)
#define BP_OS_LINUX   0
#define BP_OS_MACOS   1
#define BP_OS_WINDOWS 2
#define BP_OS_WASM    3

// Scale mode constants matching Bloodpaper's ScaleMode enum.
#define BP_SCALE_FILL    0
#define BP_SCALE_FIT     1
#define BP_SCALE_STRETCH 2

typedef struct BpMonitorInfo {
    int32_t index;
    int32_t x;
    int32_t y;
    int32_t width;
    int32_t height;
    int32_t scale_milli; // 2000 for 2.0x Retina / 200% DPI
    int32_t is_primary;
    char    name[128];
} BpMonitorInfo;

// Query APIs (must NEVER hijack NSApp.delegate or call [NSApp run] on macOS).
int32_t bp_host_platform_os(void);
int32_t bp_host_monitor_count(void);
int32_t bp_host_monitor_info(int32_t index, BpMonitorInfo *out);
int32_t bp_host_is_fullscreen_active(void);
int32_t bp_host_is_on_battery(void);
int32_t bp_host_current_exe_path(uint8_t *out_buf, size_t out_cap);

// Offscreen rendering & PNG helpers (safe inside GUI process).
int32_t bp_host_render_shader_png(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        width,
    int32_t        height,
    float          time_sec,
    const char    *out_png_path
);
int32_t bp_host_save_rgba_png(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    const char    *out_png_path
);

// Process lifecycle helpers.
int32_t bp_host_spawn_detached(
    const char *exe_path,
    const char *args_nul_sep,
    size_t      args_len,
    int64_t    *out_pid
);
int32_t bp_host_terminate_pid(int64_t pid);

// Desktop wallpaper runners (executed in the dedicated wallpaper process).
int32_t bp_host_run_video(
    const char *path,
    int32_t     monitor_idx,
    int32_t     scale_mode,
    int32_t     volume,
    int32_t     muted,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
);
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
);
int32_t bp_host_run_web(
    const char *url_or_path,
    const char *props_json,
    int32_t     monitor_idx,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
);
int32_t bp_host_run_rgba_image(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    int32_t        monitor_idx,
    int32_t        scale_mode,
    int32_t        duration_sec
);

#ifdef __cplusplus
}
#endif

#endif // BLOODPAPER_HOST_H
