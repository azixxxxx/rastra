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
        let trimmed = id.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "twilight_slate" => Self::TwilightSlate,
            "morning_mist" => Self::MorningMist,
            "limestone_braun" => Self::LimestoneBraun,
            "blueprint_fog" => Self::BlueprintFog,
            "celadon_sage" => Self::CeladonSage,
            "" => Self::TwilightSlate,
            other => {
                eprintln!("rastra: unknown theme_id '{other}', falling back to twilight_slate");
                Self::TwilightSlate
            }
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
    pub control_border: BpUiColor,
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
            control_border: BpUiColor::srgb(138, 148, 162, 1.0),
            ink: BpUiColor::srgb(234, 236, 239, 1.0),
            muted: BpUiColor::srgb(164, 173, 186, 1.0),
            accent: BpUiColor::srgb(217, 95, 67, 1.0),
            accent_ink: BpUiColor::srgb(20, 22, 26, 1.0),
            accent_text: BpUiColor::srgb(252, 166, 142, 1.0),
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
            control_border: BpUiColor::srgb(122, 130, 140, 1.0),
            ink: BpUiColor::srgb(22, 24, 26, 1.0),
            muted: BpUiColor::srgb(90, 98, 106, 1.0),
            accent: BpUiColor::srgb(200, 56, 32, 1.0),
            accent_ink: BpUiColor::srgb(255, 255, 255, 1.0),
            accent_text: BpUiColor::srgb(176, 44, 24, 1.0),
            swatch_0: BpUiColor::srgb(236, 238, 240, 1.0),
            swatch_1: BpUiColor::srgb(207, 213, 218, 1.0),
            swatch_2: BpUiColor::srgb(200, 56, 32, 1.0),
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
            control_border: BpUiColor::srgb(126, 118, 106, 1.0),
            ink: BpUiColor::srgb(29, 27, 24, 1.0),
            muted: BpUiColor::srgb(104, 96, 86, 1.0),
            accent: BpUiColor::srgb(174, 80, 24, 1.0),
            accent_ink: BpUiColor::srgb(255, 255, 255, 1.0),
            accent_text: BpUiColor::srgb(148, 64, 16, 1.0),
            swatch_0: BpUiColor::srgb(232, 227, 218, 1.0),
            swatch_1: BpUiColor::srgb(190, 174, 148, 1.0),
            swatch_2: BpUiColor::srgb(174, 80, 24, 1.0),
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
            control_border: BpUiColor::srgb(104, 122, 142, 1.0),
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
            control_border: BpUiColor::srgb(108, 124, 112, 1.0),
            ink: BpUiColor::srgb(24, 32, 27, 1.0),
            muted: BpUiColor::srgb(84, 98, 88, 1.0),
            accent: BpUiColor::srgb(133, 114, 24, 1.0),
            accent_ink: BpUiColor::srgb(252, 253, 250, 1.0),
            accent_text: BpUiColor::srgb(104, 90, 20, 1.0),
            swatch_0: BpUiColor::srgb(168, 184, 170, 1.0),
            swatch_1: BpUiColor::srgb(206, 214, 200, 1.0),
            swatch_2: BpUiColor::srgb(133, 114, 24, 1.0),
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
        control_border: from.control_border.lerp(to.control_border, u),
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

fn search_pole_contrast(fg: BpUiColor, bg: BpUiColor, min_ratio: f32, target: BpUiColor) -> (BpUiColor, f32, bool) {
    let fg_solid = fg.with_alpha(1.0);
    if wcag_contrast_ratio(target, bg) < min_ratio {
        return (target, wcag_contrast_ratio(target, bg), false);
    }
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        let cand = fg_solid.lerp(target, mid).with_alpha(1.0);
        if wcag_contrast_ratio(cand, bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let best = fg_solid.lerp(target, hi).with_alpha(1.0);
    (best, hi, true)
}

/// Adjust `fg` toward white or black until it meets `min_ratio` against `bg`.
/// Uses background luminance (never blindly theme polarity) so convergence is always monotonic.
fn ensure_contrast_color(fg: BpUiColor, bg: BpUiColor, min_ratio: f32, prefer_light: bool) -> BpUiColor {
    let fg_solid = fg.with_alpha(1.0);
    if wcag_contrast_ratio(fg_solid, bg) >= min_ratio {
        return fg_solid;
    }
    let white = BpUiColor::rgba(1.0, 1.0, 1.0, 1.0);
    let black = BpUiColor::rgba(0.0, 0.0, 0.0, 1.0);
    let bg_luma = relative_luminance(bg);
    let primary_light = if bg_luma < 0.18 {
        true
    } else if bg_luma > 0.36 {
        false
    } else {
        prefer_light
    };
    let (first, second) = if primary_light { (white, black) } else { (black, white) };
    let (c1, d1, ok1) = search_pole_contrast(fg_solid, bg, min_ratio, first);
    if ok1 {
        return c1;
    }
    let (c2, _d2, ok2) = search_pole_contrast(fg_solid, bg, min_ratio, second);
    if ok2 {
        return c2;
    }
    if d1 >= wcag_contrast_ratio(c2, bg) { c1 } else { c2 }
}

/// Ensure `accent` and `accent_ink` simultaneously satisfy `accent_ink/accent >= 4.5:1`
/// without degrading `accent` contrast against dark/light glass (`>= 3.0:1`).
fn ensure_button_accent_pair(
    accent: BpUiColor,
    preferred_ink: BpUiColor,
    glass_is_dark: bool,
) -> (BpUiColor, BpUiColor) {
    let pref = preferred_ink.with_alpha(1.0);
    if wcag_contrast_ratio(pref, accent) >= 4.5 {
        return (accent, pref);
    }
    let light = BpUiColor::srgb(252, 253, 250, 1.0);
    let dark = BpUiColor::srgb(16, 18, 22, 1.0);
    let r_light = wcag_contrast_ratio(light, accent);
    let r_dark = wcag_contrast_ratio(dark, accent);
    if r_light >= 4.5 || r_dark >= 4.5 {
        return (accent, if r_light >= r_dark { light } else { dark });
    }
    // Mid-luminance dead zone (~0.18..0.22): shift accent away from glass polarity so BOTH
    // glass-vs-accent (>= 3:1) and ink-vs-accent (>= 4.5:1) strengthen simultaneously.
    if glass_is_dark {
        let nudged = ensure_contrast_color(accent, dark, 4.6, true);
        (nudged, dark)
    } else {
        let nudged = ensure_contrast_color(accent, light, 4.6, false);
        (nudged, light)
    }
}

/// Resolve active theme enforcing translucent morning-dew glass (`0.60..=0.76` normally,
/// stepping up to `0.98` only when extreme opposite-polarity wallpapers require `>= 7:1` ink
/// and `>= 4.5:1` muted contrast per `docs/DESIGN.md:44`), plus `AUTO ADAPT TO WALLPAPER`
/// hysteresis (`0.48 / 0.56`) and WCAG 1.4.11 (`>= 3:1`) UI accent/border contrast.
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
            let sp = theme_palette(selected);
            preserve_accent = Some((sp.accent, sp.accent_ink, sp.accent_text));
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
    // Enforce WCAG 1.4.11 (>= 3.0:1) on UI accents and interactive control borders.
    pal.accent = ensure_contrast_color(pal.accent, host_wp, 3.0, pal.is_dark);
    pal.accent = ensure_contrast_color(pal.accent, host_gnd, 3.0, pal.is_dark);
    let (adj_accent, adj_ink) = ensure_button_accent_pair(pal.accent, pal.accent_ink, pal.is_dark);
    pal.accent = adj_accent;
    pal.accent_ink = adj_ink;
    pal.control_border = ensure_contrast_color(pal.control_border, host_wp, 3.0, pal.is_dark);
    pal.control_border = ensure_contrast_color(pal.control_border, host_gnd, 3.0, pal.is_dark);
    let tint_alpha = if pal.is_dark { 0.24 } else { 0.14 };
    let tinted_wp = composite_over(pal.accent.with_alpha(tint_alpha), host_wp);
    let tinted_gnd = composite_over(pal.accent.with_alpha(tint_alpha), host_gnd);
    let row_inactive_wp = composite_over(pal.ground.with_alpha(0.18), host_wp);
    let row_inactive_gnd = composite_over(pal.ground.with_alpha(0.18), host_gnd);
    pal.ink = ensure_contrast_color(pal.ink, tinted_wp, 4.5, pal.is_dark);
    pal.ink = ensure_contrast_color(pal.ink, tinted_gnd, 4.5, pal.is_dark);
    pal.muted = ensure_contrast_color(pal.muted, row_inactive_wp, 4.5, pal.is_dark);
    pal.muted = ensure_contrast_color(pal.muted, row_inactive_gnd, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, host_wp, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, host_gnd, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, tinted_wp, 4.5, pal.is_dark);
    pal.accent_text = ensure_contrast_color(pal.accent_text, tinted_gnd, 4.5, pal.is_dark);
    pal.rim_alpha = (pal.rim_alpha + opposing * 0.10).clamp(0.20, 0.48);
    (pal, next_dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v231_mt14_all_5_themes_meet_wcag_aa_and_non_text_ui_contrast() {
        for &tid in &ALL_THEMES {
            let base = theme_palette(tid);
            assert_eq!(ThemeId::from_id(tid.as_id()), tid);
            assert_eq!(base.swatch_2.r, base.accent.r);
            assert_eq!(base.swatch_2.g, base.accent.g);
            assert_eq!(base.swatch_2.b, base.accent.b);

            let base_glass = composite_over(base.glass_fill, base.ground);
            assert!(
                wcag_contrast_ratio(base.accent, base_glass) >= 3.0,
                "{} base accent vs glass < 3.0: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent, base_glass)
            );
            assert!(
                wcag_contrast_ratio(base.accent_ink, base.accent) >= 4.5,
                "{} base accent_ink vs accent < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent_ink, base.accent)
            );

            for auto_adapt in [false, true] {
                for &luma in &[0.0f32, 0.05, 0.25, 0.50, 0.75, 0.95, 1.0, f32::NAN] {
                    let (rp, _) = resolve_theme_palette(tid, auto_adapt, luma, tid.is_dark());
                    let safe_luma = if luma.is_finite() { luma.clamp(0.0, 1.0) } else { 0.25 };
                    let bg_s = linear_to_srgb_channel(safe_luma);
                    let wp_bg = BpUiColor::rgba(bg_s, bg_s, bg_s, 1.0);
                    let host_wp = composite_over(rp.glass_fill, wp_bg);
                    let host_gnd = composite_over(rp.glass_fill, rp.ground);
                    let tint_a = if rp.is_dark { 0.24 } else { 0.14 };
                    let tinted_gnd = composite_over(rp.accent.with_alpha(tint_a), host_gnd);

                    assert!(
                        wcag_contrast_ratio(rp.ink, host_wp) >= 6.95
                            && wcag_contrast_ratio(rp.ink, host_gnd) >= 6.95,
                        "{} ink < 7:1 (auto={auto_adapt}, luma={luma})",
                        tid.as_id()
                    );
                    assert!(
                        wcag_contrast_ratio(rp.muted, host_wp) >= 4.45
                            && wcag_contrast_ratio(rp.muted, host_gnd) >= 4.45,
                        "{} muted < 4.5:1 (auto={auto_adapt}, luma={luma})",
                        tid.as_id()
                    );
                    assert!(
                        wcag_contrast_ratio(rp.accent, host_wp) >= 2.98
                            && wcag_contrast_ratio(rp.accent, host_gnd) >= 2.98,
                        "{} accent vs glass < 3:1 (auto={auto_adapt}, luma={luma}): wp={:.2} gnd={:.2}",
                        tid.as_id(),
                        wcag_contrast_ratio(rp.accent, host_wp),
                        wcag_contrast_ratio(rp.accent, host_gnd)
                    );
                    assert!(
                        wcag_contrast_ratio(rp.accent_ink, rp.accent) >= 4.48,
                        "{} accent_ink vs accent < 4.5:1 (auto={auto_adapt}, luma={luma}): {:.2}",
                        tid.as_id(),
                        wcag_contrast_ratio(rp.accent_ink, rp.accent)
                    );
                    assert!(
                        wcag_contrast_ratio(rp.accent_text, tinted_gnd) >= 4.45,
                        "{} accent_text vs tinted < 4.5:1 (auto={auto_adapt}, luma={luma}): {:.2}",
                        tid.as_id(),
                        wcag_contrast_ratio(rp.accent_text, tinted_gnd)
                    );
                    assert!(
                        wcag_contrast_ratio(rp.control_border, host_wp) >= 2.98
                            && wcag_contrast_ratio(rp.control_border, host_gnd) >= 2.98,
                        "{} control_border < 3:1 (auto={auto_adapt}, luma={luma})",
                        tid.as_id()
                    );
                }
            }
        }
    }

    #[test]
    fn v231_mt14_ensure_contrast_color_handles_inverted_background_polarity() {
        let dark_ink = BpUiColor::srgb(24, 24, 24, 1.0);
        let dark_bg = BpUiColor::srgb(20, 22, 26, 1.0);
        // Even with prefer_light=false, dark background must push fg light rather than black.
        let fixed = ensure_contrast_color(dark_ink, dark_bg, 7.0, false);
        assert!(
            wcag_contrast_ratio(fixed, dark_bg) >= 7.0,
            "inverted polarity failed: {:.2}",
            wcag_contrast_ratio(fixed, dark_bg)
        );
    }

    #[test]
    fn v240_mt12_all_5_themes_comprehensive_wcag_aa_audit() {
        for &tid in &ALL_THEMES {
            let base = theme_palette(tid);
            let base_glass = composite_over(base.glass_fill, base.ground);
            let base_tint_a = if base.is_dark { 0.24 } else { 0.14 };
            let base_tinted = composite_over(base.accent.with_alpha(base_tint_a), base_glass);
            let base_row_inactive = composite_over(base.ground.with_alpha(0.18), base_glass);

            assert!(
                wcag_contrast_ratio(base.ink, base.ground) >= 7.0,
                "{} base ink/ground < 7.0: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.ink, base.ground)
            );
            assert!(
                wcag_contrast_ratio(base.ink, base_glass) >= 7.0,
                "{} base ink/glass < 7.0: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.ink, base_glass)
            );
            assert!(
                wcag_contrast_ratio(base.ink, base_tinted) >= 4.5,
                "{} base ink/tinted < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.ink, base_tinted)
            );
            assert!(
                wcag_contrast_ratio(base.muted, base_glass) >= 4.5,
                "{} base muted/glass < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.muted, base_glass)
            );
            assert!(
                wcag_contrast_ratio(base.muted, base_row_inactive) >= 4.5,
                "{} base muted/row_inactive < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.muted, base_row_inactive)
            );
            assert!(
                wcag_contrast_ratio(base.accent, base_glass) >= 3.0,
                "{} base accent/glass < 3.0: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent, base_glass)
            );
            assert!(
                wcag_contrast_ratio(base.accent_ink, base.accent) >= 4.5,
                "{} base accent_ink/accent < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent_ink, base.accent)
            );
            assert!(
                wcag_contrast_ratio(base.accent_text, base_glass) >= 4.5,
                "{} base accent_text/glass < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent_text, base_glass)
            );
            assert!(
                wcag_contrast_ratio(base.accent_text, base_tinted) >= 4.5,
                "{} base accent_text/tinted < 4.5: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.accent_text, base_tinted)
            );
            assert!(
                wcag_contrast_ratio(base.control_border, base_glass) >= 3.0,
                "{} base control_border/glass < 3.0: {:.2}",
                tid.as_id(),
                wcag_contrast_ratio(base.control_border, base_glass)
            );

            for auto_adapt in [false, true] {
                for prev_dark in [false, true] {
                    for &luma in &[0.0f32, 0.05, 0.25, 0.48, 0.50, 0.52, 0.56, 0.75, 0.95, 1.0, f32::NAN] {
                        let (rp, _) = resolve_theme_palette(tid, auto_adapt, luma, prev_dark);
                        let safe_luma = if luma.is_finite() { luma.clamp(0.0, 1.0) } else { 0.25 };
                        let bg_s = linear_to_srgb_channel(safe_luma);
                        let wp_bg = BpUiColor::rgba(bg_s, bg_s, bg_s, 1.0);
                        let host_wp = composite_over(rp.glass_fill, wp_bg);
                        let host_gnd = composite_over(rp.glass_fill, rp.ground);
                        let tint_a = if rp.is_dark { 0.24 } else { 0.14 };
                        let tinted_wp = composite_over(rp.accent.with_alpha(tint_a), host_wp);
                        let tinted_gnd = composite_over(rp.accent.with_alpha(tint_a), host_gnd);
                        let applied_hov_a = if rp.is_dark { 0.22 } else { 0.14 };
                        let applied_hov_wp = composite_over(rp.accent.with_alpha(applied_hov_a), host_wp);
                        let applied_hov_gnd = composite_over(rp.accent.with_alpha(applied_hov_a), host_gnd);
                        let hover_ink_wp = composite_over(rp.ink.with_alpha(0.08), host_wp);
                        let hover_ink_gnd = composite_over(rp.ink.with_alpha(0.08), host_gnd);
                        let row_wp = composite_over(rp.ground.with_alpha(0.18), host_wp);
                        let row_gnd = composite_over(rp.ground.with_alpha(0.18), host_gnd);

                        assert!(
                            wcag_contrast_ratio(rp.ground, rp.ink) >= 7.0,
                            "{} OFF pill ground/ink < 7.0 (auto={auto_adapt}, prev={prev_dark}, luma={luma}): {:.2}",
                            tid.as_id(),
                            wcag_contrast_ratio(rp.ground, rp.ink)
                        );
                        assert!(
                            wcag_contrast_ratio(rp.ink, tinted_wp) >= 4.48
                                && wcag_contrast_ratio(rp.ink, tinted_gnd) >= 4.48,
                            "{} ink/tinted < 4.5 (auto={auto_adapt}, prev={prev_dark}, luma={luma}): wp={:.2} gnd={:.2}",
                            tid.as_id(),
                            wcag_contrast_ratio(rp.ink, tinted_wp),
                            wcag_contrast_ratio(rp.ink, tinted_gnd)
                        );
                        assert!(
                            wcag_contrast_ratio(rp.ink, hover_ink_wp) >= 4.5
                                && wcag_contrast_ratio(rp.ink, hover_ink_gnd) >= 4.5,
                            "{} ink/hover_ink_008 < 4.5 (auto={auto_adapt}, prev={prev_dark}, luma={luma}): wp={:.2} gnd={:.2}",
                            tid.as_id(),
                            wcag_contrast_ratio(rp.ink, hover_ink_wp),
                            wcag_contrast_ratio(rp.ink, hover_ink_gnd)
                        );
                        assert!(
                            wcag_contrast_ratio(rp.muted, row_wp) >= 4.48
                                && wcag_contrast_ratio(rp.muted, row_gnd) >= 4.48,
                            "{} muted/row < 4.5 (auto={auto_adapt}, prev={prev_dark}, luma={luma}): wp={:.2} gnd={:.2}",
                            tid.as_id(),
                            wcag_contrast_ratio(rp.muted, row_wp),
                            wcag_contrast_ratio(rp.muted, row_gnd)
                        );
                        assert!(
                            wcag_contrast_ratio(rp.accent_text, host_wp) >= 4.48
                                && wcag_contrast_ratio(rp.accent_text, host_gnd) >= 4.48
                                && wcag_contrast_ratio(rp.accent_text, tinted_wp) >= 4.48
                                && wcag_contrast_ratio(rp.accent_text, tinted_gnd) >= 4.48
                                && wcag_contrast_ratio(rp.accent_text, applied_hov_wp) >= 4.48
                                && wcag_contrast_ratio(rp.accent_text, applied_hov_gnd) >= 4.48,
                            "{} accent_text < 4.5 (auto={auto_adapt}, prev={prev_dark}, luma={luma}): hwp={:.2} hgnd={:.2} twp={:.2} tgnd={:.2} ahwp={:.2} ahgnd={:.2}",
                            tid.as_id(),
                            wcag_contrast_ratio(rp.accent_text, host_wp),
                            wcag_contrast_ratio(rp.accent_text, host_gnd),
                            wcag_contrast_ratio(rp.accent_text, tinted_wp),
                            wcag_contrast_ratio(rp.accent_text, tinted_gnd),
                            wcag_contrast_ratio(rp.accent_text, applied_hov_wp),
                            wcag_contrast_ratio(rp.accent_text, applied_hov_gnd)
                        );
                    }
                }
            }
        }

        // Verify unboxed Studio Swiss Index scrim contrast for both dark and light quadrants.
        for &(quad_luma, wp_rgb) in &[(0.10f32, BpUiColor::srgb(24, 28, 34, 1.0)), (0.85f32, BpUiColor::srgb(236, 238, 240, 1.0))] {
            let (pri, sec, scrim) = adaptive_index_ink(quad_luma);
            let bg = composite_over(scrim, wp_rgb);
            assert!(
                wcag_contrast_ratio(composite_over(pri, bg), bg) >= 7.0,
                "adaptive index primary ink < 7.0 at luma={quad_luma}"
            );
            assert!(
                wcag_contrast_ratio(composite_over(sec, bg), bg) >= 4.5,
                "adaptive index secondary ink < 4.5 at luma={quad_luma}"
            );
        }
    }
}
