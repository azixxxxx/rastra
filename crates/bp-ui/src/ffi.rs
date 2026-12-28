#![allow(dead_code)]

pub const BP_UI_CLAY_ARENA_BYTES: u32 = 384 * 1024;
pub const BP_UI_MAX_IMAGES: u32 = 128;

pub const BP_FONT_SANS_REG: u16 = 0;
pub const BP_FONT_SANS_MED: u16 = 1;
pub const BP_FONT_SANS_SEMI: u16 = 2;
pub const BP_FONT_SANS_BOLD: u16 = 3;
pub const BP_FONT_MONO_REG: u16 = 4;
pub const BP_FONT_MONO_SEMI: u16 = 5;

pub const BP_UI_CMD_NONE: u32 = 0;
pub const BP_UI_CMD_RECT: u32 = 1;
pub const BP_UI_CMD_GLASS: u32 = 2;
pub const BP_UI_CMD_IMAGE: u32 = 3;
pub const BP_UI_CMD_TEXT: u32 = 4;
pub const BP_UI_CMD_LINE: u32 = 5;
pub const BP_UI_CMD_TICKS: u32 = 6;
pub const BP_UI_CMD_SCRIM_BL: u32 = 7;
pub const BP_UI_CMD_CLIP_PUSH: u32 = 8;
pub const BP_UI_CMD_CLIP_POP: u32 = 9;
pub const BP_UI_CMD_BLUR_CAPTURE: u32 = 10;

pub const BP_UI_FLAG_DASHED: u32 = 1 << 0;
pub const BP_UI_FLAG_IMAGE_COVER: u32 = 1 << 1;
pub const BP_UI_FLAG_IMAGE_BLUR: u32 = 1 << 2;
pub const BP_UI_FLAG_TEXT_RIGHT: u32 = 1 << 3;
pub const BP_UI_FLAG_TEXT_CENTER: u32 = 1 << 4;
pub const BP_UI_FLAG_RECT_GRAD: u32 = 1 << 5;
pub const BP_UI_FLAG_TICKS_INNER: u32 = 1 << 6;
pub const BP_UI_FLAG_TICKS_EXT: u32 = 1 << 7;
pub const BP_UI_FLAG_GLASS_DOUBLE: u32 = 1 << 8;
pub const BP_UI_FLAG_CLIP_X: u32 = 1 << 9;
pub const BP_UI_FLAG_CLIP_Y: u32 = 1 << 10;
pub const BP_UI_FLAG_TEXT_VCENTER: u32 = 1 << 11;

pub const BP_DIR_ROW: u32 = 0;
pub const BP_DIR_COL: u32 = 1;

pub const BP_SIZE_FIT: u32 = 0;
pub const BP_SIZE_GROW: u32 = 1;
pub const BP_SIZE_PERCENT: u32 = 2;
pub const BP_SIZE_FIXED: u32 = 3;

pub const BP_ALIGN_START: u8 = 0;
pub const BP_ALIGN_END: u8 = 1;
pub const BP_ALIGN_CENTER: u8 = 2;

pub const BP_KEY_ESCAPE: u32 = 1;
pub const BP_KEY_ENTER: u32 = 2;
pub const BP_KEY_TAB: u32 = 3;
pub const BP_KEY_BACKSP: u32 = 4;
pub const BP_KEY_UP: u32 = 5;
pub const BP_KEY_DOWN: u32 = 6;
pub const BP_KEY_LEFT: u32 = 7;
pub const BP_KEY_RIGHT: u32 = 8;
pub const BP_KEY_SPACE: u32 = 9;

pub const BP_MOD_SHIFT: u32 = 1 << 0;
pub const BP_MOD_CTRL: u32 = 1 << 1;
pub const BP_MOD_ALT: u32 = 1 << 2;
pub const BP_MOD_SUPER: u32 = 1 << 3;

pub const BP_EV_NONE: u32 = 0;
pub const BP_EV_MOUSE_MOVE: u32 = 1;
pub const BP_EV_MOUSE_DOWN: u32 = 2;
pub const BP_EV_MOUSE_UP: u32 = 3;
pub const BP_EV_SCROLL: u32 = 4;
pub const BP_EV_KEY_DOWN: u32 = 5;
pub const BP_EV_TEXT_INPUT: u32 = 6;
pub const BP_EV_RESIZE: u32 = 7;
pub const BP_EV_DROP_ENTER: u32 = 8;
pub const BP_EV_DROP_LEAVE: u32 = 9;
pub const BP_EV_DROP_FILES: u32 = 10;
pub const BP_EV_CLOSE: u32 = 11;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BpUiColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl BpUiColor {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    pub const fn srgb(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }
    pub const fn clear() -> Self {
        Self {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }
    }
    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a: a.clamp(0.0, 1.0),
        }
    }
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let u = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * u,
            g: self.g + (other.g - self.g) * u,
            b: self.b + (other.b - self.b) * u,
            a: self.a + (other.a - self.a) * u,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BpUiCmd {
    pub kind: u32,
    pub flags: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: BpUiColor,
    pub color2: BpUiColor,
    pub image_id: u32,
    pub text_off: u32,
    pub text_len: u32,
    pub font_id: u16,
    pub reserved: u16,
    pub p0: f32,
    pub p1: f32,
    pub p2: f32,
    pub p3: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BpUiStyle {
    pub kind: u32,
    pub flags: u32,
    pub bg: BpUiColor,
    pub border_or_bg2: BpUiColor,
    pub border_w: f32,
    pub grain_alpha: f32,
    pub rim_alpha: f32,
    pub shadow_alpha: f32,
    pub image_id: u32,
    pub opacity: f32,
    pub blur_strength: f32,
    pub tick_arm: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BpUiElemDesc {
    pub id_hash: u32,
    pub direction: u32,
    pub w_type: u32,
    pub w_val: f32,
    pub w_max: f32,
    pub h_type: u32,
    pub h_val: f32,
    pub h_max: f32,
    pub pad_l: u16,
    pub pad_r: u16,
    pub pad_t: u16,
    pub pad_b: u16,
    pub gap: u16,
    pub align_x: u8,
    pub align_y: u8,
    pub clip_x: u8,
    pub clip_y: u8,
    pub floating: u8,
    pub passthrough: u8,
    pub z_index: i16,
    pub attach_self: u16,
    pub float_x: f32,
    pub float_y: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub style: BpUiStyle,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BpUiTextDesc {
    pub utf8: *const u8,
    pub len: u32,
    pub font_id: u16,
    pub flags: u16,
    pub font_size: f32,
    pub letter_spacing: f32,
    pub line_height: f32,
    pub wrap: u8,
    pub pad0: u8,
    pub pad1: u16,
    pub color: BpUiColor,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BpUiEvent {
    pub ev_type: u32,
    pub key_code: u32,
    pub mods: u32,
    pub utf8_char: u32,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
}

/// Opaque FFI frame output backed by the global `clay.h` static buffers.
/// Raw pointers are `pub(crate)` so safe callers outside `bp-ui` cannot forge dangling
/// pointers; external callers always interact through lifetime-bound [`crate::Frame`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BpUiFrameOutput {
    pub(crate) cmds: *const BpUiCmd,
    pub(crate) cmd_count: u32,
    pub(crate) text_buf: *const u8,
    pub(crate) text_len: u32,
    pub(crate) arena_used_bytes: u32,
    pub(crate) arena_cap_bytes: u32,
}

impl BpUiFrameOutput {
    pub(crate) const fn empty() -> Self {
        Self {
            cmds: std::ptr::null(),
            cmd_count: 0,
            text_buf: std::ptr::null(),
            text_len: 0,
            arena_used_bytes: 0,
            arena_cap_bytes: 0,
        }
    }
}

#[repr(C)]
pub struct BpUiPresenter {
    _opaque: [u8; 0],
}

pub type BpUiMeasureTextFn = Option<
    extern "C" fn(
        ctx: *mut core::ffi::c_void,
        utf8: *const u8,
        len: u32,
        font_id: u16,
        font_size: f32,
        letter_spacing: f32,
        out_w: *mut f32,
        out_h: *mut f32,
    ),
>;

const _: () = assert!(core::mem::size_of::<BpUiCmd>() == 88);
const _: () = assert!(core::mem::size_of::<BpUiColor>() == 16);
const _: () = assert!(core::mem::size_of::<BpUiStyle>() == 72);
const _: () = assert!(core::mem::size_of::<BpUiElemDesc>() == 140);
const _: () = assert!(core::mem::size_of::<BpUiTextDesc>() == 48);
const _: () = assert!(core::mem::size_of::<BpUiEvent>() == 32);
const _: () = assert!(core::mem::size_of::<BpUiFrameOutput>() == 40);

extern "C" {
    pub(crate) fn bp_ui_clay_init(
        width_pt: f32,
        height_pt: f32,
        measure_fn: BpUiMeasureTextFn,
        measure_ctx: *mut core::ffi::c_void,
    ) -> i32;
    pub(crate) fn bp_ui_clay_arena_capacity() -> u32;
    pub(crate) fn bp_ui_clay_arena_used() -> u32;
    pub(crate) fn bp_ui_clay_set_viewport(width_pt: f32, height_pt: f32);
    pub(crate) fn bp_ui_clay_set_pointer(x: f32, y: f32, down: bool);
    pub(crate) fn bp_ui_clay_begin();
    pub(crate) fn bp_ui_clay_set_tick_color(ink: BpUiColor, arm_len: f32, stroke_w: f32);
    pub(crate) fn bp_ui_clay_open(desc: *const BpUiElemDesc);
    pub(crate) fn bp_ui_clay_close();
    pub(crate) fn bp_ui_clay_text(text: *const BpUiTextDesc);
    pub(crate) fn bp_ui_clay_push_raw_cmd(
        cmd: *const BpUiCmd,
        opt_text: *const u8,
        opt_text_len: u32,
    );
    pub(crate) fn bp_ui_clay_push_raw_cmd_z(
        cmd: *const BpUiCmd,
        opt_text: *const u8,
        opt_text_len: u32,
        z_index: i16,
    );
    pub(crate) fn bp_ui_clay_pointer_over(id_hash: u32) -> bool;
    pub(crate) fn bp_ui_clay_hash_id(id: *const u8, len: u32, index: u32) -> u32;
    pub(crate) fn bp_ui_clay_abort_frame();
    pub(crate) fn bp_ui_clay_end(dt_sec: f32, out: *mut BpUiFrameOutput);
}

#[cfg(bp_ui_has_presenter)]
extern "C" {
    pub fn bp_ui_presenter_create_headless(
        width_px: u32,
        height_px: u32,
        scale: f32,
    ) -> *mut BpUiPresenter;
    pub fn bp_ui_presenter_create_window(
        width_pt: u32,
        height_pt: u32,
        title: *const core::ffi::c_char,
    ) -> *mut BpUiPresenter;
    pub fn bp_ui_presenter_destroy(p: *mut BpUiPresenter);
    pub fn bp_ui_presenter_upload_image(
        p: *mut BpUiPresenter,
        image_id: u32,
        rgba: *const u8,
        width: u32,
        height: u32,
    ) -> i32;
    pub fn bp_ui_presenter_free_image(p: *mut BpUiPresenter, image_id: u32);
    pub fn bp_ui_presenter_upload_depth_r8(
        p: *mut BpUiPresenter,
        r8: *const u8,
        width: u32,
        height: u32,
    ) -> i32;
    pub fn bp_ui_presenter_measure_text(
        p: *mut BpUiPresenter,
        utf8: *const u8,
        len: u32,
        font_id: u16,
        font_size: f32,
        letter_spacing: f32,
        out_w: *mut f32,
        out_h: *mut f32,
    );
    pub fn bp_ui_presenter_render_headless_png(
        p: *mut BpUiPresenter,
        cmds: *const BpUiCmd,
        cmd_count: u32,
        text_buf: *const u8,
        text_len: u32,
        width_px: u32,
        height_px: u32,
        scale: f32,
        out_png_path: *const core::ffi::c_char,
    ) -> i32;
    pub fn bp_ui_presenter_present(
        p: *mut BpUiPresenter,
        cmds: *const BpUiCmd,
        cmd_count: u32,
        text_buf: *const u8,
        text_len: u32,
        scale: f32,
    ) -> i32;
    #[cfg(target_os = "macos")]
    pub fn bp_ui_presenter_render_preview(
        p: *mut BpUiPresenter,
        shader_src: *const u8,
        shader_len: usize,
        params: *const u8,
        params_len: usize,
        width: u32,
        height: u32,
        time_sec: f32,
        out_luma: *mut f32,
    ) -> i32;
    pub fn bp_ui_presenter_render_preview_ex(
        p: *mut BpUiPresenter,
        shader_src: *const u8,
        shader_len: usize,
        params: *const u8,
        params_len: usize,
        source_image_id: u32,
        fx_src: *const u8,
        fx_len: usize,
        fx_params: *const u8,
        fx_params_len: usize,
        width: u32,
        height: u32,
        time_sec: f32,
        out_luma: *mut f32,
    ) -> i32;
    pub fn bp_ui_presenter_preview_pending(p: *const BpUiPresenter) -> bool;
    pub fn bp_ui_presenter_poll_events(p: *mut BpUiPresenter, out: *mut BpUiEvent, cap: u32)
    -> u32;
    pub fn bp_ui_presenter_take_dropped_path(
        p: *mut BpUiPresenter,
        out_buf: *mut u8,
        cap: u32,
    ) -> u32;
    pub fn bp_ui_presenter_window_size(
        p: *mut BpUiPresenter,
        out_w_pt: *mut u32,
        out_h_pt: *mut u32,
        out_scale: *mut f32,
    );
    pub fn bp_ui_presenter_gpu_bytes(p: *mut BpUiPresenter) -> u64;
    pub fn bp_ui_presenter_prefers_reduced_motion() -> bool;
    pub fn bp_ui_presenter_set_title(p: *mut BpUiPresenter, title: *const core::ffi::c_char);
}

#[cfg(all(test, target_os = "macos", bp_ui_has_presenter))]
mod preview_tests {
    use super::*;

    const SOLID_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;
vertex float4 shader_vs(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}
fragment float4 shader_fs(float4 p [[position]]) {
    return float4(1.0, 0.1, 0.1, 1.0);
}
"#;

    #[test]
    fn metal_preview_renders_private_slot_one_and_throttled_luma() {
        let path =
            std::env::temp_dir().join(format!("rastra-preview-slot1-{}.png", std::process::id()));
        let c_path = std::ffi::CString::new(path.to_string_lossy().as_bytes()).unwrap();
        unsafe {
            let presenter = bp_ui_presenter_create_headless(64, 48, 1.0);
            assert!(!presenter.is_null());
            let mut luma = -1.0;
            assert_eq!(
                bp_ui_presenter_render_preview(
                    presenter,
                    SOLID_MSL.as_ptr(),
                    SOLID_MSL.len(),
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    1.0,
                    &mut luma
                ),
                0
            );
            assert!((0.20..0.35).contains(&luma), "luma={luma}");
            assert_eq!(
                bp_ui_presenter_render_preview(
                    presenter,
                    SOLID_MSL.as_ptr(),
                    SOLID_MSL.len(),
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    2.0,
                    &mut luma
                ),
                0
            );
            assert!((0.20..0.35).contains(&luma));
            assert_eq!(
                bp_ui_presenter_render_preview(
                    presenter,
                    SOLID_MSL.as_ptr(),
                    SOLID_MSL.len(),
                    std::ptr::null(),
                    0,
                    0,
                    48,
                    2.0,
                    &mut luma
                ),
                -1
            );
            let cmd = BpUiCmd {
                kind: BP_UI_CMD_IMAGE,
                image_id: 1,
                w: 64.0,
                h: 48.0,
                p0: 1.0,
                color: BpUiColor::rgba(1.0, 1.0, 1.0, 1.0),
                ..Default::default()
            };
            assert_eq!(
                bp_ui_presenter_render_headless_png(
                    presenter,
                    &cmd,
                    1,
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    1.0,
                    c_path.as_ptr()
                ),
                0
            );
            assert!(std::fs::metadata(&path).unwrap().len() > 100);
            let red_png = std::fs::read(&path).unwrap();
            let green = [0u8, 255u8, 0u8, 255u8].repeat(64 * 48);
            assert_eq!(
                bp_ui_presenter_upload_image(presenter, 1, green.as_ptr(), 64, 48),
                0
            );
            assert_eq!(
                bp_ui_presenter_render_headless_png(
                    presenter,
                    &cmd,
                    1,
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    1.0,
                    c_path.as_ptr()
                ),
                0
            );
            let green_png = std::fs::read(&path).unwrap();
            assert_ne!(red_png, green_png, "upload slot 1 must clear preview");
            assert_eq!(
                bp_ui_presenter_render_preview(
                    presenter,
                    SOLID_MSL.as_ptr(),
                    SOLID_MSL.len(),
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    3.0,
                    &mut luma
                ),
                0
            );
            let other_path = std::env::temp_dir()
                .join(format!("rastra-preview-other-{}.png", std::process::id()));
            let c_other = std::ffi::CString::new(other_path.to_string_lossy().as_bytes()).unwrap();
            let other = bp_ui_presenter_create_headless(64, 48, 1.0);
            assert!(!other.is_null());
            assert_eq!(
                bp_ui_presenter_upload_image(other, 1, green.as_ptr(), 64, 48),
                0
            );
            assert_eq!(
                bp_ui_presenter_render_headless_png(
                    other,
                    &cmd,
                    1,
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    1.0,
                    c_other.as_ptr()
                ),
                0
            );
            assert_eq!(
                std::fs::read(&other_path).unwrap(),
                green_png,
                "presenters must be isolated"
            );
            std::fs::remove_file(&other_path).unwrap();
            bp_ui_presenter_destroy(other);
            assert_eq!(
                bp_ui_presenter_render_headless_png(
                    presenter,
                    &cmd,
                    1,
                    std::ptr::null(),
                    0,
                    64,
                    48,
                    1.0,
                    c_path.as_ptr()
                ),
                0
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
                red_png,
                "destroying another presenter must not clear slot 1"
            );
            if std::env::var_os("RASTRA_KEEP_PREVIEW_PNG").is_none() {
                std::fs::remove_file(&path).unwrap();
            } else {
                eprintln!("preview PNG: {}", path.display());
            }
            bp_ui_presenter_destroy(presenter);
        }
    }
}
