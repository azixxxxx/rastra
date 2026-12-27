#define CLAY_IMPLEMENTATION
#if defined(_MSC_VER)
#pragma warning(push, 3)
#pragma warning(disable: 4100 4189 4244 4305)
#elif defined(__clang__) || defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wunused-variable"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#endif
#include "clay.h"
#if defined(_MSC_VER)
#pragma warning(pop)
#elif defined(__clang__) || defined(__GNUC__)
#pragma GCC diagnostic pop
#endif
#include "bp_ui.h"
#include "bp_ui_assets.h"
#include <limits.h>
#include <stdio.h>
#include <string.h>
#define BP_MAX_ELEM_STYLES 256u
#define BP_MAX_RAW_CMDS    512u
#define BP_MAX_ELEMS       256u
#define BP_MAX_WORDS       512u

#if defined(_MSC_VER)
__declspec(align(64)) static uint8_t s_clay_mem[BP_UI_CLAY_ARENA_BYTES];
#else
_Alignas(64) static uint8_t s_clay_mem[BP_UI_CLAY_ARENA_BYTES];
#endif

typedef struct BpRawSlot { BpUiCmd cmd; uint32_t off; uint32_t len; int16_t z; } BpRawSlot;
typedef struct BpTextMeta { float letter_spacing; uint16_t flags; uint16_t pad; } BpTextMeta;

static BpUiStyle         s_styles[BP_MAX_ELEM_STYLES];
static BpTextMeta        s_tmeta[BP_MAX_ELEM_STYLES];
static BpUiCmd           s_cmds[BP_UI_MAX_CMDS];
static char              s_text[BP_UI_MAX_TEXT_BYTES];
static BpRawSlot         s_raw[BP_MAX_RAW_CMDS];
static uint32_t          s_style_n, s_tmeta_n, s_cmd_n, s_text_n, s_raw_n, s_arena_min, s_open_elems, s_dropped_depth, s_warn_n;
static BpUiMeasureTextFn s_measure_fn;
static void             *s_measure_ctx;
static Clay_Context     *s_ctx;
static BpUiColor         s_tick_ink = { 0.9f, 0.9f, 0.9f, 0.55f };
static float             s_tick_arm = 5.5f, s_tick_lw = 1.0f;
static bool              s_inited, s_overflow_warned, s_in_frame;

static void bp_warn_once(const char *msg) {
    if (!s_overflow_warned && s_warn_n < 4u) { s_overflow_warned = true; s_warn_n++; fprintf(stderr, "rastra/clay: %s\n", msg); }
}
static uint32_t bp_live_arena_used(void) { return (s_inited && s_ctx) ? (uint32_t)s_ctx->internalArena.nextAllocation : s_arena_min; }
static void bp_err_cb(Clay_ErrorData e) {
    if (e.errorText.chars && e.errorText.length > 0)
        fprintf(stderr, "rastra/clay: %.*s\n", (int)e.errorText.length, e.errorText.chars);
}

static Clay_Dimensions bp_measure_cb(Clay_StringSlice s, Clay_TextElementConfig *cfg, void *u) {
    (void)u;
    Clay_Dimensions d = { 0.0f, 0.0f };
    if (!s.chars || s.length <= 0 || !cfg) return d;
    uint16_t fid = cfg->fontId & 0x0Fu;
    float fs = (float)cfg->fontSize * 0.5f, ls = cfg->userData ? ((const BpTextMeta *)cfg->userData)->letter_spacing : 0.0f;
    if (s_measure_fn) {
        s_measure_fn(s_measure_ctx, s.chars, (uint32_t)s.length, fid, fs, ls, &d.width, &d.height);
    } else {
        uint32_t pos = 0, cps = 0, slen = (uint32_t)s.length;
        while (pos < slen) { (void)bp_ui_utf8_decode(s.chars, slen, &pos); cps++; }
        float adv = (fid >= BP_FONT_MONO_REG) ? 0.60f : 0.54f;
        d.width = (float)cps * (fs * adv) + (cps > 1u ? (float)(cps - 1u) * ls : 0.0f);
        d.height = fs * 1.25f;
    }
    return d;
}

static uint32_t bp_push_text(const char *s, uint32_t len) {
    if (!s || len == 0 || s_text_n >= BP_UI_MAX_TEXT_BYTES) return s_text_n;
    uint32_t avail = BP_UI_MAX_TEXT_BYTES - s_text_n;
    if (len > avail) {
        bp_warn_once("text buffer saturated; truncating on UTF-8 boundary");
        len = avail;
        while (len > 0 && ((uint8_t)s[len] & 0xC0u) == 0x80u) len--;
    }
    uint32_t off = s_text_n;
    if (len > 0) { memcpy(s_text + off, s, len); s_text_n += len; }
    return off;
}

static void bp_emit(const BpUiCmd *c) {
    if (s_cmd_n < BP_UI_MAX_CMDS) s_cmds[s_cmd_n++] = *c;
    else bp_warn_once("command buffer saturated (2048 cmds)");
}

static Clay_SizingAxis bp_axis(uint32_t ty, float v, float mx) {
    Clay_SizingAxis a; memset(&a, 0, sizeof(a));
    float fv = bp_ui_clampf(v, 0.0f, 1e6f);
    float fmx = (mx > 0.0f && mx < 1e6f) ? bp_ui_clampf(mx, fv, 1e6f) : 1e6f;
    if (ty == BP_SIZE_FIXED) { a.type = CLAY__SIZING_TYPE_FIXED; a.size.minMax.min = fv; a.size.minMax.max = fv; }
    else if (ty == BP_SIZE_GROW) { a.type = CLAY__SIZING_TYPE_GROW; a.size.minMax.min = fv; a.size.minMax.max = fmx; }
    else if (ty == BP_SIZE_PERCENT) { a.type = CLAY__SIZING_TYPE_PERCENT; a.size.percent = bp_ui_clampf(v, 0.0f, 1.0f); }
    else { a.type = CLAY__SIZING_TYPE_FIT; a.size.minMax.min = fv; a.size.minMax.max = fmx; }
    return a;
}

static bool bp_style_kind_valid(uint32_t k) { return k == BP_UI_CMD_RECT || k == BP_UI_CMD_GLASS || k == BP_UI_CMD_IMAGE
        || k == BP_UI_CMD_TICKS || k == BP_UI_CMD_SCRIM_BL || k == BP_UI_CMD_BLUR_CAPTURE; }
BpUiErr bp_ui_clay_init(float w, float h, BpUiMeasureTextFn fn, void *ctx) {
    if (s_in_frame) return BP_UI_ERR_INVALID_ARG;
    s_measure_fn = fn; s_measure_ctx = ctx;
    Clay_SetMaxElementCount((int32_t)BP_MAX_ELEMS);
    Clay_SetMaxMeasureTextCacheWordCount((int32_t)BP_MAX_WORDS);
    uint32_t need = Clay_MinMemorySize();
    if (need > BP_UI_CLAY_ARENA_BYTES) {
        fprintf(stderr, "rastra/clay: need %u > %u\n", need, BP_UI_CLAY_ARENA_BYTES);
        return BP_UI_ERR_OOM;
    }
    s_arena_min = need;
    Clay_Arena ar = Clay_CreateArenaWithCapacityAndMemory(BP_UI_CLAY_ARENA_BYTES, s_clay_mem);
    Clay_Dimensions dm = { bp_ui_clampf(w, 1.0f, 16384.0f), bp_ui_clampf(h, 1.0f, 16384.0f) };
    Clay_ErrorHandler eh = { bp_err_cb, NULL };
    s_ctx = Clay_Initialize(ar, dm, eh);
    if (!s_ctx) return BP_UI_ERR_OOM;
    Clay_SetMeasureTextFunction(bp_measure_cb, NULL);
    Clay_SetCullingEnabled(false);
    s_inited = true;
    return BP_UI_OK;
}

uint32_t bp_ui_clay_arena_capacity(void) { return BP_UI_CLAY_ARENA_BYTES; }
uint32_t bp_ui_clay_arena_used(void) { return bp_live_arena_used(); }

void bp_ui_clay_abort_frame(void) {
    s_in_frame = false; s_open_elems = s_dropped_depth = s_style_n = s_tmeta_n = s_cmd_n = s_text_n = s_raw_n = 0;
    if (s_inited && s_ctx) Clay__InitializeEphemeralMemory(s_ctx);
}

void bp_ui_clay_set_viewport(float w, float h) {
    if (s_inited) Clay_SetLayoutDimensions((Clay_Dimensions){ bp_ui_clampf(w, 1.0f, 16384.0f), bp_ui_clampf(h, 1.0f, 16384.0f) });
}

void bp_ui_clay_set_pointer(float x, float y, bool down) {
    if (s_inited) Clay_SetPointerState((Clay_Vector2){ x, y }, down);
}

void bp_ui_clay_set_tick_color(BpUiColor ink, float arm_len, float stroke_w) {
    s_tick_ink = ink;
    s_tick_arm = arm_len > 0.0f ? arm_len : 5.5f;
    s_tick_lw = stroke_w > 0.0f ? stroke_w : 1.0f;
}

uint32_t bp_ui_clay_hash_id(const char *id, uint32_t len, uint32_t index) {
    if (!id || len == 0 || len > (uint32_t)INT32_MAX) return 0;
    return Clay__HashString((Clay_String){ .isStaticallyAllocated = false, .length = (int32_t)len, .chars = id }, index).id;
}

bool bp_ui_clay_pointer_over(uint32_t id_hash) {
    if (!s_inited || id_hash == 0) return false;
    Clay_ElementId eid; memset(&eid, 0, sizeof(eid)); eid.id = id_hash;
    return Clay_PointerOver(eid);
}

void bp_ui_clay_begin(void) {
    if (!s_inited || s_in_frame) return;
    s_style_n = s_tmeta_n = s_cmd_n = s_text_n = s_raw_n = s_open_elems = s_dropped_depth = 0;
    s_overflow_warned = false;
    s_in_frame = true;
    Clay_BeginLayout();
}

void bp_ui_clay_open(const BpUiElemDesc *d) {
    if (!s_inited || !s_in_frame || !d) return;
    bool full = (s_dropped_depth > 0) || (s_open_elems >= BP_MAX_ELEMS - 1u)
        || (s_ctx && (s_ctx->layoutElements.length >= s_ctx->layoutElements.capacity - 1 || s_ctx->booleanWarnings.maxElementsExceeded));
    if (full) { s_dropped_depth++; bp_warn_once("element pool saturated (256)"); return; }
    s_open_elems++;
    if (d->id_hash != 0) { Clay_ElementId eid; memset(&eid, 0, sizeof(eid)); eid.id = d->id_hash; Clay__OpenElementWithId(eid); }
    else Clay__OpenElement();
    Clay_ElementDeclaration decl; memset(&decl, 0, sizeof(decl));
    decl.layout.layoutDirection = (d->direction == BP_DIR_COL) ? CLAY_TOP_TO_BOTTOM : CLAY_LEFT_TO_RIGHT;
    decl.layout.sizing.width = bp_axis(d->w_type, d->w_val, d->w_max);
    decl.layout.sizing.height = bp_axis(d->h_type, d->h_val, d->h_max);
    decl.layout.padding = (Clay_Padding){ d->pad_l, d->pad_r, d->pad_t, d->pad_b };
    decl.layout.childGap = d->gap;
    decl.layout.childAlignment.x = (Clay_LayoutAlignmentX)(d->align_x <= 2u ? d->align_x : 0u);
    decl.layout.childAlignment.y = (Clay_LayoutAlignmentY)(d->align_y <= 2u ? d->align_y : 0u);
    if (d->clip_x || d->clip_y) {
        decl.clip.horizontal = d->clip_x != 0; decl.clip.vertical = d->clip_y != 0;
        decl.clip.childOffset = (Clay_Vector2){ d->scroll_x, d->scroll_y };
    }
    if (d->floating) {
        uint16_t att = d->attach_self <= 8u ? d->attach_self : 0u;
        decl.floating.attachTo = CLAY_ATTACH_TO_ROOT;
        decl.floating.offset = (Clay_Vector2){ d->float_x, d->float_y };
        decl.floating.zIndex = d->z_index;
        decl.floating.attachPoints.element = (Clay_FloatingAttachPointType)att;
        decl.floating.attachPoints.parent = (Clay_FloatingAttachPointType)att;
        decl.floating.pointerCaptureMode = d->passthrough ? CLAY_POINTER_CAPTURE_MODE_PASSTHROUGH : CLAY_POINTER_CAPTURE_MODE_CAPTURE;
    }
    if (bp_style_kind_valid(d->style.kind)) {
        if (s_style_n < BP_MAX_ELEM_STYLES) {
            BpUiStyle *sl = &s_styles[s_style_n++];
            *sl = d->style;
            decl.custom.customData = sl; // omit backgroundColor to avoid redundant Clay RECTANGLE
        } else bp_warn_once("style pool saturated (256 styles)");
    }
    Clay__ConfigureOpenElementPtr(&decl);
}

void bp_ui_clay_close(void) {
    if (!s_inited || !s_in_frame) return;
    if (s_dropped_depth > 0) { s_dropped_depth--; return; }
    if (s_open_elems > 0) { s_open_elems--; Clay__CloseElement(); }
}

void bp_ui_clay_text(const BpUiTextDesc *t) {
    if (!s_inited || !s_in_frame || !t || !t->utf8 || t->len == 0) return;
    if (s_dropped_depth > 0 || s_open_elems >= BP_MAX_ELEMS - 1u
        || (s_ctx && (s_ctx->layoutElements.length >= s_ctx->layoutElements.capacity - 1 || s_ctx->booleanWarnings.maxElementsExceeded)))
        { bp_warn_once("element pool saturated (text)"); return; }
    uint32_t off = bp_push_text(t->utf8, t->len), slen = s_text_n - off;
    if (slen == 0) return;
    Clay_String cs = { .isStaticallyAllocated = false, .length = (int32_t)slen, .chars = s_text + off };
    Clay_TextElementConfig cfg; memset(&cfg, 0, sizeof(cfg));
    cfg.textColor = (Clay_Color){ t->color.r, t->color.g, t->color.b, t->color.a };
    float ls = bp_ui_clampf(t->letter_spacing, 0.0f, 20.0f);
    uint16_t fid = (uint16_t)(t->font_id < BP_FONT_COUNT ? t->font_id : BP_FONT_SANS_REG);
    cfg.fontId = (uint16_t)((((uint16_t)(ls * 100.0f + 0.5f) & 0x0FFFu) << 4) | (fid & 0x0Fu));
    cfg.fontSize = (uint16_t)(bp_ui_clampf(t->font_size * 2.0f, 2.0f, 512.0f) + 0.5f);
    cfg.letterSpacing = 0;
    cfg.lineHeight = (uint16_t)(bp_ui_clampf(t->line_height, 0.0f, 1024.0f) + 0.5f);
    cfg.wrapMode = t->wrap ? CLAY_TEXT_WRAP_WORDS : CLAY_TEXT_WRAP_NONE;
    if (t->flags & BP_UI_FLAG_TEXT_RIGHT) cfg.textAlignment = CLAY_TEXT_ALIGN_RIGHT;
    else if (t->flags & BP_UI_FLAG_TEXT_CENTER) cfg.textAlignment = CLAY_TEXT_ALIGN_CENTER;
    if (s_tmeta_n < BP_MAX_ELEM_STYLES) {
        s_tmeta[s_tmeta_n] = (BpTextMeta){ .letter_spacing = ls, .flags = t->flags };
        cfg.userData = &s_tmeta[s_tmeta_n++];
    } else bp_warn_once("text meta pool saturated (256)");
    Clay__OpenTextElement(cs, cfg);
}

void bp_ui_clay_push_raw_cmd_z(const BpUiCmd *cmd, const char *opt_text, uint32_t opt_len, int16_t z_index) {
    if (!s_inited || !s_in_frame || !cmd) return;
    if (s_raw_n >= BP_MAX_RAW_CMDS) { bp_warn_once("raw command pool saturated (512)"); return; }
    BpRawSlot *sl = &s_raw[s_raw_n++];
    sl->cmd = *cmd; sl->z = z_index;
    if (opt_text && opt_len > 0) { sl->off = bp_push_text(opt_text, opt_len); sl->len = s_text_n - sl->off; }
    else { sl->off = cmd->text_off; sl->len = cmd->text_len; }
}

void bp_ui_clay_push_raw_cmd(const BpUiCmd *cmd, const char *opt_text, uint32_t opt_len) { bp_ui_clay_push_raw_cmd_z(cmd, opt_text, opt_len, 30); }

static void bp_sort_raw_stable(void) {
    for (uint32_t i = 1; i < s_raw_n; i++) {
        BpRawSlot key = s_raw[i]; uint32_t j = i;
        while (j > 0 && s_raw[j - 1].z > key.z) { s_raw[j] = s_raw[j - 1]; j--; }
        s_raw[j] = key;
    }
}

static void bp_flush_raw_upto(int16_t max_z, uint32_t *cursor) {
    while (*cursor < s_raw_n && s_raw[*cursor].z <= max_z) {
        BpRawSlot *sl = &s_raw[(*cursor)++];
        BpUiCmd c = sl->cmd; c.text_off = sl->off; c.text_len = sl->len;
        bp_emit(&c);
    }
}

void bp_ui_clay_end(float dt_sec, BpUiFrameOutput *out) {
    if (!out) return;
    memset(out, 0, sizeof(*out));
    if (!s_inited || !s_in_frame) return;
    s_in_frame = false;
    if (s_open_elems > 0) {
        bp_warn_once("unclosed elements at frame end; auto-closing");
        while (s_open_elems > 0) { s_open_elems--; Clay__CloseElement(); }
    }
    s_dropped_depth = 0;
    bp_sort_raw_stable();
    uint32_t raw_cursor = 0;
    dt_sec = bp_ui_clampf(dt_sec, 0.0f, 0.1f);
    Clay_RenderCommandArray arr = Clay_EndLayout(dt_sec);
    for (int32_t i = 0; i < arr.length; i++) {
        Clay_RenderCommand *rc = Clay_RenderCommandArray_Get(&arr, i);
        if (!rc) continue;
        if (rc->commandType != CLAY_RENDER_COMMAND_TYPE_SCISSOR_END && rc->zIndex > INT16_MIN)
            bp_flush_raw_upto((int16_t)(rc->zIndex - 1), &raw_cursor);
        BpUiCmd c; memset(&c, 0, sizeof(c));
        c.x = rc->boundingBox.x; c.y = rc->boundingBox.y;
        c.w = rc->boundingBox.width; c.h = rc->boundingBox.height;
        if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_CUSTOM && rc->renderData.custom.customData) {
            const BpUiStyle *st = (const BpUiStyle *)rc->renderData.custom.customData;
            c.kind = st->kind; c.flags = st->flags;
            c.color = st->bg; c.color2 = st->border_or_bg2; c.image_id = st->image_id;
            if (st->kind == BP_UI_CMD_RECT) { c.p0 = st->border_w; }
            else if (st->kind == BP_UI_CMD_GLASS) {
                c.p0 = st->border_w; c.p1 = st->grain_alpha;
                c.p2 = st->rim_alpha; c.p3 = st->shadow_alpha;
            } else if (st->kind == BP_UI_CMD_IMAGE) {
                c.p0 = bp_ui_clampf(st->opacity, 0.0f, 1.0f); c.p1 = st->blur_strength;
            } else if (st->kind == BP_UI_CMD_TICKS) {
                c.p0 = st->tick_arm > 0.0f ? st->tick_arm : s_tick_arm;
                c.p1 = st->border_w > 0.0f ? st->border_w : s_tick_lw;
            } else if (st->kind == BP_UI_CMD_SCRIM_BL) {
                c.p1 = st->opacity > 0.0f ? st->opacity : 1.6f;
                c.p3 = st->blur_strength > 0.0f ? st->blur_strength : 1.0f;
            }
            bp_emit(&c);
            if (st->flags & BP_UI_FLAG_TICKS_EXT) {
                BpUiCmd tk; memset(&tk, 0, sizeof(tk));
                tk.kind = BP_UI_CMD_TICKS;
                tk.x = c.x; tk.y = c.y; tk.w = c.w; tk.h = c.h;
                tk.color = s_tick_ink;
                tk.p0 = st->tick_arm > 0.0f ? st->tick_arm : s_tick_arm;
                tk.p1 = s_tick_lw;
                bp_emit(&tk);
            }
        } else if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_TEXT) {
            const Clay_TextRenderData *td = &rc->renderData.text;
            if (!td->stringContents.chars || td->stringContents.length <= 0) continue;
            c.kind = BP_UI_CMD_TEXT;
            c.color = (BpUiColor){ td->textColor.r, td->textColor.g, td->textColor.b, td->textColor.a };
            c.font_id = td->fontId & 0x0Fu; c.p0 = (float)td->fontSize * 0.5f;
            c.p1 = rc->userData ? ((const BpTextMeta *)rc->userData)->letter_spacing : 0.0f;
            if (rc->userData) c.flags = ((const BpTextMeta *)rc->userData)->flags;
            uintptr_t base = (uintptr_t)s_text, ptr = (uintptr_t)td->stringContents.chars;
            if (ptr >= base && ptr < base + s_text_n) {
                c.text_off = (uint32_t)(ptr - base);
                uint32_t avail = s_text_n - c.text_off;
                c.text_len = (uint32_t)td->stringContents.length < avail ? (uint32_t)td->stringContents.length : avail;
            } else {
                c.text_off = bp_push_text(td->stringContents.chars, (uint32_t)td->stringContents.length);
                c.text_len = s_text_n - c.text_off;
            }
            bp_emit(&c);
        } else if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_SCISSOR_START) {
            c.kind = BP_UI_CMD_CLIP_PUSH;
            c.flags = (rc->renderData.clip.horizontal ? BP_UI_FLAG_CLIP_X : 0u)
                    | (rc->renderData.clip.vertical ? BP_UI_FLAG_CLIP_Y : 0u);
            bp_emit(&c);
        } else if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_SCISSOR_END) {
            c.kind = BP_UI_CMD_CLIP_POP; bp_emit(&c);
        }
    }
    bp_flush_raw_upto(INT16_MAX, &raw_cursor);
    *out = (BpUiFrameOutput){ s_cmds, s_cmd_n, s_text, s_text_n, bp_live_arena_used(), BP_UI_CLAY_ARENA_BYTES };
}
