//! Rastra `v1.1.0` GA zero-bloat `clay.h` + 120Hz Bauhaus Morning-Dew Liquid Glass UI crate.

pub mod artwork;
pub mod clay;
pub mod ffi;
pub mod motion;
pub mod state;
pub mod theme;
pub mod views;
pub mod virtual_grid;

/// Alias matching `ADR-0006` naming (`gui_motion`).
pub use motion as gui_motion;

use std::cell::Cell;
#[cfg(bp_ui_has_presenter)]
use std::ffi::CString;
use std::marker::PhantomData;
#[cfg(bp_ui_has_presenter)]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub use clay::{HitAction, HitRegion, UiBuilder};
pub use ffi::{BpUiCmd, BpUiColor, BpUiEvent, BpUiPresenter};
pub use motion::{DetentTracker, GuiMotion, Spring, ThemeCrossfade};
pub use state::{
    ActiveDrag, FilterTab, FitMode, FxMode, FxPalette, GuiState, GuiView, LibraryItem, MonitorSpec,
};
pub use theme::{theme_palette, ThemeId, ThemePalette, ALL_THEMES};
use virtual_grid::VisibleWindow;

/// Process-wide exclusivity flag guarding the static `< 256 KiB` `clay.h` arena in `bp_ui_clay.c`.
static CLAY_CONTEXT_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Error code returned when a second [`UiContext`] is requested while one already owns the global Clay arena.
pub const BP_UI_ERR_ARENA_BUSY: i32 = -8;

/// Exclusive safe owner of the process-global `clay.h` static layout arena (`P1-07`).
///
/// Only one `UiContext` may exist at a time. Building a [`Frame`] mutably borrows this context
/// until the frame is dropped after [`Presenter::present`] or [`Presenter::render_headless_png`],
/// preventing aliasing or overwritten static command/text buffers in safe Rust.
pub struct UiContext {
    arena_used: u32,
    arena_cap: u32,
    _not_sync: PhantomData<Cell<()>>,
}

impl UiContext {
    /// Acquire exclusive ownership of the global `clay.h` arena and initialize it.
    pub fn init(width_pt: f32, height_pt: f32) -> Result<Self, i32> {
        if CLAY_CONTEXT_ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(BP_UI_ERR_ARENA_BUSY);
        }
        let rc = unsafe { ffi::bp_ui_clay_init(width_pt, height_pt, None, std::ptr::null_mut()) };
        if rc != 0 {
            CLAY_CONTEXT_ACTIVE.store(false, Ordering::Release);
            return Err(rc);
        }
        let (arena_used, arena_cap) =
            unsafe { (ffi::bp_ui_clay_arena_used(), ffi::bp_ui_clay_arena_capacity()) };
        Ok(Self {
            arena_used,
            arena_cap,
            _not_sync: PhantomData,
        })
    }

    pub fn arena_used(&self) -> u32 {
        self.arena_used
    }

    pub fn arena_capacity(&self) -> u32 {
        self.arena_cap
    }

    pub fn set_pointer(&mut self, x: f32, y: f32, down: bool) {
        unsafe { ffi::bp_ui_clay_set_pointer(x, y, down) }
    }

    /// Build a lifetime-bound UI frame. The returned [`Frame`] holds `&mut self` until dropped.
    pub fn build_frame<'a>(
        &'a mut self,
        state: &GuiState,
        dt_sec: f32,
    ) -> (Frame<'a>, Vec<HitRegion>) {
        views::build_frame(self, state, dt_sec)
    }

    /// Build a lifetime-bound UI frame together with the shared Library [`VisibleWindow`].
    pub fn build_frame_with_window<'a>(
        &'a mut self,
        state: &GuiState,
        dt_sec: f32,
    ) -> (Frame<'a>, Vec<HitRegion>, VisibleWindow) {
        views::build_frame_with_window(self, state, dt_sec)
    }
}

impl Drop for UiContext {
    fn drop(&mut self) {
        CLAY_CONTEXT_ACTIVE.store(false, Ordering::Release);
    }
}

/// Safe, lifetime-bound Clay frame output (`P1-06`).
///
/// Raw pointers from `bp_ui_clay_end` are encapsulated inside this type and tied to `&'a mut UiContext`,
/// so safe Rust cannot forge dangling pointers or overwrite the static command/text buffers while
/// a `Frame` is still borrowed by [`Presenter::present`] or [`Presenter::render_headless_png`].
pub struct Frame<'a> {
    raw: ffi::BpUiFrameOutput,
    _ctx: PhantomData<&'a mut UiContext>,
}

impl<'a> Frame<'a> {
    pub(crate) fn from_raw(_ctx: &'a mut UiContext, raw: ffi::BpUiFrameOutput) -> Self {
        Self {
            raw,
            _ctx: PhantomData,
        }
    }

    pub fn cmds(&self) -> &[BpUiCmd] {
        if self.raw.cmds.is_null() || self.raw.cmd_count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.raw.cmds, self.raw.cmd_count as usize) }
        }
    }

    pub fn text_bytes(&self) -> &[u8] {
        if self.raw.text_buf.is_null() || self.raw.text_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.raw.text_buf, self.raw.text_len as usize) }
        }
    }

    pub fn cmd_count(&self) -> u32 {
        self.raw.cmd_count
    }

    pub fn text_len(&self) -> u32 {
        self.raw.text_len
    }

    pub fn arena_used_bytes(&self) -> u32 {
        self.raw.arena_used_bytes
    }

    pub fn arena_cap_bytes(&self) -> u32 {
        self.raw.arena_cap_bytes
    }
}

/// Return whether this build includes a native GPU presenter (Metal on macOS / D3D11 on Windows).
pub const fn has_native_presenter() -> bool {
    cfg!(bp_ui_has_presenter)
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

    /// Render a compiled Studio shader directly into private Metal slot `1` on macOS (zero CPU
    /// readback) and return the GPU-computed average luminance (`0.0..=1.0`).
    /// Returns `Err(-2)` on platforms without zero-readback preview so callers fall back cleanly.
    #[cfg(target_os = "macos")]
    pub fn render_preview(
        &mut self,
        shader_src: &str,
        params: &[u8],
        width: u32,
        height: u32,
        time_sec: f32,
    ) -> Result<f32, i32> {
        if shader_src.is_empty() || width == 0 || height == 0 || !time_sec.is_finite() {
            return Err(-1);
        }
        let params_ptr = if params.is_empty() {
            std::ptr::null()
        } else {
            params.as_ptr()
        };
        let mut luma = 0.0f32;
        let rc = unsafe {
            ffi::bp_ui_presenter_render_preview(
                self.raw,
                shader_src.as_ptr(),
                shader_src.len(),
                params_ptr,
                params.len(),
                width,
                height,
                time_sec,
                &mut luma,
            )
        };
        if rc == 0 {
            Ok(luma.clamp(0.0, 1.0))
        } else {
            Err(rc)
        }
    }

    /// Zero-readback Metal preview is macOS-only; other platforms return `Err(-2)` (`UNSUPPORTED`).
    #[cfg(not(target_os = "macos"))]
    pub fn render_preview(
        &mut self,
        _shader_src: &str,
        _params: &[u8],
        _width: u32,
        _height: u32,
        _time_sec: f32,
    ) -> Result<f32, i32> {
        Err(-2)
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

    pub fn present(&mut self, frame: &Frame<'_>, scale: f32) -> Result<(), i32> {
        let rc = unsafe {
            ffi::bp_ui_presenter_present(
                self.raw,
                frame.raw.cmds,
                frame.raw.cmd_count,
                frame.raw.text_buf,
                frame.raw.text_len,
                scale,
            )
        };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }

    pub fn poll_events(&mut self, out: &mut [BpUiEvent]) -> usize {
        if out.is_empty() {
            return 0;
        }
        unsafe {
            ffi::bp_ui_presenter_poll_events(self.raw, out.as_mut_ptr(), out.len() as u32) as usize
        }
    }

    pub fn take_dropped_path(&mut self) -> Option<String> {
        let mut buf = [0u8; 4096];
        let n = unsafe {
            ffi::bp_ui_presenter_take_dropped_path(self.raw, buf.as_mut_ptr(), buf.len() as u32)
                as usize
        };
        if n == 0 {
            return None;
        }
        let len = n.min(buf.len());
        Some(String::from_utf8_lossy(&buf[..len]).into_owned())
    }

    pub fn window_size(&self) -> (u32, u32, f32) {
        let (mut w, mut h, mut s) = (1280u32, 760u32, 2.0f32);
        unsafe { ffi::bp_ui_presenter_window_size(self.raw, &mut w, &mut h, &mut s) };
        (w, h, s)
    }

    pub fn set_title(&mut self, title: &str) -> Result<(), i32> {
        let ctitle = CString::new(title).map_err(|_| -1)?;
        unsafe { ffi::bp_ui_presenter_set_title(self.raw, ctitle.as_ptr()) };
        Ok(())
    }

    pub fn render_headless_png(
        &mut self,
        frame: &Frame<'_>,
        width_px: u32,
        height_px: u32,
        scale: f32,
        out_path: &Path,
    ) -> Result<(), i32> {
        let cpath = CString::new(out_path.to_str().ok_or(-1)?).map_err(|_| -1)?;
        let rc = unsafe {
            ffi::bp_ui_presenter_render_headless_png(
                self.raw,
                frame.raw.cmds,
                frame.raw.cmd_count,
                frame.raw.text_buf,
                frame.raw.text_len,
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

#[cfg(not(bp_ui_has_presenter))]
pub struct Presenter;

#[cfg(not(bp_ui_has_presenter))]
impl Presenter {
    pub fn new_headless(_: u32, _: u32, _: f32) -> Result<Self, &'static str> {
        Err("bp-ui built without native GPU presenter")
    }
    pub fn new_window(_: u32, _: u32, _: &str) -> Result<Self, &'static str> {
        Err("bp-ui built without native GPU presenter")
    }
    pub fn upload_image(&mut self, _: u32, _: &[u8], _: u32, _: u32) -> Result<(), i32> {
        Err(-2)
    }
    pub fn render_preview(&mut self, _: &str, _: &[u8], _: u32, _: u32, _: f32) -> Result<f32, i32> {
        Err(-2)
    }
    pub fn free_image(&mut self, _: u32) {}
    pub fn gpu_bytes(&self) -> u64 {
        0
    }
    pub fn prefers_reduced_motion() -> bool {
        false
    }
    pub fn present(&mut self, _: &Frame<'_>, _: f32) -> Result<(), i32> {
        Err(-2)
    }
    pub fn poll_events(&mut self, _: &mut [BpUiEvent]) -> usize {
        0
    }
    pub fn take_dropped_path(&mut self) -> Option<String> {
        None
    }
    pub fn window_size(&self) -> (u32, u32, f32) {
        (1280, 760, 1.0)
    }
    pub fn set_title(&mut self, _: &str) -> Result<(), i32> {
        Err(-2)
    }
    pub fn render_headless_png(
        &mut self,
        _: &Frame<'_>,
        _: u32,
        _: u32,
        _: f32,
        _: &std::path::Path,
    ) -> Result<(), i32> {
        Err(-2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{
        apply_magnetic_detent, DETENT_DENSITY, DETENT_SCALE, DETENT_SPEED, DETENT_SPLIT,
    };
    use crate::theme::{
        adaptive_index_ink, auto_adapt_step, composite_over, resolve_theme_palette,
        sample_bottom_left_luma, sample_luma_8x8, snap_hairline_pt, wcag_contrast_ratio,
    };
    use std::sync::Mutex;

    pub(crate) static CLAY_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn all_themes_preserve_translucent_glass_and_contrast() {
        for &t in &ALL_THEMES {
            assert_eq!(ThemeId::from_id(t.as_id()), t);
            let p = theme_palette(t);
            assert!(p.glass_fill.a <= 0.76, "{} alpha too opaque: {}", t.as_id(), p.glass_fill.a);
            assert!(wcag_contrast_ratio(p.ink, p.ground) >= 7.0);
            assert!(wcag_contrast_ratio(p.ink, composite_over(p.glass_fill, p.ground)) >= 7.0);
            let acc_ratio = wcag_contrast_ratio(p.accent_ink, p.accent);
            assert!(acc_ratio >= 4.5, "{} accent_ink/accent ratio too low: {:.2}", t.as_id(), acc_ratio);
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
        s.active_drag = ActiveDrag::Scale;
        s.search_open = true;
        s.import_open = true;
        s.handle_escape();
        assert_eq!(s.active_drag, ActiveDrag::None);
        assert!(s.import_open && s.search_open && !s.quit_requested);
        s.handle_escape();
        // Top-most Import closes before Search
        assert!(!s.import_open && s.search_open && !s.quit_requested);
        s.handle_escape();
        assert!(!s.search_open && !s.quit_requested);
        s.handle_escape();
        assert!(!s.quit_requested, "Escape must NEVER quit app");
    }

    #[test]
    fn ui_context_enforces_exclusive_arena_guard() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = UiContext::init(1280.0, 760.0).expect("first UiContext succeeds");
        assert!(matches!(UiContext::init(1280.0, 760.0), Err(BP_UI_ERR_ARENA_BUSY)));
        drop(ctx);
        let ctx2 = UiContext::init(1280.0, 760.0).expect("UiContext succeeds after drop");
        assert!(ctx2.arena_used() <= ctx2.arena_capacity());
    }

    #[test]
    fn raw_cmd_push_outside_frame_is_ignored_by_clay_bridge() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let baseline = {
            let (out, _) = ui.build_frame(&state, 1.0 / 60.0);
            out.cmd_count()
        };
        // Attempting to push raw commands outside an active frame must be a safe no-op.
        let stray = BpUiCmd {
            kind: ffi::BP_UI_CMD_RECT,
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
            ..BpUiCmd::default()
        };
        for _ in 0..8 {
            unsafe {
                ffi::bp_ui_clay_push_raw_cmd_z(&stray, std::ptr::null(), 0, 10);
            }
        }
        let after = {
            let (out, _) = ui.build_frame(&state, 1.0 / 60.0);
            out.cmd_count()
        };
        assert_eq!(after, baseline, "out-of-frame raw cmds must not leak into next frame");
    }

    #[cfg(all(bp_ui_has_presenter, target_os = "macos"))]
    #[test]
    fn presenter_render_preview_safe_wrapper_renders_slot_one() {
        const SOLID_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;
vertex float4 shader_vs(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}
fragment float4 shader_fs(float4 p [[position]]) {
    return float4(0.1, 0.8, 0.2, 1.0);
}
"#;
        let mut pres = Presenter::new_headless(64, 48, 1.0).expect("headless presenter");
        let luma = pres
            .render_preview(SOLID_MSL, &[], 64, 48, 1.0)
            .expect("zero-readback Metal preview");
        assert!((0.45..0.75).contains(&luma), "unexpected luma={luma}");
        assert!(pres.render_preview("", &[], 64, 48, 1.0).is_err());
        assert!(pres.render_preview(SOLID_MSL, &[], 0, 48, 1.0).is_err());
    }

    #[test]
    fn g6_regressions_zorder_opacity_detents_monitors_and_lqip() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 1. Z-order: Displays grid lines come strictly BEFORE both glass slabs; Studio split before FX slab; Library badge before Filter Blade
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        let mut sd = GuiState::new(GuiView::Displays, ThemeId::BlueprintFog, true);
        {
            let (out_d, _) = ui.build_frame(&sd, 1.0 / 60.0);
            let cmds_d = out_d.cmds();
            let first_slab = cmds_d
                .iter()
                .position(|c| c.kind == ffi::BP_UI_CMD_GLASS)
                .expect("displays slab");
            let last_grid_line = cmds_d
                .iter()
                .rposition(|c| c.kind == ffi::BP_UI_CMD_LINE && c.w.abs() > 1000.0)
                .unwrap_or(0);
            assert!(
                last_grid_line < first_slab,
                "Displays grid drew over glass slabs: {last_grid_line} >= {first_slab}"
            );
        }

        // 2. 3+ monitors + negative coords + extreme widths produce zero NaN/negative boxes
        sd.monitors.push(MonitorSpec {
            id: "d3".into(),
            label: "PORTRAIT".into(),
            is_primary: false,
            x: -1440,
            y: 0,
            width: 1440,
            height: 2560,
        });
        sd.target_display = "d3".into();
        {
            let (out_3m, hits_3m) = ui.build_frame(&sd, 1.0 / 60.0);
            assert!(out_3m
                .cmds()
                .iter()
                .all(|c| c.x.is_finite() && c.y.is_finite() && c.w.is_finite() && c.h.is_finite()));
            assert!(hits_3m.iter().any(|h| h.action == HitAction::SelectMonitor(2)));
        }

        // 3. Narrow 640x420 & 1120x680 smoke check (no NaN, Command Blade inside bounds)
        for &(vw, vh) in &[(640.0f32, 420.0), (1120.0, 680.0), (1280.0, 760.0)] {
            let (bx, _, bw) = views::cmd_blade_origin(vw);
            assert!(bx >= 0.0 && bx + bw <= vw + 0.5, "cmd blade out of bounds at {vw}: x={bx} w={bw}");
            if vw >= 1120.0 {
                assert!(bx >= 76.0 && vw - (bx + bw) >= 136.0, "chrome collision at {vw}");
            }
            let mut sm = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
            sm.viewport_w = vw;
            sm.viewport_h = vh;
            let (out, _) = ui.build_frame(&sm, 1.0 / 60.0);
            assert!(out.cmds().iter().all(|c| c.x.is_finite() && c.y.is_finite()));
        }

        // 4. LQIP box-average downsample safety & accuracy
        let src_2x2 = vec![0, 100, 200, 255, 100, 100, 200, 255, 200, 100, 200, 255, 100, 100, 200, 255];
        assert!(artwork::downsample_lqip(&src_2x2, 0, 2, 1, 1).is_empty());
        assert!(artwork::downsample_lqip(&[], 2, 2, 1, 1).is_empty());
        let avg = artwork::downsample_lqip(&src_2x2, 2, 2, 1, 1);
        assert_eq!(avg, vec![100, 100, 200, 255]);

        // 5. Detent drag-out-and-back fires haptic twice; NaN safety
        let mut dt = DetentTracker::default();
        let mut ticks = 0u32;
        assert_eq!(dt.snap_scale(0.75, false, || ticks += 1), DETENT_SCALE);
        assert_eq!(dt.snap_scale(0.95, false, || ticks += 1), 0.95);
        assert_eq!(dt.snap_scale(0.76, false, || ticks += 1), DETENT_SCALE);
        assert_eq!(ticks, 2);
        assert!(dt.snap_scale(f32::NAN, false, || {}).is_finite());

        // 6. Spring NaN/dt=0 safety
        let mut sp = Spring::snap_fast(0.0);
        sp.set_target(100.0, false);
        sp.set_target(f32::NAN, false);
        assert_eq!(sp.target, 100.0);
        assert!(!sp.step(0.0, false));
        let mut s_ipc = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, false);
        s_ipc.motion.step(f32::NAN, true);
        assert!(s_ipc.motion.ipc_phase.is_finite());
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
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init failed");
        let (used, cap) = (ui.arena_used(), ui.arena_capacity());
        assert!(used <= cap && cap < 256 * 1024, "arena exceeded 256 KiB: {used}/{cap}");

        for view in [GuiView::Library, GuiView::Studio, GuiView::Displays] {
            let mut s = GuiState::new(view, ThemeId::TwilightSlate, true);
            s.split_enabled = view == GuiView::Studio;
            let (out, hits) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(out.cmd_count() > 10, "view {:?} emitted too few cmds: {}", view, out.cmd_count());
            assert!(!hits.is_empty(), "view {:?} missing hit regions", view);
        }
    }
}
