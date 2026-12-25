#define CLAY_IMPLEMENTATION
#if defined(__clang__) || defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wunused-variable"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#endif
#include "clay.h"
#if defined(__clang__) || defined(__GNUC__)
#pragma GCC diagnostic pop
#endif

#include "bp_ui.h"
#include "bp_ui_assets.h"
#include <stdio.h>
#include <string.h>

#define BP_MAX_ELEM_STYLES 256u
#define BP_MAX_RAW_CMDS    512u
#define BP_MAX_ELEMS       256u
#define BP_MAX_WORDS       512u

#if defined(_MSC_VER)
__declspec(align(16)) static uint8_t s_clay_mem[BP_UI_CLAY_ARENA_BYTES];
#else
_Alignas(16) static uint8_t s_clay_mem[BP_UI_CLAY_ARENA_BYTES];
#endif

typedef struct BpRawSlot { BpUiCmd cmd; uint32_t off; uint32_t len; } BpRawSlot;
typedef struct BpTextMeta { uint16_t flags; uint16_t pad; } BpTextMeta;

static BpUiStyle         s_styles[BP_MAX_ELEM_STYLES];
static BpTextMeta        s_tmeta[BP_MAX_ELEM_STYLES];
static BpUiCmd           s_cmds[BP_UI_MAX_CMDS];
static char              s_text[BP_UI_MAX_TEXT_BYTES];
static BpRawSlot         s_raw[BP_MAX_RAW_CMDS];
static uint32_t          s_style_n, s_tmeta_n, s_cmd_n, s_text_n, s_raw_n, s_arena_min;
static BpUiMeasureTextFn s_measure_fn;
static void             *s_measure_ctx;
static Clay_Context     *s_ctx;
static BpUiColor         s_tick_ink = { 0.9f, 0.9f, 0.9f, 0.55f };
static float             s_tick_arm = 5.5f, s_tick_lw = 1.0f;
static bool              s_inited;

static void bp_err_cb(Clay_ErrorData e) {
    if (e.errorText.chars && e.errorText.length > 0)
        fprintf(stderr, "bloodpaper/clay: %.*s\n", (int)e.errorText.length, e.errorText.chars);
}

static Clay_Dimensions bp_measure_cb(Clay_StringSlice s, Clay_TextElementConfig *cfg, void *u) {
    (void)u;
    Clay_Dimensions d = { 0.0f, 0.0f };
    if (!s.chars || s.length <= 0 || !cfg) return d;
    float fs = (float)cfg->fontSize * 0.5f, ls = (float)cfg->letterSpacing * 0.1f;
    if (s_measure_fn) {
        s_measure_fn(s_measure_ctx, s.chars, (uint32_t)s.length, cfg->fontId, fs, ls, &d.width, &d.height);
    } else {
        float adv = (cfg->fontId >= BP_FONT_MONO_REG) ? 0.60f : 0.54f;
        d.width = (float)s.length * (fs * adv + ls);
        d.height = fs * 1.25f;
    }
    return d;
}

static uint32_t bp_push_text(const char *s, uint32_t len) {
    if (!s || len == 0) return 0;
    if (s_text_n + len > BP_UI_MAX_TEXT_BYTES) len = BP_UI_MAX_TEXT_BYTES - s_text_n;
    uint32_t off = s_text_n;
    if (len > 0) { memcpy(s_text + off, s, len); s_text_n += len; }
    return off;
}

static void bp_emit(const BpUiCmd *c) {
    if (s_cmd_n < BP_UI_MAX_CMDS) s_cmds[s_cmd_n++] = *c;
}

static Clay_SizingAxis bp_axis(uint32_t ty, float v, float mx) {
    Clay_SizingAxis a;
    memset(&a, 0, sizeof(a));
    if (ty == BP_SIZE_FIXED) {
        a.type = CLAY__SIZING_TYPE_FIXED; a.size.minMax.min = v; a.size.minMax.max = v;
    } else if (ty == BP_SIZE_GROW) {
        a.type = CLAY__SIZING_TYPE_GROW; a.size.minMax.min = v; a.size.minMax.max = mx > 0.0f ? mx : 1e6f;
    } else if (ty == BP_SIZE_PERCENT) {
        a.type = CLAY__SIZING_TYPE_PERCENT; a.size.percent = bp_ui_clampf(v, 0.0f, 1.0f);
    } else {
        a.type = CLAY__SIZING_TYPE_FIT; a.size.minMax.min = v; a.size.minMax.max = mx > 0.0f ? mx : 1e6f;
    }
    return a;
}

BpUiErr bp_ui_clay_init(float w, float h, BpUiMeasureTextFn fn, void *ctx) {
    s_measure_fn = fn;
    s_measure_ctx = ctx;
    Clay_SetMaxElementCount((int32_t)BP_MAX_ELEMS);
    Clay_SetMaxMeasureTextCacheWordCount((int32_t)BP_MAX_WORDS);
    uint32_t need = Clay_MinMemorySize();
    if (need > BP_UI_CLAY_ARENA_BYTES) {
        fprintf(stderr, "bloodpaper/clay: need %u > %u\n", need, BP_UI_CLAY_ARENA_BYTES);
        return BP_UI_ERR_OOM;
    }
    s_arena_min = need;
    Clay_Arena ar = Clay_CreateArenaWithCapacityAndMemory(BP_UI_CLAY_ARENA_BYTES, s_clay_mem);
    Clay_Dimensions dm = { w > 0.0f ? w : 1280.0f, h > 0.0f ? h : 760.0f };
    Clay_ErrorHandler eh = { bp_err_cb, NULL };
    s_ctx = Clay_Initialize(ar, dm, eh);
    if (!s_ctx) return BP_UI_ERR_OOM;
    Clay_SetMeasureTextFunction(bp_measure_cb, NULL);
    Clay_SetCullingEnabled(false);
    s_inited = true;
    return BP_UI_OK;
}

uint32_t bp_ui_clay_arena_capacity(void) { return BP_UI_CLAY_ARENA_BYTES; }
uint32_t bp_ui_clay_arena_used(void) { return s_arena_min; }

void bp_ui_clay_set_viewport(float w, float h) {
    if (s_inited) Clay_SetLayoutDimensions((Clay_Dimensions){ w > 0.0f ? w : 1.0f, h > 0.0f ? h : 1.0f });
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
    if (!id || len == 0) return 0;
    Clay_String cs = { .isStaticallyAllocated = false, .length = (int32_t)len, .chars = id };
    return Clay__HashString(cs, index).id;
}

bool bp_ui_clay_pointer_over(uint32_t id_hash) {
    if (!s_inited || id_hash == 0) return false;
    Clay_ElementId eid; memset(&eid, 0, sizeof(eid)); eid.id = id_hash;
    return Clay_PointerOver(eid);
}

void bp_ui_clay_begin(void) {
    if (!s_inited) return;
    s_style_n = s_tmeta_n = s_cmd_n = s_text_n = s_raw_n = 0;
    Clay_BeginLayout();
}

void bp_ui_clay_open(const BpUiElemDesc *d) {
    if (!s_inited || !d) return;
    if (d->id_hash != 0) {
        Clay_ElementId eid; memset(&eid, 0, sizeof(eid)); eid.id = d->id_hash;
        Clay__OpenElementWithId(eid);
    } else {
        Clay__OpenElement();
    }
    Clay_ElementDeclaration decl;
    memset(&decl, 0, sizeof(decl));
    decl.layout.layoutDirection = (d->direction == BP_DIR_COL) ? CLAY_TOP_TO_BOTTOM : CLAY_LEFT_TO_RIGHT;
    decl.layout.sizing.width = bp_axis(d->w_type, d->w_val, d->w_max);
    decl.layout.sizing.height = bp_axis(d->h_type, d->h_val, d->h_max);
    decl.layout.padding = (Clay_Padding){ d->pad_l, d->pad_r, d->pad_t, d->pad_b };
    decl.layout.childGap = d->gap;
    decl.layout.childAlignment.x = (Clay_LayoutAlignmentX)d->align_x;
    decl.layout.childAlignment.y = (Clay_LayoutAlignmentY)d->align_y;
    if (d->clip_x || d->clip_y) {
        decl.clip.horizontal = d->clip_x != 0;
        decl.clip.vertical = d->clip_y != 0;
        decl.clip.childOffset = (Clay_Vector2){ d->scroll_x, d->scroll_y };
    }
    if (d->floating) {
        decl.floating.attachTo = CLAY_ATTACH_TO_ROOT;
        decl.floating.offset = (Clay_Vector2){ d->float_x, d->float_y };
        decl.floating.zIndex = d->z_index;
        decl.floating.attachPoints.element = (Clay_FloatingAttachPointType)d->attach_self;
        decl.floating.attachPoints.parent = (Clay_FloatingAttachPointType)d->attach_self;
        decl.floating.pointerCaptureMode = d->passthrough ? CLAY_POINTER_CAPTURE_MODE_PASSTHROUGH : CLAY_POINTER_CAPTURE_MODE_CAPTURE;
    }
    if (d->style.kind != BP_UI_CMD_NONE && s_style_n < BP_MAX_ELEM_STYLES) {
        BpUiStyle *sl = &s_styles[s_style_n++];
        *sl = d->style;
        decl.custom.customData = sl;
        decl.backgroundColor = (Clay_Color){ sl->bg.r, sl->bg.g, sl->bg.b, sl->bg.a };
    }
    Clay__ConfigureOpenElementPtr(&decl);
}

void bp_ui_clay_close(void) { if (s_inited) Clay__CloseElement(); }

void bp_ui_clay_text(const BpUiTextDesc *t) {
    if (!s_inited || !t || !t->utf8 || t->len == 0) return;
    uint32_t off = bp_push_text(t->utf8, t->len);
    Clay_String cs = { .isStaticallyAllocated = true, .length = (int32_t)(s_text_n - off), .chars = s_text + off };
    Clay_TextElementConfig cfg;
    memset(&cfg, 0, sizeof(cfg));
    cfg.textColor = (Clay_Color){ t->color.r, t->color.g, t->color.b, t->color.a };
    cfg.fontId = t->font_id;
    cfg.fontSize = (uint16_t)(bp_ui_clampf(t->font_size * 2.0f, 2.0f, 512.0f) + 0.5f);
    cfg.letterSpacing = (uint16_t)(bp_ui_clampf(t->letter_spacing * 10.0f, 0.0f, 200.0f) + 0.5f);
    cfg.lineHeight = t->line_height > 0.0f ? (uint16_t)(t->line_height * 2.0f + 0.5f) : 0;
    cfg.wrapMode = t->wrap ? CLAY_TEXT_WRAP_WORDS : CLAY_TEXT_WRAP_NONE;
    if (t->flags & BP_UI_FLAG_TEXT_RIGHT) cfg.textAlignment = CLAY_TEXT_ALIGN_RIGHT;
    else if (t->flags & BP_UI_FLAG_TEXT_CENTER) cfg.textAlignment = CLAY_TEXT_ALIGN_CENTER;
    if (s_tmeta_n < BP_MAX_ELEM_STYLES) {
        s_tmeta[s_tmeta_n] = (BpTextMeta){ t->flags, 0 };
        cfg.userData = &s_tmeta[s_tmeta_n++];
    }
    Clay__OpenTextElement(cs, cfg);
}

void bp_ui_clay_push_raw_cmd(const BpUiCmd *cmd, const char *opt_text, uint32_t opt_len) {
    if (!cmd || s_raw_n >= BP_MAX_RAW_CMDS) return;
    BpRawSlot *sl = &s_raw[s_raw_n++];
    sl->cmd = *cmd;
    if (opt_text && opt_len > 0) {
        sl->off = bp_push_text(opt_text, opt_len);
        sl->len = s_text_n - sl->off;
    } else {
        sl->off = cmd->text_off; sl->len = cmd->text_len;
    }
}

void bp_ui_clay_end(float dt_sec, BpUiFrameOutput *out) {
    if (!out) return;
    memset(out, 0, sizeof(*out));
    if (!s_inited) return;
    Clay_RenderCommandArray arr = Clay_EndLayout(dt_sec);
    for (int32_t i = 0; i < arr.length; i++) {
        Clay_RenderCommand *rc = Clay_RenderCommandArray_Get(&arr, i);
        if (!rc) continue;
        BpUiCmd c;
        memset(&c, 0, sizeof(c));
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
                c.p0 = st->opacity > 0.0f ? st->opacity : 1.0f; c.p1 = st->blur_strength;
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
            c.font_id = td->fontId;
            c.p0 = (float)td->fontSize * 0.5f;
            c.p1 = (float)td->letterSpacing * 0.1f;
            if (rc->userData) c.flags = ((const BpTextMeta *)rc->userData)->flags;
            if (td->stringContents.chars >= s_text && td->stringContents.chars < s_text + s_text_n) {
                c.text_off = (uint32_t)(td->stringContents.chars - s_text);
                c.text_len = (uint32_t)td->stringContents.length;
            } else {
                c.text_off = bp_push_text(td->stringContents.chars, (uint32_t)td->stringContents.length);
                c.text_len = s_text_n - c.text_off;
            }
            bp_emit(&c);
        } else if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_SCISSOR_START) {
            c.kind = BP_UI_CMD_CLIP_PUSH; bp_emit(&c);
        } else if (rc->commandType == CLAY_RENDER_COMMAND_TYPE_SCISSOR_END) {
            c.kind = BP_UI_CMD_CLIP_POP; bp_emit(&c);
        }
    }
    for (uint32_t i = 0; i < s_raw_n; i++) {
        BpUiCmd c = s_raw[i].cmd; c.text_off = s_raw[i].off; c.text_len = s_raw[i].len;
        bp_emit(&c);
    }
    *out = (BpUiFrameOutput){ s_cmds, s_cmd_n, s_text, s_text_n, s_arena_min, BP_UI_CLAY_ARENA_BYTES };
}
