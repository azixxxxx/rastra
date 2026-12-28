#ifndef RASTRA_MAC_INTERNAL_H
#define RASTRA_MAC_INTERNAL_H

#if !__has_feature(objc_arc)
#error "macOS native sources require -fobjc-arc"
#endif

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import <QuartzCore/CAMetalDisplayLink.h>
#import <QuartzCore/CATransaction.h>

#include <dispatch/dispatch.h>
#include <errno.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

#include "bp_host.h"

#define BP_IPC_TIMEOUT_MS 2000

// 32-byte Frame uniform layout matching pkg/shader (`[[buffer(0)]]`).
typedef struct BpShaderFrame {
    float res_x;
    float res_y;
    float time;
    float dpr;
    float ptr_x;
    float ptr_y;
    float seed;
    float pad;
} BpShaderFrame;

_Static_assert(sizeof(BpShaderFrame) == 32, "BpShaderFrame must match WGSL/MSL 32-byte Frame");

@interface BpWallpaperWindow : NSWindow
@property (nonatomic, copy) NSString *bpDisplayId;
@property (nonatomic, assign) BOOL bpEverVisible;
@end

@class BpMetalRenderer;
@class BpMediaRenderer;
@class BpMediaTarget;
@class BpMacFxState;
@class BpMacScene;
@class BpIpcServer;
@class AVQueuePlayer;
@class AVPlayerLooper;
@class AVPlayerLayer;
@class WKWebView;
@protocol WKNavigationDelegate;
@protocol WKUIDelegate;

// Persistent daemon state owned exclusively on [DAEMON-MAIN-THREAD].
@interface BpDaemonState : NSObject
@property (nonatomic, strong) NSMutableDictionary<NSString *, BpWallpaperWindow *> *windowsByDisplay;
@property (nonatomic, strong) NSMutableArray<BpWallpaperWindow *> *retiredWindows;
@property (nonatomic, strong) BpMetalRenderer *metalRenderer;
@property (nonatomic, strong) BpMediaRenderer *mediaRenderer;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, assign) int32_t mode;
@property (nonatomic, copy) NSString *activeTarget;
@property (nonatomic, copy) NSString *targetDisplay;
@property (nonatomic, copy) NSString *activeMsl;
@property (nonatomic, strong) NSData *activeParams;
@property (nonatomic, copy) NSString *activeFxMsl;
@property (nonatomic, strong) NSData *activeFxParams;
@property (nonatomic, strong) NSDictionary *activeParamsMap;
@property (nonatomic, copy) NSString *activeWebProps;
@property (nonatomic, assign) int32_t scaleMode;
@property (nonatomic, assign) int32_t fpsLimit;
@property (nonatomic, assign) float renderScale;
@property (nonatomic, assign) int32_t volume;
@property (nonatomic, assign) BOOL muted;
@property (nonatomic, assign) BOOL pauseFs;
@property (nonatomic, assign) BOOL pauseBat;
@property (nonatomic, assign) BOOL manualPaused;
@property (nonatomic, assign) BOOL systemSleeping;
@property (nonatomic, assign) BOOL screenSleeping;
@property (nonatomic, assign) BOOL screenLocked;
@property (nonatomic, assign) uint64_t startTimeNs;
@property (nonatomic, assign) uint32_t lastSwitchMs;
@property (nonatomic, assign) uint32_t transitionKind;
@property (nonatomic, assign) uint32_t transitionMs;
@property (nonatomic, assign) uint32_t pauseFlywheelMs;
@property (nonatomic, assign) BOOL trayEnabled;
@property (nonatomic, assign) BOOL stopping;
@end

// bp_mac_query.m
BpErr bp_mac_errno_to_err(int err_num);
const char *bp_mac_err_code_str(BpErr err);
void bp_mac_copy_cstr(char *dst, size_t cap, const char *src);
uint64_t bp_mac_monotonic_ns(void);
uint64_t bp_mac_current_rss_bytes(void);
NSString *bp_mac_screen_display_id(NSScreen *screen);
bool bp_mac_screen_has_fullscreen_window(NSScreen *screen);
bool bp_mac_is_on_battery_only(void);
bool bp_mac_is_low_power_mode(void);
bool bp_mac_write_png_rgba(const uint8_t *rgba, int32_t width, int32_t height, const char *out_path);

// bp_mac_process.m
int64_t bp_mac_proc_start_time_us(pid_t pid);
bool bp_mac_canonical_self_exe(char *out, size_t cap);

// bp_mac_ipc.m & bp_mac_ipc_client.m
NSString *bp_mac_default_socket_path(void);
NSString *bp_mac_resolve_socket_path(const char *socket_path);
NSString *bp_mac_default_lock_path(void);
bool bp_mac_write_all_bounded(int fd, const uint8_t *buf, size_t len, uint64_t deadline_ns);
BpErr bp_mac_lock_acquire(NSString *socket_path, int *out_fd);
void bp_mac_lock_release(int fd);
BpIpcServer *bp_mac_ipc_server_start(const char *socket_path, BpDaemonState *state, BpErr *out_err);
void bp_mac_ipc_server_stop(BpIpcServer *server);

// bp_mac_metal_pso.m & bp_mac_metal.m
MTLCompileOptions *bp_mac_mtl_compile_options(void);
id<MTLCommandQueue> bp_mac_offscreen_queue(id<MTLDevice> device);
void bp_mac_offscreen_release(void);
id<MTLRenderPipelineState> bp_mac_compile_pso(
    id<MTLDevice> device, NSString *msl_src, MTLPixelFormat pixel_format, BpErr *out_err
);
BpMetalRenderer *bp_mac_metal_attach(
    NSArray<BpWallpaperWindow *> *windows, NSString *msl_src, NSData *params,
    int32_t fps_limit, float render_scale, BpErr *out_err
);
void bp_mac_metal_update_params(BpMetalRenderer *renderer, NSData *params);
void bp_mac_metal_set_fx_state(BpMetalRenderer *renderer, BpMacFxState *fx);
void bp_mac_metal_set_fps(BpMetalRenderer *renderer, int32_t fps_limit);
void bp_mac_metal_set_display_paused(BpMetalRenderer *renderer, NSString *display_id, bool paused);
void bp_mac_metal_set_global_paused(BpMetalRenderer *renderer, bool paused);
void bp_mac_metal_resize(BpMetalRenderer *renderer, float render_scale);
void bp_mac_metal_metrics(BpMetalRenderer *renderer, uint64_t *out_frames, uint32_t *out_gpu_us);
void bp_mac_metal_teardown(BpMetalRenderer *renderer);

// bp_mac_fx.m
BpMacFxState *bp_mac_fx_create(BpErr *out_err);
BpErr bp_mac_fx_set_source(BpMacFxState *fx, NSString *source);
BpErr bp_mac_fx_set_params(BpMacFxState *fx, NSData *params);
bool bp_mac_fx_is_active(BpMacFxState *fx);
bool bp_mac_fx_is_static_grain(BpMacFxState *fx);
bool bp_mac_fx_has_any_effect(BpMacFxState *fx);
BpErr bp_mac_parse_fx_json_dict(NSDictionary *obj, NSData *base, NSData **out_params);
void bp_mac_fx_encode(
    BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLTexture> source,
    id<MTLTexture> destination, float time_sec, float dpr, float mouse_x, float mouse_y
);
void bp_mac_fx_teardown(BpMacFxState *fx);

// bp_mac_scene.m
BpMediaRenderer *bp_mac_scene_attach(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, BpMacFxState *fx, BpErr *out_err
);
BpErr bp_mac_scene_render_png(
    NSString *path, int32_t width, int32_t height, float time_sec, BpMacFxState *fx, const char *out_path
);
void bp_mac_scene_set_fx(BpMediaRenderer *renderer, BpMacFxState *fx);

// bp_mac_web.m
BpMediaRenderer *bp_mac_web_attach(
    NSArray<BpWallpaperWindow *> *windows, NSString *url_or_path, NSString *props_json, BpErr *out_err
);
void bp_mac_web_set_props(BpMediaRenderer *renderer, NSString *props_json);
void bp_mac_web_set_paused(WKWebView *web, bool paused);
void bp_mac_web_teardown_target(BpMediaTarget *target);

// bp_mac_media.m
@interface BpMediaTarget : NSObject
@property (nonatomic, copy) NSString *displayId;
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) AVQueuePlayer *player;
@property (nonatomic, strong) AVPlayerLooper *looper;
@property (nonatomic, strong) AVPlayerLayer *playerLayer;
@property (nonatomic, strong) WKWebView *webView;
@property (nonatomic, strong) id<WKNavigationDelegate, WKUIDelegate> webDelegate;
@property (nonatomic, strong) CALayer *imageLayer;
@property (nonatomic, strong) NSTimer *displayLink;
@property (nonatomic, strong) CAMetalLayer *metalLayer;
@property (nonatomic, assign) BOOL displayPaused;
@property (nonatomic, assign) BOOL globalPaused;
@property (nonatomic, assign) BOOL effectivePaused;
@property (nonatomic, assign) float renderScale;
- (void)requestRedraw;
- (void)cleanupResources;
@end

@interface BpMediaRenderer : NSObject
@property (nonatomic, assign) int32_t kind;
@property (nonatomic, strong) NSMutableArray<BpMediaTarget *> *targets;
@end

BpMediaRenderer *bp_mac_media_attach_video(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    int32_t volume, bool muted, BpErr *out_err
);
BpMediaRenderer *bp_mac_media_attach_web(
    NSArray<BpWallpaperWindow *> *windows, NSString *url_or_path, NSString *props_json, BpErr *out_err
);
BpMediaRenderer *bp_mac_media_attach_rgba(
    NSArray<BpWallpaperWindow *> *windows, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode, BpErr *out_err
);
BpMediaRenderer *bp_mac_media_attach_image_file(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode, BpErr *out_err
);
BpMediaRenderer *bp_mac_media_fx_attach_video(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    int32_t volume, bool muted, BpMacFxState *fx, BpErr *out_err
);
BpMediaRenderer *bp_mac_media_fx_attach_image_file(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    BpMacFxState *fx, BpErr *out_err
);
void bp_mac_media_set_fx(BpMediaRenderer *renderer, BpMacFxState *fx);
void bp_mac_media_set_audio(BpMediaRenderer *renderer, int32_t volume, bool muted);
void bp_mac_media_set_web_props(BpMediaRenderer *renderer, NSString *props_json);
void bp_mac_media_set_display_paused(BpMediaRenderer *renderer, NSString *display_id, bool paused);
void bp_mac_media_set_global_paused(BpMediaRenderer *renderer, bool paused);
void bp_mac_media_set_render_scale(BpMediaRenderer *renderer, float render_scale);
void bp_mac_media_teardown(BpMediaRenderer *renderer);

// bp_mac_bc.m
id<MTLTexture> bp_mac_texture_from_compressed(id<MTLDevice> device, const uint8_t *blocks, size_t length,
    uint32_t width, uint32_t height, uint32_t block_format);

// bp_mac_metal_swap.m
BpErr bp_mac_metal_swap_shader(BpMetalRenderer *renderer, NSString *source);
BpErr bp_mac_metal_snapshot(BpMetalRenderer *renderer, NSString *display_id, id<MTLTexture> destination);

// bp_mac_preview.m
BpErr bp_host_render_preview_rgba(
    const char *shader_src, size_t shader_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, uint32_t slot,
    uint8_t *out_rgba, size_t out_cap, size_t *out_len
);
void bp_host_preview_release(void);
BpErr bp_host_decode_scaled_rgba(
    const char *path, uint32_t max_width, uint32_t max_height,
    uint8_t **out_rgba, size_t *out_len, int32_t *out_width, int32_t *out_height
);
void bp_host_free(void *ptr);

// bp_mac_http.m
BpErr bp_host_http_download(
    const char *url, const char *dest_path, uint64_t max_bytes, uint32_t timeout_ms,
    const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded
);

// bp_mac_tray.m
void bp_mac_tray_app_ready(BpDaemonState *state, NSString *socket_path);
int32_t bp_mac_tray_should_enable(void);
id bp_mac_tray_target(void);
void bp_mac_tray_shutdown(void);
BpErr bp_host_open_file_dialog(const char *title, const char *extensions_csv, char *out_path, size_t out_cap);
void bp_host_haptic_tick(void);
int32_t bp_host_prefers_reduced_motion(void);
BpErr bp_host_daemon_set_tray_enabled(int32_t enabled);
BpErr bp_host_daemon_set_transition(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms);

// bp_mac_transition.m
void bp_mac_transition_get_policy(uint32_t *kind, uint32_t *duration_ms, uint32_t *flywheel_ms);
void bp_mac_transition_configure(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms);
void bp_mac_transition_begin(BpDaemonState *state, NSArray<BpWallpaperWindow *> *windows);
void bp_mac_transition_raise(NSArray<BpWallpaperWindow *> *windows);
void bp_mac_transition_end(void);

// bp_mac_runtime.m
bool bp_mac_lazy_load_framework(NSString *name);

// bp_mac_power.m
NSMutableArray *bp_mac_install_policy_observers(BpDaemonState *state);
void bp_mac_remove_policy_observers(NSMutableArray *observers);

// bp_mac_daemon.m & bp_mac_daemon_cmd.m
void bp_mac_setup_app(void);
BpWallpaperWindow *bp_mac_create_desktop_window(NSScreen *screen, NSString *display_id);
NSArray<NSScreen *> *bp_mac_target_screens_by_index(int32_t monitor_idx);
NSArray<NSScreen *> *bp_mac_target_screens_by_id(NSString *display_id);
void bp_mac_post_stop_event(void);
void bp_mac_install_exit_handlers(int32_t duration_sec, NSMutableArray *retain_bag);
void bp_mac_cleanup_exit_handlers(NSMutableArray *retain_bag);
NSArray<BpWallpaperWindow *> *bp_mac_daemon_sync_windows(BpDaemonState *state, NSString *target_display, BOOL *out_topology_changed);
void bp_mac_daemon_refresh_pause(BpDaemonState *state);
BOOL bp_mac_daemon_is_paused(BpDaemonState *state);
void bp_mac_daemon_close_retired_windows(BpDaemonState *state);
BpErr bp_mac_daemon_apply_current(BpDaemonState *state);
NSString *bp_mac_mode_name(int32_t mode);
NSData *bp_mac_daemon_handle_request(BpDaemonState *state, NSData *line_data);
// bp_mac_json.m & bp_mac_daemon_v3.m
NSData *bp_mac_json_ok(id req_id, NSDictionary *data);
NSData *bp_mac_json_err(id req_id, BpErr err, NSString *msg);
NSData *bp_mac_cmd_status(BpDaemonState *state, id reqId);
NSData *bp_mac_cmd_metrics(BpDaemonState *state, id reqId);
BpErr bp_mac_v3_update_fields(BpDaemonState *state, NSDictionary *req);
void bp_mac_v3_restore_fields(BpDaemonState *state, BOOL tray, uint32_t kind, uint32_t duration, uint32_t flywheel);
NSData *bp_mac_daemon_v3_handle(BpDaemonState *state, NSDictionary *req, id reqId, BOOL *handled);

#endif // RASTRA_MAC_INTERNAL_H
