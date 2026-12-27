#ifndef RASTRA_WIN_INTERNAL_H
#define RASTRA_WIN_INTERNAL_H

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif

#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <dxgi1_3.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfobjects.h>
#include <stdbool.h>
#include <stdint.h>

#include "bp_host.h"

// Minimal C ABI for inbox DirectComposition interfaces (dcomp.h is C++-only).
// MSVC lays out overloaded virtual method groups in REVERSE declaration order.
typedef struct BpD2DMatrix3x2 {
    float m11, m12, m21, m22, dx, dy;
} BpD2DMatrix3x2;

typedef struct IDCompositionDevice IDCompositionDevice;
typedef struct IDCompositionTarget IDCompositionTarget;
typedef struct IDCompositionVisual IDCompositionVisual;
typedef struct IDCompositionDeviceVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(IDCompositionDevice *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(IDCompositionDevice *);
    ULONG (STDMETHODCALLTYPE *Release)(IDCompositionDevice *);
    HRESULT (STDMETHODCALLTYPE *Commit)(IDCompositionDevice *);
    HRESULT (STDMETHODCALLTYPE *WaitForCommitCompletion)(IDCompositionDevice *);
    void *GetFrameStatistics;
    HRESULT (STDMETHODCALLTYPE *CreateTargetForHwnd)(IDCompositionDevice *, HWND, BOOL, IDCompositionTarget **);
    HRESULT (STDMETHODCALLTYPE *CreateVisual)(IDCompositionDevice *, IDCompositionVisual **);
} IDCompositionDeviceVtbl;
struct IDCompositionDevice { const IDCompositionDeviceVtbl *lpVtbl; };
typedef struct IDCompositionTargetVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(IDCompositionTarget *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(IDCompositionTarget *);
    ULONG (STDMETHODCALLTYPE *Release)(IDCompositionTarget *);
    HRESULT (STDMETHODCALLTYPE *SetRoot)(IDCompositionTarget *, IDCompositionVisual *);
} IDCompositionTargetVtbl;
struct IDCompositionTarget { const IDCompositionTargetVtbl *lpVtbl; };
typedef struct IDCompositionVisualVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(IDCompositionVisual *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(IDCompositionVisual *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(IDCompositionVisual *);                             // 2
    void *SetOffsetX_animation;                                                            // 3 (overload reversed by MSVC)
    HRESULT (STDMETHODCALLTYPE *SetOffsetX_float)(IDCompositionVisual *, float);           // 4
    void *SetOffsetY_animation;                                                            // 5 (overload reversed by MSVC)
    HRESULT (STDMETHODCALLTYPE *SetOffsetY_float)(IDCompositionVisual *, float);           // 6
    void *SetTransform_transform;                                                          // 7 (overload reversed by MSVC)
    HRESULT (STDMETHODCALLTYPE *SetTransform_matrix)(IDCompositionVisual *, const BpD2DMatrix3x2 *); // 8
    void *SetTransformParent;                                                              // 9
    void *SetEffect;                                                                       // 10
    void *SetBitmapInterpolationMode;                                                      // 11
    void *SetBorderMode;                                                                   // 12
    void *SetClip_clip;                                                                    // 13 (overload reversed by MSVC)
    void *SetClip_rect;                                                                    // 14
    HRESULT (STDMETHODCALLTYPE *SetContent)(IDCompositionVisual *, IUnknown *);            // 15
    HRESULT (STDMETHODCALLTYPE *AddVisual)(IDCompositionVisual *, IDCompositionVisual *, BOOL, IDCompositionVisual *); // 16
} IDCompositionVisualVtbl;
struct IDCompositionVisual { const IDCompositionVisualVtbl *lpVtbl; };
extern const IID IID_IDCompositionDevice;
HRESULT WINAPI DCompositionCreateDevice(IUnknown *dxgi_device, REFIID iid, void **device);
#define IDCompositionDevice_Commit(d) ((d)->lpVtbl->Commit((d)))
#define IDCompositionDevice_CreateTargetForHwnd(d, h, t, out) ((d)->lpVtbl->CreateTargetForHwnd((d), (h), (t), (out)))
#define IDCompositionDevice_CreateVisual(d, out) ((d)->lpVtbl->CreateVisual((d), (out)))
#define IDCompositionTarget_SetRoot(t, v) ((t)->lpVtbl->SetRoot((t), (v)))
#define IDCompositionVisual_SetTransform(v, m) ((v)->lpVtbl->SetTransform_matrix((v), (m)))
#define IDCompositionVisual_SetContent(v, c) ((v)->lpVtbl->SetContent((v), (c)))
#define IDCompositionVisual_AddVisual(p, c, above, ref) ((p)->lpVtbl->AddVisual((p), (c), (above), (ref)))
#define IDCompositionTarget_Release(t) IUnknown_Release((IUnknown *)(t))
#define IDCompositionVisual_Release(v) IUnknown_Release((IUnknown *)(v))
#define IDCompositionDevice_Release(d) IUnknown_Release((IUnknown *)(d))

#define BP_WIN_MAX_MONITORS 16
#define BP_WIN_MAX_PATH 1024
#define BP_WIN_IPC_TIMEOUT_MS 15000
#define BP_WIN_MAX_TEXTURE_DIM 16384u

typedef struct BpWinDaemon BpWinDaemon;
typedef struct BpWinDisplay BpWinDisplay;
typedef struct BpWinShaderRenderer BpWinShaderRenderer;
typedef struct BpWinMediaRenderer BpWinMediaRenderer;
typedef struct BpWinSceneRenderer BpWinSceneRenderer;
typedef struct BpWinWeb BpWinWeb;
typedef struct BpWinFx BpWinFx;
typedef struct BpWinIpcServer BpWinIpcServer;
typedef struct BpWinTransitionState {
    uint32_t kind;
    uint32_t duration_ms;
    uint32_t flywheel_ms;
    uint64_t started_us;
    uint64_t paused_us;
} BpWinTransitionState;
typedef struct BpWinIpcOp { OVERLAPPED ov; } BpWinIpcOp;

typedef struct BpWinIpcCall {
    LONG refs;
    HANDLE done_event;
    uint8_t *line;
    size_t line_len;
    uint8_t *response;
    bool owns_response;
    size_t response_cap;
    size_t response_len;
    BpErr result;
} BpWinIpcCall;

typedef struct BpWinMonitorList {
    BpMonitorInfo items[BP_WIN_MAX_MONITORS];
    int32_t count;
} BpWinMonitorList;

// Exactly 32 bytes, cbuffer Frame : register(b0).
typedef struct BpShaderFrame {
    float res_x, res_y, time, dpr, ptr_x, ptr_y, seed, pad;
} BpShaderFrame;
_Static_assert(sizeof(BpShaderFrame) == 32, "BpShaderFrame ABI");

struct BpWinDisplay {
    BpMonitorInfo monitor;
    HWND hwnd;
    HBITMAP dib;
    void *dib_bits;
    BpWinDisplay *after_transition;
    bool paint_failed;
    float presented_time;
    IDCompositionDevice *dcomp;
    IDCompositionTarget *dcomp_target;
    IDCompositionVisual *visual;
    IDXGISwapChain1 *swapchain;
    HANDLE frame_latency_waiter;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11RenderTargetView *rtv;
    ID3D11RasterizerState *rasterizer;
    ID3D11Texture2D *image;
    ID3D11Texture2D *transition_snapshot;
    bool transition_capture;
    float transition_progress;
    uint32_t transition_kind;
    ID3D11ShaderResourceView *image_srv;
    ID3D11SamplerState *sampler;
    ID3D11Texture2D *fx_rt_tex;
    ID3D11RenderTargetView *fx_rt;
    ID3D11ShaderResourceView *fx_rt_srv;
    BpWinFx *fx;
    UINT width;
    UINT height;
    int32_t scale_mode;
    float render_scale;
    bool paused;
    bool device_lost;
    bool image_dirty;
    bool animated;
    BpWinShaderRenderer *shader;
    BpWinMediaRenderer *media;
    BpWinSceneRenderer *scene;
    BpWinWeb *web;
    char web_url[BP_WIN_MAX_PATH];
};

struct BpWinDaemon {
    SRWLOCK lock;
    BpWinDisplay displays[BP_WIN_MAX_MONITORS];
    int32_t display_count;
    int32_t mode;
    char target_display[128];
    char active_target[BP_WIN_MAX_PATH];
    char *shader_source;
    size_t shader_len;
    uint8_t *params;
    size_t params_len;
    char *fx_source;
    size_t fx_len;
    uint8_t *fx_params;
    size_t fx_params_len;
    int32_t scale_mode;
    int32_t fps_limit;
    float render_scale;
    bool auto_scale;
    int32_t volume;
    bool muted;
    bool pause_fs;
    bool pause_bat;
    bool manual_paused;
    bool tray_enabled;
    bool stopping;
    bool need_reattach;
    bool need_sync;
    bool need_policy;
    HWND supervisor;
    WNDPROC supervisor_proc;
    HANDLE power_notify;
    HANDLE frame_timer;
    HWINEVENTHOOK foreground_hook;
    BpWinTransitionState transition;
    HANDLE mutex;
    HANDLE wake_event;
    BpWinIpcServer *ipc;
    BpWinIpcCall *pending_ipc;
    uint64_t start_us;
    uint64_t frames;
    uint64_t display_epoch;
    uint64_t render_us;
    uint32_t last_switch_ms;
    char pipe_path[256];
    char lock_path[BP_WIN_MAX_PATH];
};

struct BpWinIpcServer {
    BpWinDaemon *daemon;
    SRWLOCK pipe_lock;
    HANDLE pipe;
    HANDLE thread;
    HANDLE stop_event;
    HANDLE ready_event;
    uint8_t *request;
    size_t request_cap;
    uint8_t *response;
    bool running;
};

// Persistent shared graphics device, preview ring, tray, transition and HTTP.
HRESULT bp_win_shared_device(ID3D11Device **device, ID3D11DeviceContext **context, bool video);
void bp_win_shared_device_release(ID3D11Device *device);
void bp_win_device_trim(void);
void bp_win_display_set_animated(BpWinDisplay *display, bool animated);
BpErr bp_win_transition_capture(BpWinDisplay *d, const BpWinDisplay *old, uint32_t kind);
BpErr bp_win_transition_draw(BpWinDisplay *display);
bool bp_win_transition_ready(BpWinDaemon *daemon);
void bp_win_transition_defaults(BpWinDaemon *daemon);
BpErr bp_win_tray_set(BpWinDaemon *daemon, bool enabled);
bool bp_win_tray_should_enable(void);
void bp_win_tray_destroy(BpWinDaemon *daemon);

// Shared utilities and query APIs.
BpErr bp_win_err_to_bp(DWORD err);
const char *bp_win_err_code(BpErr err);
wchar_t *bp_win_utf8_to_wide(const char *src);
void bp_win_copy_cstr(char *dst, size_t cap, const char *src);
void bp_win_json_escape(char *dst, size_t cap, const char *src);
uint64_t bp_win_now_us(void);
uint64_t bp_win_process_start_us(HANDLE process);
BpErr bp_win_default_pipe_path(char *out, size_t cap);
BpErr bp_win_default_lock_path(char *out, size_t cap);
void bp_win_collect_monitors(BpWinMonitorList *out);
bool bp_win_write_png_rgba(const uint8_t *rgba, int32_t width, int32_t height, const char *path);
BpErr bp_win_load_image_rgba(const char *path, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height);
BpErr bp_win_load_image_rgba_bounded(const char *path, uint64_t max_bytes, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height);

// DirectComposition surface lifecycle and desktop attachment.
HWND bp_win_supervisor_create(BpWinDaemon *daemon);
void bp_win_supervisor_destroy(HWND supervisor);
BpErr bp_win_display_create(BpWinDisplay *display, const BpMonitorInfo *monitor, float render_scale, int32_t scale_mode, bool video);
void bp_win_display_destroy(BpWinDisplay *display);
BpErr bp_win_display_resize(BpWinDisplay *display, float render_scale);
BpErr bp_win_display_present(BpWinDisplay *display);
void bp_win_display_bind_swapchain_root(BpWinDisplay *display);
bool bp_win_display_attach_desktop(BpWinDisplay *display);
bool bp_win_display_recover(BpWinDisplay *display);
LRESULT CALLBACK bp_win_display_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);

// D3D11 renderers (all calls run on [DAEMON-MAIN-THREAD]).
BpErr bp_win_shader_attach(BpWinDisplay *display, const char *source, size_t source_len,
    const uint8_t *params, size_t params_len, BpWinShaderRenderer **out);
void bp_win_shader_destroy(BpWinShaderRenderer *renderer);
BpErr bp_win_shader_update_params(BpWinShaderRenderer *renderer, const uint8_t *params, size_t params_len);
BpErr bp_win_shader_set_image_scale(BpWinShaderRenderer *renderer, int32_t scale_mode);
BpErr bp_win_shader_draw(BpWinShaderRenderer *renderer, float time_sec);
void bp_win_shader_set_paused(BpWinShaderRenderer *renderer, bool paused);
void bp_win_shader_rebind(BpWinShaderRenderer *renderer, BpWinDisplay *display);
BpErr bp_win_image_attach(BpWinDisplay *display, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode);
BpErr bp_win_upload_bc_immutable(BpWinDisplay *display, uint32_t format, const uint8_t *data,
    size_t len, int32_t width, int32_t height);
BpErr bp_win_image_draw(BpWinDisplay *display);
BpErr bp_win_image_draw_time(BpWinDisplay *display, float time_sec);
void bp_win_image_clear(BpWinDisplay *display);
BpErr bp_win_display_tick(BpWinDisplay *display, float time_sec);
ID3DBlob *bp_win_compile_blob(const char *source, size_t len, const char *entry, const char *profile);

BpErr bp_win_fx_attach(BpWinDisplay *display, const char *source, size_t len,
    const uint8_t *params, size_t params_len);
BpErr bp_win_fx_update_params(BpWinDisplay *display, const uint8_t *params, size_t params_len);
bool bp_win_fx_is_active(const BpWinFx *fx);
bool bp_win_fx_has_grain(const BpWinFx *fx);
BpErr bp_win_fx_draw(BpWinDisplay *display, ID3D11ShaderResourceView *input, float time_sec);
BpErr bp_win_fx_ensure_rt(BpWinDisplay *display);
void bp_win_fx_clear(BpWinDisplay *display);

// IMFMediaEngineEx renderer.
BpErr bp_win_media_attach(BpWinDisplay *display, const char *path, int32_t scale_mode,
    int32_t volume, bool muted, BpWinMediaRenderer **out);
void bp_win_media_destroy(BpWinMediaRenderer *renderer);
BpErr bp_win_media_set_audio(BpWinMediaRenderer *renderer, int32_t volume, bool muted);
BpErr bp_win_media_set_paused(BpWinMediaRenderer *renderer, bool paused);
BpErr bp_win_media_update_layout(BpWinMediaRenderer *renderer, int32_t scale_mode);
bool bp_win_media_frame_server(const BpWinMediaRenderer *renderer);
BpErr bp_win_media_draw(BpWinMediaRenderer *renderer, float time_sec, bool *out_drawn);
void bp_win_media_on_tick(BpWinMediaRenderer *renderer);
void bp_win_media_rebind(BpWinMediaRenderer *renderer, BpWinDisplay *display);
BpErr bp_win_media_prime(BpWinMediaRenderer *media);

// D3D11 layered scene compositor and dynamic WebView2 STA host.
BpErr bp_win_scene_attach(BpWinDisplay *display, const char *path, BpWinSceneRenderer **out);
BpErr bp_win_scene_draw(BpWinSceneRenderer *renderer, float time_sec);
void bp_win_scene_rebind(BpWinSceneRenderer *renderer, BpWinDisplay *display);
void bp_win_scene_destroy(BpWinSceneRenderer *renderer);
bool bp_win_web_available(void);
BpErr bp_win_web_attach(BpWinDisplay *display, const char *url, const char *props, BpWinWeb **out);
BpErr bp_win_web_update(BpWinWeb *web, const char *props, bool paused);
void bp_win_web_rebind(BpWinWeb *web, BpWinDisplay *display);
void bp_win_web_destroy(BpWinWeb *web);
BpErr bp_win_render_scene_png(const char *path, const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len, float time_sec, int32_t width, int32_t height,
    const char *out_png_path);

// IPC server, client helpers, and JSON request handler.
BpErr bp_win_ipc_err(DWORD err);
wchar_t *bp_win_pipe_wide(const char *path);
BpWinIpcOp *bp_win_op_new(void);
void bp_win_op_reset(BpWinIpcOp *op);
void bp_win_op_free(BpWinIpcOp *op);
BpErr bp_win_op_wait(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, DWORD timeout_ms, DWORD *bytes);
BpErr bp_win_write_all(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, uint64_t deadline,
    const uint8_t *data, size_t len);
BpErr bp_win_ipc_start(BpWinIpcServer *server, BpWinDaemon *daemon);
void bp_win_ipc_stop(BpWinIpcServer *server);
void bp_win_ipc_call_release(BpWinIpcCall *call);
BpErr bp_win_daemon_handle_request(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len);

// Daemon helpers.
BpErr bp_win_daemon_sync_displays(BpWinDaemon *daemon);
BpErr bp_win_daemon_apply(BpWinDaemon *daemon);
void bp_win_daemon_refresh_pause(BpWinDaemon *daemon);
const char *bp_win_mode_name(int32_t mode);

#endif
