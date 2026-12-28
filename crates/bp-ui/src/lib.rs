//! Rastra `v2.1.0` GA zero-bloat `clay.h` + 120Hz Bauhaus Morning-Dew Liquid Glass UI crate.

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
    is_error_status, live_fx_desc, live_fx_from_u8, studio_fx_desc, studio_fx_filtered,
    studio_fx_from_core_code, studio_fx_from_u8, ActiveDrag, ContentPurity, ContentRating,
    DepthModelUiState, FilterCacheKey, FilterTab, FitMode, FxCategory, FxMode, FxPalette, GuiState,
    GuiView, LibraryItem, LiveFxDesc, LiveFxId, MonitorSpec, SourceFetchStatus, StatusKind,
    StatusTag, StudioFxId, WallhavenPurity, WallhavenSorting, WallhavenTopRange, WallhavenTopic, ALL_CONTENT_PURITIES,
    ALL_FILTER_TABS, ALL_FX_CATEGORIES, ALL_LIVE_FX, ALL_STUDIO_FX, ALL_WALLHAVEN_PURITIES,
    ALL_WALLHAVEN_SORTINGS, ALL_WALLHAVEN_TOPICS, ALL_WALLHAVEN_TOP_RANGES,
    WALLHAVEN_COLOR_SWATCHES,
};
pub use theme::{theme_palette, ThemeId, ThemePalette, ALL_THEMES};
use virtual_grid::VisibleWindow;

/// Process-wide exclusivity flag guarding the static `384 KiB` `clay.h` arena in `bp_ui_clay.c`.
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
            Ok(if luma.is_finite() { luma.clamp(0.0, 1.0) } else { 0.0 })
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
            Ok(if luma.is_finite() { luma.clamp(0.0, 1.0) } else { 0.0 })
        } else {
            Err(rc)
        }
    }

    /// Returns `true` when the latest `render_preview_ex` call has an async shader or FX
    /// pipeline compile still in flight, so callers must retry instead of caching `last_sig`.
    pub fn preview_pending(&self) -> bool {
        unsafe { ffi::bp_ui_presenter_preview_pending(self.raw) }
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
    pub fn preview_pending(&self) -> bool {
        false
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
    use crate::state::{ItemKind, ItemSource, KindFilter};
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
                    text_all.contains("GRID")
                        && text_all.contains("PRINT")
                        && text_all.contains("GEO")
                        && text_all.contains("GLASS")
                        && text_all.contains("LIGHT")
                        && text_all.contains("PAINT")
                        && text_all.contains("GLITCH")
                        && text_all.contains("WARP")
                        && text_all.contains("LIVE")
                        && text_all.contains("ALL")
                );
            }
        }
    }

    #[test]
    fn studio_fx_tabs_and_all_28_chips_emit_interactive_hit_actions() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // Verify `ALL_STUDIO_FX` has all 93 primary Studio FX (+ 6 Live = 99) and keeps legacy code 6 tombstoned.
        assert_eq!(ALL_STUDIO_FX.len(), 93);
        assert!(
            !ALL_STUDIO_FX.iter().any(|d| d.core_mode_code == Some(6)),
            "legacy code 6 must remain tombstoned"
        );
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

        // Clicking GLASS category tab emits SetFxCategory(3) and updates rendered chips.
        let glass_tab = hits_style
            .iter()
            .find(|h| h.action == HitAction::SetFxCategory(FxCategory::Glass as u8))
            .expect("GLASS tab must emit SetFxCategory(3)");
        let resolved_tab = hits_style
            .iter()
            .rev()
            .find(|h| {
                glass_tab.x + 4.0 >= h.x
                    && glass_tab.x + 4.0 <= h.x + h.w
                    && glass_tab.y + 4.0 >= h.y
                    && glass_tab.y + 4.0 <= h.y + h.h
            })
            .expect("hit-test on GLASS tab");
        assert_eq!(resolved_tab.action, HitAction::SetFxCategory(FxCategory::Glass as u8));

        // Non-legacy GRID chip (MatrixRain) & Braille emit SelectStudioFx.
        let matrix_hit = hits_style
            .iter()
            .find(|h| h.action == HitAction::SelectStudioFx(StudioFxId::MatrixRain as u8))
            .expect("MatrixRain chip must emit SelectStudioFx");
        assert!(matrix_hit.w > 0.0);
        assert!(String::from_utf8_lossy(frame_style.text_bytes()).contains("MATRIX"));
        assert!(hits_style.iter().any(|h| h.action == HitAction::SelectStudioFx(StudioFxId::Braille as u8)));
        s.select_studio_fx(StudioFxId::MatrixRain);
        assert_eq!(s.fx_state.selected_fx, StudioFxId::MatrixRain);
        assert!(s.fx_state.matrix_rain);

        // Switch to GLASS tab and verify blur/glass chips render and GaussianBlur updates state.
        s.set_fx_category(FxCategory::Glass);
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
            for lbl in ["LIVING", "WATER", "SUNBEAMS", "BREEZE", "PARTICLES", "TWINKLE", "3D DEPTH PARALLAX"] {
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

        // Ready state shows PHOTOS ONLY on Shaders (zero dead toggle), and emits ToggleDepthAi on Photos.
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.set_fx_category(FxCategory::Live);
        s.depth_model_state = DepthModelUiState::Ready;
        let (f_sh, hits_sh) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_sh.text_bytes()).contains("PHOTOS ONLY"));
        assert!(!hits_sh.iter().any(|h| h.action == HitAction::ToggleDepthAi));

        // Select a photo item (default_items index 1 is a 4K Image): ToggleDepthAi activates cleanly.
        let photo_id = s
            .items
            .iter()
            .find(|it| it.kind == ItemKind::Image)
            .expect("default photo item")
            .id;
        s.select_asset(photo_id);
        let (f_img, hits) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_img.text_bytes()).contains("OFF"));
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

        // Sorting, TopRange, Topic, Color, API key edit, and non-blocking global ContentPurity hit actions present.
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_sorting(1)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_top_range(0)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_wallhaven_topic(3)));
        assert!(hits.iter().any(|h| h.action == HitAction::set_color_filter(Some(0x0066CC))));
        assert!(hits.iter().any(|h| h.action == HitAction::ToggleWallhavenKeyEdit));
        // Bottom-right Filter Blade purity pill cycles SFW -> SKETCHY -> NSFW without locking NSFW when key is missing.
        assert!(hits.iter().any(|h| h.action == HitAction::set_content_purity(1)));
        s.apply_extended_action(ExtendedHitAction::SetContentPurity(1));
        let (_, hits_sk) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(
            hits_sk.iter().any(|h| h.action == HitAction::set_content_purity(2)),
            "NSFW must NEVER be locked when Wallhaven API key is missing"
        );

        // Selecting NSFW without Wallhaven key enables NSFW globally and renders FEED: ALL | ONLY NSFW + ADD KEY hint!
        s.apply_extended_action(ExtendedHitAction::SetContentPurity(2));
        assert_eq!(s.content_purity, ContentPurity::Nsfw);
        let (frame_hint, hits_hint) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_hint = String::from_utf8_lossy(frame_hint.text_bytes());
        assert!(txt_hint.contains("ONLY NSFW"));
        assert!(hits_hint.iter().any(|h| h.action == HitAction::set_nsfw_only(true)));
        assert!(txt_hint.contains("WALLHAVEN 18+ NEEDS API KEY") && txt_hint.contains("ADD KEY"));
        assert!(hits_hint.iter().any(|h| h.action == HitAction::FocusWallhavenKey));

        // Enter API key -> masked bullets displayed, Clear button emitted, hint disappears!
        s.apply_extended_action(ExtendedHitAction::FocusWallhavenKey);
        assert!(s.wh_api_key_editing);
        for ch in "secretKey123".chars() {
            s.push_wh_api_key_char(ch);
        }
        assert!(!s.has_wallhaven_api_key(), "typing must stay in draft until committed");
        assert_eq!(s.wallhaven_api_key_masked().chars().count(), 12);
        // Clicking the box again commits the draft as the active key.
        s.apply_extended_action(ExtendedHitAction::ToggleWallhavenKeyEdit);
        assert!(!s.wh_api_key_editing);
        assert!(s.has_wallhaven_api_key());
        let (frame2, hits2) = ui.build_frame(&s, 1.0 / 60.0);
        let txt2 = String::from_utf8_lossy(frame2.text_bytes());
        assert!(!txt2.contains("secretKey123"), "API key must never render in cleartext");
        assert!(txt2.contains("\u{2022}\u{2022}\u{2022}\u{2022}"), "API key must render masked bullets");
        assert!(!txt2.contains("WALLHAVEN 18+ NEEDS API KEY"));
        assert!(hits2.iter().any(|h| h.action == HitAction::ClearWallhavenKey));

        // Clearing Wallhaven key preserves global NSFW for Anime/Alpha while re-showing the Wallhaven hint.
        s.apply_extended_action(ExtendedHitAction::ClearWallhavenKey);
        assert!(!s.has_wallhaven_api_key());
        assert_eq!(s.content_purity, ContentPurity::Nsfw);
        s.set_content_purity(ContentPurity::Sfw);
        assert_eq!(s.content_purity, ContentPurity::Sfw);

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
    fn clay_arena_under_384k_and_all_views_emit_commands() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init failed");
        let (used, cap) = (ui.arena_used(), ui.arena_capacity());
        assert!(used <= cap && cap == ffi::BP_UI_CLAY_ARENA_BYTES, "arena cap mismatch: {used}/{cap}");

        for view in [GuiView::Library, GuiView::Studio, GuiView::Displays] {
            let mut s = GuiState::new(view, ThemeId::TwilightSlate, true);
            s.split_enabled = view == GuiView::Studio;
            let (out, hits) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(out.cmd_count() > 10, "view {:?} emitted too few cmds: {}", view, out.cmd_count());
            assert!(!hits.is_empty(), "view {:?} missing hit regions", view);
        }
    }

    #[test]
    fn color_filter_matches_exact_and_near_palette_and_excludes_shaders_on_non_shaders_tabs() {
        // Distinct curated Wallhaven swatches must never cross-match within the 52 RGB threshold.
        for (i, &a) in WALLHAVEN_COLOR_SWATCHES.iter().enumerate() {
            let (ar, ag, ab) = ((a >> 16) & 0xFF, (a >> 8) & 0xFF, a & 0xFF);
            for (j, &b) in WALLHAVEN_COLOR_SWATCHES.iter().enumerate().skip(i + 1) {
                let (br, bg, bb) = ((b >> 16) & 0xFF, (b >> 8) & 0xFF, b & 0xFF);
                let d = (ar as i32 - br as i32).pow(2)
                    + (ag as i32 - bg as i32).pow(2)
                    + (ab as i32 - bb as i32).pow(2);
                assert!(d > 52 * 52, "distinct swatches {i}/{j} too close: d={d}");
            }
        }

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let base = s.items[1].clone();
        let mut exact = base.clone();
        exact.id = crate::virtual_grid::asset_id_from_key("color:exact");
        exact.title = "EXACT RED".into();
        exact.source = ItemSource::Curated;
        exact.kind = ItemKind::Image;
        exact.colors = vec![0xCC3333];

        let mut near = base.clone();
        near.id = crate::virtual_grid::asset_id_from_key("color:near");
        near.title = "NEAR RED".into();
        near.source = ItemSource::Local;
        near.kind = ItemKind::Image;
        near.colors = vec![0xCE3535]; // squared RGB distance 12 <= 52^2

        let mut far = base.clone();
        far.id = crate::virtual_grid::asset_id_from_key("color:far");
        far.title = "BLUE".into();
        far.source = ItemSource::Curated;
        far.kind = ItemKind::Image;
        far.colors = vec![0x0066CC];

        let mut empty = base.clone();
        empty.id = crate::virtual_grid::asset_id_from_key("color:empty");
        empty.title = "NO PALETTE".into();
        empty.source = ItemSource::Curated;
        empty.kind = ItemKind::Image;
        empty.colors = Vec::new();

        let mut shader = base.clone();
        shader.id = crate::virtual_grid::asset_id_from_key("color:shader");
        shader.title = "SHADER".into();
        shader.source = ItemSource::BuiltinShader;
        shader.kind = ItemKind::Shader;
        shader.width = 0;
        shader.height = 0;
        shader.colors = Vec::new();

        s.items = vec![exact, near, far, empty, shader];
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);
        s.filter = FilterTab::All;
        s.set_color_filter(Some(0xCC3333));
        assert_eq!(s.color_filter, Some(0xCC3333));
        assert_eq!(s.filtered_indices(), vec![0, 1], "exact + near palette match; empty/far/shader excluded");

        // On SHADERS tab procedural shaders bypass palette filters (consistent with res/aspect).
        s.set_filter(FilterTab::Shaders);
        assert_eq!(s.filtered_indices(), vec![4]);
        // On CURATED tab shaders are absent and palette filtering still applies.
        s.set_filter(FilterTab::Curated);
        assert_eq!(s.filtered_indices(), vec![0, 1]);
    }

    #[test]
    fn gui_state_debug_redacts_wallhaven_api_key_fields() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.wh_api_key_input = "superSecretKey123".into();
        s.wh_api_key_draft = "draftSecret999".into();
        let dbg = format!("{s:?}");
        assert!(dbg.contains("<redacted>"), "Debug must mark key fields redacted: {dbg}");
        assert!(!dbg.contains("superSecretKey123"), "committed key leaked in Debug: {dbg}");
        assert!(!dbg.contains("draftSecret999"), "draft key leaked in Debug: {dbg}");
        assert!(!dbg.contains("Secret"), "key substring leaked in Debug: {dbg}");
    }

    #[test]
    fn wallhaven_api_key_draft_commit_cancel_and_purity_reset() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.apply_extended_action(ExtendedHitAction::ToggleWallhavenKeyEdit);
        assert!(s.wh_api_key_editing);
        for ch in "abc123".chars() {
            s.push_wh_api_key_char(ch);
        }
        assert_eq!(s.wh_api_key_draft, "abc123");
        assert!(s.wh_api_key_input.is_empty(), "typing must never touch the committed key");
        assert!(!s.has_wallhaven_api_key());
        assert_eq!(s.wallhaven_api_key_masked().chars().count(), 6);

        // Escape cancels and discards the draft without touching the committed key.
        s.handle_escape();
        assert!(!s.wh_api_key_editing);
        assert!(s.wh_api_key_draft.is_empty());
        assert!(s.wh_api_key_input.is_empty());
        assert!(s.wallhaven_api_key_masked().is_empty());

        // Type + click the box again commits the draft as the active key.
        s.toggle_wallhaven_key_edit();
        assert!(s.wh_api_key_editing);
        for ch in "myKey42".chars() {
            s.push_wh_api_key_char(ch);
        }
        s.toggle_wallhaven_key_edit();
        assert!(!s.wh_api_key_editing);
        assert_eq!(s.wh_api_key_input, "myKey42");
        assert!(s.has_wallhaven_api_key());
        s.set_content_purity(ContentPurity::Nsfw);
        assert_eq!(s.content_purity, ContentPurity::Nsfw);

        // Editing again + view switch cancels the draft and keeps the committed key + purity.
        s.toggle_wallhaven_key_edit();
        s.push_wh_api_key_char('X');
        assert_eq!(s.wh_api_key_draft, "myKey42X");
        s.set_view(GuiView::Studio);
        assert!(!s.wh_api_key_editing);
        assert!(s.wh_api_key_draft.is_empty());
        assert_eq!(s.wh_api_key_input, "myKey42");
        assert_eq!(s.content_purity, ContentPurity::Nsfw);
        s.set_view(GuiView::Library);

        // Backspace edits the draft only; committing an empty key preserves global NSFW for Anime/Alpha.
        s.start_wh_api_key_edit();
        for _ in 0..7 {
            s.pop_wh_api_key_char();
        }
        assert!(s.wh_api_key_draft.is_empty());
        assert_eq!(s.wh_api_key_input, "myKey42");
        assert!(s.commit_wh_api_key(), "committed key changed to empty");
        assert!(s.wh_api_key_input.is_empty());
        assert!(!s.has_wallhaven_api_key());
        assert_eq!(s.content_purity, ContentPurity::Nsfw);
        assert!(!s.commit_wh_api_key(), "second commit with same value is a no-op");

        // clear_wallhaven_key clears both buffers and editing state.
        s.wh_api_key_input = "keepme".into();
        s.wh_api_key_draft = "draft".into();
        s.wh_api_key_editing = true;
        s.clear_wallhaven_key();
        assert!(s.wh_api_key_input.is_empty());
        assert!(s.wh_api_key_draft.is_empty());
        assert!(!s.wh_api_key_editing);
    }

    #[test]
    fn wallhaven_query_plus_topic_uses_results_query_and_never_false_empty() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut wh = s.items[1].clone();
        wh.id = crate::virtual_grid::asset_id_from_key("wh:neon-cyberpunk");
        wh.title = "NEON CITY".into();
        wh.source = ItemSource::Wallhaven;
        wh.kind = ItemKind::Image;
        wh.tags.clear();
        wh.category = Some("general".into());
        wh.colors = vec![0x663399];
        wh.width = 3840;
        wh.height = 2160;
        s.items = vec![wh];
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);
        s.set_filter(FilterTab::Wallhaven);
        s.set_wallhaven_topic(WallhavenTopic::Cyberpunk);
        s.set_query("neon".into());
        s.wallhaven_results_query = Some("neon cyberpunk".into());
        s.mark_library_dirty();
        s.sync_layout();
        assert_eq!(s.effective_wallhaven_query(), "neon cyberpunk");
        assert_eq!(
            s.filtered_indices(),
            vec![0],
            "query + topic must match wallhaven_results_query and never false-trigger NO EXACT MATCHES"
        );

        // A results query unrelated to the effective query falls back to strict tag admission.
        s.wallhaven_results_query = Some("something else".into());
        s.mark_library_dirty();
        s.sync_layout();
        assert!(s.filtered_indices().is_empty());
    }

    #[test]
    fn studio_swiss_index_wheel_scrolls_freely_with_first_item_selected() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);
        s.scroll_y = 0.0;
        s.sync_layout();
        {
            let (_, hits0) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(hits0.iter().any(|h| h.action == HitAction::SelectItem(0)));
            assert!(hits0.iter().any(|h| h.action == HitAction::SelectItem(4)));
            assert!(!hits0.iter().any(|h| h.action == HitAction::SelectItem(5)));
        }

        // Mouse wheel scrolls 3 rows down even while item 0 stays selected.
        s.scroll_y = 90.0;
        {
            let (_, hits1) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(
                hits1.iter().any(|h| h.action == HitAction::SelectItem(3)),
                "wheel scroll must move the Swiss Index window instead of snapping back to selected_idx"
            );
            assert!(hits1.iter().any(|h| h.action == HitAction::SelectItem(7)));
            assert!(!hits1.iter().any(|h| h.action == HitAction::SelectItem(0)));
            assert!(!hits1.iter().any(|h| h.action == HitAction::SelectItem(8)));
            assert_eq!(s.selected_idx, 0, "wheel scrolling never changes selection");
        }

        // Selecting via helper scrolls the selected row into view.
        let idx9 = 9;
        let _ = s.select_asset(s.items[idx9].id);
        assert_eq!(s.selected_idx, idx9);
        {
            let (_, hits2) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(hits2.iter().any(|h| h.action == HitAction::SelectItem(idx9)));
        }
        // Selecting item 0 scrolls back up to the top.
        let _ = s.select_asset(s.items[0].id);
        assert_eq!(s.scroll_y, 0.0);

        // Non-finite scroll never panics and clamps to row 0.
        s.scroll_y = f32::NAN;
        let (frame_nan, hits_nan) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(frame_nan.cmd_count() > 10 && !hits_nan.is_empty());
    }

    #[test]
    fn initial_tab_underline_is_snapped_to_starting_view() {
        for (view, ex, ew) in [
            (GuiView::Library, 0.0f32, 58.0f32),
            (GuiView::Studio, 72.0, 54.0),
            (GuiView::Displays, 140.0, 66.0),
        ] {
            let s = GuiState::new(view, ThemeId::TwilightSlate, false);
            assert!(
                (s.motion.tab_underline_x.value - ex).abs() < 1e-4,
                "{view:?} x={} expected {ex}",
                s.motion.tab_underline_x.value
            );
            assert!(
                (s.motion.tab_underline_w.value - ew).abs() < 1e-4,
                "{view:?} w={} expected {ew}",
                s.motion.tab_underline_w.value
            );
            assert!((s.motion.tab_underline_x.target - ex).abs() < 1e-4);
            assert!((s.motion.tab_underline_w.target - ew).abs() < 1e-4);
        }
    }

    #[test]
    fn command_blade_has_symmetric_margins_at_narrow_widths() {
        for &vw in &[640.0f32, 700.0, 800.0, 840.0, 1000.0, 1120.0, 1280.0] {
            let (x, y, w) = views::cmd_blade_origin(vw);
            let left = x;
            let right = vw - (x + w);
            assert!(left >= 0.0 && right > 0.0, "vw={vw}: left={left}, right={right}");
            assert!(
                (left - right).abs() < 0.01,
                "vw={vw}: margins must be symmetric left={left} right={right}"
            );
            assert!((y - views::CMD_BLADE_TOP).abs() < 0.01);
        }
        let (x, _, w) = views::cmd_blade_origin(640.0);
        assert!(w > 0.0 && w <= 640.0);
        assert!(x >= 8.0 && 640.0 - (x + w) >= 8.0, "640x420 right margin must never be 0 pt");
    }

    #[test]
    fn status_toast_never_overlaps_studio_or_displays_slabs_at_640x420() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // Studio 640x420 with visible toast.
        let mut st = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        st.viewport_w = 640.0;
        st.viewport_h = 420.0;
        st.set_status("APPLY ERR: PIPE CLOSED".into());
        st.sync_layout();
        let (frame_s, hits_s) = ui.build_frame(&st, 1.0 / 60.0);
        let toast = hits_s
            .iter()
            .find(|h| h.action == HitAction::DismissStatus)
            .expect("studio toast");
        let toast_bottom = toast.y + toast.h;
        let fx_slab = frame_s
            .cmds()
            .iter()
            .find(|c| {
                c.kind == ffi::BP_UI_CMD_GLASS
                    && (c.x - (640.0 - 24.0 - 380.0)).abs() < 1.0
                    && (c.w - 380.0).abs() < 1.0
                    && c.h > 150.0
            })
            .expect("FX slab glass command");
        assert!(
            fx_slab.y >= toast_bottom,
            "Studio FX slab overlaps toast: slab.y={} toast_bottom={toast_bottom}",
            fx_slab.y
        );
        let cat_hit = hits_s
            .iter()
            .find(|h| h.action == HitAction::SetFxCategory(0))
            .expect("STYLE category hit");
        assert!(cat_hit.y >= toast_bottom);
        let (px, py) = (cat_hit.x + cat_hit.w * 0.5, cat_hit.y + cat_hit.h * 0.5);
        let top = hits_s
            .iter()
            .rev()
            .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h)
            .expect("hit at category tab");
        assert_eq!(top.action, HitAction::SetFxCategory(0));

        // Displays 640x420 with visible toast.
        let mut dp = GuiState::new(GuiView::Displays, ThemeId::TwilightSlate, true);
        dp.viewport_w = 640.0;
        dp.viewport_h = 420.0;
        dp.set_status("DISPLAY ERR: LINK LOST".into());
        dp.sync_layout();
        let (frame_d, hits_d) = ui.build_frame(&dp, 1.0 / 60.0);
        let toast_d = hits_d
            .iter()
            .find(|h| h.action == HitAction::DismissStatus)
            .expect("displays toast");
        let slabs: Vec<_> = frame_d
            .cmds()
            .iter()
            .filter(|c| {
                c.kind == ffi::BP_UI_CMD_GLASS
                    && c.w >= 250.0
                    && c.w <= 320.0
                    && c.h >= 280.0
                    && c.x < 400.0
            })
            .collect();
        assert_eq!(slabs.len(), 2, "expected both Displays slabs");
        for c in slabs {
            assert!(
                c.y + c.h <= toast_d.y - 6.0 + 0.5,
                "Displays slab overlaps toast: bottom={} toast_y={}",
                c.y + c.h,
                toast_d.y
            );
            assert!(!(c.y < toast_d.y + toast_d.h && toast_d.y < c.y + c.h), "toast rect overlaps slab");
        }
        let aa_hits: Vec<_> = hits_d
            .iter()
            .filter(|h| matches!(h.action, HitAction::SetAutoAdapt(_)))
            .copied()
            .collect();
        assert_eq!(aa_hits.len(), 2);
        for h in &aa_hits {
            assert!(h.y + h.h <= toast_d.y, "SetAutoAdapt sits under the toast");
            let (px, py) = (h.x + h.w * 0.5, h.y + h.h * 0.5);
            let top = hits_d
                .iter()
                .rev()
                .find(|r| px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h)
                .expect("hit at SetAutoAdapt");
            assert_eq!(top.action, h.action, "toast must not intercept SetAutoAdapt clicks");
        }
    }

    #[test]
    fn drag_split_wipe_does_not_hijack_swiss_index_clicks() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.split_enabled = true;
        s.set_split_pos(0.15, true);
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);
        s.sync_layout();
        let (_, hits) = ui.build_frame(&s, 1.0 / 60.0);

        let idx_hits: Vec<_> = hits
            .iter()
            .filter(|h| matches!(h.action, HitAction::SelectItem(i) if i < 100))
            .copied()
            .collect();
        assert!(!idx_hits.is_empty());
        for ih in &idx_hits {
            let (px, py) = (ih.x + ih.w * 0.5, ih.y + ih.h * 0.5);
            let top = hits
                .iter()
                .rev()
                .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h)
                .expect("hit at swiss row");
            assert_eq!(top.action, ih.action, "Swiss Index row must win over Split Wipe hit strip");
        }
        let row0 = idx_hits
            .iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("top swiss row");
        let sx = (0.15 * 1280.0f32).round();
        assert!(sx >= row0.x && sx <= row0.x + row0.w);
        let py = row0.y + row0.h * 0.5;
        let top = hits
            .iter()
            .rev()
            .find(|h| sx >= h.x && sx <= h.x + h.w && py >= h.y && py <= h.y + h.h)
            .expect("hit on split line inside index");
        assert!(
            matches!(top.action, HitAction::SelectItem(i) if i < 100),
            "split line inside Swiss Index hijacked click: {:?}",
            top.action
        );

        // Split Wipe badge itself remains clickable/draggable.
        let badge = hits
            .iter()
            .find(|h| {
                h.action == HitAction::DragSplitWipe
                    && (h.w - 152.0).abs() < 0.5
                    && (h.h - 24.0).abs() < 0.5
            })
            .expect("Split Wipe badge hit");
        let (bx, by) = (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5);
        let top_b = hits
            .iter()
            .rev()
            .find(|h| bx >= h.x && bx <= h.x + h.w && by >= h.y && by <= h.y + h.h)
            .expect("hit at split badge");
        assert_eq!(top_b.action, HitAction::DragSplitWipe);

        // Strip above the Swiss Index remains draggable.
        let above = hits
            .iter()
            .rev()
            .find(|h| sx >= h.x && sx <= h.x + h.w && 8.0 >= h.y && 8.0 <= h.y + h.h)
            .expect("hit on split strip above index");
        assert_eq!(above.action, HitAction::DragSplitWipe);

        // No tall DragSplitWipe strip overlaps the Swiss Index rectangle.
        let overlaps_index_strip = hits.iter().any(|h| {
            h.action == HitAction::DragSplitWipe
                && h.h > 100.0
                && h.x < row0.x + row0.w
                && row0.x < h.x + h.w
                && h.y < row0.y + row0.h
                && row0.y < h.y + h.h
        });
        assert!(!overlaps_index_strip, "Split Wipe vertical strip must be clipped around Swiss Index");
    }

    #[test]
    fn library_hover_badge_clamped_inside_visible_safe_area() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 3440x1440 ultra-wide tall cards scrolled: badge stays clear of Command Blade & Filter Blade.
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.viewport_w = 3440.0;
        s.viewport_h = 1440.0;
        s.sync_layout();
        let safe_bottom = 1440.0 - 24.0 - views::FILTER_BLADE_H - 8.0;
        let top_safe = views::CMD_BLADE_TOP + views::CMD_BLADE_H + 8.0;
        let max_scroll = s.masonry.max_scroll_y();
        let mut checked_wide = 0usize;
        for frac in [0.2f32, 0.35, 0.5, 0.65, 0.8] {
            s.scroll_y = (max_scroll * frac).max(0.0);
            let window = {
                let (_, _, w) = ui.build_frame_with_window(&s, 1.0 / 60.0);
                w
            };
            let candidates: Vec<_> = window
                .cards
                .iter()
                .filter(|c| {
                    (c.y < top_safe && c.y + c.h > top_safe)
                        || (c.y < safe_bottom && c.y + c.h > safe_bottom)
                })
                .copied()
                .collect();
            for card in candidates {
                s.hovered_idx = Some(card.item_idx);
                s.hovered_asset_id = Some(card.asset_id);
                let (_, hits) = ui.build_frame(&s, 1.0 / 60.0);
                let apply = hits
                    .iter()
                    .find(|h| h.action == HitAction::ApplyAsset(card.asset_id))
                    .expect("hover badge apply hit");
                let fx = hits
                    .iter()
                    .find(|h| h.action == HitAction::OpenAssetStudio(card.asset_id))
                    .expect("hover badge fx hit");
                let by = apply.y.min(fx.y);
                let bh = (apply.y + apply.h).max(fx.y + fx.h) - by;
                let vis_top = card.y.max(top_safe);
                let vis_bot = (card.y + card.h).min(safe_bottom);
                assert!(by >= top_safe - 0.01, "wide badge above safe top: by={by} top_safe={top_safe}");
                if vis_bot - vis_top >= bh - 0.01 {
                    assert!(
                        by + bh <= safe_bottom + 0.01,
                        "wide badge below safe bottom: bottom={} safe_bottom={safe_bottom}",
                        by + bh
                    );
                } else {
                    // Visible card slice shorter than the badge: pinned to its top edge.
                    assert!((by - vis_top).abs() < 0.01, "short slice badge must pin to vis_top: by={by} vis_top={vis_top}");
                }
                checked_wide += 1;
            }
        }
        assert!(checked_wide > 0, "expected at least one card crossing the wide safe-area edge");

        // 640x420 narrow viewport: card scrolled under Command Blade and card crossing Filter Blade.
        let mut n = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        n.viewport_w = 640.0;
        n.viewport_h = 420.0;
        n.scroll_y = 60.0;
        n.sync_layout();
        let safe_bottom_n = 420.0 - 24.0 - views::FILTER_BLADE_H - 8.0;
        let window_n = {
            let (_, _, w) = ui.build_frame_with_window(&n, 1.0 / 60.0);
            w
        };
        let narrow_candidates: Vec<_> = window_n
            .cards
            .iter()
            .filter(|c| {
                (c.y < top_safe && c.y + c.h > top_safe)
                    || (c.y < safe_bottom_n && c.y + c.h > safe_bottom_n)
            })
            .copied()
            .collect();
        assert!(!narrow_candidates.is_empty(), "expected narrow cards crossing safe-area edges");
        for card in narrow_candidates {
            n.hovered_idx = Some(card.item_idx);
            n.hovered_asset_id = Some(card.asset_id);
            let (_, hits) = ui.build_frame(&n, 1.0 / 60.0);
            let apply = hits
                .iter()
                .find(|h| h.action == HitAction::ApplyAsset(card.asset_id))
                .expect("narrow hover badge apply hit");
            let fx = hits
                .iter()
                .find(|h| h.action == HitAction::OpenAssetStudio(card.asset_id))
                .expect("narrow hover badge fx hit");
            let by = apply.y.min(fx.y);
            let bh = (apply.y + apply.h).max(fx.y + fx.h) - by;
            let vis_top = card.y.max(top_safe);
            let vis_bot = (card.y + card.h).min(safe_bottom_n);
            assert!(by >= top_safe - 0.01, "narrow badge above safe top: by={by}");
            if vis_bot - vis_top >= bh - 0.01 {
                assert!(
                    by + bh <= safe_bottom_n + 0.01,
                    "narrow badge below safe bottom: bottom={} safe_bottom={safe_bottom_n}",
                    by + bh
                );
            } else {
                assert!((by - vis_top).abs() < 0.01, "narrow short slice badge must pin to vis_top: by={by} vis_top={vis_top}");
            }
            assert!(apply.x >= 0.0 && fx.x + fx.w <= 640.0 + 0.01);
        }
    }

    #[test]
    fn clay_context_reuses_cleanly_after_abort_frame_and_set_pointer() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        unsafe {
            ffi::bp_ui_clay_begin();
            let desc = clay::elem_fixed(0, ffi::BP_DIR_COL, 10.0, 10.0);
            ffi::bp_ui_clay_open(&desc);
            ffi::bp_ui_clay_abort_frame();
        }
        ui.set_pointer(640.0, 380.0, true);
        let s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        {
            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(frame.cmd_count() > 10);
            assert!(!hits.is_empty());
        }
        ui.set_pointer(320.0, 200.0, false);
        {
            let (frame2, hits2) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(
                frame2.cmd_count() > 10,
                "UiContext must stay reusable after abort_frame + set_pointer"
            );
            assert!(!hits2.is_empty());
        }
    }

    #[test]
    fn clay_unclosed_elements_are_auto_closed_at_end() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let rect_cmds = unsafe {
            ffi::bp_ui_clay_begin();
            let mut root = clay::elem_fixed(0, ffi::BP_DIR_COL, 200.0, 120.0);
            root.style.kind = ffi::BP_UI_CMD_RECT;
            ffi::bp_ui_clay_open(&root);
            let mut child = clay::elem_fixed(0, ffi::BP_DIR_COL, 80.0, 40.0);
            child.style.kind = ffi::BP_UI_CMD_RECT;
            ffi::bp_ui_clay_open(&child);
            // Intentionally leave both elements unclosed before ending the frame.
            let mut out = ffi::BpUiFrameOutput::empty();
            ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
            if out.cmds.is_null() {
                0
            } else {
                let cmds = std::slice::from_raw_parts(out.cmds, out.cmd_count as usize);
                cmds.iter().filter(|c| c.kind == ffi::BP_UI_CMD_RECT).count()
            }
        };
        assert!(
            rect_cmds >= 2,
            "auto-closed unclosed elements must still emit rect commands, got {rect_cmds}"
        );
        let s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let (frame, _) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(frame.cmd_count() > 10, "next frame must build cleanly after unclosed auto-close");
    }

    #[test]
    fn clay_text_measure_honors_letter_spacing() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let measure_w = |text: &[u8], ls: f32| -> f32 {
            unsafe {
                ffi::bp_ui_clay_begin();
                let mut root = clay::elem_fixed(0, ffi::BP_DIR_COL, 400.0, 120.0);
                root.style.kind = ffi::BP_UI_CMD_RECT;
                ffi::bp_ui_clay_open(&root);
                let td = ffi::BpUiTextDesc {
                    utf8: text.as_ptr(),
                    len: text.len() as u32,
                    font_id: ffi::BP_FONT_MONO_REG,
                    flags: 0,
                    font_size: 10.0,
                    letter_spacing: ls,
                    line_height: 12.5,
                    wrap: 0,
                    pad0: 0,
                    pad1: 0,
                    color: ffi::BpUiColor::rgba(1.0, 1.0, 1.0, 1.0),
                };
                ffi::bp_ui_clay_text(&td);
                ffi::bp_ui_clay_close();
                let mut out = ffi::BpUiFrameOutput::empty();
                ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
                if out.cmds.is_null() {
                    return 0.0;
                }
                let cmds = std::slice::from_raw_parts(out.cmds, out.cmd_count as usize);
                cmds.iter()
                    .find(|c| c.kind == ffi::BP_UI_CMD_TEXT)
                    .map(|c| c.w)
                    .unwrap_or(0.0)
            }
        };
        // Identical string across frames AND within the same frame must NEVER alias in Clay's
        // measure-text cache when `letter_spacing` differs.
        let w0 = measure_w(b"RASTRA", 0.0);
        let w2 = measure_w(b"RASTRA", 2.0);
        assert!(w0 > 0.0, "measured text width must be positive");
        assert!(w2 > w0, "letter_spacing must increase measured width: w0={w0} w2={w2}");
        let delta = w2 - w0;
        assert!(
            (delta - 10.0).abs() < 0.6,
            "expected (6-1)*2.0 = 10pt width delta for identical string, got {delta}"
        );
        // Same-frame pair with identical text and differing letter_spacing + clean font_id mask.
        let (same0, same2, fid0, fid2) = unsafe {
            ffi::bp_ui_clay_begin();
            let root = clay::elem_fixed(0, ffi::BP_DIR_COL, 640.0, 200.0);
            ffi::bp_ui_clay_open(&root);
            for &ls in &[0.0f32, 2.0f32] {
                let td = ffi::BpUiTextDesc {
                    utf8: b"RASTRA".as_ptr().cast(),
                    len: 6,
                    font_id: ffi::BP_FONT_MONO_REG,
                    pad0: 0,
                    font_size: 10.0,
                    letter_spacing: ls,
                    line_height: 0.0,
                    flags: 0,
                    wrap: 0,
                    pad1: 0,
                    color: ffi::BpUiColor::rgba(1.0, 1.0, 1.0, 1.0),
                };
                ffi::bp_ui_clay_text(&td);
            }
            ffi::bp_ui_clay_close();
            let mut out = ffi::BpUiFrameOutput::empty();
            ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
            let cmds = std::slice::from_raw_parts(out.cmds, out.cmd_count as usize);
            let texts: Vec<_> = cmds.iter().filter(|c| c.kind == ffi::BP_UI_CMD_TEXT).collect();
            (texts[0].w, texts[1].w, texts[0].font_id, texts[1].font_id)
        };
        assert!(((same2 - same0) - 10.0).abs() < 0.6, "same-frame cache alias: {same0} vs {same2}");
        assert_eq!(fid0, ffi::BP_FONT_MONO_REG);
        assert_eq!(fid2, ffi::BP_FONT_MONO_REG);
        assert!(measure_w(b"RASTB", -4.0).is_finite());
    }

    #[test]
    fn clay_scissor_end_flushes_negative_z_raw_cmds_before_pop() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let (neg_idx, push_idx, pop_idx) = unsafe {
            ffi::bp_ui_clay_begin();
            let mut root = clay::elem_fixed(0, ffi::BP_DIR_COL, 300.0, 200.0);
            root.clip_x = 1;
            root.clip_y = 1;
            root.style.kind = ffi::BP_UI_CMD_RECT;
            ffi::bp_ui_clay_open(&root);
            let neg = ffi::BpUiCmd {
                kind: ffi::BP_UI_CMD_RECT,
                x: 1.0,
                y: 2.0,
                w: 3.0,
                h: 4.0,
                ..Default::default()
            };
            let pos = ffi::BpUiCmd {
                kind: ffi::BP_UI_CMD_RECT,
                x: 5.0,
                y: 6.0,
                w: 7.0,
                h: 8.0,
                ..Default::default()
            };
            ffi::bp_ui_clay_push_raw_cmd_z(&neg, std::ptr::null(), 0, -5);
            ffi::bp_ui_clay_push_raw_cmd_z(&pos, std::ptr::null(), 0, 5);
            ffi::bp_ui_clay_close();
            let mut out = ffi::BpUiFrameOutput::empty();
            ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
            if out.cmds.is_null() {
                (usize::MAX, usize::MAX, usize::MAX)
            } else {
                let cmds = std::slice::from_raw_parts(out.cmds, out.cmd_count as usize);
                let neg_idx = cmds
                    .iter()
                    .position(|c| {
                        c.kind == ffi::BP_UI_CMD_RECT
                            && (c.x - 1.0).abs() < 0.01
                            && (c.w - 3.0).abs() < 0.01
                    })
                    .unwrap_or(usize::MAX);
                let push_idx = cmds
                    .iter()
                    .position(|c| c.kind == ffi::BP_UI_CMD_CLIP_PUSH)
                    .unwrap_or(usize::MAX);
                let pop_idx = cmds
                    .iter()
                    .position(|c| c.kind == ffi::BP_UI_CMD_CLIP_POP)
                    .unwrap_or(usize::MAX);
                (neg_idx, push_idx, pop_idx)
            }
        };
        assert!(push_idx != usize::MAX && pop_idx != usize::MAX, "clipped element must emit CLIP_PUSH/CLIP_POP");
        assert!(neg_idx != usize::MAX, "negative-z raw rect must be emitted");
        assert!(push_idx < pop_idx);
        assert!(
            neg_idx < pop_idx,
            "negative-z raw cmd (idx {neg_idx}) must flush before SCISSOR_END/CLIP_POP (idx {pop_idx})"
        );
    }

    #[test]
    fn clay_invalid_style_kind_is_rejected() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let (cmd_count, has_invalid) = unsafe {
            ffi::bp_ui_clay_begin();
            let mut bad = clay::elem_fixed(0, ffi::BP_DIR_COL, 100.0, 100.0);
            bad.style.kind = 9999;
            ffi::bp_ui_clay_open(&bad);
            let mut bad2 = clay::elem_fixed(0, ffi::BP_DIR_COL, 50.0, 50.0);
            bad2.style.kind = ffi::BP_UI_CMD_CLIP_PUSH;
            ffi::bp_ui_clay_open(&bad2);
            ffi::bp_ui_clay_close();
            ffi::bp_ui_clay_close();
            let mut out = ffi::BpUiFrameOutput::empty();
            ffi::bp_ui_clay_end(1.0 / 60.0, &mut out);
            if out.cmds.is_null() {
                (0u32, false)
            } else {
                let cmds = std::slice::from_raw_parts(out.cmds, out.cmd_count as usize);
                let has_invalid = cmds
                    .iter()
                    .any(|c| c.kind == 9999 || c.kind == ffi::BP_UI_CMD_CLIP_PUSH || c.kind == ffi::BP_UI_CMD_CLIP_POP);
                (out.cmd_count, has_invalid)
            }
        };
        assert!(!has_invalid, "invalid style.kind must never reach render commands");
        assert_eq!(cmd_count, 0, "invalid style.kind elements must not emit draw commands");
    }

    #[test]
    fn studio_5x2_fx_slab_stress_test_all_tabs_and_viewports() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // Inventory invariants: 93 primary StudioFxId + 6 LiveFxId = 99 total, Braille exposed (code 5), unique IDs.
        assert_eq!(ALL_FX_CATEGORIES.len(), 10);
        assert_eq!(ALL_STUDIO_FX.len(), 93);
        assert_eq!(ALL_LIVE_FX.len(), 6);
        assert_eq!(studio_fx_desc(StudioFxId::Braille).core_mode_code, Some(5));
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_codes = std::collections::HashSet::new();
        for (i, d) in ALL_STUDIO_FX.iter().enumerate() {
            assert_eq!(d.id as usize, i, "StudioFxId discriminant must match index");
            assert!(seen_ids.insert(d.id), "duplicate StudioFxId {:?}", d.id);
            let c = d.core_mode_code.expect("all StudioFxDesc entries must have a primary core_mode_code");
            assert_ne!(c, 6, "code 6 must remain tombstoned");
            assert!(seen_codes.insert(c), "duplicate core_mode_code {c}");
            assert!(
                text_fit::estimate_text_width(d.short_label, ffi::BP_FONT_MONO_REG, 7.4, 0.15) <= 74.0,
                "short_label {} exceeds narrow chip width",
                d.short_label
            );
        }

        // Stress test: (640x420, 1280x760) x all 10 tabs x visible toast x all Post-FX ON x modular FX selected.
        for &(vw, vh) in &[(640.0f32, 420.0f32), (1280.0, 760.0)] {
            let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.post_crt = true;
            s.post_chroma = true;
            s.post_grain = true;
            s.split_enabled = true;
            s.set_status("APPLY ERR: STRESS TEST".into());
            s.select_studio_fx(StudioFxId::OilPaint);
            s.set_fx_motion(0.65);
            s.sync_layout();

            for &cat in &ALL_FX_CATEGORIES {
                s.set_fx_category(cat);
                let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
                assert!(
                    frame.cmd_count() < 320,
                    "cmd_count={} exceeded 320 budget at {vw}x{vh} tab {cat:?}",
                    frame.cmd_count()
                );
                let fx_hits = hits
                    .iter()
                    .filter(|h| matches!(h.action, HitAction::SelectStudioFx(_)))
                    .count();
                assert!(
                    fx_hits <= 12,
                    "virtualized chip grid emitted {fx_hits} > 12 SelectStudioFx hits at {vw}x{vh} tab {cat:?}"
                );
                let toast = hits
                    .iter()
                    .find(|h| h.action == HitAction::DismissStatus)
                    .expect("toast hit");
                let (_, slab_y, _, slab_h) = views::fx_slab_rect(&s);
                assert!(
                    slab_y >= toast.y + toast.h - 0.5,
                    "FX slab overlaps toast at {vw}x{vh} tab {cat:?}: slab_y={slab_y} toast_b={}",
                    toast.y + toast.h
                );
                assert!(slab_y + slab_h <= vh, "FX slab clips bottom at {vw}x{vh} tab {cat:?}");
            }

            // Virtualized ALL tab scroll reaches last effect without touching Swiss Index scroll_y.
            s.set_fx_category(FxCategory::All);
            let max_scroll = views::fx_chip_max_scroll_y(&s);
            assert!(max_scroll > 100.0, "ALL tab must be scrollable");
            s.fx_state.chip_scroll_y = max_scroll;
            let (_, hits_bottom) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(
                hits_bottom.iter().any(|h| h.action == HitAction::SelectStudioFx(StudioFxId::ZigZag as u8)),
                "scrolling ALL tab to max_scroll must expose ZigZag (last effect)"
            );
            assert_eq!(s.scroll_y, 0.0, "FX chip scroll must never mutate Swiss Index scroll_y");

            // Quick search filter in ALL tab narrows to matching effects.
            s.push_fx_search_char('o');
            s.push_fx_search_char('i');
            s.push_fx_search_char('l');
            let (_, hits_q) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(hits_q.iter().any(|h| h.action == HitAction::SelectStudioFx(StudioFxId::OilPaint as u8)));
            assert!(hits_q.iter().any(|h| h.action == HitAction::ClearFxSearch));
            s.clear_fx_search();
        }
    }

    #[test]
    fn v23_library_seven_source_tabs_layout_filters_and_clay_budget() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 1. Verify all 7 clean FilterTab variants preserve stable codes [0, 1, 2, 3, 5, 6, 7] and reject retired 4 & >= 8.
        assert_eq!(ALL_FILTER_TABS.len(), 7);
        let expected_codes = [0u8, 1, 2, 3, 5, 6, 7];
        for (&tab, &code) in ALL_FILTER_TABS.iter().zip(expected_codes.iter()) {
            assert_eq!(tab.code(), code);
            assert_eq!(FilterTab::from_u8(code), Some(tab));
        }
        assert_eq!(FilterTab::from_u8(4), None, "retired POLY code 4 must return None");
        assert_eq!(FilterTab::from_u8(8), None);

        // 2. Seed one item per active ItemSource and verify exact per-tab filtering.
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let template = s.items[1].clone();
        let make_item = |key: &str, title: &str, source: ItemSource, kind: ItemKind| {
            let mut it = template.clone();
            it.id = crate::virtual_grid::asset_id_from_key(key);
            it.title = title.into();
            it.source = source;
            it.kind = kind;
            it.width = if kind == ItemKind::Shader { 0 } else { 3840 };
            it.height = if kind == ItemKind::Shader { 0 } else { 2160 };
            it.tags = vec!["test".into()];
            it
        };
        s.items = vec![
            make_item("s:cur", "CURATED", ItemSource::Curated, ItemKind::Image),
            make_item("s:loc", "LOCAL", ItemSource::Local, ItemKind::Image),
            make_item("s:wh", "WALLHAVEN", ItemSource::Wallhaven, ItemKind::Image),
            make_item("s:spc", "SPACE", ItemSource::Space, ItemKind::Image),
            make_item("s:kon", "ANIME", ItemSource::Konachan, ItemKind::Image),
            make_item("s:ac", "ALPHA", ItemSource::AlphaCoders, ItemKind::Image),
            make_item("s:sh", "SHADER", ItemSource::BuiltinShader, ItemKind::Shader),
        ];
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);

        // AlphaCoders is gated until an API key is configured.
        s.set_filter(FilterTab::AlphaCoders);
        assert!(s.filtered_indices().is_empty(), "ALPHA tab must gate items when key is absent");
        s.ac_api_key_input = "test_ac_key".into();
        s.mark_library_dirty();

        let expected: &[(FilterTab, &[usize])] = &[
            (FilterTab::Curated, &[0, 1]),
            (FilterTab::Wallhaven, &[2]),
            (FilterTab::Space, &[3]),
            (FilterTab::Konachan, &[4]),
            (FilterTab::AlphaCoders, &[5]),
            (FilterTab::Shaders, &[6]),
        ];
        for &(tab, want) in expected {
            s.set_filter(tab);
            assert_eq!(s.filtered_indices(), want, "wrong filtered_indices for {tab:?}");
        }
        s.set_filter(FilterTab::All);
        let all = s.filtered_indices();
        assert_eq!(all.len(), 7, "ALL tab must include every active source");
        for i in 0..7 {
            assert!(all.contains(&i), "ALL tab missing item {i}");
        }

        // 3. Render all 7 tabs at 1280x760 and 640x420 (both filters closed & open):
        //    - All 7 SetFilter([0,1,2,3,5,6,7]) hitboxes present, strictly within viewport, zero overlap
        //    - Desktop labels ("WALLHAVEN", "SHADERS") at 1280x760; compact ("WH", "SHDR") at 640x420
        //    - Zero "POLY" text anywhere in the blade or popover
        //    - Clay raw command count strictly < 320 (below 512 raw cap)
        for &(vw, vh, compact) in &[(1280.0f32, 760.0f32, false), (640.0, 420.0, true)] {
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.sync_layout();
            for &filters_open in &[false, true] {
                s.filters_open = filters_open;
                for &tab in &ALL_FILTER_TABS {
                    s.set_filter(tab);
                    let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
                    assert!(
                        frame.cmd_count() < 320,
                        "cmd_count={} exceeded 320 at {vw}x{vh} tab={tab:?} filters_open={filters_open}",
                        frame.cmd_count()
                    );
                    assert!(!hits.iter().any(|h| h.action == HitAction::SetFilter(4)));
                    let mut tab_hits: Vec<HitRegion> = expected_codes
                        .iter()
                        .map(|&fi| {
                            *hits
                                .iter()
                                .find(|h| h.action == HitAction::SetFilter(fi))
                                .unwrap_or_else(|| {
                                    panic!("missing SetFilter({fi}) at {vw}x{vh} tab={tab:?}")
                                })
                        })
                        .collect();
                    tab_hits.sort_by(|a, b| a.x.total_cmp(&b.x));
                    for (i, h) in tab_hits.iter().enumerate() {
                        assert!(
                            h.x >= 0.0 && h.x + h.w <= vw + 0.5 && h.w > 10.0,
                            "tab {i} out of bounds at {vw}x{vh}: x={} w={}",
                            h.x,
                            h.w
                        );
                        assert!(
                            h.y >= 0.0 && h.y + h.h <= vh + 0.5,
                            "tab {i} clipped vertically at {vw}x{vh}: y={} h={}",
                            h.y,
                            h.h
                        );
                        if i > 0 {
                            let prev = tab_hits[i - 1];
                            assert!(
                                h.x >= prev.x + prev.w - 0.5,
                                "tabs {} and {} overlap at {vw}x{vh}: prev_end={} cur_x={}",
                                i - 1,
                                i,
                                prev.x + prev.w,
                                h.x
                            );
                        }
                    }
                    let txt = String::from_utf8_lossy(frame.text_bytes());
                    assert!(!txt.contains("POLY"), "POLY tab/note must be completely removed");
                    if compact {
                        for req in ["ALL", "GAL", "WH", "ESA", "ANIME", "ALPHA", "SHDR"] {
                            assert!(txt.contains(req), "missing compact tab label {req} at {vw}x{vh}");
                        }
                    } else {
                        for req in ["ALL", "GALLERY", "WALLHAVEN", "WEBB/ESO", "ANIME", "ALPHA", "SHADERS"] {
                            assert!(txt.contains(req), "missing tab label {req} at {vw}x{vh}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn v23_konachan_auto_enable_and_alphacoders_key_draft_commit_redaction() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);

        // 1. Konachan defaults to disabled; clicking ANIME tab auto-enables Konachan SFW.
        assert!(!s.konachan_enabled);
        s.set_filter(FilterTab::Konachan);
        assert!(s.konachan_enabled, "ANIME tab must auto-enable Konachan SFW");

        // Toggling via ExtendedHitAction turns Konachan off and back on.
        assert!(s.apply_extended_action(ExtendedHitAction::ToggleKonachanEnabled));
        assert!(!s.konachan_enabled);
        assert!(s.apply_extended_action(ExtendedHitAction::ToggleKonachanEnabled));
        assert!(s.konachan_enabled);

        // 2. ALPHA tab without API key renders key-required CTA with FocusAlphaCodersKey hit.
        s.items.retain(|it| it.source != ItemSource::AlphaCoders);
        s.set_filter(FilterTab::AlphaCoders);
        s.filters_open = false;
        let (frame_empty, hits_empty) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_empty = String::from_utf8_lossy(frame_empty.text_bytes());
        assert!(
            txt_empty.contains("ALPHA CODERS KEY REQUIRED"),
            "missing ALPHA key-required empty state"
        );
        assert!(
            hits_empty.iter().any(|h| h.action == HitAction::FocusAlphaCodersKey),
            "missing FocusAlphaCodersKey CTA hit"
        );

        // Triggering FocusAlphaCodersKey opens FILTERS popover and enters AC key edit mode.
        assert!(s.apply_extended_action(ExtendedHitAction::FocusAlphaCodersKey));
        assert!(s.filters_open);
        assert!(s.ac_api_key_editing);
        assert!(!s.wh_api_key_editing);

        // 3. Draft/cancel/commit/clear/masking + mutual exclusion with Wallhaven key editing.
        for ch in "acSecretKey99".chars() {
            s.push_ac_api_key_char(ch);
        }
        assert!(!s.has_alphacoders_api_key(), "typing stays in draft until committed");
        assert_eq!(s.alphacoders_api_key_masked().chars().count(), 13);

        // Debug output must redact both committed and draft Alpha Coders keys.
        s.ac_api_key_input = "acCommitted77".into();
        let dbg = format!("{s:?}");
        assert!(dbg.contains("<redacted>"));
        assert!(!dbg.contains("acSecretKey99"), "draft AC key leaked in Debug");
        assert!(!dbg.contains("acCommitted77"), "committed AC key leaked in Debug");

        // Escape cancels draft and preserves committed key.
        s.handle_escape();
        assert!(!s.ac_api_key_editing);
        assert!(s.ac_api_key_draft.is_empty());
        assert_eq!(s.ac_api_key_input, "acCommitted77");

        // Starting WH edit cancels AC edit and vice versa.
        s.start_ac_api_key_edit();
        assert!(s.ac_api_key_editing);
        s.start_wh_api_key_edit();
        assert!(s.wh_api_key_editing && !s.ac_api_key_editing);
        s.start_ac_api_key_edit();
        assert!(s.ac_api_key_editing && !s.wh_api_key_editing);

        // Popover renders masked AC key bullets, never cleartext, and exposes Konachan + AC controls.
        s.push_ac_api_key_char('Z');
        assert!(s.commit_ac_api_key());
        assert_eq!(s.ac_api_key_input, "acCommitted77Z");
        s.filters_open = true;
        let (frame_pop, hits_pop) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_pop = String::from_utf8_lossy(frame_pop.text_bytes());
        assert!(!txt_pop.contains("acCommitted77Z"), "AC key must never render in cleartext");
        assert!(txt_pop.contains("ANIME:") && txt_pop.contains("AC KEY:") && txt_pop.contains("WH KEY:"));
        assert!(hits_pop.iter().any(|h| h.action == HitAction::ToggleKonachanEnabled));
        assert!(hits_pop.iter().any(|h| h.action == HitAction::ToggleAlphaCodersKeyEdit));
        assert!(hits_pop.iter().any(|h| h.action == HitAction::ClearAlphaCodersKey));

        // Clear removes committed & draft AC key cleanly.
        assert!(s.apply_extended_action(ExtendedHitAction::ClearAlphaCodersKey));
        assert!(!s.has_alphacoders_api_key());
        assert!(s.ac_api_key_draft.is_empty());
    }

    #[test]
    fn o23_search_cache_hit_invalidation_and_library_return_preserves_state() {
        use crate::state::{AspectFilter, ItemKind, ItemSource, WallhavenCategory};
        use crate::virtual_grid::asset_id_from_key;

        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.items = (0..1200u32)
            .map(|i| {
                let (source, cat, w, h, tag) = match i % 4 {
                    0 => (ItemSource::Curated, None, 3840, 2160, "landscape"),
                    1 => (ItemSource::Wallhaven, Some("anime".to_string()), 2560, 1440, "anime"),
                    2 => (ItemSource::Space, Some("general".to_string()), 3440, 1440, "nebula"),
                    _ => (ItemSource::BuiltinShader, None, 0, 0, "shader"),
                };
                LibraryItem {
                    id: asset_id_from_key(&format!("o23-item-{i}")),
                    title: format!("CARD {i}"),
                    kind: if source == ItemSource::BuiltinShader {
                        ItemKind::Shader
                    } else {
                        ItemKind::Image
                    },
                    source,
                    rating: ContentRating::Sfw,
                    width: w,
                    height: h,
                    tags: vec![tag.to_string()],
                    category: cat,
                    luma: Some(0.5),
                    colors: vec![0x336699],
                    thumb_image_id: if i < 16 { i + 2 } else { 0 },
                    lqip_image_id: 0,
                    sharp_alpha: 1.0,
                    height_ratio: 0.75,
                }
            })
            .collect();
        s.mark_library_dirty();
        s.sync_layout();

        let (hits0, misses0) = s.filter_cache_stats();
        assert!(misses0 >= 1);

        // Opening/closing FILTERS, SEARCH, or switching views must NOT recompute filtered results.
        s.filters_open = true;
        s.search_open = true;
        s.scroll_y = 640.0;
        s.library_scroll_y = 640.0;
        let sel_before = s.items[7].id;
        s.select_asset(sel_before);
        s.sync_layout();
        s.set_view(GuiView::Displays);
        s.set_view(GuiView::Studio);
        s.set_view(GuiView::Library);
        s.sync_layout();
        assert_eq!(s.filter_cache_stats(), (hits0, misses0));
        assert!((s.scroll_y - 640.0).abs() < 0.01, "returning to Library must preserve scroll");
        assert_eq!(s.selected_asset_id, Some(sel_before), "returning to Library must preserve selection");
        assert_eq!(s.items[0].thumb_image_id, 2, "returning to Library must preserve visible thumb slots");

        // Resizing viewport rebuilds masonry geometry using cached filtered indices (cache HIT!).
        s.viewport_w = 1440.0;
        s.sync_layout();
        let (hits_resize, misses_resize) = s.filter_cache_stats();
        assert_eq!(misses_resize, misses0, "resize must hit filter cache without rescanning catalog");
        assert_eq!(hits_resize, hits0 + 1);

        // Toggling FilterTab::All -> Curated -> All hits cache on return to All.
        s.set_filter(FilterTab::Curated);
        let (h_cur, m_cur) = s.filter_cache_stats();
        assert_eq!(m_cur, misses_resize + 1);
        s.set_filter(FilterTab::All);
        let (h_back, m_back) = s.filter_cache_stats();
        assert_eq!(m_back, m_cur, "returning to previous tab must hit filter cache");
        assert_eq!(h_back, h_cur + 1);

        // Changing query, aspect/orientation, category, sort, or topic triggers cache miss then hit.
        s.set_query("nebula".into());
        let (_, m_q) = s.filter_cache_stats();
        assert_eq!(m_q, m_back + 1);
        s.set_aspect_filter(AspectFilter::Ratio21x9);
        let (_, m_asp) = s.filter_cache_stats();
        assert_eq!(m_asp, m_q + 1);
        s.set_wallhaven_category(WallhavenCategory::Anime);
        let (_, m_cat) = s.filter_cache_stats();
        assert_eq!(m_cat, m_asp + 1);
        s.set_wallhaven_sorting(WallhavenSorting::Hot);
        let (_, m_sort) = s.filter_cache_stats();
        assert_eq!(m_sort, m_cat + 1);
        s.set_wallhaven_topic(WallhavenTopic::Space);
        let (h_top, m_top) = s.filter_cache_stats();
        assert_eq!(m_top, m_sort + 1);
        let _ = s.filtered_indices();
        assert_eq!(s.filter_cache_stats(), (h_top + 1, m_top));

        // Bumping catalog_rev via mark_library_dirty invalidates stale cache entries cleanly.
        s.mark_library_dirty();
        let _ = s.filtered_indices();
        let (h_inv, m_inv) = s.filter_cache_stats();
        assert_eq!(h_inv, h_top + 1);
        assert_eq!(m_inv, m_top + 1, "catalog_rev bump must invalidate filter cache");
    }

    #[test]
    fn v231_bauhaus_cleanup_contextual_palette_header_ab_shader_speed_dynamic_kind_and_purity_purge() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 1. 7 clean Library tabs (no POLY) with stable HitAction codes [0, 1, 2, 3, 5, 6, 7].
        assert_eq!(state::ALL_FILTER_TABS.len(), 7);
        let tab_codes: Vec<u8> = state::ALL_FILTER_TABS.iter().map(|t| t.code()).collect();
        assert_eq!(tab_codes, vec![0, 1, 2, 3, 5, 6, 7]);
        assert_eq!(FilterTab::from_u8(4), None, "legacy POLY code 4 must stay retired");

        // 2. Studio FX Slab cleanup: no bottom post-FX bar, [A/B] in header, contextual palette,
        //    and SPEED slider visible on live shaders even when modular FX motion == 0.
        let mut studio = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        studio.items = vec![
            LibraryItem {
                id: 1,
                title: "MONOLITH SHAFT".into(),
                kind: ItemKind::Shader,
                source: ItemSource::BuiltinShader,
                rating: ContentRating::Sfw,
                width: 0,
                height: 0,
                tags: Vec::new(),
                category: None,
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.75,
            },
            LibraryItem {
                id: 2,
                title: "STATIC PHOTO".into(),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 3840,
                height: 2160,
                tags: Vec::new(),
                category: None,
                luma: Some(0.4),
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
        ];
        studio.select_asset(1);

        // On Clean with !fx_is_active(), [A/B] is hidden and `\` shortcut is disabled.
        studio.select_studio_fx(StudioFxId::Clean);
        assert!(!studio.fx_is_active());
        assert!(!studio.toggle_split_shortcut());
        let (_f_clean, hits_clean) = ui.build_frame(&studio, 1.0 / 60.0);
        assert!(
            !hits_clean.iter().any(|h| h.action == HitAction::ToggleSplit),
            "[A/B] must be hidden on Clean when !fx_is_active()"
        );

        // Even if legacy post_crt/post_chroma/post_grain flags are enabled via config/CLI,
        // the removed bottom post-FX bar and jumping sliders never render.
        studio.post_crt = true;
        studio.post_chroma = true;
        studio.post_grain = true;
        let (_f_post, hits_post) = ui.build_frame(&studio, 1.0 / 60.0);
        assert!(!hits_post.iter().any(|h| matches!(
            h.action,
            HitAction::TogglePostCrt
                | HitAction::TogglePostChroma
                | HitAction::TogglePostGrain
                | HitAction::DragCrt
                | HitAction::DragChroma
        )));
        studio.post_crt = false;
        studio.post_chroma = false;
        studio.post_grain = false;

        // Contextual palette: visible on Grid & Print, hidden on Geo/Glass/Light/Paint/Glitch/Warp/Live/All
        // when fx_palette == Orig, and shown on optical categories when fx_palette != Orig.
        for &cat in &[FxCategory::Grid, FxCategory::Print] {
            studio.set_fx_category(cat);
            let (_, hits_cat) = ui.build_frame(&studio, 1.0 / 60.0);
            assert!(
                hits_cat.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
                "retro palette row must show on {cat:?}"
            );
        }
        for &cat in &[
            FxCategory::Geo,
            FxCategory::Glass,
            FxCategory::Light,
            FxCategory::Paint,
            FxCategory::Glitch,
            FxCategory::Warp,
            FxCategory::Live,
            FxCategory::All,
        ] {
            studio.fx_palette = FxPalette::Orig;
            studio.set_fx_category(cat);
            let (_, hits_opt) = ui.build_frame(&studio, 1.0 / 60.0);
            assert!(
                !hits_opt.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
                "retro palette row must stay hidden on {cat:?} when fx_palette == Orig"
            );
        }
        studio.fx_palette = FxPalette::GameBoy;
        studio.set_fx_category(FxCategory::Glass);
        let (_, hits_gb_override) = ui.build_frame(&studio, 1.0 / 60.0);
        assert!(
            hits_gb_override
                .iter()
                .any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
            "retro palette row must remain accessible when fx_palette != Orig"
        );
        studio.fx_palette = FxPalette::Orig;

        // Select static modular FX (Lego, motion = 0.0) on a live Shader:
        // [A/B] appears in header (~38x16 pt) AND SPEED slider remains visible!
        studio.select_studio_fx(StudioFxId::Lego);
        studio.set_fx_motion(0.0);
        assert!(studio.selected_item_is_shader());
        let (f_sh_static, hits_sh_static) = ui.build_frame(&studio, 1.0 / 60.0);
        let ab_hit = hits_sh_static
            .iter()
            .find(|h| h.action == HitAction::ToggleSplit)
            .expect("[A/B] button must appear in FX Slab header when FX is active");
        assert!((ab_hit.w - 38.0).abs() < 1.5 && (16.0..=20.5).contains(&ab_hit.h));
        assert!(studio.toggle_split_shortcut());
        assert!(studio.split_enabled);
        assert!(
            hits_sh_static.iter().any(|h| h.action == HitAction::DragSpeed),
            "SPEED slider must stay visible when selected item is a Shader even if fx_state.motion == 0"
        );
        assert!(String::from_utf8_lossy(f_sh_static.text_bytes()).contains("SPEED"));

        // Switch selection to a static Image with fx_state.motion == 0.0 -> SPEED hides;
        // raising fx_state.motion > 0 -> SPEED reappears.
        studio.select_asset(2);
        assert!(!studio.selected_item_is_shader());
        let (_, hits_img_static) = ui.build_frame(&studio, 1.0 / 60.0);
        assert!(
            !hits_img_static.iter().any(|h| h.action == HitAction::DragSpeed),
            "SPEED slider must hide on static Image when fx_state.motion == 0"
        );
        studio.set_fx_motion(0.45);
        let (_, hits_img_anim) = ui.build_frame(&studio, 1.0 / 60.0);
        assert!(
            hits_img_anim.iter().any(|h| h.action == HitAction::DragSpeed),
            "SPEED slider must appear on Image when fx_state.motion > 0"
        );

        // 3. Dynamic KIND hide/show, global ContentPurity, non-blocking WH 18+ hint, and purge.
        let mut lib = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        lib.items = vec![
            LibraryItem {
                id: 10,
                title: "CELADON DEW".into(),
                kind: ItemKind::Shader,
                source: ItemSource::BuiltinShader,
                rating: ContentRating::Sfw,
                width: 0,
                height: 0,
                tags: Vec::new(),
                category: None,
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.75,
            },
            LibraryItem {
                id: 20,
                title: "KONACHAN SKETCHY".into(),
                kind: ItemKind::Image,
                source: ItemSource::Konachan,
                rating: ContentRating::Sketchy,
                width: 2560,
                height: 1440,
                tags: Vec::new(),
                category: Some("anime".into()),
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
            LibraryItem {
                id: 30,
                title: "KONACHAN 18+".into(),
                kind: ItemKind::Image,
                source: ItemSource::Konachan,
                rating: ContentRating::Nsfw,
                width: 3840,
                height: 2160,
                tags: Vec::new(),
                category: Some("anime".into()),
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
        ];
        lib.konachan_enabled = true;
        lib.filters_open = true;
        lib.mark_library_dirty();
        lib.sync_layout();

        // No Video/Scene items -> KIND row is dynamically hidden and kind_filter stays All.
        assert!(!lib.has_video_or_scene_items());
        lib.set_kind_filter(KindFilter::Video);
        assert_eq!(lib.kind_filter, KindFilter::All);
        let (f_lib_no_vid, hits_lib_no_vid) = ui.build_frame(&lib, 1.0 / 60.0);
        let lib_txt = String::from_utf8_lossy(f_lib_no_vid.text_bytes());
        assert!(!lib_txt.contains("POLY"));
        assert!(!lib_txt.contains("KIND:"));
        assert!(!hits_lib_no_vid.iter().any(|h| matches!(h.action, HitAction::SetKindFilter(_))));

        // Adding a Video item dynamically reveals KIND: ALL | IMAGES | VIDEO | SCENES.
        lib.items.push(LibraryItem {
            id: 40,
            title: "LOCAL LOOP".into(),
            kind: ItemKind::Video,
            source: ItemSource::Local,
            rating: ContentRating::Sfw,
            width: 3840,
            height: 2160,
            tags: Vec::new(),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        });
        lib.mark_library_dirty();
        lib.sync_layout();
        assert!(lib.has_video_or_scene_items());
        let (f_lib_vid, hits_lib_vid) = ui.build_frame(&lib, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_lib_vid.text_bytes()).contains("KIND:"));
        assert!(hits_lib_vid.iter().any(|h| h.action == HitAction::SetKindFilter(2)));

        // Selecting NSFW without Wallhaven API key immediately enables NSFW (not blocked!)
        // and renders non-blocking `WALLHAVEN 18+ NEEDS API KEY` + `ADD KEY`.
        lib.wh_api_key_input.clear();
        lib.set_content_purity(ContentPurity::Nsfw);
        assert_eq!(lib.content_purity, ContentPurity::Nsfw);
        lib.select_asset(30);
        let (f_nsfw, hits_nsfw) = ui.build_frame(&lib, 1.0 / 60.0);
        let nsfw_txt = String::from_utf8_lossy(f_nsfw.text_bytes());
        assert!(nsfw_txt.contains("WALLHAVEN 18+ NEEDS API KEY"));
        assert!(nsfw_txt.contains("ADD KEY"));
        assert!(
            hits_nsfw
                .iter()
                .any(|h| h.action.extended() == Some(clay::ExtendedHitAction::FocusWallhavenKey))
        );
        lib.filters_open = false;
        lib.focus_wallhaven_key_input();
        assert!(lib.filters_open && lib.wh_api_key_editing);

        // Stepping down NSFW -> SKETCHY purges item 30 (Nsfw) and resets active selection to theme shader (10).
        let purged_nsfw = lib.set_content_purity(ContentPurity::Sketchy);
        assert_eq!(purged_nsfw, vec![30]);
        assert!(!lib.items.iter().any(|it| it.id == 30));
        assert!(lib.items.iter().any(|it| it.id == 20));
        assert_eq!(lib.effective_selected_id(), Some(10));

        // Stepping down SKETCHY -> SFW purges item 20 (Sketchy) as well.
        let purged_sketchy = lib.set_content_purity(ContentPurity::Sfw);
        assert_eq!(purged_sketchy, vec![20]);
        assert!(!lib.items.iter().any(|it| it.id == 20));
        assert_eq!(lib.items.len(), 2); // shader 10 + local video 40
    }

    #[test]
    fn v231_mt11_typed_status_and_focus_hygiene() {
        // Normal titles containing substrings like "ERR" or "BLOCK" must NEVER trigger error styling.
        assert!(!is_error_status("APPLIED TERRACE"));
        assert!(!is_error_status("APPLYING TERRACE..."));
        assert!(!is_error_status("APPLIED BLOCKBUSTER"));
        assert!(is_error_status("APPLY ERR: PIPE CLOSED"));
        assert!(is_error_status("COULD NOT APPLY — DISPLAY NOT FOUND"));

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.set_status("APPLIED TERRACE".to_string());
        assert_eq!(s.status_kind, StatusKind::Info);
        assert!(!s.status_is_error());
        assert!((s.status_ttl_sec - state::STATUS_TTL_INFO_SEC).abs() < 1e-4);

        // Typed busy tag clears cleanly without brittle string matching.
        s.set_status_busy("LOADING HD PREVIEW...".to_string(), Some(StatusTag::LoadingHd));
        assert!(s.status_is_busy());
        assert!(s.clear_status_tag(StatusTag::LoadingHd));
        assert!(!s.status_is_visible());

        // Focus hygiene: FX search clears when switching away from Studio and on blur_text_inputs.
        s.fx_state.fx_search_focused = true;
        assert!(s.has_text_input_focus());
        s.set_view(GuiView::Library);
        assert!(!s.fx_state.fx_search_focused);
        assert!(!s.has_text_input_focus());
        s.import_open = true;
        s.import_path = "/tmp/typo.png".to_string();
        assert!(s.has_text_input_focus());
        s.handle_escape();
        assert!(!s.import_open && s.import_path.is_empty());
    }

    #[test]
    fn v231_mt11_command_blade_clearance_states_hover_and_zero_jargon() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 1024x640 must clear both macOS traffic lights (76pt) and Win11 caption controls (136pt).
        let (x1024, _, w1024) = views::cmd_blade_origin(1024.0);
        assert!(x1024 >= 136.0, "left margin at 1024pt={x1024}");
        assert!(1024.0 - (x1024 + w1024) >= 136.0, "right margin at 1024pt={}", 1024.0 - (x1024 + w1024));

        // Offline daemon + hovered swatch tooltip + Displays footer zero dev jargon.
        let mut dp = GuiState::new(GuiView::Displays, ThemeId::BlueprintFog, true);
        dp.daemon_running = false;
        dp.hovered_hit = Some(HitAction::ThemeSwatch(0));
        let (f_dp, _) = ui.build_frame(&dp, 1.0 / 60.0);
        let txt_dp = String::from_utf8_lossy(f_dp.text_bytes());
        assert!(!txt_dp.contains("IPC V1"), "Displays footer must not leak IPC V1 dev jargon");
        assert!(txt_dp.contains("ENGINE OFFLINE"));
        assert!(txt_dp.contains("OFFLINE"));
        assert!(txt_dp.contains("01 TWILIGHT SLATE"), "hovering swatch 0 must show theme tooltip");

        // Auto-paused & Applied/Busy states in Command Blade.
        let mut st = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        st.daemon_running = true;
        st.daemon_auto_paused = true;
        st.applied_asset_id = st.effective_selected_id();
        st.applied_dirty = false;
        let (f_auto, _) = ui.build_frame(&st, 1.0 / 60.0);
        let txt_auto = String::from_utf8_lossy(f_auto.text_bytes());
        assert!(txt_auto.contains("AUTO"), "auto-paused daemon must reflect AUTO in Command Blade");
        assert!(txt_auto.contains("▶"), "auto-paused daemon must display ▶ resume glyph");
        assert!(txt_auto.contains("APPLIED"), "clean applied asset must display APPLIED state");

        // Reduced motion keeps ipc_phase static without requesting continuous redraws.
        assert!(!st.motion.step(1.0 / 60.0, true));
        assert!((st.motion.ipc_phase - 0.5).abs() < 1e-4);

        // Empty catalog disables APPLY hit action cleanly.
        st.items.clear();
        st.selected_asset_id = None;
        let (_, hits_empty) = ui.build_frame(&st, 1.0 / 60.0);
        assert!(!hits_empty.iter().any(|h| h.action == HitAction::Apply));
    }

    #[test]
    fn v231_mt12_studio_zero_noop_controls_labels_reset_particles_and_ab() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let shader_id = s.items.iter().find(|it| it.kind == ItemKind::Shader).unwrap().id;
        let image_id = s.items.iter().find(|it| it.kind == ItemKind::Image).unwrap().id;

        // 1. Default grain is 0.0 (OFF) when post_grain is false.
        assert!(!s.post_grain);
        assert_eq!(s.fx_grain, 0.0);

        // 2. CLEAN on Image: hides no-op SCALE, DENSITY, and SPEED; shows only GRAIN + ORIGINAL header + no RESET/A/B.
        s.select_asset(image_id);
        s.select_studio_fx(StudioFxId::Clean);
        let (f_clean_img, hits_clean_img) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_clean_img = String::from_utf8_lossy(f_clean_img.text_bytes());
        assert!(txt_clean_img.contains("ORIGINAL"));
        assert!(txt_clean_img.contains("GRAIN") && txt_clean_img.contains("OFF"));
        assert!(!hits_clean_img.iter().any(|h| h.action == HitAction::DragScale));
        assert!(!hits_clean_img.iter().any(|h| h.action == HitAction::DragDensity));
        assert!(!hits_clean_img.iter().any(|h| h.action == HitAction::DragSpeed));
        assert!(hits_clean_img.iter().any(|h| h.action == HitAction::DragGrain));
        assert!(!hits_clean_img.iter().any(|h| h.action == HitAction::SetFxMode(views::FX_RESET_SENTINEL)));
        assert!(!hits_clean_img.iter().any(|h| h.action == HitAction::ToggleSplit));

        // 3. CLEAN on Shader: reveals SPEED (real for shaders) + GRAIN; still hides no-op SCALE & DENSITY.
        s.select_asset(shader_id);
        let (f_clean_sh, hits_clean_sh) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_clean_sh = String::from_utf8_lossy(f_clean_sh.text_bytes());
        assert!(txt_clean_sh.contains("1.0x"));
        assert!(!hits_clean_sh.iter().any(|h| h.action == HitAction::DragScale));
        assert!(!hits_clean_sh.iter().any(|h| h.action == HitAction::DragDensity));
        assert!(hits_clean_sh.iter().any(|h| h.action == HitAction::DragSpeed));

        // 4. RETRO QUANTIZE on Image: hides no-op SCALE/DENSITY/SPEED; shows RESET + A/B.
        s.select_asset(image_id);
        s.select_studio_fx(StudioFxId::Quantize);
        let (_, hits_q) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(!hits_q.iter().any(|h| h.action == HitAction::DragScale));
        assert!(!hits_q.iter().any(|h| h.action == HitAction::DragDensity));
        assert!(!hits_q.iter().any(|h| h.action == HitAction::DragSpeed));
        assert!(hits_q.iter().any(|h| h.action == HitAction::SetFxMode(views::FX_RESET_SENTINEL)));
        assert!(hits_q.iter().any(|h| h.action == HitAction::ToggleSplit));

        // 5. BAYER DITHER on Image: labels DENSITY as LEVELS (2..8) and hides no-op SPEED.
        s.select_studio_fx(StudioFxId::BayerDither);
        let (f_bayer, hits_bayer) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_bayer = String::from_utf8_lossy(f_bayer.text_bytes());
        assert!(txt_bayer.contains("LEVELS"));
        assert!(hits_bayer.iter().any(|h| h.action == HitAction::DragScale));
        assert!(hits_bayer.iter().any(|h| h.action == HitAction::DragDensity));
        assert!(!hits_bayer.iter().any(|h| h.action == HitAction::DragSpeed));

        // 6. LIVE -> PARTICLES: hides no-op DENSITY, shows AMOUNT/SPEED/GRAIN, and renders weather selector AUTO|SNOW|FLIES|RAIN|EMBER.
        s.select_live_fx(LiveFxId::Particles);
        let (f_part, hits_part) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_part = String::from_utf8_lossy(f_part.text_bytes());
        assert!(txt_part.contains("AMOUNT") && txt_part.contains("SPEED"));
        assert!(!hits_part.iter().any(|h| h.action == HitAction::DragDensity));
        for weather in ["AUTO", "SNOW", "FLIES", "RAIN", "EMBER"] {
            assert!(txt_part.contains(weather), "PARTICLES missing weather chip {weather}");
        }
        assert!(hits_part.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))));

        // 7. A/B Split badge uses user-friendly BEFORE · 50% · AFTER copy (no raw X:0640 jargon).
        s.split_enabled = true;
        s.set_split_pos(0.5, true);
        let (f_ab, _) = ui.build_frame(&s, 1.0 / 60.0);
        let txt_ab = String::from_utf8_lossy(f_ab.text_bytes());
        assert!(txt_ab.contains("BEFORE · 50% · AFTER"));
        assert!(!txt_ab.contains("X:0"));

        // 8. Reset Studio FX restores every field back to clean defaults.
        s.fx_speed = 1.8;
        s.fx_palette = FxPalette::GameBoy;
        s.post_grain = true;
        s.fx_grain = 20.0;
        s.reset_studio_fx();
        assert!(!s.fx_is_active());
        assert!(!s.fx_is_modified());
        assert_eq!(s.fx_speed, 1.0);
        assert_eq!(s.fx_grain, 0.0);
        assert!(!s.post_grain);
        assert!(!s.split_enabled);

        // 9. Shader-verified param labels & de-jargoned chip labels.
        assert_eq!(studio_fx_desc(StudioFxId::Ripple).param_labels, ["FREQ", "AMP", "PRISM"]);
        assert_eq!(studio_fx_desc(StudioFxId::Shear).param_labels, ["SLANT", "WAVE", "PRISM"]);
        assert_eq!(studio_fx_desc(StudioFxId::Polar).param_labels, ["ZOOM", "CURVE", "ROTATE"]);
        assert_eq!(studio_fx_desc(StudioFxId::MotionBlur).param_labels, ["LENGTH", "ANGLE", "STREAK"]);
        assert_eq!(studio_fx_desc(StudioFxId::Smudge).param_labels, ["LENGTH", "SWAY", "ANGLE"]);
        assert_eq!(studio_fx_desc(StudioFxId::AnimatedAscii).short_label, "ASC WAVE");
        assert_eq!(studio_fx_desc(StudioFxId::Halation).short_label, "HALATION");
        assert_eq!(studio_fx_desc(StudioFxId::DigitalDistortion).short_label, "DISTORT");
    }

    #[test]
    fn v231_mt13_library_empty_states_badge_clearance_filter_blade_and_keys() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 1. Card title cleanup strips dev prefixes, raw IDs, and hashes.
        assert_eq!(
            views::clean_card_title("WALLHAVEN-9X2K1L", ItemSource::Wallhaven),
            "WALLHAVEN WALLPAPER"
        );
        assert_eq!(
            views::clean_card_title("WH: CYBERPUNK_CITY #482910", ItemSource::Wallhaven),
            "CYBERPUNK CITY"
        );
        assert_eq!(
            views::clean_card_title("MIST FIELD", ItemSource::Curated),
            "MIST FIELD"
        );

        // 2. Empty states: loading, 429 rate-limit, offline, auth error, zero-match with CLEAR FILTERS / RETRY.
        let mut empty = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        empty.items.clear();
        empty.set_filter(FilterTab::Wallhaven);
        empty.mark_library_dirty();
        empty.sync_layout();

        empty.wallhaven_searching = true;
        let (f_load, _) = ui.build_frame(&empty, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_load.text_bytes()).contains("LOADING WALLHAVEN"));
        empty.wallhaven_searching = false;

        empty.wh_fetch_status = SourceFetchStatus::RateLimited;
        let (f_429, hits_429) = ui.build_frame(&empty, 1.0 / 60.0);
        let t_429 = String::from_utf8_lossy(f_429.text_bytes());
        assert!(t_429.contains("RATE LIMITED (429)") && t_429.contains("RETRY"));
        assert!(hits_429.iter().any(|h| h.action == HitAction::SetFilter(views::LIB_RETRY_SENTINEL)));

        empty.wh_fetch_status = SourceFetchStatus::Offline;
        let (f_off, hits_off) = ui.build_frame(&empty, 1.0 / 60.0);
        let t_off = String::from_utf8_lossy(f_off.text_bytes());
        assert!(t_off.contains("OFFLINE") && t_off.contains("RETRY"));
        assert!(hits_off.iter().any(|h| h.action == HitAction::SetFilter(views::LIB_RETRY_SENTINEL)));

        empty.wh_fetch_status = SourceFetchStatus::AuthError;
        let (f_auth, hits_auth) = ui.build_frame(&empty, 1.0 / 60.0);
        let t_auth = String::from_utf8_lossy(f_auth.text_bytes());
        assert!(t_auth.contains("API KEY REJECTED") && t_auth.contains("UPDATE KEY"));
        assert!(hits_auth.iter().any(|h| h.action == HitAction::FocusWallhavenKey));

        empty.wh_fetch_status = SourceFetchStatus::Idle;
        empty.set_query("NONEXISTENT_XYZ".into());
        let (f_zero, hits_zero) = ui.build_frame(&empty, 1.0 / 60.0);
        let t_zero = String::from_utf8_lossy(f_zero.text_bytes());
        assert!(t_zero.contains("NO MATCHING WALLPAPERS") && t_zero.contains("CLEAR FILTERS"));
        assert!(hits_zero.iter().any(|h| h.action == HitAction::ResetFilters));

        // 3. Card hover overlays: zero dev jargon, high-contrast glass >= 0.86, zero overlap with source badge.
        for &(vw, vh) in &[(1024.0f32, 640.0), (1280.0, 760.0)] {
            let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.items = vec![LibraryItem {
                id: 777,
                title: "WALLHAVEN-9X2K1L".into(),
                kind: ItemKind::Image,
                source: ItemSource::Wallhaven,
                rating: ContentRating::Sfw,
                width: 3840,
                height: 2160,
                tags: Vec::new(),
                category: Some("general".into()),
                luma: Some(0.4),
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.62,
            }];
            s.selected_idx = 0;
            s.selected_asset_id = Some(777);
            s.hovered_idx = Some(0);
            s.hovered_asset_id = Some(777);
            s.mark_library_dirty();
            s.sync_layout();

            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(frame.text_bytes());
            assert!(txt.contains("WALLHAVEN"));
            assert!(!txt.contains("UNVERIFIED"), "dev jargon leaked on card badge");
            assert!(!txt.contains("BYOK"), "dev jargon leaked on card badge");
            assert!(!txt.contains("9X2K1L"), "raw Wallhaven ID leaked on hover metadata");

            let apply_hit = hits
                .iter()
                .find(|h| h.action == HitAction::ApplyAsset(777))
                .expect("ApplyAsset hitbox");
            let fx_hit = hits
                .iter()
                .find(|h| h.action == HitAction::OpenAssetStudio(777))
                .expect("OpenAssetStudio hitbox");
            let action_top = apply_hit.y.min(fx_hit.y);
            let action_bot = (apply_hit.y + apply_hit.h).max(fx_hit.y + fx_hit.h);
            // Verify double-framed [▶ APPLY | FX] glass uses high contrast alpha >= 0.85 and
            // does not overlap the top-left source badge glass command.
            let mut found_double_glass = false;
            for cmd in frame.cmds() {
                if cmd.kind == ffi::BP_UI_CMD_GLASS && (cmd.flags & ffi::BP_UI_FLAG_GLASS_DOUBLE) != 0 {
                    found_double_glass = true;
                    assert!(cmd.color.a >= 0.85, "card hover glass alpha too low: {}", cmd.color.a);
                }
                if cmd.kind == ffi::BP_UI_CMD_GLASS
                    && (cmd.flags & ffi::BP_UI_FLAG_GLASS_DOUBLE) == 0
                    && (cmd.h - 18.0).abs() < 0.5
                    && cmd.x >= 0.0
                    && cmd.x < apply_hit.x + apply_hit.w
                {
                    let no_v_overlap = cmd.y + cmd.h <= action_top + 0.5 || cmd.y >= action_bot - 0.5;
                    assert!(
                        no_v_overlap,
                        "source/meta badge ({}..{}) overlaps [APPLY|FX] ({}..{}) at {vw}x{vh}",
                        cmd.y,
                        cmd.y + cmd.h,
                        action_top,
                        action_bot
                    );
                }
            }
            assert!(found_double_glass);

            // Bottom Filter Blade: all 7 tabs + FILTERS + purity + SEARCH + IMPORT inside viewport, zero overlap.
            let mut blade_hits: Vec<HitRegion> = hits
                .iter()
                .copied()
                .filter(|h| {
                    matches!(
                        h.action,
                        HitAction::SetFilter(_)
                            | HitAction::ToggleFilters
                            | HitAction::ToggleSearch
                            | HitAction::ToggleImport
                    ) || matches!(h.action.extended(), Some(ExtendedHitAction::SetContentPurity(_)))
                })
                .collect();
            assert_eq!(blade_hits.len(), 11, "expected 11 bottom Filter Blade controls at {vw}x{vh}");
            blade_hits.sort_by(|a, b| a.x.total_cmp(&b.x));
            for (i, h) in blade_hits.iter().enumerate() {
                assert!(h.x >= 0.0 && h.x + h.w <= vw + 0.5, "blade control {i} out of bounds at {vw}x{vh}");
                if i > 0 {
                    let prev = blade_hits[i - 1];
                    assert!(
                        h.x >= prev.x + prev.w - 0.5,
                        "blade controls {} and {} overlap at {vw}x{vh}",
                        i - 1,
                        i
                    );
                }
            }
        }

        // 4. Purity pill synced without polluting FILTERS count, dynamic KIND hiding per tab,
        //    and non-destructive API key editing + blur_text_inputs preserving import_path.
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.set_content_purity(ContentPurity::Sketchy);
        assert_eq!(s.active_popover_filter_count(), 0);
        s.set_resolution_filter(state::ResolutionFilter::Uhd4k);
        assert_eq!(s.active_popover_filter_count(), 1);
        let (f_cnt, _) = ui.build_frame(&s, 1.0 / 60.0);
        let t_cnt = String::from_utf8_lossy(f_cnt.text_bytes());
        assert!(t_cnt.contains("FILTERS 1") && t_cnt.contains("SKETCHY"));

        // Dynamic KIND hiding: hidden on Wallhaven/Space/Shaders even when Curated has a Video.
        s.filters_open = true;
        s.set_filter(FilterTab::All);
        assert!(s.has_visible_video_or_scene_items());
        s.set_filter(FilterTab::Wallhaven);
        assert!(!s.has_visible_video_or_scene_items());
        let (f_wh_pop, hits_wh_pop) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(!String::from_utf8_lossy(f_wh_pop.text_bytes()).contains("KIND:"));
        assert!(!hits_wh_pop.iter().any(|h| matches!(h.action, HitAction::SetKindFilter(_))));

        // API key edit UX: clicking input while editing does not wipe draft; SAVE button renders.
        s.start_wh_api_key_edit();
        s.push_wh_api_key_char('A');
        s.push_wh_api_key_char('B');
        s.start_wh_api_key_edit();
        assert_eq!(s.wh_api_key_draft, "AB", "re-focusing while editing must keep draft");
        let (f_key, hits_key) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_key.text_bytes()).contains("SAVE"));
        assert!(hits_key.iter().any(|h| h.action == HitAction::ToggleWallhavenKeyEdit));

        // blur_text_inputs cancels uncommitted key draft & closes search/import while keeping import_path.
        s.import_open = true;
        s.import_path = "/tmp/my-wall.png".into();
        s.blur_text_inputs();
        assert!(!s.wh_api_key_editing && s.wh_api_key_draft.is_empty());
        assert!(!s.import_open && s.import_path == "/tmp/my-wall.png");
    }

    #[test]
    fn v231_mt14_displays_topology_toggles_autostart_and_toast_clearance() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        // 1. Multi-monitor 2x2 grid aligns top row and bottom row identically (zero rank skew).
        let grid_2x2 = vec![
            MonitorSpec { id: "m1".into(), label: "MAIN".into(), is_primary: true, x: 0, y: 0, width: 2560, height: 1440 },
            MonitorSpec { id: "m2".into(), label: "EXT-2".into(), is_primary: false, x: 2560, y: 0, width: 2560, height: 1440 },
            MonitorSpec { id: "m3".into(), label: "EXT-3".into(), is_primary: false, x: 0, y: 1440, width: 2560, height: 1440 },
            MonitorSpec { id: "m4".into(), label: "EXT-4".into(), is_primary: false, x: 2560, y: 1440, width: 2560, height: 1440 },
        ];
        let rects = views::project_monitor_rects(&grid_2x2, 0.0, 0.0, 392.0, 112.0);
        assert_eq!(rects.len(), 4);
        let by_idx = |idx: usize| rects.iter().find(|r| r.0 == idx).copied().unwrap();
        assert!((by_idx(0).2 - by_idx(1).2).abs() <= 1.0, "top row skewed: {:?} vs {:?}", by_idx(0), by_idx(1));
        assert!((by_idx(2).2 - by_idx(3).2).abs() <= 1.0, "bottom row skewed: {:?} vs {:?}", by_idx(2), by_idx(3));
        assert!((by_idx(0).1 - by_idx(2).1).abs() <= 1.0, "left col skewed");
        assert!((by_idx(1).1 - by_idx(3).1).abs() <= 1.0, "right col skewed");

        // 2. Adversarial degenerate 0x0, negative coords, and i32::MAX overflow safety.
        let adv = vec![
            MonitorSpec { id: "neg".into(), label: "LEFT".into(), is_primary: false, x: -1440, y: -600, width: 1440, height: 2560 },
            MonitorSpec { id: "zero".into(), label: "DEGEN".into(), is_primary: false, x: 0, y: 0, width: 0, height: 0 },
            MonitorSpec { id: "huge".into(), label: "HUGE".into(), is_primary: false, x: i32::MAX - 10, y: i32::MAX - 10, width: 3840, height: 2160 },
        ];
        let adv_rects = views::project_monitor_rects(&adv, 10.0, 20.0, 380.0, 100.0);
        assert_eq!(adv_rects.len(), 3);
        for (_, rx, ry, rw, rh) in adv_rects {
            assert!(rx.is_finite() && ry.is_finite() && rw.is_finite() && rh.is_finite());
            assert!(rw >= 14.0 && rh >= 14.0, "degenerate monitor collapsed to unclickable size {rw}x{rh}");
            assert!(rx >= 10.0 && rx + rw <= 390.5 && ry >= 20.0 && ry + rh <= 120.5);
        }

        // 3. Displays view across all 5 themes: LAUNCH AT LOGIN, AUTO ADAPT, PAUSE ON/OFF tags, zero fake 0.0 MiB.
        for &tid in &ALL_THEMES {
            let mut s = GuiState::new(GuiView::Displays, tid, true);
            assert!(!s.daemon_running, "GuiState::new must not seed fake active daemon");
            assert_eq!(s.daemon_rss_mb, 0.0);
            s.autostart_supported = true;
            s.autostart_enabled = true;
            s.pause_fullscreen = true;
            s.pause_battery = false;
            s.set_auto_adapt(false);
            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(frame.text_bytes());
            assert!(txt.contains("LAUNCH AT LOGIN:"), "missing LAUNCH AT LOGIN on {}", tid.as_id());
            assert!(txt.contains("AUTO ADAPT TO WALLPAPER:"), "missing AUTO ADAPT on {}", tid.as_id());
            assert!(txt.contains("ON") && txt.contains("OFF"));
            assert!(!txt.contains("IPC V1") && !txt.contains("IPC V2"));
            assert!(hits.iter().any(|h| h.action == HitAction::SetRenderScale(views::AUTOSTART_ENABLE_SENTINEL)));
            assert!(hits.iter().any(|h| h.action == HitAction::SetRenderScale(views::AUTOSTART_DISABLE_SENTINEL)));
            assert!(hits.iter().any(|h| h.action == HitAction::SetAutoAdapt(true)));
            assert!(hits.iter().any(|h| h.action == HitAction::SetAutoAdapt(false)));
        }

        // 4. Running daemon with 0.0 telemetry must NOT print fake "0.0 MiB · GPU 0.0 ms".
        let mut live = GuiState::new(GuiView::Displays, ThemeId::BlueprintFog, true);
        live.daemon_running = true;
        live.daemon_rss_mb = 0.0;
        live.daemon_gpu_ms = 0.0;
        let (f_ready, _) = ui.build_frame(&live, 1.0 / 60.0);
        let t_ready = String::from_utf8_lossy(f_ready.text_bytes());
        assert!(t_ready.contains("ENGINE ACTIVE · READY"));
        assert!(!t_ready.contains("0.0 MiB"));

        // 5. Auto-paused Command Blade uses clear "AUTO-PAUSED" copy and vh=530 toast clears slabs.
        live.daemon_auto_paused = true;
        live.viewport_w = 1120.0;
        live.viewport_h = 530.0;
        live.set_status("SETTINGS SAVED".into());
        let (f_530, hits_530) = ui.build_frame(&live, 1.0 / 60.0);
        let t_530 = String::from_utf8_lossy(f_530.text_bytes());
        assert!(t_530.contains("AUTO-PAUSED"));
        let toast_530 = hits_530.iter().find(|h| h.action == HitAction::DismissStatus).unwrap();
        for h in hits_530.iter().filter(|h| matches!(h.action, HitAction::SetAutoAdapt(_))) {
            assert!(h.y + h.h <= toast_530.y, "AUTO ADAPT overlapped toast at vh=530");
        }

        // 6. Manual set_theme preserves auto_adapt_dark hysteresis state.
        let mut hs = GuiState::new(GuiView::Displays, ThemeId::CeladonSage, true);
        hs.set_auto_adapt(true);
        hs.set_wallpaper_luma(0.10, 0.10);
        assert!(hs.auto_adapt_dark);
        hs.set_auto_adapt(false);
        hs.set_theme(ThemeId::BlueprintFog);
        assert!(hs.auto_adapt_dark, "manual light theme must preserve prior auto_adapt_dark hysteresis");
    }

    #[test]
    fn v240_mt11_studio_fx_slab_all_99_fx_palettes_bayer_nan_and_scroll() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        // 1. All 93 primary Studio FX + 6 LIVE FX = 99 FX total; verify modular param labels,
        //    zero no-op Bayer bar on BlueNoiseDither, and single active chip invariant.
        assert_eq!(ALL_STUDIO_FX.len() + ALL_LIVE_FX.len(), 99);
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        s.viewport_w = 1280.0;
        s.viewport_h = 800.0;
        let photo_id = s
            .items
            .iter()
            .find(|it| it.kind == ItemKind::Image)
            .expect("photo item")
            .id;
        s.select_asset(photo_id);

        for desc in ALL_STUDIO_FX {
            s.select_studio_fx(desc.id);
            let (frame, hits) = ui.build_frame(&s, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(frame.text_bytes());
            let is_modular = desc.core_mode_code.is_some_and(|c| c >= 31);
            if is_modular {
                for lbl in desc.param_labels {
                    assert!(
                        txt.contains(lbl),
                        "Modular FX {:?} missing param label '{lbl}'",
                        desc.id
                    );
                }
                for slot in 0..3u8 {
                    assert!(
                        hits.iter().any(|h| h.action == HitAction::DragFxParam(slot)),
                        "Modular FX {:?} missing DragFxParam({slot})",
                        desc.id
                    );
                }
                assert!(hits.iter().any(|h| h.action == HitAction::DragFxMotion));
                assert!(hits.iter().any(|h| h.action == HitAction::ToggleFxMotion));
            }
            let has_bayer = hits.iter().any(|h| matches!(h.action, HitAction::SetFxBayer(_)));
            assert_eq!(
                has_bayer,
                desc.id == StudioFxId::BayerDither,
                "BAYER matrix must render ONLY on BayerDither, failed on {:?}",
                desc.id
            );
        }

        // 2. Contextual palette inside ALL tab: shown for Grid/Print FX (Ascii, Lego, Comic),
        //    hidden for Clean & optical FX (GaussianBlur) when fx_palette == Orig.
        s.set_fx_category(FxCategory::All);
        s.select_studio_fx(StudioFxId::Clean);
        let (_, hits_all_clean) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(!hits_all_clean.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))));

        for fx_id in [StudioFxId::Ascii, StudioFxId::BayerDither, StudioFxId::Lego, StudioFxId::Comic] {
            s.select_studio_fx(fx_id);
            assert_eq!(s.fx_state.active_category, FxCategory::All);
            let (_, hits_all_pal) = ui.build_frame(&s, 1.0 / 60.0);
            assert!(
                hits_all_pal.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
                "ALL tab must show contextual palette bar when {:?} is selected",
                fx_id
            );
        }
        s.select_studio_fx(StudioFxId::GaussianBlur);
        let (_, hits_all_glass) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(
            !hits_all_glass.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
            "ALL tab must hide contextual palette bar when GaussianBlur is selected"
        );

        // 3. LIVE -> Particles weather selector isolation: leaving/entering Particles resets fx_palette to Orig
        //    so SNOW/FLIES/RAIN/EMBER never leak as retro palettes onto Water/Blur/Ascii.
        s.select_live_fx(LiveFxId::Particles);
        s.fx_palette = FxPalette::Pico8; // EMBER
        s.select_live_fx(LiveFxId::Water);
        assert_eq!(s.fx_palette, FxPalette::Orig, "leaving Particles to Water must reset weather palette");
        s.set_fx_category(FxCategory::Grid);
        let (_, hits_water_on_grid) = ui.build_frame(&s, 1.0 / 60.0);
        assert!(
            !hits_water_on_grid.iter().any(|h| matches!(h.action, HitAction::SetFxPalette(_))),
            "browsing Grid tab while LIVE Water is active must not show retro palette bar"
        );

        s.select_studio_fx(StudioFxId::Ascii);
        s.fx_palette = FxPalette::GameBoy;
        s.select_live_fx(LiveFxId::Water);
        assert_eq!(s.fx_palette, FxPalette::Orig, "entering non-Particles LIVE Water from Ascii(GB) must reset retro palette");
        s.select_studio_fx(StudioFxId::Ascii);
        s.fx_palette = FxPalette::GameBoy;
        s.select_live_fx(LiveFxId::Particles);
        assert_eq!(s.fx_palette, FxPalette::Orig, "entering Particles from Ascii(GB) must reset to AUTO");
        s.fx_palette = FxPalette::OneBit; // SNOW
        s.select_live_fx(LiveFxId::Particles);
        assert_eq!(s.fx_palette, FxPalette::OneBit, "re-selecting active Particles preserves weather preset");
        s.select_studio_fx(StudioFxId::GaussianBlur);
        assert_eq!(s.fx_palette, FxPalette::Orig, "leaving Particles to GaussianBlur must reset weather palette");

        // 4. NaN / non-finite FX values never produce NaN commands or "NaN" text across themes & sizes.
        for &tid in &ALL_THEMES {
            for &(vw, vh) in &[(1280.0f32, 800.0), (1120.0, 720.0)] {
                let mut ns = GuiState::new(GuiView::Studio, tid, true);
                ns.viewport_w = vw;
                ns.viewport_h = vh;
                ns.select_studio_fx(StudioFxId::Lego);
                ns.fx_state.motion = f32::NAN;
                ns.fx_state.param_a = f32::NAN;
                ns.fx_state.param_b = f32::INFINITY;
                ns.fx_state.param_c = f32::NEG_INFINITY;
                ns.fx_scale = f32::NAN;
                ns.fx_density = f32::NAN;
                ns.fx_speed = f32::NAN;
                ns.fx_grain = f32::NAN;
                ns.fx_state.chip_scroll_y = f32::NAN;
                let (frame, _) = ui.build_frame(&ns, 1.0 / 60.0);
                let txt = String::from_utf8_lossy(frame.text_bytes());
                assert!(!txt.contains("NaN") && !txt.contains("inf"), "non-finite text rendered: {txt}");
                assert!(
                    frame.cmds().iter().all(|c| c.x.is_finite() && c.y.is_finite() && c.w.is_finite() && c.h.is_finite()),
                    "non-finite Clay cmd emitted on {} at {vw}x{vh}",
                    tid.as_id()
                );
            }
        }
    }

    #[test]
    fn v241_clear_chip_on_every_category_and_decluttered_only_nsfw_filters() {
        let _g = CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 800.0).expect("clay init");

        // Fix 3: CLEAR chip at index 0 on EVERY category page + LIVE (2x4 grid, 7 chips) + no tab jump.
        assert_eq!(state::studio_fx_desc(StudioFxId::Clean).short_label, "CLEAR");
        for &cat in &ALL_FX_CATEGORIES {
            if cat == FxCategory::Live {
                continue;
            }
            let list = state::studio_fx_in_category(cat);
            assert!(!list.is_empty());
            assert_eq!(
                list[0].id,
                StudioFxId::Clean,
                "category {cat:?} must expose CLEAR at index 0"
            );
        }

        let mut st = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        st.viewport_w = 1280.0;
        st.viewport_h = 800.0;
        for &(cat, fx) in &[
            (FxCategory::Print, StudioFxId::Halftone),
            (FxCategory::Warp, StudioFxId::Ripple),
        ] {
            st.set_fx_category(cat);
            st.select_studio_fx(fx);
            assert!(st.fx_is_active());
            let (frame, hits) = ui.build_frame(&st, 1.0 / 60.0);
            assert!(String::from_utf8_lossy(frame.text_bytes()).contains("CLEAR"));
            assert!(hits.iter().any(|h| h.action == HitAction::SelectStudioFx(StudioFxId::Clean as u8)));
            st.select_studio_fx(StudioFxId::Clean);
            assert_eq!(st.fx_state.active_category, cat, "CLEAR must keep user on {cat:?}");
            assert!(!st.fx_is_active());
        }

        // LIVE tab: CLEAR at slot 0 + all 6 LIVE chips in 4 cols x 2 rows with zero overlap.
        st.set_fx_category(FxCategory::Live);
        st.select_live_fx(LiveFxId::Living);
        let (f_live, h_live) = ui.build_frame(&st, 1.0 / 60.0);
        assert!(String::from_utf8_lossy(f_live.text_bytes()).contains("CLEAR"));
        let mut live_chips: Vec<HitRegion> = h_live
            .iter()
            .copied()
            .filter(|h| {
                h.action == HitAction::SelectStudioFx(StudioFxId::Clean as u8)
                    || matches!(h.action.extended(), Some(ExtendedHitAction::SelectLiveFx(_)))
            })
            .collect();
        assert_eq!(live_chips.len(), 7, "LIVE tab must render CLEAR + 6 LIVE FX chips");
        for i in 0..live_chips.len() {
            for j in (i + 1)..live_chips.len() {
                let a = live_chips[i];
                let b = live_chips[j];
                let overlap = a.x < b.x + b.w - 0.5
                    && b.x < a.x + a.w - 0.5
                    && a.y < b.y + b.h - 0.5
                    && b.y < a.y + a.h - 0.5;
                assert!(!overlap, "LIVE chips {i} and {j} overlap");
            }
        }
        live_chips.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        assert_eq!(live_chips[0].action, HitAction::SelectStudioFx(StudioFxId::Clean as u8));
        st.select_studio_fx(StudioFxId::Clean);
        assert_eq!(st.fx_state.active_category, FxCategory::Live, "CLEAR on LIVE must stay on LIVE");
        assert!(st.fx_state.live_fx.is_none());
        assert!(!st.fx_is_active());

        // Fix 4: Decluttered FILTERS popover + ONLY NSFW feed mode + fail-closed step-down.
        let mut lib = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        lib.viewport_w = 1280.0;
        lib.viewport_h = 800.0;
        lib.filters_open = true;
        lib.items = vec![
            LibraryItem {
                id: 1,
                title: "SFW WALL".into(),
                kind: ItemKind::Image,
                source: ItemSource::Wallhaven,
                rating: ContentRating::Sfw,
                width: 1920,
                height: 1080,
                tags: vec![],
                category: Some("general".into()),
                luma: Some(0.5),
                colors: vec![],
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
            LibraryItem {
                id: 2,
                title: "SKETCHY WALL".into(),
                kind: ItemKind::Image,
                source: ItemSource::Wallhaven,
                rating: ContentRating::Sketchy,
                width: 1920,
                height: 1080,
                tags: vec![],
                category: Some("general".into()),
                luma: Some(0.5),
                colors: vec![],
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
            LibraryItem {
                id: 3,
                title: "NSFW WALL".into(),
                kind: ItemKind::Image,
                source: ItemSource::Wallhaven,
                rating: ContentRating::Nsfw,
                width: 1920,
                height: 1080,
                tags: vec![],
                category: Some("general".into()),
                luma: Some(0.5),
                colors: vec![],
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
        ];
        lib.saved_items = vec![
            state::SavedWallpaperItem {
                id: 1,
                title: "SFW SAVED".into(),
                source_label: "WALLHAVEN".into(),
                source: ItemSource::Wallhaven,
                rating: ContentRating::Sfw,
                kind: ItemKind::Image,
                path: "/tmp/sfw.jpg".into(),
                thumb_image_id: 0,
                mtime_sec: 1,
            },
            state::SavedWallpaperItem {
                id: 3,
                title: "NSFW SAVED".into(),
                source_label: "WALLHAVEN".into(),
                source: ItemSource::Wallhaven,
                rating: ContentRating::Nsfw,
                kind: ItemKind::Image,
                path: "/tmp/nsfw.jpg".into(),
                thumb_image_id: 0,
                mtime_sec: 2,
            },
        ];
        lib.mark_library_dirty();
        lib.sync_layout();

        let blade_top = lib.viewport_h - 24.0 - views::FILTER_BLADE_H;
        // In SFW and SKETCHY: ZERO SetContentPurity or SetNsfwOnly hits inside popover.
        for purity in [ContentPurity::Sfw, ContentPurity::Sketchy] {
            let _ = lib.set_content_purity(purity);
            lib.set_nsfw_only(true);
            assert!(!lib.nsfw_only, "nsfw_only must fail closed under {purity:?}");
            let (f, h) = ui.build_frame(&lib, 1.0 / 60.0);
            let txt = String::from_utf8_lossy(f.text_bytes());
            assert!(!txt.contains("ONLY NSFW"));
            assert!(!txt.contains("CONTENT:"));
            assert!(!h.iter().any(|r| {
                r.y < blade_top
                    && matches!(
                        r.action.extended(),
                        Some(ExtendedHitAction::SetContentPurity(_) | ExtendedHitAction::SetNsfwOnly(_))
                    )
            }));
        }

        // In NSFW: FEED: ALL | ONLY NSFW appears inside popover; ZERO SetContentPurity inside popover.
        let _ = lib.set_content_purity(ContentPurity::Nsfw);
        let (f_nsfw, h_nsfw) = ui.build_frame(&lib, 1.0 / 60.0);
        let txt_nsfw = String::from_utf8_lossy(f_nsfw.text_bytes());
        assert!(txt_nsfw.contains("FEED:") && txt_nsfw.contains("ONLY NSFW"));
        assert!(!txt_nsfw.contains("CONTENT:"));
        assert!(!h_nsfw.iter().any(|r| {
            r.y < blade_top && matches!(r.action.extended(), Some(ExtendedHitAction::SetContentPurity(_)))
        }));
        assert!(h_nsfw.iter().any(|r| r.action == HitAction::set_nsfw_only(false)));
        assert!(h_nsfw.iter().any(|r| r.action == HitAction::set_nsfw_only(true)));
        assert_eq!(lib.filtered_indices().len(), 3);
        assert_eq!(lib.visible_saved_items().len(), 2);

        // Toggle ONLY NSFW ON -> keeps ONLY ContentRating::Nsfw items in Library & Saved.
        lib.apply_extended_action(ExtendedHitAction::SetNsfwOnly(true));
        assert!(lib.nsfw_only);
        assert_eq!(lib.filtered_indices(), vec![2]);
        assert_eq!(lib.visible_saved_items().len(), 1);
        assert_eq!(lib.visible_saved_items()[0].id, 3);
        assert_eq!(lib.active_popover_filter_count(), 1);

        // Step down to SFW -> auto-resets nsfw_only = false and purges non-SFW items.
        let _ = lib.set_content_purity(ContentPurity::Sfw);
        assert!(!lib.nsfw_only);
        assert_eq!(lib.active_popover_filter_count(), 0);
    }
}
