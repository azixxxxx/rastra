#ifndef RASTRA_UI_H
#define RASTRA_UI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define BP_UI_ABI_VERSION 1u
#define BP_UI_CLAY_ARENA_BYTES (384u * 1024u)
#define BP_UI_MAX_IMAGES 128u
#define BP_UI_ATLAS_DIM 1024u
#define BP_UI_ATLAS_DIM_HIDPI 2048u
#define BP_UI_BLUENOISE_DIM 64u
#define BP_UI_MAX_CMDS 2048u
#define BP_UI_MAX_TEXT_BYTES 32768u
#define BP_UI_MAX_DROP_PATHS 16u
#define BP_UI_DROP_PATH_CAP 512u

// Error codes aligned with bp_host.h BpErr values (-10 matches BP_ERR_INTERNAL).
typedef int32_t BpUiErr;
#define BP_UI_OK              ((BpUiErr)0)
#define BP_UI_ERR_INVALID_ARG ((BpUiErr)-1)
#define BP_UI_ERR_UNSUPPORTED ((BpUiErr)-2)
#define BP_UI_ERR_IO          ((BpUiErr)-5)
#define BP_UI_ERR_COMPILE     ((BpUiErr)-6)
#define BP_UI_ERR_DEVICE      ((BpUiErr)-7)
#define BP_UI_ERR_OOM         ((BpUiErr)-10)

// Font slots mapped to CoreText (macOS) / DirectWrite (Windows 11).
enum {
    BP_FONT_SANS_REG  = 0,
    BP_FONT_SANS_MED  = 1,
    BP_FONT_SANS_SEMI = 2,
    BP_FONT_SANS_BOLD = 3,
    BP_FONT_MONO_REG  = 4,
    BP_FONT_MONO_SEMI = 5,
    BP_FONT_COUNT     = 6
};

// Command types emitted by bp_ui_clay and consumed by bp_ui_metal.m / bp_ui_d3d11.c.
enum {
    BP_UI_CMD_NONE         = 0,
    BP_UI_CMD_RECT         = 1,  // Solid or vertical linear gradient rect + optional 1px hairline border
    BP_UI_CMD_GLASS        = 2,  // Frosted 1/4-res Kawase glass + blue-noise grain + specular rim + border
    BP_UI_CMD_IMAGE        = 3,  // Textured quad (cover/stretch), optional blur mix & opacity
    BP_UI_CMD_TEXT         = 4,  // UTF-8 run rendered via 1024x1024 R8 glyph atlas
    BP_UI_CMD_LINE         = 5,  // Hairline or dashed line between (x,y) and (x+w, y+h)
    BP_UI_CMD_TICKS        = 6,  // 4 external '+' drafting registration ticks around (x,y,w,h)
    BP_UI_CMD_SCRIM_BL     = 7,  // Per-pixel smooth adaptive bottom-left quadrant scrim
    BP_UI_CMD_CLIP_PUSH    = 8,  // Intersect scissor rect with (x,y,w,h)
    BP_UI_CMD_CLIP_POP     = 9,  // Pop scissor stack
    BP_UI_CMD_BLUR_CAPTURE = 10  // Capture backdrop & run 1/4-res Dual-Kawase blur pyramid
};

// Command flags packed into BpUiCmd.flags.
#define BP_UI_FLAG_DASHED       (1u << 0) // LINE: dashed drafting stroke
#define BP_UI_FLAG_IMAGE_COVER  (1u << 1) // IMAGE: aspect-fill cover crop (default stretch if unset)
#define BP_UI_FLAG_IMAGE_BLUR   (1u << 2) // IMAGE: sample Kawase-blurred backdrop instead of raw
#define BP_UI_FLAG_TEXT_RIGHT   (1u << 3) // TEXT: right-aligned within (x,y,w,h)
#define BP_UI_FLAG_TEXT_CENTER  (1u << 4) // TEXT: horizontally centered within (x,y,w,h)
#define BP_UI_FLAG_RECT_GRAD    (1u << 5) // RECT: vertical gradient color -> color2
#define BP_UI_FLAG_TICKS_INNER  (1u << 6) // TICKS: place '+' ticks at corner coordinates inset
#define BP_UI_FLAG_TICKS_EXT    (1u << 7) // RECT/GLASS: emit external '+' ticks around exact bbox
#define BP_UI_FLAG_GLASS_DOUBLE (1u << 8) // GLASS: crisp double-framed badge border (Library card)
#define BP_UI_FLAG_CLIP_X       (1u << 9) // CLIP_PUSH: clip horizontal axis
#define BP_UI_FLAG_CLIP_Y       (1u << 10) // CLIP_PUSH: clip vertical axis
#define BP_UI_FLAG_TEXT_VCENTER (1u << 11) // TEXT: optically center vertically via capHeight within (x,y,w,h)

// Key codes emitted in BpUiEvent.key_code.
enum {
    BP_KEY_NONE   = 0,
    BP_KEY_ESCAPE = 1,
    BP_KEY_ENTER  = 2,
    BP_KEY_TAB    = 3,
    BP_KEY_BACKSP = 4,
    BP_KEY_UP     = 5,
    BP_KEY_DOWN   = 6,
    BP_KEY_LEFT   = 7,
    BP_KEY_RIGHT  = 8,
    BP_KEY_SPACE  = 9,
    BP_KEY_CHAR   = 10
};

// Modifiers bitmask for BpUiEvent.mods.
#define BP_MOD_SHIFT (1u << 0)
#define BP_MOD_CTRL  (1u << 1)
#define BP_MOD_ALT   (1u << 2)
#define BP_MOD_SUPER (1u << 3)

// Event types returned by bp_ui_presenter_poll_events.
enum {
    BP_EV_NONE        = 0,
    BP_EV_MOUSE_MOVE  = 1,
    BP_EV_MOUSE_DOWN  = 2,
    BP_EV_MOUSE_UP    = 3,
    BP_EV_SCROLL      = 4,
    BP_EV_KEY_DOWN    = 5,
    BP_EV_TEXT_INPUT  = 6,
    BP_EV_RESIZE      = 7,
    BP_EV_DROP_ENTER  = 8,
    BP_EV_DROP_LEAVE  = 9,
    BP_EV_DROP_FILES  = 10,
    BP_EV_CLOSE       = 11
};

// RGBA float color in [0..1] sRGB space (alpha is straight alpha).
typedef struct BpUiColor {
    float r;
    float g;
    float b;
    float a;
} BpUiColor;

// Flat GPU render command (88 bytes, zero pointers into Rust heap).
// TEXT commands store an offset+len into the frame text buffer passed alongside the cmds.
typedef struct BpUiCmd {
    uint32_t  kind;
    uint32_t  flags;
    float     x;
    float     y;
    float     w;
    float     h;
    BpUiColor color;     // Primary fill / text / line / scrim tint color
    BpUiColor color2;    // Border color / gradient bottom / rim specular tint
    uint32_t  image_id;  // 1..BP_UI_MAX_IMAGES for IMAGE (0 = none)
    uint32_t  text_off;  // Byte offset into frame text buffer (for TEXT)
    uint32_t  text_len;  // Byte length in frame text buffer (for TEXT)
    uint16_t  font_id;   // BP_FONT_*
    uint16_t  reserved;
    float     p0;        // RECT/GLASS: border_w | TEXT: font_size | IMAGE: opacity | TICKS: arm_len | LINE: stroke_w
    float     p1;        // GLASS: grain_alpha | TEXT: letter_spacing | IMAGE: blur_strength | SCRIM: power
    float     p2;        // GLASS: rim_alpha | RECT: corner (always 0.0f) | LINE: dash_len
    float     p3;        // GLASS: shadow_alpha | IMAGE: u0_crop_hint | SCRIM: quadrant_scale
} BpUiCmd;

_Static_assert(sizeof(BpUiCmd) == 88, "BpUiCmd must be 88 bytes");
_Static_assert(sizeof(BpUiColor) == 16, "BpUiColor must be 16 bytes");

// Optional per-element styling payload passed when opening a Clay element.
typedef struct BpUiStyle {
    uint32_t  kind;       // BP_UI_CMD_NONE (container only), RECT, GLASS, IMAGE, TICKS, SCRIM_BL, BLUR_CAPTURE
    uint32_t  flags;
    BpUiColor bg;
    BpUiColor border_or_bg2;
    float     border_w;
    float     grain_alpha;
    float     rim_alpha;
    float     shadow_alpha;
    uint32_t  image_id;
    float     opacity;
    float     blur_strength;
    float     tick_arm;
} BpUiStyle;

// Clay layout configuration (subset matching clay.h v0.14 with explicit values).
enum {
    BP_DIR_ROW = 0, // LEFT_TO_RIGHT
    BP_DIR_COL = 1  // TOP_TO_BOTTOM
};

enum {
    BP_SIZE_FIT     = 0,
    BP_SIZE_GROW    = 1,
    BP_SIZE_PERCENT = 2,
    BP_SIZE_FIXED   = 3
};

enum {
    BP_ALIGN_START  = 0, // LEFT / TOP
    BP_ALIGN_END    = 1, // RIGHT / BOTTOM
    BP_ALIGN_CENTER = 2
};

typedef struct BpUiElemDesc {
    uint32_t  id_hash;      // Non-zero FNV/Clay hash, or 0 for anonymous
    uint32_t  direction;    // BP_DIR_ROW / BP_DIR_COL
    uint32_t  w_type;       // BP_SIZE_*
    float     w_val;        // Fixed px, min for FIT/GROW, or 0..1 for PERCENT
    float     w_max;        // 0 = unconstrained
    uint32_t  h_type;       // BP_SIZE_*
    float     h_val;
    float     h_max;
    uint16_t  pad_l;
    uint16_t  pad_r;
    uint16_t  pad_t;
    uint16_t  pad_b;
    uint16_t  gap;
    uint8_t   align_x;      // BP_ALIGN_*
    uint8_t   align_y;      // BP_ALIGN_*
    uint8_t   clip_x;
    uint8_t   clip_y;
    uint8_t   floating;     // 1 = attach to root at (float_x, float_y) with z_index
    uint8_t   passthrough;  // 1 = pointer passthrough on floating element
    int16_t   z_index;
    uint16_t  attach_self;  // 0=LEFT_TOP, 1..8 Clay_FloatingAttachPointType
    float     float_x;
    float     float_y;
    float     scroll_x;     // child offset X (for virtualized / scrolled containers)
    float     scroll_y;     // child offset Y
    BpUiStyle style;
} BpUiElemDesc;

typedef struct BpUiTextDesc {
    const char *utf8;
    uint32_t    len;
    uint16_t    font_id;
    uint16_t    flags;      // BP_UI_FLAG_TEXT_*
    float       font_size;
    float       letter_spacing;
    float       line_height;
    uint8_t     wrap;       // 0 = none, 1 = words
    uint8_t     pad0;
    uint16_t    pad1;
    BpUiColor   color;
} BpUiTextDesc;

typedef struct BpUiEvent {
    uint32_t type;
    uint32_t key_code;
    uint32_t mods;
    uint32_t utf8_char; // Unicode scalar for BP_EV_TEXT_INPUT
    float    x;
    float    y;
    float    dx;
    float    dy;
} BpUiEvent;

typedef struct BpUiFrameOutput {
    const BpUiCmd *cmds;
    uint32_t       cmd_count;
    const char    *text_buf;
    uint32_t       text_len;
    uint32_t       arena_used_bytes;
    uint32_t       arena_cap_bytes;
} BpUiFrameOutput;

_Static_assert(sizeof(BpUiStyle) == 72, "BpUiStyle must be 72 bytes");
_Static_assert(sizeof(BpUiElemDesc) == 140, "BpUiElemDesc must be 140 bytes");
_Static_assert(sizeof(BpUiTextDesc) == 48, "BpUiTextDesc must be 48 bytes");
_Static_assert(sizeof(BpUiEvent) == 32, "BpUiEvent must be 32 bytes");
_Static_assert(sizeof(BpUiFrameOutput) == 40, "BpUiFrameOutput must be 40 bytes");

typedef struct BpUiPresenter BpUiPresenter;

// Private native presenter state. Kept here solely to split window and GPU modules.
typedef struct BpDraw {
    float rect[4], ink[4], ink2[4], params[4]; uint32_t kind, flags, pad0, pad1;
} BpDraw;
_Static_assert(sizeof(BpDraw) == 80, "BpDraw must be 80 bytes");

#ifdef _WIN32
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00u
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_3.h>
#ifndef REL
#define REL(x) do { if (x) { IUnknown_Release((IUnknown *)(x)); (x) = NULL; } } while (0)
#endif
typedef struct BpDwSystem BpDwSystem;
typedef struct { ID3D11Texture2D *tex; ID3D11ShaderResourceView *srv; UINT w, h; } BpImage;
typedef struct { uint32_t cp; uint16_t fid, px; int x, y, w, h; float ax, ay, adv; bool used; } BpGlyph;
#define BP_UI_GLYPH_SLOTS 4096u
#define BP_UI_EV_SLOTS 256u
struct BpUiPresenter {
    ID3D11Device *dev; ID3D11DeviceContext *ctx; IDXGISwapChain2 *swap; ID3D11Texture2D *back;
    ID3D11Texture2D *target, *ba, *bb;
    ID3D11RenderTargetView *target_rt, *ba_rt, *bb_rt;
    ID3D11ShaderResourceView *target_srv, *ba_srv, *bb_srv;
    ID3D11Texture2D *noise, *atlas; ID3D11RenderTargetView *atlas_rt; ID3D11ShaderResourceView *noise_srv, *atlas_srv;
    ID3D11VertexShader *ui_vs, *blur_vs; ID3D11PixelShader *ui_ps, *blur_ps;
    ID3D11Buffer *frame_cb, *draw_cb; ID3D11SamplerState *lin, *nearest;
    ID3D11RasterizerState *raster; ID3D11BlendState *blend;
    BpImage images[BP_UI_MAX_IMAGES + 1u]; BpDwSystem *dw; BpGlyph glyphs[BP_UI_GLYPH_SLOTS];
    BpUiEvent events[BP_UI_EV_SLOTS]; uint32_t ev_head, ev_count;
    char drops[BP_UI_MAX_DROP_PATHS][BP_UI_DROP_PATH_CAP]; uint32_t drop_count;
    HWND hwnd; HANDLE waitable; UINT_PTR resize_timer; UINT width, height, atlas_x, atlas_y, atlas_row, atlas_dim;
    float scale; uint64_t bytes; bool headless, has_last_pos, fullscreen, cache_valid, in_timer_repaint, frame_pending, mouse_captured, recovering;
    uint32_t dev_epoch; WCHAR high_surrogate; int32_t last_x, last_y; RECT restore_rect; DWORD restore_style;
    uint8_t glyph_scratch[256u * 256u];
    BpUiCmd *cache_cmds; uint32_t cache_count; char *cache_text; uint32_t cache_text_len;
    void *preview;
};
void bp_ui_win_destroy_gpu(BpUiPresenter *p);
void bp_account(BpUiPresenter *p);
BpUiErr bp_ensure(BpUiPresenter *p, UINT w, UINT h);
void bp_push(BpUiPresenter *p, uint32_t type, uint32_t key, float x, float y, float dx, float dy);
HRESULT bp_ui_win_back_resize(BpUiPresenter *p, UINT w, UINT h);
bool bp_ui_win_recover_device(BpUiPresenter *p);
bool bp_ui_win_check_device_lost(BpUiPresenter *p, HRESULT hr);
BpUiErr bp_ui_win_init_gpu(BpUiPresenter *p);
BpUiErr bp_ui_win_reset_atlas(BpUiPresenter *p, UINT dim);
BpUiErr bp_ui_win_cache_frame(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t n, const char *text, uint32_t tl);
BpUiErr bp_ui_win_present_cached(BpUiPresenter *p);
BpUiErr bp_ui_win_set_scale(BpUiPresenter *p, float scale);
BpUiErr bp_hr(HRESULT hr);
HRESULT bp_rt(BpUiPresenter *p, UINT w, UINT h, DXGI_FORMAT fmt, UINT bind,
              ID3D11Texture2D **tex, ID3D11RenderTargetView **rtv, ID3D11ShaderResourceView **srv);
BpUiErr bp_render(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t n, const char *text, uint32_t tl, float scale);
#elif defined(__APPLE__) && defined(__OBJC__)
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
@class BpGlyphBox;
@interface BpUiMetalPresenter : NSObject <NSWindowDelegate, NSDraggingDestination> {
@public
    id<MTLDevice> device; id<MTLCommandQueue> queue; id<MTLLibrary> library;
    id<MTLRenderPipelineState> pso, blurPso; id<MTLSamplerState> lin, near;
    id<MTLTexture> target, blurA, blurB, noise, atlas;
    dispatch_semaphore_t inflight;
    NSMutableDictionary *images, *fonts, *glyphs; NSMutableArray *events, *drops;
    NSWindow *window; CAMetalLayer *layer; uint32_t width, height, atlasX, atlasY, atlasRowH, atlasDim, inflightCount;
    float scale; uint64_t bytes; BOOL headless, atlasResetPending, blurNeedsClear, atlasNeedsClear, framePending, destroyed;
    BpUiCmd *cacheCmds; uint32_t cacheCount; char *cacheText; uint32_t cacheTextLen;
    void *preview;
}
- (BpUiErr)ensure:(uint32_t)w h:(uint32_t)h;
- (BpUiErr)renderTo:(id<MTLTexture>)rt cmds:(const BpUiCmd *)cmds count:(uint32_t)n
               text:(const char *)text len:(uint32_t)tl scale:(float)sc drawable:(id<CAMetalDrawable>)drawable;
- (void)push:(uint32_t)type key:(uint32_t)key x:(float)x y:(float)y dx:(float)dx dy:(float)dy;
- (BpGlyphBox *)glyph:(uint32_t)cp font:(uint16_t)fid size:(float)fs sc:(float)sc cmd:(id<MTLCommandBuffer>)cmd;
- (void)recalcBytes;
- (void)prepareAtlas:(float)sc;
- (void)blur:(id<MTLCommandBuffer>)cmd from:(id<MTLTexture>)source;
@end
@interface BpUiMetalPresenter (WindowEvents)
- (BpUiErr)cacheFrameCmds:(const BpUiCmd *)cmds count:(uint32_t)n text:(const char *)text len:(uint32_t)tl;
- (void)presentCachedIfPending;
- (void)windowDidResize:(NSNotification *)n;
- (void)windowDidChangeBackingProperties:(NSNotification *)n;
- (BOOL)windowShouldClose:(NSWindow *)w;
- (void)keyDown:(NSEvent *)e;
- (void)mouseMoved:(NSEvent *)e;
- (void)mouseDragged:(NSEvent *)e;
- (void)mouseDown:(NSEvent *)e;
- (void)mouseUp:(NSEvent *)e;
- (void)scrollWheel:(NSEvent *)e;
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)s;
- (void)draggingExited:(id<NSDraggingInfo>)s;
- (BOOL)performDragOperation:(id<NSDraggingInfo>)s;
@end
BpUiMetalPresenter *bp_ui_metal_create(uint32_t w, uint32_t h, float sc, BOOL headless);
#endif

// Callback used by bp_ui_clay.c to measure text via CoreText / DirectWrite / fallback.
typedef void (*BpUiMeasureTextFn)(
    void       *ctx,
    const char *utf8,
    uint32_t    len,
    uint16_t    font_id,
    float       font_size,
    float       letter_spacing,
    float      *out_w,
    float      *out_h
);

// -----------------------------------------------------------------------------
// Clay layout engine wrapper (host/native/ui/bp_ui_clay.c)
// Zero malloc during layout; strictly <= 384 KiB static Clay arena.
// -----------------------------------------------------------------------------
BpUiErr bp_ui_clay_init(float width_pt, float height_pt, BpUiMeasureTextFn measure_fn, void *measure_ctx);
uint32_t bp_ui_clay_arena_capacity(void);
uint32_t bp_ui_clay_arena_used(void);
void bp_ui_clay_set_viewport(float width_pt, float height_pt);
void bp_ui_clay_set_pointer(float x, float y, bool down);
void bp_ui_clay_begin(void);
void bp_ui_clay_set_tick_color(BpUiColor ink, float arm_len, float stroke_w);
void bp_ui_clay_open(const BpUiElemDesc *desc);
void bp_ui_clay_close(void);
void bp_ui_clay_text(const BpUiTextDesc *text);
void bp_ui_clay_push_raw_cmd(const BpUiCmd *cmd, const char *opt_text, uint32_t opt_text_len);
void bp_ui_clay_push_raw_cmd_z(const BpUiCmd *cmd, const char *opt_text, uint32_t opt_text_len, int16_t z_index);
bool bp_ui_clay_pointer_over(uint32_t id_hash);
uint32_t bp_ui_clay_hash_id(const char *id, uint32_t len, uint32_t index);
void bp_ui_clay_end(float dt_sec, BpUiFrameOutput *out);
void bp_ui_clay_abort_frame(void);

// -----------------------------------------------------------------------------
// Native GPU Presenter (bp_ui_metal.m on macOS, bp_ui_d3d11.c on Windows 11)
// -----------------------------------------------------------------------------
BpUiPresenter *bp_ui_presenter_create_headless(uint32_t width_px, uint32_t height_px, float scale);
BpUiPresenter *bp_ui_presenter_create_window(uint32_t width_pt, uint32_t height_pt, const char *title);
void bp_ui_presenter_destroy(BpUiPresenter *p);

BpUiErr bp_ui_presenter_upload_image(
    BpUiPresenter *p,
    uint32_t       image_id,
    const uint8_t *rgba,
    uint32_t       width,
    uint32_t       height
);
void bp_ui_presenter_free_image(BpUiPresenter *p, uint32_t image_id);

// Additive v2.1 Tier 2 AI depth hook: upload an R8 depth map (or NULL to clear to flat 0.5).
BpUiErr bp_ui_presenter_upload_depth_r8(
    BpUiPresenter *p,
    const uint8_t *r8,
    uint32_t       width,
    uint32_t       height
);

void bp_ui_presenter_measure_text(
    BpUiPresenter *p,
    const char    *utf8,
    uint32_t       len,
    uint16_t       font_id,
    float          font_size,
    float          letter_spacing,
    float         *out_w,
    float         *out_h
);

BpUiErr bp_ui_presenter_render_headless_png(
    BpUiPresenter *p,
    const BpUiCmd *cmds,
    uint32_t       cmd_count,
    const char    *text_buf,
    uint32_t       text_len,
    uint32_t       width_px,
    uint32_t       height_px,
    float          scale,
    const char    *out_png_path
);

BpUiErr bp_ui_presenter_present(
    BpUiPresenter *p,
    const BpUiCmd *cmds,
    uint32_t       cmd_count,
    const char    *text_buf,
    uint32_t       text_len,
    float          scale
);

// macOS only [GUI-MAIN-THREAD]: render Studio MSL into this presenter's private
// slot-1 texture. No RGBA readback. out_luma receives the last throttled (500 ms)
// 8x8 average or zero before the first sample. Upload/free of image slot 1 clears it.
#ifdef __APPLE__
BpUiErr bp_ui_presenter_render_preview(
    BpUiPresenter *p,
    const char *shader_src,
    size_t shader_len,
    const uint8_t *params,
    size_t params_len,
    uint32_t width,
    uint32_t height,
    float time_sec,
    float *out_luma
);
#endif

// Cross-platform [GUI-MAIN-THREAD]: Zero-readback two-pass Studio WYSIWYG preview into slot 1.
// Pass 1 renders `shader_src` (if non-NULL) OR samples `source_image_id` (`1..BP_UI_MAX_IMAGES`).
// Pass 2 runs `fx_src` (if non-NULL) with 256B/64B `fx_params` into slot-1 `preview_tex`.
BpUiErr bp_ui_presenter_render_preview_ex(
    BpUiPresenter *p,
    const char    *shader_src,
    size_t         shader_len,
    const uint8_t *params,
    size_t         params_len,
    uint32_t       source_image_id,
    const char    *fx_src,
    size_t         fx_len,
    const uint8_t *fx_params,
    size_t         fx_params_len,
    uint32_t       width,
    uint32_t       height,
    float          time_sec,
    float         *out_luma
);
bool bp_ui_presenter_preview_pending(const BpUiPresenter *p);

uint32_t bp_ui_presenter_poll_events(BpUiPresenter *p, BpUiEvent *out, uint32_t cap);
uint32_t bp_ui_presenter_take_dropped_path(BpUiPresenter *p, char *out_buf, uint32_t cap);
void bp_ui_presenter_window_size(BpUiPresenter *p, uint32_t *out_w_pt, uint32_t *out_h_pt, float *out_scale);
uint64_t bp_ui_presenter_gpu_bytes(BpUiPresenter *p);
bool bp_ui_presenter_prefers_reduced_motion(void);
void bp_ui_presenter_set_title(BpUiPresenter *p, const char *title);

#ifdef __cplusplus
}
#endif

#endif // RASTRA_UI_H
