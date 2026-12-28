//! Anti-slop 0px Bauhaus + Morning-Dew Liquid Glass view builder matching `docs/DESIGN.md` (`01..04.jpg`).

use crate::clay::{elem_fill_w_hug_h, elem_fixed, elem_floating, HitAction, UiBuilder};
use crate::ffi::*;
use crate::state::{
    live_fx_desc, studio_fx_desc, studio_fx_filtered, AspectFilter, ContentPurity,
    DepthModelUiState, FilterTab, FitMode, FxCategory, FxPalette, GuiState, GuiView,
    ItemKind, ItemSource, KindFilter, LibraryItem, LiveFxId, ResolutionFilter, SourceFetchStatus,
    StudioFxId, WallhavenCategory, WallhavenSorting, STUDIO_INDEX_ROW_H,
    STUDIO_INDEX_VISIBLE_ROWS, ALL_FX_CATEGORIES, ALL_FX_PALETTES, ALL_LIVE_FX, ALL_STUDIO_FX,
    ALL_WALLHAVEN_SORTINGS, ALL_WALLHAVEN_TOPICS, ALL_WALLHAVEN_TOP_RANGES,
    WALLHAVEN_COLOR_SWATCHES,
};
use crate::text_fit::{tail_with_ellipsis, truncate_with_ellipsis};
use crate::theme::{
    adaptive_index_ink, resolve_theme_palette, snap_hairline_pt, theme_palette, ThemePalette,
    ALL_THEMES,
};
use crate::virtual_grid::{
    VisibleWindow, DEFAULT_OVERSCAN_PX, MASONRY_TOP_INSET, MIN_VIEWPORT_H, MIN_VIEWPORT_W,
};
use crate::{Frame, UiContext};

/// Persistent Command Blade geometry constants (safe around macOS traffic lights & Win11 caption controls).
pub const CMD_BLADE_W: f32 = 820.0;
pub const CMD_BLADE_H: f32 = 40.0;
pub const CMD_BLADE_TOP: f32 = 24.0;
pub const LIBRARY_TOP_INSET: f32 = MASONRY_TOP_INSET;
pub const FILTER_BLADE_W: f32 = 816.0;
pub const FILTER_BLADE_H: f32 = 40.0;
pub const TOPIC_STRIP_H: f32 = 26.0;
pub const FILTER_POPOVER_W: f32 = 480.0;
pub const FILTER_POPOVER_H: f32 = 348.0;
pub const FX_SLAB_W: f32 = 384.0;
pub const SWISS_INDEX_W: f32 = 264.0;
pub const STUDIO_DRAWER_HEADER_H: f32 = 34.0;
pub const STUDIO_DRAWER_ROW_H: f32 = 54.0;
/// Sentinel code carried via `HitAction::SetFxMode(FX_RESET_SENTINEL)` for the Studio `[ RESET ]` button.
pub const FX_RESET_SENTINEL: u8 = 255;
/// Sentinel code carried via `HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL)` for the Library Search `[ × ]` button.
pub const LIB_CLEAR_SEARCH_SENTINEL: u8 = 254;
/// Sentinel code carried via `HitAction::SetFilter(LIB_RETRY_SENTINEL)` for the Library `[ RETRY ]` button.
pub const LIB_RETRY_SENTINEL: u8 = 255;
/// Sentinel codes carried via `HitAction::SetRenderScale` for `LAUNCH AT LOGIN: ON | OFF`.
pub const AUTOSTART_ENABLE_SENTINEL: u8 = 254;
pub const AUTOSTART_DISABLE_SENTINEL: u8 = 255;

#[inline]
fn snap_pt(v: f32, scale: f32) -> f32 {
    let s = scale.max(1.0);
    (v * s).round() / s
}

#[inline]
fn finite_clamp(v: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { default }
}

struct FrameAbortGuard(bool);
impl Drop for FrameAbortGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { bp_ui_clay_abort_frame() };
        }
    }
}

pub fn cmd_blade_origin(vw: f32) -> (f32, f32, f32) {
    let vw = if vw.is_finite() { vw.max(1.0) } else { MIN_VIEWPORT_W };
    let max_w = (vw - 24.0).max(320.0);
    // Reserve 140pt symmetric side clearance on >= 960pt viewports so both macOS traffic lights
    // (76pt left) and Windows 11 caption buttons (136pt right) stay clear at 1024px and up.
    let w = CMD_BLADE_W.min((vw - 280.0).max(680.0)).min(max_w);
    // Symmetric horizontal margins; apply the traffic-light/caption left inset only when the
    // spare width supports it so the right margin never collapses to `0 pt` on narrow windows.
    let spare = (vw - w).max(0.0);
    let inset = if spare >= 160.0 { 80.0 } else { 0.0 };
    let x = ((vw - w) * 0.5).clamp(inset, (spare - inset).max(inset));
    (x, CMD_BLADE_TOP, w)
}

fn active_palette(state: &GuiState) -> ThemePalette {
    let faded = state.motion.theme_fade.current();
    if !state.auto_adapt {
        return faded;
    }
    let (live, _) =
        resolve_theme_palette(state.theme_id, true, state.wallpaper_luma, state.auto_adapt_dark);
    if faded.is_dark == live.is_dark
        && (faded.ground.r - live.ground.r).abs() < 0.01
        && (faded.accent.r - live.accent.r).abs() < 0.01
    {
        faded
    } else {
        live
    }
}

fn format_thousands(n: u32) -> String {
    let raw = n.to_string();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (i, &ch) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch as char);
    }
    out
}

/// Draw a pixel-aligned 11x11 pt octagonal Bauhaus magnifying glass + 45-degree handle
/// using crisp physical-pixel snapped `BP_UI_CMD_RECT` primitives (zero font dependency).
fn draw_search_loupe(b: &mut UiBuilder, ox: f32, oy: f32, col: BpUiColor) {
    let s = b.scale.max(1.0);
    let snap = |v: f32| (v * s).round() / s;
    let sx = snap(ox);
    let sy = snap(oy);
    let clear = BpUiColor::clear();
    // 8x8 octagonal lens ring
    b.raw_rect(snap(sx + 2.0), sy, 4.0, 1.0, col, clear, 0.0);
    b.raw_rect(snap(sx + 2.0), snap(sy + 7.0), 4.0, 1.0, col, clear, 0.0);
    b.raw_rect(sx, snap(sy + 2.0), 1.0, 4.0, col, clear, 0.0);
    b.raw_rect(snap(sx + 7.0), snap(sy + 2.0), 1.0, 4.0, col, clear, 0.0);
    // 4 crisp 45-degree octagonal chamfers
    b.raw_rect(snap(sx + 1.0), snap(sy + 1.0), 1.0, 1.0, col, clear, 0.0);
    b.raw_rect(snap(sx + 6.0), snap(sy + 1.0), 1.0, 1.0, col, clear, 0.0);
    b.raw_rect(snap(sx + 1.0), snap(sy + 6.0), 1.0, 1.0, col, clear, 0.0);
    b.raw_rect(snap(sx + 6.0), snap(sy + 6.0), 1.0, 1.0, col, clear, 0.0);
    // 45-degree handle extending cleanly from (7,7) to (10,10) inside the 11x11 pt box
    if s >= 1.5 {
        for k in 0..=6 {
            let d = 7.0 + k as f32 * 0.5;
            b.raw_rect(snap(sx + d), snap(sy + d), 1.0, 1.0, col, clear, 0.0);
        }
    } else {
        for k in 0..=3 {
            let d = 7.0 + k as f32;
            b.raw_rect(snap(sx + d), snap(sy + d), 1.0, 1.0, col, clear, 0.0);
        }
    }
}

/// Build an entire UI frame via `clay.h` static arena and return hit regions + lifetime-bound [`Frame`].
pub fn build_frame<'a>(
    ctx: &'a mut UiContext,
    state: &GuiState,
    dt_sec: f32,
) -> (Frame<'a>, Vec<crate::clay::HitRegion>) {
    let (out, hits, _win) = build_frame_with_window(ctx, state, dt_sec);
    (out, hits)
}

/// Build an entire UI frame via `clay.h` and also return the shared [`VisibleWindow`]
/// used for Library render, hover, hit-test, and async thumbnail scheduling.
pub fn build_frame_with_window<'a>(
    ctx: &'a mut UiContext,
    state: &GuiState,
    dt_sec: f32,
) -> (Frame<'a>, Vec<crate::clay::HitRegion>, VisibleWindow) {
    let vw = state.viewport_w.max(MIN_VIEWPORT_W);
    let vh = state.viewport_h.max(MIN_VIEWPORT_H);
    let scale = state.ui_scale.max(1.0);
    let pal = active_palette(state);
    let lw = snap_hairline_pt(1.0, scale);

    // Compute ONE VisibleWindow per frame for Library directly from the precomputed MasonryLayout.
    // Never rebuild a throwaway MasonryLayout inside draw on signature mismatch (`O2.3`).
    let lib_window = if state.view == GuiView::Library {
        state
            .masonry
            .visible_window(state.scroll_y, vh, DEFAULT_OVERSCAN_PX)
    } else {
        VisibleWindow::default()
    };

    unsafe {
        bp_ui_clay_set_viewport(vw, vh);
        bp_ui_clay_begin();
        bp_ui_clay_set_tick_color(pal.tick_ink, 5.5, lw);
    }
    let mut abort_guard = FrameAbortGuard(true);

    let mut b = UiBuilder::new(scale);

    // Root container
    let mut root = elem_fixed(UiBuilder::hash("root", 0), BP_DIR_COL, vw, vh);
    root.style.kind = BP_UI_CMD_RECT;
    root.style.bg = pal.ground;
    b.open(&root);

    // Layer 0 (full-bleed edge-to-edge canvas / virtualized masonry wall)
    match state.view {
        GuiView::Studio => draw_studio_canvas(state, &mut b, &pal, vw, vh),
        GuiView::Library => draw_library_masonry(state, &lib_window, &mut b, &pal, vw, vh),
        GuiView::Displays => draw_displays_backdrop(state, &mut b, &pal, vw, vh),
    }

    // Trigger 1/4-res Dual-Kawase blur capture right after Layer 0 (z=2) before floating glass slabs draw.
    let mut blur = elem_floating(UiBuilder::hash("blur_cap", 0), 0.0, 0.0, 0.0, 0.0, false, 2, true);
    blur.style.kind = BP_UI_CMD_BLUR_CAPTURE;
    b.open(&blur);
    b.close();

    // Floating overlays specific to each view
    match state.view {
        GuiView::Studio => draw_studio_overlays(state, &mut b, &pal, vw, vh),
        GuiView::Library => draw_library_overlays(state, &lib_window, &mut b, &pal, vw, vh),
        GuiView::Displays => draw_displays_overlays(state, &mut b, &pal, vw, vh),
    }

    // Shared persistent Top Command Blade across all 3 views
    draw_top_command_blade(state, &mut b, &pal, vw);

    // Crisp 0px Bauhaus status toast/pill whenever `state.status_is_visible()` is true (`ADR-0011`).
    if state.status_is_visible() {
        draw_status_toast(state, &mut b, &pal, vw, vh, lw);
    }

    b.close(); // root

    // Drag-and-Drop drafting overlay (`+ DROP MEDIA TO IMPORT +`)
    let drop_a = state.motion.drop_overlay_alpha.value.clamp(0.0, 1.0);
    if drop_a > 0.02 {
        b.cur_z = 30;
        draw_drop_overlay(&mut b, &pal, vw, vh, drop_a);
    }

    b.sort_hits_by_z();
    let mut out = BpUiFrameOutput::empty();
    unsafe { bp_ui_clay_end(dt_sec, &mut out) }
    abort_guard.0 = false;
    (Frame::from_raw(ctx, out), b.hits, lib_window)
}

fn status_toast_rect(state: &GuiState, vw: f32, vh: f32) -> Option<(f32, f32, f32, f32, f32)> {
    let raw = state.status.trim();
    if raw.is_empty() || !state.status_is_visible() {
        return None;
    }
    let min_x = if state.view == GuiView::Studio {
        let (dx, _, dw, _) = studio_drawer_rect(state);
        dx + dw + 12.0
    } else {
        32.0
    };
    let max_right = (vw - 24.0).max(min_x + 186.0);
    let avail_w = (max_right - min_x).max(186.0);
    let max_tw = (vw - 64.0).clamp(220.0, 560.0).min(avail_w);
    let max_text_w = (max_tw - 56.0).max(110.0);
    let msg = raw.to_uppercase();
    let est_w = crate::text_fit::estimate_text_width(&msg, BP_FONT_MONO_SEMI, 8.8, 0.25);
    let tw = (est_w + 56.0).clamp(186.0f32.min(max_tw), max_tw);
    let actual_text_w = (tw - 56.0).min(max_text_w).max(80.0);
    let th = 26.0;
    let centered_x = (vw - tw) * 0.5;
    let tx = if state.view == GuiView::Studio {
        centered_x.clamp(min_x, (max_right - tw).max(min_x))
    } else {
        centered_x
    };
    let ty = if state.view == GuiView::Displays {
        if vh < 520.0 { vh - th - 4.0 } else { vh - th - 22.0 }
    } else {
        CMD_BLADE_TOP + CMD_BLADE_H + 10.0
    };
    Some((tx, ty, tw, th, actual_text_w))
}

fn draw_status_toast(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    vw: f32,
    vh: f32,
    lw: f32,
) {
    let Some((tx, ty, tw, th, actual_text_w)) = status_toast_rect(state, vw, vh) else {
        return;
    };
    let raw = state.status.trim();
    b.cur_z = 20;
    let is_err = state.status_is_error();
    let is_busy = state.status_is_busy();
    let msg = raw.to_uppercase();
    let fitted = truncate_with_ellipsis(&msg, actual_text_w, BP_FONT_MONO_SEMI, 8.8, 0.25);
    let hovered = state.hovered_hit == Some(HitAction::DismissStatus);
    let border = if is_err {
        pal.accent
    } else if hovered {
        pal.ink.with_alpha(0.45)
    } else {
        pal.hairline
    };
    b.raw_glass(tx, ty, tw, th, pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.76)), border, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
    b.raw_ticks(tx, ty, tw, th, if is_err { pal.accent } else { pal.tick_ink }, 4.0, lw, false);
    b.hit(HitAction::DismissStatus, tx, ty, tw, th);
    let dot_col = if is_err || is_busy { pal.accent } else { pal.ink };
    b.raw_rect(tx + 11.0, ty + 10.5, 5.0, 5.0, dot_col, BpUiColor::clear(), 0.0);
    b.raw_text(&fitted, tx + 23.0, ty, actual_text_w, th, BP_FONT_MONO_SEMI, 8.8, pal.ink, 0.25, BP_UI_FLAG_TEXT_VCENTER);
    // Subtle clickable `×` dismiss affordance on the right edge
    let x_div = tx + tw - 24.0;
    if hovered {
        b.raw_rect(x_div, ty + 1.0, 23.0, th - 2.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
    }
    b.raw_line(x_div, ty + 6.0, x_div, ty + th - 6.0, pal.hairline.with_alpha(0.65), lw, false, 0.0);
    b.raw_text(
        "\u{00D7}",
        x_div + 2.0,
        ty,
        20.0,
        th,
        BP_FONT_SANS_MED,
        10.5,
        if hovered { pal.ink } else { pal.muted },
        0.0,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
}

fn draw_studio_canvas(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    if state.hero_image_id > 0 {
        let mut img = elem_fixed(UiBuilder::hash("hero", 0), BP_DIR_COL, vw, vh);
        img.style.kind = BP_UI_CMD_IMAGE;
        img.style.flags = BP_UI_FLAG_IMAGE_COVER;
        img.style.image_id = state.hero_image_id;
        img.style.opacity = 1.0;
        b.open(&img);
        b.close();
    } else {
        let mut bg = elem_fixed(UiBuilder::hash("hero_bg", 0), BP_DIR_COL, vw, vh);
        bg.style.kind = BP_UI_CMD_RECT;
        bg.style.flags = BP_UI_FLAG_RECT_GRAD;
        bg.style.bg = if pal.is_dark {
            BpUiColor::srgb(48, 53, 60, 1.0)
        } else {
            BpUiColor::srgb(245, 240, 232, 1.0)
        };
        bg.style.border_or_bg2 = if pal.is_dark {
            BpUiColor::srgb(28, 32, 38, 1.0)
        } else {
            BpUiColor::srgb(220, 212, 198, 1.0)
        };
        b.open(&bg);
        b.close();
    }
}

/// Shared geometry for Studio's collapsible left `SAVED` wallpaper drawer (collapsed pill vs expanded slab).
pub fn studio_drawer_rect(state: &GuiState) -> (f32, f32, f32, f32) {
    let vw = state.viewport_w.max(MIN_VIEWPORT_W);
    let vh = state.viewport_h.max(MIN_VIEWPORT_H);
    let x = 24.0;
    let y = 84.0;
    if !state.studio_drawer_open {
        return (x, y, 114.0, 28.0);
    }
    let fx_w = fx_slab_width(vw);
    let fx_x = vw - if vw < 720.0 { 24.0 } else { 32.0 } - fx_w;
    let w = 272.0f32.min((fx_x - 16.0 - x).max(168.0));
    let h = (vh - 112.0).max(200.0);
    (x, y, w, h)
}

/// Maximum vertical scroll offset in logical points for the Studio `SAVED` drawer list.
pub fn studio_drawer_max_scroll_y(state: &GuiState) -> f32 {
    let saved = state.visible_saved_items();
    if !state.studio_drawer_open || saved.is_empty() {
        return 0.0;
    }
    let (_, _, _, h) = studio_drawer_rect(state);
    let list_h = (h - STUDIO_DRAWER_HEADER_H).max(1.0);
    let content_h = saved.len() as f32 * STUDIO_DRAWER_ROW_H;
    (content_h - list_h).max(0.0)
}

fn draw_studio_saved_drawer(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    lw: f32,
) {
    let (dx, dy, dw, dh) = studio_drawer_rect(state);
    let saved_items = state.visible_saved_items();
    b.cur_z = 13;

    if !state.studio_drawer_open {
        let hovered = state.hovered_hit == Some(HitAction::ToggleStudioDrawer);
        let fill = pal
            .glass_fill
            .with_alpha(pal.glass_fill.a.max(if hovered { 0.84 } else { 0.76 }));
        let border = if hovered { pal.accent } else { pal.hairline };
        b.raw_glass(
            dx,
            dy,
            dw,
            dh,
            fill,
            border,
            lw,
            pal.grain_alpha,
            pal.rim_alpha,
            pal.shadow_alpha,
            false,
        );
        b.raw_ticks(dx, dy, dw, dh, pal.tick_ink, 4.5, lw, false);
        b.blocker(dx, dy, dw, dh);
        let label = format!("\u{25B8} SAVED \u{00B7} {}", saved_items.len());
        let fitted = truncate_with_ellipsis(&label, dw - 12.0, BP_FONT_MONO_SEMI, 8.6, 0.22);
        b.raw_text(
            &fitted,
            dx + 6.0,
            dy,
            dw - 12.0,
            dh,
            BP_FONT_MONO_SEMI,
            8.6,
            if hovered { pal.ink } else { pal.ink.with_alpha(0.92) },
            0.22,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::ToggleStudioDrawer, dx, dy, dw, dh);
        return;
    }

    // Expanded sharp 0px frosted left drawer
    b.raw_glass(
        dx,
        dy,
        dw,
        dh,
        pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.80)),
        pal.hairline,
        lw,
        pal.grain_alpha,
        pal.rim_alpha,
        pal.shadow_alpha,
        false,
    );
    b.raw_ticks(dx, dy, dw, dh, pal.tick_ink, 5.5, lw, false);
    b.blocker(dx, dy, dw, dh);

    // Header (`h = 34`): accent square + `SAVED · N` + clickable `[ × ]` collapse button
    let hdr_h = STUDIO_DRAWER_HEADER_H;
    b.raw_rect(
        snap_pt(dx + 12.0, b.scale),
        snap_pt(dy + (hdr_h - 5.0) * 0.5, b.scale),
        5.0,
        5.0,
        pal.accent,
        BpUiColor::clear(),
        0.0,
    );
    let hdr_txt = format!("SAVED \u{00B7} {}", saved_items.len());
    let hdr_w = (dw - 60.0).max(64.0);
    let hdr_fitted = truncate_with_ellipsis(&hdr_txt, hdr_w, BP_FONT_SANS_BOLD, 9.6, 0.32);
    b.raw_text(
        &hdr_fitted,
        dx + 23.0,
        dy,
        hdr_w,
        hdr_h,
        BP_FONT_SANS_BOLD,
        9.6,
        pal.ink,
        0.32,
        BP_UI_FLAG_TEXT_VCENTER,
    );

    let close_hovered = state.hovered_hit == Some(HitAction::ToggleStudioDrawer);
    let close_x = snap_pt(dx + dw - 32.0, b.scale);
    let close_y = snap_pt(dy + (hdr_h - 22.0) * 0.5, b.scale);
    b.raw_rect(
        close_x,
        close_y,
        22.0,
        22.0,
        if close_hovered {
            pal.ink.with_alpha(0.10)
        } else {
            BpUiColor::clear()
        },
        if close_hovered {
            pal.accent
        } else {
            pal.control_border
        },
        lw,
    );
    b.raw_text(
        "\u{00D7}",
        close_x,
        close_y,
        22.0,
        22.0,
        BP_FONT_SANS_MED,
        11.0,
        if close_hovered { pal.ink } else { pal.muted },
        0.0,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(HitAction::ToggleStudioDrawer, close_x - 4.0, dy, 30.0, hdr_h);
    b.raw_line(dx + 1.0, dy + hdr_h, dx + dw - 1.0, dy + hdr_h, pal.hairline, lw, false, 0.0);

    let list_y = dy + hdr_h;
    let list_h = (dh - hdr_h).max(1.0);

    if saved_items.is_empty() {
        let mid_y = list_y + list_h * 0.5;
        let pad_x = 12.0;
        let msg_w = (dw - pad_x * 2.0).max(80.0);
        let title = truncate_with_ellipsis(
            "NO SAVED WALLPAPERS YET",
            msg_w,
            BP_FONT_SANS_SEMI,
            9.2,
            0.28,
        );
        b.raw_text(
            &title,
            dx + pad_x,
            mid_y - 18.0,
            msg_w,
            16.0,
            BP_FONT_SANS_SEMI,
            9.2,
            pal.ink,
            0.28,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        let sub_full = "APPLY OR IMPORT ANY WALLPAPER TO KEEP IT HERE";
        if crate::text_fit::estimate_text_width(sub_full, BP_FONT_MONO_REG, 7.4, 0.14) <= msg_w {
            b.raw_text(
                sub_full,
                dx + pad_x,
                mid_y + 2.0,
                msg_w,
                14.0,
                BP_FONT_MONO_REG,
                7.4,
                pal.muted,
                0.14,
                BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
            );
        } else {
            let sub_a = truncate_with_ellipsis(
                "APPLY OR IMPORT ANY WALLPAPER",
                msg_w,
                BP_FONT_MONO_REG,
                7.6,
                0.16,
            );
            b.raw_text(
                &sub_a,
                dx + pad_x,
                mid_y + 1.0,
                msg_w,
                13.0,
                BP_FONT_MONO_REG,
                7.6,
                pal.muted,
                0.16,
                BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
            );
            b.raw_text(
                "TO KEEP IT HERE",
                dx + pad_x,
                mid_y + 15.0,
                msg_w,
                13.0,
                BP_FONT_MONO_REG,
                7.6,
                pal.muted,
                0.16,
                BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
            );
        }
        return;
    }

    let max_scroll = studio_drawer_max_scroll_y(state);
    let scroll = if state.studio_drawer_scroll_y.is_finite() {
        state.studio_drawer_scroll_y.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let active_sel = state.effective_selected_id();
    let row_h = STUDIO_DRAWER_ROW_H;

    b.raw_clip_push(dx + 1.0, list_y, (dw - 2.0).max(1.0), list_h);
    for (idx, item) in saved_items.iter().enumerate() {
        let ry = list_y + idx as f32 * row_h - scroll;
        if ry + row_h <= list_y || ry >= list_y + list_h {
            continue;
        }
        let is_active = active_sel == Some(item.id);
        let row_hovered = state.hovered_hit == Some(HitAction::SelectSavedAsset(item.id));
        let apply_hovered = state.hovered_hit == Some(HitAction::ApplySavedAsset(item.id));

        if is_active {
            b.raw_rect(
                dx + 1.0,
                ry,
                dw - 2.0,
                row_h,
                pal.accent.with_alpha(if pal.is_dark { 0.14 } else { 0.09 }),
                BpUiColor::clear(),
                0.0,
            );
            b.raw_rect(
                dx + 1.0,
                ry + 1.0,
                3.0,
                row_h - 2.0,
                pal.accent,
                BpUiColor::clear(),
                0.0,
            );
        } else if row_hovered || apply_hovered {
            b.raw_rect(
                dx + 1.0,
                ry,
                dw - 2.0,
                row_h,
                pal.ink.with_alpha(0.07),
                BpUiColor::clear(),
                0.0,
            );
        }

        // 64x40 cover thumbnail on left
        let tx = snap_pt(dx + 10.0, b.scale);
        let ty = snap_pt(ry + (row_h - 40.0) * 0.5, b.scale);
        if item.thumb_image_id >= 2 {
            b.raw_image(tx, ty, 64.0, 40.0, item.thumb_image_id, 1.0, true, false);
            b.raw_rect(
                tx,
                ty,
                64.0,
                40.0,
                BpUiColor::clear(),
                if is_active { pal.accent } else { pal.hairline },
                lw,
            );
        } else {
            let ph_fill = if pal.is_dark {
                BpUiColor::srgb(38, 43, 50, 0.92)
            } else {
                BpUiColor::srgb(224, 227, 230, 0.92)
            };
            b.raw_rect(tx, ty, 64.0, 40.0, ph_fill, pal.hairline, lw);
            b.raw_text(
                item.kind.code(),
                tx,
                ty,
                64.0,
                40.0,
                BP_FONT_MONO_SEMI,
                8.2,
                pal.muted,
                0.25,
                BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
            );
        }

        // Quick-apply [ ▶ ] button (24x24) on right edge
        let ax = snap_pt(dx + dw - 34.0, b.scale);
        let ay = snap_pt(ry + (row_h - 24.0) * 0.5, b.scale);
        b.raw_rect(
            ax,
            ay,
            24.0,
            24.0,
            if apply_hovered {
                pal.accent
            } else {
                pal.ink.with_alpha(0.06)
            },
            if apply_hovered {
                pal.accent
            } else {
                pal.control_border
            },
            lw,
        );
        b.raw_text(
            "\u{25B6}",
            ax,
            ay,
            24.0,
            24.0,
            BP_FONT_SANS_SEMI,
            8.2,
            if apply_hovered { pal.accent_ink } else { pal.ink },
            0.0,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );

        // Title (1 line truncated) + mono subtitle (`WALLHAVEN · 4K`, `GALLERY · 4K`, `LOCAL · VID`)
        let text_x = tx + 64.0 + 10.0;
        let text_w = (ax - 8.0 - text_x).max(40.0);
        let title_font = if is_active {
            BP_FONT_SANS_SEMI
        } else {
            BP_FONT_SANS_MED
        };
        let fitted_title = truncate_with_ellipsis(&item.title, text_w, title_font, 9.5, 0.22);
        b.raw_text(
            &fitted_title,
            text_x,
            ry + 10.0,
            text_w,
            16.0,
            title_font,
            9.5,
            pal.ink,
            0.22,
            BP_UI_FLAG_TEXT_VCENTER,
        );
        let sub_raw = format!("{} \u{00B7} {}", item.source_label, item.kind.code());
        let fitted_sub = truncate_with_ellipsis(&sub_raw, text_w, BP_FONT_MONO_REG, 7.8, 0.18);
        b.raw_text(
            &fitted_sub,
            text_x,
            ry + 28.0,
            text_w,
            14.0,
            BP_FONT_MONO_REG,
            7.8,
            if is_active { pal.accent_text } else { pal.muted },
            0.18,
            BP_UI_FLAG_TEXT_VCENTER,
        );

        if idx + 1 < saved_items.len() {
            b.raw_line(
                dx + 10.0,
                ry + row_h,
                dx + dw - 10.0,
                ry + row_h,
                pal.hairline.with_alpha(0.55),
                lw,
                false,
                0.0,
            );
        }

        // Intersect row & quick-apply hitboxes cleanly with the clipped list viewport.
        let hit_top = ry.max(list_y);
        let hit_bot = (ry + row_h).min(list_y + list_h);
        if hit_bot - hit_top >= 8.0 {
            let sel_w = (ax - 2.0 - dx).max(40.0);
            b.hit(
                HitAction::SelectSavedAsset(item.id),
                dx,
                hit_top,
                sel_w,
                hit_bot - hit_top,
            );
        }
        let app_top = (ay - 2.0).max(list_y);
        let app_bot = (ay + 26.0).min(list_y + list_h);
        if app_bot - app_top >= 8.0 {
            b.hit(
                HitAction::ApplySavedAsset(item.id),
                ax - 2.0,
                app_top,
                28.0,
                app_bot - app_top,
            );
        }
    }
    b.raw_clip_pop();

    // Subtle 2px scroll thumb along right edge of list when content overflows
    if max_scroll > 0.5 {
        let content_h = saved_items.len() as f32 * row_h;
        let thumb_h = (list_h * (list_h / content_h)).clamp(18.0, list_h);
        let thumb_y = list_y + (scroll / max_scroll) * (list_h - thumb_h);
        b.raw_rect(
            snap_pt(dx + dw - 3.5, b.scale),
            snap_pt(thumb_y, b.scale),
            2.0,
            thumb_h,
            pal.muted.with_alpha(0.68),
            BpUiColor::clear(),
            0.0,
        );
    }
}

fn draw_studio_overlays(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    let lw = snap_hairline_pt(1.0, b.scale);

    let fx_w = fx_slab_width(vw);
    let idx_x = if vw < 720.0 { 24.0 } else { 32.0 };
    let idx_right_gap = 16.0;
    let fx_x = vw - if vw < 720.0 { 24.0 } else { 32.0 } - fx_w;
    let idx_w = SWISS_INDEX_W.min((fx_x - idx_right_gap - idx_x).max(160.0));

    let total_items = state.items.len();
    let max_rows = total_items.min(STUDIO_INDEX_VISIBLE_ROWS);
    let row_h = STUDIO_INDEX_ROW_H;
    let idx_h = max_rows as f32 * row_h;
    let idx_y = vh - 28.0 - idx_h;

    // 1. Optional draggable on-canvas A/B Split Wipe hairline + badge + centered drag grip (z=5..11, below slabs z=12)
    if state.split_enabled {
        b.cur_z = 5;
        let split_ratio = state.motion.split_pos.value.clamp(0.05, 0.95);
        let sx = (split_ratio * vw).round();
        let line_col = if pal.is_dark {
            BpUiColor::srgb(244, 246, 249, 0.90)
        } else {
            BpUiColor::srgb(24, 26, 30, 0.85)
        };
        b.raw_line(sx, 0.0, sx, vh, line_col, lw, false, 0.0);
        let badge_w = 152.0;
        let badge_h = 24.0;
        let (drw_x, drw_y, drw_w, drw_h) = studio_drawer_rect(state);
        let badge_min_x = (drw_x + drw_w + 12.0).min((vw - badge_w - 16.0).max(16.0));
        let badge_max_x = (vw - badge_w - 16.0).max(badge_min_x);
        let bx = (sx - badge_w * 0.5).clamp(badge_min_x, badge_max_x);
        let by = if state.status_is_visible() {
            CMD_BLADE_TOP + CMD_BLADE_H + 46.0
        } else {
            CMD_BLADE_TOP + CMD_BLADE_H + 20.0
        };
        let split_hovered = state.hovered_hit == Some(HitAction::DragSplitWipe)
            || state.active_drag == crate::state::ActiveDrag::SplitWipe;
        b.cur_z = 11;
        b.raw_glass(
            bx,
            by,
            badge_w,
            badge_h,
            pal.glass_fill.with_alpha(pal.glass_fill.a.max(if split_hovered { 0.84 } else { 0.74 })),
            if split_hovered { pal.accent } else { pal.hairline },
            lw,
            pal.grain_alpha,
            pal.rim_alpha,
            pal.shadow_alpha,
            false,
        );
        b.raw_ticks(bx, by, badge_w, badge_h, if split_hovered { pal.accent } else { pal.tick_ink }, 4.0, lw, false);
        // Clip the vertical drag strip around the Swiss Index rect so it never hijacks row clicks.
        let strip_x = sx - 16.0;
        let strip_w = 32.0;
        let overlaps_index = !state.studio_drawer_open
            && max_rows > 0
            && strip_x < idx_x + idx_w
            && idx_x < strip_x + strip_w;
        if overlaps_index {
            if idx_y > 0.0 {
                b.hit(HitAction::DragSplitWipe, strip_x, 0.0, strip_w, idx_y);
            }
            let below_y = idx_y + idx_h;
            if below_y < vh {
                b.hit(HitAction::DragSplitWipe, strip_x, below_y, strip_w, vh - below_y);
            }
        } else {
            b.hit(HitAction::DragSplitWipe, strip_x, 0.0, strip_w, vh);
        }
        // Centered sharp 10x26pt drag grip on the hairline when clear of Swiss Index, Saved Drawer & FX Slab.
        let grip_w = 10.0;
        let grip_h = 26.0;
        let gx = snap_pt(sx - grip_w * 0.5, b.scale);
        let gy = snap_pt(vh * 0.5 - grip_h * 0.5, b.scale);
        let (_, slab_y, _, slab_h) = fx_slab_rect(state);
        let grip_hits_idx = !state.studio_drawer_open
            && max_rows > 0
            && gx < idx_x + idx_w
            && idx_x < gx + grip_w
            && gy < idx_y + idx_h
            && idx_y < gy + grip_h;
        let grip_hits_drawer = state.studio_drawer_open
            && gx < drw_x + drw_w
            && drw_x < gx + grip_w
            && gy < drw_y + drw_h
            && drw_y < gy + grip_h;
        let grip_hits_slab = gx < fx_x + fx_w
            && fx_x < gx + grip_w
            && gy < slab_y + slab_h
            && slab_y < gy + grip_h;
        if !grip_hits_idx && !grip_hits_drawer && !grip_hits_slab && gy > by + badge_h + 10.0 {
            b.raw_glass(gx, gy, grip_w, grip_h, pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.80)), pal.hairline, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
            b.raw_line(snap_pt(gx + 3.5, b.scale), gy + 7.0, snap_pt(gx + 3.5, b.scale), gy + grip_h - 7.0, pal.ink, lw, false, 0.0);
            b.raw_line(snap_pt(gx + 6.5, b.scale), gy + 7.0, snap_pt(gx + 6.5, b.scale), gy + grip_h - 7.0, pal.ink, lw, false, 0.0);
            b.hit(HitAction::DragSplitWipe, gx - 6.0, gy - 4.0, grip_w + 12.0, grip_h + 8.0);
        }
        // Clamped badge itself remains draggable even when the hairline runs under the Swiss Index.
        b.hit(HitAction::DragSplitWipe, bx, by, badge_w, badge_h);
        let pct = (split_ratio * 100.0).round() as u32;
        let label = format!("BEFORE · {pct:02}% · AFTER");
        b.raw_text(&label, bx, by, badge_w, badge_h, BP_FONT_MONO_SEMI, 9.0, pal.ink, 0.35, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
    }

    // 2. Bottom-left unboxed Swiss Index (hidden while left SAVED drawer is expanded for zero overlap)
    if !state.studio_drawer_open {
        let (idx_ink, idx_muted, scrim_tint) = adaptive_index_ink(state.bottom_left_luma);
        let scrim_w = 560.0f32.min(vw * 0.48);
        let scrim_h = 290.0f32.min(vh * 0.44);
        let mut sc = elem_floating(UiBuilder::hash("bl_scrim", 0), 0.0, vh - scrim_h, scrim_w, scrim_h, false, 6, true);
        sc.style.kind = BP_UI_CMD_SCRIM_BL;
        sc.style.bg = scrim_tint;
        sc.style.opacity = 2.2;
        sc.style.blur_strength = 1.08;
        b.open(&sc);
        b.close();

        // Row hits sit at z=12 (above Split Wipe z=11, below FX Slab blocker z=13).
        b.cur_z = 12;
        let max_start = total_items.saturating_sub(max_rows);
        let scroll_src = if state.view == GuiView::Studio { state.scroll_y } else { state.studio_scroll_y };
        // Mouse wheel scrolls the Swiss Index freely: never force `start_i` back to `selected_idx`.
        let start_i = if scroll_src.is_finite() {
            ((scroll_src.max(0.0) / row_h).floor() as usize).min(max_start)
        } else {
            0
        };
        let sel_idx = state.selected_idx.min(total_items.saturating_sub(1));
        let code_w = 40.0;
        let title_x = idx_x + 42.0;
        let title_w = (idx_w - 42.0 - code_w - 6.0).max(52.0);

        for row in 0..max_rows {
            let i = start_i + row;
            let Some(item) = state.items.get(i) else {
                continue;
            };
            let active = i == sel_idx && state.effective_selected_id() == Some(item.id);
            let hovered = state.hovered_hit == Some(HitAction::SelectItem(i));
            let ry = idx_y + row as f32 * row_h;
            if hovered && !active {
                let hover_fill = if state.bottom_left_luma > 0.54 {
                    BpUiColor::srgb(24, 24, 26, 0.07)
                } else {
                    BpUiColor::srgb(234, 236, 239, 0.09)
                };
                b.raw_rect(idx_x - 4.0, ry + 2.0, idx_w + 8.0, row_h - 4.0, hover_fill, BpUiColor::clear(), 0.0);
            }
            if active {
                b.raw_rect(idx_x, ry + 12.0, 5.0, 5.0, pal.accent, BpUiColor::clear(), 0.0);
            }
            let num = format!("{:02}", i + 1);
            let title_col = if active || hovered { idx_ink } else { idx_muted };
            let title_font = if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_REG };
            let fitted_title = truncate_with_ellipsis(&item.title, title_w, title_font, 11.0, 0.35);
            b.raw_text(&num, idx_x + 13.0, ry + 9.0, 24.0, 14.0, BP_FONT_MONO_REG, 10.5, title_col, 0.3, 0);
            b.raw_text(&fitted_title, title_x, ry + 9.0, title_w, 14.0, title_font, 11.0, title_col, 0.35, 0);
            b.raw_text(
                item.kind.code(),
                idx_x + idx_w - code_w,
                ry + 9.5,
                code_w,
                14.0,
                BP_FONT_MONO_REG,
                9.5,
                if active || hovered { idx_ink } else { idx_muted },
                0.3,
                BP_UI_FLAG_TEXT_RIGHT,
            );
            if row + 1 < max_rows {
                let rule_col = if state.bottom_left_luma > 0.54 {
                    BpUiColor::srgb(24, 24, 26, 0.16)
                } else {
                    BpUiColor::srgb(234, 236, 239, 0.18)
                };
                b.raw_line(idx_x, ry + row_h, idx_x + idx_w, ry + row_h, rule_col, lw, false, 0.0);
            }
            b.hit(HitAction::SelectItem(i), idx_x, ry, idx_w, row_h);
        }
    }

    // 2b. Collapsible left SAVED Wallpaper Drawer (pill when collapsed, frosted scrollable slab when expanded)
    draw_studio_saved_drawer(state, b, pal, lw);

    // 3. Bottom-right sharp 0px frosted tabbed 24+ FX Slab
    draw_fx_slab(state, b, pal, fx_x, fx_w, vh, lw);
}

pub fn fx_slab_width(vw: f32) -> f32 {
    if vw < 720.0 {
        FX_SLAB_W.min((vw - 260.0).max(320.0))
    } else {
        FX_SLAB_W
    }
}

pub fn fx_slab_rect(state: &GuiState) -> (f32, f32, f32, f32) {
    let vw = state.viewport_w.max(MIN_VIEWPORT_W);
    let vh = state.viewport_h.max(MIN_VIEWPORT_H);
    let w = fx_slab_width(vw);
    let x = vw - if vw < 720.0 { 24.0 } else { 32.0 } - w;
    let lay = fx_slab_layout(state, vh);
    let min_y = CMD_BLADE_TOP
        + CMD_BLADE_H
        + if state.status_is_visible() { 48.0 } else { 12.0 };
    let y = (vh - 28.0 - lay.h).max(min_y);
    (x, y, w, lay.h)
}

pub fn fx_chip_max_scroll_y(state: &GuiState) -> f32 {
    let lay = fx_slab_layout(state, state.viewport_h.max(240.0));
    let overflow_rows = lay.total_rows.saturating_sub(lay.visible_rows);
    overflow_rows as f32 * (lay.chip_h + lay.chip_gap)
}

#[derive(Clone, Copy)]
struct LegacySliderCaps {
    scale_label: Option<&'static str>,
    scale_is_percent: bool,
    density_label: Option<&'static str>,
    density_is_levels: bool,
    show_speed: bool,
    show_grain: bool,
}

impl LegacySliderCaps {
    fn count(self) -> usize {
        usize::from(self.scale_label.is_some())
            + usize::from(self.density_label.is_some())
            + usize::from(self.show_speed)
            + usize::from(self.show_grain)
    }
}

/// Exact shader-verified parameter visibility for non-modular FX (`mode 0..=30`),
/// guaranteeing zero no-op sliders in `CLEAN`, `QUANTIZE`, `LIVE`, or static photo modes.
fn legacy_slider_caps(state: &GuiState) -> LegacySliderCaps {
    let code = if let Some(live) = state.fx_state.live_fx {
        live as u8
    } else {
        studio_fx_desc(state.fx_state.selected_fx)
            .core_mode_code
            .unwrap_or(0)
    };
    let (scale_label, scale_is_percent) = match code {
        0 | 4 | 10 | 11 | 13 | 22 => (None, false),
        1 | 2 | 3 | 5 | 7 | 8 | 9 => (Some("SCALE"), false),
        12 => (Some("EDGE"), true),
        14 => (Some("RADIUS"), true),
        15 => (Some("FROST"), true),
        16 => (Some("BLUR"), true),
        18 | 20 => (Some("GLOW"), true),
        19 => (Some("AURA"), true),
        17 | 21 | 23 | 24 | 25..=30 => (Some("AMOUNT"), true),
        _ => (Some("SCALE"), false),
    };
    let (density_label, density_is_levels) = match code {
        1 | 2 | 5 | 8 | 9 => (Some("DENSITY"), false),
        3 | 7 => (Some("LEVELS"), true),
        _ => (None, false),
    };
    let fx_uses_speed = matches!(code, 9 | 21..=30);
    let show_speed = state.selected_item_is_shader() || fx_uses_speed;
    LegacySliderCaps {
        scale_label,
        scale_is_percent,
        density_label,
        density_is_levels,
        show_speed,
        show_grain: true,
    }
}

struct FxSlabLayout {
    h: f32,
    compact_v: bool,
    slider_rows: usize,
    chip_cols: usize,
    total_rows: usize,
    visible_rows: usize,
    chip_h: f32,
    chip_gap: f32,
    show_search_row: bool,
    show_depth_row: bool,
    show_palette: bool,
    palette_is_particles: bool,
    show_bayer: bool,
    show_speed: bool,
    is_modular_fx: bool,
    legacy_caps: LegacySliderCaps,
}

fn fx_slab_layout(state: &GuiState, vh: f32) -> FxSlabLayout {
    // Reserve the status toast band (`y = 74..100`) when visible so the slab never sits under it.
    let top_margin = if state.status_is_visible() { 76.0 } else { 40.0 };
    let max_h = (vh - (CMD_BLADE_TOP + CMD_BLADE_H + top_margin)).max(240.0);
    let is_live = state.fx_state.active_category == FxCategory::Live;
    let is_all = state.fx_state.active_category == FxCategory::All;
    let cat_count = if is_live {
        1 + ALL_LIVE_FX.len()
    } else {
        studio_fx_filtered(state.fx_state.active_category, &state.fx_state.fx_search).len()
    };
    let chip_cols = 4;
    let total_rows = cat_count.div_ceil(chip_cols).max(1);
    let sel_desc = studio_fx_desc(state.fx_state.selected_fx);
    let is_modular_fx =
        state.fx_state.live_fx.is_none() && sel_desc.core_mode_code.is_some_and(|c| c >= 31);
    let legacy_caps = legacy_slider_caps(state);
    let show_speed = if is_modular_fx {
        state.selected_item_is_shader() || state.fx_state.motion > 0.001
    } else {
        legacy_caps.show_speed
    };
    let base_sliders = if is_modular_fx {
        4 + usize::from(show_speed)
    } else {
        legacy_caps.count().max(1)
    };
    let palette_is_particles = state.fx_state.live_fx == Some(LiveFxId::Particles);
    let want_bayer = state.fx_state.live_fx.is_none()
        && state.fx_state.selected_fx == StudioFxId::BayerDither;
    let selected_is_palette_fx = state.fx_state.live_fx.is_none()
        && state.fx_state.selected_fx != StudioFxId::Clean
        && matches!(sel_desc.category, FxCategory::Grid | FxCategory::Print);
    let want_palette = palette_is_particles
        || (state.fx_state.live_fx.is_none()
            && matches!(
                state.fx_state.active_category,
                FxCategory::Grid | FxCategory::Print
            ))
        || (state.fx_state.active_category == FxCategory::All && selected_is_palette_fx)
        || state.fx_palette != FxPalette::Orig;

    let compute_h = |compact_v: bool,
                     vis_rows: usize,
                     srows: usize,
                     show_search: bool,
                     show_depth: bool,
                     show_pal: bool,
                     show_bay: bool|
     -> f32 {
        let ch = if compact_v { 18.0 } else { 20.0 };
        let cg = if compact_v { 3.0 } else { 4.0 };
        let s_step = if compact_v { 19.0 } else { 22.0 };
        let chips_h = vis_rows as f32 * ch + vis_rows.saturating_sub(1) as f32 * cg;
        let search_h = if show_search {
            if compact_v { 21.0 } else { 24.0 }
        } else {
            0.0
        };
        let depth_h = if show_depth {
            if compact_v { 23.0 } else { 27.0 }
        } else {
            0.0
        };
        let pad_tb = if compact_v { 18.0 } else { 24.0 };
        let hdr = if compact_v { 24.0 } else { 28.0 };
        let cat_tabs = if compact_v { 38.0 } else { 44.0 };
        let div_chips = search_h + chips_h + depth_h + if compact_v { 6.0 } else { 8.0 };
        let sliders_h = srows as f32 * s_step + 4.0;
        let pal_h = if show_pal { if compact_v { 22.0 } else { 26.0 } } else { 0.0 };
        let bay_h = if show_bay { 22.0 } else { 0.0 };
        pad_tb + hdr + cat_tabs + div_chips + sliders_h + pal_h + bay_h
    };

    let mut compact_v = max_h < 380.0;
    let mut visible_rows = total_rows.min(if max_h < 380.0 { 2 } else { 3 });
    let show_search_row = is_all;
    let show_depth_row = is_live;
    let mut show_palette = want_palette;
    let mut show_bayer = want_bayer;
    let mut slider_rows = base_sliders;

    if compute_h(compact_v, visible_rows, slider_rows, show_search_row, show_depth_row, show_palette, show_bayer) > max_h {
        compact_v = true;
        visible_rows = total_rows.min(2);
    }
    if compute_h(compact_v, visible_rows, slider_rows, show_search_row, show_depth_row, show_palette, show_bayer) > max_h {
        show_bayer = false;
    }
    if compute_h(compact_v, visible_rows, slider_rows, show_search_row, show_depth_row, show_palette, show_bayer) > max_h {
        show_palette = false;
    }
    while slider_rows > 2 && compute_h(compact_v, visible_rows, slider_rows, show_search_row, show_depth_row, show_palette, show_bayer) > max_h {
        slider_rows -= 1;
    }
    let h = compute_h(compact_v, visible_rows, slider_rows, show_search_row, show_depth_row, show_palette, show_bayer).min(max_h);
    FxSlabLayout {
        h,
        compact_v,
        slider_rows,
        chip_cols,
        total_rows,
        visible_rows,
        chip_h: if compact_v { 18.0 } else { 20.0 },
        chip_gap: if compact_v { 3.0 } else { 4.0 },
        show_search_row,
        show_depth_row,
        show_palette,
        palette_is_particles,
        show_bayer,
        show_speed,
        is_modular_fx,
        legacy_caps,
    }
}

fn studio_fx_is_active(state: &GuiState, id: StudioFxId) -> bool {
    state.fx_state.live_fx.is_none() && state.fx_state.selected_fx == id
}

fn draw_fx_slab(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, x: f32, w: f32, vh: f32, lw: f32) {
    let lay = fx_slab_layout(state, vh);
    let h = lay.h;
    let min_y = CMD_BLADE_TOP
        + CMD_BLADE_H
        + if state.status_is_visible() { 48.0 } else { 12.0 };
    let y = (vh - 28.0 - h).max(min_y);

    let pad_v = if lay.compact_v { 9.0 } else { 12.0 };
    let mut slab = elem_floating(UiBuilder::hash("fx_slab", 0), x, y, w, h, true, 12, false);
    slab.pad_l = 16;
    slab.pad_r = 16;
    slab.pad_t = pad_v as u16;
    slab.pad_b = pad_v as u16;
    slab.style.kind = BP_UI_CMD_GLASS;
    slab.style.flags = BP_UI_FLAG_TICKS_EXT;
    slab.style.bg = pal.glass_fill;
    slab.style.border_or_bg2 = pal.hairline;
    slab.style.border_w = lw;
    slab.style.grain_alpha = pal.grain_alpha;
    slab.style.rim_alpha = pal.rim_alpha;
    slab.style.shadow_alpha = pal.shadow_alpha;
    slab.style.tick_arm = 5.5;
    b.open(&slab);
    let mut inner = elem_fill_w_hug_h(BP_DIR_COL);
    inner.h_type = BP_SIZE_FIXED;
    inner.h_val = (h - pad_v * 2.0).max(60.0);
    b.open(&inner);
    b.close();
    b.close();

    b.cur_z = 13;
    // Full-rect hit blocker so clicks/hovers inside FX slab never leak to Split Wipe or Swiss Index.
    b.blocker(x, y, w, h);

    let ix = x + 16.0;
    let iw = w - 32.0;
    let mut cy = y + pad_v;

    let sel_desc = studio_fx_desc(state.fx_state.selected_fx);
    let active_owner_cat = if state.fx_state.live_fx.is_some() {
        FxCategory::Live
    } else {
        sel_desc.category
    };

    // Resolve visible items for current category to display accurate range in header.
    let cat_fx = if state.fx_state.active_category == FxCategory::Live {
        Vec::new()
    } else {
        studio_fx_filtered(state.fx_state.active_category, &state.fx_state.fx_search)
    };
    let row_pitch = lay.chip_h + lay.chip_gap;
    let max_start_row = lay.total_rows.saturating_sub(lay.visible_rows);
    let start_row = if state.fx_state.chip_scroll_y.is_finite() {
        ((state.fx_state.chip_scroll_y.max(0.0) / row_pitch.max(1.0)).round() as usize)
            .min(max_start_row)
    } else {
        0
    };

    let border_idle = pal.hairline.with_alpha((pal.hairline.a * 1.45).clamp(0.46, 0.85));

    // Header: `<ACTIVE FX>` + compact range counter + optional `[ RESET ]` & `[ A/B ]` controls.
    let hdr_raw = if let Some(live) = state.fx_state.live_fx {
        live_fx_desc(live).label.to_string()
    } else if state.fx_state.selected_fx == StudioFxId::Clean {
        if state.fx_is_active() {
            "ORIGINAL + FX".to_string()
        } else {
            "ORIGINAL".to_string()
        }
    } else if sel_desc.legacy_mode.is_none() {
        sel_desc.label.to_string()
    } else {
        state.fx_mode.header_label().to_string()
    };
    let hdr_h = if lay.compact_v { 18.0 } else { 20.0 };
    let show_ab = state.fx_is_active() || state.split_enabled;
    let show_reset = state.fx_is_modified();
    let ab_w = 38.0;
    let reset_w = 44.0;
    let btn_h = 16.0;
    let mut right_end = iw;
    if show_ab {
        right_end -= ab_w + 5.0;
    }
    if show_reset {
        right_end -= reset_w + 5.0;
    }
    let show_counter = lay.total_rows > lay.visible_rows && !cat_fx.is_empty();
    let counter_w = if show_counter { 52.0 } else { 0.0 };
    let hdr_max_w = (right_end - counter_w - if show_counter { 6.0 } else { 0.0 }).max(88.0);
    let hdr = truncate_with_ellipsis(&hdr_raw, hdr_max_w, BP_FONT_SANS_SEMI, 10.4, 0.35);
    b.raw_text(&hdr, ix, cy, hdr_max_w + 4.0, hdr_h, BP_FONT_SANS_SEMI, 10.4, pal.ink, 0.35, BP_UI_FLAG_TEXT_VCENTER);
    if show_counter {
        let first = (start_row * lay.chip_cols + 1).min(cat_fx.len());
        let last = ((start_row + lay.visible_rows) * lay.chip_cols).min(cat_fx.len());
        let right_badge = format!("{first:02}-{last:02}/{}", cat_fx.len());
        let badge_x = ix + right_end - counter_w;
        b.raw_text(&right_badge, badge_x, cy, counter_w, hdr_h, BP_FONT_MONO_REG, 8.0, pal.muted, 0.20, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
    }
    if show_reset {
        let rx = snap_pt(ix + iw - if show_ab { ab_w + 5.0 + reset_w } else { reset_w }, b.scale);
        let ry = snap_pt(cy + (hdr_h - btn_h) * 0.5, b.scale);
        let reset_hov = state.hovered_hit == Some(HitAction::SetFxMode(FX_RESET_SENTINEL));
        b.raw_rect(
            rx,
            ry,
            reset_w,
            btn_h,
            if reset_hov { pal.ink.with_alpha(0.09) } else { BpUiColor::clear() },
            if reset_hov { pal.accent } else { border_idle },
            lw,
        );
        b.raw_text(
            "RESET",
            rx,
            ry,
            reset_w,
            btn_h,
            BP_FONT_MONO_SEMI,
            7.6,
            if reset_hov { pal.ink } else { pal.muted },
            0.20,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::SetFxMode(FX_RESET_SENTINEL), rx, cy, reset_w, hdr_h);
    }
    if show_ab {
        let ab_x = snap_pt(ix + iw - ab_w, b.scale);
        let ab_y = snap_pt(cy + (hdr_h - btn_h) * 0.5, b.scale);
        let ab_on = state.split_enabled;
        let ab_hov = state.hovered_hit == Some(HitAction::ToggleSplit);
        b.raw_rect(
            ab_x,
            ab_y,
            ab_w,
            btn_h,
            if ab_on {
                pal.ink.with_alpha(0.11)
            } else if ab_hov {
                pal.ink.with_alpha(0.07)
            } else {
                BpUiColor::clear()
            },
            if ab_on || ab_hov { pal.accent } else { border_idle },
            lw,
        );
        if ab_on {
            let dot_y = snap_pt(ab_y + (btn_h - 4.0) * 0.5, b.scale);
            b.raw_rect(snap_pt(ab_x + 4.0, b.scale), dot_y, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        let txt_x = ab_x + if ab_on { 7.0 } else { 0.0 };
        let txt_w = ab_w - if ab_on { 7.0 } else { 0.0 };
        b.raw_text(
            "A/B",
            txt_x,
            ab_y,
            txt_w,
            btn_h,
            if ab_on { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_SEMI },
            7.8,
            if ab_on || ab_hov { pal.ink } else { pal.muted },
            0.20,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::ToggleSplit, ab_x, cy, ab_w, hdr_h);
    }
    cy += hdr_h + 2.0;
    b.raw_line(ix, cy, ix + iw, cy, pal.hairline, lw, false, 0.0);
    cy += if lay.compact_v { 4.0 } else { 6.0 };

    // 5x2 Bauhaus Category Matrix: GRID|PRINT|GEO|GLASS|LIGHT / PAINT|GLITCH|WARP|LIVE|ALL
    let tab_row_h = if lay.compact_v { 17.0 } else { 19.0 };
    let mat_h = tab_row_h * 2.0;
    let tab_w = iw / 5.0;
    b.raw_rect(ix, cy, iw, mat_h, BpUiColor::clear(), border_idle, 1.0);
    b.raw_line(ix, cy + tab_row_h, ix + iw, cy + tab_row_h, border_idle, lw, false, 0.0);
    for col in 1..5 {
        let vx = ix + col as f32 * tab_w;
        b.raw_line(vx, cy, vx, cy + mat_h, border_idle, lw, false, 0.0);
    }
    for (ti, &cat) in ALL_FX_CATEGORIES.iter().enumerate() {
        let row = ti / 5;
        let col = ti % 5;
        let tx = ix + col as f32 * tab_w;
        let ty = cy + row as f32 * tab_row_h;
        let active = cat == state.fx_state.active_category;
        let hovered = state.hovered_hit == Some(HitAction::SetFxCategory(ti as u8));
        if active {
            b.raw_rect(tx + 1.0, ty + 1.0, tab_w - 2.0, tab_row_h - 2.0, pal.ink.with_alpha(0.10), BpUiColor::clear(), 0.0);
            b.raw_rect(tx, ty + tab_row_h - 2.0, tab_w, 2.0, pal.accent, BpUiColor::clear(), 0.0);
        } else {
            if hovered {
                b.raw_rect(tx + 1.0, ty + 1.0, tab_w - 2.0, tab_row_h - 2.0, pal.ink.with_alpha(0.06), BpUiColor::clear(), 0.0);
            }
            if cat == active_owner_cat
                && (state.fx_state.live_fx.is_some() || state.fx_state.selected_fx != StudioFxId::Clean)
            {
                b.raw_rect(tx + tab_w - 6.0, ty + 3.0, 3.0, 3.0, pal.accent, BpUiColor::clear(), 0.0);
            }
        }
        b.raw_text(
            cat.label(),
            tx,
            ty,
            tab_w,
            tab_row_h,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            7.8,
            if active || hovered { pal.ink } else { pal.muted },
            0.20,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::SetFxCategory(ti as u8), tx, ty, tab_w, tab_row_h);
    }
    cy += mat_h + if lay.compact_v { 4.0 } else { 6.0 };

    // Quick-filter row inside ALL tab
    if lay.show_search_row {
        let sh = if lay.compact_v { 18.0 } else { 20.0 };
        let focused = state.fx_state.fx_search_focused;
        let search_hov = state.hovered_hit == Some(HitAction::FocusFxSearch);
        let clear_hov = state.hovered_hit == Some(HitAction::ClearFxSearch);
        b.raw_rect(
            ix,
            cy,
            iw,
            sh,
            if focused {
                pal.ink.with_alpha(0.08)
            } else if search_hov {
                pal.ink.with_alpha(0.04)
            } else {
                BpUiColor::clear()
            },
            if focused {
                pal.accent
            } else if search_hov {
                pal.ink.with_alpha(0.45)
            } else {
                border_idle
            },
            1.0,
        );
        let clear_w = if state.fx_state.fx_search.is_empty() { 0.0 } else { 18.0 };
        let count_txt = format!("{}/{}", cat_fx.len(), ALL_STUDIO_FX.len());
        let count_w = 42.0;
        let q_w = (iw - count_w - clear_w - 10.0).max(60.0);
        let display_q = if state.fx_state.fx_search.is_empty() {
            if focused {
                "TYPE FX NAME_|".to_string()
            } else {
                format!("FILTER {} FX...", ALL_STUDIO_FX.len())
            }
        } else if focused {
            format!("{}|", state.fx_state.fx_search.to_ascii_uppercase())
        } else {
            state.fx_state.fx_search.to_ascii_uppercase()
        };
        let fitted_q = truncate_with_ellipsis(&display_q, q_w, BP_FONT_MONO_REG, 8.0, 0.2);
        b.raw_text(
            &fitted_q,
            ix + 6.0,
            cy,
            q_w,
            sh,
            BP_FONT_MONO_REG,
            8.0,
            if state.fx_state.fx_search.is_empty() && !focused { pal.muted } else { pal.ink },
            0.2,
            BP_UI_FLAG_TEXT_VCENTER,
        );
        b.raw_text(
            &count_txt,
            ix + iw - count_w - clear_w - 4.0,
            cy,
            count_w,
            sh,
            BP_FONT_MONO_REG,
            7.6,
            pal.muted,
            0.15,
            BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::FocusFxSearch, ix, cy, iw - clear_w, sh);
        if clear_w > 0.0 {
            let cx_btn = ix + iw - clear_w;
            if clear_hov {
                b.raw_rect(cx_btn, cy + 1.0, clear_w - 1.0, sh - 2.0, pal.ink.with_alpha(0.10), BpUiColor::clear(), 0.0);
            }
            b.raw_text("×", cx_btn, cy, clear_w, sh, BP_FONT_SANS_BOLD, 9.5, if clear_hov { pal.accent_text } else { pal.ink }, 0.0, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            b.hit(HitAction::ClearFxSearch, cx_btn, cy, clear_w, sh);
        }
        cy += sh + if lay.compact_v { 3.0 } else { 4.0 };
    }

    // Virtualized 3x4 (<= 12 visible chips) / 2x4 compact chip viewport with optional right scrollbar
    let has_scroll = state.fx_state.active_category != FxCategory::Live && lay.total_rows > lay.visible_rows;
    let scroll_gutter = if has_scroll { 8.0 } else { 0.0 };
    let grid_w = iw - scroll_gutter;
    let cw = (grid_w - lay.chip_gap * (lay.chip_cols.saturating_sub(1) as f32)) / lay.chip_cols as f32;
    let grid_top_y = cy;

    if state.fx_state.active_category == FxCategory::Live {
        for row in 0..lay.visible_rows {
            for col in 0..lay.chip_cols {
                let idx = row * lay.chip_cols + col;
                let (action, active, short_label) = if idx == 0 {
                    (
                        HitAction::SelectStudioFx(StudioFxId::Clean as u8),
                        studio_fx_is_active(state, StudioFxId::Clean),
                        studio_fx_desc(StudioFxId::Clean).short_label,
                    )
                } else {
                    let Some(desc) = ALL_LIVE_FX.get(idx - 1) else {
                        continue;
                    };
                    (
                        HitAction::select_live_fx(desc.id as u8),
                        state.fx_state.live_fx == Some(desc.id),
                        desc.short_label,
                    )
                };
                let cx = ix + col as f32 * (cw + lay.chip_gap);
                let hovered = state.hovered_hit == Some(action);
                b.raw_rect(
                    cx,
                    cy,
                    cw,
                    lay.chip_h,
                    if active {
                        pal.ink.with_alpha(0.10)
                    } else if hovered {
                        pal.ink.with_alpha(0.06)
                    } else {
                        BpUiColor::clear()
                    },
                    if active {
                        pal.ink.with_alpha(0.55)
                    } else if hovered {
                        pal.accent
                    } else {
                        border_idle
                    },
                    1.0,
                );
                if active {
                    b.raw_rect(cx + 4.0, cy + (lay.chip_h - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
                }
                let lbl_x = cx + if active { 9.0 } else { 2.0 };
                let lbl_w = (cw - if active { 11.0 } else { 4.0 }).max(16.0);
                let chip_font = if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG };
                let lbl = truncate_with_ellipsis(short_label, lbl_w, chip_font, 7.4, 0.15);
                b.raw_text(
                    &lbl,
                    lbl_x,
                    cy,
                    lbl_w,
                    lay.chip_h,
                    chip_font,
                    7.4,
                    if active || hovered { pal.ink } else { pal.muted },
                    0.15,
                    BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
                );
                b.hit(action, cx, cy, cw, lay.chip_h);
            }
            cy += lay.chip_h + if row + 1 < lay.visible_rows { lay.chip_gap } else { 0.0 };
        }
        // Tier 2 3D Depth Parallax row cleanly below the 6 LIVE chips
        if lay.show_depth_row {
            cy += if lay.compact_v { 4.0 } else { 6.0 };
            let dh = if lay.compact_v { 19.0 } else { 21.0 };
            let is_shader = state.selected_item_is_shader();
            let ai_on = !is_shader
                && state.depth_ai_enabled
                && state.depth_model_state == DepthModelUiState::Ready;
            let depth_hov = matches!(
                state.hovered_hit,
                Some(HitAction::ToggleDepthAi | HitAction::InstallDepthModel)
            );
            b.raw_rect(
                ix,
                cy,
                iw,
                dh,
                if ai_on {
                    pal.ink.with_alpha(0.08)
                } else if depth_hov {
                    pal.ink.with_alpha(0.05)
                } else {
                    BpUiColor::clear()
                },
                if depth_hov { pal.accent } else { border_idle },
                1.0,
            );
            if ai_on {
                b.raw_rect(ix + 7.0, cy + (dh - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
            }
            let btn_w = (iw * 0.42).clamp(108.0, 148.0);
            let lbl_x = ix + if ai_on { 15.0 } else { 8.0 };
            let lbl_w = (iw - btn_w - if ai_on { 20.0 } else { 14.0 }).max(70.0);
            let depth_title = match state.fx_state.live_fx {
                Some(LiveFxId::Water | LiveFxId::Sunbeams | LiveFxId::Particles | LiveFxId::Twinkle) => {
                    "3D DEPTH · LIVING"
                }
                _ => "3D DEPTH PARALLAX",
            };
            let row_lbl = truncate_with_ellipsis(depth_title, lbl_w, BP_FONT_MONO_SEMI, 8.0, 0.20);
            b.raw_text(&row_lbl, lbl_x, cy, lbl_w, dh, BP_FONT_MONO_SEMI, 8.0, if is_shader { pal.muted } else { pal.ink }, 0.20, BP_UI_FLAG_TEXT_VCENTER);

            let bx = ix + iw - btn_w;
            match state.depth_model_state {
                DepthModelUiState::Ready if is_shader => {
                    b.raw_rect(bx, cy, btn_w, dh, BpUiColor::clear(), border_idle, 1.0);
                    b.raw_text("PHOTOS ONLY", bx, cy, btn_w, dh, BP_FONT_MONO_REG, 7.6, pal.muted, 0.20, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                }
                DepthModelUiState::Ready => {
                    let (fill, ink, cap) = if state.depth_ai_enabled {
                        (pal.accent, pal.accent_ink, "ON")
                    } else {
                        (pal.ink.with_alpha(0.08), pal.ink, "OFF")
                    };
                    b.raw_rect(bx, cy, btn_w, dh, fill, if state.depth_ai_enabled { BpUiColor::clear() } else if depth_hov { pal.accent } else { border_idle }, if state.depth_ai_enabled { 0.0 } else { 1.0 });
                    b.raw_text(cap, bx, cy, btn_w, dh, BP_FONT_SANS_BOLD, 8.0, ink, 0.25, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                    b.hit(HitAction::ToggleDepthAi, ix, cy, iw, dh);
                }
                DepthModelUiState::NotInstalled => {
                    b.raw_rect(bx, cy, btn_w, dh, pal.ink.with_alpha(if depth_hov { 0.14 } else { 0.08 }), pal.accent, 1.0);
                    b.raw_text("GET (50 MB)", bx, cy, btn_w, dh, BP_FONT_MONO_SEMI, 7.8, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                    b.hit(HitAction::InstallDepthModel, ix, cy, iw, dh);
                }
                DepthModelUiState::Downloading(pct) => {
                    let p = pct.min(100);
                    b.raw_rect(bx, cy, btn_w, dh, BpUiColor::clear(), pal.accent, 1.0);
                    if p >= 5 {
                        let prog_w = (btn_w * (p as f32 / 100.0)).clamp(0.0, btn_w);
                        if prog_w > 1.0 {
                            b.raw_rect(bx, cy, prog_w, dh, pal.accent.with_alpha(0.32), BpUiColor::clear(), 0.0);
                        }
                    }
                    let cap = if p >= 5 {
                        format!("DL {p}%")
                    } else {
                        "DOWNLOADING...".to_string()
                    };
                    b.raw_text(&cap, bx, cy, btn_w, dh, BP_FONT_MONO_SEMI, 7.6, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                    b.hit(HitAction::InstallDepthModel, ix, cy, iw, dh);
                }
                DepthModelUiState::Error => {
                    b.raw_rect(bx, cy, btn_w, dh, pal.ink.with_alpha(if depth_hov { 0.14 } else { 0.08 }), pal.accent, 1.0);
                    b.raw_text("RETRY (50 MB)", bx, cy, btn_w, dh, BP_FONT_MONO_SEMI, 7.8, pal.accent_text, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                    b.hit(HitAction::InstallDepthModel, ix, cy, iw, dh);
                }
            }
            cy += dh;
        }
    } else if cat_fx.is_empty() {
        let empty_h = lay.visible_rows as f32 * lay.chip_h + lay.visible_rows.saturating_sub(1) as f32 * lay.chip_gap;
        b.raw_text("NO MATCHING FX", ix, cy, iw, empty_h, BP_FONT_MONO_REG, 8.2, pal.muted, 0.25, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        cy += empty_h;
    } else {
        for vrow in 0..lay.visible_rows {
            let abs_row = start_row + vrow;
            for col in 0..lay.chip_cols {
                let idx = abs_row * lay.chip_cols + col;
                let Some(desc) = cat_fx.get(idx) else {
                    continue;
                };
                let cx = ix + col as f32 * (cw + lay.chip_gap);
                let active = studio_fx_is_active(state, desc.id);
                let hovered = state.hovered_hit == Some(HitAction::SelectStudioFx(desc.id as u8));
                b.raw_rect(
                    cx,
                    cy,
                    cw,
                    lay.chip_h,
                    if active {
                        pal.ink.with_alpha(0.10)
                    } else if hovered {
                        pal.ink.with_alpha(0.06)
                    } else {
                        BpUiColor::clear()
                    },
                    if active {
                        pal.ink.with_alpha(0.55)
                    } else if hovered {
                        pal.accent
                    } else {
                        border_idle
                    },
                    1.0,
                );
                if active {
                    b.raw_rect(cx + 4.0, cy + (lay.chip_h - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
                }
                let lbl_x = cx + if active { 9.0 } else { 2.0 };
                let lbl_w = (cw - if active { 11.0 } else { 4.0 }).max(16.0);
                let chip_font = if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG };
                let lbl = truncate_with_ellipsis(desc.short_label, lbl_w, chip_font, 7.4, 0.15);
                b.raw_text(
                    &lbl,
                    lbl_x,
                    cy,
                    lbl_w,
                    lay.chip_h,
                    chip_font,
                    7.4,
                    if active || hovered { pal.ink } else { pal.muted },
                    0.15,
                    BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
                );
                b.hit(HitAction::SelectStudioFx(desc.id as u8), cx, cy, cw, lay.chip_h);
            }
            cy += lay.chip_h + if vrow + 1 < lay.visible_rows { lay.chip_gap } else { 0.0 };
        }
        if has_scroll {
            let track_h = (cy - grid_top_y).max(16.0);
            let track_x = ix + iw - 4.0;
            let scroll_active = state.hovered_hit == Some(HitAction::DragFxChipScroll)
                || state.active_drag == crate::state::ActiveDrag::FxChipScroll;
            b.raw_rect(track_x, grid_top_y, 2.0, track_h, pal.hairline, BpUiColor::clear(), 0.0);
            let thumb_h = (track_h * (lay.visible_rows as f32 / lay.total_rows as f32)).max(12.0).min(track_h);
            let ratio = if max_start_row > 0 {
                (start_row as f32 / max_start_row as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let thumb_y = grid_top_y + ratio * (track_h - thumb_h);
            b.raw_rect(
                track_x - 1.0,
                thumb_y,
                4.0,
                thumb_h,
                if scroll_active { pal.accent } else { pal.ink },
                BpUiColor::clear(),
                0.0,
            );
            b.hit(HitAction::DragFxChipScroll, ix + iw - 8.0, grid_top_y, 10.0, track_h);
        }
    }
    cy += if lay.compact_v { 6.0 } else { 8.0 };

    // Contextual sliders (MOTION + 3 per-effect params for modular FX, or SCALE/DENSITY/SPEED/GRAIN for legacy)
    let s_step = if lay.compact_v { 19.0 } else { 22.0 };
    let mut emitted_sliders = 0usize;
    let mut draw_slider = |label: &str, val_txt: &str, ratio: f32, detent: f32, action: HitAction, label_action: Option<HitAction>| {
        if emitted_sliders >= lay.slider_rows {
            return;
        }
        emitted_sliders += 1;
        let r = finite_clamp(ratio, 0.0, 1.0, 0.0);
        let d = finite_clamp(detent, 0.0, 1.0, 0.5);
        let lbl_hov = label_action.is_some_and(|la| state.hovered_hit == Some(la));
        let lbl_col = if label_action.is_some() && r > 0.001 {
            pal.accent_text
        } else if lbl_hov {
            pal.ink
        } else {
            pal.muted
        };
        if lbl_hov {
            b.raw_rect(ix - 2.0, cy + 2.0, 60.0, s_step - 4.0, pal.ink.with_alpha(0.07), BpUiColor::clear(), 0.0);
        }
        b.raw_text(label, ix, cy, 58.0, s_step, BP_FONT_MONO_REG, 8.8, lbl_col, 0.22, BP_UI_FLAG_TEXT_VCENTER);
        if let Some(lact) = label_action {
            b.hit(lact, ix - 2.0, cy, 60.0, s_step);
        }
        let tx = ix + 62.0;
        let tw = (iw - 106.0).max(80.0);
        let mid_y = snap_pt(cy + s_step * 0.5, b.scale);
        let thumb_w = 5.0;
        let thumb_h = 11.0;
        let travel = (tw - thumb_w).max(1.0);
        let thumb_x = tx + r * travel;
        let dx = tx + d * travel + thumb_w * 0.5;
        let is_dragging = matches!(
            (action, state.active_drag),
            (HitAction::DragScale, crate::state::ActiveDrag::Scale)
                | (HitAction::DragDensity, crate::state::ActiveDrag::Density)
                | (HitAction::DragSpeed, crate::state::ActiveDrag::Speed)
                | (HitAction::DragGrain, crate::state::ActiveDrag::Grain)
                | (HitAction::DragFxMotion, crate::state::ActiveDrag::FxMotion)
        ) || matches!(
            (action, state.active_drag),
            (HitAction::DragFxParam(a), crate::state::ActiveDrag::FxParam(b)) if a == b
        );
        let is_hovered = state.hovered_hit == Some(action) || is_dragging;
        b.raw_line(dx, mid_y - 3.5, dx, mid_y + 3.5, pal.hairline, lw, false, 0.0);
        b.raw_line(tx, mid_y, tx + tw, mid_y, pal.hairline, lw, false, 0.0);
        b.raw_line(tx, mid_y, thumb_x, mid_y, if is_dragging { pal.accent } else { pal.ink }, lw, false, 0.0);
        let th_fill = if is_dragging {
            pal.accent
        } else if pal.is_dark {
            BpUiColor::srgb(88, 96, 108, 0.92)
        } else {
            BpUiColor::srgb(252, 250, 246, 0.94)
        };
        let th_border = if is_hovered { pal.accent } else { pal.ink };
        b.raw_rect(thumb_x, mid_y - thumb_h * 0.5, thumb_w, thumb_h, th_fill, th_border, 1.0);
        b.raw_text(val_txt, ix + iw - 40.0, cy, 40.0, s_step, BP_FONT_MONO_REG, 9.0, pal.ink, 0.15, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(action, tx, cy, tw, s_step);
        cy += s_step;
    };

    if lay.is_modular_fx {
        let mot = finite_clamp(state.fx_state.motion, 0.0, 1.0, 0.0);
        let pa = finite_clamp(state.fx_state.param_a, 0.0, 1.0, 0.5);
        let pb = finite_clamp(state.fx_state.param_b, 0.0, 1.0, 0.5);
        let pc = finite_clamp(state.fx_state.param_c, 0.0, 1.0, 0.5);
        let mot_lbl = if mot > 0.001 {
            "▶ MOTION"
        } else {
            "■ MOTION"
        };
        let mot_txt = if mot <= 0.001 {
            "STATIC".to_string()
        } else {
            format!("{:.0}%", mot * 100.0)
        };
        draw_slider(mot_lbl, &mot_txt, mot, sel_desc.default_motion, HitAction::DragFxMotion, Some(HitAction::ToggleFxMotion));
        draw_slider(sel_desc.param_labels[0], &format!("{:.0}%", pa * 100.0), pa, 0.5, HitAction::DragFxParam(0), None);
        draw_slider(sel_desc.param_labels[1], &format!("{:.0}%", pb * 100.0), pb, 0.5, HitAction::DragFxParam(1), None);
        draw_slider(sel_desc.param_labels[2], &format!("{:.0}%", pc * 100.0), pc, 0.5, HitAction::DragFxParam(2), None);
        if lay.show_speed {
            let spd = finite_clamp(state.fx_speed, 0.25, 2.0, 1.0);
            draw_slider("SPEED", &format!("{spd:.1}x"), (spd - 0.25) / 1.75, (1.0 - 0.25) / 1.75, HitAction::DragSpeed, None);
        }
    } else {
        if let Some(lbl) = lay.legacy_caps.scale_label {
            let sc = finite_clamp(state.fx_scale, 0.25, 2.0, 0.75);
            let val_txt = if lay.legacy_caps.scale_is_percent {
                format!("{:.0}%", (sc / 2.0 * 100.0).round())
            } else {
                format!("{sc:.2}x")
            };
            draw_slider(lbl, &val_txt, (sc - 0.25) / 1.75, (0.75 - 0.25) / 1.75, HitAction::DragScale, None);
        }
        if let Some(lbl) = lay.legacy_caps.density_label {
            let dns = finite_clamp(state.fx_density, 16.0, 128.0, 64.0);
            let val_txt = if lay.legacy_caps.density_is_levels {
                format!("{:.0}", (dns / 16.0).floor().clamp(2.0, 8.0))
            } else {
                format!("{dns:.0}")
            };
            draw_slider(lbl, &val_txt, (dns - 16.0) / 112.0, (64.0 - 16.0) / 112.0, HitAction::DragDensity, None);
        }
        if lay.legacy_caps.show_speed {
            let spd = finite_clamp(state.fx_speed, 0.25, 2.0, 1.0);
            draw_slider("SPEED", &format!("{spd:.1}x"), (spd - 0.25) / 1.75, (1.0 - 0.25) / 1.75, HitAction::DragSpeed, None);
        }
        if lay.legacy_caps.show_grain {
            let shown_grain = if state.post_grain { finite_clamp(state.fx_grain, 0.0, 40.0, 0.0) } else { 0.0 };
            let grain_txt = if shown_grain <= 0.001 {
                "OFF".to_string()
            } else {
                format!("{:.0}%", (shown_grain / 40.0 * 100.0).round())
            };
            draw_slider("GRAIN", &grain_txt, shown_grain / 40.0, 0.0, HitAction::DragGrain, None);
        }
    }
    cy += 4.0;

    if lay.show_palette {
        let ph = snap_pt(if lay.compact_v { 20.0 } else { 22.0 }, b.scale);
        let sx = snap_pt(ix, b.scale);
        let sy = snap_pt(cy, b.scale);
        let sw = snap_pt(ix + iw, b.scale) - sx;
        let particle_labels = ["AUTO", "SNOW", "FLIES", "RAIN", "EMBER"];
        let n = ALL_FX_PALETTES.len();
        for (pi, &p) in ALL_FX_PALETTES.iter().enumerate() {
            let ox = snap_pt(sx + (pi as f32 * sw) / n as f32, b.scale);
            let nx = if pi + 1 == n {
                sx + sw
            } else {
                snap_pt(sx + ((pi + 1) as f32 * sw) / n as f32, b.scale)
            };
            let ow = (nx - ox).max(1.0);
            let active = p == state.fx_palette;
            let hovered = state.hovered_hit == Some(HitAction::SetFxPalette(pi as u8));
            if active {
                let fill = if p == FxPalette::Orig {
                    pal.ink.with_alpha(0.14)
                } else {
                    pal.accent
                };
                b.raw_rect(ox, sy, ow, ph, fill, BpUiColor::clear(), 0.0);
            } else if hovered {
                b.raw_rect(ox, sy, ow, ph, pal.ink.with_alpha(0.06), BpUiColor::clear(), 0.0);
            }
            if pi > 0 && !active && ALL_FX_PALETTES[pi - 1] != state.fx_palette {
                b.raw_line(ox, sy + 4.0, ox, sy + ph - 4.0, border_idle, lw, false, 0.0);
            }
            let text_col = if active && p != FxPalette::Orig {
                pal.accent_ink
            } else if active || hovered {
                pal.ink
            } else {
                pal.muted
            };
            let seg_lbl = if lay.palette_is_particles {
                particle_labels[pi]
            } else {
                p.label()
            };
            b.raw_text(
                seg_lbl,
                ox,
                sy,
                ow,
                ph,
                if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
                8.0,
                text_col,
                0.2,
                BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
            );
            b.hit(HitAction::SetFxPalette(pi as u8), ox, sy, ow, ph);
        }
        b.raw_rect(sx, sy, sw, ph, BpUiColor::clear(), border_idle, lw);
        cy += ph + if lay.compact_v { 2.0 } else { 4.0 };
    }

    if lay.show_bayer {
        let bayers = [2u8, 4u8, 8u8];
        let sx = snap_pt(ix, b.scale);
        let sy = snap_pt(cy, b.scale);
        let sw = snap_pt(ix + iw, b.scale) - sx;
        let sh = snap_pt(19.0, b.scale);
        for (bi, &sz) in bayers.iter().enumerate() {
            let ox = snap_pt(sx + (bi as f32 * sw) / 3.0, b.scale);
            let nx = if bi == 2 {
                sx + sw
            } else {
                snap_pt(sx + ((bi + 1) as f32 * sw) / 3.0, b.scale)
            };
            let ow = (nx - ox).max(1.0);
            let active = state.fx_bayer == sz;
            let hovered = state.hovered_hit == Some(HitAction::SetFxBayer(sz));
            if active {
                b.raw_rect(ox, sy, ow, sh, pal.ink.with_alpha(0.14), BpUiColor::clear(), 0.0);
            } else if hovered {
                b.raw_rect(ox, sy, ow, sh, pal.ink.with_alpha(0.06), BpUiColor::clear(), 0.0);
            }
            if bi > 0 && !active && bayers[bi - 1] != state.fx_bayer {
                b.raw_line(ox, sy + 4.0, ox, sy + sh - 4.0, border_idle, lw, false, 0.0);
            }
            let txt = format!("BAYER {sz}x{sz}");
            b.raw_text(&txt, ox, sy, ow, sh, if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG }, 8.0, if active || hovered { pal.ink } else { pal.muted }, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            b.hit(HitAction::SetFxBayer(sz), ox, sy, ow, sh);
        }
        b.raw_rect(sx, sy, sw, sh, BpUiColor::clear(), border_idle, lw);
    }
}

fn draw_library_masonry(
    state: &GuiState,
    window: &VisibleWindow,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    vw: f32,
    vh: f32,
) {
    let lw = snap_hairline_pt(1.0, b.scale);
    let mut bg = elem_fixed(UiBuilder::hash("lib_bg", 0), BP_DIR_COL, vw, vh);
    bg.style.kind = BP_UI_CMD_RECT;
    bg.style.bg = pal.ground;
    b.open(&bg);
    b.close();

    if window.is_empty() {
        b.cur_z = 1;
        let gx_step = (vw / 8.0).max(120.0);
        let gy_step = (vh / 5.0).max(120.0);
        let grid_c = pal.hairline.with_alpha(0.24);
        let mut gx = gx_step;
        while gx < vw {
            b.raw_line(gx, 0.0, gx, vh, grid_c, lw, false, 0.0);
            gx += gx_step;
        }
        let mut gy = gy_step;
        while gy < vh {
            b.raw_line(0.0, gy, vw, gy, grid_c, lw, false, 0.0);
            gy += gy_step;
        }
        return;
    }

    b.cur_z = 1;
    for card in &window.cards {
        let Some(item) = state.items.get(card.item_idx) else {
            continue;
        };
        // Key Clay tile elements by unique `item_idx` (never 64->32 XOR fold, `A04-15`).
        let key = card.item_idx as u32;
        let sharp_a = if item.sharp_alpha.is_finite() { item.sharp_alpha.clamp(0.0, 1.0) } else { 1.0 };
        let has_lqip = item.lqip_image_id > 0 && sharp_a < 0.999;

        if has_lqip {
            let mut lq = elem_floating(UiBuilder::hash("tile_lq", key), card.x, card.y, card.w, card.h, false, 1, true);
            lq.style.kind = BP_UI_CMD_IMAGE;
            lq.style.flags = BP_UI_FLAG_IMAGE_COVER;
            lq.style.image_id = item.lqip_image_id;
            lq.style.opacity = 1.0;
            b.open(&lq);
            b.close();
        }
        if item.thumb_image_id > 0 {
            if sharp_a > 0.001 {
                let mut im = elem_floating(UiBuilder::hash("tile_im", key), card.x, card.y, card.w, card.h, false, 1, true);
                im.style.kind = BP_UI_CMD_IMAGE;
                im.style.flags = BP_UI_FLAG_IMAGE_COVER;
                im.style.image_id = item.thumb_image_id;
                im.style.opacity = sharp_a;
                b.open(&im);
                b.close();
            }
        } else if !has_lqip {
            let shade = if pal.is_dark {
                BpUiColor::srgb(52, 58, 66, 1.0)
            } else {
                BpUiColor::srgb(212, 218, 212, 1.0)
            };
            let mut ph = elem_floating(UiBuilder::hash("tile_ph", key), card.x, card.y, card.w, card.h, false, 1, true);
            ph.style.kind = BP_UI_CMD_RECT;
            ph.style.bg = shade;
            ph.style.border_or_bg2 = pal.hairline;
            ph.style.border_w = lw;
            b.open(&ph);
            b.close();
            if state.hovered_asset_id != Some(card.asset_id) {
                let title_max = (card.w - 24.0).max(16.0);
                let ph_label = card_placeholder_label(item);
                let title = truncate_with_ellipsis(&ph_label, title_max, BP_FONT_MONO_SEMI, 9.2, 0.30);
                b.raw_text(
                    &title,
                    card.x + 12.0,
                    card.y + card.h * 0.5 - 6.0,
                    title_max,
                    14.0,
                    BP_FONT_MONO_SEMI,
                    9.2,
                    pal.muted,
                    0.30,
                    BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
                );
            }
        }
        b.hit(HitAction::SelectAsset(card.asset_id), card.x, card.y, card.w, card.h);
    }
}

/// Strip internal source prefixes, raw IDs, and dev jargon from card titles shown in hover metadata.
pub fn clean_card_title(raw: &str, source: ItemSource) -> String {
    let mut s = raw.trim().replace('_', " ");
    let wh_prefixes = ["WALLHAVEN-", "WALLHAVEN:", "WALLHAVEN ", "WH-", "WH:", "WH "];
    let prefixes = [
        "WALLHAVEN-",
        "WALLHAVEN:",
        "WALLHAVEN ",
        "WH-",
        "WH:",
        "WH ",
        "EXTRA:",
        "CATALOG:",
        "KONACHAN-",
        "KONACHAN ",
        "ALPHACODERS-",
        "AC-",
        "UNVERIFIED ",
        "BYOK ",
    ];
    let mut had_wh_prefix = false;
    loop {
        let up = s.to_ascii_uppercase();
        if let Some(p) = prefixes.iter().find(|&&p| up.starts_with(p)) {
            if wh_prefixes.contains(p) {
                had_wh_prefix = true;
            }
            s = s[p.len()..].trim().to_string();
        } else {
            break;
        }
    }
    let tokens: Vec<&str> = s.split_whitespace().collect();
    let single_wh_hash = source == ItemSource::Wallhaven
        && tokens.len() == 1
        && {
            let clean = tokens[0].trim_matches(|c: char| matches!(c, '#' | '[' | ']' | '(' | ')' | ','));
            clean.len() == 6
                && clean.chars().all(|c| c.is_ascii_alphanumeric())
                && (had_wh_prefix || clean.chars().any(|c| c.is_ascii_digit()))
        };
    let kept: Vec<&str> = if single_wh_hash {
        Vec::new()
    } else {
        tokens
            .into_iter()
            .filter(|tok| {
                let clean = tok.trim_matches(|c: char| matches!(c, '#' | '[' | ']' | '(' | ')' | ','));
                if clean.is_empty() {
                    return false;
                }
                if tok.starts_with('#') && clean.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return false;
                }
                let has_digit = clean.chars().any(|c| c.is_ascii_digit());
                let all_digits = clean.chars().all(|c| c.is_ascii_digit());
                // Drop raw numeric post IDs (>= 5 digits) and opaque alphanumeric hashes (e.g. `9X2K1L`, `PO5XYJ`),
                // while preserving 4-digit years and astronomy catalog IDs (e.g. `NGC 1672`, `2049`).
                if all_digits && clean.len() >= 5 {
                    return false;
                }
                if source == ItemSource::Wallhaven
                    && has_digit
                    && clean.len() == 6
                    && clean.chars().all(|c| c.is_ascii_alphanumeric())
                {
                    return false;
                }
                let looks_like_id = has_digit
                    && clean.len() >= 5
                    && clean.chars().all(|c| c.is_ascii_alphanumeric())
                    && clean.chars().filter(|c| c.is_ascii_digit()).count() >= 2;
                !looks_like_id
            })
            .collect()
    };
    let joined = kept.join(" ").trim().to_string();
    if joined.is_empty() {
        match source {
            ItemSource::Wallhaven => "WALLHAVEN WALLPAPER".to_string(),
            ItemSource::Space => "WEBB / ESO".to_string(),
            ItemSource::Konachan => "ANIME ARTWORK".to_string(),
            ItemSource::AlphaCoders => "ALPHA CODERS".to_string(),
            ItemSource::BuiltinShader => "LIVE SHADER".to_string(),
            ItemSource::Curated => "GALLERY WALLPAPER".to_string(),
            _ => "WALLPAPER".to_string(),
        }
    } else {
        joined.to_ascii_uppercase()
    }
}

fn card_display_label(item: &LibraryItem) -> String {
    let clean = clean_card_title(&item.title, item.source);
    if item.source == ItemSource::Wallhaven && clean == "WALLHAVEN WALLPAPER" {
        let mut tag_parts: Vec<String> = item
            .tags
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty() && t.len() <= 20)
            .take(2)
            .map(|t| t.to_ascii_uppercase())
            .collect();
        if !tag_parts.is_empty() {
            tag_parts.dedup();
            return tag_parts.join(" · ");
        }
        if item.width > 0 && item.height > 0 {
            return format!("{}×{}", item.width, item.height);
        }
    }
    clean
}

fn card_placeholder_label(item: &LibraryItem) -> String {
    let label = card_display_label(item);
    if label == "WALLHAVEN WALLPAPER" {
        "LOADING...".to_string()
    } else {
        label
    }
}

fn card_meta_tag(item: &LibraryItem) -> String {
    match item.kind {
        ItemKind::Shader => "SHADER".to_string(),
        ItemKind::Video => {
            if item.width >= 3840 {
                "4K VIDEO".to_string()
            } else {
                "VIDEO".to_string()
            }
        }
        ItemKind::Scene => "SCENE".to_string(),
        ItemKind::Image => {
            let lo = item.width.min(item.height);
            let hi = item.width.max(item.height);
            if hi >= 3840 && lo >= 2160 {
                "4K".to_string()
            } else if hi >= 2560 && lo >= 1440 {
                "2K".to_string()
            } else if hi >= 1920 && lo >= 1080 {
                "1080P".to_string()
            } else if item.width > 0 && item.height > 0 {
                format!("{}×{}", item.width, item.height)
            } else {
                "IMAGE".to_string()
            }
        }
    }
}

fn draw_library_overlays(
    state: &GuiState,
    window: &VisibleWindow,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    vw: f32,
    vh: f32,
) {
    let lw = snap_hairline_pt(1.0, b.scale);

    // 1. Selected card gets crisp 1px accent frame + corner ticks ONLY.
    //    Hover action badge `[ ▶ APPLY | FX ]` renders ONLY on the hovered card (`A04-05`),
    //    strictly separated from top-left source badges and optional bottom hover metadata.
    b.cur_z = 8;
    let active_sel_id = state.effective_selected_id();
    let hovered_id = state.hovered_asset_id;
    let lib_safe_top = CMD_BLADE_TOP + CMD_BLADE_H + if state.status_is_visible() { 42.0 } else { 8.0 };
    // Visible viewport safe area accounting for Filter Blade + Topic Strip / Search / Import overlays.
    let mut lib_safe_bottom = vh - 24.0 - FILTER_BLADE_H - 8.0;
    if state.filter == FilterTab::Wallhaven {
        lib_safe_bottom -= TOPIC_STRIP_H + 8.0;
    }
    let bar_h_safe = 38.0;
    let both_bars = state.search_open && state.import_open;
    let can_stack_safe = lib_safe_bottom - (bar_h_safe * 2.0 + 10.0) >= lib_safe_top + 4.0;
    if both_bars && can_stack_safe {
        lib_safe_bottom -= (bar_h_safe + 10.0) * 2.0;
    } else if state.search_open || state.import_open {
        lib_safe_bottom -= bar_h_safe + 10.0;
    }
    let card_glass = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.86));
    let badge_glass = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.84));
    for card in &window.cards {
        let is_selected = active_sel_id == Some(card.asset_id);
        let is_applied = state.applied_asset_id == Some(card.asset_id) && !state.applied_dirty;
        let is_hovered = hovered_id == Some(card.asset_id);
        if !is_selected && !is_applied && !is_hovered {
            continue;
        }
        let Some(item) = state.items.get(card.item_idx) else {
            continue;
        };
        if is_selected {
            b.raw_rect(card.x, card.y, card.w, card.h, BpUiColor::clear(), pal.accent, 1.5);
            b.raw_ticks(card.x, card.y, card.w, card.h, pal.accent, 6.5, lw, false);
            if !is_applied {
                b.raw_rect(card.x + card.w - 11.0, card.y + 6.0, 5.0, 5.0, pal.accent, BpUiColor::clear(), 0.0);
            }
        } else if is_applied {
            b.raw_rect(card.x, card.y, card.w, card.h, BpUiColor::clear(), pal.accent.with_alpha(0.72), 1.0);
        }

        let vis_top = card.y.max(lib_safe_top);
        let vis_bot = (card.y + card.h).min(lib_safe_bottom);
        let vis_h = (vis_bot - vis_top).max(0.0);

        let source_badge = match item.source {
            ItemSource::Wallhaven => Some("WALLHAVEN"),
            ItemSource::Space => Some("WEBB / ESO · CC-BY"),
            ItemSource::Konachan => Some("ANIME"),
            ItemSource::AlphaCoders => Some("ALPHA CODERS"),
            _ => None,
        };
        let mut content_top = vis_top;
        let applied_w = 58.0;
        let show_applied_badge =
            is_applied && vis_h >= 28.0 && card.w >= applied_w + 16.0 && (!is_hovered || vis_h >= 82.0);
        let act_x = snap_pt(card.x + card.w - applied_w - 8.0, b.scale);
        let tag_x = card.x + 8.0;
        let avail_tag_w = if show_applied_badge {
            (act_x - tag_x - 6.0).max(0.0)
        } else {
            (card.w - 22.0).max(0.0)
        };
        let show_source_badge =
            source_badge.is_some() && vis_h >= 28.0 && avail_tag_w >= 40.0 && (!is_hovered || vis_h >= 82.0);
        if show_source_badge {
            if let Some(badge) = source_badge {
                let est_w = crate::text_fit::estimate_text_width(badge, BP_FONT_MONO_SEMI, 7.6, 0.2);
                let tag_w = (est_w + 14.0).min(avail_tag_w).max(40.0f32.min(avail_tag_w));
                let tag_h = 18.0;
                let tag_y = vis_top + 6.0;
                let tag_txt = truncate_with_ellipsis(badge, (tag_w - 8.0).max(16.0), BP_FONT_MONO_SEMI, 7.6, 0.2);
                b.raw_glass(tag_x, tag_y, tag_w, tag_h, badge_glass, pal.hairline, lw, pal.grain_alpha, 0.28, 0.14, false);
                b.raw_text(&tag_txt, tag_x, tag_y, tag_w, tag_h, BP_FONT_MONO_SEMI, 7.6, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                content_top = content_top.max(tag_y + tag_h + 6.0);
            }
        }
        if show_applied_badge {
            let act_h = 18.0;
            let act_y = snap_pt(vis_top + 6.0, b.scale);
            b.raw_glass(act_x, act_y, applied_w, act_h, badge_glass, pal.accent, lw, pal.grain_alpha, 0.28, 0.14, false);
            b.raw_rect(act_x + 7.0, act_y + 7.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
            b.raw_text("ACTIVE", act_x + 14.0, act_y, applied_w - 18.0, act_h, BP_FONT_MONO_SEMI, 7.4, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            content_top = content_top.max(act_y + act_h + 6.0);
        }

        if is_hovered {
            let tick_c = if is_selected {
                pal.accent
            } else if pal.is_dark {
                BpUiColor::srgb(234, 236, 239, 0.90)
            } else {
                BpUiColor::srgb(24, 30, 26, 0.90)
            };
            if !is_selected {
                b.raw_ticks(card.x, card.y, card.w, card.h, tick_c, 6.5, lw, false);
            }

            // Optional bottom clean metadata strip (title + resolution/kind), strictly below `[ ▶ APPLY | FX ]`.
            let mut content_bot = vis_bot;
            let meta_h = 18.0;
            if vis_h >= 122.0 && card.w >= 120.0 {
                let meta_x = card.x + 8.0;
                let meta_w = (card.w - 16.0).max(60.0);
                let meta_y = vis_bot - meta_h - 6.0;
                let clean_title = card_display_label(item);
                let kind_tag = card_meta_tag(item);
                let meta_raw = if clean_title == kind_tag || clean_title.ends_with(&kind_tag) {
                    clean_title
                } else {
                    format!("{clean_title} · {kind_tag}")
                };
                let meta_txt = truncate_with_ellipsis(&meta_raw, meta_w - 12.0, BP_FONT_MONO_SEMI, 7.6, 0.2);
                b.raw_glass(meta_x, meta_y, meta_w, meta_h, badge_glass, pal.hairline, lw, pal.grain_alpha, 0.24, 0.14, false);
                b.raw_text(&meta_txt, meta_x + 6.0, meta_y, meta_w - 12.0, meta_h, BP_FONT_MONO_SEMI, 7.6, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                content_bot = meta_y - 6.0;
            }

            // Centered sharp double-framed frosted badge `[ ▶ APPLY | FX ]` strictly between
            // `content_top` (below source/active badges) and `content_bot` (above hover metadata).
            // Visually clip and clamp hit rects to the card's visible safe slice `[vis_top, vis_bot]`
            // so short partially-scrolled slivers never spill onto adjacent cards or behind blades.
            let raw_avail_h = (content_bot - content_top).max(0.0);
            let bw = 122.0f32.min(card.w - 16.0).max(96.0);
            let bh = if raw_avail_h >= 24.0 {
                104.0f32.min(raw_avail_h)
            } else {
                24.0
            };
            let bx = (card.x + (card.w - bw) * 0.5).clamp(8.0, (vw - bw - 8.0).max(8.0));
            let centered_y = card.y + (card.h - bh) * 0.5;
            let by = centered_y.clamp(content_top, (content_bot - bh).max(content_top));
            let split_x = (bx + bw * 0.64).round();
            let apply_w = (split_x - bx).max(48.0);
            let fx_w = (bx + bw - split_x).max(28.0);
            let apply_hovered = state.hovered_hit == Some(HitAction::ApplyAsset(card.asset_id));
            let fx_hovered = state.hovered_hit == Some(HitAction::OpenAssetStudio(card.asset_id));
            let badge_border = if pal.is_dark {
                BpUiColor::srgb(234, 236, 239, 0.84)
            } else {
                BpUiColor::srgb(255, 255, 255, 0.94)
            };
            let needs_clip = vis_h > 0.5 && (by < vis_top - 0.1 || by + bh > vis_bot + 0.1);
            if needs_clip {
                b.raw_clip_push(card.x, vis_top, card.w, vis_h);
            }
            if vis_h > 0.5 {
                b.raw_glass(bx, by, bw, bh, card_glass, badge_border, lw, pal.grain_alpha, 0.45, 0.18, true);
                // Keep hover fills strictly inside the 4.0pt inner architectural double-frame (`BP_UI_FLAG_GLASS_DOUBLE`).
                let inner_inset = snap_pt(4.0 + lw, b.scale);
                let inner_h = (bh - inner_inset * 2.0).max(8.0);
                if apply_hovered {
                    let fill_x = bx + inner_inset;
                    let fill_w = (split_x - fill_x).max(12.0);
                    b.raw_rect(fill_x, by + inner_inset, fill_w, inner_h, pal.accent, BpUiColor::clear(), 0.0);
                } else if fx_hovered {
                    let fx_fill = pal.ink.with_alpha(if pal.is_dark { 0.16 } else { 0.12 });
                    let fill_w = (bx + bw - inner_inset - split_x).max(12.0);
                    b.raw_rect(split_x, by + inner_inset, fill_w, inner_h, fx_fill, BpUiColor::clear(), 0.0);
                    b.raw_rect(split_x, by + bh - inner_inset - 2.0, fill_w, 2.0, pal.accent, BpUiColor::clear(), 0.0);
                }
                if bh >= 56.0 && !fx_hovered {
                    b.raw_rect(bx + bw - 15.0, by + 10.0, 5.0, 5.0, pal.accent, BpUiColor::clear(), 0.0);
                }
                let apply_ink = if apply_hovered { pal.accent_ink } else { pal.ink };
                b.raw_text("▶ APPLY", bx + 4.0, by, (apply_w - 6.0).max(24.0), bh, BP_FONT_SANS_SEMI, 9.2, apply_ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
                if !apply_hovered {
                    b.raw_line(split_x, by + bh * 0.5 - 6.0, split_x, by + bh * 0.5 + 6.0, pal.ink.with_alpha(0.76), lw, false, 0.0);
                }
                b.raw_text("FX", split_x + 2.0, by, (fx_w - 4.0).max(16.0), bh, BP_FONT_SANS_SEMI, 9.2, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            }
            if needs_clip {
                b.raw_clip_pop();
            }
            let hit_y = by.max(vis_top);
            let hit_bot = (by + bh).min(vis_bot);
            let hit_h = if hit_bot > hit_y { hit_bot - hit_y } else { 0.0 };
            if hit_h >= 1.0 {
                b.blocker(bx, hit_y, bw, hit_h);
                b.hit(HitAction::ApplyAsset(card.asset_id), bx, hit_y, apply_w, hit_h);
                b.hit(HitAction::OpenAssetStudio(card.asset_id), split_x, hit_y, fx_w, hit_h);
            }
        }
    }

    // 2. Honest `NO EXACT MATCHES` empty state.
    if window.is_empty() {
        draw_library_empty_state(state, b, pal, vw, vh, lw);
    }

    // 3. Bottom-center compact 40px floating Filter Blade with 7 source tabs + 1-click ContentPurity pill
    //    (compute `flt_x` / `flt_w` via shared layout helper for exact popover anchoring, `A04-23`).
    let blade = filter_blade_layout(state, vw, vh);
    let compact = blade.compact;
    let fw = blade.fw;
    let fx = blade.fx;
    let fy = blade.fy;
    let left_pad = blade.left_pad;
    let right_pad = blade.right_pad;
    let tab_gap = blade.tab_gap;
    let tabs = blade.tabs;
    let active_flt_count = blade.active_flt_count;
    let flt_div_x = blade.flt_div_x;
    let flt_x = blade.flt_x;
    let flt_w = blade.flt_w;
    let pur_w = blade.pur_w;
    let pur_gap = blade.pur_gap;
    let sr_w = blade.sr_w;

    let mut fb = elem_floating(UiBuilder::hash("flt_blade", 0), fx, fy, fw, FILTER_BLADE_H, false, 14, false);
    fb.style.kind = BP_UI_CMD_GLASS;
    fb.style.flags = BP_UI_FLAG_TICKS_EXT;
    fb.style.bg = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.82));
    fb.style.border_or_bg2 = pal.hairline;
    fb.style.border_w = lw;
    fb.style.grain_alpha = pal.grain_alpha;
    fb.style.rim_alpha = pal.rim_alpha;
    fb.style.shadow_alpha = pal.shadow_alpha;
    fb.style.tick_arm = 5.5;
    b.open(&fb);
    b.close();

    b.cur_z = 15;
    b.blocker(fx, fy, fw, FILTER_BLADE_H);

    let mut tx = fx + left_pad;
    let active_fill = if pal.is_dark { pal.ink.with_alpha(0.16) } else { BpUiColor::srgb(255, 255, 255, 0.78) };
    let inactive_ink = if pal.is_dark { pal.ink.with_alpha(0.80) } else { pal.muted };
    let font_sz = if compact { 7.8 } else { 9.2 };
    let font_ls = if compact { 0.15 } else { 0.25 };
    let dot_sz = if compact { 4.0 } else { 5.0 };
    let dot_off = if compact { 5.0 } else { 6.0 };
    let active_text_shift = if compact { 7.0 } else { 9.0 };

    for (ti, &(lbl, ft, code, tw)) in tabs.iter().enumerate() {
        let active = state.filter == ft;
        let hovered = state.hovered_hit == Some(HitAction::SetFilter(code));
        if active {
            b.raw_rect(tx, fy + 7.0, tw, 26.0, active_fill, pal.hairline, 1.0);
            b.raw_rect(tx + dot_off, fy + (FILTER_BLADE_H - dot_sz) * 0.5, dot_sz, dot_sz, pal.accent, BpUiColor::clear(), 0.0);
        } else if hovered {
            b.raw_rect(tx, fy + 7.0, tw, 26.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
        let text_x = tx + if active { active_text_shift } else { 0.0 };
        let text_w = (tw - if active { active_text_shift } else { 0.0 }).max(14.0);
        let shown_lbl = truncate_with_ellipsis(lbl, text_w - 2.0, if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED }, font_sz, font_ls);
        b.raw_text(
            &shown_lbl,
            text_x,
            fy + 7.0,
            text_w,
            26.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED },
            font_sz,
            if active || hovered { pal.ink } else { inactive_ink },
            font_ls,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::SetFilter(code), tx, fy, tw, FILTER_BLADE_H);
        tx += tw + if ti + 1 < tabs.len() { tab_gap } else { 0.0 };
    }

    b.raw_line(flt_div_x, fy + 10.0, flt_div_x, fy + 30.0, pal.hairline, lw, false, 0.0);
    let flt_active = state.filters_open || active_flt_count > 0;
    let flt_hovered = state.is_hit_hovered_at(HitAction::ToggleFilters, flt_x, fy, flt_w, FILTER_BLADE_H);
    if flt_active {
        b.raw_rect(flt_x, fy + 7.0, flt_w, 26.0, active_fill, if state.filters_open || flt_hovered { pal.accent } else { pal.hairline }, 1.0);
        b.raw_rect(flt_x + dot_off, fy + (FILTER_BLADE_H - dot_sz) * 0.5, dot_sz, dot_sz, pal.accent, BpUiColor::clear(), 0.0);
    } else if flt_hovered {
        b.raw_rect(flt_x, fy + 7.0, flt_w, 26.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
    }
    let flt_lbl = if !compact && active_flt_count > 0 {
        format!("FILTERS {active_flt_count}")
    } else {
        "FILTERS".to_string()
    };
    b.raw_text(
        &flt_lbl,
        flt_x + if flt_active { active_text_shift } else { 0.0 },
        fy + 7.0,
        (flt_w - if flt_active { active_text_shift } else { 0.0 }).max(16.0),
        26.0,
        if flt_active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED },
        font_sz,
        if flt_active || flt_hovered { pal.ink } else { inactive_ink },
        font_ls,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(HitAction::ToggleFilters, flt_x, fy, flt_w, FILTER_BLADE_H);

    // 1-click ContentPurity pill (`SFW | SKETCHY | NSFW` on desktop, `SFW | SKT | 18+` compact)
    // with distinct visual tiers synced 1:1 with the `FILTERS` drawer `CONTENT:` control.
    let pur_x = snap_pt(flt_x + flt_w + pur_gap, b.scale);
    let pur_y = snap_pt(fy + 7.0, b.scale);
    let pur_act = HitAction::set_content_purity(state.content_purity.cycle_next() as u8);
    let pur_hovered = state.is_hit_hovered_at(pur_act, pur_x, fy, pur_w, FILTER_BLADE_H);
    let (pur_fill, pur_border, pur_border_w, pur_ink) = match state.content_purity {
        ContentPurity::Sfw => (
            pal.ink.with_alpha(if pur_hovered {
                if pal.is_dark { 0.16 } else { 0.11 }
            } else if pal.is_dark {
                0.08
            } else {
                0.05
            }),
            if pur_hovered { pal.accent } else { pal.hairline },
            lw,
            pal.ink,
        ),
        ContentPurity::Sketchy => (
            pal.accent.with_alpha(if pur_hovered {
                if pal.is_dark { 0.38 } else { 0.28 }
            } else if pal.is_dark {
                0.28
            } else {
                0.20
            }),
            pal.accent,
            1.5,
            pal.ink,
        ),
        ContentPurity::Nsfw => (
            pal.accent,
            if pur_hovered { pal.ink } else { pal.accent },
            1.5,
            pal.accent_ink,
        ),
    };
    b.raw_rect(pur_x, pur_y, pur_w, 26.0, pur_fill, pur_border, pur_border_w);
    let pur_txt = if compact {
        state.content_purity.pill_label()
    } else {
        state.content_purity.label()
    };
    let show_sketchy_dot = !compact && state.content_purity == ContentPurity::Sketchy;
    if show_sketchy_dot {
        b.raw_rect(pur_x + 5.0, pur_y + 11.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
    }
    let pur_tx = pur_x + if show_sketchy_dot { 7.0 } else { 0.0 };
    let pur_tw = (pur_w - if show_sketchy_dot { 7.0 } else { 0.0 }).max(18.0);
    b.raw_text(
        pur_txt,
        pur_tx,
        pur_y,
        pur_tw,
        26.0,
        if state.content_purity == ContentPurity::Sfw { BP_FONT_MONO_SEMI } else { BP_FONT_SANS_BOLD },
        if compact { 7.6 } else { 8.2 },
        pur_ink,
        0.18,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(pur_act, pur_x, fy, pur_w, FILTER_BLADE_H);

    let sr_div = pur_x + pur_w + if compact { 5.0 } else { 6.0 };
    b.raw_line(sr_div, fy + 10.0, sr_div, fy + 30.0, pal.hairline, lw, false, 0.0);
    let sr_x = sr_div + if compact { 5.0 } else { 6.0 };
    let sr_has_query = !state.query.trim().is_empty();
    let sr_hovered = state.hovered_hit == Some(HitAction::ToggleSearch);
    if state.search_open || sr_has_query {
        b.raw_rect(sr_x, fy + 7.0, sr_w, 26.0, active_fill, if state.search_open || sr_hovered { pal.accent } else { pal.hairline }, 1.0);
    } else if sr_hovered {
        b.raw_rect(sr_x, fy + 7.0, sr_w, 26.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
    }
    let mag_x = sr_x + if compact { (sr_w - 11.0) * 0.5 } else { 8.0 };
    let mag_y = fy + (FILTER_BLADE_H - 11.0) * 0.5;
    let mag_col = if state.search_open || sr_has_query || sr_hovered { pal.ink } else { inactive_ink };
    draw_search_loupe(b, mag_x, mag_y, mag_col);
    if sr_has_query {
        b.raw_rect(sr_x + sr_w - 7.0, fy + 10.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
    }
    if !compact {
        b.raw_text(
            "SEARCH",
            sr_x + 21.0,
            fy + 7.0,
            sr_w - 24.0,
            26.0,
            if state.search_open { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED },
            font_sz,
            mag_col,
            font_ls,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
    }
    b.hit(HitAction::ToggleSearch, sr_x, fy, sr_w, FILTER_BLADE_H);

    let imp_div = sr_x + sr_w + if compact { 5.0 } else { 6.0 };
    b.raw_line(imp_div, fy + 10.0, imp_div, fy + 30.0, pal.hairline, lw, false, 0.0);
    let imp_x = imp_div + if compact { 5.0 } else { 6.0 };
    let imp_w = (fx + fw - imp_x - right_pad).max(28.0);
    let imp_hovered = state.hovered_hit == Some(HitAction::ToggleImport);
    b.raw_rect(
        imp_x,
        fy + 7.0,
        imp_w,
        26.0,
        if imp_hovered {
            pal.ink.with_alpha(if pal.is_dark { 0.16 } else { 0.12 })
        } else if pal.is_dark {
            BpUiColor::srgb(255, 255, 255, 0.10)
        } else {
            BpUiColor::srgb(255, 255, 255, 0.30)
        },
        if imp_hovered { pal.accent } else { pal.hairline },
        1.0,
    );
    b.raw_text(
        if compact { "+" } else { "+ IMPORT" },
        imp_x,
        fy + 7.0,
        imp_w,
        26.0,
        BP_FONT_SANS_SEMI,
        font_sz,
        pal.ink,
        font_ls,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(HitAction::ToggleImport, imp_x, fy, imp_w, FILTER_BLADE_H);

    // 3b. Subtle Source Pagination / Attribution Pill in Library ONLY (NEVER a global toast, `ADR-0011`).
    let mut next_overlay_bottom = fy - 10.0;
    let source_pill: Option<(String, bool)> = match state.filter {
        FilterTab::Wallhaven | FilterTab::All
            if state.wallhaven_total > 0
                || state.wallhaven_loading_more
                || state.wallhaven_page > 0 =>
        {
            let loaded = state.items.iter().filter(|it| it.source == ItemSource::Wallhaven).count() as u32;
            let txt = if state.wallhaven_total > 0 && state.wallhaven_loading_more {
                format!("WALLHAVEN · {} / {} · LOADING...", format_thousands(loaded), format_thousands(state.wallhaven_total))
            } else if state.wallhaven_total > 0 {
                format!("WALLHAVEN · {} / {}", format_thousands(loaded), format_thousands(state.wallhaven_total))
            } else if state.wallhaven_loading_more {
                format!("WALLHAVEN · P{} · LOADING...", state.wallhaven_page.max(1))
            } else {
                format!("WALLHAVEN · P{}/{}", state.wallhaven_page.max(1), state.wallhaven_last_page.max(1))
            };
            Some((txt, state.wallhaven_loading_more))
        }
        FilterTab::Curated => {
            let n = state
                .items
                .iter()
                .filter(|it| matches!(it.source, ItemSource::Curated | ItemSource::Local))
                .count() as u32;
            (n > 0).then(|| (format!("GALLERY · {}", format_thousands(n)), false))
        }
        FilterTab::Space => {
            let n = state.items.iter().filter(|it| it.source == ItemSource::Space).count() as u32;
            let txt = if state.extra_loading_space && n == 0 {
                "WEBB / ESO · LOADING...".to_string()
            } else if state.extra_loading_space {
                format!("WEBB / ESO · {} · LOADING...", format_thousands(n))
            } else if n > 0 {
                format!("WEBB / ESO · {}", format_thousands(n))
            } else {
                String::new()
            };
            (!txt.is_empty()).then_some((txt, state.extra_loading_space))
        }
        FilterTab::Konachan => {
            let n = state.items.iter().filter(|it| it.source == ItemSource::Konachan).count() as u32;
            let prefix = if state.content_purity == ContentPurity::Sfw {
                "ANIME".to_string()
            } else {
                format!("ANIME {}", state.content_purity.pill_label())
            };
            let txt = if state.extra_loading_konachan && n == 0 {
                format!("{prefix} · LOADING...")
            } else if state.extra_loading_konachan {
                format!("{prefix} · {} · LOADING...", format_thousands(n))
            } else if n > 0 {
                format!("{prefix} · {}", format_thousands(n))
            } else {
                String::new()
            };
            (!txt.is_empty()).then_some((txt, state.extra_loading_konachan))
        }
        FilterTab::AlphaCoders if state.has_alphacoders_api_key() => {
            let n = state.items.iter().filter(|it| it.source == ItemSource::AlphaCoders).count() as u32;
            let txt = if state.extra_loading_alphacoders && n == 0 {
                "ALPHA · LOADING...".to_string()
            } else if state.extra_loading_alphacoders {
                format!("ALPHA · {} · LOADING...", format_thousands(n))
            } else if n > 0 {
                format!("ALPHA · {}", format_thousands(n))
            } else {
                String::new()
            };
            (!txt.is_empty()).then_some((txt, state.extra_loading_alphacoders))
        }
        _ => None,
    };
    if let Some((pager_txt, dot_accent)) = source_pill {
        let est = crate::text_fit::estimate_text_width(&pager_txt, BP_FONT_MONO_REG, 8.0, 0.2);
        let pw = (est + 24.0).clamp(124.0, 224.0);
        let ph = 24.0;
        let right_space = vw - (fx + fw) - 26.0;
        if right_space >= pw {
            let px = vw - 18.0 - pw;
            let py = fy + (FILTER_BLADE_H - ph) * 0.5;
            b.cur_z = 14;
            b.raw_glass(px, py, pw, ph, pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.72)), pal.hairline, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
            b.raw_rect(px + 9.0, py + (ph - 4.0) * 0.5, 4.0, 4.0, if dot_accent { pal.accent } else { pal.muted }, BpUiColor::clear(), 0.0);
            let shown = truncate_with_ellipsis(&pager_txt, pw - 22.0, BP_FONT_MONO_REG, 8.0, 0.2);
            b.raw_text(&shown, px + 17.0, py, pw - 21.0, ph, BP_FONT_MONO_REG, 8.0, pal.ink, 0.2, BP_UI_FLAG_TEXT_VCENTER);
            b.blocker(px, py, pw, ph);
        }
    }

    // 3c. Sleek 26px Wallhaven Topic Chip Strip above the Filter Blade when on `WALLHAVEN` tab.
    if state.filter == FilterTab::Wallhaven {
        let strip_w = fw.min(vw - 48.0).max(320.0);
        let strip_x = (vw - strip_w) * 0.5;
        let strip_y = fy - 8.0 - TOPIC_STRIP_H;
        draw_wallhaven_topic_strip(state, b, pal, strip_x, strip_y, strip_w, lw);
        next_overlay_bottom = strip_y - 10.0;
    }

    // 3d. Non-blocking floating hint when 18+ is active without a Wallhaven API key & popover is closed.
    if !state.filters_open
        && state.content_purity == ContentPurity::Nsfw
        && !state.has_wallhaven_api_key()
        && matches!(state.filter, FilterTab::Wallhaven | FilterTab::All)
    {
        let hw = 296.0f32.min(vw - 32.0).max(240.0);
        let hh = 24.0;
        let hx = snap_pt((vw - hw) * 0.5, b.scale);
        let hy = snap_pt(next_overlay_bottom - hh, b.scale);
        if hy >= CMD_BLADE_TOP + CMD_BLADE_H + 12.0 {
            b.cur_z = 15;
            b.raw_glass(hx, hy, hw, hh, pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.76)), pal.accent, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
            b.blocker(hx, hy, hw, hh);
            b.raw_rect(hx + 8.0, hy + (hh - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
            let btn_w = 64.0;
            let msg_w = (hw - btn_w - 24.0).max(90.0);
            let msg = truncate_with_ellipsis("WALLHAVEN 18+ NEEDS API KEY", msg_w, BP_FONT_MONO_REG, 7.8, 0.2);
            b.raw_text(&msg, hx + 16.0, hy, msg_w, hh, BP_FONT_MONO_REG, 7.8, pal.ink, 0.2, BP_UI_FLAG_TEXT_VCENTER);
            let bx_key = snap_pt(hx + hw - btn_w - 4.0, b.scale);
            let by_key = snap_pt(hy + 3.0, b.scale);
            b.raw_rect(bx_key, by_key, btn_w, hh - 6.0, pal.accent, BpUiColor::clear(), 0.0);
            b.raw_text("ADD KEY", bx_key, by_key, btn_w, hh - 6.0, BP_FONT_SANS_BOLD, 7.6, pal.accent_ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            b.hit(HitAction::FocusWallhavenKey, hx, hy, hw, hh);
            next_overlay_bottom = hy - 8.0;
        }
    }

    // 4. Floating `FILTERS` popover + `SEARCH` / `IMPORT` bars above the blade/strip (z=16..17).
    let min_top = CMD_BLADE_TOP + CMD_BLADE_H + if state.status_is_visible() { 42.0 } else { 12.0 };
    let bar_h = 38.0;
    if let Some((pop_x, pop_y, pop_w, pop_h)) = filters_popover_rect_for(state, vw, vh) {
        draw_filters_popover(state, b, pal, pop_x, pop_y, pop_w, pop_h, lw);
        next_overlay_bottom = pop_y - 10.0;
    }

    b.cur_z = 16;
    let bar_glass = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.86));
    let draw_bar = |b: &mut UiBuilder,
                    x: f32,
                    y: f32,
                    w: f32,
                    raw_text: &str,
                    is_empty: bool,
                    size: f32,
                    ls: f32,
                    act: HitAction,
                    clear_act: Option<HitAction>| {
        b.raw_glass(x, y, w, bar_h, bar_glass, pal.accent, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
        b.raw_ticks(x, y, w, bar_h, pal.tick_ink, 5.0, lw, false);
        b.blocker(x, y, w, bar_h);
        let has_clear = clear_act.is_some() && !is_empty;
        let clr_w = if has_clear { 34.0 } else { 0.0 };
        let text_max = (w - 30.0 - clr_w).max(16.0);
        let shown = if is_empty {
            truncate_with_ellipsis(raw_text, text_max, BP_FONT_MONO_REG, size, ls)
        } else {
            tail_with_ellipsis(raw_text, text_max, BP_FONT_MONO_REG, size, ls)
        };
        b.raw_text(&shown, x + 14.0, y, text_max, bar_h, BP_FONT_MONO_REG, size, if is_empty { pal.muted } else { pal.ink }, ls, BP_UI_FLAG_TEXT_VCENTER);
        if !is_empty {
            let caret_off = crate::text_fit::estimate_text_width(&shown, BP_FONT_MONO_REG, size, ls).min(text_max);
            b.raw_rect(x + 14.0 + caret_off + 1.5, y + 11.0, lw.max(1.0), 15.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        let body_w = (w - clr_w).max(16.0);
        b.hit(act, x, y, body_w, bar_h);
        if has_clear {
            if let Some(c_act) = clear_act {
                let cx_btn = snap_pt(x + w - clr_w, b.scale);
                let hovered = state.hovered_hit == Some(c_act);
                if hovered {
                    b.raw_rect(cx_btn, y + 1.0, (clr_w - 1.0).max(12.0), bar_h - 2.0, pal.ink.with_alpha(0.10), BpUiColor::clear(), 0.0);
                }
                b.raw_line(cx_btn, y + 8.0, cx_btn, y + bar_h - 8.0, pal.hairline, lw, false, 0.0);
                b.raw_text(
                    "\u{00D7}",
                    cx_btn,
                    y,
                    clr_w,
                    bar_h,
                    BP_FONT_SANS_MED,
                    12.0,
                    if hovered { pal.ink } else { pal.muted },
                    0.0,
                    BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
                );
                b.hit(c_act, cx_btn, y, clr_w, bar_h);
            }
        }
    };

    let q_txt = if state.query.is_empty() { "SEARCH WALLPAPERS · ENTER SEARCH · ESC CLOSE" } else { &state.query };
    let p_txt = if state.import_path.is_empty() { "DROP MEDIA OR ENTER FILE PATH · ENTER IMPORT · ESC" } else { &state.import_path };
    let search_clear_act = Some(HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL));
    let can_stack_two = next_overlay_bottom - (bar_h * 2.0 + 10.0) >= min_top;

    if state.search_open && state.import_open && !can_stack_two {
        let gap = 10.0;
        let row_w = fw.min(vw - 48.0).max(320.0);
        let half_w = ((row_w - gap) * 0.5).max(120.0);
        let row_x = (vw - row_w) * 0.5;
        let row_y = (next_overlay_bottom - bar_h).max(min_top);
        draw_bar(b, row_x, row_y, half_w, q_txt, state.query.is_empty(), 9.2, 0.22, HitAction::FocusSearch, search_clear_act);
        draw_bar(b, row_x + half_w + gap, row_y, half_w, p_txt, state.import_path.is_empty(), 9.2, 0.22, HitAction::FocusImport, None);
    } else {
        if state.search_open && next_overlay_bottom - bar_h >= min_top {
            let sw = (fw - 120.0).clamp(280.0, 520.0);
            let sx = (vw - sw) * 0.5;
            let sy = next_overlay_bottom - bar_h;
            draw_bar(b, sx, sy, sw, q_txt, state.query.is_empty(), 10.0, 0.3, HitAction::FocusSearch, search_clear_act);
            next_overlay_bottom = sy - 10.0;
        }
        if state.import_open && next_overlay_bottom - bar_h >= min_top {
            let iw = fw.min(540.0);
            let ix = (vw - iw) * 0.5;
            let iy = next_overlay_bottom - bar_h;
            draw_bar(b, ix, iy, iw, p_txt, state.import_path.is_empty(), 9.5, 0.25, HitAction::FocusImport, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wallhaven_topic_strip(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    x: f32,
    y: f32,
    w: f32,
    lw: f32,
) {
    let mut strip = elem_floating(UiBuilder::hash("wh_topics", 0), x, y, w, TOPIC_STRIP_H, false, 14, false);
    strip.style.kind = BP_UI_CMD_GLASS;
    strip.style.bg = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.82));
    strip.style.border_or_bg2 = pal.hairline;
    strip.style.border_w = lw;
    strip.style.grain_alpha = pal.grain_alpha;
    strip.style.rim_alpha = pal.rim_alpha;
    strip.style.shadow_alpha = pal.shadow_alpha;
    b.open(&strip);
    b.close();

    b.cur_z = 15;
    b.blocker(x, y, w, TOPIC_STRIP_H);

    let pad = 6.0;
    let gap = 3.0;
    let count = ALL_WALLHAVEN_TOPICS.len();
    let chip_w = ((w - pad * 2.0 - gap * (count.saturating_sub(1) as f32)) / count as f32).max(26.0);
    let chip_h = TOPIC_STRIP_H - 6.0;
    let cy = y + 3.0;
    let active_fill = if pal.is_dark { pal.ink.with_alpha(0.14) } else { BpUiColor::srgb(255, 255, 255, 0.72) };
    let inactive_ink = if pal.is_dark { pal.ink.with_alpha(0.74) } else { pal.muted };

    for (ti, &topic) in ALL_WALLHAVEN_TOPICS.iter().enumerate() {
        let cx = x + pad + ti as f32 * (chip_w + gap);
        if cx + chip_w > x + w - pad + 1.0 {
            break;
        }
        let active = state.wallhaven_topic == topic;
        let hovered = state.hovered_hit == Some(HitAction::set_wallhaven_topic(ti as u8));
        if active {
            b.raw_rect(cx, cy, chip_w, chip_h, active_fill, if hovered { pal.accent } else { pal.hairline }, 1.0);
            b.raw_rect(cx + 4.0, cy + (chip_h - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        } else if hovered {
            b.raw_rect(cx, cy, chip_w, chip_h, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
        let lbl_x = cx + if active { 8.0 } else { 1.0 };
        let lbl_w = (chip_w - if active { 9.0 } else { 2.0 }).max(14.0);
        let lbl = truncate_with_ellipsis(topic.label(), lbl_w, BP_FONT_MONO_REG, 7.6, 0.15);
        b.raw_text(
            &lbl,
            lbl_x,
            cy,
            lbl_w,
            chip_h,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            7.6,
            if active || hovered { pal.ink } else { inactive_ink },
            0.15,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::set_wallhaven_topic(ti as u8), cx, y, chip_w, TOPIC_STRIP_H);
    }
}

struct FilterBladeLayout {
    compact: bool,
    fw: f32,
    fx: f32,
    fy: f32,
    left_pad: f32,
    right_pad: f32,
    tab_gap: f32,
    tabs: [(&'static str, FilterTab, u8, f32); 7],
    active_flt_count: usize,
    flt_div_x: f32,
    flt_x: f32,
    flt_w: f32,
    pur_w: f32,
    pur_gap: f32,
    sr_w: f32,
}

fn filter_blade_layout(state: &GuiState, vw: f32, vh: f32) -> FilterBladeLayout {
    let compact = vw <= 960.0;
    let target_fw = if compact { 566.0 } else { FILTER_BLADE_W };
    let fw = target_fw.min(vw - 24.0).max(320.0);
    let fx = (vw - fw) * 0.5;
    let fy = vh - 24.0 - FILTER_BLADE_H;

    let base_tabs: [(&str, FilterTab, u8, f32); 7] = if compact {
        [
            ("ALL", FilterTab::All, FilterTab::All.code(), 38.0),
            ("GAL", FilterTab::Curated, FilterTab::Curated.code(), 40.0),
            ("WH", FilterTab::Wallhaven, FilterTab::Wallhaven.code(), 36.0),
            ("ESA", FilterTab::Space, FilterTab::Space.code(), 40.0),
            ("ANIME", FilterTab::Konachan, FilterTab::Konachan.code(), 50.0),
            ("ALPHA", FilterTab::AlphaCoders, FilterTab::AlphaCoders.code(), 50.0),
            ("SHDR", FilterTab::Shaders, FilterTab::Shaders.code(), 46.0),
        ]
    } else {
        [
            ("ALL", FilterTab::All, FilterTab::All.code(), 40.0),
            ("GALLERY", FilterTab::Curated, FilterTab::Curated.code(), 68.0),
            ("WALLHAVEN", FilterTab::Wallhaven, FilterTab::Wallhaven.code(), 84.0),
            ("WEBB/ESO", FilterTab::Space, FilterTab::Space.code(), 74.0),
            ("ANIME", FilterTab::Konachan, FilterTab::Konachan.code(), 54.0),
            ("ALPHA", FilterTab::AlphaCoders, FilterTab::AlphaCoders.code(), 54.0),
            ("SHADERS", FilterTab::Shaders, FilterTab::Shaders.code(), 68.0),
        ]
    };
    let tab_gap = if compact { 2.0 } else { 3.0 };
    let left_pad = if compact { 8.0 } else { 10.0 };
    let right_pad = if compact { 8.0 } else { 10.0 };
    let active_flt_count = state.active_popover_filter_count();
    let flt_w = if compact {
        56.0
    } else if active_flt_count > 0 {
        76.0
    } else {
        68.0
    };
    let pur_w = if compact { 34.0 } else { 58.0 };
    let pur_gap = if compact { 4.0 } else { 6.0 };
    let sr_w = if compact { 28.0 } else { 72.0 };
    let imp_min_w = if compact { 32.0 } else { 74.0 };
    let div_total = if compact { 31.0 } else { 35.0 };
    let tabs_avail = (fw - left_pad - right_pad - flt_w - pur_gap - pur_w - sr_w - imp_min_w - div_total - tab_gap * 6.0).max(120.0);
    let base_sum: f32 = base_tabs.iter().map(|t| t.3).sum();
    let tab_scale = if base_sum > tabs_avail { tabs_avail / base_sum } else { 1.0 };
    let tabs: [(&str, FilterTab, u8, f32); 7] = base_tabs.map(|(lbl, ft, code, tw)| {
        (lbl, ft, code, (tw * tab_scale).floor().max(18.0))
    });
    let mut tab_cursor = fx + left_pad;
    for (ti, &(_, _, _, tw)) in tabs.iter().enumerate() {
        tab_cursor += tw + if ti + 1 < tabs.len() { tab_gap } else { 0.0 };
    }
    let flt_div_x = tab_cursor + if compact { 4.0 } else { 5.0 };
    let flt_x = flt_div_x + if compact { 5.0 } else { 6.0 };
    FilterBladeLayout {
        compact,
        fw,
        fx,
        fy,
        left_pad,
        right_pad,
        tab_gap,
        tabs,
        active_flt_count,
        flt_div_x,
        flt_x,
        flt_w,
        pur_w,
        pur_gap,
        sr_w,
    }
}

fn filters_popover_rect_for(state: &GuiState, vw: f32, vh: f32) -> Option<(f32, f32, f32, f32)> {
    if state.view != GuiView::Library || !state.filters_open {
        return None;
    }
    let blade = filter_blade_layout(state, vw, vh);
    let mut next_overlay_bottom = blade.fy - 10.0;
    if state.filter == FilterTab::Wallhaven {
        let strip_y = blade.fy - 8.0 - TOPIC_STRIP_H;
        next_overlay_bottom = strip_y - 10.0;
    }
    let min_top = CMD_BLADE_TOP + CMD_BLADE_H + if state.status_is_visible() { 42.0 } else { 12.0 };
    let bar_h = 38.0;
    let want_bars = usize::from(state.search_open) + usize::from(state.import_open);
    let avail_pop_h = (next_overlay_bottom - min_top - if want_bars > 0 { bar_h + 10.0 } else { 0.0 }).max(0.0);
    let pop_h = avail_pop_h.min(filters_popover_ideal_h(state));
    if pop_h < 196.0 {
        return None;
    }
    let pop_w = FILTER_POPOVER_W.min(vw - 48.0).max(300.0);
    let flt_center = blade.flt_x + blade.flt_w * 0.5;
    let pop_x = (flt_center - pop_w * 0.5).clamp(24.0, (vw - 24.0 - pop_w).max(24.0));
    let pop_y = (next_overlay_bottom - pop_h).max(min_top);
    Some((pop_x, pop_y, pop_w, pop_h))
}

/// Shared geometry for Library's floating `FILTERS` popover (single source of truth for
/// rendering and outside-click dismissal).
pub fn filters_popover_rect(state: &GuiState) -> Option<(f32, f32, f32, f32)> {
    let vw = state.viewport_w.max(MIN_VIEWPORT_W);
    let vh = state.viewport_h.max(MIN_VIEWPORT_H);
    filters_popover_rect_for(state, vw, vh)
}

fn filters_popover_ideal_h(state: &GuiState) -> f32 {
    let show_nsfw_feed = state.content_purity == ContentPurity::Nsfw;
    let show_wh_nsfw_hint = show_nsfw_feed && !state.has_wallhaven_api_key();
    let show_kind_row = state.has_visible_video_or_scene_items();
    let extra_rows = (usize::from(show_nsfw_feed)
        + usize::from(show_wh_nsfw_hint)
        + usize::from(show_kind_row)) as f32;
    (273.5 + extra_rows * 22.5).min(FILTER_POPOVER_H)
}

#[allow(clippy::too_many_arguments)]
fn draw_filters_popover(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    lw: f32,
) {
    let mut pop = elem_floating(UiBuilder::hash("flt_pop", 0), x, y, w, h, false, 16, false);
    pop.style.kind = BP_UI_CMD_GLASS;
    pop.style.flags = BP_UI_FLAG_TICKS_EXT;
    pop.style.bg = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.86));
    pop.style.border_or_bg2 = pal.hairline;
    pop.style.border_w = lw;
    pop.style.grain_alpha = pal.grain_alpha;
    pop.style.rim_alpha = pal.rim_alpha;
    pop.style.shadow_alpha = pal.shadow_alpha;
    pop.style.tick_arm = 5.5;
    b.open(&pop);
    b.close();

    b.cur_z = 17;
    b.blocker(x, y, w, h);

    let has_key = state.has_wallhaven_api_key();
    let show_wh_nsfw_hint = state.content_purity == ContentPurity::Nsfw && !has_key;
    let show_kind_row = state.has_visible_video_or_scene_items();
    let raster_filters_enabled = state.filter != FilterTab::Shaders;
    let ideal_full_h = filters_popover_ideal_h(state);
    let compact_pop = h + 0.5 < ideal_full_h;
    let tight_pop = h < 260.0;
    let row_h = if tight_pop { 16.5 } else if compact_pop { 18.0 } else { 19.5 };
    let row_step = if tight_pop { 18.5 } else if compact_pop { 20.5 } else { 22.5 };
    let div_pad = if tight_pop { 4.0 } else if compact_pop { 5.0 } else { 6.0 };
    let ix = x + 16.0;
    let iw = w - 32.0;
    let mut cy = y + if tight_pop { 8.0 } else { 10.0 };

    let can_reset = state.has_any_filter();
    let close_w = 20.0;
    let close_x = snap_pt(ix + iw - close_w, b.scale);
    let rst_w = 56.0;
    let rst_x = snap_pt(close_x - 4.0 - rst_w, b.scale);
    let hdr_w = (rst_x - ix - 8.0).max(80.0);
    let hdr_txt = truncate_with_ellipsis("FILTERS / SOURCES & CATALOG", hdr_w, BP_FONT_SANS_BOLD, 10.0, 0.35);
    b.raw_text(&hdr_txt, ix, cy, hdr_w, 16.0, BP_FONT_SANS_BOLD, 10.0, pal.ink, 0.35, BP_UI_FLAG_TEXT_VCENTER);

    let rst_hovered = state.hovered_hit == Some(HitAction::ResetFilters);
    b.raw_rect(
        rst_x,
        cy,
        rst_w,
        16.0,
        if rst_hovered {
            pal.ink.with_alpha(0.14)
        } else if can_reset {
            pal.ink.with_alpha(0.08)
        } else {
            BpUiColor::clear()
        },
        if rst_hovered { pal.accent } else { pal.hairline },
        lw,
    );
    b.raw_text(
        "RESET",
        rst_x,
        cy,
        rst_w,
        16.0,
        BP_FONT_MONO_SEMI,
        8.2,
        if can_reset || rst_hovered { pal.ink } else { pal.muted },
        0.25,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(HitAction::ResetFilters, rst_x, cy, rst_w, 16.0);

    let close_hovered = state.is_hit_hovered_at(HitAction::ToggleFilters, close_x, cy, close_w, 16.0);
    b.raw_rect(
        close_x,
        cy,
        close_w,
        16.0,
        if close_hovered { pal.ink.with_alpha(0.14) } else { BpUiColor::clear() },
        if close_hovered { pal.accent } else { pal.hairline },
        lw,
    );
    b.raw_text(
        "\u{00D7}",
        close_x,
        cy,
        close_w,
        16.0,
        BP_FONT_SANS_MED,
        10.5,
        if close_hovered { pal.ink } else { pal.muted },
        0.0,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.hit(HitAction::ToggleFilters, close_x, cy, close_w, 16.0);
    cy += if tight_pop { 19.0 } else { 21.0 };
    b.raw_line(ix, cy, ix + iw, cy, pal.hairline, lw, false, 0.0);
    cy += div_pad;

    // Show dedicated `FEED: ALL | ONLY NSFW` toggle ONLY when global Purity is `NSFW`.
    if state.content_purity == ContentPurity::Nsfw {
        draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "FEED:", true, &[
            ("ALL", !state.nsfw_only, false, HitAction::set_nsfw_only(false)),
            ("ONLY NSFW", state.nsfw_only, true, HitAction::set_nsfw_only(true)),
        ]);
        cy += row_step;
    }

    let lbl_w = 72.0f32.min(iw * 0.24);
    let lbl_col = if pal.is_dark { pal.ink.with_alpha(0.80) } else { pal.muted };
    let sx = ix + lbl_w + 6.0;
    let sw = (iw - lbl_w - 6.0).max(80.0);

    if show_wh_nsfw_hint {
        let btn_w = 66.0;
        let box_x = snap_pt(sx, b.scale);
        let box_y = snap_pt(cy, b.scale);
        let box_w = snap_pt(sx + sw, b.scale) - box_x;
        let box_h = snap_pt(row_h, b.scale);
        let hint_hovered = state.is_hit_hovered_at(HitAction::FocusWallhavenKey, box_x, box_y, box_w, box_h);
        b.raw_rect(
            box_x,
            box_y,
            box_w,
            box_h,
            pal.ink.with_alpha(if hint_hovered { 0.12 } else { 0.06 }),
            pal.accent,
            lw,
        );
        b.raw_rect(box_x + 6.0, box_y + (box_h - 4.0) * 0.5, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        let hint_w = (box_w - btn_w - 18.0).max(80.0);
        let hint_txt = truncate_with_ellipsis("WALLHAVEN 18+ NEEDS API KEY", hint_w, BP_FONT_MONO_REG, 7.6, 0.18);
        b.raw_text(&hint_txt, box_x + 14.0, box_y, hint_w, box_h, BP_FONT_MONO_REG, 7.6, pal.ink, 0.18, BP_UI_FLAG_TEXT_VCENTER);
        let ak_x = snap_pt(box_x + box_w - btn_w, b.scale);
        b.raw_rect(ak_x, box_y, btn_w, box_h, pal.accent, BpUiColor::clear(), 0.0);
        b.raw_text("ADD KEY", ak_x, box_y, btn_w, box_h, BP_FONT_SANS_BOLD, 7.6, pal.accent_ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(HitAction::FocusWallhavenKey, box_x, box_y, box_w, box_h);
        cy += row_step;
    }

    draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "RES:", raster_filters_enabled, &[
        ("ANY", state.res_filter == ResolutionFilter::Any, false, HitAction::SetResolutionFilter(0)),
        ("1080P+", state.res_filter == ResolutionFilter::Fhd1080p, true, HitAction::SetResolutionFilter(1)),
        ("2K+", state.res_filter == ResolutionFilter::Qhd2k, true, HitAction::SetResolutionFilter(2)),
        ("4K+", state.res_filter == ResolutionFilter::Uhd4k, true, HitAction::SetResolutionFilter(3)),
    ]);
    cy += row_step;

    draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "ASPECT:", raster_filters_enabled, &[
        ("ANY", state.aspect_filter == AspectFilter::Any, false, HitAction::SetAspectFilter(0)),
        ("16:9", state.aspect_filter == AspectFilter::Ratio16x9, true, HitAction::SetAspectFilter(1)),
        ("16:10", state.aspect_filter == AspectFilter::Ratio16x10, true, HitAction::SetAspectFilter(2)),
        ("21:9", state.aspect_filter == AspectFilter::Ratio21x9, true, HitAction::SetAspectFilter(3)),
    ]);
    cy += row_step;

    if show_kind_row {
        draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "KIND:", true, &[
            ("ALL", state.kind_filter == KindFilter::All, false, HitAction::SetKindFilter(0)),
            ("IMAGES", state.kind_filter == KindFilter::Images, true, HitAction::SetKindFilter(1)),
            ("VIDEO", state.kind_filter == KindFilter::Video, true, HitAction::SetKindFilter(2)),
            ("SCENES", state.kind_filter == KindFilter::Scenes, true, HitAction::SetKindFilter(3)),
        ]);
        cy += row_step;
    }

    b.raw_line(ix, cy, ix + iw, cy, pal.hairline, lw, false, 0.0);
    cy += div_pad;

    draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "WH CAT:", raster_filters_enabled, &[
        ("ALL", state.wallhaven_category == WallhavenCategory::All, false, HitAction::SetWallhavenCategory(0)),
        ("GEN", state.wallhaven_category == WallhavenCategory::General, true, HitAction::SetWallhavenCategory(1)),
        ("ANIME", state.wallhaven_category == WallhavenCategory::Anime, true, HitAction::SetWallhavenCategory(2)),
        ("PPL", state.wallhaven_category == WallhavenCategory::People, true, HitAction::SetWallhavenCategory(3)),
    ]);
    cy += row_step;

    let sort_opts: Vec<(&str, bool, bool, HitAction)> = ALL_WALLHAVEN_SORTINGS
        .iter()
        .enumerate()
        .map(|(i, &s)| (s.label(), state.wallhaven_sorting == s, i > 0, HitAction::set_wallhaven_sorting(i as u8)))
        .collect();
    draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "SORT:", raster_filters_enabled, &sort_opts);
    cy += row_step;

    let range_enabled = raster_filters_enabled && state.wallhaven_sorting == WallhavenSorting::Toplist;
    let range_opts: Vec<(&str, bool, bool, HitAction)> = ALL_WALLHAVEN_TOP_RANGES
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            (
                r.label(),
                state.wallhaven_top_range == r,
                range_enabled && r != crate::state::WallhavenTopRange::Month1,
                HitAction::set_wallhaven_top_range(i as u8),
            )
        })
        .collect();
    draw_compact_seg_row(state, b, pal, lw, ix, cy, iw, row_h, "RANGE:", range_enabled, &range_opts);
    cy += row_step;

    // Color swatches row (always reserve room for divider + ANIME + WH KEY + AC KEY rows).
    let reserve_after_color = div_pad + row_step * 3.0 + 8.0;
    if cy + row_h + reserve_after_color <= y + h {
        let col_lbl = if raster_filters_enabled { lbl_col } else { pal.muted.with_alpha(0.55) };
        b.raw_text("COLOR:", ix, cy, lbl_w, row_h, BP_FONT_MONO_REG, 8.6, col_lbl, 0.25, BP_UI_FLAG_TEXT_VCENTER);
        let any_w = 34.0;
        let any_active = state.color_filter.is_none();
        let any_hovered = raster_filters_enabled && state.hovered_hit == Some(HitAction::set_color_filter(None));
        b.raw_rect(
            sx,
            cy,
            any_w,
            row_h,
            if any_active {
                pal.ink.with_alpha(0.14)
            } else if any_hovered {
                pal.ink.with_alpha(0.08)
            } else {
                BpUiColor::clear()
            },
            if any_hovered { pal.accent } else { pal.hairline },
            1.0,
        );
        b.raw_text("ANY", sx, cy, any_w, row_h, BP_FONT_MONO_REG, 7.8, if (any_active || any_hovered) && raster_filters_enabled { pal.ink } else { pal.muted }, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        if raster_filters_enabled {
            b.hit(HitAction::set_color_filter(None), sx, cy, any_w, row_h);
        }

        let sw_x0 = sx + any_w + 6.0;
        let sw_avail = (sx + sw - sw_x0).max(80.0);
        let sw_gap = 4.0;
        let sw_count = WALLHAVEN_COLOR_SWATCHES.len();
        let sw_size = ((sw_avail - sw_gap * (sw_count.saturating_sub(1) as f32)) / sw_count as f32)
            .min(row_h - 3.0)
            .max(10.0);
        let sw_y = cy + (row_h - sw_size) * 0.5;
        let sw_alpha = if raster_filters_enabled { 1.0 } else { 0.45 };
        for (ci, &rgb) in WALLHAVEN_COLOR_SWATCHES.iter().enumerate() {
            let cx = sw_x0 + ci as f32 * (sw_size + sw_gap);
            let r = ((rgb >> 16) & 0xFF) as u8;
            let g = ((rgb >> 8) & 0xFF) as u8;
            let bl = (rgb & 0xFF) as u8;
            let selected = state.color_filter == Some(rgb);
            let sw_hovered = raster_filters_enabled && state.hovered_hit == Some(HitAction::set_color_filter(Some(rgb)));
            if selected {
                b.raw_rect(cx - 1.5, sw_y - 1.5, sw_size + 3.0, sw_size + 3.0, BpUiColor::clear(), pal.accent, 1.5);
            } else if sw_hovered {
                b.raw_rect(cx - 1.5, sw_y - 1.5, sw_size + 3.0, sw_size + 3.0, BpUiColor::clear(), pal.ink.with_alpha(0.75), 1.0);
            }
            b.raw_rect(cx, sw_y, sw_size, sw_size, BpUiColor::srgb(r, g, bl, sw_alpha), pal.hairline, 1.0);
            if raster_filters_enabled {
                b.hit(HitAction::set_color_filter(Some(rgb)), cx - 1.0, cy, sw_size + 2.0, row_h);
            }
        }
        cy += row_step;
    }

    // Extra Sources & Personal Keys section divider
    if cy + div_pad + row_h <= y + h - 4.0 {
        b.raw_line(ix, cy, ix + iw, cy, pal.hairline, lw, false, 0.0);
        cy += div_pad;
    }

    // One-click Konachan (>= 1920px) opt-in toggle chip
    if cy + row_h <= y + h - 4.0 {
        b.raw_text("ANIME:", ix, cy, lbl_w, row_h, BP_FONT_MONO_REG, 8.6, lbl_col, 0.25, BP_UI_FLAG_TEXT_VCENTER);
        let k_on = state.konachan_enabled;
        let k_hovered = state.hovered_hit == Some(HitAction::ToggleKonachanEnabled);
        let chip_fill = if k_on {
            pal.accent
        } else if k_hovered {
            pal.ink.with_alpha(0.12)
        } else {
            pal.ink.with_alpha(0.06)
        };
        let chip_border = if k_on || k_hovered { pal.accent } else { pal.hairline };
        let chip_ink = if k_on { pal.accent_ink } else { pal.ink };
        b.raw_rect(sx, cy, sw, row_h, chip_fill, chip_border, lw);
        let k_raw = if k_on {
            format!("KONACHAN {} (>=1920P) · ON", state.content_purity.label())
        } else {
            format!("KONACHAN {} (>=1920P) · OFF", state.content_purity.label())
        };
        let k_txt = truncate_with_ellipsis(&k_raw, sw - 12.0, BP_FONT_MONO_SEMI, 8.0, 0.2);
        b.raw_text(&k_txt, sx + 6.0, cy, sw - 12.0, row_h, if k_on { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG }, 8.0, chip_ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(HitAction::ToggleKonachanEnabled, sx, cy, sw, row_h);
        cy += row_step;
    }

    // Helper closure for masked API-key rows: explicit [SAVE] button while editing,
    // non-destructive focus on clicking input box, and [CLR] button when a key is saved.
    let draw_key_row = |b: &mut UiBuilder,
                        cy_row: f32,
                        label: &str,
                        has_k: bool,
                        editing: bool,
                        masked: String,
                        focus_act: HitAction,
                        edit_act: HitAction,
                        clear_act: HitAction| {
        b.raw_text(label, ix, cy_row, lbl_w, row_h, BP_FONT_MONO_REG, 8.6, lbl_col, 0.25, BP_UI_FLAG_TEXT_VCENTER);
        let save_w = if editing { 42.0 } else { 0.0 };
        let clr_w = if has_k { 34.0 } else { 0.0 };
        let btns_w = (if editing { save_w + 4.0 } else { 0.0 }) + (if has_k { clr_w + 4.0 } else { 0.0 });
        let key_w = (sw - btns_w).max(80.0);
        let input_act = if editing { focus_act } else { edit_act };
        let input_hovered = state.hovered_hit == Some(input_act);
        let key_border = if editing || input_hovered { pal.accent } else { pal.hairline };
        let key_fill = if editing {
            pal.ink.with_alpha(0.10)
        } else if input_hovered {
            pal.ink.with_alpha(0.06)
        } else {
            BpUiColor::clear()
        };
        b.raw_rect(sx, cy_row, key_w, row_h, key_fill, key_border, if editing { 1.5 } else { 1.0 });
        let has_display_key = !masked.is_empty();
        let display_txt = if has_display_key {
            if editing { masked } else { format!("{masked} · SAVED") }
        } else if editing {
            "TYPE KEY · ENTER TO SAVE".to_string()
        } else {
            "ADD PERSONAL KEY (OPTIONAL)".to_string()
        };
        let text_pad_l = if editing && !has_display_key { 10.0 } else { 7.0 };
        let text_w = (key_w - text_pad_l - 7.0).max(24.0);
        let key_txt = truncate_with_ellipsis(&display_txt, text_w, BP_FONT_MONO_REG, 8.0, 0.25);
        b.raw_text(
            &key_txt,
            sx + text_pad_l,
            cy_row,
            text_w,
            row_h,
            BP_FONT_MONO_REG,
            8.0,
            if has_display_key { pal.ink } else { pal.muted },
            0.25,
            BP_UI_FLAG_TEXT_VCENTER,
        );
        if editing {
            let caret_x = if has_display_key {
                sx + text_pad_l
                    + crate::text_fit::estimate_text_width(&key_txt, BP_FONT_MONO_REG, 8.0, 0.25)
                        .min(text_w - 2.0)
                    + 1.5
            } else {
                sx + 6.0
            };
            b.raw_rect(caret_x, cy_row + 3.5, lw.max(1.0), (row_h - 7.0).max(8.0), pal.accent, BpUiColor::clear(), 0.0);
        }
        // Clicking the input while editing keeps focus without wiping the draft;
        // clicking while idle starts editing.
        b.hit(input_act, sx, cy_row, key_w, row_h);
        let mut bx_btn = sx + key_w + 4.0;
        if editing {
            let save_hovered = state.hovered_hit == Some(edit_act);
            b.raw_rect(
                bx_btn,
                cy_row,
                save_w,
                row_h,
                pal.accent,
                if save_hovered { pal.ink } else { BpUiColor::clear() },
                if save_hovered { lw } else { 0.0 },
            );
            b.raw_text("SAVE", bx_btn, cy_row, save_w, row_h, BP_FONT_SANS_BOLD, 7.8, pal.accent_ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            b.hit(edit_act, bx_btn, cy_row, save_w, row_h);
            bx_btn += save_w + 4.0;
        }
        if has_k {
            let clr_hovered = state.hovered_hit == Some(clear_act);
            b.raw_rect(
                bx_btn,
                cy_row,
                clr_w,
                row_h,
                pal.ink.with_alpha(if clr_hovered { 0.14 } else { 0.06 }),
                if clr_hovered { pal.accent } else { pal.hairline },
                1.0,
            );
            b.raw_text("CLR", bx_btn, cy_row, clr_w, row_h, BP_FONT_MONO_SEMI, 7.8, pal.ink, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
            b.hit(clear_act, bx_btn, cy_row, clr_w, row_h);
        }
    };

    // Personal Wallhaven API Key input row
    let has_ac_key = state.has_alphacoders_api_key();
    let prioritize_ac = state.ac_api_key_editing && cy + row_step * 2.0 > y + h - 4.0;
    if !prioritize_ac && cy + row_h <= y + h - 4.0 {
        draw_key_row(
            b,
            cy,
            "WH KEY:",
            has_key,
            state.wh_api_key_editing,
            state.wallhaven_api_key_masked(),
            HitAction::FocusWallhavenKey,
            HitAction::ToggleWallhavenKeyEdit,
            HitAction::ClearWallhavenKey,
        );
        cy += row_step;
    }

    // Personal Alpha Coders API Key input row
    if cy + row_h <= y + h - 4.0 {
        draw_key_row(
            b,
            cy,
            "AC KEY:",
            has_ac_key,
            state.ac_api_key_editing,
            state.alphacoders_api_key_masked(),
            HitAction::FocusAlphaCodersKey,
            HitAction::ToggleAlphaCodersKeyEdit,
            HitAction::ClearAlphaCodersKey,
        );
        cy += row_step;
    }

    if cy + 10.0 <= y + h {
        let note_col = if pal.is_dark { pal.ink.with_alpha(0.74) } else { pal.muted };
        let note_raw = if state.wh_api_key_editing || state.ac_api_key_editing {
            "STORED LOCALLY ONLY · PRESS ENTER OR SAVE · ESC CANCELS"
        } else if !raster_filters_enabled {
            "PROCEDURAL SHADERS ADAPT AUTOMATICALLY TO ANY DISPLAY"
        } else if has_key && has_ac_key {
            "WALLHAVEN + ALPHA CODERS KEYS ACTIVE · ALL SOURCES READY"
        } else if has_ac_key {
            "ALPHA CODERS KEY ACTIVE · ADD WH KEY FOR WALLHAVEN 18+"
        } else if has_key {
            "WALLHAVEN KEY ACTIVE · ADD AC KEY FOR ALPHA CODERS TAB"
        } else {
            "GALLERY & WEBB / ESO READY · ADD KEYS FOR WH 18+ & ALPHA"
        };
        let note = truncate_with_ellipsis(note_raw, iw, BP_FONT_MONO_REG, 7.6, 0.2);
        b.raw_text(&note, ix, cy, iw, 12.0, BP_FONT_MONO_REG, 7.6, note_col, 0.2, BP_UI_FLAG_TEXT_VCENTER);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_compact_seg_row(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    lw: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    enabled: bool,
    opts: &[(&str, bool, bool, HitAction)],
) {
    let lbl_w = 72.0f32.min(w * 0.24);
    let lbl_col = if !enabled {
        pal.muted.with_alpha(0.55)
    } else if pal.is_dark {
        pal.ink.with_alpha(0.76)
    } else {
        pal.muted
    };
    b.raw_text(label, x, y, lbl_w, h, BP_FONT_MONO_REG, 8.6, lbl_col, 0.25, BP_UI_FLAG_TEXT_VCENTER);
    let sx = snap_pt(x + lbl_w + 6.0, b.scale);
    let sy = snap_pt(y, b.scale);
    let sw = snap_pt(x + w, b.scale) - sx;
    let sh = snap_pt(h, b.scale);
    let n = opts.len().max(1);
    let frame_col = if enabled { pal.hairline } else { pal.hairline.with_alpha(0.45) };
    for (i, &(lbl, active, use_accent, act)) in opts.iter().enumerate() {
        let ox = snap_pt(sx + (i as f32 * sw) / n as f32, b.scale);
        let nx = if i + 1 == n {
            sx + sw
        } else {
            snap_pt(sx + ((i + 1) as f32 * sw) / n as f32, b.scale)
        };
        let ow = (nx - ox).max(1.0);
        let hovered = enabled && state.is_hit_hovered_at(act, ox, sy, ow, sh);
        if active {
            let fill = if !enabled {
                pal.ink.with_alpha(0.06)
            } else if use_accent {
                pal.accent
            } else {
                pal.ink.with_alpha(0.14)
            };
            b.raw_rect(ox, sy, ow, sh, fill, BpUiColor::clear(), 0.0);
        } else if hovered {
            b.raw_rect(ox, sy, ow, sh, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
        if i > 0 && !active && !opts[i - 1].1 {
            b.raw_line(ox, sy + 4.0, ox, sy + sh - 4.0, frame_col, lw, false, 0.0);
        }
        let text_col = if !enabled {
            pal.muted.with_alpha(0.55)
        } else if active && use_accent {
            pal.accent_ink
        } else {
            pal.ink
        };
        b.raw_text(
            lbl,
            ox,
            sy,
            ow,
            sh,
            if active && enabled { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            8.4,
            text_col,
            0.2,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        if enabled {
            b.hit(act, ox, sy, ow, sh);
        }
    }
    b.raw_rect(sx, sy, sw, sh, BpUiColor::clear(), frame_col, lw);
}

fn draw_library_empty_state(
    state: &GuiState,
    b: &mut UiBuilder,
    pal: &ThemePalette,
    vw: f32,
    vh: f32,
    lw: f32,
) {
    let cw = 436.0f32.min(vw - 48.0).max(280.0);
    let ch = 132.0;
    let cx = (vw - cw) * 0.5;
    let min_top = CMD_BLADE_TOP + CMD_BLADE_H + if state.status_is_visible() { 42.0 } else { 20.0 };
    let max_bot = vh - 24.0 - FILTER_BLADE_H - if state.filter == FilterTab::Wallhaven { TOPIC_STRIP_H + 18.0 } else { 14.0 };
    let cy = ((min_top + max_bot - ch) * 0.5).clamp(min_top, (max_bot - ch).max(min_top));

    let mut card = elem_floating(UiBuilder::hash("empty_state", 0), cx, cy, cw, ch, false, 10, false);
    card.style.kind = BP_UI_CMD_GLASS;
    card.style.flags = BP_UI_FLAG_TICKS_EXT;
    card.style.bg = pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.86));
    card.style.border_or_bg2 = pal.hairline;
    card.style.border_w = lw;
    card.style.grain_alpha = pal.grain_alpha;
    card.style.rim_alpha = pal.rim_alpha;
    card.style.shadow_alpha = pal.shadow_alpha;
    card.style.tick_arm = 6.0;
    b.open(&card);
    b.close();

    b.cur_z = 11;
    b.blocker(cx, cy, cw, ch);

    let loading_extra = match state.filter {
        FilterTab::Space => state.extra_loading_space,
        FilterTab::Konachan => state.extra_loading_konachan,
        FilterTab::AlphaCoders => state.extra_loading_alphacoders,
        _ => false,
    };
    let is_loading = (state.wallhaven_searching
        && matches!(state.filter, FilterTab::Wallhaven | FilterTab::All))
        || loading_extra;
    let need_ac_key = state.filter == FilterTab::AlphaCoders && !state.has_alphacoders_api_key();
    let need_konachan = state.filter == FilterTab::Konachan && !state.konachan_enabled;
    let need_wallhaven = state.filter == FilterTab::Wallhaven && !state.wallhaven_enabled;
    let fetch_status = state.active_source_fetch_status();
    let is_network_tab = matches!(
        state.filter,
        FilterTab::Wallhaven | FilterTab::Space | FilterTab::Konachan | FilterTab::AlphaCoders
    );

    b.raw_rect(cx + 18.0, cy + 20.0, 6.0, 6.0, pal.accent, BpUiColor::clear(), 0.0);
    type EmptyCta = Option<(&'static str, HitAction)>;
    let (title, reason_raw, primary_cta, secondary_cta): (&'static str, String, EmptyCta, EmptyCta) = if is_loading {
        let (t, r) = if state.wallhaven_searching && state.filter == FilterTab::Wallhaven {
            let r = if state.query.trim().is_empty() {
                "LOADING WALLHAVEN WALLPAPERS...".to_string()
            } else {
                format!("SEARCHING WALLHAVEN FOR \"{}\"", state.query.trim().to_uppercase())
            };
            ("LOADING WALLHAVEN...", r)
        } else if loading_extra {
            match state.filter {
                FilterTab::Space => (
                    "LOADING WEBB / ESO...",
                    "FETCHING JAMES WEBB, HUBBLE & ESO FEED...".to_string(),
                ),
                FilterTab::Konachan => (
                    "LOADING ANIME FEED...",
                    "FETCHING KONACHAN WALLPAPERS...".to_string(),
                ),
                FilterTab::AlphaCoders => (
                    "LOADING ALPHA CODERS...",
                    "FETCHING ALPHA CODERS WALLPAPERS...".to_string(),
                ),
                _ => ("LOADING CATALOG...", "FETCHING WALLPAPERS...".to_string()),
            }
        } else {
            (
                "SEARCHING CATALOG...",
                "FETCHING MATCHING WALLPAPERS...".to_string(),
            )
        };
        let search_only_loading = state.filter == FilterTab::All
            && !state.query.trim().is_empty()
            && !state.has_active_popover_filters()
            && state.wallhaven_topic == crate::state::WallhavenTopic::All;
        let has_query_or_flt = !state.query.trim().is_empty() || state.has_active_popover_filters();
        let clear = if search_only_loading {
            Some(("CLEAR SEARCH", HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL)))
        } else if has_query_or_flt {
            Some(("CLEAR FILTERS", HitAction::ResetFilters))
        } else if state.filter != FilterTab::All {
            Some(("BROWSE ALL", HitAction::SetFilter(FilterTab::All.code())))
        } else {
            None
        };
        (t, r, None, clear)
    } else if need_ac_key {
        (
            "ALPHA CODERS KEY REQUIRED",
            "ADD YOUR ALPHA CODERS API KEY IN FILTERS TO BROWSE".to_string(),
            Some(("ADD ALPHA KEY", HitAction::FocusAlphaCodersKey)),
            Some(("BROWSE ALL", HitAction::SetFilter(FilterTab::All.code()))),
        )
    } else if need_konachan {
        (
            "ANIME FEED DISABLED",
            "ENABLE KONACHAN IN FILTERS TO BROWSE ANIME WALLPAPERS".to_string(),
            Some(("ENABLE ANIME", HitAction::ToggleKonachanEnabled)),
            Some(("BROWSE ALL", HitAction::SetFilter(FilterTab::All.code()))),
        )
    } else if need_wallhaven {
        (
            "WALLHAVEN DISABLED",
            "ENABLE WALLHAVEN TO BROWSE ONLINE WALLPAPERS".to_string(),
            Some(("ENABLE WALLHAVEN", HitAction::EnableWallhaven)),
            Some(("BROWSE ALL", HitAction::SetFilter(FilterTab::All.code()))),
        )
    } else {
        match fetch_status {
            SourceFetchStatus::RateLimited => (
                "RATE LIMITED (429)",
                "TOO MANY REQUESTS — WAIT A MOMENT, THEN RETRY".to_string(),
                Some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                state
                    .has_any_filter()
                    .then_some(("CLEAR FILTERS", HitAction::ResetFilters)),
            ),
            SourceFetchStatus::Offline => (
                "OFFLINE — CATALOG UNREACHABLE",
                "CHECK YOUR INTERNET CONNECTION AND TRY AGAIN".to_string(),
                Some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                state
                    .has_any_filter()
                    .then_some(("CLEAR FILTERS", HitAction::ResetFilters)),
            ),
            SourceFetchStatus::AuthError => {
                let key_act = if state.filter == FilterTab::AlphaCoders {
                    HitAction::FocusAlphaCodersKey
                } else {
                    HitAction::FocusWallhavenKey
                };
                (
                    "API KEY REJECTED",
                    "CHECK OR REPLACE YOUR PERSONAL API KEY IN FILTERS".to_string(),
                    Some(("UPDATE KEY", key_act)),
                    Some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                )
            }
            SourceFetchStatus::Error(msg) => (
                "COULD NOT LOAD WALLPAPERS",
                if msg.trim().is_empty() {
                    "THE SOURCE RETURNED AN ERROR — PLEASE RETRY".to_string()
                } else {
                    msg.to_ascii_uppercase()
                },
                Some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                state
                    .has_any_filter()
                    .then_some(("CLEAR FILTERS", HitAction::ResetFilters)),
            ),
            SourceFetchStatus::Idle => {
                let r = if !state.query.trim().is_empty() {
                    format!("NO WALLPAPERS MATCH \"{}\"", state.query.trim().to_uppercase())
                } else if state.active_popover_filter_count() > 0 {
                    "NO WALLPAPERS MATCH THE ACTIVE FILTERS".to_string()
                } else if state.filter == FilterTab::Space {
                    "NO WEBB / ESO IMAGERY LOADED YET".to_string()
                } else if state.filter == FilterTab::Curated {
                    "NO GALLERY WALLPAPERS IN THIS VIEW YET".to_string()
                } else if is_network_tab {
                    "NO WALLPAPERS LOADED FOR THIS SOURCE YET".to_string()
                } else {
                    "NO WALLPAPERS IN THIS VIEW YET".to_string()
                };
                let search_only = state.filter == FilterTab::All
                    && !state.query.trim().is_empty()
                    && !state.has_active_popover_filters()
                    && state.wallhaven_topic == crate::state::WallhavenTopic::All;
                if state.has_any_filter() {
                    let (reset_lbl, reset_act) = if search_only {
                        ("CLEAR SEARCH", HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL))
                    } else {
                        ("CLEAR FILTERS", HitAction::ResetFilters)
                    };
                    (
                        "NO MATCHING WALLPAPERS",
                        r,
                        Some((reset_lbl, reset_act)),
                        is_network_tab.then_some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                    )
                } else if is_network_tab {
                    (
                        "NO WALLPAPERS LOADED",
                        r,
                        Some(("RETRY", HitAction::SetFilter(LIB_RETRY_SENTINEL))),
                        None,
                    )
                } else {
                    (
                        "NO MATCHING WALLPAPERS",
                        r,
                        None,
                        Some(("CLEAR FILTERS", HitAction::ResetFilters)),
                    )
                }
            }
        }
    };

    b.raw_text(title, cx + 32.0, cy + 16.0, cw - 48.0, 16.0, BP_FONT_SANS_BOLD, 12.2, pal.ink, 0.40, 0);
    let reason = truncate_with_ellipsis(&reason_raw, cw - 36.0, BP_FONT_MONO_REG, 9.0, 0.22);
    b.raw_text(&reason, cx + 18.0, cy + 44.0, cw - 36.0, 14.0, BP_FONT_MONO_REG, 9.0, pal.muted, 0.22, 0);
    b.raw_line(cx + 18.0, cy + 68.0, cx + cw - 18.0, cy + 68.0, pal.hairline, lw, false, 0.0);

    let btn_y = cy + 84.0;
    let btn_h = 28.0;
    let draw_primary_btn = |b: &mut UiBuilder, bx: f32, bw: f32, lbl: &str, act: HitAction| {
        let hovered = state.hovered_hit == Some(act);
        b.raw_rect(
            bx,
            btn_y,
            bw,
            btn_h,
            pal.accent,
            if hovered { pal.ink } else { BpUiColor::clear() },
            if hovered { 1.5 } else { 0.0 },
        );
        b.raw_text(lbl, bx, btn_y, bw, btn_h, BP_FONT_SANS_BOLD, 9.2, pal.accent_ink, 0.3, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(act, bx, btn_y, bw, btn_h);
    };
    let draw_secondary_btn = |b: &mut UiBuilder, rx: f32, rw: f32, lbl: &str, act: HitAction, base_a: f32| {
        let hovered = state.hovered_hit == Some(act);
        b.raw_rect(
            rx,
            btn_y,
            rw,
            btn_h,
            pal.ink.with_alpha(if hovered { (base_a + 0.08).min(0.20) } else { base_a }),
            if hovered { pal.accent } else { pal.hairline },
            1.0,
        );
        b.raw_text(lbl, rx, btn_y, rw, btn_h, BP_FONT_MONO_SEMI, 9.0, pal.ink, 0.25, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(act, rx, btn_y, rw, btn_h);
    };
    match (primary_cta, secondary_cta) {
        (Some((p_lbl, p_act)), Some((s_lbl, s_act))) => {
            let bw = 176.0f32.min((cw - 48.0) * 0.54);
            let bx = cx + 18.0;
            draw_primary_btn(b, bx, bw, p_lbl, p_act);

            let rx = bx + bw + 10.0;
            let rw = (cx + cw - 18.0 - rx).max(88.0);
            draw_secondary_btn(b, rx, rw, s_lbl, s_act, 0.06);
        }
        (Some((p_lbl, p_act)), None) => {
            let bw = 168.0;
            let bx = cx + (cw - bw) * 0.5;
            draw_primary_btn(b, bx, bw, p_lbl, p_act);
        }
        (None, Some((s_lbl, s_act))) => {
            let rw = 156.0;
            let rx = cx + (cw - rw) * 0.5;
            draw_secondary_btn(b, rx, rw, s_lbl, s_act, 0.08);
        }
        (None, None) => {
            b.raw_text("PLEASE WAIT...", cx + 18.0, btn_y, cw - 36.0, btn_h, BP_FONT_MONO_REG, 8.8, pal.muted, 0.3, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        }
    }
}

fn draw_displays_backdrop(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    draw_studio_canvas(state, b, pal, vw, vh);
}

fn draw_displays_overlays(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    let lw_px = snap_hairline_pt(1.0, b.scale);

    let mut veil = elem_floating(UiBuilder::hash("disp_veil", 0), 0.0, 0.0, vw, vh, false, 3, true);
    veil.style.kind = BP_UI_CMD_IMAGE;
    veil.style.flags = BP_UI_FLAG_IMAGE_BLUR;
    veil.style.opacity = 1.0;
    b.open(&veil);
    b.close();

    let mut tint = elem_floating(UiBuilder::hash("disp_tint", 0), 0.0, 0.0, vw, vh, false, 4, true);
    tint.style.kind = BP_UI_CMD_RECT;
    tint.style.bg = pal.ground.with_alpha(if pal.is_dark { 0.42 } else { 0.56 });
    b.open(&tint);
    b.close();

    b.cur_z = 5;
    let gx_step = (vw / 10.0).max(110.0);
    let gy_step = (vh / 6.0).max(110.0);
    let grid_c = pal.hairline.with_alpha(0.32);
    let mut gx = gx_step;
    while gx < vw {
        b.raw_line(gx, 0.0, gx, vh, grid_c, lw_px, false, 0.0);
        gx += gx_step;
    }
    let mut gy = gy_step;
    while gy < vh {
        b.raw_line(0.0, gy, vw, gy, grid_c, lw_px, false, 0.0);
        gy += gy_step;
    }
    let mut cx = gx_step;
    while cx < vw {
        let mut cy = gy_step;
        while cy < vh {
            b.raw_line(cx - 4.0, cy, cx + 4.0, cy, pal.muted.with_alpha(0.45), lw_px, false, 0.0);
            b.raw_line(cx, cy - 4.0, cx, cy + 4.0, pal.muted.with_alpha(0.45), lw_px, false, 0.0);
            cy += gy_step;
        }
        cx += gx_step;
    }

    let gap = 24.0;
    let slab_w = 436.0f32.min(((vw - 48.0 - gap) * 0.5).max(260.0));
    let mut slab_h = 456.0f32.min((vh - CMD_BLADE_TOP - CMD_BLADE_H - 36.0).max(300.0));
    let mut sy = (CMD_BLADE_TOP + CMD_BLADE_H + ((vh - CMD_BLADE_TOP - CMD_BLADE_H - slab_h) * 0.45).max(16.0))
        .max(CMD_BLADE_TOP + CMD_BLADE_H + 12.0);
    if state.status_is_visible() {
        // Keep both slabs strictly above the bottom Displays toast at every viewport height.
        let toast_y = if vh < 520.0 { vh - 26.0 - 4.0 } else { vh - 26.0 - 22.0 };
        let max_bottom = toast_y - 6.0;
        let min_top = CMD_BLADE_TOP + CMD_BLADE_H + 8.0;
        if sy + slab_h > max_bottom {
            let avail = (max_bottom - min_top).max(200.0);
            slab_h = slab_h.min(avail);
            sy = (max_bottom - slab_h).max(min_top);
        }
    }
    let compact_disp = slab_h < 390.0;
    let total_w = slab_w * 2.0 + gap;
    let sx = ((vw - total_w) * 0.5).max(12.0);

    // Left slab: DISPLAYS / TOPOLOGY
    let mut ls = elem_floating(UiBuilder::hash("disp_left", 0), sx, sy, slab_w, slab_h, false, 12, false);
    ls.style.kind = BP_UI_CMD_GLASS;
    ls.style.flags = BP_UI_FLAG_TICKS_EXT;
    ls.style.bg = pal.glass_fill;
    ls.style.border_or_bg2 = pal.hairline;
    ls.style.border_w = lw_px;
    ls.style.grain_alpha = pal.grain_alpha;
    ls.style.rim_alpha = pal.rim_alpha;
    ls.style.shadow_alpha = pal.shadow_alpha;
    ls.style.tick_arm = 5.5;
    b.open(&ls);
    b.close();

    b.cur_z = 13;
    b.blocker(sx, sy, slab_w, slab_h);

    let lx = sx + 22.0;
    let lw = slab_w - 44.0;
    let hdr_y = sy + if compact_disp { 10.0 } else { 15.0 };
    b.raw_text("DISPLAYS / TOPOLOGY", lx, hdr_y, lw, 16.0, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.4, 0);

    let wf_y = sy + if compact_disp { 28.0 } else { 38.0 };
    let wf_h = if compact_disp { 74.0 } else { 132.0 };
    draw_monitor_wireframe(state, b, pal, lx, wf_y, lw, wf_h);

    let footer_h = if compact_disp { 24.0 } else { 34.0 };
    let footer_y = sy + slab_h - footer_h;
    let login_h = if compact_disp { 20.0 } else { 24.0 };
    let login_pad = if compact_disp { 4.0 } else { 7.0 };
    let login_div_y = footer_y - login_h - login_pad * 2.0;
    let login_y = login_div_y + login_pad;

    let mut ry = wf_y + wf_h + if compact_disp { 4.0 } else { 8.0 };
    b.raw_line(lx, ry, lx + lw, ry, pal.hairline, lw_px, false, 0.0);
    ry += if compact_disp { 5.0 } else { 10.0 };
    let rows_avail = (login_div_y - ry - if compact_disp { 3.0 } else { 6.0 }).max(100.0);
    let row_step = (rows_avail / 5.0).clamp(20.0, 32.0);
    let row_h = (row_step - if compact_disp { 3.0 } else { 6.0 }).clamp(17.0, 24.0);

    let mut target_opts: Vec<(String, bool, HitAction)> = Vec::new();
    if state.monitors.len() == 1 {
        let m = &state.monitors[0];
        let active = state.target_display == m.id || state.target_display == "all";
        target_opts.push((format!("D1 · {}", m.label), active, HitAction::SelectMonitor(0)));
    } else if !state.monitors.is_empty() {
        let active_idx = state.monitors.iter().position(|m| m.id == state.target_display);
        let max_named = if state.monitors.len() > 6 && active_idx.is_some_and(|i| i >= 5) {
            5
        } else {
            state.monitors.len().min(6)
        };
        for (i, m) in state.monitors.iter().enumerate().take(max_named) {
            target_opts.push((format!("D{}", i + 1), state.target_display == m.id, HitAction::SelectMonitor(i)));
        }
        if let Some(ai) = active_idx {
            if ai >= max_named {
                target_opts.push((format!("D{}", ai + 1), true, HitAction::SelectMonitor(ai)));
            }
        }
        target_opts.push(("ALL".to_string(), state.target_display == "all", HitAction::TargetAll));
    } else {
        target_opts.push(("ALL".to_string(), true, HitAction::TargetAll));
    }
    let target_refs: Vec<(&str, bool, HitAction)> = target_opts.iter().map(|(l, on, a)| (l.as_str(), *on, *a)).collect();
    draw_seg_row(b, pal, lw_px, state.hovered_hit, lx, ry, lw, row_h, "TARGET:", &target_refs);
    ry += row_step;
    draw_seg_row(b, pal, lw_px, state.hovered_hit, lx, ry, lw, row_h, "FIT:", &[
        ("FILL", state.fit_mode == FitMode::Fill, HitAction::SetFit(0)),
        ("FIT", state.fit_mode == FitMode::Fit, HitAction::SetFit(1)),
        ("STRETCH", state.fit_mode == FitMode::Stretch, HitAction::SetFit(2)),
    ]);
    ry += row_step;
    draw_seg_row(b, pal, lw_px, state.hovered_hit, lx, ry, lw, row_h, "RENDER SCALE:", &[
        ("0.50", state.render_scale <= 0.62, HitAction::SetRenderScale(0)),
        ("0.75", state.render_scale > 0.62 && state.render_scale <= 0.87, HitAction::SetRenderScale(1)),
        ("1.00", state.render_scale > 0.87, HitAction::SetRenderScale(2)),
    ]);
    ry += row_step;
    let custom_fps_label = if state.fps_limit != 30 && state.fps_limit != 60 {
        Some(format!("{}", state.fps_limit))
    } else {
        None
    };
    if let Some(ref cf) = custom_fps_label {
        draw_seg_row(b, pal, lw_px, state.hovered_hit, lx, ry, lw, row_h, "FPS:", &[
            ("30", false, HitAction::SetFps(30)),
            ("60", false, HitAction::SetFps(60)),
            (cf.as_str(), true, HitAction::SetFps(state.fps_limit)),
        ]);
    } else {
        draw_seg_row(b, pal, lw_px, state.hovered_hit, lx, ry, lw, row_h, "FPS:", &[
            ("30", state.fps_limit <= 30, HitAction::SetFps(30)),
            ("60", state.fps_limit > 30, HitAction::SetFps(60)),
        ]);
    }
    ry += row_step;

    let ctrl_border = pal.control_border;
    let half_w = (lw - 8.0) * 0.5;
    for &(lbl, on, act, ox) in &[
        ("PAUSE FULLSCREEN", state.pause_fullscreen, HitAction::TogglePauseFs, lx),
        ("PAUSE BATTERY", state.pause_battery, HitAction::TogglePauseBat, lx + half_w + 8.0),
    ] {
        let hovered = state.hovered_hit == Some(act);
        let fill = if on {
            pal.accent.with_alpha(if pal.is_dark { 0.24 } else { 0.14 })
        } else if hovered {
            pal.ink.with_alpha(0.08)
        } else {
            BpUiColor::clear()
        };
        let border = if on { pal.accent } else if hovered { pal.ink.with_alpha(0.65) } else { ctrl_border };
        let b_px = if on { 1.5 } else { lw_px };
        b.raw_rect(ox, ry, half_w, row_h, fill, border, b_px);

        let box_sz = 6.0;
        let box_x = snap_pt(ox + 8.0, b.scale);
        let box_y = snap_pt(ry + (row_h - box_sz) * 0.5, b.scale);
        if on {
            b.raw_rect(box_x, box_y, box_sz, box_sz, pal.accent, BpUiColor::clear(), 0.0);
        } else {
            b.raw_rect(box_x, box_y, box_sz, box_sz, BpUiColor::clear(), ctrl_border, lw_px);
        }
        let tag_w = 24.0;
        let lbl_x = ox + 20.0;
        let lbl_w = (half_w - 20.0 - tag_w - 6.0).max(40.0);
        let lbl_font = if on { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG };
        let cap = truncate_with_ellipsis(lbl, lbl_w, lbl_font, 8.2, 0.2);
        b.raw_text(
            &cap,
            lbl_x,
            ry,
            lbl_w,
            row_h,
            lbl_font,
            8.2,
            if on || hovered { pal.ink } else { pal.muted },
            0.2,
            BP_UI_FLAG_TEXT_VCENTER,
        );
        b.raw_text(
            if on { "ON" } else { "OFF" },
            ox + half_w - tag_w - 6.0,
            ry,
            tag_w,
            row_h,
            if on { BP_FONT_MONO_SEMI } else { BP_FONT_MONO_REG },
            8.2,
            if on { pal.accent_text } else if hovered { pal.ink } else { pal.muted },
            0.25,
            BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(act, ox, ry, half_w, row_h);
    }

    // LAUNCH AT LOGIN row backed by `bp_core::autostart`
    b.raw_line(lx, login_div_y, lx + lw, login_div_y, pal.hairline, lw_px, false, 0.0);
    let login_lbl_w = (lw - 104.0).max(60.0);
    let login_lbl = truncate_with_ellipsis("LAUNCH AT LOGIN:", login_lbl_w, BP_FONT_MONO_REG, 9.0, 0.25);
    b.raw_text(&login_lbl, lx, login_y, login_lbl_w, login_h, BP_FONT_MONO_REG, 9.0, pal.muted, 0.25, BP_UI_FLAG_TEXT_VCENTER);
    if state.autostart_supported {
        draw_on_off_toggle(
            b,
            pal,
            lw_px,
            state.hovered_hit,
            lx + lw - 92.0,
            login_y,
            92.0,
            login_h,
            state.autostart_enabled,
            HitAction::SetRenderScale(AUTOSTART_ENABLE_SENTINEL),
            HitAction::SetRenderScale(AUTOSTART_DISABLE_SENTINEL),
        );
    } else {
        b.raw_text("UNAVAILABLE", lx + lw - 92.0, login_y, 92.0, login_h, BP_FONT_MONO_REG, 8.5, pal.muted, 0.25, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
    }

    let tele_raw = format_displays_footer_telemetry(state);
    let tele = truncate_with_ellipsis(&tele_raw, lw, BP_FONT_MONO_REG, 8.8, 0.25);
    b.raw_line(lx, footer_y, lx + lw, footer_y, pal.hairline, lw_px, false, 0.0);
    b.raw_text(&tele, lx, footer_y, lw, footer_h, BP_FONT_MONO_REG, 8.8, pal.muted, 0.25, BP_UI_FLAG_TEXT_VCENTER);

    // Right slab: APPEARANCE / THEMES
    let rx = sx + slab_w + gap;
    let mut rs = elem_floating(UiBuilder::hash("disp_right", 0), rx, sy, slab_w, slab_h, false, 12, false);
    rs.style.kind = BP_UI_CMD_GLASS;
    rs.style.flags = BP_UI_FLAG_TICKS_EXT;
    rs.style.bg = pal.glass_fill;
    rs.style.border_or_bg2 = pal.hairline;
    rs.style.border_w = lw_px;
    rs.style.grain_alpha = pal.grain_alpha;
    rs.style.rim_alpha = pal.rim_alpha;
    rs.style.shadow_alpha = pal.shadow_alpha;
    rs.style.tick_arm = 5.5;
    b.open(&rs);
    b.close();
    b.blocker(rx, sy, slab_w, slab_h);

    let tx = rx + 22.0;
    let tw = slab_w - 44.0;
    b.raw_text("APPEARANCE / THEMES", tx, hdr_y, tw - 96.0, 16.0, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.4, 0);
    if state.auto_adapt {
        let mode_tag = if pal.is_dark { "AUTO · DARK" } else { "AUTO · LIGHT" };
        b.raw_text(mode_tag, tx + tw - 96.0, hdr_y + 1.0, 96.0, 14.0, BP_FONT_MONO_SEMI, 8.5, pal.accent_text, 0.25, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
    }

    let ay_h = if compact_disp { 22.0 } else { 24.0 };
    let ay_pad = if compact_disp { 6.0 } else { 10.0 };
    let ay_div_y = sy + slab_h - ay_h - ay_pad * 2.0;
    let ay = ay_div_y + ay_pad;
    let th_top = sy + if compact_disp { 32.0 } else { 44.0 };
    let th_avail = (ay_div_y - if compact_disp { 8.0 } else { 12.0 } - th_top).max(140.0);
    let th_gap = if compact_disp { 6.0 } else { 9.0 };
    let th_h = ((th_avail - th_gap * (ALL_THEMES.len() as f32 - 1.0)) / ALL_THEMES.len() as f32).clamp(24.0, 56.0);
    let th_step = th_h + th_gap;
    let mut ty = th_top;
    for (ti, &tid) in ALL_THEMES.iter().enumerate() {
        let tp = theme_palette(tid);
        // Highlight selected user theme (`A03-12`) instead of effective auto-adapt polarity.
        let active = tid == state.theme_id;
        let hovered = state.is_hit_hovered_at(HitAction::ThemeSwatch(ti), tx, ty, tw, th_h);
        let row_fill = if active {
            pal.accent.with_alpha(if pal.is_dark { 0.16 } else { 0.10 })
        } else if hovered {
            pal.ink.with_alpha(0.07)
        } else {
            pal.ground.with_alpha(0.18)
        };
        let row_border = if active {
            pal.accent
        } else if hovered {
            pal.ink.with_alpha(0.65)
        } else {
            ctrl_border
        };
        b.raw_rect(
            tx,
            ty,
            tw,
            th_h,
            row_fill,
            row_border,
            if active { 1.5 } else { lw_px },
        );
        let sw_h = (th_h - 14.0).clamp(14.0, 22.0);
        let sw_y = ty + (th_h - sw_h) * 0.5;
        b.raw_rect(tx + 12.0, sw_y, 20.0, sw_h, tp.swatch_0, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 32.0, sw_y, 20.0, sw_h, tp.swatch_1, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 52.0, sw_y, 20.0, sw_h, tp.swatch_2, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 12.0, sw_y, 60.0, sw_h, BpUiColor::clear(), ctrl_border, lw_px);

        b.raw_text(tp.index_tag, tx + 84.0, ty, 22.0, th_h, BP_FONT_MONO_REG, 10.0, if active || hovered { pal.ink } else { pal.muted }, 0.25, BP_UI_FLAG_TEXT_VCENTER);
        let name_max = (tw - 110.0 - if active { 64.0 } else { 12.0 }).max(48.0);
        let name_font = if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG };
        let fitted_name = truncate_with_ellipsis(tp.display_name, name_max, name_font, 10.0, 0.25);
        b.raw_text(&fitted_name, tx + 110.0, ty, name_max, th_h, name_font, 10.0, pal.ink, 0.25, BP_UI_FLAG_TEXT_VCENTER);
        if active {
            b.raw_text("ACTIVE", tx + tw - 60.0, ty, 48.0, th_h, BP_FONT_SANS_BOLD, 9.0, pal.accent_text, 0.35, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
        }
        b.hit(HitAction::ThemeSwatch(ti), tx, ty, tw, th_h);
        ty += th_step;
    }

    b.raw_line(tx, ay_div_y, tx + tw, ay_div_y, pal.hairline, lw_px, false, 0.0);
    let aa_lbl_w = (tw - 104.0).max(60.0);
    let aa_lbl = truncate_with_ellipsis("AUTO ADAPT TO WALLPAPER:", aa_lbl_w, BP_FONT_MONO_REG, 9.0, 0.25);
    b.raw_text(&aa_lbl, tx, ay, aa_lbl_w, ay_h, BP_FONT_MONO_REG, 9.0, pal.muted, 0.25, BP_UI_FLAG_TEXT_VCENTER);
    draw_on_off_toggle(
        b,
        pal,
        lw_px,
        state.hovered_hit,
        tx + tw - 92.0,
        ay,
        92.0,
        ay_h,
        state.auto_adapt,
        HitAction::SetAutoAdapt(true),
        HitAction::SetAutoAdapt(false),
    );
}

fn format_displays_footer_telemetry(state: &GuiState) -> String {
    if !state.daemon_running {
        return "ENGINE OFFLINE · CLICK APPLY TO START".to_string();
    }
    let status = if state.daemon_auto_paused {
        "ENGINE AUTO-PAUSED"
    } else if state.daemon_paused {
        "ENGINE PAUSED"
    } else {
        "ENGINE ACTIVE"
    };
    let has_rss = state.daemon_rss_mb.is_finite() && state.daemon_rss_mb > 0.05;
    let has_gpu = state.daemon_gpu_ms.is_finite() && state.daemon_gpu_ms > 0.01;
    match (has_rss, has_gpu) {
        (true, true) => format!("{status} · {:.1} MiB · GPU {:.1} ms", state.daemon_rss_mb, state.daemon_gpu_ms),
        (true, false) => format!("{status} · {:.1} MiB", state.daemon_rss_mb),
        (false, true) => format!("{status} · GPU {:.1} ms", state.daemon_gpu_ms),
        (false, false) => {
            if state.daemon_auto_paused || state.daemon_paused {
                status.to_string()
            } else {
                format!("{status} · READY")
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_on_off_toggle(
    b: &mut UiBuilder,
    pal: &ThemePalette,
    lw: f32,
    hovered_hit: Option<HitAction>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    is_on: bool,
    act_on: HitAction,
    act_off: HitAction,
) {
    let sx = snap_pt(x, b.scale);
    let sy = snap_pt(y, b.scale);
    let sw = snap_pt(w, b.scale);
    let sh = snap_pt(h, b.scale);
    let half = snap_pt(sw * 0.5, b.scale);
    let right_w = (sw - half).max(1.0);
    let hover_on = hovered_hit == Some(act_on);
    let hover_off = hovered_hit == Some(act_off);

    if is_on {
        b.raw_rect(sx, sy, half, sh, pal.accent, BpUiColor::clear(), 0.0);
        if hover_off {
            b.raw_rect(sx + half, sy, right_w, sh, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
    } else {
        if hover_on {
            b.raw_rect(sx, sy, half, sh, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
        // High-contrast inverted neutral active block so OFF is unmistakably selected on all 5 themes.
        b.raw_rect(sx + half, sy, right_w, sh, pal.ink, BpUiColor::clear(), 0.0);
    }

    b.raw_text(
        "ON",
        sx,
        sy,
        half,
        sh,
        if is_on { BP_FONT_SANS_BOLD } else { BP_FONT_MONO_REG },
        9.2,
        if is_on { pal.accent_ink } else if hover_on { pal.ink } else { pal.muted },
        0.25,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.raw_text(
        "OFF",
        sx + half,
        sy,
        right_w,
        sh,
        if !is_on { BP_FONT_SANS_BOLD } else { BP_FONT_MONO_REG },
        9.2,
        if !is_on { pal.ground } else if hover_off { pal.ink } else { pal.muted },
        0.25,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
    b.raw_rect(sx, sy, sw, sh, BpUiColor::clear(), pal.control_border, lw);
    b.hit(act_on, sx, sy, half, sh);
    b.hit(act_off, sx + half, sy, right_w, sh);
}

/// Pure i64-safe proportional multi-monitor layout projection (zero rank distortion, zero overflow,
/// zero NaN, guaranteed minimum clickable dimensions).
pub fn project_monitor_rects(
    monitors: &[crate::state::MonitorSpec],
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Vec<(usize, f32, f32, f32, f32)> {
    if monitors.is_empty() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let mut order: Vec<(usize, &crate::state::MonitorSpec)> = monitors.iter().enumerate().collect();
    order.sort_by_key(|&(_, m)| (m.x, m.y));

    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for &(_, m) in &order {
        let mx0 = m.x as i64;
        let my0 = m.y as i64;
        let mw = (m.width.max(1)) as i64;
        let mh = (m.height.max(1)) as i64;
        let mx1 = mx0.saturating_add(mw);
        let my1 = my0.saturating_add(mh);
        min_x = min_x.min(mx0);
        min_y = min_y.min(my0);
        max_x = max_x.max(mx1);
        max_y = max_y.max(my1);
    }

    let span_w = (max_x.saturating_sub(min_x).max(1)) as f64;
    let span_h = (max_y.saturating_sub(min_y).max(1)) as f64;
    let avail_w = (w as f64 - 4.0).max(1.0);
    let avail_h = (h as f64 - 4.0).max(1.0);
    let fit = (avail_w / span_w).min(avail_h / span_h);
    let fit = if fit.is_finite() && fit > 0.0 { fit } else { 1.0 };
    let ox = x as f64 + (w as f64 - span_w * fit) * 0.5;
    let oy = y as f64 + (h as f64 - span_h * fit) * 0.5;
    let inset = if order.len() > 1 { 2.0 } else { 0.0 };
    let min_box = 14.0f32.min(w).min(h).max(4.0);

    let mut out = Vec::with_capacity(order.len());
    for (mi, m) in order {
        let mw_raw = ((m.width.max(1) as f64) * fit) as f32;
        let mh_raw = ((m.height.max(1) as f64) * fit) as f32;
        let mx_raw = (ox + ((m.x as i64).saturating_sub(min_x) as f64) * fit) as f32;
        let my_raw = (oy + ((m.y as i64).saturating_sub(min_y) as f64) * fit) as f32;

        let ix = if mw_raw > min_box + inset * 2.0 { inset } else { 0.0 };
        let iy = if mh_raw > min_box + inset * 2.0 { inset } else { 0.0 };
        let mut mw = (mw_raw - ix * 2.0).round().max(min_box).min(w);
        let mut mh = (mh_raw - iy * 2.0).round().max(min_box).min(h);
        let mut mx = (mx_raw + ix).round();
        let mut my = (my_raw + iy).round();
        if !mx.is_finite() { mx = x; }
        if !my.is_finite() { my = y; }
        if !mw.is_finite() { mw = min_box; }
        if !mh.is_finite() { mh = min_box; }
        mx = mx.clamp(x, (x + w - mw).max(x));
        my = my.clamp(y, (y + h - mh).max(y));
        out.push((mi, mx, my, mw, mh));
    }
    out
}

fn draw_monitor_wireframe(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, x: f32, y: f32, w: f32, h: f32) {
    if state.monitors.is_empty() {
        b.raw_text("NO DISPLAYS DETECTED", x, y + h * 0.40, w, 16.0, BP_FONT_MONO_REG, 9.5, pal.muted, 0.3, BP_UI_FLAG_TEXT_CENTER);
        return;
    }
    let summary_h = 16.0;
    let draw_h = (h - summary_h - 4.0).max(24.0);
    let rects = project_monitor_rects(&state.monitors, x, y, w, draw_h);
    let lw = snap_hairline_pt(1.0, b.scale);

    let mut hovered_mi: Option<usize> = None;
    for &(mi, mx, my, mw, mh) in &rects {
        let Some(m) = state.monitors.get(mi) else { continue; };
        let active = state.target_display == "all" || state.target_display == m.id;
        let hovered = state.hovered_hit == Some(HitAction::SelectMonitor(mi));
        if hovered {
            hovered_mi = Some(mi);
        }
        let stroke = if active {
            pal.accent
        } else if hovered {
            pal.ink.with_alpha(0.75)
        } else {
            pal.control_border
        };
        let fill = if pal.is_dark {
            pal.ink.with_alpha(if active { 0.14 } else if hovered { 0.10 } else { 0.05 })
        } else {
            pal.ground.with_alpha(if active { 0.56 } else if hovered { 0.42 } else { 0.24 })
        };

        b.raw_rect(mx, my, mw, mh, fill, stroke, if active { 1.5 } else { lw });
        if mw > 12.0 && mh > 12.0 {
            b.raw_rect(mx + 4.0, my + 4.0, (mw - 8.0).max(0.0), (mh - 8.0).max(0.0), BpUiColor::clear(), stroke.with_alpha(0.45), lw);
        }
        if active && state.hero_image_id > 0 && mw > 14.0 && mh > 14.0 {
            b.raw_image(mx + 5.0, my + 5.0, (mw - 10.0).max(0.0), (mh - 10.0).max(0.0), state.hero_image_id, 0.88, true, false);
        }

        // Compact inside-monitor badge so multi-monitor grids/stacks never have colliding captions.
        if mw >= 22.0 && mh >= 16.0 {
            let tag = if mw >= 72.0 && m.is_primary {
                format!("D{} · MAIN", mi + 1)
            } else {
                format!("D{}", mi + 1)
            };
            let badge_w = (crate::text_fit::estimate_text_width(&tag, BP_FONT_MONO_SEMI, 8.0, 0.2) + 10.0)
                .min((mw - 6.0).max(18.0));
            let badge_h = 14.0f32.min((mh - 4.0).max(12.0));
            let bx = snap_pt(mx + (mw - badge_w) * 0.5, b.scale);
            let by = snap_pt(my + (mh - badge_h) * 0.5, b.scale);
            let badge_bg = if active {
                pal.accent
            } else {
                pal.glass_fill.with_alpha(0.88)
            };
            let badge_fg = if active { pal.accent_ink } else { pal.ink };
            b.raw_rect(bx, by, badge_w, badge_h, badge_bg, if active { BpUiColor::clear() } else { pal.control_border }, if active { 0.0 } else { lw });
            let fitted_tag = truncate_with_ellipsis(&tag, (badge_w - 4.0).max(10.0), BP_FONT_MONO_SEMI, 8.0, 0.2);
            b.raw_text(&fitted_tag, bx, by, badge_w, badge_h, BP_FONT_MONO_SEMI, 8.0, badge_fg, 0.2, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        }
        b.hit(HitAction::SelectMonitor(mi), mx, my, mw, mh);
    }

    // Single non-overlapping summary strip below the wireframe diagram.
    let summary_raw = if let Some((hi, m)) = hovered_mi.and_then(|hi| state.monitors.get(hi).map(|m| (hi, m))) {
        let active = state.target_display == "all" || state.target_display == m.id;
        format!(
            "D{} · {} · {}x{} · {}",
            hi + 1,
            m.label,
            m.width,
            m.height,
            if active { "ACTIVE" } else { "CLICK TO TARGET" }
        )
    } else if state.target_display == "all" {
        if state.monitors.len() == 1 {
            let m = &state.monitors[0];
            format!("D1 · {} · {}x{} · ACTIVE", m.label, m.width, m.height)
        } else {
            format!("ALL DISPLAYS · {} CONNECTED · ACTIVE", state.monitors.len())
        }
    } else if let Some((ai, m)) = state.monitors.iter().enumerate().find(|(_, m)| m.id == state.target_display) {
        format!("D{} · {} · {}x{} · ACTIVE", ai + 1, m.label, m.width, m.height)
    } else {
        format!("{} DISPLAYS CONNECTED", state.monitors.len())
    };
    let summary = truncate_with_ellipsis(&summary_raw, w, BP_FONT_MONO_REG, 8.4, 0.2);
    b.raw_text(
        &summary,
        x,
        y + draw_h + 4.0,
        w,
        summary_h,
        BP_FONT_MONO_REG,
        8.4,
        pal.ink,
        0.2,
        BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_seg_row(
    b: &mut UiBuilder,
    pal: &ThemePalette,
    lw: f32,
    hovered_hit: Option<HitAction>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    opts: &[(&str, bool, HitAction)],
) {
    let frame_border = pal.control_border;
    b.raw_text(label, x, y, 114.0, h, BP_FONT_MONO_REG, 9.0, pal.muted, 0.25, BP_UI_FLAG_TEXT_VCENTER);
    let sx = snap_pt(x + 118.0, b.scale);
    let sy = snap_pt(y, b.scale);
    let sw = (snap_pt(x + w, b.scale) - sx).max(80.0);
    let sh = snap_pt(h, b.scale);
    let n = opts.len().max(1);
    for (i, &(lbl, active, act)) in opts.iter().enumerate() {
        let ox = snap_pt(sx + (i as f32 * sw) / n as f32, b.scale);
        let nx = if i + 1 == n {
            sx + sw
        } else {
            snap_pt(sx + ((i + 1) as f32 * sw) / n as f32, b.scale)
        };
        let ow = (nx - ox).max(1.0);
        let hovered = hovered_hit == Some(act);
        if active {
            b.raw_rect(ox, sy, ow, sh, pal.accent, BpUiColor::clear(), 0.0);
        } else if hovered {
            b.raw_rect(ox, sy, ow, sh, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
        }
        if i > 0 && !active && !opts[i - 1].1 {
            b.raw_line(ox, sy + 4.0, ox, sy + sh - 4.0, frame_border, lw, false, 0.0);
        }
        let fitted = truncate_with_ellipsis(lbl, (ow - 4.0).max(12.0), if active { BP_FONT_SANS_BOLD } else { BP_FONT_MONO_REG }, 8.8, 0.2);
        b.raw_text(
            &fitted,
            ox,
            sy,
            ow,
            sh,
            if active { BP_FONT_SANS_BOLD } else { BP_FONT_MONO_REG },
            8.8,
            if active { pal.accent_ink } else if hovered { pal.ink } else { pal.muted },
            0.2,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(act, ox, sy, ow, sh);
    }
    b.raw_rect(sx, sy, sw, sh, BpUiColor::clear(), frame_border, lw);
}

fn draw_top_command_blade(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32) {
    let (bx, by, bw) = cmd_blade_origin(vw);
    let lw = snap_hairline_pt(1.0, b.scale);
    b.cur_z = 21;
    b.raw_glass(bx, by, bw, CMD_BLADE_H, pal.glass_fill, pal.hairline, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
    b.raw_ticks(bx, by, bw, CMD_BLADE_H, pal.tick_ink, 5.5, lw, false);
    b.blocker(bx, by, bw, CMD_BLADE_H);

    // Brand block: 10x10 sharp accent square + RASTRA bold grotesk
    b.raw_rect(bx + 16.0, by + 15.0, 10.0, 10.0, pal.accent, BpUiColor::clear(), 0.0);
    b.raw_text("RASTRA", bx + 34.0, by, 88.0, CMD_BLADE_H, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.55, BP_UI_FLAG_TEXT_VCENTER);

    // Nav tabs: LIBRARY | STUDIO | DISPLAYS + sliding 2px underline spring
    let nav_x = bx + 136.0;
    let tabs = [
        ("LIBRARY", 0.0, 58.0, state.view == GuiView::Library, HitAction::TabLibrary),
        ("STUDIO", 72.0, 54.0, state.view == GuiView::Studio, HitAction::TabStudio),
        ("DISPLAYS", 140.0, 66.0, state.view == GuiView::Displays, HitAction::TabDisplays),
    ];
    for (ti, &(lbl, ox, tw, active, act)) in tabs.iter().enumerate() {
        let hovered = state.hovered_hit == Some(act);
        if hovered && !active {
            b.raw_rect(nav_x + ox, by + 1.0, tw, CMD_BLADE_H - 2.0, pal.ink.with_alpha(0.06), BpUiColor::clear(), 0.0);
        }
        let ink = if active || hovered { pal.ink } else { pal.muted };
        b.raw_text(lbl, nav_x + ox, by, tw, CMD_BLADE_H, if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED }, 10.5, ink, 0.4, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(act, nav_x + ox, by, tw, CMD_BLADE_H);
        if ti < 2 {
            let dvx = nav_x + ox + tw + 7.0;
            b.raw_line(dvx, by + 13.0, dvx, by + 27.0, pal.hairline, lw, false, 0.0);
        }
    }
    let ul_x = nav_x + state.motion.tab_underline_x.value;
    let ul_w = state.motion.tab_underline_w.value;
    b.raw_rect(ul_x, by + CMD_BLADE_H - 2.0, ul_w, 2.0, pal.accent, BpUiColor::clear(), 0.0);

    // Right cluster: telemetry + [ || ] + [ APPLY ] + 5 crisp 11x11 theme swatches
    let sw_start = bx + bw - 16.0 - (5.0 * 11.0 + 4.0 * 5.0);
    let mut hovered_swatch: Option<(f32, ThemePalette)> = None;
    for (si, &tid) in ALL_THEMES.iter().enumerate() {
        let tp = theme_palette(tid);
        let sx = sw_start + si as f32 * 16.0;
        let sy = by + 14.5;
        // Highlight user-selected theme (`A03-12`).
        let active = tid == state.theme_id;
        let hovered = state.is_hit_hovered_at(HitAction::ThemeSwatch(si), sx - 2.0, sy - 6.0, 15.0, 24.0);
        let sw_col = if tid.is_dark() { tp.ground } else { tp.swatch_1 };
        if active {
            b.raw_rect(sx - 2.0, sy - 2.0, 15.0, 15.0, BpUiColor::clear(), pal.ink, 1.0);
        } else if hovered {
            b.raw_rect(sx - 2.0, sy - 2.0, 15.0, 15.0, BpUiColor::clear(), pal.ink.with_alpha(0.55), 1.0);
        }
        b.raw_rect(sx, sy, 11.0, 11.0, sw_col, pal.control_border, 1.0);
        b.hit(HitAction::ThemeSwatch(si), sx - 2.0, sy - 6.0, 15.0, 24.0);
        if hovered {
            hovered_swatch = Some((sx + 5.5, tp));
        }
    }

    b.raw_line(sw_start - 12.0, by + 11.0, sw_start - 12.0, by + 29.0, pal.hairline, lw, false, 0.0);

    let apply_w = 60.0;
    let apply_x = sw_start - 22.0 - apply_w;
    let selected_id = state.effective_selected_id();
    let can_apply = selected_id.is_some();
    let is_applied = can_apply
        && !state.ipc_busy
        && !state.applied_dirty
        && state.applied_asset_id == selected_id;
    let apply_hovered = state.hovered_hit == Some(HitAction::Apply);
    if !can_apply {
        b.raw_rect(apply_x, by + 8.0, apply_w, 24.0, pal.ink.with_alpha(0.06), pal.hairline, lw);
        b.raw_text("APPLY", apply_x, by + 8.0, apply_w, 24.0, BP_FONT_SANS_BOLD, 9.5, pal.muted.with_alpha(0.55), 0.35, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
    } else if state.ipc_busy {
        let phase = if state.motion.ipc_phase.is_finite() {
            state.motion.ipc_phase.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let ping_pong = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let fill_alpha = if state.motion.reduced_motion {
            0.84
        } else {
            0.78 + 0.16 * ping_pong
        };
        let btn_y = by + 8.0;
        let btn_h = 24.0;
        b.raw_rect(
            apply_x,
            btn_y,
            apply_w,
            btn_h,
            pal.accent.with_alpha(fill_alpha),
            BpUiColor::clear(),
            0.0,
        );
        // Calm 2px ping-pong highlight bar strictly along the bottom edge of the 60px SAVING button.
        let bar_y = snap_pt(btn_y + btn_h - 2.0, b.scale);
        let bar_w = 20.0;
        let bar_pos = if state.motion.reduced_motion {
            0.5
        } else {
            ping_pong
        };
        let bar_x = snap_pt(apply_x + (apply_w - bar_w) * bar_pos, b.scale);
        b.raw_rect(
            apply_x,
            bar_y,
            apply_w,
            2.0,
            pal.accent_ink.with_alpha(0.18),
            BpUiColor::clear(),
            0.0,
        );
        b.raw_rect(
            bar_x,
            bar_y,
            bar_w,
            2.0,
            pal.accent_ink.with_alpha(0.76),
            BpUiColor::clear(),
            0.0,
        );
        b.raw_text(
            "SAVING",
            apply_x,
            btn_y,
            apply_w,
            btn_h,
            BP_FONT_SANS_BOLD,
            9.2,
            pal.accent_ink,
            0.3,
            BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER,
        );
        b.hit(HitAction::Apply, apply_x, by + 6.0, apply_w, 28.0);
    } else if is_applied {
        let fill_a = if apply_hovered {
            if pal.is_dark { 0.22 } else { 0.14 }
        } else if pal.is_dark {
            0.12
        } else {
            0.09
        };
        let fill = pal.accent.with_alpha(fill_a);
        b.raw_rect(apply_x, by + 8.0, apply_w, 24.0, fill, pal.accent, lw);
        b.raw_text("APPLIED", apply_x, by + 8.0, apply_w, 24.0, BP_FONT_SANS_BOLD, 9.0, pal.accent_text, 0.3, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(HitAction::Apply, apply_x, by + 6.0, apply_w, 28.0);
    } else {
        let fill = if apply_hovered { pal.accent.with_alpha(0.90) } else { pal.accent };
        let border = if apply_hovered { pal.ink.with_alpha(0.45) } else { BpUiColor::clear() };
        b.raw_rect(apply_x, by + 8.0, apply_w, 24.0, fill, border, if apply_hovered { lw } else { 0.0 });
        b.raw_text("APPLY", apply_x, by + 8.0, apply_w, 24.0, BP_FONT_SANS_BOLD, 9.8, pal.accent_ink, 0.35, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        b.hit(HitAction::Apply, apply_x, by + 6.0, apply_w, 28.0);
    }

    let pause_x = apply_x - 32.0;
    let pause_hovered = state.hovered_hit == Some(HitAction::TogglePause);
    let effectively_paused = state.daemon_running && (state.daemon_paused || state.daemon_auto_paused);
    let (pause_fill, pause_border, pause_ink, pause_glyph) = if !state.daemon_running {
        (
            pal.ink.with_alpha(if pause_hovered { 0.08 } else { 0.03 }),
            pal.hairline.with_alpha(0.65),
            pal.muted.with_alpha(0.55),
            "||",
        )
    } else if effectively_paused {
        (
            pal.accent.with_alpha(if pause_hovered { 0.24 } else { 0.14 }),
            pal.accent,
            pal.ink,
            "▶",
        )
    } else {
        (
            pal.ink.with_alpha(if pause_hovered { 0.14 } else { 0.06 }),
            if pause_hovered { pal.ink.with_alpha(0.65) } else { pal.control_border },
            pal.ink,
            "||",
        )
    };
    b.raw_rect(pause_x, by + 8.0, 24.0, 24.0, pause_fill, pause_border, lw);
    b.raw_text(pause_glyph, pause_x, by + 8.0, 24.0, 24.0, BP_FONT_MONO_SEMI, 9.5, pause_ink, 0.0, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
    b.hit(HitAction::TogglePause, pause_x, by + 6.0, 24.0, 28.0);

    // Hide telemetry below `bw < 680` so it never collides with `DISPLAYS` tab (`A04-17`).
    if bw >= 680.0 {
        let disp_tag = if state.target_display == "all" {
            "ALL".to_string()
        } else if let Some(i) = state.monitors.iter().position(|m| m.id == state.target_display) {
            format!("D{}", i + 1)
        } else {
            "ALL".to_string()
        };
        let tele_txt = if !state.daemon_running {
            format!("{disp_tag} · OFFLINE")
        } else if state.daemon_paused {
            format!("{disp_tag} · PAUSED")
        } else if state.daemon_auto_paused {
            format!("{disp_tag} · AUTO-PAUSED")
        } else if let Some(shown_fps) = state.daemon_fps {
            format!("{disp_tag} · {shown_fps} FPS")
        } else {
            format!("{disp_tag} · ACTIVE")
        };
        let tele_col = if !state.daemon_running {
            pal.muted
        } else if effectively_paused {
            pal.accent_text
        } else {
            pal.muted
        };
        let tele_w = if bw >= 740.0 { 126.0 } else { 104.0 };
        let tele_fitted = truncate_with_ellipsis(&tele_txt, tele_w, BP_FONT_MONO_REG, 9.2, 0.2);
        b.raw_text(&tele_fitted, pause_x - tele_w - 10.0, by, tele_w, CMD_BLADE_H, BP_FONT_MONO_REG, 9.2, tele_col, 0.2, BP_UI_FLAG_TEXT_RIGHT | BP_UI_FLAG_TEXT_VCENTER);
    }

    // Crisp 0px floating theme tooltip when hovering a swatch in the Command Blade.
    // Suppress when it would collide with a visible top status toast (or duplicate the just-clicked theme toast).
    if let Some((center_x, tp)) = hovered_swatch {
        let tip = format!("{} {}", tp.index_tag, tp.display_name);
        let tip_w = (crate::text_fit::estimate_text_width(&tip, BP_FONT_MONO_SEMI, 8.2, 0.25) + 18.0).clamp(96.0, 180.0);
        let tip_h = 20.0;
        let tip_x = snap_pt((center_x - tip_w * 0.5).clamp(12.0, (vw - tip_w - 12.0).max(12.0)), b.scale);
        let tip_y = snap_pt(by + CMD_BLADE_H + 6.0, b.scale);
        let collides_toast = state.view != GuiView::Displays
            && status_toast_rect(state, vw, state.viewport_h.max(MIN_VIEWPORT_H)).is_some_and(
                |(tx, ty, tw, th, _)| {
                    let same_theme_toast = state
                        .status
                        .trim()
                        .to_ascii_uppercase()
                        .starts_with(&format!("THEME: {}", tp.display_name));
                    let rects_touch = tip_x < tx + tw + 8.0
                        && tx < tip_x + tip_w + 8.0
                        && tip_y < ty + th + 4.0
                        && ty < tip_y + tip_h + 4.0;
                    same_theme_toast || rects_touch
                },
            );
        if !collides_toast {
            b.cur_z = 24;
            b.raw_glass(tip_x, tip_y, tip_w, tip_h, pal.glass_fill.with_alpha(pal.glass_fill.a.max(0.84)), pal.hairline, lw, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
            b.raw_text(&tip, tip_x, tip_y, tip_w, tip_h, BP_FONT_MONO_SEMI, 8.2, pal.ink, 0.25, BP_UI_FLAG_TEXT_CENTER | BP_UI_FLAG_TEXT_VCENTER);
        }
    }
}

fn draw_drop_overlay(b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32, alpha: f32) {
    let lw = snap_hairline_pt(1.0, b.scale);
    b.blocker(0.0, 0.0, vw, vh);
    let inset = 10.0;
    let rw = vw - inset * 2.0;
    let rh = vh - inset * 2.0;
    b.raw_rect(0.0, 0.0, vw, vh, pal.ground.with_alpha(0.38 * alpha), BpUiColor::clear(), 0.0);
    let edge = pal.accent.with_alpha(0.92 * alpha);
    b.raw_line(inset, inset, inset + rw, inset, edge, 1.5, true, 8.0);
    b.raw_line(inset + rw, inset, inset + rw, inset + rh, edge, 1.5, true, 8.0);
    b.raw_line(inset + rw, inset + rh, inset, inset + rh, edge, 1.5, true, 8.0);
    b.raw_line(inset, inset + rh, inset, inset, edge, 1.5, true, 8.0);
    b.raw_ticks(inset, inset, rw, rh, pal.ink.with_alpha(alpha), 9.0, 1.5, false);

    let cw = 320.0;
    let ch = 64.0;
    let cx = (vw - cw) * 0.5;
    let cy = (vh - ch) * 0.5;
    b.raw_glass(cx, cy, cw, ch, pal.glass_fill.with_alpha(0.76 * alpha), pal.accent.with_alpha(alpha), 1.5, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
    b.raw_ticks(cx, cy, cw, ch, pal.tick_ink.with_alpha(alpha), 6.0, lw, false);
    b.raw_text("+ DROP MEDIA TO IMPORT +", cx, cy + 25.0, cw, 16.0, BP_FONT_MONO_SEMI, 11.5, pal.ink.with_alpha(alpha), 0.7, BP_UI_FLAG_TEXT_CENTER);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ResolutionFilter, SavedWallpaperItem};
    use crate::theme::ThemeId;
    use crate::virtual_grid::asset_id_from_key;

    #[test]
    fn v232_calm_command_blade_saving_button_no_full_blade_sweep_and_rock_solid_geometry() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, false);
        let (_, by, _) = cmd_blade_origin(1280.0);

        // 1. APPLY state baseline
        let (_, hits_apply) = ui.build_frame(&s, 1.0 / 60.0);
        let apply_rect = hits_apply
            .iter()
            .find(|h| h.action == HitAction::Apply)
            .copied()
            .expect("Apply hit");
        let pause_rect = hits_apply
            .iter()
            .find(|h| h.action == HitAction::TogglePause)
            .copied()
            .expect("Pause hit");

        // 2. SAVING state across phase wrap (`0.001` vs `0.500` vs `0.999`)
        s.ipc_busy = true;
        for &phase in &[0.001f32, 0.500, 0.999] {
            s.motion.ipc_phase = phase;
            let (frame, hits_saving) = ui.build_frame(&s, 1.0 / 60.0);
            let sav_rect = hits_saving
                .iter()
                .find(|h| h.action == HitAction::Apply)
                .copied()
                .expect("Saving hit");
            let sav_pause = hits_saving
                .iter()
                .find(|h| h.action == HitAction::TogglePause)
                .copied()
                .expect("Saving pause hit");
            assert_eq!(
                (sav_rect.x, sav_rect.y, sav_rect.w, sav_rect.h),
                (apply_rect.x, apply_rect.y, apply_rect.w, apply_rect.h),
                "APPLY -> SAVING must have zero shift"
            );
            assert_eq!(
                (sav_pause.x, sav_pause.y, sav_pause.w, sav_pause.h),
                (pause_rect.x, pause_rect.y, pause_rect.w, pause_rect.h),
                "Pause button must not shift during SAVING"
            );
            let txt = String::from_utf8_lossy(frame.text_bytes());
            assert!(txt.contains("SAVING"));
            // Verify zero full-blade sweeping progress line along `by + CMD_BLADE_H - 1.5`.
            let full_blade_sweep = frame.cmds().iter().any(|c| {
                c.kind == BP_UI_CMD_LINE
                    && (c.y - (by + CMD_BLADE_H - 1.5)).abs() < 1.5
                    && c.w > 100.0
            });
            assert!(
                !full_blade_sweep,
                "full-blade sweeping IPC line must be removed"
            );
            // Verify 2px highlight bar stays strictly inside `[apply_rect.x, apply_rect.x + 60.0]`.
            let bar_rects: Vec<_> = frame
                .cmds()
                .iter()
                .filter(|c| {
                    c.kind == BP_UI_CMD_RECT
                        && (c.h - 2.0).abs() < 0.1
                        && (c.y - (by + 30.0)).abs() < 1.0
                        && c.x >= apply_rect.x - 0.5
                })
                .collect();
            assert!(
                bar_rects.len() >= 2,
                "SAVING button must emit bottom 2px track + ping-pong highlight"
            );
            for br in bar_rects {
                assert!(
                    br.x >= apply_rect.x - 0.5 && br.x + br.w <= apply_rect.x + apply_rect.w + 0.5,
                    "2px bar escaped 60px SAVING button: x={} w={} apply_x={}",
                    br.x,
                    br.w,
                    apply_rect.x
                );
            }
        }

        // 3. APPLIED state geometry parity
        s.ipc_busy = false;
        s.applied_asset_id = s.effective_selected_id();
        s.applied_dirty = false;
        let (_, hits_applied) = ui.build_frame(&s, 1.0 / 60.0);
        let applied_rect = hits_applied
            .iter()
            .find(|h| h.action == HitAction::Apply)
            .copied()
            .expect("Applied hit");
        assert_eq!(
            (applied_rect.x, applied_rect.y, applied_rect.w, applied_rect.h),
            (apply_rect.x, apply_rect.y, apply_rect.w, apply_rect.h),
            "SAVING -> APPLIED must have zero shift"
        );
    }

    #[test]
    fn v232_transparent_library_source_tabs_gallery_webb_eso_zero_truncation_and_copy() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        for &(vw, vh, compact) in &[(1280.0f32, 760.0f32, false), (960.0, 640.0, true)] {
            let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.set_resolution_filter(ResolutionFilter::Uhd4k); // worst-case `FILTERS 1` width
            s.sync_layout();

            for &tab in &crate::state::ALL_FILTER_TABS {
                s.set_filter(tab);
                let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
                let txt = String::from_utf8_lossy(frame.text_bytes());
                let want_tabs: &[&str] = if compact {
                    &["ALL", "GAL", "WH", "ESA", "ANIME", "ALPHA", "SHDR"]
                } else {
                    &["ALL", "GALLERY", "WALLHAVEN", "WEBB/ESO", "ANIME", "ALPHA", "SHADERS"]
                };
                for &lbl in want_tabs {
                    assert!(
                        txt.contains(lbl),
                        "missing unclipped tab {lbl} at {vw}x{vh} (active={tab:?}): {txt}"
                    );
                }
                // Inspect individual text commands inside the Filter Blade band (`y >= vh - 64`)
                // to guarantee zero ellipsis on any tab label!
                for c in frame.cmds() {
                    if c.kind == BP_UI_CMD_TEXT && c.y >= vh - 64.0 {
                        let slice = &frame.text_bytes()
                            [c.text_off as usize..(c.text_off + c.text_len) as usize];
                        let s_cmd = String::from_utf8_lossy(slice);
                        assert!(
                            !s_cmd.contains('\u{2026}'),
                            "Filter Blade text clipped with ellipsis at {vw}x{vh} (active={tab:?}): {s_cmd:?}"
                        );
                    }
                }
            }
        }

        // Verify WEBB / ESO loading & source pill strings.
        let mut sp = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        sp.items.clear();
        sp.set_filter(FilterTab::Space);
        sp.extra_loading_space = true;
        sp.mark_library_dirty();
        sp.sync_layout();
        let (f_sp, _) = ui.build_frame(&sp, 1.0 / 60.0);
        let t_sp = String::from_utf8_lossy(f_sp.text_bytes());
        assert!(t_sp.contains("LOADING WEBB / ESO..."));
        assert!(t_sp.contains("WEBB / ESO · LOADING..."));
        assert!(!t_sp.contains("WEBB / ESO · 0 ·"));
    }

    #[test]
    fn v232_studio_collapsible_saved_drawer_geometry_clip_empty_and_zero_swiss_overlap() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);

        // 1. Collapsed pill at (24, 84, 114, 28) + Swiss Index visible
        assert!(!s.studio_drawer_open);
        assert_eq!(studio_drawer_rect(&s), (24.0, 84.0, 114.0, 28.0));
        let (f_col, h_col) = ui.build_frame(&s, 1.0 / 60.0);
        let t_col = String::from_utf8_lossy(f_col.text_bytes());
        assert!(t_col.contains("SAVED · 0"));
        assert!(h_col.iter().any(|h| h.action == HitAction::ToggleStudioDrawer));
        assert!(
            h_col.iter().any(|h| matches!(h.action, HitAction::SelectItem(i) if i < 5)),
            "Swiss Index must remain visible while SAVED drawer is collapsed"
        );

        // 2. Expanded empty state hides Swiss Index completely
        s.studio_drawer_open = true;
        let (f_emp, h_emp) = ui.build_frame(&s, 1.0 / 60.0);
        let t_emp = String::from_utf8_lossy(f_emp.text_bytes());
        assert!(t_emp.contains("NO SAVED WALLPAPERS YET"));
        assert!(t_emp.contains("APPLY OR IMPORT ANY WALLPAPER"));
        assert!(
            !h_emp.iter().any(|h| matches!(h.action, HitAction::SelectItem(i) if i < 100)),
            "Swiss Index must hide while SAVED drawer is expanded"
        );

        // 3. Expanded populated scrollable list emits balanced CLIP_PUSH/CLIP_POP, scroll thumb,
        //    SelectSavedAsset & ApplySavedAsset hits, and clears FX Slab across viewports.
        s.saved_items = (0..20u64)
            .map(|i| SavedWallpaperItem {
                id: asset_id_from_key(&format!("saved:test:{i}")),
                title: format!("CARINA CLIFFS {i:02}"),
                source: if i % 2 == 0 {
                    ItemSource::Wallhaven
                } else {
                    ItemSource::Space
                },
                source_label: if i % 2 == 0 {
                    "WALLHAVEN".into()
                } else {
                    "OBSERVATORY".into()
                },
                kind: ItemKind::Image,
                rating: crate::state::ContentRating::Sfw,
                path: format!("/tmp/saved_{i}.jpg"),
                thumb_image_id: if i < 3 { (i as u32) + 2 } else { 0 },
                mtime_sec: 1_700_000_000 + i,
            })
            .collect();
        s.selected_asset_id = Some(s.saved_items[1].id);
        s.studio_drawer_scroll_y = 60.0;

        for &(vw, vh) in &[(1280.0f32, 760.0f32), (1120.0, 680.0), (640.0, 420.0)] {
            s.viewport_w = vw;
            s.viewport_h = vh;
            let (dx, dy, dw, dh) = studio_drawer_rect(&s);
            let (fx_x, _, _, _) = fx_slab_rect(&s);
            assert!(
                dx + dw + 16.0 <= fx_x + 0.5,
                "expanded drawer ({}..{}) must keep >= 16pt gap before FX slab ({fx_x}) at {vw}x{vh}",
                dx,
                dx + dw
            );
            let (f_exp, h_exp) = ui.build_frame(&s, 1.0 / 60.0);
            let pushes = f_exp
                .cmds()
                .iter()
                .filter(|c| {
                    c.kind == BP_UI_CMD_CLIP_PUSH
                        && (c.flags & (BP_UI_FLAG_CLIP_X | BP_UI_FLAG_CLIP_Y))
                            == (BP_UI_FLAG_CLIP_X | BP_UI_FLAG_CLIP_Y)
                })
                .count();
            let pops = f_exp
                .cmds()
                .iter()
                .filter(|c| c.kind == BP_UI_CMD_CLIP_POP)
                .count();
            assert_eq!(pushes, 1, "expected 1 CLIP_PUSH in expanded drawer");
            assert_eq!(pops, 1, "expected 1 matching CLIP_POP in expanded drawer");
            assert!(
                !h_exp.iter().any(|h| matches!(h.action, HitAction::SelectItem(i) if i < 100)),
                "Swiss Index hits must stay hidden at {vw}x{vh}"
            );
            let list_y = dy + STUDIO_DRAWER_HEADER_H;
            let list_bot = dy + dh;
            let sel_hits: Vec<_> = h_exp
                .iter()
                .filter(|h| matches!(h.action, HitAction::SelectSavedAsset(_)))
                .collect();
            let app_hits: Vec<_> = h_exp
                .iter()
                .filter(|h| matches!(h.action, HitAction::ApplySavedAsset(_)))
                .collect();
            assert!(!sel_hits.is_empty() && !app_hits.is_empty());
            for sh in &sel_hits {
                assert!(
                    sh.y >= list_y - 0.5 && sh.y + sh.h <= list_bot + 0.5,
                    "SelectSavedAsset hit leaked outside clipped list at {vw}x{vh}"
                );
            }
            for ah in &app_hits {
                assert!(
                    ah.y >= list_y - 0.5 && ah.y + ah.h <= list_bot + 0.5,
                    "ApplySavedAsset hit leaked outside clipped list at {vw}x{vh}"
                );
            }
        }
    }

    #[test]
    fn v240_mt07_toast_clears_studio_drawer_and_swatch_tooltip_at_1120() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1120.0, 680.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.viewport_w = 1120.0;
        s.viewport_h = 680.0;
        s.studio_drawer_open = true;
        s.set_status_info(
            "APPLIED EXTRAORDINARILY LONG WALLPAPER TITLE THAT REACHES THE FULL MAXIMUM TOAST WIDTH"
                .to_string(),
        );
        s.hovered_hit = Some(HitAction::ThemeSwatch(0));

        let (dx, _, dw, _) = studio_drawer_rect(&s);
        let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
        let toast_hit = hits
            .iter()
            .find(|h| h.action == HitAction::DismissStatus)
            .copied()
            .expect("DismissStatus hit");
        assert!(
            toast_hit.x >= dx + dw + 11.5,
            "toast ({}) must clear open SAVED drawer ({}..{}) at 1120px",
            toast_hit.x,
            dx,
            dx + dw
        );
        // Swatch 0 tooltip ("01 TWILIGHT SLATE") collides with the 560px wide toast at 1120px -> must be suppressed.
        let txt = String::from_utf8_lossy(frame.text_bytes());
        assert!(
            !txt.contains("01 TWILIGHT SLATE"),
            "colliding theme swatch tooltip must be suppressed while wide toast is visible"
        );

        // Non-colliding short toast must still allow unrelated theme swatch tooltip.
        s.set_status_info("WALLPAPER PAUSED".to_string());
        let (f_short, _) = ui.build_frame(&s, 1.0 / 60.0);
        let t_short = String::from_utf8_lossy(f_short.text_bytes());
        assert!(
            t_short.contains("01 TWILIGHT SLATE"),
            "non-colliding theme swatch tooltip should remain visible"
        );

        // Also suppress redundant swatch tooltip duplicating the just-clicked theme toast.
        s.studio_drawer_open = false;
        s.viewport_w = 1280.0;
        s.viewport_h = 760.0;
        s.set_theme(ThemeId::LimestoneBraun);
        s.set_status_info("THEME: LIMESTONE BRAUN".to_string());
        s.hovered_hit = Some(HitAction::ThemeSwatch(2));
        let (f2, _) = ui.build_frame(&s, 1.0 / 60.0);
        let t2 = String::from_utf8_lossy(f2.text_bytes());
        assert!(t2.contains("THEME: LIMESTONE BRAUN"));
        assert!(
            !t2.contains("03 LIMESTONE BRAUN"),
            "redundant theme swatch tooltip must be suppressed when same theme toast is active"
        );
    }

    #[test]
    fn v240_mt07_hovered_unloaded_tile_hides_center_placeholder_text_and_dnd_overlay_blocks() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.sync_layout();
        let first_id = s.items[0].id;
        s.items[0].thumb_image_id = 0;
        s.items[0].lqip_image_id = 0;
        s.items[0].title = "UNIQUE_PLACEHOLDER_SENTINEL".to_string();
        s.hovered_asset_id = Some(first_id);

        let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
        // Bottom hover metadata strip still renders the title, while the centered placeholder text
        // (at y = card.y + card.h*0.5 - 6, BP_FONT_SANS_SEMI 10.5) must NOT render behind [ ▶ APPLY | FX ].
        let centered_placeholder = frame.cmds().iter().any(|c| {
            c.kind == BP_UI_CMD_TEXT
                && ((c.font_id == BP_FONT_SANS_SEMI && (c.p0 - 10.5).abs() < 0.1)
                    || (c.font_id == BP_FONT_MONO_SEMI && (c.p0 - 9.2).abs() < 0.1))
                && String::from_utf8_lossy(
                    &frame.text_bytes()[c.text_off as usize..(c.text_off + c.text_len) as usize],
                )
                .contains("UNIQUE PLACEHOLDER")
        });
        assert!(
            !centered_placeholder,
            "hovered unloaded tile must not draw centered placeholder text behind [ ▶ APPLY | FX ]"
        );

        // DnD overlay across all 5 themes: emits full-viewport HitAction::BLOCK + text, dismissed by Esc.
        for &tid in &ALL_THEMES {
            s.set_theme(tid);
            s.set_drag_over(true);
            s.motion.step(0.25, false);
            let (f_dnd, h_dnd) = ui.build_frame(&s, 1.0 / 60.0);
            let t_dnd = String::from_utf8_lossy(f_dnd.text_bytes());
            assert!(t_dnd.contains("+ DROP MEDIA TO IMPORT +"));
            assert_eq!(
                h_dnd.last().map(|h| h.action),
                Some(HitAction::BLOCK),
                "DnD overlay must sit on top as a full-viewport blocker"
            );
            s.handle_escape();
            assert!(!s.drag_over_window, "Esc must dismiss DnD overlay");
            assert!(!s.quit_requested, "Esc must never quit GUI");
        }
    }

    #[test]
    fn v240_mt08_library_clean_titles_search_clear_topic_toggle_and_active_badge() {
        // 1. clean_card_title strips 6-char Wallhaven base36 IDs (0, 1, or 2+ digits) cleanly.
        assert_eq!(
            clean_card_title("WALLHAVEN PO5XYJ", ItemSource::Wallhaven),
            "WALLHAVEN WALLPAPER"
        );
        assert_eq!(
            clean_card_title("WH-JEROK5", ItemSource::Wallhaven),
            "WALLHAVEN WALLPAPER"
        );
        assert_eq!(
            clean_card_title("WH XEWXM3", ItemSource::Wallhaven),
            "WALLHAVEN WALLPAPER"
        );
        assert_eq!(
            clean_card_title("WALLHAVEN-XEWYVV", ItemSource::Wallhaven),
            "WALLHAVEN WALLPAPER"
        );
        assert_eq!(
            clean_card_title("WH: CYBERPUNK_CITY #482910", ItemSource::Wallhaven),
            "CYBERPUNK CITY"
        );
        assert_eq!(
            clean_card_title("WESTERLUND 2 STAR CLUSTER", ItemSource::Curated),
            "WESTERLUND 2 STAR CLUSTER"
        );
        assert_eq!(
            clean_card_title("SPIRAL GALAXY NGC 1672", ItemSource::Curated),
            "SPIRAL GALAXY NGC 1672"
        );

        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.viewport_w = 1280.0;
        s.viewport_h = 800.0;
        s.sync_layout();

        // 2. Search [ × ] clear button appears ONLY when query is non-empty and never overlaps FocusSearch.
        s.search_open = true;
        let (_, hits_empty_q) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(
            !hits_empty_q
                .iter()
                .any(|h| h.action == HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL)),
            "clear button must not appear when search query is empty"
        );

        s.set_query("aurora".to_string());
        let (_, hits_with_q) = ui.build_frame(&s, 1.0 / 60.0);
        let focus_hit = hits_with_q
            .iter()
            .find(|h| h.action == HitAction::FocusSearch)
            .expect("FocusSearch hit");
        let clear_hit = hits_with_q
            .iter()
            .find(|h| h.action == HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL))
            .expect("Search clear [X] hit");
        assert!(
            focus_hit.x + focus_hit.w <= clear_hit.x + 0.5,
            "FocusSearch ({}) and ClearSearch ({}) must not overlap",
            focus_hit.x + focus_hit.w,
            clear_hit.x
        );

        s.clear_query();
        assert!(s.query.is_empty());
        assert!(s.search_open, "clear_query must preserve search_open focus");

        // 3. Gibberish empty search shows CLEAR SEARCH CTA wired to LIB_CLEAR_SEARCH_SENTINEL.
        s.set_query("zzznomatch999".to_string());
        let (f_empty, h_empty) = ui.build_frame(&s, 1.0 / 60.0);
        let t_empty = String::from_utf8_lossy(f_empty.text_bytes());
        assert!(t_empty.contains("CLEAR SEARCH"), "expected CLEAR SEARCH CTA, got: {t_empty}");
        assert!(
            h_empty
                .iter()
                .any(|h| h.action == HitAction::SetFilter(LIB_CLEAR_SEARCH_SENTINEL) && h.y < 520.0),
            "empty search CLEAR SEARCH CTA must emit LIB_CLEAR_SEARCH_SENTINEL"
        );

        // 4. Topic chip toggles ON then OFF back to ALL on second click.
        s.reset_filters();
        s.search_open = false;
        s.set_filter(FilterTab::Wallhaven);
        s.set_wallhaven_topic(crate::state::WallhavenTopic::Space);
        assert_eq!(s.wallhaven_topic, crate::state::WallhavenTopic::Space);
        s.set_wallhaven_topic(crate::state::WallhavenTopic::Space);
        assert_eq!(
            s.wallhaven_topic,
            crate::state::WallhavenTopic::All,
            "clicking active topic chip again must toggle OFF to ALL"
        );

        // 5. Applied wallpaper renders crisp ACTIVE badge on its Library tile, and at 640px
        //    never overlaps a top-left source badge.
        s.set_filter(FilterTab::All);
        s.viewport_w = 640.0;
        s.viewport_h = 480.0;
        s.items[0].source = ItemSource::Wallhaven;
        s.items[0].title = "WALLHAVEN PO5XYJ".to_string();
        s.items[0].kind = ItemKind::Image;
        s.items[0].width = 1080;
        s.items[0].height = 1920;
        s.items[0].tags.clear();
        s.mark_library_dirty();
        s.sync_layout();
        let first_id = s.items[0].id;
        s.applied_asset_id = Some(first_id);
        s.applied_dirty = false;
        s.hovered_asset_id = Some(first_id);
        let (f_act, _) = ui.build_frame(&s, 1.0 / 60.0);
        let t_act = String::from_utf8_lossy(f_act.text_bytes());
        assert!(t_act.contains("ACTIVE"), "applied tile must display ACTIVE badge");
        assert!(
            !t_act.contains("1080×1920 · 1080x1920"),
            "portrait Wallhaven metadata must never duplicate resolution with mixed x/×"
        );
        // Verify zero overlap between top-left source badge and top-right ACTIVE badge at 640px.
        let top_badges: Vec<_> = f_act
            .cmds()
            .iter()
            .filter(|c| c.kind == BP_UI_CMD_GLASS && (c.h - 18.0).abs() < 0.5 && c.y < 120.0)
            .collect();
        for i in 0..top_badges.len() {
            for j in (i + 1)..top_badges.len() {
                let a = top_badges[i];
                let b = top_badges[j];
                let overlap_x = a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5;
                let overlap_y = a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5;
                assert!(
                    !(overlap_x && overlap_y),
                    "top-left source badge ({:?}) overlaps ACTIVE badge ({:?}) at 640px",
                    (a.x, a.y, a.w, a.h),
                    (b.x, b.y, b.w, b.h)
                );
            }
        }

        // 5b. Partially clipped hovered card (vis_h < 40pt) must clamp ApplyAsset/OpenAssetStudio inside vis_top..vis_bot.
        s.viewport_w = 1280.0;
        s.viewport_h = 800.0;
        s.sync_layout();
        let safe_top = CMD_BLADE_TOP + CMD_BLADE_H + 8.0;
        let card0 = s.masonry.find_card_by_asset_id(first_id, 0.0).expect("card0");
        // Scroll so only ~20pt of card0 remains below safe_top.
        let desired_scroll = (card0.y + card0.h - safe_top - 20.0).max(0.0);
        if desired_scroll <= s.masonry.max_scroll_y() {
            s.scroll_y = desired_scroll;
            s.hovered_asset_id = Some(first_id);
            let (_, hits_sliver) = ui.build_frame(&s, 1.0 / 60.0);
            let card_after = s.masonry.find_card_by_asset_id(first_id, s.scroll_y).expect("card_after");
            let vis_bot = card_after.y + card_after.h;
            let apply_h = hits_sliver
                .iter()
                .find(|h| h.action == HitAction::ApplyAsset(first_id))
                .expect("sliver ApplyAsset");
            assert!(
                apply_h.y >= safe_top - 0.5 && apply_h.y + apply_h.h <= vis_bot + 0.5,
                "sliver hover hit ({}..{}) must stay inside card safe slice ({}..{})",
                apply_h.y,
                apply_h.y + apply_h.h,
                safe_top,
                vis_bot
            );
        }

        // 6. ALPHA tab without API key renders clean prompt with ADD ALPHA KEY + BROWSE ALL (no redundant bottom-right pill).
        s.scroll_y = 0.0;
        s.hovered_asset_id = None;
        s.set_filter(FilterTab::AlphaCoders);
        let (f_ac, h_ac) = ui.build_frame(&s, 1.0 / 60.0);
        let t_ac = String::from_utf8_lossy(f_ac.text_bytes());
        assert!(t_ac.contains("ALPHA CODERS KEY REQUIRED"));
        assert!(t_ac.contains("ADD ALPHA KEY"));
        assert!(t_ac.contains("BROWSE ALL"));
        assert!(h_ac.iter().any(|h| h.action == HitAction::FocusAlphaCodersKey));
        assert!(!s.filters_open, "ALPHA tab must not auto-open FILTERS popover");
    }

    #[test]
    fn v240_mt09_filters_popover_placement_blocking_redaction_and_close_button() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        for &(vw, vh) in &[(1280.0f32, 800.0f32), (1120.0, 720.0), (1120.0, 680.0)] {
            for &tab in &[FilterTab::All, FilterTab::Wallhaven] {
                let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
                s.viewport_w = vw;
                s.viewport_h = vh;
                s.set_filter(tab);
                s.filters_open = true;
                let _ = s.set_content_purity(ContentPurity::Nsfw);
                s.set_status_info("CONTENT: NSFW · ADD WH KEY FOR WALLHAVEN 18+".to_string());
                s.sync_layout();

                let (px, py, pw, ph) =
                    filters_popover_rect(&s).expect("filters popover must fit viewport");
                assert!(px >= 23.5 && px + pw <= vw - 23.5, "popover X clipped at {vw}x{vh}");
                assert!(
                    py >= CMD_BLADE_TOP + CMD_BLADE_H + 10.0,
                    "popover top collided with Command Blade at {vw}x{vh}"
                );
                let blade_top = vh - 24.0 - FILTER_BLADE_H;
                let max_bot = if tab == FilterTab::Wallhaven {
                    blade_top - 8.0 - TOPIC_STRIP_H - 8.0
                } else {
                    blade_top - 8.0
                };
                assert!(
                    py + ph <= max_bot + 0.5,
                    "popover bottom ({}) collided with Filter Blade/Topic Strip ({max_bot}) at {vw}x{vh}",
                    py + ph
                );

                // Secret redaction check: raw draft & committed keys must NEVER appear in frame text!
                s.start_wh_api_key_edit();
                for ch in "RAW_WH_SECRET_987654".chars() {
                    s.push_wh_api_key_char(ch);
                }
                s.ac_api_key_input = "RAW_AC_SECRET_123456".to_string();
                let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
                let txt = String::from_utf8_lossy(frame.text_bytes());
                assert!(!txt.contains("RAW_WH_SECRET"), "raw WH draft leaked to UI text!");
                assert!(!txt.contains("RAW_AC_SECRET"), "raw AC key leaked to UI text!");
                assert!(txt.contains("SAVE"), "WH KEY editing must render SAVE button");
                assert!(txt.contains("CLR"), "saved AC KEY must render CLR button");

                // Popover header [ RESET ] and [ × ] close button must not overlap.
                let rst = hits
                    .iter()
                    .find(|h| h.action == HitAction::ResetFilters)
                    .expect("ResetFilters hit");
                let pop_close = hits
                    .iter()
                    .find(|h| h.action == HitAction::ToggleFilters && h.y < blade_top)
                    .expect("popover header [x] close hit");
                assert!(
                    rst.x + rst.w <= pop_close.x + 0.5,
                    "RESET ({}) overlaps popover close [x] ({})",
                    rst.x + rst.w,
                    pop_close.x
                );

                // Disambiguated hover rect: hovering bottom Filter Blade FILTERS button must NOT
                // echo hover onto the popover header [x] close button (nor purity pill onto CONTENT:).
                let blade_flt = hits
                    .iter()
                    .find(|h| h.action == HitAction::ToggleFilters && h.y >= blade_top)
                    .expect("bottom Filter Blade ToggleFilters hit");
                s.hovered_hit = Some(HitAction::ToggleFilters);
                s.hovered_hit_rect = Some((blade_flt.x, blade_flt.y, blade_flt.w, blade_flt.h));
                assert!(
                    s.is_hit_hovered_at(HitAction::ToggleFilters, blade_flt.x, blade_flt.y, blade_flt.w, blade_flt.h),
                    "bottom FILTERS button must register hover at its own rect"
                );
                assert!(
                    !s.is_hit_hovered_at(HitAction::ToggleFilters, pop_close.x, pop_close.y, pop_close.w, pop_close.h),
                    "popover [x] button must NOT echo hover from bottom FILTERS button"
                );
                s.hovered_hit = None;
                s.hovered_hit_rect = None;

                // Empty space inside popover header title must resolve to HitAction::BLOCK,
                // never falling through to SelectAsset cards underneath.
                let probe_x = px + 40.0;
                let probe_y = py + 14.0;
                let top_hit = hits
                    .iter()
                    .rev()
                    .find(|h| {
                        probe_x >= h.x
                            && probe_x <= h.x + h.w
                            && probe_y >= h.y
                            && probe_y <= h.y + h.h
                    })
                    .expect("hit at popover header title");
                assert!(
                    top_hit.action.is_blocker(),
                    "empty space inside popover must hit BLOCK, got {:?}",
                    top_hit.action
                );

                // Popover blocker (z=17) must stay strictly above any card hover overlay (z=8).
                let first_id = s.items[0].id;
                s.hovered_asset_id = Some(first_id);
                let (_, hits_hov) = ui.build_frame(&s, 1.0 / 60.0);
                let top_after_hov = hits_hov
                    .iter()
                    .rev()
                    .find(|h| {
                        probe_x >= h.x
                            && probe_x <= h.x + h.w
                            && probe_y >= h.y
                            && probe_y <= h.y + h.h
                    })
                    .expect("popover hit above hovered card");
                assert!(
                    top_after_hov.action.is_blocker(),
                    "popover BLOCK must sit above hovered card overlays, got {:?}",
                    top_after_hov.action
                );
            }
        }
    }

    #[test]
    fn v240_mt10_studio_reset_split_badge_clearance_and_depth_ai_hits() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        // 1. reset_studio_fx resets EVERY Studio FX control including split_pos, CRT/Chroma, and FxState params.
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.select_studio_fx(StudioFxId::BayerDither);
        s.fx_scale = 1.65;
        s.fx_density = 96.0;
        s.fx_speed = 1.8;
        s.fx_palette = FxPalette::GameBoy;
        s.fx_bayer = 8;
        s.post_crt = true;
        s.fx_crt = 0.72;
        s.post_chroma = true;
        s.fx_chroma = 0.64;
        s.post_grain = true;
        s.fx_grain = 22.0;
        s.fx_state.motion = 0.8;
        s.fx_state.param_a = 0.9;
        s.fx_state.param_b = 0.1;
        s.fx_state.param_c = 0.75;
        s.fx_state.blur_radius = 4.0;
        s.split_enabled = true;
        s.set_split_pos(0.84, true);
        s.depth_ai_enabled = true;
        s.active_drag = crate::state::ActiveDrag::SplitWipe;
        assert!(s.fx_is_modified());

        s.reset_studio_fx();
        assert_eq!(s.fx_mode, crate::state::FxMode::Clean);
        assert_eq!(s.fx_state.selected_fx, StudioFxId::Clean);
        assert!(s.fx_state.live_fx.is_none());
        assert_eq!(s.fx_palette, FxPalette::Orig);
        assert_eq!(s.fx_bayer, 4);
        assert!((s.fx_scale - 0.75).abs() < 1e-4);
        assert!((s.fx_density - 64.0).abs() < 1e-4);
        assert!((s.fx_speed - 1.0).abs() < 1e-4);
        assert!(!s.post_crt && (s.fx_crt - 0.35).abs() < 1e-4);
        assert!(!s.post_chroma && (s.fx_chroma - 0.25).abs() < 1e-4);
        assert!(!s.post_grain && s.fx_grain == 0.0);
        assert!(!s.split_enabled && (s.split_pos - 0.50).abs() < 1e-4);
        assert!((s.motion.split_pos.value - 0.50).abs() < 1e-4);
        assert!(!s.depth_ai_enabled);
        assert_eq!(s.active_drag, crate::state::ActiveDrag::None);
        assert_eq!(s.fx_state.blur_radius, 0.0);
        assert!(!s.fx_is_active());
        assert!(!s.fx_is_modified());

        // 2. A/B Split badge must NEVER collide with collapsed SAVED pill or expanded SAVED drawer at split_pos=0.08..0.92.
        s.select_studio_fx(StudioFxId::Halftone);
        s.split_enabled = true;
        for &(vw, vh) in &[(1280.0f32, 800.0f32), (1120.0, 720.0)] {
            s.viewport_w = vw;
            s.viewport_h = vh;
            for &drawer_open in &[false, true] {
                s.studio_drawer_open = drawer_open;
                let (dx, dy, dw, dh) = studio_drawer_rect(&s);
                for &sp in &[0.08f32, 0.15, 0.50, 0.88] {
                    s.set_split_pos(sp, true);
                    let (_, hits) = ui.build_frame(&s, 1.0 / 60.0);
                    let badge = hits
                        .iter()
                        .find(|h| {
                            h.action == HitAction::DragSplitWipe
                                && (h.w - 152.0).abs() < 1.0
                                && (h.h - 24.0).abs() < 1.0
                        })
                        .expect("split badge hit");
                    let overlaps_drawer = badge.x < dx + dw - 0.5
                        && dx < badge.x + badge.w - 0.5
                        && badge.y < dy + dh - 0.5
                        && dy < badge.y + badge.h - 0.5;
                    assert!(
                        !overlaps_drawer,
                        "split badge ({},{},{}x{}) overlapped SAVED drawer ({dx},{dy},{dw}x{dh}) at {vw}x{vh} drawer={drawer_open} sp={sp}",
                        badge.x, badge.y, badge.w, badge.h
                    );
                }
            }
        }

        // 3. Depth AI row emits honest hits on Photos across all 4 states, and displays non-clickable PHOTOS ONLY on Shaders when Ready.
        s.studio_drawer_open = false;
        s.split_enabled = false;
        s.set_fx_category(FxCategory::Live);
        s.depth_model_state = DepthModelUiState::Ready;
        assert!(s.selected_item_is_shader());
        let (f_sh, h_sh) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_sh.text_bytes()).contains("PHOTOS ONLY"));
        assert!(!h_sh.iter().any(|h| h.action == HitAction::ToggleDepthAi));

        let photo_id = s
            .items
            .iter()
            .find(|it| it.kind == ItemKind::Image)
            .expect("photo item")
            .id;
        s.select_asset(photo_id);
        for (st, want) in [
            (DepthModelUiState::NotInstalled, HitAction::InstallDepthModel),
            (DepthModelUiState::Downloading(42), HitAction::InstallDepthModel),
            (DepthModelUiState::Error, HitAction::InstallDepthModel),
            (DepthModelUiState::Ready, HitAction::ToggleDepthAi),
        ] {
            s.depth_model_state = st;
            let (_, hits) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(
                hits.iter().any(|h| h.action == want),
                "Depth AI state {st:?} on photo must emit clickable hit {want:?}"
            );
        }
    }

    #[test]
    fn v240_mt12_displays_topology_controls_theme_hover_and_multi_monitor_targeting() {
        let _g = crate::tests::CLAY_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        for &(vw, vh) in &[(1280.0f32, 800.0f32), (1120.0, 720.0)] {
            for &tid in &ALL_THEMES {
                let mut s = GuiState::new(GuiView::Displays, tid, true);
                s.viewport_w = vw;
                s.viewport_h = vh;
                s.daemon_running = true;
                s.daemon_fps = Some(60);
                s.autostart_supported = true;
                s.autostart_enabled = true;
                s.monitors = vec![
                    crate::state::MonitorSpec {
                        id: r"\\.\DISPLAY1".to_string(),
                        label: "MAIN".to_string(),
                        is_primary: true,
                        x: 0,
                        y: 0,
                        width: 2880,
                        height: 1800,
                    },
                    crate::state::MonitorSpec {
                        id: r"\\.\DISPLAY2".to_string(),
                        label: "EXT-2".to_string(),
                        is_primary: false,
                        x: 2880,
                        y: 0,
                        width: 2560,
                        height: 1440,
                    },
                ];
                s.target_display = r"\\.\DISPLAY1".to_string();
                s.set_status_info("AUTO ADAPT: OFF".to_string());

                // Hovering D2 on dual-monitor wireframe surfaces "CLICK TO TARGET".
                s.hovered_hit = Some(HitAction::SelectMonitor(1));
                let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
                let txt = String::from_utf8_lossy(frame.text_bytes());
                assert!(txt.contains("DISPLAYS / TOPOLOGY"));
                assert!(txt.contains("APPEARANCE / THEMES"));
                assert!(txt.contains("LAUNCH AT LOGIN:"));
                assert!(txt.contains("AUTO ADAPT TO WALLPAPER:"));
                assert!(txt.contains("CLICK TO TARGET"), "untargeted monitor hover must show CLICK TO TARGET");

                // All Displays interactive hits must fit cleanly inside viewport with zero overlap on control rows.
                let required = [
                    HitAction::SelectMonitor(0),
                    HitAction::SelectMonitor(1),
                    HitAction::TargetAll,
                    HitAction::SetFit(0),
                    HitAction::SetFit(1),
                    HitAction::SetFit(2),
                    HitAction::SetRenderScale(0),
                    HitAction::SetRenderScale(1),
                    HitAction::SetRenderScale(2),
                    HitAction::SetFps(30),
                    HitAction::SetFps(60),
                    HitAction::TogglePauseFs,
                    HitAction::TogglePauseBat,
                    HitAction::SetRenderScale(AUTOSTART_ENABLE_SENTINEL),
                    HitAction::SetRenderScale(AUTOSTART_DISABLE_SENTINEL),
                    HitAction::SetAutoAdapt(true),
                    HitAction::SetAutoAdapt(false),
                ];
                for act in required {
                    let h = hits
                        .iter()
                        .find(|r| r.action == act)
                        .unwrap_or_else(|| panic!("missing Displays hit {act:?} at {vw}x{vh} theme={tid:?}"));
                    assert!(
                        h.x >= 0.0 && h.y >= 0.0 && h.x + h.w <= vw + 0.5 && h.y + h.h <= vh + 0.5,
                        "Displays hit {act:?} clipped at {vw}x{vh}: {:?}",
                        (h.x, h.y, h.w, h.h)
                    );
                }

                // ThemeSwatch hover disambiguation: hovering theme row 2 in APPEARANCE / THEMES
                // must NOT spawn the Command Blade's floating "03 LIMESTONE BRAUN" tooltip at y=70.
                let slab_theme_hit = hits
                    .iter()
                    .find(|r| r.action == HitAction::ThemeSwatch(2) && r.y > 100.0)
                    .copied()
                    .expect("slab ThemeSwatch(2) hit");
                let blade_theme_hit = hits
                    .iter()
                    .find(|r| r.action == HitAction::ThemeSwatch(2) && r.y < 100.0)
                    .copied()
                    .expect("blade ThemeSwatch(2) hit");

                s.hovered_hit = Some(HitAction::ThemeSwatch(2));
                s.hovered_hit_rect = Some((slab_theme_hit.x, slab_theme_hit.y, slab_theme_hit.w, slab_theme_hit.h));
                let (f_slab_hov, _) = ui.build_frame(&s, 1.0 / 60.0);
                let has_blade_tooltip_on_slab_hover = f_slab_hov.cmds().iter().any(|c| {
                    c.kind == BP_UI_CMD_TEXT
                        && (c.y - (CMD_BLADE_TOP + CMD_BLADE_H + 6.0)).abs() < 2.0
                        && String::from_utf8_lossy(
                            &f_slab_hov.text_bytes()[c.text_off as usize..(c.text_off + c.text_len) as usize],
                        )
                        .contains("03 LIMESTONE BRAUN")
                });
                assert!(
                    !has_blade_tooltip_on_slab_hover,
                    "hovering APPEARANCE/THEMES row must not pop Command Blade swatch tooltip"
                );

                // Hovering the Command Blade swatch itself MUST show the floating tooltip.
                s.hovered_hit_rect = Some((blade_theme_hit.x, blade_theme_hit.y, blade_theme_hit.w, blade_theme_hit.h));
                let (f_blade_hov, _) = ui.build_frame(&s, 1.0 / 60.0);
                let has_blade_tooltip_on_blade_hover = f_blade_hov.cmds().iter().any(|c| {
                    c.kind == BP_UI_CMD_TEXT
                        && (c.y - (CMD_BLADE_TOP + CMD_BLADE_H + 6.0)).abs() < 2.0
                        && String::from_utf8_lossy(
                            &f_blade_hov.text_bytes()[c.text_off as usize..(c.text_off + c.text_len) as usize],
                        )
                        .contains("03 LIMESTONE BRAUN")
                });
                assert!(
                    has_blade_tooltip_on_blade_hover,
                    "hovering Command Blade swatch must show floating tooltip"
                );
            }
        }
    }
}
