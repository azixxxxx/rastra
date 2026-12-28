//! Safe Rust FFI wrapper over `host/native/bp_host.h` (ABI v3 + additive v3.1, ADR-0009).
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
/// Maximum pixel allocation budget matching `BP_HOST_MAX_ALLOC_BYTES` in `host/native/bp_host.h`.
pub const BP_HOST_MAX_ALLOC_BYTES: usize = 64 * 1024 * 1024;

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

/// Safe request header. Debug output deliberately redacts values.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for HttpHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpHeader")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .finish()
    }
}

/// Native ABI v3.1 result. HTTP error responses retain status and Retry-After.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpDownloadResult {
    pub err_code: BpErr,
    pub http_status: u16,
    pub retry_after_sec: u32,
    pub bytes_written: u64,
    pub sha256_hex: String,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BpHttpHeaderFfi {
    name: *const c_char,
    value: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BpHttpResultFfi {
    err_code: BpErr,
    http_status: u16,
    retry_after_sec: u32,
    bytes_written: u64,
    sha256_hex: [u8; 65],
}

const _: () = {
    assert!(size_of::<BpHttpHeaderFfi>() == 16);
    assert!(size_of::<BpHttpResultFfi>() == 96);
    assert!(offset_of!(BpHttpResultFfi, http_status) == 4);
    assert!(offset_of!(BpHttpResultFfi, retry_after_sec) == 8);
    assert!(offset_of!(BpHttpResultFfi, bytes_written) == 16);
    assert!(offset_of!(BpHttpResultFfi, sha256_hex) == 24);
};

fn http_header_allowed(name: &str) -> bool {
    ["Accept", "User-Agent", "AIC-User-Agent", "X-API-Key"]
        .iter()
        .any(|allowed| name.eq_ignore_ascii_case(allowed))
}

fn http_header_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn normalize_http_host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        authority.find(']').map(|end| &authority[1..end])?
    } else {
        authority.split(':').next()?
    };
    Some(host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase())
}

/// Validate before crossing FFI. Native code repeats every check independently.
fn validate_http_headers(url: &str, headers: &[HttpHeader]) -> Result<(), BpErr> {
    if headers.len() > 32 {
        return Err(BP_ERR_INVALID_ARG);
    }
    let pinned_host = normalize_http_host(url).as_deref() == Some("wallhaven.cc");
    let https = url
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    for (index, header) in headers.iter().enumerate() {
        if !http_header_token(&header.name)
            || !http_header_allowed(&header.name)
            || header
                .value
                .bytes()
                .any(|b| (b < 0x20 && b != b'\t') || b >= 0x7f)
            || header.value.len() > 8192
            || header.name.len() > 256
        {
            return Err(BP_ERR_INVALID_ARG);
        }
        if headers[..index]
            .iter()
            .any(|prior| prior.name.eq_ignore_ascii_case(&header.name))
        {
            return Err(BP_ERR_INVALID_ARG);
        }
        if header.name.eq_ignore_ascii_case("X-API-Key") && !(https && pinned_host) {
            return Err(BP_ERR_INVALID_ARG);
        }
    }
    Ok(())
}

fn classify_http_result(raw: BpHttpResultFfi, rc: BpErr) -> Result<HttpDownloadResult, BpErr> {
    let end = raw.sha256_hex.iter().position(|&b| b == 0).unwrap_or(65);
    let result = HttpDownloadResult {
        err_code: raw.err_code,
        http_status: raw.http_status,
        retry_after_sec: raw.retry_after_sec,
        bytes_written: raw.bytes_written,
        sha256_hex: String::from_utf8_lossy(&raw.sha256_hex[..end]).into_owned(),
    };
    if rc == BP_OK || (raw.http_status != 0 && raw.http_status != 200 && rc == raw.err_code) {
        Ok(result)
    } else {
        Err(rc)
    }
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
        BP_ERR_INTERNAL => "BP_ERR_INTERNAL",
        _ => "BP_ERR_UNKNOWN",
    }
}

fn decode_fixed_cstr(buf: &[u8; 128], fallback: &str) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if len == 0 {
        return fallback.to_string();
    }
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// Validate output buffer capacity for `bp_host_current_exe_path` (`A15 P0-2`).
/// Rejects `cap < 2` (Windows `WideCharToMultiByte` enters size-query mode at `cap - 1 == 0`)
/// and `cap > i32::MAX` (prevents signed `int` truncation across C ABI).
pub fn validate_path_buf_cap(cap: usize) -> Result<usize, BpErr> {
    if cap < 2 || cap > i32::MAX as usize {
        return Err(BP_ERR_INVALID_ARG);
    }
    Ok(cap)
}

/// Wrapper that zeroizes sensitive header bytes on drop (`A15 P2-3`).
struct SecretCString(Vec<u8>);

impl SecretCString {
    fn new(s: &str) -> Result<Self, BpErr> {
        let cs = CString::new(s).map_err(|_| BP_ERR_INVALID_ARG)?;
        Ok(Self(cs.into_bytes_with_nul()))
    }

    fn as_ptr(&self) -> *const c_char {
        self.0.as_ptr().cast::<c_char>()
    }
}

impl Drop for SecretCString {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

/// Marshal HTTP headers without moving any `CString` after taking `.as_ptr()` (`A15 P0-1`).
/// Fixes Stacked Borrows / LLVM `noalias` UB in `LiveHost::http_download_ex`.
fn with_marshaled_headers<R>(
    headers: &[HttpHeader],
    f: impl FnOnce(*const BpHttpHeaderFfi, u32) -> R,
) -> Result<R, BpErr> {
    let mut c_headers: Vec<(CString, SecretCString)> = Vec::with_capacity(headers.len());
    for header in headers {
        let name = CString::new(header.name.as_str()).map_err(|_| BP_ERR_INVALID_ARG)?;
        let value = SecretCString::new(header.value.as_str())?;
        c_headers.push((name, value));
    }
    // `c_headers` is completely populated and never moved or mutated after this point.
    let raw_headers: Vec<BpHttpHeaderFfi> = c_headers
        .iter()
        .map(|(name, value)| BpHttpHeaderFfi {
            name: name.as_ptr(),
            value: value.as_ptr(),
        })
        .collect();
    let ptr = if raw_headers.is_empty() {
        std::ptr::null()
    } else {
        raw_headers.as_ptr()
    };
    let out = f(ptr, raw_headers.len() as u32);
    drop(raw_headers);
    drop(c_headers);
    Ok(out)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct HostAllocGuard(*mut u8);

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Drop for HostAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { bp_host_free(self.0.cast::<c_void>()) };
            self.0 = std::ptr::null_mut();
        }
    }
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
    fn bp_host_http_download_ex(
        url: *const c_char,
        dest_path: *const c_char,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: *const c_char,
        headers: *const BpHttpHeaderFfi,
        header_count: u32,
        out_result: *mut BpHttpResultFfi,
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
    fn bp_host_daemon_set_transition(kind: u32, duration_ms: u32, pause_flywheel_ms: u32) -> BpErr;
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
#[derive(Clone)]
pub struct RunWebOpts<'a> {
    pub url_or_path: &'a str,
    pub props_json: &'a str,
    pub monitor_idx: i32,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub duration_sec: i32,
}

impl std::fmt::Debug for RunWebOpts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunWebOpts")
            .field("url_or_path", &"<redacted>")
            .field("props_json_len", &self.props_json.len())
            .field("monitor_idx", &self.monitor_idx)
            .field("pause_fs", &self.pause_fs)
            .field("pause_bat", &self.pause_bat)
            .field("duration_sec", &self.duration_sec)
            .finish()
    }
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
    /// Additive ABI v3.1 download. Received HTTP errors return Ok with metadata.
    fn http_download_ex(
        &self,
        url: &str,
        dest_path: &str,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: Option<&[u8; 32]>,
        headers: &[HttpHeader],
    ) -> Result<HttpDownloadResult, BpErr> {
        let _ = (
            url,
            dest_path,
            max_bytes,
            timeout_ms,
            expected_sha256,
            headers,
        );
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
    fn daemon_set_transition(&self, kind: u32, duration_ms: u32, pause_flywheel_ms: u32) -> BpErr {
        let _ = (kind, duration_ms, pause_flywheel_ms);
        BP_ERR_UNSUPPORTED
    }
}

/// Live OS implementation backed by `host/native/{macos,windows}/*`.
const MAX_HOST_MONITORS: i32 = 64;

fn clamp_host_monitor_count(raw_count: i32) -> i32 {
    if raw_count <= 0 {
        0
    } else if raw_count > MAX_HOST_MONITORS {
        eprintln!(
            "rastra: native host reported {raw_count} monitors; clamping to {MAX_HOST_MONITORS}"
        );
        MAX_HOST_MONITORS
    } else {
        raw_count
    }
}

fn decode_ipc_response_slice(resp_buf: &[u8], resp_len: usize) -> Result<String, BpErr> {
    if resp_len > resp_buf.len() {
        return Err(BP_ERR_INTERNAL);
    }
    Ok(String::from_utf8_lossy(&resp_buf[..resp_len]).into_owned())
}

fn decode_nul_terminated_path(buf: &[u8]) -> Result<String, BpErr> {
    let Some(end) = buf.iter().position(|&b| b == 0) else {
        return Err(BP_ERR_INTERNAL);
    };
    Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
}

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
        let count = clamp_host_monitor_count(unsafe { bp_host_monitor_count() });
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
            let rc = unsafe { bp_host_monitor_info(idx, &mut raw) };
            if rc == BP_OK {
                out.push(MonitorInfo {
                    index: raw.index,
                    x: raw.x,
                    y: raw.y,
                    width: raw.width,
                    height: raw.height,
                    scale_factor: raw.scale_milli as f32 / 1000.0,
                    is_primary: raw.is_primary != 0,
                    name: decode_fixed_cstr(&raw.name, "Display"),
                    display_id: decode_fixed_cstr(&raw.display_id, &format!("monitor-{}", raw.index)),
                });
            } else {
                eprintln!(
                    "rastra: bp_host_monitor_info(idx={idx}) failed with code {rc}"
                );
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
        let cap = validate_path_buf_cap(4096).unwrap_or(4096);
        let mut buf = vec![0u8; cap];
        let n = unsafe { bp_host_current_exe_path(buf.as_mut_ptr(), buf.len()) };
        if n > 0 && (n as usize) < buf.len() {
            return String::from_utf8_lossy(&buf[..n as usize]).into_owned();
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
        let shader_ptr = if shader_src.is_empty() {
            std::ptr::null()
        } else {
            shader_src.as_ptr().cast::<c_char>()
        };
        let params_ptr = if params.is_empty() {
            std::ptr::null()
        } else {
            params.as_ptr()
        };
        unsafe {
            bp_host_render_shader_png(
                shader_ptr,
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
        let rgba_ptr = if rgba.is_empty() {
            std::ptr::null()
        } else {
            rgba.as_ptr()
        };
        unsafe { bp_host_save_rgba_png(rgba_ptr, rgba.len(), width, height, c_out.as_ptr()) }
    }

    fn render_image_fx_png(&self, opts: &RenderImageFxOpts<'_>) -> BpErr {
        let Ok(c_out) = CString::new(opts.out_png_path) else {
            return BP_ERR_INVALID_ARG;
        };
        let rgba_ptr = if opts.rgba.is_empty() {
            std::ptr::null()
        } else {
            opts.rgba.as_ptr()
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
                rgba_ptr,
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
        let req_ptr = if request.is_empty() {
            std::ptr::null()
        } else {
            request.as_ptr()
        };
        let rc = unsafe {
            bp_host_ipc_request(
                c_sock.as_ptr(),
                req_ptr,
                request.len(),
                resp_buf.as_mut_ptr(),
                resp_buf.len(),
                &mut resp_len,
            )
        };
        if rc != BP_OK {
            return Err(rc);
        }
        decode_ipc_response_slice(&resp_buf, resp_len)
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
        let shader_ptr = if opts.shader_src.is_empty() {
            std::ptr::null()
        } else {
            opts.shader_src.as_ptr().cast::<c_char>()
        };
        let params_ptr = if opts.params.is_empty() {
            std::ptr::null()
        } else {
            opts.params.as_ptr()
        };
        unsafe {
            bp_host_run_shader_msl(
                shader_ptr,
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
        let rgba_ptr = if rgba.is_empty() {
            std::ptr::null()
        } else {
            rgba.as_ptr()
        };
        unsafe {
            bp_host_run_rgba_image(
                rgba_ptr,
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
        if shader_src.is_empty() || out_rgba.is_empty() {
            return Err(BP_ERR_INVALID_ARG);
        }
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
            if written > out_rgba.len() {
                return Err(BP_ERR_INTERNAL);
            }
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
        let _guard = HostAllocGuard(ptr);
        if rc != BP_OK || ptr.is_null() {
            return Err(if rc != BP_OK { rc } else { BP_ERR_IO });
        }
        if w <= 0 || h <= 0 {
            return Err(BP_ERR_INTERNAL);
        }
        let expected = (w as usize)
            .checked_mul(h as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or(BP_ERR_TOO_LARGE)?;
        if len != expected || len > BP_HOST_MAX_ALLOC_BYTES {
            return Err(BP_ERR_INTERNAL);
        }
        let pixels = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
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

    fn http_download_ex(
        &self,
        url: &str,
        dest_path: &str,
        max_bytes: u64,
        timeout_ms: u32,
        expected_sha256: Option<&[u8; 32]>,
        headers: &[HttpHeader],
    ) -> Result<HttpDownloadResult, BpErr> {
        validate_http_headers(url, headers)?;
        let c_url = CString::new(url).map_err(|_| BP_ERR_INVALID_ARG)?;
        let c_dest = CString::new(dest_path).map_err(|_| BP_ERR_INVALID_ARG)?;
        let hex = expected_sha256.map(|digest| {
            let mut out = [0u8; 65];
            const DIGITS: &[u8; 16] = b"0123456789abcdef";
            for (i, byte) in digest.iter().enumerate() {
                out[i * 2] = DIGITS[(byte >> 4) as usize];
                out[i * 2 + 1] = DIGITS[(byte & 15) as usize];
            }
            out
        });
        let mut raw = BpHttpResultFfi {
            err_code: BP_ERR_INVALID_ARG,
            http_status: 0,
            retry_after_sec: 0,
            bytes_written: 0,
            sha256_hex: [0; 65],
        };
        let rc = with_marshaled_headers(headers, |raw_ptr, raw_len| unsafe {
            bp_host_http_download_ex(
                c_url.as_ptr(),
                c_dest.as_ptr(),
                max_bytes,
                timeout_ms,
                hex.as_ref().map_or(std::ptr::null(), |h| h.as_ptr().cast()),
                raw_ptr,
                raw_len,
                &mut raw,
            )
        })?;
        let result = classify_http_result(raw, rc)?;
        if rc == BP_OK && result.err_code != BP_OK {
            return Err(BP_ERR_INTERNAL);
        }
        Ok(result)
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
        decode_nul_terminated_path(&buf)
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

    fn daemon_set_transition(&self, kind: u32, duration_ms: u32, pause_flywheel_ms: u32) -> BpErr {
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
            exe_path: "/mock/rastra".to_string(),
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
        assert_eq!(decode_fixed_cstr(&empty, "Display"), "Display");
        let mut buf = [0u8; 128];
        buf[..6].copy_from_slice(b"Retina");
        assert_eq!(decode_fixed_cstr(&buf, "Display"), "Retina");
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
        assert_eq!(
            bp_err_code_str(BP_ERR_COMPILE_FAILED),
            "BP_ERR_COMPILE_FAILED"
        );
        assert_eq!(
            bp_err_code_str(BP_ERR_IPC_DISCONNECT),
            "BP_ERR_IPC_DISCONNECT"
        );
        assert_eq!(bp_err_code_str(BP_ERR_CANCELLED), "BP_ERR_CANCELLED");
        assert_eq!(bp_err_code_str(BP_ERR_TOO_LARGE), "BP_ERR_TOO_LARGE");
        assert_eq!(bp_err_code_str(BP_ERR_TIMEOUT), "BP_ERR_TIMEOUT");
        assert_eq!(bp_err_code_str(BP_ERR_INTEGRITY), "BP_ERR_INTEGRITY");
        assert_eq!(bp_err_code_str(BP_ERR_INTERNAL), "BP_ERR_INTERNAL");
        assert_eq!(bp_err_code_str(-99), "BP_ERR_UNKNOWN");
    }

    #[test]
    fn marshaled_headers_keep_stable_pointers_and_zeroize_secrets() {
        let headers = [
            HttpHeader { name: "Accept".into(), value: "application/json".into() },
            HttpHeader { name: "X-API-Key".into(), value: "top-secret-token".into() },
        ];
        with_marshaled_headers(&headers, |ptr, len| {
            assert_eq!(len, 2);
            assert!(!ptr.is_null());
            let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            let n0 = unsafe { std::ffi::CStr::from_ptr(slice[0].name) }.to_str().unwrap();
            let v1 = unsafe { std::ffi::CStr::from_ptr(slice[1].value) }.to_str().unwrap();
            assert_eq!(n0, "Accept");
            assert_eq!(v1, "top-secret-token");
        })
        .expect("marshal succeeds");

        assert!(with_marshaled_headers(&[], |ptr, len| {
            assert!(ptr.is_null() && len == 0);
        })
        .is_ok());
        assert_eq!(
            with_marshaled_headers(
                &[HttpHeader { name: "Ac\0cept".into(), value: "v".into() }],
                |_, _| {}
            ),
            Err(BP_ERR_INVALID_ARG)
        );
    }

    #[test]
    fn path_buf_cap_and_display_id_fallback_guards() {
        assert_eq!(validate_path_buf_cap(0), Err(BP_ERR_INVALID_ARG));
        assert_eq!(validate_path_buf_cap(1), Err(BP_ERR_INVALID_ARG));
        assert_eq!(validate_path_buf_cap((i32::MAX as usize) + 1), Err(BP_ERR_INVALID_ARG));
        assert_eq!(validate_path_buf_cap(2), Ok(2));
        assert_eq!(validate_path_buf_cap(4096), Ok(4096));

        let empty = [0u8; 128];
        assert_eq!(decode_fixed_cstr(&empty, "monitor-2"), "monitor-2");
        assert_eq!(decode_fixed_cstr(&empty, "Display"), "Display");

        let opts = RunWebOpts {
            url_or_path: "https://example.com/?token=SUPERSECRET",
            props_json: "{\"apiKey\":\"SUPERSECRET\"}",
            monitor_idx: 0,
            pause_fs: true,
            pause_bat: true,
            duration_sec: 1,
        };
        let dbg = format!("{opts:?}");
        assert!(!dbg.contains("SUPERSECRET"));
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

    #[test]
    fn http_headers_enforce_allowlist_duplicates_and_controls() {
        let url = "https://wallhaven.cc/api/v1/search";
        for name in [
            "Accept",
            "User-Agent",
            "AIC-User-Agent",
            "X-API-Key",
            "accept",
        ] {
            assert!(
                validate_http_headers(
                    url,
                    &[HttpHeader {
                        name: name.into(),
                        value: "ok".into()
                    }]
                )
                .is_ok()
            );
        }
        assert_eq!(
            validate_http_headers(
                url,
                &[HttpHeader {
                    name: "Authorization".into(),
                    value: "secret".into()
                }]
            ),
            Err(BP_ERR_INVALID_ARG)
        );
        for bad in ["Accept\r\nX-Evil", "Accept\n", "Bad:Name", ""] {
            assert_eq!(
                validate_http_headers(
                    url,
                    &[HttpHeader {
                        name: bad.into(),
                        value: "ok".into()
                    }]
                ),
                Err(BP_ERR_INVALID_ARG)
            );
        }
        for bad in ["ok\r\nX-Evil: yes", "ok\n", "ok\0", "ok\u{7f}", "ключ"] {
            assert_eq!(
                validate_http_headers(
                    url,
                    &[HttpHeader {
                        name: "Accept".into(),
                        value: bad.into()
                    }]
                ),
                Err(BP_ERR_INVALID_ARG)
            );
        }
        let duplicate = [
            HttpHeader {
                name: "Accept".into(),
                value: "a".into(),
            },
            HttpHeader {
                name: "accept".into(),
                value: "b".into(),
            },
        ];
        assert_eq!(
            validate_http_headers(url, &duplicate),
            Err(BP_ERR_INVALID_ARG)
        );
    }

    #[test]
    fn api_key_is_pinned_to_exact_wallhaven_https_host() {
        let header = [HttpHeader {
            name: "X-API-Key".into(),
            value: "secret".into(),
        }];
        for allowed in [
            "https://wallhaven.cc/api",
            "HTTPS://WALLHAVEN.CC./api",
            "https://wallhaven.cc:443/api",
        ] {
            assert!(validate_http_headers(allowed, &header).is_ok(), "{allowed}");
        }
        for denied in [
            "https://cdn.wallhaven.cc/a",
            "https://wallhaven.cc.evil.test/a",
            "https://evil.test/wallhaven.cc",
            "http://wallhaven.cc/api",
            "https://127.0.0.1/",
            "https://wallhaven.cc@evil.test/",
            "https://[::1]/",
        ] {
            assert_eq!(
                validate_http_headers(denied, &header),
                Err(BP_ERR_INVALID_ARG),
                "{denied}"
            );
        }
    }

    #[test]
    fn http_result_retains_auth_rate_limit_and_server_errors() {
        for (status, retry, expected) in [
            (401, 0, BP_ERR_PERMISSION),
            (429, 120, BP_ERR_IO),
            (503, 3600, BP_ERR_IO),
        ] {
            let raw = BpHttpResultFfi {
                err_code: expected,
                http_status: status,
                retry_after_sec: retry,
                bytes_written: 0,
                sha256_hex: [0; 65],
            };
            let result = classify_http_result(raw, expected).unwrap();
            assert_eq!(result.http_status, status);
            assert_eq!(result.retry_after_sec, retry);
            assert_eq!(result.err_code, expected);
        }
        let transport = BpHttpResultFfi {
            err_code: BP_ERR_TIMEOUT,
            http_status: 0,
            retry_after_sec: 0,
            bytes_written: 0,
            sha256_hex: [0; 65],
        };
        assert_eq!(
            classify_http_result(transport, BP_ERR_TIMEOUT),
            Err(BP_ERR_TIMEOUT)
        );
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn native_http_ex_rejects_loopback_and_invalid_headers_before_network() {
        let dest = std::env::temp_dir().join(format!("rastra-http-{}.tmp", std::process::id()));
        let host = LiveHost;
        let header = [HttpHeader {
            name: "Accept".into(),
            value: "application/json".into(),
        }];
        assert_eq!(
            host.http_download_ex(
                "https://127.0.0.1:1/",
                dest.to_str().unwrap(),
                1024,
                50,
                None,
                &header
            ),
            Err(BP_ERR_INVALID_ARG)
        );
        assert_eq!(
            host.http_download_ex(
                "https://[::1]:1/",
                dest.to_str().unwrap(),
                1024,
                50,
                None,
                &[]
            ),
            Err(BP_ERR_INVALID_ARG)
        );
        let bad = [HttpHeader {
            name: "Authorization".into(),
            value: "secret".into(),
        }];
        assert_eq!(
            host.http_download_ex(
                "https://wallhaven.cc/",
                dest.to_str().unwrap(),
                1024,
                50,
                None,
                &bad
            ),
            Err(BP_ERR_INVALID_ARG)
        );
        assert!(!dest.exists());
    }

    #[test]
    fn ffi_boundary_helpers_reject_oversized_ipc_non_nul_path_and_huge_monitor_count() {
        assert_eq!(clamp_host_monitor_count(-3), 0);
        assert_eq!(clamp_host_monitor_count(0), 0);
        assert_eq!(clamp_host_monitor_count(4), 4);
        assert_eq!(clamp_host_monitor_count(100_000), MAX_HOST_MONITORS);

        assert_eq!(decode_ipc_response_slice(b"{\"ok\":true}", 11), Ok("{\"ok\":true}".into()));
        assert_eq!(decode_ipc_response_slice(b"abc", 4), Err(BP_ERR_INTERNAL));

        assert_eq!(
            decode_nul_terminated_path(b"/tmp/wall.png\0garbage"),
            Ok("/tmp/wall.png".into())
        );
        assert_eq!(
            decode_nul_terminated_path(b"/tmp/unterminated"),
            Err(BP_ERR_INTERNAL)
        );
    }
}
