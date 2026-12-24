#ifndef BLOODPAPER_WIN_INTERNAL_H
#define BLOODPAPER_WIN_INTERNAL_H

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
#include <d2d1.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfobjects.h>
#include <stdbool.h>
#include <stdint.h>

#include "bp_host.h"

// Minimal C ABI for the inbox DirectComposition interfaces used here.
// The SDK dcomp.h is C++-only because IDCompositionVisual overloads methods.
typedef struct IDCompositionDevice IDCompositionDevice;
typedef struct IDCompositionTarget IDCompositionTarget;
typedef struct IDCompositionVisual IDCompositionVisual;
typedef struct IDCompositionDeviceVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(IDCompositionDevice *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(IDCompositionDevice *);
    ULONG (STDMETHODCALLTYPE *Release)(IDCompositionDevice *);
    HRESULT (STDMETHODCALLTYPE *Commit)(IDCompositionDevice *);
    void *WaitForCommitCompletion;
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
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(IDCompositionVisual *, REFIID, void **);
    ULONG (STDMETHODCALLTYPE *AddRef)(IDCompositionVisual *);
    ULONG (STDMETHODCALLTYPE *Release)(IDCompositionVisual *);
    HRESULT (STDMETHODCALLTYPE *SetOffsetX_float)(IDCompositionVisual *, float);
    void *SetOffsetX_animation, *SetOffsetY_float, *SetOffsetY_animation;
    HRESULT (STDMETHODCALLTYPE *SetTransform_matrix)(IDCompositionVisual *, const D2D_MATRIX_3X2_F *);
    void *SetTransform_transform, *SetTransformParent, *SetEffect;
    void *SetBitmapInterpolationMode, *SetBorderMode, *SetClip_rect, *SetClip_clip;
    HRESULT (STDMETHODCALLTYPE *SetContent)(IDCompositionVisual *, IUnknown *);
    HRESULT (STDMETHODCALLTYPE *AddVisual)(IDCompositionVisual *, IDCompositionVisual *, BOOL, IDCompositionVisual *);
} IDCompositionVisualVtbl;
struct IDCompositionVisual { const IDCompositionVisualVtbl *lpVtbl; };
extern const IID IID_IDCompositionDevice;
HRESULT WINAPI DCompositionCreateDevice(IUnknown *dxgi_device, REFIID iid, void **device);
#define IDCompositionDevice_Commit(d) ((d)->lpVtbl->Commit((d)))
#define IDCompositionDevice_CreateTargetForHwnd(d, h, t, out) ((d)->lpVtbl->CreateTargetForHwnd((d), (h), (t), (out)))
#define IDCompositionDevice_CreateVisual(d, out) ((d)->lpVtbl->CreateVisual((d), (out)))
#define IDCompositionTarget_SetRoot(t, v) ((t)->lpVtbl->SetRoot((t), (v)))
#define IDCompositionVisual_SetContent(v, c) ((v)->lpVtbl->SetContent((v), (c)))
#define IDCompositionVisual_AddVisual(p, c, above, ref) ((p)->lpVtbl->AddVisual((p), (c), (above), (ref)))
#define IDCompositionTarget_Release(t) IUnknown_Release((IUnknown *)(t))
#define IDCompositionVisual_Release(v) IUnknown_Release((IUnknown *)(v))
#define IDCompositionDevice_Release(d) IUnknown_Release((IUnknown *)(d))

#define BP_WIN_MAX_MONITORS 16
#define BP_WIN_MAX_PATH 1024
#define BP_WIN_IPC_TIMEOUT_MS 2000
#define BP_WIN_TIMER_POLICY 101u
#define BP_WIN_TIMER_EXIT 102u
#define BP_WIN_WM_APP_TICK (WM_APP + 1u)

typedef struct BpWinDaemon BpWinDaemon;
typedef struct BpWinDisplay BpWinDisplay;
typedef struct BpWinShaderRenderer BpWinShaderRenderer;
typedef struct BpWinMediaRenderer BpWinMediaRenderer;
typedef struct BpWinIpcServer BpWinIpcServer;
typedef struct BpWinIpcOp { OVERLAPPED ov; } BpWinIpcOp;

typedef struct BpWinMonitorList {
    BpMonitorInfo items[BP_WIN_MAX_MONITORS];
    int32_t count;
} BpWinMonitorList;

// Exactly 32 bytes, cbuffer Frame : register(b0).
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
_Static_assert(sizeof(BpShaderFrame) == 32, "BpShaderFrame ABI");

struct BpWinDisplay {
    BpMonitorInfo monitor;
    HWND hwnd;
    IDCompositionDevice *dcomp;
    IDCompositionTarget *dcomp_target;
    IDCompositionVisual *visual;
    IDXGISwapChain1 *swapchain;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11RenderTargetView *rtv;
    ID3D11RasterizerState *rasterizer;
    ID3D11Texture2D *image;
    ID3D11ShaderResourceView *image_srv;
    ID3D11SamplerState *sampler;
    UINT width;
    UINT height;
    int32_t scale_mode;
    float render_scale;
    bool paused;
    bool device_lost;
    BpWinShaderRenderer *shader;
    BpWinMediaRenderer *media;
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
    int32_t scale_mode;
    int32_t fps_limit;
    float render_scale;
    int32_t volume;
    bool muted;
    bool pause_fs;
    bool pause_bat;
    bool manual_paused;
    bool stopping;
    HWND supervisor;
    HANDLE mutex;
    HANDLE wake_event;
    BpWinIpcServer *ipc;
    UINT ipc_wake_msg;
    uint64_t start_us;
    uint64_t frames;
    uint64_t render_us;
    uint32_t last_switch_ms;
    char pipe_path[256];
    char lock_path[BP_WIN_MAX_PATH];
};

struct BpWinIpcServer {
    BpWinDaemon *daemon;
    HANDLE pipe;
    HANDLE thread;
    HANDLE stop_event;
    HANDLE ready_event;
    bool running;
};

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

// DirectComposition surface lifecycle and desktop attachment.
HWND bp_win_supervisor_create(BpWinDaemon *daemon);
void bp_win_supervisor_destroy(HWND supervisor);
BpErr bp_win_display_create(BpWinDisplay *display, const BpMonitorInfo *monitor, float render_scale, int32_t scale_mode);
void bp_win_display_destroy(BpWinDisplay *display);
BpErr bp_win_display_resize(BpWinDisplay *display, float render_scale);
BpErr bp_win_display_present(BpWinDisplay *display);
bool bp_win_display_attach_desktop(BpWinDisplay *display);
bool bp_win_display_recover(BpWinDisplay *display);
LRESULT CALLBACK bp_win_display_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp);

// D3D11 renderers. All calls are serialized by daemon->lock.
BpErr bp_win_shader_attach(BpWinDisplay *display, const char *source, size_t source_len,
    const uint8_t *params, size_t params_len, BpWinShaderRenderer **out);
void bp_win_shader_destroy(BpWinShaderRenderer *renderer);
BpErr bp_win_shader_update_params(BpWinShaderRenderer *renderer, const uint8_t *params, size_t params_len);
BpErr bp_win_shader_draw(BpWinShaderRenderer *renderer, float time_sec);
void bp_win_shader_set_paused(BpWinShaderRenderer *renderer, bool paused);
void bp_win_shader_rebind(BpWinShaderRenderer *renderer, BpWinDisplay *display);
BpErr bp_win_image_attach(BpWinDisplay *display, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode);
BpErr bp_win_image_draw(BpWinDisplay *display);
void bp_win_image_clear(BpWinDisplay *display);
BpErr bp_win_display_tick(BpWinDisplay *display, float time_sec);

// IMFMediaEngineEx renderer.
BpErr bp_win_media_attach(BpWinDisplay *display, const char *path, int32_t scale_mode,
    int32_t volume, bool muted, BpWinMediaRenderer **out);
void bp_win_media_destroy(BpWinMediaRenderer *renderer);
BpErr bp_win_media_set_audio(BpWinMediaRenderer *renderer, int32_t volume, bool muted);
BpErr bp_win_media_set_paused(BpWinMediaRenderer *renderer, bool paused);
BpErr bp_win_media_draw(BpWinMediaRenderer *renderer);
void bp_win_media_on_tick(BpWinMediaRenderer *renderer);
void bp_win_media_rebind(BpWinMediaRenderer *renderer, BpWinDisplay *display);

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
BpErr bp_win_daemon_handle_request(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len);

// Daemon and legacy direct runners.
BpErr bp_win_daemon_sync_displays(BpWinDaemon *daemon);
BpErr bp_win_daemon_apply(BpWinDaemon *daemon);
void bp_win_daemon_refresh_pause(BpWinDaemon *daemon);
const char *bp_win_mode_name(int32_t mode);

#endif
