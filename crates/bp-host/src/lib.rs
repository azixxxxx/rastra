//! Safe Rust FFI wrapper over `host/native/bp_host.h` (ABI v3, ADR-0006 & ADR-0008).
//!
//! All native Objective-C (macOS) and C23 (Windows 11) code lives exclusively in
//! `host/native/{macos,windows}/` and is statically linked by `build.rs`.

use std::ffi::{CString, c_char, c_void};
use std::mem::{offset_of, size_of};

/// Host ABI version aligned with `BP_HOST_ABI_VERSION` in `host/native/bp_host.h`.
pub const BP_HOST_ABI_VERSION: u32 = 3;

/// Platform identifiers matching `BP_OS_*` in `host/native/bp_host.h`.
pub const BP_OS_UNKNOWN: i32 = -1;
pub const BP_OS_LINUX: i32 = 0;
pub const BP_OS_MACOS: i32 = 1;
pub const BP_OS_WINDOWS: i32 = 2;
pub const BP_OS_WASM: i32 = 3;

/// Scale mode constants matching `BP_SCALE_*` in `host/native/bp_host.h`.
pub const BP_SCALE_FILL: i32 = 0;
pub const BP_SCALE_FIT: i32 = 1;
pub const BP_SCALE_STRETCH: i32 = 2;

/// Daemon renderer mode constants matching `BP_MODE_*`.
pub const BP_MODE_IDLE: i32 = 0;
pub const BP_MODE_SHADER: i32 = 1;
pub const BP_MODE_VIDEO: i32 = 2;
pub const BP_MODE_WEB: i32 = 3;
pub const BP_MODE_IMAGE: i32 = 4;
pub const BP_MODE_SCENE: i32 = 5;

/// Capability bitmask flags returned by `bp_host_caps()`.
pub const BP_CAP_LIVE_SHADERS: u64 = 1 << 0;
pub const BP_CAP_VIDEO_LOOP: u64 = 1 << 1;
pub const BP_CAP_WEBVIEW: u64 = 1 << 2;
pub const BP_CAP_GPU_COMPOSITOR: u64 = 1 << 3;
pub const BP_CAP_DISPLAY_LINK: u64 = 1 << 4;
pub const BP_CAP_IPC_NATIVE: u64 = 1 << 5;
pub const BP_CAP_OFFSCREEN_GPU: u64 = 1 << 6;
pub const BP_CAP_PREVIEW_RGBA: u64 = 1 << 7;
pub const BP_CAP_SCALED_DECODE: u64 = 1 << 8;
pub const BP_CAP_HTTP_STREAM: u64 = 1 << 9;
pub const BP_CAP_FILE_DIALOG: u64 = 1 << 10;
pub const BP_CAP_HAPTIC: u64 = 1 << 11;
pub const BP_CAP_TRAY: u64 = 1 << 12;
pub const BP_CAP_TRANSITION: u64 = 1 << 13;

/// Desktop transition kinds matching `BP_TRANSITION_*`.
pub const BP_TRANSITION_NONE: u32 = 0;
pub const BP_TRANSITION_DEW: u32 = 1;
pub const BP_TRANSITION_WIPE: u32 = 2;
pub const BP_TRANSITION_BAYER: u32 = 3;

/// Preview ring slot count matching `BP_PREVIEW_SLOTS`.
pub const BP_PREVIEW_SLOTS: u32 = 2;

/// Typed native error code matching `BpErr` (`int32_t`).
pub type BpErr = i32;

pub const BP_OK: BpErr = 0;
pub const BP_ERR_INVALID_ARG: BpErr = -1;
pub const BP_ERR_UNSUPPORTED: BpErr = -2;
pub const BP_ERR_NOT_FOUND: BpErr = -3;
pub const BP_ERR_PERMISSION: BpErr = -4;
pub const BP_ERR_IO: BpErr = -5;
pub const BP_ERR_COMPILE_FAILED: BpErr = -6;
pub const BP_ERR_DEVICE_LOST: BpErr = -7;
pub const BP_ERR_IPC_BUSY: BpErr = -8;
pub const BP_ERR_IPC_DISCONNECT: BpErr = -9;
pub const BP_ERR_INTERNAL: BpErr = -10;
pub const BP_ERR_CANCELLED: BpErr = -11;
pub const BP_ERR_TOO_LARGE: BpErr = -12;
pub const BP_ERR_TIMEOUT: BpErr = -13;
pub const BP_ERR_INTEGRITY: BpErr = -14;

/// Maximum NDJSON IPC wire frame payload (1 MiB excluding trailing `\n`).
pub const BP_IPC_MAX_FRAME_BYTES: usize = 1024 * 1024;

/// C-ABI monitor descriptor matching `struct BpMonitorInfo` in `host/native/bp_host.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BpMonitorInfo {
    pub index: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_milli: i32,
    pub is_primary: i32,
    pub name: [u8; 128],
    pub display_id: [u8; 128],
}

/// C-ABI host status descriptor matching `struct BpHostStatus` in `host/native/bp_host.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BpHostStatus {
    pub pid: i64,
    pub start_us: i64,
    pub abi_version: u32,
    pub paused: i32,
    pub render_scale: f32,
    pub monitor_count: i32,
    pub renderer: [u8; 128],
}

// Compile-time ABI layout assertions matching `_Static_assert` in `host/native/bp_host.h`.
const _: () = {
    assert!(size_of::<BpErr>() == 4);
    assert!(size_of::<BpMonitorInfo>() == 284);
    assert!(offset_of!(BpMonitorInfo, index) == 0);
    assert!(offset_of!(BpMonitorInfo, x) == 4);
    assert!(offset_of!(BpMonitorInfo, y) == 8);
    assert!(offset_of!(BpMonitorInfo, width) == 12);
    assert!(offset_of!(BpMonitorInfo, height) == 16);
    assert!(offset_of!(BpMonitorInfo, scale_milli) == 20);
    assert!(offset_of!(BpMonitorInfo, is_primary) == 24);
    assert!(offset_of!(BpMonitorInfo, name) == 28);
    assert!(offset_of!(BpMonitorInfo, display_id) == 156);

    assert!(size_of::<BpHostStatus>() == 160);
    assert!(offset_of!(BpHostStatus, pid) == 0);
    assert!(offset_of!(BpHostStatus, start_us) == 8);
    assert!(offset_of!(BpHostStatus, abi_version) == 16);
    assert!(offset_of!(BpHostStatus, paused) == 20);
    assert!(offset_of!(BpHostStatus, render_scale) == 24);
    assert!(offset_of!(BpHostStatus, monitor_count) == 28);
    assert!(offset_of!(BpHostStatus, renderer) == 32);
};

/// Safe Rust representation of a detected display monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub index: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_factor: f32,
    pub is_primary: bool,
    pub name: String,
    pub display_id: String,
}

/// Format a monitor descriptor concisely for CLI and UI status bars.
pub fn format_monitor(m: &MonitorInfo) -> String {
    let prim = if m.is_primary { " [primary]" } else { "" };
    format!(
        "#{} {} [{}] ({}x{} @ {},{}, scale {}x){}",
        m.index, m.name, m.display_id, m.width, m.height, m.x, m.y, m.scale_factor, prim
    )
}

/// Check whether a capability bit is set in `caps`.
pub const fn has_cap(caps: u64, bit: u64) -> bool {
    (caps & bit) != 0
}

/// Return current compile-time OS tag (`1 = macOS`, `2 = Windows`, `0 = Linux`).
pub const fn current_os_tag() -> u8 {
    if cfg!(target_os = "macos") {
        1
    } else if cfg!(target_os = "windows") {
        2
    } else {
        0
    }
}

/// Human-readable error label for a `BpErr` code.
pub const fn bp_err_code_str(err: BpErr) -> &'static str {
    match err {
        BP_OK => "BP_OK",
        BP_ERR_INVALID_ARG => "BP_ERR_INVALID_ARG",
        BP_ERR_UNSUPPORTED => "BP_ERR_UNSUPPORTED",
        BP_ERR_NOT_FOUND => "BP_ERR_NOT_FOUND",
        BP_ERR_PERMISSION => "BP_ERR_PERMISSION",
        BP_ERR_IO => "BP_ERR_IO",
        BP_ERR_COMPILE_FAILED => "BP_ERR_COMPILE_FAILED",
        BP_ERR_DEVICE_LOST => "BP_ERR_DEVICE_LOST",
        BP_ERR_IPC_BUSY => "BP_ERR_IPC_BUSY",
        BP_ERR_IPC_DISCONNECT => "BP_ERR_IPC_DISCONNECT",
        BP_ERR_CANCELLED => "BP_ERR_CANCELLED",
        BP_ERR_TOO_LARGE => "BP_ERR_TOO_LARGE",
        BP_ERR_TIMEOUT => "BP_ERR_TIMEOUT",
        BP_ERR_INTEGRITY => "BP_ERR_INTEGRITY",
        _ => "BP_ERR_INTERNAL",
    }
}

fn decode_fixed_cstr(buf: &[u8; 128]) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if len == 0 {
        return "Display".to_string();
    }
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
unsafe extern "C" {
    fn bp_host_caps() -> u64;
    fn bp_host_platform_os() -> i32;
    fn bp_host_monitor_count() -> i32;
    fn bp_host_monitor_info(index: i32, out: *mut BpMonitorInfo) -> BpErr;
    fn bp_host_is_fullscreen_active() -> i32;
    fn bp_host_is_on_battery() -> i32;
    fn bp_host_is_low_power_mode() -> i32;
    fn bp_host_current_exe_path(out_buf: *mut u8, out_cap: usize) -> i32;

    fn bp_host_render_shader_png(
        msl_src: *const c_char,
        msl_len: usize,
        params: *const u8,
        params_len: usize,
        width: i32,
        height: i32,
        time_sec: f32,
        out_png_path: *const c_char,
    ) -> BpErr;

    fn bp_host_save_rgba_png(
        rgba: *const u8,
        rgba_len: usize,
        width: i32,
        height: i32,
        out_png_path: *const c_char,
    ) -> BpErr;

    fn bp_host_render_image_fx_png(
        rgba: *const u8,
        rgba_len: usize,
        width: i32,
        height: i32,
        fx_src: *const c_char,
        fx_len: usize,
        fx_params: *const u8,
        fx_params_len: usize,
        time_sec: f32,
        out_png_path: *const c_char,
    ) -> BpErr;

    fn bp_host_ipc_request(
        socket_path: *const c_char,
        req_bytes: *const u8,
        req_len: usize,
        resp_buf: *mut u8,
        resp_cap: usize,
        out_resp_len: *mut usize,
    ) -> BpErr;

    fn bp_host_ipc_spawn_daemon(exe_path: *const c_char, socket_path: *const c_char) -> BpErr;
    fn bp_host_force_stop(pid: i64, expected_exe: *const c_char, expected_start_us: i64) -> BpErr;
    fn bp_host_spawn_detached(
        exe_path: *const c_char,
        args_nul_sep: *const c_char,
        args_len: usize,
        out_pid: *mut i64,
    ) -> BpErr;
    fn bp_host_terminate_pid(pid: i64) -> BpErr;

    fn bp_host_run_daemon(socket_path: *const c_char, duration_sec: i32) -> BpErr;
    fn bp_host_run_video(
        path: *const c_char,
        monitor_idx: i32,
        scale_mode: i32,
        volume: i32,
        muted: i32,
        pause_fs: i32,
        pause_bat: i32,
        duration_sec: i32,
    ) -> BpErr;
    fn bp_host_run_shader_msl(
        msl_src: *const c_char,
        msl_len: usize,
        params: *const u8,
        params_len: usize,
        monitor_idx: i32,
        fps_limit: i32,
        pause_fs: i32,
        pause_bat: i32,
        duration_sec: i32,
    ) -> BpErr;
    fn bp_host_run_web(
        url_or_path: *const c_char,
        props_json: *const c_char,
        monitor_idx: i32,
        pause_fs: i32,
        pause_bat: i32,
        duration_sec: i32,
    ) -> BpErr;
    fn bp_host_run_rgba_image(
        rgba: *const u8,
        rgba_len: usize,
        width: i32,
        height: i32,
        monitor_idx: i32,
        scale_mode: i32,
        duration_sec: i32,
    ) -> BpErr;

    // ABI v3 additive native helpers (ADR-0008).
    fn bp_host_render_preview_rgba(
        shader_src: *const c_char,
        shader_len: usize,
        params: *const u8,
        params_len: usize,
        width: i32,
        height: i32,
        time_sec: f32,
        slot: u32,
        out_rgba: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> BpErr;
    fn bp_host_preview_release();
    fn bp_host_decode_scaled_rgba(
        path: *const c_char,
        max_width: u32,
        max_height: u32,
        out_rgba: *mut *mut u8,
        out_len: *mut usize,
        out_width: *mut i32,
        out_height: *mut i32,
    ) -> BpErr;
    fn bp_host_free(ptr: *mut c_void);
    fn bp_host_http_download(
        url: *const c_char,
        dest_path: *const c_char,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: *const u8,
        out_sha256: *mut u8,
        out_downloaded: *mut u64,
    ) -> BpErr;
    fn bp_host_open_file_dialog(
        title: *const c_char,
        extensions_csv: *const c_char,
        out_path: *mut c_char,
        out_cap: usize,
    ) -> BpErr;
    fn bp_host_haptic_tick();
    fn bp_host_prefers_reduced_motion() -> i32;
    fn bp_host_daemon_set_tray_enabled(enabled: i32) -> BpErr;
    fn bp_host_daemon_set_transition(
        kind: u32,
        duration_ms: u32,
        pause_flywheel_ms: u32,
    ) -> BpErr;
}

/// Parameters for `WallpaperHost::run_video`.
#[derive(Clone, Debug)]
pub struct RunVideoOpts<'a> {
    pub path: &'a str,
    pub monitor_idx: i32,
    pub scale_mode: i32,
    pub volume: i32,
    pub muted: bool,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub duration_sec: i32,
}

/// Parameters for `WallpaperHost::run_shader`.
#[derive(Clone, Debug)]
pub struct RunShaderOpts<'a> {
    pub shader_src: &'a str,
    pub params: &'a [u8],
    pub monitor_idx: i32,
    pub fps_limit: i32,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub duration_sec: i32,
}

/// Parameters for `WallpaperHost::run_web`.
#[derive(Clone, Debug)]
pub struct RunWebOpts<'a> {
    pub url_or_path: &'a str,
    pub props_json: &'a str,
    pub monitor_idx: i32,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub duration_sec: i32,
}

/// Parameters for `WallpaperHost::render_image_fx_png`.
#[derive(Clone, Debug)]
pub struct RenderImageFxOpts<'a> {
    pub rgba: &'a [u8],
    pub width: i32,
    pub height: i32,
    pub fx_src: &'a str,
    pub fx_params: &'a [u8],
    pub time_sec: f32,
    pub out_png_path: &'a str,
}

/// Capability-safe wallpaper host trait so CLI & GUI can be tested with `MockHost`.
pub trait WallpaperHost {
    fn host_caps(&self) -> u64;
    fn platform_os(&self) -> i32;
    fn list_monitors(&self) -> Vec<MonitorInfo>;
    fn is_fullscreen_active(&self) -> bool;
    fn is_on_battery(&self) -> bool;
    fn is_low_power_mode(&self) -> bool;
    fn current_exe_path(&self) -> String;

    fn render_shader_png(
        &self,
        shader_src: &str,
        params: &[u8],
        width: i32,
        height: i32,
        time_sec: f32,
        out_png_path: &str,
    ) -> BpErr;

    fn save_rgba_png(&self, rgba: &[u8], width: i32, height: i32, out_png_path: &str) -> BpErr;
    fn render_image_fx_png(&self, opts: &RenderImageFxOpts<'_>) -> BpErr;

    fn ipc_request(&self, socket_path: &str, request: &str) -> Result<String, BpErr>;
    fn spawn_daemon(&self, exe_path: &str, socket_path: &str) -> BpErr;
    fn run_daemon(&self, socket_path: &str, duration_sec: i32) -> BpErr;
    fn force_stop(&self, pid: i64, expected_exe: &str, expected_start_us: i64) -> BpErr;
    fn spawn_detached(&self, exe_path: &str, args: &[&str]) -> Result<i64, BpErr>;
    fn terminate_pid(&self, pid: i64) -> BpErr;

    fn run_video(&self, opts: &RunVideoOpts<'_>) -> BpErr;
    fn run_shader(&self, opts: &RunShaderOpts<'_>) -> BpErr;
    fn run_web(&self, opts: &RunWebOpts<'_>) -> BpErr;
    fn run_rgba_image(
        &self,
        rgba: &[u8],
        width: i32,
        height: i32,
        monitor_idx: i32,
        scale_mode: i32,
        duration_sec: i32,
    ) -> BpErr;

    // ABI v3 additive helpers.
    #[allow(clippy::too_many_arguments)]
    fn render_preview_rgba(
        &self,
        shader_src: &str,
        params: &[u8],
        width: i32,
        height: i32,
        time_sec: f32,
        slot: u32,
        out_rgba: &mut [u8],
    ) -> Result<usize, BpErr> {
        let _ = (shader_src, params, width, height, time_sec, slot, out_rgba);
        Err(BP_ERR_UNSUPPORTED)
    }
    fn preview_release(&self) {}
    fn decode_scaled_rgba(
        &self,
        path: &str,
        max_width: u32,
        max_height: u32,
    ) -> Result<(Vec<u8>, i32, i32), BpErr> {
        let _ = (path, max_width, max_height);
        Err(BP_ERR_UNSUPPORTED)
    }
    fn http_download(
        &self,
        url: &str,
        dest_path: &str,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: Option<&[u8; 32]>,
    ) -> Result<([u8; 32], u64), BpErr> {
        let _ = (url, dest_path, max_bytes, timeout_ms, expected_sha256);
        Err(BP_ERR_UNSUPPORTED)
    }
    fn open_file_dialog(
        &self,
        title: Option<&str>,
        extensions_csv: Option<&str>,
    ) -> Result<String, BpErr> {
        let _ = (title, extensions_csv);
        Err(BP_ERR_UNSUPPORTED)
    }
    fn haptic_tick(&self) {}
    fn prefers_reduced_motion(&self) -> bool {
        false
    }
    fn daemon_set_tray_enabled(&self, enabled: bool) -> BpErr {
        let _ = enabled;
        BP_ERR_UNSUPPORTED
    }
    fn daemon_set_transition(
        &self,
        kind: u32,
        duration_ms: u32,
        pause_flywheel_ms: u32,
    ) -> BpErr {
        let _ = (kind, duration_ms, pause_flywheel_ms);
        BP_ERR_UNSUPPORTED
    }
}

/// Live OS implementation backed by `host/native/{macos,windows}/*`.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveHost;

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl WallpaperHost for LiveHost {
    fn host_caps(&self) -> u64 {
        unsafe { bp_host_caps() }
    }

    fn platform_os(&self) -> i32 {
        unsafe { bp_host_platform_os() }
    }

    fn list_monitors(&self) -> Vec<MonitorInfo> {
        let count = unsafe { bp_host_monitor_count() };
        if count <= 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let mut raw = BpMonitorInfo {
                index: 0,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                scale_milli: 1000,
                is_primary: 0,
                name: [0u8; 128],
                display_id: [0u8; 128],
            };
            if unsafe { bp_host_monitor_info(idx, &mut raw) } == BP_OK {
                out.push(MonitorInfo {
                    index: raw.index,
                    x: raw.x,
                    y: raw.y,
                    width: raw.width,
                    height: raw.height,
                    scale_factor: raw.scale_milli as f32 / 1000.0,
                    is_primary: raw.is_primary != 0,
                    name: decode_fixed_cstr(&raw.name),
                    display_id: decode_fixed_cstr(&raw.display_id),
                });
            }
        }
        out
    }

    fn is_fullscreen_active(&self) -> bool {
        unsafe { bp_host_is_fullscreen_active() != 0 }
    }

    fn is_on_battery(&self) -> bool {
        unsafe { bp_host_is_on_battery() != 0 }
    }

    fn is_low_power_mode(&self) -> bool {
        unsafe { bp_host_is_low_power_mode() != 0 }
    }

    fn current_exe_path(&self) -> String {
        let mut buf = vec![0u8; 4096];
        let n = unsafe { bp_host_current_exe_path(buf.as_mut_ptr(), buf.len()) };
        if n > 0 {
            let len = (n as usize).min(buf.len());
            return String::from_utf8_lossy(&buf[..len]).into_owned();
        }
        std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn render_shader_png(
        &self,
        shader_src: &str,
        params: &[u8],
        width: i32,
        height: i32,
        time_sec: f32,
        out_png_path: &str,
    ) -> BpErr {
        let Ok(c_out) = CString::new(out_png_path) else {
            return BP_ERR_INVALID_ARG;
        };
        let params_ptr = if params.is_empty() {
            std::ptr::null()
        } else {
            params.as_ptr()
        };
        unsafe {
            bp_host_render_shader_png(
                shader_src.as_ptr().cast::<c_char>(),
                shader_src.len(),
                params_ptr,
                params.len(),
                width,
                height,
                time_sec,
                c_out.as_ptr(),
            )
        }
    }

    fn save_rgba_png(&self, rgba: &[u8], width: i32, height: i32, out_png_path: &str) -> BpErr {
        let Ok(c_out) = CString::new(out_png_path) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe {
            bp_host_save_rgba_png(rgba.as_ptr(), rgba.len(), width, height, c_out.as_ptr())
        }
    }

    fn render_image_fx_png(&self, opts: &RenderImageFxOpts<'_>) -> BpErr {
        let Ok(c_out) = CString::new(opts.out_png_path) else {
            return BP_ERR_INVALID_ARG;
        };
        let fx_src_ptr = if opts.fx_src.is_empty() {
            std::ptr::null()
        } else {
            opts.fx_src.as_ptr().cast::<c_char>()
        };
        let fx_params_ptr = if opts.fx_params.is_empty() {
            std::ptr::null()
        } else {
            opts.fx_params.as_ptr()
        };
        unsafe {
            bp_host_render_image_fx_png(
                opts.rgba.as_ptr(),
                opts.rgba.len(),
                opts.width,
                opts.height,
                fx_src_ptr,
                opts.fx_src.len(),
                fx_params_ptr,
                opts.fx_params.len(),
                opts.time_sec,
                c_out.as_ptr(),
            )
        }
    }

    fn ipc_request(&self, socket_path: &str, request: &str) -> Result<String, BpErr> {
        let c_sock = CString::new(socket_path).map_err(|_| BP_ERR_INVALID_ARG)?;
        let mut resp_buf = vec![0u8; BP_IPC_MAX_FRAME_BYTES + 1];
        let mut resp_len: usize = 0;
        let rc = unsafe {
            bp_host_ipc_request(
                c_sock.as_ptr(),
                request.as_ptr(),
                request.len(),
                resp_buf.as_mut_ptr(),
                resp_buf.len(),
                &mut resp_len,
            )
        };
        if rc != BP_OK {
            return Err(rc);
        }
        let clamped = resp_len.min(resp_buf.len());
        Ok(String::from_utf8_lossy(&resp_buf[..clamped]).into_owned())
    }

    fn spawn_daemon(&self, exe_path: &str, socket_path: &str) -> BpErr {
        let Ok(c_exe) = CString::new(exe_path) else {
            return BP_ERR_INVALID_ARG;
        };
        let Ok(c_sock) = CString::new(socket_path) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe { bp_host_ipc_spawn_daemon(c_exe.as_ptr(), c_sock.as_ptr()) }
    }

    fn run_daemon(&self, socket_path: &str, duration_sec: i32) -> BpErr {
        let Ok(c_sock) = CString::new(socket_path) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe { bp_host_run_daemon(c_sock.as_ptr(), duration_sec) }
    }

    fn force_stop(&self, pid: i64, expected_exe: &str, expected_start_us: i64) -> BpErr {
        let Ok(c_exe) = CString::new(expected_exe) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe { bp_host_force_stop(pid, c_exe.as_ptr(), expected_start_us) }
    }

    fn spawn_detached(&self, exe_path: &str, args: &[&str]) -> Result<i64, BpErr> {
        let c_exe = CString::new(exe_path).map_err(|_| BP_ERR_INVALID_ARG)?;
        let mut packed = Vec::new();
        for a in args {
            if a.as_bytes().contains(&0) {
                return Err(BP_ERR_INVALID_ARG);
            }
            packed.extend_from_slice(a.as_bytes());
            packed.push(0);
        }
        let mut pid: i64 = 0;
        let ptr = if packed.is_empty() {
            std::ptr::null()
        } else {
            packed.as_ptr().cast::<c_char>()
        };
        let rc = unsafe { bp_host_spawn_detached(c_exe.as_ptr(), ptr, packed.len(), &mut pid) };
        if rc != BP_OK {
            return Err(rc);
        }
        Ok(pid)
    }

    fn terminate_pid(&self, pid: i64) -> BpErr {
        unsafe { bp_host_terminate_pid(pid) }
    }

    fn run_video(&self, opts: &RunVideoOpts<'_>) -> BpErr {
        let Ok(c_path) = CString::new(opts.path) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe {
            bp_host_run_video(
                c_path.as_ptr(),
                opts.monitor_idx,
                opts.scale_mode,
                opts.volume,
                i32::from(opts.muted),
                i32::from(opts.pause_fs),
                i32::from(opts.pause_bat),
                opts.duration_sec,
            )
        }
    }

    fn run_shader(&self, opts: &RunShaderOpts<'_>) -> BpErr {
        let params_ptr = if opts.params.is_empty() {
            std::ptr::null()
        } else {
            opts.params.as_ptr()
        };
        unsafe {
            bp_host_run_shader_msl(
                opts.shader_src.as_ptr().cast::<c_char>(),
                opts.shader_src.len(),
                params_ptr,
                opts.params.len(),
                opts.monitor_idx,
                opts.fps_limit,
                i32::from(opts.pause_fs),
                i32::from(opts.pause_bat),
                opts.duration_sec,
            )
        }
    }

    fn run_web(&self, opts: &RunWebOpts<'_>) -> BpErr {
        let Ok(c_url) = CString::new(opts.url_or_path) else {
            return BP_ERR_INVALID_ARG;
        };
        let Ok(c_props) = CString::new(opts.props_json) else {
            return BP_ERR_INVALID_ARG;
        };
        unsafe {
            bp_host_run_web(
                c_url.as_ptr(),
                c_props.as_ptr(),
                opts.monitor_idx,
                i32::from(opts.pause_fs),
                i32::from(opts.pause_bat),
                opts.duration_sec,
            )
        }
    }

    fn run_rgba_image(
        &self,
        rgba: &[u8],
        width: i32,
        height: i32,
        monitor_idx: i32,
        scale_mode: i32,
        duration_sec: i32,
    ) -> BpErr {
        unsafe {
            bp_host_run_rgba_image(
                rgba.as_ptr(),
                rgba.len(),
                width,
                height,
                monitor_idx,
                scale_mode,
                duration_sec,
            )
        }
    }

    fn render_preview_rgba(
        &self,
        shader_src: &str,
        params: &[u8],
        width: i32,
        height: i32,
        time_sec: f32,
        slot: u32,
        out_rgba: &mut [u8],
    ) -> Result<usize, BpErr> {
        let params_ptr = if params.is_empty() {
            std::ptr::null()
        } else {
            params.as_ptr()
        };
        let mut written: usize = 0;
        let rc = unsafe {
            bp_host_render_preview_rgba(
                shader_src.as_ptr().cast::<c_char>(),
                shader_src.len(),
                params_ptr,
                params.len(),
                width,
                height,
                time_sec,
                slot,
                out_rgba.as_mut_ptr(),
                out_rgba.len(),
                &mut written,
            )
        };
        if rc == BP_OK {
            Ok(written)
        } else {
            Err(rc)
        }
    }

    fn preview_release(&self) {
        unsafe { bp_host_preview_release() }
    }

    fn decode_scaled_rgba(
        &self,
        path: &str,
        max_width: u32,
        max_height: u32,
    ) -> Result<(Vec<u8>, i32, i32), BpErr> {
        let c_path = CString::new(path).map_err(|_| BP_ERR_INVALID_ARG)?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut len: usize = 0;
        let mut w: i32 = 0;
        let mut h: i32 = 0;
        let rc = unsafe {
            bp_host_decode_scaled_rgba(
                c_path.as_ptr(),
                max_width,
                max_height,
                &mut ptr,
                &mut len,
                &mut w,
                &mut h,
            )
        };
        if rc != BP_OK || ptr.is_null() {
            if !ptr.is_null() {
                unsafe { bp_host_free(ptr.cast::<c_void>()) };
            }
            return Err(if rc != BP_OK { rc } else { BP_ERR_IO });
        }
        let pixels = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { bp_host_free(ptr.cast::<c_void>()) };
        Ok((pixels, w, h))
    }

    fn http_download(
        &self,
        url: &str,
        dest_path: &str,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: Option<&[u8; 32]>,
    ) -> Result<([u8; 32], u64), BpErr> {
        let c_url = CString::new(url).map_err(|_| BP_ERR_INVALID_ARG)?;
        let c_dest = CString::new(dest_path).map_err(|_| BP_ERR_INVALID_ARG)?;
        let exp_ptr = expected_sha256.map_or(std::ptr::null(), |h| h.as_ptr());
        let mut out_sha = [0u8; 32];
        let mut downloaded: u64 = 0;
        let rc = unsafe {
            bp_host_http_download(
                c_url.as_ptr(),
                c_dest.as_ptr(),
                max_bytes,
                timeout_ms,
                exp_ptr,
                out_sha.as_mut_ptr(),
                &mut downloaded,
            )
        };
        if rc == BP_OK {
            Ok((out_sha, downloaded))
        } else {
            Err(rc)
        }
    }

    fn open_file_dialog(
        &self,
        title: Option<&str>,
        extensions_csv: Option<&str>,
    ) -> Result<String, BpErr> {
        let c_title = match title {
            Some(t) => Some(CString::new(t).map_err(|_| BP_ERR_INVALID_ARG)?),
            None => None,
        };
        let c_ext = match extensions_csv {
            Some(e) => Some(CString::new(e).map_err(|_| BP_ERR_INVALID_ARG)?),
            None => None,
        };
        let mut buf = vec![0u8; 4096];
        let rc = unsafe {
            bp_host_open_file_dialog(
                c_title.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                c_ext.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
            )
        };
        if rc != BP_OK {
            return Err(rc);
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
    }

    fn haptic_tick(&self) {
        unsafe { bp_host_haptic_tick() }
    }

    fn prefers_reduced_motion(&self) -> bool {
        unsafe { bp_host_prefers_reduced_motion() != 0 }
    }

    fn daemon_set_tray_enabled(&self, enabled: bool) -> BpErr {
        unsafe { bp_host_daemon_set_tray_enabled(i32::from(enabled)) }
    }

    fn daemon_set_transition(
        &self,
        kind: u32,
        duration_ms: u32,
        pause_flywheel_ms: u32,
    ) -> BpErr {
        unsafe { bp_host_daemon_set_transition(kind, duration_ms, pause_flywheel_ms) }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl WallpaperHost for LiveHost {
    fn host_caps(&self) -> u64 {
        0
    }
    fn platform_os(&self) -> i32 {
        BP_OS_LINUX
    }
    fn list_monitors(&self) -> Vec<MonitorInfo> {
        Vec::new()
    }
    fn is_fullscreen_active(&self) -> bool {
        false
    }
    fn is_on_battery(&self) -> bool {
        false
    }
    fn is_low_power_mode(&self) -> bool {
        false
    }
    fn current_exe_path(&self) -> String {
        std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
    fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> {
        Err(BP_ERR_UNSUPPORTED)
    }
    fn spawn_daemon(&self, _: &str, _: &str) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn run_daemon(&self, _: &str, _: i32) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> {
        Err(BP_ERR_UNSUPPORTED)
    }
    fn terminate_pid(&self, _: i64) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
    fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr {
        BP_ERR_UNSUPPORTED
    }
}

/// Deterministic mock host implementation for unit testing CLI & orchestration logic.
#[derive(Clone, Debug)]
pub struct MockHost {
    pub caps: u64,
    pub os_id: i32,
    pub monitors: Vec<MonitorInfo>,
    pub exe_path: String,
    pub ipc_connected: bool,
}

impl Default for MockHost {
    fn default() -> Self {
        Self {
            caps: (1 << 14) - 1,
            os_id: BP_OS_MACOS,
            monitors: vec![
                MonitorInfo {
                    index: 0,
                    x: 0,
                    y: 0,
                    width: 1512,
                    height: 982,
                    scale_factor: 2.0,
                    is_primary: true,
                    name: "Built-in Retina".to_string(),
                    display_id: "builtin".to_string(),
                },
                MonitorInfo {
                    index: 1,
                    x: 1512,
                    y: 0,
                    width: 2560,
                    height: 1440,
                    scale_factor: 1.0,
                    is_primary: false,
                    name: "Studio Display".to_string(),
                    display_id: "studio".to_string(),
                },
            ],
            exe_path: "/mock/bloodpaper".to_string(),
            ipc_connected: true,
        }
    }
}

impl WallpaperHost for MockHost {
    fn host_caps(&self) -> u64 {
        self.caps
    }
    fn platform_os(&self) -> i32 {
        self.os_id
    }
    fn list_monitors(&self) -> Vec<MonitorInfo> {
        self.monitors.clone()
    }
    fn is_fullscreen_active(&self) -> bool {
        false
    }
    fn is_on_battery(&self) -> bool {
        false
    }
    fn is_low_power_mode(&self) -> bool {
        false
    }
    fn current_exe_path(&self) -> String {
        self.exe_path.clone()
    }
    fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr {
        BP_OK
    }
    fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr {
        BP_OK
    }
    fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr {
        BP_OK
    }
    fn ipc_request(&self, _: &str, request: &str) -> Result<String, BpErr> {
        if !self.ipc_connected {
            return Err(BP_ERR_IPC_DISCONNECT);
        }
        if request.contains("\"stop\"") {
            return Ok("{\"v\":1,\"id\":1,\"ok\":true,\"data\":{}}".to_string());
        }
        Ok("{\"v\":1,\"id\":1,\"ok\":true,\"data\":{\"state\":\"mock\"}}".to_string())
    }
    fn spawn_daemon(&self, _: &str, _: &str) -> BpErr {
        BP_OK
    }
    fn run_daemon(&self, _: &str, _: i32) -> BpErr {
        BP_OK
    }
    fn force_stop(&self, pid: i64, _: &str, _: i64) -> BpErr {
        match pid {
            4243 => BP_ERR_INVALID_ARG,
            4244 => BP_ERR_PERMISSION,
            4245 => BP_ERR_NOT_FOUND,
            _ => BP_OK,
        }
    }
    fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> {
        Ok(4242)
    }
    fn terminate_pid(&self, pid: i64) -> BpErr {
        match pid {
            4243 => BP_ERR_INVALID_ARG,
            4244 => BP_ERR_PERMISSION,
            4245 => BP_ERR_IO,
            _ => BP_OK,
        }
    }
    fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr {
        BP_OK
    }
    fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr {
        BP_OK
    }
    fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr {
        BP_OK
    }
    fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr {
        BP_OK
    }
    fn daemon_set_tray_enabled(&self, _: bool) -> BpErr {
        BP_OK
    }
    fn daemon_set_transition(&self, kind: u32, _: u32, _: u32) -> BpErr {
        if kind > BP_TRANSITION_BAYER {
            BP_ERR_INVALID_ARG
        } else {
            BP_OK
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_host_lists_two_monitors_and_formats() {
        let host = MockHost::default();
        let mons = host.list_monitors();
        assert_eq!(mons.len(), 2);
        assert!(mons[0].is_primary);
        assert_eq!(mons[0].display_id, "builtin");
        let s = format_monitor(&mons[0]);
        assert!(s.contains("[primary]"));
        assert!(s.contains("1512x982"));
    }

    #[test]
    fn decode_fixed_cstr_handles_empty_and_nul() {
        let empty = [0u8; 128];
        assert_eq!(decode_fixed_cstr(&empty), "Display");
        let mut buf = [0u8; 128];
        buf[..6].copy_from_slice(b"Retina");
        assert_eq!(decode_fixed_cstr(&buf), "Retina");
    }

    #[test]
    fn host_caps_and_err_strings_match_abi_v3() {
        assert_eq!(BP_HOST_ABI_VERSION, 3);
        let all_caps = (1u64 << 14) - 1;
        assert!(has_cap(all_caps, BP_CAP_LIVE_SHADERS));
        assert!(has_cap(all_caps, BP_CAP_OFFSCREEN_GPU));
        assert!(has_cap(all_caps, BP_CAP_PREVIEW_RGBA));
        assert!(has_cap(all_caps, BP_CAP_SCALED_DECODE));
        assert!(has_cap(all_caps, BP_CAP_HTTP_STREAM));
        assert!(has_cap(all_caps, BP_CAP_FILE_DIALOG));
        assert!(has_cap(all_caps, BP_CAP_TRAY));
        assert!(has_cap(all_caps, BP_CAP_TRANSITION));
        assert_eq!(bp_err_code_str(BP_OK), "BP_OK");
        assert_eq!(bp_err_code_str(BP_ERR_COMPILE_FAILED), "BP_ERR_COMPILE_FAILED");
        assert_eq!(bp_err_code_str(BP_ERR_IPC_DISCONNECT), "BP_ERR_IPC_DISCONNECT");
        assert_eq!(bp_err_code_str(BP_ERR_CANCELLED), "BP_ERR_CANCELLED");
        assert_eq!(bp_err_code_str(BP_ERR_TOO_LARGE), "BP_ERR_TOO_LARGE");
        assert_eq!(bp_err_code_str(BP_ERR_TIMEOUT), "BP_ERR_TIMEOUT");
        assert_eq!(bp_err_code_str(BP_ERR_INTEGRITY), "BP_ERR_INTEGRITY");
    }

    #[test]
    fn live_host_gui_safe_queries_do_not_crash() {
        let host = LiveHost;
        let os = host.platform_os();
        #[cfg(target_os = "macos")]
        assert_eq!(os, BP_OS_MACOS);
        #[cfg(target_os = "windows")]
        assert_eq!(os, BP_OS_WINDOWS);
        let caps = host.host_caps();
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            assert!(has_cap(caps, BP_CAP_LIVE_SHADERS));
            assert!(has_cap(caps, BP_CAP_PREVIEW_RGBA));
            assert!(has_cap(caps, BP_CAP_SCALED_DECODE));
            assert!(has_cap(caps, BP_CAP_HTTP_STREAM));
            assert!(has_cap(caps, BP_CAP_TRAY));
            assert!(has_cap(caps, BP_CAP_TRANSITION));
        }
        let _ = host.list_monitors();
        let _ = host.is_on_battery();
        let _ = host.is_low_power_mode();
        let _ = host.prefers_reduced_motion();
        host.preview_release();
        assert!(!host.current_exe_path().is_empty());
    }
}
