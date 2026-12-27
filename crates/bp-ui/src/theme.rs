use crate::ffi::BpUiColor;

/// Built-in architectural themes matching `docs/DESIGN.md` (`01`..`05`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    TwilightSlate,
    MorningMist,
    LimestoneBraun,
    BlueprintFog,
    CeladonSage,
}

pub const ALL_THEMES: [ThemeId; 5] = [
    ThemeId::TwilightSlate,
    ThemeId::MorningMist,
    ThemeId::LimestoneBraun,
    ThemeId::BlueprintFog,
    ThemeId::CeladonSage,
];

impl ThemeId {
    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "morning_mist" => Self::MorningMist,
            "limestone_braun" => Self::LimestoneBraun,
            "blueprint_fog" => Self::BlueprintFog,
            "celadon_sage" => Self::CeladonSage,
            _ => Self::TwilightSlate,
        }
    }

    pub fn as_id(self) -> &'static str {
        match self {
            Self::TwilightSlate => "twilight_slate",
            Self::MorningMist => "morning_mist",
            Self::LimestoneBraun => "limestone_braun",
            Self::BlueprintFog => "blueprint_fog",
            Self::CeladonSage => "celadon_sage",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::TwilightSlate)
    }
}

/// Complete resolved theme token set for 0px Bauhaus + Morning-Dew Liquid Glass.
#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub id: ThemeId,
    pub index_tag: &'static str,
    pub display_name: &'static str,
    pub is_dark: bool,
    pub ground: BpUiColor,
    pub glass_fill: BpUiColor,
    pub hairline: BpUiColor,
    pub ink: BpUiColor,
    pub muted: BpUiColor,
    pub accent: BpUiColor,
    pub accent_ink: BpUiColor,
    pub accent_text: BpUiColor,
    pub swatch_0: BpUiColor,
    pub swatch_1: BpUiColor,
    pub swatch_2: BpUiColor,
    pub grain_alpha: f32,
    pub rim_alpha: f32,
    pub shadow_alpha: f32,
    pub tick_ink: BpUiColor,
    pub scrim_tint: BpUiColor,
}

pub fn theme_palette(id: ThemeId) -> ThemePalette {
    match id {
        ThemeId::TwilightSlate => ThemePalette {
            id,
            index_tag: "01",
            display_name: "TWILIGHT SLATE",
            is_dark: true,
            ground: BpUiColor::srgb(38, 42, 48, 1.0),
            glass_fill: BpUiColor::srgb(52, 58, 67, 0.62),
            hairline: BpUiColor::srgb(106, 114, 126, 0.52),
            ink: BpUiColor::srgb(234, 236, 239, 1.0),
            muted: BpUiColor::srgb(164, 173, 186, 1.0),
            accent: BpUiColor::srgb(198, 76, 48, 1.0),
            accent_ink: BpUiColor::srgb(255, 255, 255, 1.0),
            accent_text: BpUiColor::srgb(242, 138, 112, 1.0),
            swatch_0: BpUiColor::srgb(38, 42, 48, 1.0),
            swatch_1: BpUiColor::srgb(68, 76, 88, 1.0),
            swatch_2: BpUiColor::srgb(217, 95, 67, 1.0),
            grain_alpha: 0.030,
            rim_alpha: 0.24,
            shadow_alpha: 0.30,
            tick_ink: BpUiColor::srgb(234, 236, 239, 0.62),
            scrim_tint: BpUiColor::srgb(18, 21, 26, 0.58),
        },
        ThemeId::MorningMist => ThemePalette {
            id,
            index_tag: "02",
            display_name: "MORNING MIST",
            is_dark: false,
            ground: BpUiColor::srgb(236, 238, 240, 1.0),
            glass_fill: BpUiColor::srgb(247, 249, 250, 0.68),
            hairline: BpUiColor::srgb(168, 176, 184, 0.72),
            ink: BpUiColor::srgb(22, 24, 26, 1.0),
            muted: BpUiColor::srgb(90, 98, 106, 1.0),
            accent: BpUiColor::srgb(200, 56, 32, 1.0),
            accent_ink: BpUiColor::srgb(255, 255, 255, 1.0),
            accent_text: BpUiColor::srgb(176, 44, 24, 1.0),
            swatch_0: BpUiColor::srgb(236, 238, 240, 1.0),
            swatch_1: BpUiColor::srgb(207, 213, 218, 1.0),
            swatch_2: BpUiColor::srgb(224, 74, 47, 1.0),
            grain_alpha: 0.028,
            rim_alpha: 0.38,
            shadow_alpha: 0.14,
            tick_ink: BpUiColor::srgb(22, 24, 26, 0.52),
            scrim_tint: BpUiColor::srgb(236, 238, 240, 0.72),
        },
        ThemeId::LimestoneBraun => ThemePalette {
            id,
            index_tag: "03",
            display_name: "LIMESTONE BRAUN",
            is_dark: false,
            ground: BpUiColor::srgb(232, 227, 218, 1.0),
            glass_fill: BpUiColor::srgb(244, 239, 230, 0.72),
            hairline: BpUiColor::srgb(174, 165, 150, 0.74),
            ink: BpUiColor::srgb(29, 27, 24, 1.0),
            muted: BpUiColor::srgb(104, 96, 86, 1.0),
            accent: BpUiColor::srgb(174, 80, 24, 1.0),
            accent_ink: BpUiColor::srgb(255, 255, 255, 1.0),
            accent_text: BpUiColor::srgb(148, 64, 16, 1.0),
            swatch_0: BpUiColor::srgb(232, 227, 218, 1.0),
            swatch_1: BpUiColor::srgb(190, 174, 148, 1.0),
            swatch_2: BpUiColor::srgb(200, 100, 40, 1.0),
            grain_alpha: 0.030,
            rim_alpha: 0.42,
            shadow_alpha: 0.13,
            tick_ink: BpUiColor::srgb(29, 27, 24, 0.54),
            scrim_tint: BpUiColor::srgb(235, 229, 220, 0.76),
        },
        ThemeId::BlueprintFog => ThemePalette {
            id,
            index_tag: "04",
            display_name: "BLUEPRINT FOG",
            is_dark: false,
            ground: BpUiColor::srgb(221, 228, 236, 1.0),
            glass_fill: BpUiColor::srgb(234, 240, 246, 0.66),
            hairline: BpUiColor::srgb(144, 162, 182, 0.78),
            ink: BpUiColor::srgb(20, 29, 40, 1.0),
            muted: BpUiColor::srgb(78, 96, 116, 1.0),
            accent: BpUiColor::srgb(38, 83, 184, 1.0),
            accent_ink: BpUiColor::srgb(245, 248, 252, 1.0),
            accent_text: BpUiColor::srgb(28, 66, 156, 1.0),
            swatch_0: BpUiColor::srgb(221, 228, 236, 1.0),
            swatch_1: BpUiColor::srgb(160, 179, 204, 1.0),
            swatch_2: BpUiColor::srgb(38, 83, 184, 1.0),
            grain_alpha: 0.026,
            rim_alpha: 0.40,
            shadow_alpha: 0.12,
            tick_ink: BpUiColor::srgb(38, 83, 184, 0.52),
            scrim_tint: BpUiColor::srgb(221, 228, 236, 0.68),
        },
        ThemeId::CeladonSage => ThemePalette {
            id,
            index_tag: "05",
            display_name: "CELADON SAGE",
            is_dark: false,
            ground: BpUiColor::srgb(223, 229, 223, 1.0),
            glass_fill: BpUiColor::srgb(239, 243, 239, 0.68),
            hairline: BpUiColor::srgb(146, 160, 148, 0.74),
            ink: BpUiColor::srgb(24, 32, 27, 1.0),
            muted: BpUiColor::srgb(84, 98, 88, 1.0),
            accent: BpUiColor::srgb(184, 162, 54, 1.0),
            accent_ink: BpUiColor::srgb(24, 32, 27, 1.0),
            accent_text: BpUiColor::srgb(104, 90, 20, 1.0),
            swatch_0: BpUiColor::srgb(168, 184, 170, 1.0),
            swatch_1: BpUiColor::srgb(206, 214, 200, 1.0),
            swatch_2: BpUiColor::srgb(184, 162, 54, 1.0),
            grain_alpha: 0.028,
            rim_alpha: 0.42,
            shadow_alpha: 0.14,
            tick_ink: BpUiColor::srgb(24, 32, 27, 0.56),
            scrim_tint: BpUiColor::srgb(223, 229, 223, 0.70),
        },
    }
}

/// Linearly interpolate two palettes for the `180ms` theme crossfade.
pub fn lerp_palette(from: &ThemePalette, to: &ThemePalette, t: f32) -> ThemePalette {
    let u = t.clamp(0.0, 1.0);
    if u >= 1.0 {
        return *to;
    }
    if u <= 0.0 {
        return *from;
    }
    ThemePalette {
        id: if u >= 0.5 { to.id } else { from.id },
        index_tag: if u >= 0.5 { to.index_tag } else { from.index_tag },
        display_name: if u >= 0.5 { to.display_name } else { from.display_name },
        is_dark: if u >= 0.5 { to.is_dark } else { from.is_dark },
        ground: from.ground.lerp(to.ground, u),
        glass_fill: from.glass_fill.lerp(to.glass_fill, u),
        hairline: from.hairline.lerp(to.hairline, u),
        ink: from.ink.lerp(to.ink, u),
        muted: from.muted.lerp(to.muted, u),
        accent: from.accent.lerp(to.accent, u),
        accent_ink: from.accent_ink.lerp(to.accent_ink, u),
        accent_text: from.accent_text.lerp(to.accent_text, u),
        swatch_0: from.swatch_0.lerp(to.swatch_0, u),
        swatch_1: from.swatch_1.lerp(to.swatch_1, u),
        swatch_2: from.swatch_2.lerp(to.swatch_2, u),
        grain_alpha: from.grain_alpha + (to.grain_alpha - from.grain_alpha) * u,
        rim_alpha: from.rim_alpha + (to.rim_alpha - from.rim_alpha) * u,
        shadow_alpha: from.shadow_alpha + (to.shadow_alpha - from.shadow_alpha) * u,
        tick_ink: from.tick_ink.lerp(to.tick_ink, u),
        scrim_tint: from.scrim_tint.lerp(to.scrim_tint, u),
    }
}

/// Sample an 8x8 downsampled linear Rec.709 luminance over the full buffer or a sub-rect.
/// Averages multiple pixels per cell to prevent aliasing on halftone/dither/checkerboard art.
pub fn sample_luma_region(rgba: &[u8], w: u32, h: u32, x0: u32, y0: u32, rw: u32, rh: u32) -> f32 {
    if w == 0 || h == 0 || rw == 0 || rh == 0 || x0 >= w || y0 >= h {
        return 0.25;
    }
    let Some(needed) = (w as usize).checked_mul(h as usize).and_then(|p| p.checked_mul(4)) else {
        return 0.25;
    };
    if rgba.len() < needed {
        return 0.25;
    }
    let x_end = (x0 as u64).saturating_add(rw as u64).min(w as u64);
    let y_end = (y0 as u64).saturating_add(rh as u64).min(h as u64);
    let eff_w = x_end.saturating_sub(x0 as u64);
    let eff_h = y_end.saturating_sub(y0 as u64);
    if eff_w == 0 || eff_h == 0 {
        return 0.25;
    }
    let nx = eff_w.min(16);
    let ny = eff_h.min(16);
    let mut sum = 0.0f32;
    let mut count = 0u64;
    for gy in 0..ny {
        let cy0 = y0 as u64 + (gy * eff_h) / ny;
        let cy1 = (y0 as u64 + ((gy + 1) * eff_h) / ny).max(cy0 + 1).min(y_end);
        for gx in 0..nx {
            let cx0 = x0 as u64 + (gx * eff_w) / nx;
            let cx1 = (x0 as u64 + ((gx + 1) * eff_w) / nx).max(cx0 + 1).min(x_end);
            // Stratified up to 2x2 taps per cell to avoid single-pixel aliasing while staying fast.
            let ys = if cy1 - cy0 > 1 { [cy0, cy1 - 1] } else { [cy0, cy0] };
            let xs = if cx1 - cx0 > 1 { [cx0, cx1 - 1] } else { [cx0, cx0] };
            let yn = if cy1 - cy0 > 1 { 2 } else { 1 };
            let xn = if cx1 - cx0 > 1 { 2 } else { 1 };
            for &cy in &ys[..yn] {
                for &cx in &xs[..xn] {
                    let off = ((cy * w as u64 + cx) * 4) as usize;
                    let r = srgb_channel_to_linear(rgba[off] as f32 / 255.0);
                    let g = srgb_channel_to_linear(rgba[off + 1] as f32 / 255.0);
                    let b = srgb_channel_to_linear(rgba[off + 2] as f32 / 255.0);
                    sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    count += 1;
                }
            }
        }
    }
    if count == 0 { 0.25 } else { (sum / count as f32).clamp(0.0, 1.0) }
}

pub fn sample_luma_8x8(rgba: &[u8], w: u32, h: u32) -> f32 {
    sample_luma_region(rgba, w, h, 0, 0, w, h)
}

/// Measure bottom-left quadrant luminance so unboxed Swiss Index adapts ink cleanly.
pub fn sample_bottom_left_luma(rgba: &[u8], w: u32, h: u32) -> f32 {
    let rw = (w / 3).max(1);
    let rh = (h / 3).max(1);
    sample_luma_region(rgba, w, h, 0, h.saturating_sub(rh), rw, rh)
}

/// Pick crisp adaptive ink color for the unboxed bottom-left Swiss Index given quadrant luma.
pub fn adaptive_index_ink(quad_luma: f32) -> (BpUiColor, BpUiColor, BpUiColor) {
    if quad_luma > 0.54 {
        // Light bottom-left quadrant: dark ink + calm warm light scrim.
        (
            BpUiColor::srgb(20, 22, 26, 0.98),
            BpUiColor::srgb(58, 64, 72, 0.92),
            BpUiColor::srgb(242, 238, 232, 0.68),
        )
    } else {
        // Dark bottom-left quadrant: light ink + dense dark scrim (keeps ASCII/shader text crisp).
        (
            BpUiColor::srgb(244, 246, 249, 0.99),
            BpUiColor::srgb(204, 212, 224, 0.90),
            BpUiColor::srgb(12, 15, 20, 0.80),
        )
    }
}

/// Hysteresis (`0.48 / 0.56`) for `AUTO ADAPT TO WALLPAPER`.
pub fn auto_adapt_step(prev_dark: bool, luma: f32) -> bool {
    if luma <= 0.48 {
        return true;
    }
    if luma >= 0.56 {
        return false;
    }
    prev_dark
}

/// Physical-pixel hairline width in logical points (`1.0px` crisp on 1x, 1.25x, 1.5x, 2x).
pub fn snap_hairline_pt(px: f32, ui_scale: f32) -> f32 {
    let s = if ui_scale.is_finite() && ui_scale >= 1.0 { ui_scale } else { 1.0 };
    px.max(1.0) / s
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

pub fn relative_luminance(c: BpUiColor) -> f32 {
    0.2126 * srgb_channel_to_linear(c.r)
        + 0.7152 * srgb_channel_to_linear(c.g)
        + 0.0722 * srgb_channel_to_linear(c.b)
}

pub fn composite_over(fg: BpUiColor, bg: BpUiColor) -> BpUiColor {
    let a = fg.a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    BpUiColor::rgba(
        fg.r * a + bg.r * inv,
        fg.g * a + bg.g * inv,
        fg.b * a + bg.b * inv,
        1.0,
    )
}

pub fn wcag_contrast_ratio(fg: BpUiColor, bg: BpUiColor) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn linear_to_srgb_channel(l: f32) -> f32 {
    let x = l.clamp(0.0, 1.0);
    if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

fn ensure_contrast_color(fg: BpUiColor, bg: BpUiColor, min_ratio: f32, prefer_light: bool) -> BpUiColor {
    if wcag_contrast_ratio(fg, bg) >= min_ratio {
        return fg.with_alpha(1.0);
    }
    let target = if prefer_light {
        BpUiColor::rgba(1.0, 1.0, 1.0, 1.0)
    } else {
        BpUiColor::rgba(0.0, 0.0, 0.0, 1.0)
    };
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        let cand = fg.lerp(target, mid).with_alpha(1.0);
        if wcag_contrast_ratio(cand, bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    fg.lerp(target, hi).with_alpha(1.0)
}

/// Resolve active theme enforcing translucent morning-dew glass (`0.60..=0.76` normally,
/// stepping up to `0.98` only when extreme opposite-polarity wallpapers require `>= 7:1` ink
/// and `>= 4.5:1` muted contrast per `docs/DESIGN.md:44`), plus `AUTO ADAPT TO WALLPAPER`
/// hysteresis (`0.48 / 0.56`).
pub fn resolve_theme_palette(
    selected: ThemeId,
    auto_adapt: bool,
    wallpaper_luma: f32,
    prev_dark: bool,
) -> (ThemePalette, bool) {
    let luma = if wallpaper_luma.is_finite() { wallpaper_luma.clamp(0.0, 1.0) } else { 0.25 };
    let next_dark;
    let mut effective_id = selected;
    let mut preserve_accent = None;

    if auto_adapt {
        next_dark = auto_adapt_step(prev_dark, luma);
        if next_dark {
            if !selected.is_dark() {
                let sp = theme_palette(selected);
                preserve_accent = Some((sp.accent, sp.accent_ink, sp.accent_text));
            }
            effective_id = ThemeId::TwilightSlate;
        } else if selected.is_dark() {
            effective_id = ThemeId::MorningMist;
        }
    } else {
        next_dark = selected.is_dark();
    }

    let mut pal = theme_palette(effective_id);
    if let Some((acc, acc_ink, acc_txt)) = preserve_accent {
        pal.accent = acc;
        pal.accent_ink = acc_ink;
        pal.accent_text = acc_txt;
    }

    let opposing = if pal.is_dark {
        ((luma - 0.35) / 0.65).clamp(0.0, 1.0)
    } else {
        ((0.65 - luma) / 0.65).clamp(0.0, 1.0)
    };
    let mut tuned_alpha = (pal.glass_fill.a + opposing * 0.12).clamp(0.60, 0.76);
    let bg_s = linear_to_srgb_channel(luma);
    let wp_bg = BpUiColor::rgba(bg_s, bg_s, bg_s, 1.0);
    // Check both the theme ground and the actual wallpaper luminance backdrop.
    let meets_wcag = |a: f32| -> bool {
        let g = pal.glass_fill.with_alpha(a);
        let c_wp = composite_over(g, wp_bg);
        let c_gnd = composite_over(g, pal.ground);
        wcag_contrast_ratio(pal.ink, c_wp) >= 7.0
            && wcag_contrast_ratio(pal.muted, c_wp) >= 4.5
            && wcag_contrast_ratio(pal.ink, c_gnd) >= 7.0
            && wcag_contrast_ratio(pal.muted, c_gnd) >= 4.5
    };
    if !meets_wcag(tuned_alpha) {
        let mut lo = tuned_alpha;
        let mut hi = 0.98f32;
        for _ in 0..14 {
            let mid = (lo + hi) * 0.5;
            if meets_wcag(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        tuned_alpha = hi.min(0.98);
    }
    pal.glass_fill = pal.glass_fill.with_alpha(tuned_alpha);
    let host_wp = composite_over(pal.glass_fill, wp_bg);
    let host_gnd = composite_over(pal.glass_fill, pal.ground);
    pal.ink = ensure_contrast_color(pal.ink, host_wp, 7.0, pal.is_dark);
    pal.ink = ensure_contrast_color(pal.ink, host_gnd, 7.0, pal.is_dark);
    pal.muted = ensure_contrast_color(pal.muted, host_wp, 4.5, pal.is_dark);
    pal.muted = ensure_contrast_color(pal.muted, host_gnd, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, host_wp, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, host_gnd, 4.5, pal.is_dark);
    pal.rim_alpha = (pal.rim_alpha + opposing * 0.10).clamp(0.20, 0.48);
    (pal, next_dark)
}
