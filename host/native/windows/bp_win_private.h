#ifndef RASTRA_WIN_PRIVATE_H
#define RASTRA_WIN_PRIVATE_H

#include "bp_win_internal.h"

// Shared D3D11 shader renderer struct & helpers across bp_win_d3d11.c / bp_win_image_backend.c / bp_win_fx.c.
struct BpWinShaderRenderer {
    BpWinDisplay *display;
    ID3D11DeviceContext *context;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11Buffer *frame_cb;
    ID3D11Buffer *params_cb;
    size_t params_cap;
    int32_t img_w;
    int32_t img_h;
    uint32_t kind;
};

extern const char bp_transition_hlsl[];
extern const char bp_win_k_image_hlsl[];
size_t bp_win_k_image_hlsl_len(void);
BpErr bp_win_hr(HRESULT hr);
BpErr bp_win_check_device(BpWinDisplay *d);
ID3D11Buffer *bp_win_cbuffer(ID3D11Device *dev, size_t bytes, size_t *out_cap);
BpErr bp_win_set_cb(ID3D11DeviceContext *ctx, ID3D11Buffer *buffer, size_t cap, const void *data, size_t bytes);

// FX offscreen helpers shared with bp_win_d3d11.c.
HRESULT bp_fx_device(ID3D11Device **dev, ID3D11DeviceContext **ctx);
BpErr bp_fx_hr(HRESULT hr);
BpErr bp_win_write_png_atomic(const uint8_t *rgba, int32_t width, int32_t height, const char *out_png_path);

// JSON parsing & Mac/Win-parity status/metrics formatters from bp_win_json_util.c.
const char *bp_json_value(const char *json, const char *key);
bool bp_json_string(const char *json, const char *key, char *out, size_t cap);
char *bp_json_raw_object(const char *json, const char *key, size_t *out_len);
bool bp_json_bool(const char *json, const char *key, bool *out);
int64_t bp_json_int(const char *json, const char *key, int64_t fallback);
float bp_json_float(const char *json, const char *key, float fallback);
uint8_t *bp_json_bytes_key(const char *json, const char *key, size_t *out_len, bool *found, bool *invalid);
uint8_t *bp_json_bytes(const char *json, size_t *out_len, bool *found, bool *invalid);
uint8_t *bp_json_fx(const char *json, const uint8_t *base, size_t base_len, size_t *out_len, bool *found, bool *invalid);
bool bp_json_scale(const char *json, int32_t *out);
void bp_win_format_status_json(BpWinDaemon *daemon, char *out, size_t cap);
void bp_win_format_metrics_json(BpWinDaemon *daemon, char *out, size_t cap);

// Daemon loop & transition lifecycle across separate translation units.
BpErr bp_win_daemon_run_loop(BpWinDaemon *daemon, uint64_t started, int32_t duration_sec);
void bp_win_transition_shutdown(void);
bool bp_win_scene_is_animated(const BpWinSceneRenderer *scene);

// O1 RAM optimization helpers across Windows translation units.
bool bp_win_dll_ready(const wchar_t *name);
bool bp_win_graphics_expire(bool force);
uint64_t bp_win_graphics_expire_wait_ms(void);
void bp_win_trim_working_set(void);
void bp_win_device_trim_dxgi(void);
bool bp_win_compiler_maybe_unload(uint64_t idle_ms);
uint64_t bp_win_compiler_unload_wait_ms(uint64_t idle_ms);
void bp_win_fx_release_rt(BpWinDisplay *d);
BpErr bp_win_load_image_rgba_scaled(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height);
bool bp_win_image_cache_stat(const char *path, uint64_t *out_size, uint64_t *out_mtime);
bool bp_win_image_cache_get(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height);
void bp_win_image_cache_put(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint64_t expected_size, uint64_t expected_mtime,
    const uint8_t *pixels, int32_t width, int32_t height);
void bp_win_image_cache_trim(void);

#define BP_WIN_SYNC_DEBOUNCE_US 150000ULL
#define BP_WIN_POLICY_DEBOUNCE_US 150000ULL

bool bp_win_monitor_is_occluded(HMONITOR mon, HWND ignore_hwnd);
bool bp_win_any_monitor_occluded(HWND ignore_hwnd);
void bp_win_occlusion_hooks_install(BpWinDaemon *daemon);
void bp_win_occlusion_hooks_uninstall(BpWinDaemon *daemon);

bool bp_win_desktop_probe_readonly(HWND *out_parent, HWND *out_after, bool *out_raised);
bool bp_win_desktop_target(HWND *out_parent, HWND *out_after, bool *out_raised);
bool bp_win_attach_to(HWND hwnd, const BpMonitorInfo *monitor, HWND parent, HWND after, bool raised);
void bp_win_offscreen_host_destroy(void);
bool bp_win_display_set_userdata(BpWinDisplay *d);
bool bp_win_static_dcomp_healthy(const BpWinDisplay *d);
bool bp_win_daemon_check_static_health(BpWinDaemon *daemon);
bool bp_win_daemon_targets_monitor(const BpWinDaemon *daemon, const BpMonitorInfo *monitor);
bool bp_win_daemon_topology_healthy(BpWinDaemon *daemon);
HRESULT bp_win_create_dcomp_device(IUnknown *dxgi, IDCompositionDevice **out);
BpErr bp_win_display_window_target(BpWinDisplay *d, const BpMonitorInfo *m, float scale,
    int32_t scale_mode, bool dib, HWND parent, HWND after, bool raised);
BpErr bp_win_display_create_target(BpWinDisplay *d, const BpMonitorInfo *m, float scale,
    int32_t scale_mode, bool video, HWND parent, HWND after, bool raised);
BpErr bp_win_static_readback(BpWinDisplay *gpu, UINT w, UINT h, void *out_bgra);
BpErr bp_win_static_dcomp_create(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu,
    HWND parent, HWND after, bool raised);
BpErr bp_win_static_create_target(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu,
    HWND parent, HWND after, bool raised);
BpErr bp_win_static_create(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu);
void bp_win_static_paint(BpWinDisplay *d);
BpErr bp_win_display_show(BpWinDisplay *d);
void bp_win_static_finish(BpWinDisplay *d);
BpErr bp_win_apply_candidate(BpWinDaemon *live, const BpWinDaemon *cfg, const char *requested);
static inline bool bp_win_display_is_static(const BpWinDisplay *d) {
    return d && (d->dib != NULL || d->static_dcomp);
}
static inline float bp_win_display_dpr(const BpWinDisplay *d) {
    return (d->monitor.scale_milli > 0 ? (float)d->monitor.scale_milli / 1000.0f : 1.0f) *
        (d->render_scale > 0 ? d->render_scale : 1.0f);
}
#endif
