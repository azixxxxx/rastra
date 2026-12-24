#ifndef BLOODPAPER_HOST_H
#define BLOODPAPER_HOST_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// =============================================================================
// Bloodpaper Host FFI ABI v2 (ADR-0005)
//
// Thread-affinity contract (every declaration below carries one tag):
//   [GUI-SAFE]             Safe to call from GUI / CLI process; MUST NEVER
//                          mutate [NSApp delegate] or invoke [NSApp run].
//   [DAEMON-MAIN-THREAD]   Must run on the dedicated daemon OS main thread
//                          (desktop windows, IPC server, AVPlayer, WKWebView).
//   [DAEMON-RENDER-THREAD] Executed exclusively on the CAMetalDisplayLink
//                          render thread; MUST NEVER touch AppKit APIs and
//                          reads only atomic/locked parameter snapshots.
// =============================================================================

#define BP_HOST_ABI_VERSION 2u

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

// Daemon active renderer mode constants.
#define BP_MODE_IDLE   0
#define BP_MODE_SHADER 1
#define BP_MODE_VIDEO  2
#define BP_MODE_WEB    3
#define BP_MODE_IMAGE  4
#define BP_MODE_SCENE  5

// Capability bitmask returned by bp_host_caps().
#define BP_CAP_LIVE_SHADERS   (1ULL << 0)
#define BP_CAP_VIDEO_LOOP     (1ULL << 1)
#define BP_CAP_WEBVIEW        (1ULL << 2)
#define BP_CAP_GPU_COMPOSITOR (1ULL << 3)
#define BP_CAP_DISPLAY_LINK   (1ULL << 4)
#define BP_CAP_IPC_NATIVE     (1ULL << 5)
#define BP_CAP_OFFSCREEN_GPU  (1ULL << 6)

// Typed error codes (int32_t); native layers map OS errors into BpErr.
typedef int32_t BpErr;

#define BP_OK                 ((BpErr)0)
#define BP_ERR_INVALID_ARG    ((BpErr)-1)
#define BP_ERR_UNSUPPORTED    ((BpErr)-2)
#define BP_ERR_NOT_FOUND      ((BpErr)-3)
#define BP_ERR_PERMISSION     ((BpErr)-4)
#define BP_ERR_IO             ((BpErr)-5)
#define BP_ERR_COMPILE_FAILED ((BpErr)-6)
#define BP_ERR_DEVICE_LOST    ((BpErr)-7)
#define BP_ERR_IPC_BUSY       ((BpErr)-8)
#define BP_ERR_IPC_DISCONNECT ((BpErr)-9)
#define BP_ERR_INTERNAL       ((BpErr)-10)

_Static_assert(sizeof(BpErr) == 4, "BpErr must be 32-bit signed integer");

// Shared ABI v2 structs verified against host/abi_types.blood (@repr(C, nopad) @derive(abi.C)).
typedef struct BpMonitorInfo {
    int32_t index;
    int32_t x;
    int32_t y;
    int32_t width;
    int32_t height;
    int32_t scale_milli; // 2000 for 2.0x Retina / 200% DPI
    int32_t is_primary;
    char    name[128];
    char    display_id[128]; // macOS CGDisplay UUID (or "cg-<id>"); Win device path
} BpMonitorInfo;

_Static_assert(sizeof(BpMonitorInfo) == 284, "BpMonitorInfo must be 284 bytes with zero padding");
_Static_assert(offsetof(BpMonitorInfo, index) == 0, "BpMonitorInfo.index offset");
_Static_assert(offsetof(BpMonitorInfo, x) == 4, "BpMonitorInfo.x offset");
_Static_assert(offsetof(BpMonitorInfo, y) == 8, "BpMonitorInfo.y offset");
_Static_assert(offsetof(BpMonitorInfo, width) == 12, "BpMonitorInfo.width offset");
_Static_assert(offsetof(BpMonitorInfo, height) == 16, "BpMonitorInfo.height offset");
_Static_assert(offsetof(BpMonitorInfo, scale_milli) == 20, "BpMonitorInfo.scale_milli offset");
_Static_assert(offsetof(BpMonitorInfo, is_primary) == 24, "BpMonitorInfo.is_primary offset");
_Static_assert(offsetof(BpMonitorInfo, name) == 28, "BpMonitorInfo.name offset");
_Static_assert(offsetof(BpMonitorInfo, display_id) == 156, "BpMonitorInfo.display_id offset");

typedef struct BpHostStatus {
    int64_t  pid;
    int64_t  start_us;
    uint32_t abi_version;
    int32_t  paused;
    float    render_scale;
    int32_t  monitor_count;
    char     renderer[128];
} BpHostStatus;

_Static_assert(sizeof(BpHostStatus) == 160, "BpHostStatus must be 160 bytes with zero padding");
_Static_assert(offsetof(BpHostStatus, pid) == 0, "BpHostStatus.pid offset");
_Static_assert(offsetof(BpHostStatus, start_us) == 8, "BpHostStatus.start_us offset");
_Static_assert(offsetof(BpHostStatus, abi_version) == 16, "BpHostStatus.abi_version offset");
_Static_assert(offsetof(BpHostStatus, paused) == 20, "BpHostStatus.paused offset");
_Static_assert(offsetof(BpHostStatus, render_scale) == 24, "BpHostStatus.render_scale offset");
_Static_assert(offsetof(BpHostStatus, monitor_count) == 28, "BpHostStatus.monitor_count offset");
_Static_assert(offsetof(BpHostStatus, renderer) == 32, "BpHostStatus.renderer offset");

// Maximum NDJSON IPC wire frame payload (1 MiB, excluding trailing '\n').
#define BP_IPC_MAX_FRAME_BYTES (1024u * 1024u)

// -----------------------------------------------------------------------------
// Query & capability APIs [GUI-SAFE]
// -----------------------------------------------------------------------------

// [GUI-SAFE] Return platform capability bitmask (BP_CAP_*).
uint64_t bp_host_caps(void);

// [GUI-SAFE] Return platform OS ID matching std.os.Os (BP_OS_*).
int32_t bp_host_platform_os(void);

// [GUI-SAFE] Return number of attached displays (>= 0).
int32_t bp_host_monitor_count(void);

// [GUI-SAFE] Fill BpMonitorInfo for display `index`. Returns BP_OK or BpErr.
BpErr bp_host_monitor_info(int32_t index, BpMonitorInfo *out);

// [GUI-SAFE] Return 1 if any display has a fullscreen window, else 0.
int32_t bp_host_is_fullscreen_active(void);

// [GUI-SAFE] Return 1 if running on battery power (split from low-power mode), else 0.
int32_t bp_host_is_on_battery(void);

// [GUI-SAFE] Return 1 if OS Low Power / Energy Saver mode is enabled, else 0.
int32_t bp_host_is_low_power_mode(void);

// [GUI-SAFE] Write current executable path into out_buf. Returns byte length (>= 0) or BpErr (< 0).
int32_t bp_host_current_exe_path(uint8_t *out_buf, size_t out_cap);

// -----------------------------------------------------------------------------
// Offscreen rendering & PNG helpers [GUI-SAFE]
// -----------------------------------------------------------------------------

// [GUI-SAFE] Render one offscreen Metal shader frame and write RGBA PNG.
BpErr bp_host_render_shader_png(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        width,
    int32_t        height,
    float          time_sec,
    const char    *out_png_path
);

// [GUI-SAFE] Encode straight-alpha RGBA8 buffer to PNG file.
BpErr bp_host_save_rgba_png(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    const char    *out_png_path
);

// [GUI-SAFE] Run the GPU Effects post-pass (MSL 3.x / HLSL SM 5.0 source `fx_src`) over a
// straight-alpha RGBA8 image with the locked 64-byte `FxParams` uniform and write a PNG.
// Additive ABI v2 helper (ADR-0006); never mutates AppKit state or [NSApp run].
BpErr bp_host_render_image_fx_png(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    const char    *fx_src,
    size_t         fx_len,
    const uint8_t *fx_params,
    size_t         fx_params_len,
    float          time_sec,
    const char    *out_png_path
);

// -----------------------------------------------------------------------------
// IPC client & process lifecycle [GUI-SAFE]
// -----------------------------------------------------------------------------

// [GUI-SAFE] Send one NDJSON request over native IPC (2s timeout) and read reply.
// Writes exact response byte length to *out_resp_len (<= resp_cap). Returns BpErr.
BpErr bp_host_ipc_request(
    const char    *socket_path,
    const uint8_t *req_bytes,
    size_t         req_len,
    uint8_t       *resp_buf,
    size_t         resp_cap,
    size_t        *out_resp_len
);

// [GUI-SAFE] Spawn detached `bloodpaper daemon --socket <socket_path>` and wait up to 2s for readiness.
BpErr bp_host_ipc_spawn_daemon(
    const char *exe_path,
    const char *socket_path
);

// [GUI-SAFE] Emergency stop (`stop --force`): verifies BOTH canonical executable path AND
// kernel process start time (microseconds since Unix epoch) before signalling.
BpErr bp_host_force_stop(
    int64_t     pid,
    const char *expected_exe,
    int64_t     expected_start_us
);

// [GUI-SAFE] Spawn a detached child process with NUL-separated arguments.
BpErr bp_host_spawn_detached(
    const char *exe_path,
    const char *args_nul_sep,
    size_t      args_len,
    int64_t    *out_pid
);

// [GUI-SAFE] Legacy PID stop (canonical executable path check + SIGTERM/TerminateProcess).
BpErr bp_host_terminate_pid(int64_t pid);

// -----------------------------------------------------------------------------
// Persistent daemon & desktop wallpaper runners [DAEMON-MAIN-THREAD]
// -----------------------------------------------------------------------------

// [DAEMON-MAIN-THREAD] Run the persistent single-instance wallpaper daemon event loop.
// Acquires flock lock, serves NDJSON IPC on socket_path (default if NULL/empty),
// manages all monitors & hybrid pause policy, exits after duration_sec if > 0.
BpErr bp_host_run_daemon(
    const char *socket_path,
    int32_t     duration_sec
);

// [DAEMON-MAIN-THREAD] Direct single-mode video runner (non-daemon CLI playback).
BpErr bp_host_run_video(
    const char *path,
    int32_t     monitor_idx,
    int32_t     scale_mode,
    int32_t     volume,
    int32_t     muted,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
);

// [DAEMON-MAIN-THREAD] Direct single-mode Metal shader runner (uses CAMetalDisplayLink on macOS 15+).
// Internal display-link callback runs on [DAEMON-RENDER-THREAD].
BpErr bp_host_run_shader_msl(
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

// [DAEMON-MAIN-THREAD] Direct single-mode WebView runner.
BpErr bp_host_run_web(
    const char *url_or_path,
    const char *props_json,
    int32_t     monitor_idx,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
);

// [DAEMON-MAIN-THREAD] Direct single-mode static RGBA image runner.
BpErr bp_host_run_rgba_image(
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
