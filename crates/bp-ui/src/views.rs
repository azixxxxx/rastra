//! Anti-slop 0px Bauhaus + Morning-Dew Liquid Glass view builder matching `docs/DESIGN.md` (`01..04.jpg`).

use crate::clay::{elem_fill_w_hug_h, elem_fixed, elem_floating, HitAction, UiBuilder};
use crate::ffi::*;
use crate::state::{FilterTab, FitMode, FxMode, GuiState, GuiView, ALL_FX_PALETTES};
use crate::theme::{adaptive_index_ink, snap_hairline_pt, theme_palette, ThemePalette, ALL_THEMES};

/// Persistent Command Blade geometry constants (safe around macOS traffic lights & Win11 caption controls).
pub const CMD_BLADE_W: f32 = 820.0;
pub const CMD_BLADE_H: f32 = 40.0;
pub const CMD_BLADE_TOP: f32 = 24.0;
pub const LIBRARY_TOP_INSET: f32 = 82.0;
pub const FILTER_BLADE_W: f32 = 524.0;
pub const FILTER_BLADE_H: f32 = 40.0;
pub const FX_SLAB_W: f32 = 384.0;
pub const SWISS_INDEX_W: f32 = 264.0;

pub fn cmd_blade_origin(vw: f32) -> (f32, f32, f32) {
    let max_w = (vw - 24.0).max(280.0);
    let w = CMD_BLADE_W.min((vw - 260.0).max(680.0)).min(max_w);
    let min_x = 80.0f32.min((vw - w).max(0.0));
    let x = ((vw - w) * 0.5).clamp(min_x, (vw - w).max(min_x));
    (x, CMD_BLADE_TOP, w)
}

/// Build an entire UI frame via `clay.h` static arena and return hit regions + `BpUiFrameOutput`.
pub fn build_frame(state: &GuiState, dt_sec: f32) -> (BpUiFrameOutput, Vec<crate::clay::HitRegion>) {
    let vw = state.viewport_w.max(640.0);
    let vh = state.viewport_h.max(420.0);
    let scale = state.ui_scale.max(1.0);
    let pal = state.motion.theme_fade.current();
    let lw = snap_hairline_pt(1.0, scale);

    unsafe {
        bp_ui_clay_set_viewport(vw, vh);
        bp_ui_clay_begin();
        bp_ui_clay_set_tick_color(pal.tick_ink, 5.5, lw);
    }

    let mut b = UiBuilder::new(scale);

    // Root container
    let mut root = elem_fixed(UiBuilder::hash("root", 0), BP_DIR_COL, vw, vh);
    root.style.kind = BP_UI_CMD_RECT;
    root.style.bg = pal.ground;
    b.open(&root);

    // Layer 0 (full-bleed edge-to-edge canvas / masonry wall)
    match state.view {
        GuiView::Studio => draw_studio_canvas(state, &mut b, &pal, vw, vh),
        GuiView::Library => draw_library_masonry(state, &mut b, &pal, vw, vh),
        GuiView::Displays => draw_displays_backdrop(state, &mut b, &pal, vw, vh),
    }

    // Trigger 1/4-res Dual-Kawase blur capture right after Layer 0 (z=2) before floating glass slabs draw!
    let mut blur = elem_floating(UiBuilder::hash("blur_cap", 0), 0.0, 0.0, 0.0, 0.0, false, 2, true);
    blur.style.kind = BP_UI_CMD_BLUR_CAPTURE;
    b.open(&blur);
    b.close();

    // Floating overlays specific to each view
    match state.view {
        GuiView::Studio => draw_studio_overlays(state, &mut b, &pal, vw, vh),
        GuiView::Library => draw_library_overlays(state, &mut b, &pal, vw, vh),
        GuiView::Displays => draw_displays_overlays(state, &mut b, &pal, vw, vh),
    }

    // Shared persistent Top Command Blade across all 3 views
    draw_top_command_blade(state, &mut b, &pal, vw);

    b.close(); // root

    // Non-blocking async IPC progress hairline under Command Blade
    if state.ipc_busy {
        b.cur_z = 25;
        let (bx, by, bw) = cmd_blade_origin(vw);
        let seg_w = bw * 0.22;
        let prog_x = bx + (bw - seg_w) * state.motion.ipc_phase;
        b.raw_line(bx, by + CMD_BLADE_H + 1.0, bx + bw, by + CMD_BLADE_H + 1.0, pal.hairline, 1.0, false, 0.0);
        b.raw_line(prog_x, by + CMD_BLADE_H + 1.0, prog_x + seg_w, by + CMD_BLADE_H + 1.0, pal.accent, 2.0, false, 0.0);
    }

    // Drag-and-Drop drafting overlay (`+ DROP MEDIA TO IMPORT +`)
    let drop_a = state.motion.drop_overlay_alpha.value.clamp(0.0, 1.0);
    if drop_a > 0.02 {
        b.cur_z = 30;
        draw_drop_overlay(&mut b, &pal, vw, vh, drop_a);
    }

    let mut out = BpUiFrameOutput::default();
    unsafe { bp_ui_clay_end(dt_sec, &mut out) }
    (out, b.hits)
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

fn draw_studio_overlays(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    // 1. Optional draggable on-canvas A/B Split Wipe hairline + `RAW | X:0640 | FX` badge (z=5: below slabs z=12!)
    if state.split_enabled {
        b.cur_z = 5;
        let sx = (state.motion.split_pos.value.clamp(0.05, 0.95) * vw).round();
        let line_col = if pal.is_dark {
            BpUiColor::srgb(244, 246, 249, 0.90)
        } else {
            BpUiColor::srgb(24, 26, 30, 0.85)
        };
        b.raw_line(sx, 0.0, sx, vh, line_col, 1.0, false, 0.0);
        let badge_w = 136.0;
        let badge_h = 24.0;
        let bx = (sx - badge_w * 0.5).clamp(16.0, vw - badge_w - 16.0);
        let by = CMD_BLADE_TOP + CMD_BLADE_H + 20.0;
        b.cur_z = 11;
        b.raw_glass(bx, by, badge_w, badge_h, pal.glass_fill, pal.hairline, 1.0, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
        b.raw_ticks(bx, by, badge_w, badge_h, pal.tick_ink, 4.0, snap_hairline_pt(1.0, b.scale), false);
        let x_px = (state.motion.split_pos.value.clamp(0.0, 1.0) * vw).round() as u32;
        let label = format!("RAW | X:{x_px:04} | FX");
        b.raw_text(&label, bx, by + 6.0, badge_w, 14.0, BP_FONT_MONO_SEMI, 9.5, pal.ink, 0.4, BP_UI_FLAG_TEXT_CENTER);
        b.hit(HitAction::DragSplitWipe, sx - 16.0, 0.0, 32.0, vh);
    }

    // 2. Bottom-left unboxed Swiss Index with adaptive quadrant ink & smooth shader scrim
    let (idx_ink, idx_muted, scrim_tint) = adaptive_index_ink(state.bottom_left_luma);
    let scrim_w = 560.0f32.min(vw * 0.48);
    let scrim_h = 290.0f32.min(vh * 0.44);
    let mut sc = elem_floating(UiBuilder::hash("bl_scrim", 0), 0.0, vh - scrim_h, scrim_w, scrim_h, false, 6, true);
    sc.style.kind = BP_UI_CMD_SCRIM_BL;
    sc.style.bg = scrim_tint;
    sc.style.opacity = 2.2; // smooth feathered falloff exponent
    sc.style.blur_strength = 1.08; // guarantees alpha == 0 before quad top/right boundary
    b.open(&sc);
    b.close();

    b.cur_z = 7;
    let total_items = state.items.len();
    let max_rows = total_items.min(5);
    let scroll_off = if state.scroll_y.is_finite() {
        (state.scroll_y.max(0.0) / 30.0).floor() as usize
    } else {
        0
    };
    let start_i = if state.selected_idx >= scroll_off + max_rows {
        state.selected_idx.saturating_sub(max_rows.saturating_sub(1))
    } else if state.selected_idx < scroll_off {
        state.selected_idx
    } else {
        scroll_off.min(total_items.saturating_sub(max_rows))
    };
    let row_h = 30.0;
    let idx_h = max_rows as f32 * row_h;
    let idx_x = 32.0;
    let idx_y = vh - 28.0 - idx_h;

    for row in 0..max_rows {
        let i = start_i + row;
        let item = &state.items[i];
        let active = i == state.selected_idx;
        let ry = idx_y + row as f32 * row_h;
        if active {
            b.raw_rect(idx_x, ry + 12.0, 5.0, 5.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        let num = format!("{:02}", i + 1);
        let title_col = if active { idx_ink } else { idx_muted };
        b.raw_text(&num, idx_x + 13.0, ry + 9.0, 24.0, 14.0, BP_FONT_MONO_REG, 10.5, title_col, 0.3, 0);
        b.raw_text(
            &item.title,
            idx_x + 42.0,
            ry + 9.0,
            165.0,
            14.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_REG },
            11.0,
            title_col,
            0.35,
            0,
        );
        b.raw_text(
            item.kind.code(),
            idx_x + 206.0,
            ry + 9.5,
            SWISS_INDEX_W - 206.0,
            14.0,
            BP_FONT_MONO_REG,
            9.5,
            if active { idx_ink } else { idx_muted },
            0.3,
            BP_UI_FLAG_TEXT_RIGHT,
        );
        if row + 1 < max_rows {
            let rule_col = if state.bottom_left_luma > 0.54 {
                BpUiColor::srgb(24, 24, 26, 0.16)
            } else {
                BpUiColor::srgb(234, 236, 239, 0.18)
            };
            b.raw_line(idx_x, ry + row_h, idx_x + SWISS_INDEX_W, ry + row_h, rule_col, 1.0, false, 0.0);
        }
        b.hit(HitAction::SelectItem(i), idx_x, ry, SWISS_INDEX_W, row_h);
    }

    // 3. Bottom-right sharp 0px frosted FX Slab (`h: .Hug`, zero dead void!)
    draw_fx_slab(state, b, pal, vw, vh);
}

/// Compute exact contextual sliders shown in the `h: .Hug` FX slab (4 rows max by default + contextual extras).
fn fx_slab_height(state: &GuiState) -> f32 {
    let mut rows = 4; // SCALE, DENSITY, SPEED, GRAIN
    if state.post_crt { rows += 1; }
    if state.post_chroma { rows += 1; }
    let extra_bayer = if state.fx_mode == FxMode::Dither { 26.0 } else { 0.0 };
    // Header(22) + rule(12) + sliders(24*rows) + palette(26) + bayer + primary(28) + post(26) + padding/gaps
    14.0 + 22.0 + 12.0 + (rows as f32 * 24.0) + 8.0 + 24.0 + extra_bayer + 6.0 + 28.0 + 6.0 + 24.0 + 14.0
}

fn draw_fx_slab(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    let w = FX_SLAB_W;
    let h = fx_slab_height(state);
    let x = vw - 32.0 - w;
    let y = vh - 28.0 - h;

    // Emit frosted glass slab + exact external '+' ticks through Clay floating node
    let mut slab = elem_floating(UiBuilder::hash("fx_slab", 0), x, y, w, h, true, 12, false);
    slab.pad_l = 16;
    slab.pad_r = 16;
    slab.pad_t = 14;
    slab.pad_b = 14;
    slab.style.kind = BP_UI_CMD_GLASS;
    slab.style.flags = BP_UI_FLAG_TICKS_EXT;
    slab.style.bg = pal.glass_fill;
    slab.style.border_or_bg2 = pal.hairline;
    slab.style.border_w = 1.0;
    slab.style.grain_alpha = pal.grain_alpha;
    slab.style.rim_alpha = pal.rim_alpha;
    slab.style.shadow_alpha = pal.shadow_alpha;
    slab.style.tick_arm = 5.5;
    b.open(&slab);
    let mut inner = elem_fill_w_hug_h(BP_DIR_COL);
    inner.h_type = BP_SIZE_FIXED;
    inner.h_val = h - 28.0;
    b.open(&inner);
    b.close();
    b.close();

    b.cur_z = 13;
    let ix = x + 16.0;
    let iw = w - 32.0;
    let mut cy = y + 14.0;

    // Header (non-overlapping boxes)
    let hdr = format!("{} / FX", state.fx_mode.header_label());
    b.raw_text(&hdr, ix, cy + 3.0, iw * 0.52, 16.0, BP_FONT_SANS_SEMI, 11.0, pal.ink, 0.35, 0);
    b.raw_text("STUDIO VIEW · FX-01", ix + iw * 0.54, cy + 4.0, iw * 0.46, 14.0, BP_FONT_MONO_REG, 9.0, pal.muted, 0.25, BP_UI_FLAG_TEXT_RIGHT);
    cy += 24.0;
    b.raw_line(ix, cy, ix + iw, cy, pal.hairline, 1.0, false, 0.0);
    cy += 10.0;

    // Contextual sliders (SCALE, DENSITY, SPEED, GRAIN + optional CRT / CHROMA)
    let mut draw_slider = |label: &str, val_txt: &str, ratio: f32, detent: f32, action: HitAction| {
        b.raw_text(label, ix, cy + 5.0, 62.0, 14.0, BP_FONT_MONO_REG, 9.5, pal.muted, 0.3, 0);
        let tx = ix + 64.0;
        let tw = iw - 108.0;
        let mid_y = cy + 11.0;
        let r = ratio.clamp(0.0, 1.0);
        let d = detent.clamp(0.0, 1.0);
        let thumb_w = 5.0;
        let thumb_h = 13.0;
        let thumb_x = tx + r * (tw - thumb_w);
        // Subtle detent notch tick on rail
        let dx = tx + d * (tw - thumb_w) + thumb_w * 0.5;
        b.raw_line(dx, mid_y - 3.5, dx, mid_y + 3.5, pal.hairline, 1.0, false, 0.0);
        // Rail + active fill segment
        b.raw_line(tx, mid_y, tx + tw, mid_y, pal.hairline, 1.0, false, 0.0);
        b.raw_line(tx, mid_y, thumb_x, mid_y, pal.ink, 1.0, false, 0.0);
        // Sharp frosted rectangular thumb
        let th_fill = if pal.is_dark { BpUiColor::srgb(88, 96, 108, 0.92) } else { BpUiColor::srgb(252, 250, 246, 0.94) };
        b.raw_rect(thumb_x, mid_y - thumb_h * 0.5, thumb_w, thumb_h, th_fill, pal.ink, 1.0);
        b.raw_text(val_txt, ix + iw - 40.0, cy + 5.0, 40.0, 14.0, BP_FONT_MONO_REG, 10.0, pal.ink, 0.2, BP_UI_FLAG_TEXT_RIGHT);
        b.hit(action, tx, cy, tw, 22.0);
        cy += 24.0;
    };

    draw_slider("SCALE", &format!("{:.2}", state.fx_scale), (state.fx_scale - 0.25) / 1.75, (0.75 - 0.25) / 1.75, HitAction::DragScale);
    draw_slider("DENSITY", &format!("{:.0}", state.fx_density), (state.fx_density - 16.0) / 112.0, (64.0 - 16.0) / 112.0, HitAction::DragDensity);
    draw_slider("SPEED", &format!("{:.1}", state.fx_speed), (state.fx_speed - 0.25) / 2.25, (1.0 - 0.25) / 2.25, HitAction::DragSpeed);
    draw_slider("GRAIN", &format!("{:.0}", state.fx_grain), state.fx_grain / 40.0, 16.0 / 40.0, HitAction::DragGrain);
    if state.post_crt {
        draw_slider("CRT", &format!("{:.0}", state.fx_crt * 100.0), state.fx_crt, 0.35, HitAction::DragCrt);
    }
    if state.post_chroma {
        draw_slider("CHROMA", &format!("{:.0}", state.fx_chroma * 100.0), state.fx_chroma, 0.25, HitAction::DragChroma);
    }
    cy += 8.0;

    // Human-readable Palettes row: ORIG | 1-BIT | GB | CGA | PICO-8
    let pw = iw / ALL_FX_PALETTES.len() as f32;
    b.raw_rect(ix, cy, iw, 22.0, BpUiColor::clear(), pal.hairline, 1.0);
    for (pi, &p) in ALL_FX_PALETTES.iter().enumerate() {
        let px = ix + pi as f32 * pw;
        let active = p == state.fx_palette;
        if active {
            b.raw_rect(px + 1.0, cy + 1.0, pw - 2.0, 20.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
            b.raw_rect(px + 6.0, cy + 9.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        if pi > 0 {
            b.raw_line(px, cy + 4.0, px, cy + 18.0, pal.hairline, 1.0, false, 0.0);
        }
        b.raw_text(
            p.label(),
            px + if active { 6.0 } else { 0.0 },
            cy + 5.5,
            pw - if active { 6.0 } else { 0.0 },
            12.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            8.5,
            if active { pal.ink } else { pal.muted },
            0.2,
            BP_UI_FLAG_TEXT_CENTER,
        );
        b.hit(HitAction::SetFxPalette(pi as u8), px, cy, pw, 22.0);
    }
    cy += 26.0;

    // Optional Bayer size selector when DITHER active
    if state.fx_mode == FxMode::Dither {
        let bayers = [2u8, 4u8, 8u8];
        let bw = iw / 3.0;
        b.raw_rect(ix, cy, iw, 20.0, BpUiColor::clear(), pal.hairline, 1.0);
        for (bi, &sz) in bayers.iter().enumerate() {
            let bx = ix + bi as f32 * bw;
            let active = state.fx_bayer == sz;
            if active {
                b.raw_rect(bx + 1.0, cy + 1.0, bw - 2.0, 18.0, pal.ink.with_alpha(0.09), BpUiColor::clear(), 0.0);
            }
            if bi > 0 {
                b.raw_line(bx, cy + 4.0, bx, cy + 16.0, pal.hairline, 1.0, false, 0.0);
            }
            let txt = format!("BAYER {sz}x{sz}");
            b.raw_text(&txt, bx, cy + 4.5, bw, 12.0, BP_FONT_MONO_REG, 8.5, if active { pal.ink } else { pal.muted }, 0.25, BP_UI_FLAG_TEXT_CENTER);
            b.hit(HitAction::SetFxBayer(sz), bx, cy, bw, 20.0);
        }
        cy += 26.0;
    } else {
        cy += 2.0;
    }

    // Separate Primary Modes bar: CLEAN | ASCII | HALFTONE | DITHER | QUANT
    let primaries = [
        (FxMode::Clean, 0u8),
        (FxMode::Ascii, 1u8),
        (FxMode::Halftone, 2u8),
        (FxMode::Dither, 3u8),
        (FxMode::Quantize, 4u8),
    ];
    let mw = iw / primaries.len() as f32;
    b.raw_rect(ix, cy, iw, 26.0, BpUiColor::clear(), pal.hairline, 1.0);
    for (mi, &(mode, code)) in primaries.iter().enumerate() {
        let mx = ix + mi as f32 * mw;
        let active = state.fx_mode == mode;
        if active {
            b.raw_rect(mx + 1.0, cy + 1.0, mw - 2.0, 24.0, pal.ink.with_alpha(0.09), BpUiColor::clear(), 0.0);
            b.raw_rect(mx + 4.0, cy + 11.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        if mi > 0 {
            b.raw_line(mx, cy + 5.0, mx, cy + 21.0, pal.hairline, snap_hairline_pt(1.0, b.scale), false, 0.0);
        }
        b.raw_text(
            mode.short_label(),
            mx + if active { 11.0 } else { 0.0 },
            cy + 7.5,
            mw - if active { 13.0 } else { 0.0 },
            12.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            8.5,
            if active { pal.ink } else { pal.muted },
            0.2,
            BP_UI_FLAG_TEXT_CENTER,
        );
        b.hit(HitAction::SetFxMode(code), mx, cy, mw, 26.0);
    }
    cy += 32.0;

    // Separate Stackable Post-FX toggles row: CRT | CHROMA | GRAIN | SPLIT
    let posts = [
        ("CRT", state.post_crt, HitAction::TogglePostCrt),
        ("CHROMA", state.post_chroma, HitAction::TogglePostChroma),
        ("GRAIN", state.post_grain, HitAction::TogglePostGrain),
        ("SPLIT", state.split_enabled, HitAction::ToggleSplit),
    ];
    let pgap = 6.0;
    let tw = (iw - pgap * 3.0) / 4.0;
    for (ti, &(lbl, on, act)) in posts.iter().enumerate() {
        let tx = ix + ti as f32 * (tw + pgap);
        b.raw_rect(
            tx,
            cy,
            tw,
            22.0,
            if on { pal.ink.with_alpha(0.09) } else { BpUiColor::clear() },
            if on { pal.ink.with_alpha(0.45) } else { pal.hairline },
            1.0,
        );
        if on {
            b.raw_rect(tx + 7.0, cy + 9.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        b.raw_text(
            lbl,
            tx + if on { 7.0 } else { 0.0 },
            cy + 5.5,
            tw - if on { 7.0 } else { 0.0 },
            12.0,
            if on { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            8.5,
            if on { pal.ink } else { pal.muted },
            0.2,
            BP_UI_FLAG_TEXT_CENTER,
        );
        b.hit(act, tx, cy, tw, 22.0);
    }
}

fn draw_library_masonry(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    let mut bg = elem_fixed(UiBuilder::hash("lib_bg", 0), BP_DIR_COL, vw, vh);
    bg.style.kind = BP_UI_CMD_RECT;
    bg.style.bg = pal.ground;
    b.open(&bg);
    b.close();

    let visible = state.filtered_indices();
    let gap = 10.0;
    let cols = 4usize;
    let col_w = (vw - gap * (cols as f32 - 1.0)) / cols as f32;
    let scroll_y = if state.scroll_y.is_finite() { state.scroll_y } else { 0.0 };
    let mut col_y = [LIBRARY_TOP_INSET - scroll_y; 4];

    b.cur_z = 1;
    for (pos, &idx) in visible.iter().enumerate() {
        let col = pos % cols;
        let item = &state.items[idx];
        let hr = if item.height_ratio.is_finite() { item.height_ratio.clamp(0.58, 1.25) } else { 0.78 };
        let tile_h = (col_w * hr).round();
        let x = col as f32 * (col_w + gap);
        let y = col_y[col];
        col_y[col] += tile_h + gap;

        // Virtualized scroll culling: emit GPU commands only for visible tiles!
        if y + tile_h < -24.0 || y > vh + 24.0 {
            continue;
        }

        let sharp_a = if item.sharp_alpha.is_finite() { item.sharp_alpha.clamp(0.0, 1.0) } else { 1.0 };
        let has_lqip = item.lqip_image_id > 0 && sharp_a < 0.999;
        // LQIP -> 480x270 sharp optical crossfade emitted as Clay floating z=1 elements (strictly BELOW blur capture z=2!)
        if has_lqip {
            let mut lq = elem_floating(UiBuilder::hash("tile_lq", idx as u32), x, y, col_w, tile_h, false, 1, true);
            lq.style.kind = BP_UI_CMD_IMAGE;
            lq.style.flags = BP_UI_FLAG_IMAGE_COVER;
            lq.style.image_id = item.lqip_image_id;
            lq.style.opacity = 1.0;
            b.open(&lq);
            b.close();
        }
        if item.thumb_image_id > 0 {
            if sharp_a > 0.001 {
                let mut im = elem_floating(UiBuilder::hash("tile_im", idx as u32), x, y, col_w, tile_h, false, 1, true);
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
            let mut ph = elem_floating(UiBuilder::hash("tile_ph", idx as u32), x, y, col_w, tile_h, false, 1, true);
            ph.style.kind = BP_UI_CMD_RECT;
            ph.style.bg = shade;
            ph.style.border_or_bg2 = pal.hairline;
            ph.style.border_w = 1.0;
            b.open(&ph);
            b.close();
            b.raw_text(&item.title, x + 12.0, y + tile_h * 0.5 - 6.0, col_w - 24.0, 14.0, BP_FONT_SANS_SEMI, 10.5, pal.ink, 0.35, BP_UI_FLAG_TEXT_CENTER);
        }
        b.hit(HitAction::SelectItem(idx), x, y, col_w, tile_h);
    }
}

fn draw_library_overlays(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    // Re-walk visible tiles to emit floating selected/hovered corner ticks & double-framed `[ ▶ APPLY | FX ]` badge
    let visible = state.filtered_indices();
    let gap = 10.0;
    let cols = 4usize;
    let col_w = (vw - gap * (cols as f32 - 1.0)) / cols as f32;
    let scroll_y = if state.scroll_y.is_finite() { state.scroll_y } else { 0.0 };
    let mut col_y = [LIBRARY_TOP_INSET - scroll_y; 4];

    b.cur_z = 8; // strictly BELOW Filter Blade (z=14) and Top Command Blade (z=20)!
    for (pos, &idx) in visible.iter().enumerate() {
        let col = pos % cols;
        let item = &state.items[idx];
        let hr = if item.height_ratio.is_finite() { item.height_ratio.clamp(0.58, 1.25) } else { 0.78 };
        let tile_h = (col_w * hr).round();
        let x = col as f32 * (col_w + gap);
        let y = col_y[col];
        col_y[col] += tile_h + gap;
        if y + tile_h < -24.0 || y > vh + 24.0 {
            continue;
        }
        let selected = idx == state.selected_idx || state.hovered_idx == Some(idx);
        if selected {
            let tick_c = if pal.is_dark { BpUiColor::srgb(234, 236, 239, 0.85) } else { BpUiColor::srgb(24, 30, 26, 0.85) };
            b.raw_ticks(x, y, col_w, tile_h, tick_c, 6.5, 1.0, false);

            // Centered sharp double-framed translucent frosted badge `[ ▶ APPLY | FX ]`
            let bw = 118.0;
            let bh = 118.0;
            let bx = x + (col_w - bw) * 0.5;
            let by = y + (tile_h - bh) * 0.5;
            let badge_fill = pal.glass_fill.with_alpha(0.68);
            let badge_border = if pal.is_dark { BpUiColor::srgb(234, 236, 239, 0.78) } else { BpUiColor::srgb(255, 255, 255, 0.90) };
            b.raw_glass(bx, by, bw, bh, badge_fill, badge_border, 1.0, pal.grain_alpha, 0.45, 0.16, true);
            b.raw_rect(bx + bw - 18.0, by + 13.0, 7.0, 7.0, pal.accent, BpUiColor::clear(), 0.0);
            b.raw_text("▶ APPLY", bx + 12.0, by + bh * 0.5 - 6.0, 56.0, 14.0, BP_FONT_SANS_SEMI, 9.5, pal.ink, 0.25, BP_UI_FLAG_TEXT_CENTER);
            b.raw_line(bx + 73.0, by + bh * 0.5 - 6.0, bx + 73.0, by + bh * 0.5 + 6.0, pal.ink.with_alpha(0.75), 1.0, false, 0.0);
            b.raw_text("FX", bx + 77.0, by + bh * 0.5 - 6.0, 28.0, 14.0, BP_FONT_SANS_SEMI, 9.5, pal.ink, 0.25, BP_UI_FLAG_TEXT_CENTER);
            b.hit(HitAction::ApplyItem(idx), bx, by, 72.0, bh);
            b.hit(HitAction::OpenItemStudio(idx), bx + 72.0, by, bw - 72.0, bh);
        }
    }

    // Optional compact Search / Import blades floating cleanly above Filter Blade
    let fw = FILTER_BLADE_W.min(vw - 48.0).max(320.0);
    let fx = (vw - fw) * 0.5;
    let fy = vh - 24.0 - FILTER_BLADE_H;

    b.cur_z = 16;
    if state.search_open {
        let sy = fy - 48.0;
        b.raw_glass(fx + 40.0, sy, fw - 80.0, 38.0, pal.glass_fill, pal.hairline, 1.0, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
        b.raw_ticks(fx + 40.0, sy, fw - 80.0, 38.0, pal.tick_ink, 5.0, 1.0, false);
        let q = if state.query.is_empty() { "SEARCH CATALOG... (ESC CLOSE)" } else { &state.query };
        b.raw_text(q, fx + 56.0, sy + 12.0, fw - 112.0, 16.0, BP_FONT_MONO_REG, 10.0, if state.query.is_empty() { pal.muted } else { pal.ink }, 0.3, 0);
        b.hit(HitAction::FocusSearch, fx + 40.0, sy, fw - 80.0, 38.0);
    }
    if state.import_open {
        let iy = fy - if state.search_open { 96.0 } else { 48.0 };
        b.raw_glass(fx, iy, fw, 38.0, pal.glass_fill, pal.hairline, 1.0, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
        b.raw_ticks(fx, iy, fw, 38.0, pal.tick_ink, 5.0, 1.0, false);
        let p = if state.import_path.is_empty() { "DROP MEDIA OR TYPE PATH... (ESC CLOSE)" } else { &state.import_path };
        b.raw_text(p, fx + 14.0, iy + 12.0, fw - 28.0, 16.0, BP_FONT_MONO_REG, 9.5, if state.import_path.is_empty() { pal.muted } else { pal.ink }, 0.25, 0);
        b.hit(HitAction::FocusImport, fx, iy, fw, 38.0);
    }

    // Bottom-center compact 560px Filter Blade matching 02-library-celadon.jpg
    let mut fb = elem_floating(UiBuilder::hash("flt_blade", 0), fx, fy, fw, FILTER_BLADE_H, false, 14, false);
    fb.style.kind = BP_UI_CMD_GLASS;
    fb.style.flags = BP_UI_FLAG_TICKS_EXT;
    fb.style.bg = pal.glass_fill;
    fb.style.border_or_bg2 = pal.hairline;
    fb.style.border_w = 1.0;
    fb.style.grain_alpha = pal.grain_alpha;
    fb.style.rim_alpha = pal.rim_alpha;
    fb.style.shadow_alpha = pal.shadow_alpha;
    fb.style.tick_arm = 5.5;
    b.open(&fb);
    b.close();

    b.cur_z = 15;
    let tabs = [
        ("ALL", FilterTab::All, 0u8, 60.0),
        ("SHADERS", FilterTab::Shaders, 1u8, 82.0),
        ("VIDEO", FilterTab::Video, 2u8, 66.0),
        ("IMAGES", FilterTab::Images, 3u8, 72.0),
        ("SCENES", FilterTab::Scenes, 4u8, 72.0),
    ];
    let mut tx = fx + 10.0;
    let active_fill = if pal.is_dark { pal.ink.with_alpha(0.14) } else { BpUiColor::srgb(255, 255, 255, 0.72) };
    let max_tabs_x = fx + fw - 142.0;
    for &(lbl, ft, code, tw) in &tabs {
        if tx + tw > max_tabs_x && fw < 490.0 {
            continue;
        }
        let active = state.filter == ft;
        if active {
            b.raw_rect(tx, fy + 7.0, tw, 26.0, active_fill, pal.hairline, 1.0);
            b.raw_rect(tx + 9.0, fy + 17.5, 5.0, 5.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        b.raw_text(
            lbl,
            tx + if active { 10.0 } else { 0.0 },
            fy + 13.5,
            tw - if active { 10.0 } else { 0.0 },
            14.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED },
            10.0,
            if active { pal.ink } else { pal.muted },
            0.35,
            BP_UI_FLAG_TEXT_CENTER,
        );
        b.hit(HitAction::SetFilter(code), tx, fy, tw, FILTER_BLADE_H);
        tx += tw + 4.0;
    }

    // Compact divider + crisp geometric Bauhaus magnifier + `[ + IMPORT ]`
    let div_x = tx + 6.0;
    b.raw_line(div_x, fy + 10.0, div_x, fy + 30.0, pal.hairline, snap_hairline_pt(1.0, b.scale), false, 0.0);
    let mag_x = div_x + 12.0;
    let mag_y = fy + 14.0;
    b.raw_rect(mag_x, mag_y, 8.0, 8.0, BpUiColor::clear(), pal.ink, 1.0);
    // Crisp 45-degree diagonal handle built from pixel-snapped square steps (parity across Metal + D3D11).
    let step_s = snap_hairline_pt(2.0, b.scale);
    for s in 0..5 {
        let d = s as f32 * 0.75;
        b.raw_rect(mag_x + 7.5 + d, mag_y + 7.5 + d, step_s, step_s, pal.ink, BpUiColor::clear(), 0.0);
    }
    b.hit(HitAction::ToggleSearch, div_x + 4.0, fy + 6.0, 28.0, 28.0);
    let imp_x = div_x + 34.0;
    let imp_w = (fx + fw - imp_x - 10.0).max(76.0);
    b.raw_rect(imp_x, fy + 7.0, imp_w, 26.0, BpUiColor::srgb(255, 255, 255, 0.25), pal.hairline, 1.0);
    b.raw_text("+ IMPORT", imp_x, fy + 13.5, imp_w, 14.0, BP_FONT_SANS_SEMI, 10.0, pal.ink, 0.35, BP_UI_FLAG_TEXT_CENTER);
    b.hit(HitAction::ToggleImport, imp_x, fy + 6.0, imp_w, 28.0);
}

fn draw_displays_backdrop(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    // Render live wallpaper in Layer 0 so BP_UI_CMD_BLUR_CAPTURE produces real blurred glass backdrop!
    draw_studio_canvas(state, b, pal, vw, vh);
}

fn draw_displays_overlays(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32) {
    // Full-screen soft blurred wallpaper veil at z=3 (strictly ABOVE blur capture z=2, BELOW slabs z=12!)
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

    // Subtle blueprint drafting grid + fine '+' registration crosses (z=5: strictly BELOW slabs z=12!)
    b.cur_z = 5;
    let gx_step = (vw / 10.0).max(110.0);
    let gy_step = (vh / 6.0).max(110.0);
    let grid_c = pal.hairline.with_alpha(0.32);
    let mut gx = gx_step;
    while gx < vw {
        b.raw_line(gx, 0.0, gx, vh, grid_c, 1.0, false, 0.0);
        gx += gx_step;
    }
    let mut gy = gy_step;
    while gy < vh {
        b.raw_line(0.0, gy, vw, gy, grid_c, 1.0, false, 0.0);
        gy += gy_step;
    }
    let mut cx = gx_step;
    while cx < vw {
        let mut cy = gy_step;
        while cy < vh {
            b.raw_line(cx - 4.0, cy, cx + 4.0, cy, pal.muted.with_alpha(0.45), 1.0, false, 0.0);
            b.raw_line(cx, cy - 4.0, cx, cy + 4.0, pal.muted.with_alpha(0.45), 1.0, false, 0.0);
            cy += gy_step;
        }
        cx += gx_step;
    }

    // Centered pair of sharp 0px frosted glass slabs (responsive width on narrow windows)
    let gap = 24.0;
    let slab_w = 436.0f32.min(((vw - 48.0 - gap) * 0.5).max(260.0));
    let slab_h = 416.0f32.min((vh - CMD_BLADE_TOP - CMD_BLADE_H - 36.0).max(300.0));
    let total_w = slab_w * 2.0 + gap;
    let sx = ((vw - total_w) * 0.5).max(12.0);
    let sy = (CMD_BLADE_TOP + CMD_BLADE_H + ((vh - CMD_BLADE_TOP - CMD_BLADE_H - slab_h) * 0.45).max(20.0)).max(CMD_BLADE_TOP + CMD_BLADE_H + 12.0);

    // Left slab: DISPLAYS / TOPOLOGY
    let mut ls = elem_floating(UiBuilder::hash("disp_left", 0), sx, sy, slab_w, slab_h, false, 12, false);
    ls.style.kind = BP_UI_CMD_GLASS;
    ls.style.flags = BP_UI_FLAG_TICKS_EXT;
    ls.style.bg = pal.glass_fill;
    ls.style.border_or_bg2 = pal.hairline;
    ls.style.border_w = 1.0;
    ls.style.grain_alpha = pal.grain_alpha;
    ls.style.rim_alpha = pal.rim_alpha;
    ls.style.shadow_alpha = pal.shadow_alpha;
    ls.style.tick_arm = 5.5;
    b.open(&ls);
    b.close();

    b.cur_z = 13;
    let lx = sx + 22.0;
    let lw = slab_w - 44.0;
    b.raw_text("DISPLAYS / TOPOLOGY", lx, sy + 18.0, lw, 16.0, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.4, 0);

    // Proportional multi-monitor architectural wireframe with live mini-preview!
    draw_monitor_wireframe(state, b, pal, lx, sy + 46.0, lw, 138.0);

    let mut ry = sy + 194.0;
    b.raw_line(lx, ry, lx + lw, ry, pal.hairline, snap_hairline_pt(1.0, b.scale), false, 0.0);
    ry += 14.0;

    // Segmented rows (supports 1/2/3+ monitors dynamically!)
    let mut target_opts: Vec<(String, bool, HitAction)> = state
        .monitors
        .iter()
        .enumerate()
        .take(4)
        .map(|(i, m)| (format!("D{}", i + 1), state.target_display == m.id, HitAction::SelectMonitor(i)))
        .collect();
    target_opts.push(("ALL".to_string(), state.target_display == "all", HitAction::TargetAll));
    let target_refs: Vec<(&str, bool, HitAction)> = target_opts.iter().map(|(l, on, a)| (l.as_str(), *on, *a)).collect();
    draw_seg_row(b, pal, lx, ry, lw, "TARGET:", &target_refs);
    ry += 30.0;
    draw_seg_row(b, pal, lx, ry, lw, "FIT:", &[
        ("FILL", state.fit_mode == FitMode::Fill, HitAction::SetFit(0)),
        ("FIT", state.fit_mode == FitMode::Fit, HitAction::SetFit(1)),
        ("STRETCH", state.fit_mode == FitMode::Stretch, HitAction::SetFit(2)),
    ]);
    ry += 30.0;
    draw_seg_row(b, pal, lx, ry, lw, "RENDER SCALE:", &[
        ("0.50", state.render_scale <= 0.62, HitAction::SetRenderScale(0)),
        ("0.75", state.render_scale > 0.62 && state.render_scale <= 0.87, HitAction::SetRenderScale(1)),
        ("1.00", state.render_scale > 0.87, HitAction::SetRenderScale(2)),
    ]);
    ry += 30.0;
    draw_seg_row(b, pal, lx, ry, lw, "FPS:", &[
        ("30", state.fps_limit <= 30, HitAction::SetFps(30)),
        ("60", state.fps_limit > 30, HitAction::SetFps(60)),
    ]);
    ry += 30.0;

    let half_w = (lw - 8.0) * 0.5;
    for &(lbl, on, act, ox) in &[
        ("PAUSE FULLSCREEN", state.pause_fullscreen, HitAction::TogglePauseFs, lx),
        ("PAUSE BATTERY", state.pause_battery, HitAction::TogglePauseBat, lx + half_w + 8.0),
    ] {
        b.raw_rect(ox, ry, half_w, 22.0, if on { pal.ink.with_alpha(0.08) } else { BpUiColor::clear() }, pal.hairline, 1.0);
        if on { b.raw_rect(ox + 6.0, ry + 9.0, 4.0, 4.0, pal.accent, BpUiColor::clear(), 0.0); }
        b.raw_text(lbl, ox + 6.0, ry + 5.5, half_w - 8.0, 12.0, BP_FONT_MONO_REG, 8.5, if on { pal.ink } else { pal.muted }, 0.25, BP_UI_FLAG_TEXT_CENTER);
        b.hit(act, ox, ry, half_w, 22.0);
    }

    let tele = format!("ABI V3 · {:.1} MB · GPU {:.1} MS", state.daemon_rss_mb, state.daemon_gpu_ms);
    b.raw_line(lx, sy + slab_h - 56.0, lx + lw, sy + slab_h - 56.0, pal.hairline, snap_hairline_pt(1.0, b.scale), false, 0.0);
    b.raw_text(&tele, lx, sy + slab_h - 39.0, lw, 14.0, BP_FONT_MONO_REG, 9.0, pal.muted, 0.35, 0);

    // Right slab: APPEARANCE / THEMES
    let rx = sx + slab_w + gap;
    let mut rs = elem_floating(UiBuilder::hash("disp_right", 0), rx, sy, slab_w, slab_h, false, 12, false);
    rs.style.kind = BP_UI_CMD_GLASS;
    rs.style.flags = BP_UI_FLAG_TICKS_EXT;
    rs.style.bg = pal.glass_fill;
    rs.style.border_or_bg2 = pal.hairline;
    rs.style.border_w = 1.0;
    rs.style.grain_alpha = pal.grain_alpha;
    rs.style.rim_alpha = pal.rim_alpha;
    rs.style.shadow_alpha = pal.shadow_alpha;
    rs.style.tick_arm = 5.5;
    b.open(&rs);
    b.close();

    let tx = rx + 22.0;
    let tw = slab_w - 44.0;
    b.raw_text("APPEARANCE / THEMES", tx, sy + 18.0, tw, 16.0, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.4, 0);

    let mut ty = sy + 52.0;
    for (ti, &tid) in ALL_THEMES.iter().enumerate() {
        let tp = theme_palette(tid);
        let active = tid == pal.id;
        b.raw_rect(
            tx,
            ty,
            tw,
            48.0,
            if active { pal.accent.with_alpha(0.08) } else { pal.ground.with_alpha(0.18) },
            if active { pal.accent } else { pal.hairline },
            if active { 1.5 } else { 1.0 },
        );
        // 3-swatch miniature Bauhaus square strip
        b.raw_rect(tx + 12.0, ty + 13.0, 20.0, 22.0, tp.swatch_0, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 32.0, ty + 13.0, 20.0, 22.0, tp.swatch_1, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 52.0, ty + 13.0, 20.0, 22.0, tp.swatch_2, BpUiColor::clear(), 0.0);
        b.raw_rect(tx + 12.0, ty + 13.0, 60.0, 22.0, BpUiColor::clear(), pal.ink.with_alpha(0.28), 1.0);

        b.raw_text(tp.index_tag, tx + 88.0, ty + 17.5, 24.0, 14.0, BP_FONT_MONO_REG, 10.5, if active { pal.ink } else { pal.muted }, 0.3, 0);
        b.raw_text(tp.display_name, tx + 114.0, ty + 17.5, 200.0, 14.0, if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG }, 10.5, pal.ink, 0.3, 0);
        if active {
            b.raw_text("ACTIVE", tx + tw - 70.0, ty + 18.0, 56.0, 12.0, BP_FONT_SANS_BOLD, 9.5, pal.accent, 0.4, BP_UI_FLAG_TEXT_RIGHT);
        }
        b.hit(HitAction::ThemeSwatch(ti), tx, ty, tw, 48.0);
        ty += 58.0;
    }

    let ay = sy + slab_h - 46.0;
    b.raw_line(tx, ay - 10.0, tx + tw, ay - 10.0, pal.hairline, 1.0, false, 0.0);
    b.raw_text("AUTO ADAPT TO WALLPAPER:", tx, ay + 7.0, 240.0, 14.0, BP_FONT_MONO_REG, 9.5, pal.muted, 0.3, 0);
    let sw_x = tx + tw - 92.0;
    b.raw_rect(sw_x, ay + 2.0, 92.0, 24.0, BpUiColor::clear(), pal.hairline, 1.0);
    if state.auto_adapt {
        b.raw_rect(sw_x, ay + 2.0, 46.0, 24.0, pal.accent, BpUiColor::clear(), 0.0);
    } else {
        b.raw_rect(sw_x + 46.0, ay + 2.0, 46.0, 24.0, pal.ink.with_alpha(0.08), BpUiColor::clear(), 0.0);
    }
    b.raw_line(sw_x + 46.0, ay + 2.0, sw_x + 46.0, ay + 26.0, pal.hairline, 1.0, false, 0.0);
    b.raw_text("ON", sw_x, ay + 8.0, 46.0, 12.0, BP_FONT_MONO_SEMI, 9.5, if state.auto_adapt { pal.accent_ink } else { pal.ink }, 0.25, BP_UI_FLAG_TEXT_CENTER);
    b.raw_text("OFF", sw_x + 46.0, ay + 8.0, 46.0, 12.0, BP_FONT_MONO_SEMI, 9.5, pal.ink, 0.25, BP_UI_FLAG_TEXT_CENTER);
    b.hit(HitAction::SetAutoAdapt(true), sw_x, ay + 2.0, 46.0, 24.0);
    b.hit(HitAction::SetAutoAdapt(false), sw_x + 46.0, ay + 2.0, 46.0, 24.0);
}

fn draw_monitor_wireframe(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, x: f32, y: f32, w: f32, h: f32) {
    if state.monitors.is_empty() {
        return;
    }
    let min_x = state.monitors.iter().map(|m| m.x as i64).min().unwrap_or(0) as f32;
    let min_y = state.monitors.iter().map(|m| m.y as i64).min().unwrap_or(0) as f32;
    let max_x = state.monitors.iter().map(|m| m.x as i64 + m.width as i64).max().unwrap_or(1920) as f32;
    let max_y = state.monitors.iter().map(|m| m.y as i64 + m.height as i64).max().unwrap_or(1080) as f32;
    let horizontal_span = state.monitors.windows(2).filter(|pair| pair[1].x >= pair[0].x + pair[0].width as i32).count() as f32;
    let gap_px = 180.0;
    let span_w = (max_x - min_x).max(1.0) + gap_px * horizontal_span;
    let span_h = (max_y - min_y).max(1.0);
    let draw_h = (h - 24.0).max(20.0);
    let fit = (w / span_w).min(draw_h / span_h);
    let ox = x + (w - span_w * fit) * 0.5;
    let oy = y + (draw_h - span_h * fit) * 0.5;

    let mut h_idx = 0.0f32;
    for (mi, m) in state.monitors.iter().enumerate() {
        if mi > 0 && m.x >= state.monitors[mi - 1].x + state.monitors[mi - 1].width as i32 {
            h_idx += 1.0;
        }
        let mw = ((m.width as f32 * fit).round()).max(0.0);
        let mh = ((m.height as f32 * fit).round()).max(0.0);
        let mx = (ox + ((m.x as f32 - min_x) + h_idx * gap_px) * fit).round();
        let my = (oy + (m.y as f32 - min_y) * fit).round();
        let active = state.target_display == "all" || state.target_display == m.id;
        let stroke = if active { pal.accent } else { pal.hairline };

        // Outer & inner architectural bezel frames (clamped non-negative)
        b.raw_rect(mx, my, mw, mh, BpUiColor::srgb(255, 255, 255, if active { 0.35 } else { 0.16 }), stroke, if active { 1.5 } else { 1.0 });
        if mw > 10.0 && mh > 10.0 {
            b.raw_rect(mx + 4.0, my + 4.0, (mw - 8.0).max(0.0), (mh - 8.0).max(0.0), BpUiColor::clear(), stroke.with_alpha(0.45), 1.0);
        }

        // Live wallpaper mini-preview inside active monitor!
        if active && state.hero_image_id > 0 && mw > 12.0 && mh > 12.0 {
            b.raw_image(mx + 5.0, my + 5.0, (mw - 10.0).max(0.0), (mh - 10.0).max(0.0), state.hero_image_id, 0.92, true, false);
        }

        let cap = format!(
            "D{} · {} · {}x{}{}",
            mi + 1,
            m.label,
            m.width,
            m.height,
            if active { " · ACTIVE" } else { "" }
        );
        b.raw_text(&cap, mx - 8.0, my + mh + 7.0, mw + 16.0, 12.0, BP_FONT_MONO_REG, 8.2, if active { pal.ink } else { pal.muted }, 0.2, BP_UI_FLAG_TEXT_CENTER);
        b.hit(HitAction::SelectMonitor(mi), mx, my, mw, mh);
    }
}

fn draw_seg_row(b: &mut UiBuilder, pal: &ThemePalette, x: f32, y: f32, w: f32, label: &str, opts: &[(&str, bool, HitAction)]) {
    b.raw_text(label, x, y + 6.0, 114.0, 14.0, BP_FONT_MONO_REG, 9.5, pal.muted, 0.3, 0);
    let sx = x + 124.0;
    let sw = w - 124.0;
    let ow = sw / opts.len() as f32;
    b.raw_rect(sx, y, sw, 24.0, BpUiColor::clear(), pal.hairline, 1.0);
    for (i, &(lbl, active, act)) in opts.iter().enumerate() {
        let ox = sx + i as f32 * ow;
        if active {
            b.raw_rect(ox, y, ow, 24.0, pal.accent, BpUiColor::clear(), 0.0);
        }
        if i > 0 && !active && !opts[i - 1].1 {
            b.raw_line(ox, y + 5.0, ox, y + 19.0, pal.hairline, snap_hairline_pt(1.0, b.scale), false, 0.0);
        }
        b.raw_text(
            lbl,
            ox,
            y + 6.5,
            ow,
            12.0,
            if active { BP_FONT_SANS_SEMI } else { BP_FONT_MONO_REG },
            9.5,
            if active { pal.accent_ink } else { pal.ink },
            0.25,
            BP_UI_FLAG_TEXT_CENTER,
        );
        b.hit(act, ox, y, ow, 24.0);
    }
}

fn draw_top_command_blade(state: &GuiState, b: &mut UiBuilder, pal: &ThemePalette, vw: f32) {
    let (bx, by, bw) = cmd_blade_origin(vw);
    b.cur_z = 21; // strictly ABOVE scrolled Library badges (z=8) and Filter/Search/Import (z=14..17)!
    b.raw_glass(bx, by, bw, CMD_BLADE_H, pal.glass_fill, pal.hairline, 1.0, pal.grain_alpha, pal.rim_alpha, pal.shadow_alpha, false);
    b.raw_ticks(bx, by, bw, CMD_BLADE_H, pal.tick_ink, 5.5, 1.0, false);

    // Brand block: 10x10 sharp accent square + BLOODPAPER bold grotesk
    b.raw_rect(bx + 16.0, by + 15.0, 10.0, 10.0, pal.accent, BpUiColor::clear(), 0.0);
    b.raw_text("BLOODPAPER", bx + 34.0, by + 13.0, 112.0, 16.0, BP_FONT_SANS_BOLD, 12.0, pal.ink, 0.55, 0);

    // Nav tabs: LIBRARY | STUDIO | DISPLAYS + sliding 2px underline spring
    let nav_x = bx + 178.0;
    let tabs = [
        ("LIBRARY", 0.0, 58.0, state.view == GuiView::Library, HitAction::TabLibrary),
        ("STUDIO", 72.0, 54.0, state.view == GuiView::Studio, HitAction::TabStudio),
        ("DISPLAYS", 140.0, 66.0, state.view == GuiView::Displays, HitAction::TabDisplays),
    ];
    for (ti, &(lbl, ox, tw, active, act)) in tabs.iter().enumerate() {
        b.raw_text(lbl, nav_x + ox, by + 13.5, tw, 14.0, if active { BP_FONT_SANS_SEMI } else { BP_FONT_SANS_MED }, 10.5, if active { pal.ink } else { pal.muted }, 0.4, BP_UI_FLAG_TEXT_CENTER);
        b.hit(act, nav_x + ox, by, tw, CMD_BLADE_H);
        if ti < 2 {
            let dvx = nav_x + ox + tw + 7.0;
            b.raw_line(dvx, by + 13.0, dvx, by + 27.0, pal.hairline, 1.0, false, 0.0);
        }
    }
    let ul_x = nav_x + state.motion.tab_underline_x.value;
    let ul_w = state.motion.tab_underline_w.value;
    b.raw_rect(ul_x, by + CMD_BLADE_H - 2.0, ul_w, 2.0, pal.accent, BpUiColor::clear(), 0.0);

    // Right cluster: telemetry + [ || ] + [ APPLY ] + 5 crisp 10x10 theme swatches
    let sw_start = bx + bw - 16.0 - (5.0 * 11.0 + 4.0 * 5.0);
    for (si, &tid) in ALL_THEMES.iter().enumerate() {
        let tp = theme_palette(tid);
        let sx = sw_start + si as f32 * 16.0;
        let sy = by + 14.5;
        let active = tid == pal.id;
        let sw_col = if tid.is_dark() { tp.ground } else { tp.swatch_1 };
        if active {
            b.raw_rect(sx - 2.0, sy - 2.0, 15.0, 15.0, BpUiColor::clear(), pal.ink, 1.0);
        }
        b.raw_rect(sx, sy, 11.0, 11.0, sw_col, pal.hairline, 1.0);
        b.hit(HitAction::ThemeSwatch(si), sx - 2.0, sy - 6.0, 15.0, 24.0);
    }

    b.raw_line(sw_start - 12.0, by + 11.0, sw_start - 12.0, by + 29.0, pal.hairline, 1.0, false, 0.0);

    let apply_x = sw_start - 74.0;
    b.raw_rect(apply_x, by + 8.0, 52.0, 24.0, pal.accent, BpUiColor::clear(), 0.0);
    b.raw_text("APPLY", apply_x, by + 14.0, 52.0, 14.0, BP_FONT_SANS_BOLD, 10.0, pal.accent_ink, 0.35, BP_UI_FLAG_TEXT_CENTER);
    b.hit(HitAction::Apply, apply_x, by + 6.0, 52.0, 28.0);

    let pause_x = apply_x - 32.0;
    b.raw_rect(pause_x, by + 8.0, 24.0, 24.0, BpUiColor::srgb(255, 255, 255, 0.10), pal.hairline, 1.0);
    b.raw_text(if state.daemon_paused { "▶" } else { "||" }, pause_x, by + 14.0, 24.0, 14.0, BP_FONT_MONO_SEMI, 9.5, pal.ink, 0.0, BP_UI_FLAG_TEXT_CENTER);
    b.hit(HitAction::TogglePause, pause_x, by + 6.0, 24.0, 28.0);

    let disp_tag = if state.target_display == "all" {
        "ALL".to_string()
    } else if let Some(i) = state.monitors.iter().position(|m| m.id == state.target_display) {
        format!("D{}", i + 1)
    } else {
        "D1".to_string()
    };
    let tele_txt = format!("{disp_tag} · {} FPS", state.fps_limit);
    b.raw_text(&tele_txt, pause_x - 98.0, by + 14.5, 86.0, 14.0, BP_FONT_MONO_REG, 9.5, pal.muted, 0.25, BP_UI_FLAG_TEXT_RIGHT);
}

fn draw_drop_overlay(b: &mut UiBuilder, pal: &ThemePalette, vw: f32, vh: f32, alpha: f32) {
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
    b.raw_ticks(cx, cy, cw, ch, pal.tick_ink.with_alpha(alpha), 6.0, 1.0, false);
    b.raw_text("+ DROP MEDIA TO IMPORT +", cx, cy + 25.0, cw, 16.0, BP_FONT_MONO_SEMI, 11.5, pal.ink.with_alpha(alpha), 0.7, BP_UI_FLAG_TEXT_CENTER);
}
