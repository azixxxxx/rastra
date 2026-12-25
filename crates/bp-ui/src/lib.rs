//! Bloodpaper `v1.0.0` GA zero-bloat `clay.h` + 120Hz Bauhaus Morning-Dew Liquid Glass UI crate.

pub mod artwork;
pub mod clay;
pub mod ffi;
pub mod motion;
pub mod state;
pub mod theme;
pub mod views;

/// Alias matching `ADR-0006` naming (`gui_motion`).
pub use motion as gui_motion;

#[cfg(bp_ui_has_presenter)]
use std::ffi::CString;
#[cfg(bp_ui_has_presenter)]
use std::path::Path;

pub use clay::{HitAction, HitRegion, UiBuilder};
pub use ffi::{BpUiCmd, BpUiColor, BpUiEvent, BpUiFrameOutput, BpUiPresenter};
pub use motion::{DetentTracker, GuiMotion, Spring, ThemeCrossfade};
pub use state::{ActiveDrag, FilterTab, FitMode, FxMode, FxPalette, GuiState, GuiView, LibraryItem, MonitorSpec};
pub use theme::{theme_palette, ThemeId, ThemePalette, ALL_THEMES};

/// Initialize the static `< 256 KiB` `clay.h` layout arena (idempotent).
pub fn init_clay(width_pt: f32, height_pt: f32) -> Result<(u32, u32), i32> {
    let rc = unsafe { ffi::bp_ui_clay_init(width_pt, height_pt, None, std::ptr::null_mut()) };
    if rc == 0 {
        Ok(unsafe { (ffi::bp_ui_clay_arena_used(), ffi::bp_ui_clay_arena_capacity()) })
    } else {
        Err(rc)
    }
}

/// Safe wrapper over native Metal (`bp_ui_metal.m`) / D3D11 (`bp_ui_d3d11.c`) GPU presenter.
#[cfg(bp_ui_has_presenter)]
pub struct Presenter {
    raw: *mut BpUiPresenter,
}

#[cfg(bp_ui_has_presenter)]
impl Presenter {
    pub fn new_headless(width_px: u32, height_px: u32, scale: f32) -> Result<Self, &'static str> {
        let raw = unsafe { ffi::bp_ui_presenter_create_headless(width_px, height_px, scale) };
        if raw.is_null() {
            Err("bp_ui_presenter_create_headless returned NULL")
        } else {
            Ok(Self { raw })
        }
    }

    pub fn new_window(width_pt: u32, height_pt: u32, title: &str) -> Result<Self, &'static str> {
        let ctitle = CString::new(title).map_err(|_| "title contains NUL byte")?;
        let raw = unsafe { ffi::bp_ui_presenter_create_window(width_pt, height_pt, ctitle.as_ptr()) };
        if raw.is_null() {
            Err("bp_ui_presenter_create_window returned NULL")
        } else {
            Ok(Self { raw })
        }
    }

    pub fn upload_image(&mut self, id: u32, rgba: &[u8], w: u32, h: u32) -> Result<(), i32> {
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if rgba.len() < expected {
            return Err(-1);
        }
        let rc = unsafe { ffi::bp_ui_presenter_upload_image(self.raw, id, rgba.as_ptr(), w, h) };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }

    pub fn free_image(&mut self, id: u32) {
        unsafe { ffi::bp_ui_presenter_free_image(self.raw, id) }
    }

    pub fn gpu_bytes(&self) -> u64 {
        unsafe { ffi::bp_ui_presenter_gpu_bytes(self.raw) }
    }

    pub fn prefers_reduced_motion() -> bool {
        unsafe { ffi::bp_ui_presenter_prefers_reduced_motion() }
    }

    pub fn render_headless_png(
        &mut self,
        frame: &BpUiFrameOutput,
        width_px: u32,
        height_px: u32,
        scale: f32,
        out_path: &Path,
    ) -> Result<(), i32> {
        let cpath = CString::new(out_path.to_str().ok_or(-1)?).map_err(|_| -1)?;
        let rc = unsafe {
            ffi::bp_ui_presenter_render_headless_png(
                self.raw,
                frame.cmds,
                frame.cmd_count,
                frame.text_buf,
                frame.text_len,
                width_px,
                height_px,
                scale,
                cpath.as_ptr(),
            )
        };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }
}

#[cfg(bp_ui_has_presenter)]
impl Drop for Presenter {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { ffi::bp_ui_presenter_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{apply_magnetic_detent, DETENT_DENSITY, DETENT_SCALE, DETENT_SPEED, DETENT_SPLIT};
    use crate::theme::{adaptive_index_ink, auto_adapt_step, composite_over, resolve_theme_palette, sample_bottom_left_luma, sample_luma_8x8, snap_hairline_pt, wcag_contrast_ratio};

    #[test]
    fn all_themes_preserve_translucent_glass_and_contrast() {
        for &t in &ALL_THEMES {
            assert_eq!(ThemeId::from_id(t.as_id()), t);
            let p = theme_palette(t);
            assert!(p.glass_fill.a <= 0.76, "{} alpha too opaque: {}", t.as_id(), p.glass_fill.a);
            assert!(wcag_contrast_ratio(p.ink, p.ground) >= 7.0);
            assert!(wcag_contrast_ratio(p.ink, composite_over(p.glass_fill, p.ground)) >= 7.0);
            for &luma in &[0.05f32, 0.50, 0.95] {
                let (rp, _) = resolve_theme_palette(t, false, luma, t.is_dark());
                assert!(rp.glass_fill.a <= 0.76, "resolved glass collapsed into cardboard");
            }
        }
    }

    #[test]
    fn auto_adapt_hysteresis_and_quadrant_ink() {
        assert!(auto_adapt_step(false, 0.48));
        assert!(!auto_adapt_step(true, 0.56));
        assert!(auto_adapt_step(true, 0.52));
        assert!(!auto_adapt_step(false, 0.52));

        let white = vec![245u8; 64 * 64 * 4];
        let black = vec![15u8; 64 * 64 * 4];
        assert!(sample_luma_8x8(&white, 64, 64) > 0.9);
        assert!(sample_luma_8x8(&black, 64, 64) < 0.1);
        let (ink_l, _, _) = adaptive_index_ink(0.82);
        let (ink_d, _, _) = adaptive_index_ink(0.18);
        assert!(ink_l.r < 0.2 && ink_d.r > 0.9);
        assert!(sample_bottom_left_luma(&black, 64, 64) < 0.1);
    }

    #[test]
    fn snap_hairline_physical_pixels() {
        assert!((snap_hairline_pt(1.0, 1.0) - 1.0).abs() < 1e-4);
        assert!((snap_hairline_pt(1.0, 2.0) - 0.5).abs() < 1e-4);
        assert!((snap_hairline_pt(1.0, 1.5) - 0.6667).abs() < 1e-3);
    }

    #[test]
    fn critically_damped_springs_and_reduced_motion() {
        let mut s = Spring::snap_fast(0.0);
        s.set_target(100.0, false);
        let mut max_v = 0.0f32;
        for _ in 0..120 {
            s.step(1.0 / 120.0, false);
            max_v = max_v.max(s.value);
        }
        assert!((s.value - 100.0).abs() < 0.1);
        assert!(max_v <= 100.5, "SNAP_FAST overshot: {max_v}");

        let mut sr = Spring::tactile_morph(0.0);
        sr.set_target(42.0, true);
        assert_eq!(sr.value, 42.0);
    }

    #[test]
    fn magnetic_detents_shift_bypass_and_single_haptic() {
        let mut dt = DetentTracker::default();
        let mut haptics = 0u32;
        let v1 = dt.snap_scale(0.77, false, || haptics += 1);
        let v2 = dt.snap_scale(0.76, false, || haptics += 1);
        assert!((v1 - DETENT_SCALE).abs() < 1e-4);
        assert!((v2 - DETENT_SCALE).abs() < 1e-4);
        assert_eq!(haptics, 1, "haptic must fire exactly once per detent entry");

        let vb = dt.snap_scale(0.76, true, || haptics += 1);
        assert!((vb - 0.76).abs() < 1e-4, "Shift must bypass detent");
        assert_eq!(haptics, 1);

        let (spd, _) = apply_magnetic_detent(1.03, false, DETENT_SPEED, 0.06, false);
        let (dns, _) = apply_magnetic_detent(65.5, false, DETENT_DENSITY, 2.8, false);
        let (spl, _) = apply_magnetic_detent(0.51, false, DETENT_SPLIT, 0.025, false);
        assert_eq!(spd, 1.0);
        assert_eq!(dns, 64.0);
        assert_eq!(spl, 0.50);
    }

    #[test]
    fn escape_closes_overlays_and_never_quits() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.search_open = true;
        s.import_open = true;
        s.handle_escape();
        assert!(!s.search_open && s.import_open && !s.quit_requested);
        s.handle_escape();
        assert!(!s.import_open && !s.quit_requested);
        s.handle_escape();
        assert!(!s.quit_requested, "Escape must NEVER quit app");
    }

    #[test]
    fn theme_crossfade_180ms_and_hover_1s_throttle() {
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, false);
        s.set_theme(ThemeId::LimestoneBraun);
        let mid = s.motion.theme_fade.current();
        assert!(!mid.is_dark || mid.ground.r < 0.8);
        s.motion.step(0.09, false);
        let p_mid = s.motion.theme_fade.progress();
        assert!(p_mid > 0.2 && p_mid < 0.99);
        for _ in 0..8 {
            s.motion.step(0.03, false);
        }
        assert!(s.motion.theme_fade.progress() >= 0.99);

        assert_eq!(s.motion.tick_hover(Some(3), 0.0), None);
        assert_eq!(s.motion.tick_hover(Some(3), 0.5), None);
        assert_eq!(s.motion.tick_hover(Some(3), 0.4), None);
        assert_eq!(s.motion.tick_hover(Some(3), 0.2), Some(3));
        assert_eq!(s.motion.tick_hover(Some(3), 0.5), None);
    }

    #[test]
    fn clay_arena_under_256k_and_all_views_emit_commands() {
        let (used, cap) = init_clay(1280.0, 760.0).expect("clay init failed");
        assert!(used <= cap && cap < 256 * 1024, "arena exceeded 256 KiB: {used}/{cap}");

        for view in [GuiView::Library, GuiView::Studio, GuiView::Displays] {
            let mut s = GuiState::new(view, ThemeId::TwilightSlate, true);
            s.split_enabled = view == GuiView::Studio;
            let (out, hits) = views::build_frame(&s, 1.0 / 60.0);
            assert!(out.cmd_count > 10, "view {:?} emitted too few cmds: {}", view, out.cmd_count);
            assert!(!hits.is_empty(), "view {:?} missing hit regions", view);
        }
    }
}
