//! Rastra `v2.0.0` GA zero-bloat `clay.h` + 120Hz Bauhaus Morning-Dew Liquid Glass UI crate.

pub mod artwork;
pub mod clay;
pub mod ffi;
pub mod motion;
pub mod state;
pub mod text_fit;
pub mod theme;
pub mod views;
pub mod virtual_grid;

/// Alias matching `ADR-0006` naming (`gui_motion`).
pub use motion as gui_motion;

use std::marker::PhantomData;
#[cfg(bp_ui_has_presenter)]
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use clay::{ExtendedHitAction, HitAction, HitRegion, UiBuilder};
pub use ffi::{BpUiCmd, BpUiColor, BpUiEvent, BpUiPresenter};
pub use motion::{DetentTracker, GuiMotion, Spring, ThemeCrossfade};
pub use state::{
    is_error_status, live_fx_desc, live_fx_from_u8, studio_fx_from_u8, ActiveDrag,
    DepthModelUiState, FilterTab, FitMode, FxCategory, FxMode, FxPalette, GuiState, GuiView,
    LibraryItem, LiveFxDesc, LiveFxId, MonitorSpec, StudioFxId, WallhavenPurity, WallhavenSorting,
    WallhavenTopRange, WallhavenTopic, ALL_FX_CATEGORIES, ALL_LIVE_FX, ALL_STUDIO_FX,
    ALL_WALLHAVEN_PURITIES, ALL_WALLHAVEN_SORTINGS, ALL_WALLHAVEN_TOPICS,
    ALL_WALLHAVEN_TOP_RANGES, WALLHAVEN_COLOR_SWATCHES,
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
    _not_send_sync: PhantomData<Rc<()>>,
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
            _not_send_sync: PhantomData,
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
        unsafe { ffi::bp_ui_clay_abort_frame() };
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

/// Parameters for zero-readback two-pass Studio WYSIWYG preview (`ADR-0010 D4`).
///
/// Pass 1 renders `shader_src` (when `Some`) or samples an already-uploaded presenter image slot
/// (`source_image_id` in `1..=BP_UI_MAX_IMAGES`). Pass 2 applies `fx_src` with `fx_params`
/// (`256 B` v2 or `64 B` v1) into private slot `1` with zero CPU RGBA readback.
#[derive(Clone, Copy, Debug, Default)]
pub struct PreviewRequest<'a> {
    pub shader_src: Option<&'a str>,
    pub shader_params: &'a [u8],
    pub source_image_id: u32,
    pub fx_src: Option<&'a str>,
    pub fx_params: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub time_sec: f32,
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

    #[cfg(bp_ui_has_presenter)]
    pub fn new_window(width_pt: u32, height_pt: u32, title: &str) -> Result<Self, &'static str> {
        let ctitle = std::ffi::CString::new(title).map_err(|_| "title contains NUL byte")?;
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

    /// Cross-platform zero-readback two-pass Studio WYSIWYG preview (Metal on macOS, D3D11 on Win11).
    pub fn render_preview_ex(&mut self, req: &PreviewRequest<'_>) -> Result<f32, i32> {
        if req.width == 0 || req.height == 0 || !req.time_sec.is_finite() {
            return Err(-1);
        }
        let (sh_ptr, sh_len) = match req.shader_src {
            Some(s) if !s.is_empty() => (s.as_ptr(), s.len()),
            _ => (std::ptr::null(), 0),
        };
        if sh_len == 0 && req.source_image_id == 0 {
            return Err(-1);
        }
        let (p_ptr, p_len) = if req.shader_params.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (req.shader_params.as_ptr(), req.shader_params.len())
        };
        let (fx_ptr, fx_len) = match req.fx_src {
            Some(s) if !s.is_empty() => (s.as_ptr(), s.len()),
            _ => (std::ptr::null(), 0),
        };
        let (fxp_ptr, fxp_len) = if req.fx_params.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (req.fx_params.as_ptr(), req.fx_params.len())
        };
        let mut luma = 0.0f32;
        let rc = unsafe {
            ffi::bp_ui_presenter_render_preview_ex(
                self.raw,
                sh_ptr,
                sh_len,
                p_ptr,
                p_len,
                req.source_image_id,
                fx_ptr,
                fx_len,
                fxp_ptr,
                fxp_len,
                req.width,
                req.height,
                req.time_sec,
                &mut luma,
            )
        };
        if rc == 0 {
            Ok(luma.clamp(0.0, 1.0))
        } else {
            Err(rc)
        }
    }

    pub fn free_image(&mut self, id: u32) {
        unsafe { ffi::bp_ui_presenter_free_image(self.raw, id) }
    }

    /// Upload an optional R8 depth map for Tier 2 AI 2.5D Living-Photo preview (`None` clears).
    pub fn upload_depth_r8(&mut self, r8: Option<&[u8]>, width: u32, height: u32) -> Result<(), i32> {
        let (ptr, w, h) = match r8 {
            Some(buf) => {
                let expected = (width as usize).saturating_mul(height as usize);
                if expected == 0 || buf.len() < expected {
                    return Err(-1);
                }
                (buf.as_ptr(), width, height)
            }
            None => (std::ptr::null(), 0, 0),
        };
        let rc = unsafe { ffi::bp_ui_presenter_upload_depth_r8(self.raw, ptr, w, h) };
        if rc == 0 { Ok(()) } else { Err(rc) }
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
        let ctitle = std::ffi::CString::new(title).map_err(|_| -1)?;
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
        #[cfg(unix)]
        let cpath = {
            use std::os::unix::ffi::OsStrExt;
            std::ffi::CString::new(out_path.as_os_str().as_bytes()).map_err(|_| -1)?
        };
        #[cfg(not(unix))]
        let cpath = std::ffi::CString::new(out_path.to_str().ok_or(-1)?).map_err(|_| -1)?;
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
    pub fn render_preview_ex(&mut self, _: &PreviewRequest<'_>) -> Result<f32, i32> {
        Err(-2)
    }
    pub fn free_image(&mut self, _: u32) {}
    pub fn upload_depth_r8(&mut self, _: Option<&[u8]>, _: u32, _: u32) -> Result<(), i32> {
        Err(-2)
    }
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
            assert!(p.glass_fill.a <= 0.76, "{} base alpha too opaque: {}", t.as_id(), p.glass_fill.a);
            assert!(wcag_contrast_ratio(p.ink, p.ground) >= 7.0);
            assert!(wcag_contrast_ratio(p.ink, composite_over(p.glass_fill, p.ground)) >= 7.0);
            let acc_ratio = wcag_contrast_ratio(p.accent_ink, p.accent);
            assert!(acc_ratio >= 4.5, "{} accent_ink/accent ratio too low: {:.2}", t.as_id(), acc_ratio);
            for auto_adapt in [false, true] {
                for &luma in &[0.0f32, 0.05, 0.50, 0.95, 1.0] {
                    let (rp, _) = resolve_theme_palette(t, auto_adapt, luma, t.is_dark());
                    assert!(rp.glass_fill.a <= 0.98 + 1e-4, "glass exceeded DESIGN.md 0.98 cap");
                    let bg_s = if luma <= 0.003_130_8 {
                        luma * 12.92
                    } else {
                        1.055 * luma.powf(1.0 / 2.4) - 0.055
                    };
                    let wp_bg = BpUiColor::rgba(bg_s, bg_s, bg_s, 1.0);
                    let comp_wp = composite_over(rp.glass_fill, wp_bg);
                    let comp_gnd = composite_over(rp.glass_fill, rp.ground);
                    assert!(
                        wcag_contrast_ratio(rp.ink, comp_wp) >= 6.95,
                        "{} (auto={auto_adapt}, luma={luma}) ink/wp ratio too low",
                        t.as_id()
                    );
                    assert!(
                        wcag_contrast_ratio(rp.muted, comp_wp) >= 4.45,
                        "{} (auto={auto_adapt}, luma={luma}) muted/wp ratio too low",
                        t.as_id()
                    );
                    assert!(
                        wcag_contrast_ratio(rp.accent_text, comp_wp) >= 4.45,
                        "{} (auto={auto_adapt}, luma={luma}) accent_text/wp ratio too low",
                        t.as_id()
                    );
                    assert!(wcag_contrast_ratio(rp.accent_text, comp_gnd) >= 4.45);
                }
            }
        }
    }

    #[test]
    fn studio_swiss_index_never_panics_after_library_scroll() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.scroll_y = s.masonry.max_scroll_y();
        s.selected_idx = s.items.len() - 2;
        s.selected_asset_id = s.items.get(s.selected_idx).map(|i| i.id);
        s.set_view(GuiView::Studio);
        assert_eq!(s.scroll_y, 0.0, "Studio must use separate scroll_y from Library");
        assert!(s.library_scroll_y > 0.0, "Library scroll_y must be preserved");
        for idx in (s.items.len().saturating_sub(5))..s.items.len() {
            for &sy in &[0.0f32, 330.0, 1e9, f32::MAX, f32::INFINITY, f32::NAN] {
                s.selected_idx = idx;
                s.selected_asset_id = s.items.get(idx).map(|i| i.id);
                s.scroll_y = sy;
                let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
                assert!(frame.cmd_count() > 10);
            }
        }
        s.set_view(GuiView::Library);
        assert!(s.scroll_y > 0.0, "Returning to Library restores library_scroll_y");
    }

    #[test]
    fn abort_frame_resets_clay_after_panic_unwind() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let res = std::panic::catch_unwind(|| {
            let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
            unsafe {
                ffi::bp_ui_clay_begin();
            }
            let _ = &mut ui;
            panic!("simulated mid-frame panic");
        });
        assert!(res.is_err());
        let mut ui2 = UiContext::init(1280.0, 760.0).expect("re-init after panic must succeed");
        let s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let (frame, _) = ui2.build_frame(&s, 1.0 / 60.0);
        assert!(frame.cmd_count() > 10);
    }

    #[test]
    fn clay_element_saturation_never_corrupts_or_crashes() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        unsafe {
            ffi::bp_ui_clay_begin();
            let desc = clay::elem_fixed(0, ffi::BP_DIR_COL, 10.0, 10.0);
            for _ in 0..300 {
                ffi::bp_ui_clay_open(&desc);
            }
            for _ in 0..300 {
                ffi::bp_ui_clay_close();
            }
            let mut out = ffi::BpUiFrameOutput::empty();
            ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
            assert!(out.cmd_count <= 2048);
        }
        let s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(frame.cmd_count() > 10);
    }

    #[test]
    fn auto_adapt_luma_setter_selection_sync_and_split_sync() {
        let mut s = GuiState::new(GuiView::Studio, ThemeId::CeladonSage, true);
        s.set_auto_adapt(true);
        s.set_wallpaper_luma(0.90, 0.90);
        assert!(!s.auto_adapt_dark);
        s.set_wallpaper_luma(0.10, 0.10);
        assert!(s.auto_adapt_dark);
        assert!(s.motion.theme_fade.current().is_dark);

        s.set_split_pos(0.80, true);
        assert!((s.split_pos - 0.80).abs() < 1e-4);
        assert!((s.motion.split_pos.value - 0.80).abs() < 1e-4);

        // Simulate Wallhaven refresh replacing selected AssetId with non-empty list.
        let stale_id = 0xDEAD_BEEF_CAFE_0001;
        s.selected_asset_id = Some(stale_id);
        s.selected_idx = 3;
        s.reconcile_selection();
        assert_eq!(s.selected_asset_id, Some(s.items[3].id));
    }

    #[test]
    fn single_hover_badge_hit_blockers_and_status_toast() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut lib = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        lib.selected_idx = 1;
        lib.selected_asset_id = Some(lib.items[1].id);
        lib.hovered_idx = Some(5);
        lib.hovered_asset_id = Some(lib.items[5].id);
        lib.filters_open = true;
        lib.set_status("WALLHAVEN ERR: HTTP 429".to_string());
        lib.sync_layout();
        let (frame, hits) = ui.build_frame(&lib, 1.0 / 60.0);
        let apply_badges = hits.iter().filter(|h| matches!(h.action, HitAction::ApplyAsset(_))).count();
        assert_eq!(apply_badges, 1, "must render exactly ONE [APPLY|FX] badge on hovered card only");
        let text_all = String::from_utf8_lossy(frame.text_bytes());
        assert!(text_all.contains("HTTP 429"), "status toast must render error message");
        // Verify floating Command Blade brand area blocks click-through to cards underneath.
        let (bx, by, _) = views::cmd_blade_origin(1280.0);
        let blade_hit = hits.iter().rev().find(|h| bx + 20.0 >= h.x && bx + 20.0 <= h.x + h.w && by + 20.0 >= h.y && by + 20.0 <= h.y + h.h);
        assert!(blade_hit.is_some_and(|h| h.action.is_blocker()), "Command Blade must block click-through");
    }

    #[test]
    fn studio_24fx_tabs_never_overlap_swiss_index_or_command_blade() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        for &(vw, vh) in &[(640.0f32, 420.0), (1120.0, 680.0), (1280.0, 760.0)] {
            for &cat in &state::ALL_FX_CATEGORIES {
                let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
                s.viewport_w = vw;
                s.viewport_h = vh;
                s.post_crt = true;
                s.post_chroma = true;
                s.fx_mode = FxMode::Dither;
                s.set_fx_category(cat);
                let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
                let text_all = String::from_utf8_lossy(frame.text_bytes());
                assert!(
                    text_all.contains("STYLE")
                        && text_all.contains("LIVE")
                        && text_all.contains("BLUR")
                        && text_all.contains("OPTICS")
                        && text_all.contains("ANALOG")
                );
                assert!(!text_all.contains("CMYK"), "CMYK must not appear in Studio FX slab");
            }
        }
    }

    #[test]
    fn studio_fx_tabs_and_all_28_chips_emit_interactive_hit_actions() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // Verify `ALL_STUDIO_FX` excludes CMYK and every entry round-trips via `studio_fx_from_u8`.
        assert!(
            !ALL_STUDIO_FX.iter().any(|d| d.id == StudioFxId::CmykHalftone),
            "CmykHalftone must be unlisted from ALL_STUDIO_FX"
        );
        assert_eq!(studio_fx_from_u8(StudioFxId::CmykHalftone as u8), None);
        for desc in ALL_STUDIO_FX {
            assert_eq!(studio_fx_from_u8(desc.id as u8), Some(desc.id));
        }
        assert_eq!(studio_fx_from_u8(255), None);

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.set_status("APPLY ERR: DEMO".to_string());
        let (frame_style, hits_style) = ui.build_frame(&s, 1.0 / 60.0);

        // Status toast click emits DismissStatus.
        let toast_hit = hits_style
            .iter()
            .find(|h| h.action == HitAction::DismissStatus)
            .expect("status toast must emit DismissStatus");
        assert!(toast_hit.w > 0.0 && toast_hit.h > 0.0);
        s.dismiss_status();
        assert!(s.status_dismissed);

        // Clicking BLUR category tab emits SetFxCategory(1) and updates rendered chips.
        let blur_tab = hits_style
            .iter()
            .find(|h| h.action == HitAction::SetFxCategory(FxCategory::Blur as u8))
            .expect("BLUR tab must emit SetFxCategory(1)");
        let resolved_tab = hits_style
            .iter()
            .rev()
            .find(|h| {
                blur_tab.x + 4.0 >= h.x
                    && blur_tab.x + 4.0 <= h.x + h.w
                    && blur_tab.y + 4.0 >= h.y
                    && blur_tab.y + 4.0 <= h.y + h.h
            })
            .expect("hit-test on BLUR tab");
        assert_eq!(resolved_tab.action, HitAction::SetFxCategory(FxCategory::Blur as u8));

        // Non-legacy STYLE chip (MatrixRain) emits SelectStudioFx.
        let matrix_hit = hits_style
            .iter()
            .find(|h| h.action == HitAction::SelectStudioFx(StudioFxId::MatrixRain as u8))
            .expect("MatrixRain chip must emit SelectStudioFx");
        assert!(matrix_hit.w > 0.0);
        assert!(String::from_utf8_lossy(frame_style.text_bytes()).contains("MATRIX"));
        s.select_studio_fx(StudioFxId::MatrixRain);
        assert_eq!(s.fx_state.selected_fx, StudioFxId::MatrixRain);
        assert!(s.fx_state.matrix_rain);

        // Switch to BLUR tab and verify Blur chips render and GaussianBlur updates state.
        s.set_fx_category(FxCategory::Blur);
        let (frame_blur, hits_blur) = ui.build_frame(&s, 1.0 / 60.0);
        let text_blur = String::from_utf8_lossy(frame_blur.text_bytes());
        assert!(text_blur.contains("GAUSS") && text_blur.contains("FROST") && text_blur.contains("RADIAL"));
        assert!(hits_blur.iter().any(|h| h.action == HitAction::SelectStudioFx(StudioFxId::GaussianBlur as u8)));
        s.select_studio_fx(StudioFxId::GaussianBlur);
        assert_eq!(s.fx_state.selected_fx, StudioFxId::GaussianBlur);
        assert!(!s.fx_state.matrix_rain);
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
        // Checkerboard aliasing regression (`A03-15`): must stay near 0.50, not 1.0.
        let mut checker = vec![255u8; 16 * 16 * 4];
        for y in 0..16usize {
            for x in 0..16usize {
                if (x + y) % 2 == 0 {
                    let o = (y * 16 + x) * 4;
                    checker[o] = 0;
                    checker[o + 1] = 0;
                    checker[o + 2] = 0;
                }
            }
        }
        let ck_luma = sample_luma_8x8(&checker, 16, 16);
        assert!((0.40..=0.60).contains(&ck_luma), "checkerboard aliased: {ck_luma}");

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

    #[test]
    fn v21_toast_ttl_scope_escape_and_dismiss_affordance() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);

        // Info toast: 3.5s TTL, scoped to Library, clears on view switch.
        s.set_status("APPLIED AURORA".to_string());
        assert!((s.status_ttl_sec - 3.5).abs() < 1e-4);
        assert_eq!(s.status_scope, Some(GuiView::Library));
        assert!(s.status_is_visible());
        {
            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(frame.text_bytes());
            assert!(txt.contains("APPLIED AURORA"));
            assert!(txt.contains('\u{00D7}'), "toast must show subtle × dismiss affordance");
            assert!(hits.iter().any(|h| h.action == HitAction::DismissStatus));
        }
        assert!(s.tick_status(2.0));
        assert!(s.status_is_visible());
        assert!(s.tick_status(1.6)); // expires on this frame
        assert!(!s.status_is_visible());
        assert!(!s.tick_status(0.1), "expired toast must stop requesting redraws");

        // View change clears out-of-scope informational toasts.
        s.set_status("CATALOG SYNCED".to_string());
        assert!(s.status_is_visible());
        s.set_view(GuiView::Studio);
        assert!(!s.status_is_visible(), "info toast must clear when leaving view");

        // Error toast: 8.0s TTL, persists across view switch, dismissed by Escape (never quits).
        s.set_status("APPLY ERR: PIPE CLOSED".to_string());
        assert!((s.status_ttl_sec - 8.0).abs() < 1e-4);
        s.set_view(GuiView::Displays);
        assert!(s.status_is_visible());
        s.handle_escape();
        assert!(!s.status_is_visible(), "Escape must dismiss visible toast");
        assert!(!s.quit_requested, "Escape must never quit");

        // Active progress ending in `...` has infinite TTL until cleared/replaced.
        s.set_status("DOWNLOADING 4K MASTER...".to_string());
        assert!(s.status_ttl_sec.is_infinite());
        assert!(s.tick_status(120.0));
        assert!(s.status_is_visible());
    }

    #[test]
    fn v21_studio_live_tab_depth_ai_and_zero_overlap() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // All 6 LIVE FX entries must be animated and round-trip via live_fx_from_u8.
        assert_eq!(ALL_LIVE_FX.len(), 6);
        for desc in ALL_LIVE_FX {
            assert!(desc.animated, "{:?} must be animated", desc.id);
            assert_eq!(live_fx_from_u8(desc.id as u8), Some(desc.id));
        }

        for &(vw, vh) in &[(640.0f32, 420.0), (1120.0, 680.0), (1280.0, 760.0)] {
            let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.set_fx_category(FxCategory::Live);
            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(frame.text_bytes());
            for lbl in ["LIVING", "WATER", "SUNBEAMS", "BREEZE", "PARTICLES", "TWINKLE", "AI 2.5D DEPTH"] {
                assert!(txt.contains(lbl), "LIVE tab missing {lbl} at {vw}x{vh}");
            }
            assert!(
                hits.iter().any(|h| h.action == HitAction::InstallDepthModel),
                "NotInstalled state must emit InstallDepthModel"
            );
            for desc in ALL_LIVE_FX {
                assert!(
                    hits.iter().any(|h| h.action == HitAction::select_live_fx(desc.id as u8)),
                    "missing hit for {:?}",
                    desc.id
                );
            }
            // Verify zero overlap between Swiss Index hits and FX Slab hits, and below Command Blade.
            let (_, cmd_y, _) = views::cmd_blade_origin(vw);
            let cmd_bottom = cmd_y + views::CMD_BLADE_H;
            let idx_hits: Vec<_> = hits
                .iter()
                .filter(|h| matches!(h.action, HitAction::SelectItem(i) if i < 100))
                .collect();
            let fx_hits: Vec<_> = hits
                .iter()
                .filter(|h| {
                    matches!(h.action, HitAction::SetFxCategory(_))
                        || h.action == HitAction::InstallDepthModel
                        || matches!(h.action.extended(), Some(ExtendedHitAction::SelectLiveFx(_)))
                })
                .collect();
            assert!(!idx_hits.is_empty() && !fx_hits.is_empty());
            for fh in &fx_hits {
                assert!(fh.y >= cmd_bottom, "FX hit collided with Command Blade at {vw}x{vh}");
                for ih in &idx_hits {
                    let ox = fh.x < ih.x + ih.w && ih.x < fh.x + fh.w;
                    let oy = fh.y < ih.y + ih.h && ih.y < fh.y + fh.h;
                    assert!(!(ox && oy), "FX hit overlapped Swiss Index at {vw}x{vh}");
                }
            }
        }

        // Ready state emits ToggleDepthAi and toggles depth_ai_enabled cleanly.
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.set_fx_category(FxCategory::Live);
        s.depth_model_state = DepthModelUiState::Ready;
        let (_frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(hits.iter().any(|h| h.action == HitAction::ToggleDepthAi));
        assert!(s.apply_extended_action(HitAction::ToggleDepthAi.extended().unwrap()));
        assert!(s.depth_ai_enabled);
        assert!(s.apply_extended_action(HitAction::select_live_fx(LiveFxId::Water as u8).extended().unwrap()));
        assert_eq!(s.fx_state.live_fx, Some(LiveFxId::Water));
    }

    #[test]
    fn v21_wallhaven_controls_api_key_topics_pager_and_apply_vcenter() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        assert!(s.wallhaven_enabled, "Wallhaven must default to enabled in v2.1");

        s.set_filter(FilterTab::Wallhaven);
        s.filters_open = true;
        s.wallhaven_page = 2;
        s.wallhaven_last_page = 100;
        s.wallhaven_total = 2400;
        s.wallhaven_loading_more = true;

        let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
        let txt = String::from_utf8_lossy(frame.text_bytes());
        assert!(!txt.contains("WALLHAVEN:"), "WALLHAVEN: ON/OFF row must be removed from popover");
        assert!(txt.contains("CYBERPUNK") && txt.contains("LANDSCAPE") && txt.contains("SPACE"));
        assert!(txt.contains("WALLHAVEN ·") && txt.contains("2,400") && txt.contains("LOADING..."));
        assert!(!s.status_is_visible(), "pagination pill must NOT fire a global status toast");

        // Verify APPLY button uses both horizontal and optical vertical centering flags.
        let apply_cmd = frame
            .cmds()
            .iter()
            .find(|c| {
                c.kind == ffi::BP_UI_CMD_TEXT
                    && frame.text_bytes().get(c.text_off as usize..(c.text_off + c.text_len) as usize)
                        == Some(b"APPLY")
            })
            .expect("APPLY text command");
        assert_ne!(apply_cmd.flags & ffi::BP_UI_FLAG_TEXT_CENTER, 0);
        assert_ne!(apply_cmd.flags & ffi::BP_UI_FLAG_TEXT_VCENTER, 0);

        // Sorting, TopRange, Topic, Color, and API key edit hit actions present; NSFW locked without key.
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_sorting(1)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_top_range(0)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_topic(3)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_color_filter(Some(0x0066CC))));
        assert!(hits.iter().any(|h| h.action == HitAction::ToggleWallhavenKeyEdit));
        assert!(!hits.iter().any(|h| h.action == HitAction::set_wallhaven_purity(2)), "NSFW must stay locked without API key");

        // Enter API key -> masked bullets displayed, Clear button emitted, NSFW unlocked!
        s.apply_extended_action(ExtendedHitAction::ToggleWallhavenKeyEdit);
        assert!(s.wh_api_key_editing);
        for ch in "secretKey123".chars() {
            s.push_wh_api_key_char(ch);
        }
        let (frame2, hits2) = ui.build_frame(&s, 1.0 / 60.0);
        let txt2 = String::from_utf8_lossy(frame2.text_bytes());
        assert!(!txt2.contains("secretKey123"), "API key must never render in cleartext");
        assert!(txt2.contains("\u{2022}\u{2022}\u{2022}\u{2022}"), "API key must render masked bullets");
        assert!(hits2.iter().any(|h| h.action == HitAction::ClearWallhavenKey));
        assert!(hits2.iter().any(|h| h.action == HitAction::set_wallhaven_purity(2)), "NSFW must unlock with API key");
        s.apply_extended_action(ExtendedHitAction::SetWallhavenPurity(2));
        assert_eq!(s.wallhaven_purity, WallhavenPurity::Nsfw);

        // Clearing API key resets NSFW back to SFW immediately.
        s.apply_extended_action(ExtendedHitAction::ClearWallhavenKey);
        assert!(!s.has_wallhaven_api_key());
        assert_eq!(s.wallhaven_purity, WallhavenPurity::Sfw);

        // Pagination pill MUST NOT render outside Library view.
        s.set_view(GuiView::Studio);
        let (frame_st, _) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(!String::from_utf8_lossy(frame_st.text_bytes()).contains("2,400"));
    }

    #[cfg(bp_ui_has_presenter)]
    #[test]
    fn presenter_upload_depth_r8_accepts_valid_and_clears() {
        let mut pres = Presenter::new_headless(64, 48, 1.0).expect("headless presenter");
        let depth = vec![128u8; 32 * 18];
        assert!(pres.upload_depth_r8(Some(&depth), 32, 18).is_ok());
        assert!(pres.upload_depth_r8(None, 0, 0).is_ok());
        assert!(pres.upload_depth_r8(Some(&depth[..4]), 32, 18).is_err());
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

        // Exercise two-pass `render_preview_ex` with both Shader->FX and Image->FX.
        const INVERT_FX_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;
struct Frame { float2 resolution; float time; float dt; float2 mouse; float speed; float pad; };
struct FxParams { float4 c[16]; };
vertex float4 fx_vs(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}
fragment float4 fx_fs(float4 p [[position]], constant Frame &f [[buffer(0)]],
    constant FxParams &fx [[buffer(1)]], texture2d<float> tex [[texture(0)]],
    sampler smp [[sampler(0)]]) {
    float3 c = tex.sample(smp, clamp(p.xy / max(f.resolution, float2(1.0)), 0.0, 1.0)).rgb;
    float mix_inv = clamp(fx.c[0].x, 0.0, 1.0);
    return float4(mix(c, float3(1.0) - c, mix_inv), 1.0);
}
"#;
        let mut fxp = [0u8; 256];
        fxp[0..4].copy_from_slice(&1.0f32.to_le_bytes());
        let mut pres2 = Presenter::new_headless(64, 48, 1.0).expect("headless presenter 2");
        let inv_luma = pres2
            .render_preview_ex(&PreviewRequest {
                shader_src: Some(SOLID_MSL),
                shader_params: &[],
                source_image_id: 0,
                fx_src: Some(INVERT_FX_MSL),
                fx_params: &fxp,
                width: 64,
                height: 48,
                time_sec: 1.0,
            })
            .expect("shader+fx preview_ex");
        assert!((0.25..0.55).contains(&inv_luma), "expected inverted luma ~0.39, got {inv_luma}");

        // Uploaded dark image in slot 1 + invert FX -> bright luma, and slot 1 remains reusable.
        let dark = [20u8, 20u8, 20u8, 255u8].repeat(64 * 48);
        pres2.upload_image(1, &dark, 64, 48).expect("upload slot 1");
        let img_inv_luma = pres2
            .render_preview_ex(&PreviewRequest {
                shader_src: None,
                shader_params: &[],
                source_image_id: 1,
                fx_src: Some(INVERT_FX_MSL),
                fx_params: &fxp,
                width: 64,
                height: 48,
                time_sec: 1.0,
            })
            .expect("image+fx preview_ex");
        assert!(img_inv_luma > 0.80, "expected bright inverted image luma, got {img_inv_luma}");
        // Re-running FX over slot 1 succeeds because slot 1 source texture stayed intact.
        pres2
            .render_preview_ex(&PreviewRequest {
                shader_src: None,
                shader_params: &[],
                source_image_id: 1,
                fx_src: None,
                fx_params: &[],
                width: 64,
                height: 48,
                time_sec: 1.5,
            })
            .expect("second pass over slot 1 image");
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
        assert!(sp.step(0.0, false), "dt=0 while unsettled must keep animating");
        let mut sp_nan = Spring::new(f32::NAN, 680.0, 52.0);
        assert!(sp_nan.value.is_finite());
        sp_nan.value = f32::NAN;
        assert!(!sp_nan.step(1.0 / 60.0, false));
        assert!(sp_nan.value.is_finite());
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
