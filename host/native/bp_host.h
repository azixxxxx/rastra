#ifndef RASTRA_HOST_H
#define RASTRA_HOST_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
#define BP_STATIC_ASSERT(cond, msg) static_assert(cond, msg)
extern "C" {
#else
#define BP_STATIC_ASSERT(cond, msg) _Static_assert(cond, msg)
#endif

// =============================================================================
// Rastra Host FFI ABI v3 + additive v3.1 (ADR-0006, ADR-0008, ADR-0009)
//
// Thread-affinity contract (every declaration below carries one tag):
//   [GUI-SAFE]             Safe to call from GUI / CLI worker threads; MUST NEVER
//                          mutate [NSApp delegate] or invoke [NSApp run].
//   [GUI-MAIN-THREAD]      Must run on the AppKit main thread or the Windows COM STA
//                          UI thread; MUST NOT call [NSApp run].
//   [DAEMON-MAIN-THREAD]   Must run on the dedicated daemon OS main thread
//                          (desktop windows, IPC server, AVPlayer, WKWebView).
//   [DAEMON-RENDER-THREAD] Executed exclusively on the CAMetalDisplayLink
//                          render thread; MUST NEVER touch AppKit APIs and
//                          reads only atomic/locked parameter snapshots.
// =============================================================================

#define BP_HOST_ABI_VERSION 3u

// Platform identifiers aligned with Blood std.os.Os.
#define BP_OS_UNKNOWN (-1)
#define BP_OS_LINUX   0
#define BP_OS_MACOS   1
#define BP_OS_WINDOWS 2
#define BP_OS_WASM    3

// Scale mode constants matching Rastra's ScaleMode enum.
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
#define BP_CAP_PREVIEW_RGBA   (1ULL << 7)
#define BP_CAP_SCALED_DECODE  (1ULL << 8)
#define BP_CAP_HTTP_STREAM    (1ULL << 9)
#define BP_CAP_FILE_DIALOG    (1ULL << 10)
#define BP_CAP_HAPTIC         (1ULL << 11)
#define BP_CAP_TRAY           (1ULL << 12)
#define BP_CAP_TRANSITION     (1ULL << 13)

// Desktop transition kinds for bp_host_daemon_set_transition().
#define BP_TRANSITION_NONE 0u
#define BP_TRANSITION_DEW  1u
#define BP_TRANSITION_WIPE 2u
#define BP_TRANSITION_BAYER 3u

#define BP_PREVIEW_SLOTS 2u
#define BP_HOST_MAX_ALLOC_BYTES ((size_t)64u * 1024u * 1024u)
#define BP_HOST_MAX_DOWNLOAD_BYTES (256ULL * 1024ULL * 1024ULL)
#define BP_HOST_MAX_PREVIEW_DIM 4096u
#define BP_HOST_MAX_IMAGE_DIM 16384u
#define BP_HOST_MAX_SHADER_BYTES (1024u * 1024u)
#define BP_HOST_MAX_PARAMS_BYTES 4096u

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
#define BP_ERR_CANCELLED      ((BpErr)-11)
#define BP_ERR_TOO_LARGE      ((BpErr)-12)
#define BP_ERR_TIMEOUT        ((BpErr)-13)
#define BP_ERR_INTEGRITY      ((BpErr)-14)

BP_STATIC_ASSERT(sizeof(BpErr) == 4, "BpErr must be 32-bit signed integer");

// Shared ABI v3 structs verified against crates/bp-host/src/lib.rs.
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

BP_STATIC_ASSERT(sizeof(BpMonitorInfo) == 284, "BpMonitorInfo must be 284 bytes with zero padding");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, index) == 0, "BpMonitorInfo.index offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, x) == 4, "BpMonitorInfo.x offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, y) == 8, "BpMonitorInfo.y offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, width) == 12, "BpMonitorInfo.width offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, height) == 16, "BpMonitorInfo.height offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, scale_milli) == 20, "BpMonitorInfo.scale_milli offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, is_primary) == 24, "BpMonitorInfo.is_primary offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, name) == 28, "BpMonitorInfo.name offset");
BP_STATIC_ASSERT(offsetof(BpMonitorInfo, display_id) == 156, "BpMonitorInfo.display_id offset");

typedef struct BpHostStatus {
    int64_t  pid;
    int64_t  start_us;
    uint32_t abi_version;
    int32_t  paused;
    float    render_scale;
    int32_t  monitor_count;
    char     renderer[128];
} BpHostStatus;

BP_STATIC_ASSERT(sizeof(BpHostStatus) == 160, "BpHostStatus must be 160 bytes with zero padding");
BP_STATIC_ASSERT(offsetof(BpHostStatus, pid) == 0, "BpHostStatus.pid offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, start_us) == 8, "BpHostStatus.start_us offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, abi_version) == 16, "BpHostStatus.abi_version offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, paused) == 20, "BpHostStatus.paused offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, render_scale) == 24, "BpHostStatus.render_scale offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, monitor_count) == 28, "BpHostStatus.monitor_count offset");
BP_STATIC_ASSERT(offsetof(BpHostStatus, renderer) == 32, "BpHostStatus.renderer offset");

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

// [GUI-SAFE] Write NUL-terminated UTF-8 current executable path into out_buf.
// Requires out_buf != NULL, out_cap >= 2, and out_cap <= INT_MAX; returns byte length
// excluding NUL (>= 0), BP_ERR_TOO_LARGE if insufficient, or negative BpErr on failure.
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
// ABI v3 preview, media, dialog & platform helpers
// -----------------------------------------------------------------------------

// [GUI-SAFE] Render one platform-native shader frame (MSL on macOS, HLSL on Windows)
// into a persistent two-slot zero-disk preview ring and synchronously copy the
// requested slot to straight-alpha RGBA8. Calls are serialized internally; the
// output always belongs to this invocation. Entry points are shader_vs/shader_fs,
// with b0 = 32-byte Frame and b1 = params. width/height are 1..4096, shader_len
// <= 1 MiB, params_len <= 4096, time_sec must be finite, slot < BP_PREVIEW_SLOTS,
// and width * height * 4 <= 64 MiB. A dimension change releases old slot textures.
// out_len is mandatory and receives the exact required byte count, including when
// out_cap is too small. Invalid dimensions, source, params, time or slot return
// BP_ERR_INVALID_ARG; out_cap below the required size returns BP_ERR_TOO_LARGE.
BpErr bp_host_render_preview_rgba(
    const char    *shader_src,
    size_t         shader_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        width,
    int32_t        height,
    float          time_sec,
    uint32_t       slot,
    uint8_t       *out_rgba,
    size_t         out_cap,
    size_t        *out_len
);

// [GUI-SAFE] Release persistent preview-ring GPU resources. Safe to call repeatedly.
void bp_host_preview_release(void);

// [GUI-SAFE] Decode a regular image file with ImageIO/WIC, applying EXIF orientation
// and preserving aspect ratio without upscaling. Output is tightly packed
// straight-alpha RGBA8. max_width/max_height are 1..16384 and source dimensions
// above 16384 on either axis are rejected before pixel decode. Output allocation
// is capped at 64 MiB. When out_rgba is NULL, at least one metadata output must be
// non-NULL and no allocation is made. Otherwise out_len/out_width/out_height are
// mandatory. All outputs are cleared on error. Invalid arguments return
// BP_ERR_INVALID_ARG; source or output limits return BP_ERR_TOO_LARGE. Release with
// bp_host_free().
BpErr bp_host_decode_scaled_rgba(
    const char    *path,
    uint32_t       max_width,
    uint32_t       max_height,
    uint8_t      **out_rgba,
    size_t        *out_len,
    int32_t       *out_width,
    int32_t       *out_height
);

// [GUI-SAFE] Release memory returned by bp_host_decode_scaled_rgba(). NULL is a no-op.
void bp_host_free(void *ptr);

// [GUI-SAFE] Blocking background-thread-safe HTTPS downloader. Automatic redirects,
// cookies, credentials and cleartext downgrade are disabled; only HTTP 200 is
// accepted. Non-HTTPS schemes or URL userinfo return BP_ERR_INVALID_ARG. Native
// code rejects localhost and literal loopback/private/link-local destinations;
// crates/bp-catalog remains responsible for host allowlisting and DNS/IP policy.
// max_bytes is 1..256 MiB and counts decoded bytes written to disk. Overflow returns
// BP_ERR_TOO_LARGE; timeout returns BP_ERR_TIMEOUT. expected_sha256 may be NULL;
// when supplied, mismatch returns BP_ERR_INTEGRITY before replacement. out_sha256
// is mandatory; out_downloaded is optional. Both outputs are zeroed on every error.
// timeout_ms == 0 selects 120000 ms. Temporary files are private, exclusive,
// created beside dest_path, and removed on every error.
BpErr bp_host_http_download(
    const char    *url,
    const char    *dest_path,
    uint64_t       max_bytes,
    uint32_t       timeout_ms,
    const uint8_t *expected_sha256,
    uint8_t        out_sha256[32],
    uint64_t      *out_downloaded
);

typedef struct BpHttpHeader {
    const char *name;
    const char *value;
} BpHttpHeader;

typedef struct BpHttpResult {
    BpErr    err_code;
    uint16_t http_status;
    uint32_t retry_after_sec;
    uint64_t bytes_written;
    char     sha256_hex[65];
} BpHttpResult;

BP_STATIC_ASSERT(sizeof(BpHttpHeader) == 16, "BpHttpHeader must be 16 bytes");
BP_STATIC_ASSERT(sizeof(BpHttpResult) == 96, "BpHttpResult must be 96 bytes");
BP_STATIC_ASSERT(offsetof(BpHttpResult, http_status) == 4, "BpHttpResult.http_status offset");
BP_STATIC_ASSERT(offsetof(BpHttpResult, retry_after_sec) == 8, "BpHttpResult.retry_after_sec offset");
BP_STATIC_ASSERT(offsetof(BpHttpResult, bytes_written) == 16, "BpHttpResult.bytes_written offset");
BP_STATIC_ASSERT(offsetof(BpHttpResult, sha256_hex) == 24, "BpHttpResult.sha256_hex offset");

// [GUI-SAFE] Additive ABI v3.1 download with allowlisted headers and HTTP metadata.
// expected_sha256 is 64 hexadecimal characters or NULL. Header names are
// case-insensitive; duplicates, CR/LF/control bytes and unknown names are rejected.
// X-API-Key is accepted only for HTTPS at exact normalized host wallhaven.cc.
// out_result is mandatory and cleared on every call. http_status and retry_after_sec
// are populated for received responses (including 401/403/404/429/5xx); retry_after_sec
// accepts numeric seconds and clamps to 3600. bytes_written and sha256_hex are valid
// only on BP_OK. Redirect policy, SSRF filters, atomic files and caps match the legacy API.
BpErr bp_host_http_download_ex(
    const char *url,
    const char *dest_path,
    uint64_t max_bytes,
    uint32_t timeout_ms,
    const char *expected_sha256,
    const BpHttpHeader *headers,
    uint32_t header_count,
    BpHttpResult *out_result
);

// [GUI-MAIN-THREAD] Show a single-file native open dialog. title may be NULL.
// extensions_csv is NULL/empty or comma-separated ASCII [A-Za-z0-9] tokens without
// dots. out_path is UTF-8 and is cleared on cancel, overflow, or error. Cancel
// returns BP_ERR_CANCELLED; insufficient capacity returns BP_ERR_TOO_LARGE and never
// truncates. Windows uses FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR.
BpErr bp_host_open_file_dialog(
    const char *title,
    const char *extensions_csv,
    char       *out_path,
    size_t      out_cap
);

// [GUI-MAIN-THREAD] Trigger one short platform haptic tick. Windows is a no-op and
// does not set BP_CAP_HAPTIC.
void bp_host_haptic_tick(void);

// [GUI-SAFE] Return 1 when the OS requests reduced motion, else 0.
int32_t bp_host_prefers_reduced_motion(void);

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

// [GUI-SAFE] Spawn detached `rastra daemon --socket <socket_path>` and wait up to 2s for readiness.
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

// [DAEMON-MAIN-THREAD] Enable or disable the daemon-hosted system tray. Valid before
// bp_host_run_daemon() as staged startup configuration, or from its main thread /
// bp-ipc v1 handler while running. Any nonzero value enables the tray. The live IPC
// field is tray: bool, accepted by apply and set_params and returned by status.
// Tray actions launch Studio only through the canonical current executable path.
BpErr bp_host_daemon_set_tray_enabled(int32_t enabled);

// [DAEMON-MAIN-THREAD] Set the sticky default desktop transition policy. Valid
// before bp_host_run_daemon() or from its main thread / bp-ipc v1 handler. Unknown
// kind returns BP_ERR_INVALID_ARG. duration_ms is clamped to 0..350 and
// pause_flywheel_ms to 0..200. Reduced motion is checked at every transition start
// and forces BP_TRANSITION_NONE. Live IPC fields accepted by apply and set_params
// and returned by status are transition: "none"|"dew"|"wipe"|"bayer",
// transition_ms: u32, and pause_flywheel_ms: u32. Millisecond values are clamped;
// unknown transition strings or wrong JSON types return BP_ERR_INVALID_ARG.
BpErr bp_host_daemon_set_transition(
    uint32_t kind,
    uint32_t duration_ms,
    uint32_t pause_flywheel_ms
);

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

#endif // RASTRA_HOST_H
