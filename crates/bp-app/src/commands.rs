//! CLI command handlers, daemon autostart restoration, `next` cycling, and IPC helpers.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bp_catalog::cache::{format_status, unix_now};
use bp_catalog::connectors::wallhaven::{
    Category as WhCategory, Client as WhClient, Purity as WhPurity, Search as WhSearch,
    Sorting as WhSorting,
};
use bp_catalog::index::index_v2::{CatalogTier, V2Manifest};
use bp_catalog::search::{
    Aspect as SearchAspect, Kind as SearchKind, Query as SearchQuery,
    Resolution as SearchResolution, SearchItem, SearchOutcome,
};
use bp_catalog::{CacheConfig, DiskCache, Index, builtin_index, policy_summary};
use bp_core::autostart::{
    WINDOWS_RUN_REG_KEY, WINDOWS_RUN_VALUE_NAME, autostart_validate_exe_path,
    macos_autostart_disable_at, macos_autostart_enable_at, macos_autostart_status_at,
    macos_launch_agent_path, macos_validate_home_dir, win_parse_run_query_output, win_reg_add_args,
    win_reg_delete_args, win_reg_query_args, win_reg_query_run_key_args, win_resolve_reg_exe,
};
use bp_core::binary::{
    MAX_IMAGE_FILE_BYTES, MAX_JSON_FILE_BYTES, MAX_PKG_FILE_BYTES, MAX_TEX_FILE_BYTES, ascii_lower,
    join_path_style, read_file_capped, read_to_string_capped,
};
use bp_core::builtin_shader_items;
use bp_core::catalog_builtin::{CatalogEntry, builtin_open_catalog, format_catalog_table};
use bp_core::config::{
    PersistedFxConfig, ScaleMode, WallpaperConfig, config_path_for, load_config,
    load_config_checked, migrate_config_display, save_config_checked, scale_mode_from_str,
};
use bp_core::depth_engine::{
    DEPTH_MODEL_MAX_BYTES, DepthModelManifest, DepthModelStatus, cleanup_stale_downloading_marker,
    clear_downloading_marker, commit_verified_model, model_dir, model_status, remove_model,
    set_downloading_marker, status_to_json,
};
use bp_core::effects::{
    FxConfig, FxConfigV2, fx_config_to_json, fx_is_active, fx_v2_is_active, pack_fx_params,
    pack_fx_params_compat_v2, pack_fx_params_v2,
};
use bp_core::ipc::{
    IpcError, IpcRequest, IpcResponse, decode_ipc_response, encode_ipc_request, ipc_failure,
    ipc_frame,
};
use bp_core::pkg::{
    extract_pkg, parse_pkg_index, pkg_index_find, sanitize_entry_path, write_contained_file,
};
use bp_core::project::{
    WallpaperType, discover_workshop_roots, parse_project_json, parse_scene_json, parse_scene_pkg,
    scan_directory,
};
use bp_core::scene::{
    composite_scene_rgba_at, export_scene_bundle, load_scene_from_path, parse_scene_bundle_json,
};
use bp_core::shader::{
    compile_custom_shader_for_os, compile_library_shader_for_os, library_ids, render_shader_cpu,
    shader_source_for_os,
};
use bp_core::tex::{DecodedTex, decode_tex_primary, parse_tex};
use bp_core::web::validate_web_target;
use bp_host::{
    BP_CAP_DISPLAY_LINK, BP_CAP_FILE_DIALOG, BP_CAP_GPU_COMPOSITOR, BP_CAP_HAPTIC,
    BP_CAP_HTTP_STREAM, BP_CAP_IPC_NATIVE, BP_CAP_LIVE_SHADERS, BP_CAP_OFFSCREEN_GPU,
    BP_CAP_PREVIEW_RGBA, BP_CAP_SCALED_DECODE, BP_CAP_TRANSITION, BP_CAP_TRAY, BP_CAP_VIDEO_LOOP,
    BP_CAP_WEBVIEW, BP_ERR_NOT_FOUND, BP_ERR_PERMISSION, BP_ERR_UNSUPPORTED, BP_HOST_ABI_VERSION,
    BP_OK, MonitorInfo, RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts, WallpaperHost,
    bp_err_code_str, current_os_tag, format_monitor, has_cap,
};

use crate::catalog_runtime::{
    HostHttpFetcher, load_catalog, resolve_wallhaven_api_key, v2_entry_color_u32,
};
use crate::cli::{
    AutostartAction, CacheAction, CacheArgs, CatalogArgs, CatalogSearchArgs, CliCmd, DaemonArgs,
    DepthModelAction, DepthModelArgs, FxIpcArgs, NextArgs, PlayArgs, SmokeRenderArgs, StopArgs,
    clamp_fps, clamp_render_scale, clamp_shader_speed, parse_cli,
};

// Command handlers return an exit code, including on broken stdout/stderr.
macro_rules! emit {
    ($($arg:tt)*) => {
        if let Err(e) = writeln!($($arg)*) {
            eprintln!("rastra: output failed: {e}");
            return 1;
        }
    };
}

macro_rules! cli_try {
    ($err:expr, $result:expr) => {
        match $result {
            Ok(value) => value,
            Err(e) => {
                emit!($err, "rastra: {e}");
                return 1;
            }
        }
    };
}

/// Environment configuration injected into command handlers for deterministic testing.
#[derive(Clone, Debug)]
pub struct AppEnv {
    pub os_tag: u8,
    pub home: String,
    pub appdata: String,
    pub local_appdata: String,
    pub system_root: String,
}

impl AppEnv {
    pub fn from_system() -> Self {
        #[cfg(target_os = "windows")]
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_default();
        #[cfg(not(target_os = "windows"))]
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_default();
        let appdata = std::env::var("APPDATA").unwrap_or_default();
        let local_appdata = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let system_root = std::env::var("SystemRoot").unwrap_or_default();
        Self {
            os_tag: current_os_tag(),
            home,
            appdata,
            local_appdata,
            system_root,
        }
    }

    pub fn config_path(&self) -> String {
        config_path_for(self.os_tag, &self.home, &self.appdata)
    }

    pub fn os_shader_tag(&self) -> &'static str {
        if self.os_tag == 2 { "windows" } else { "macos" }
    }

    pub fn is_windows(&self) -> bool {
        self.os_tag == 2
    }

    pub fn scene_cache_base(&self) -> String {
        if self.os_tag == 1 {
            join_path_style(&self.home, "Library/Caches/Rastra/scenes")
        } else if self.os_tag == 2 {
            if !self.local_appdata.is_empty() {
                join_path_style(&self.local_appdata, "Rastra/scenes")
            } else {
                join_path_style(&self.home, "AppData/Local/Rastra/scenes")
            }
        } else {
            join_path_style(&self.home, ".cache/rastra/scenes")
        }
    }

    pub fn catalog_cache_dir(&self) -> String {
        if self.os_tag == 1 {
            join_path_style(&self.home, "Library/Caches/Rastra/catalog")
        } else if self.os_tag == 2 {
            if !self.local_appdata.is_empty() {
                join_path_style(&self.local_appdata, "Rastra/catalog")
            } else {
                join_path_style(&self.home, "AppData/Local/Rastra/catalog")
            }
        } else {
            join_path_style(&self.home, ".cache/rastra/catalog")
        }
    }

    pub fn imported_shaders_dir(&self) -> String {
        if self.os_tag == 1 {
            join_path_style(&self.home, "Library/Application Support/Rastra/shaders")
        } else if self.os_tag == 2 {
            if !self.appdata.is_empty() {
                join_path_style(&self.appdata, "Rastra/shaders")
            } else {
                join_path_style(&self.home, "AppData/Roaming/Rastra/shaders")
            }
        } else {
            join_path_style(&self.home, ".config/rastra/shaders")
        }
    }
}

/// Parsed daemon lock metadata (`{"v":1,"pid":...,"start_us":...,"exe":"..."}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonLockMeta {
    pub v: u64,
    pub pid: i64,
    pub start_us: i64,
    pub exe: String,
}

pub fn daemon_lock_path_for(os_tag: u8, home: &str, appdata: &str) -> String {
    if os_tag == 1 {
        return join_path_style(home, "Library/Application Support/Rastra/daemon.lock");
    }
    if os_tag == 2 && !appdata.is_empty() {
        return join_path_style(appdata, "Rastra/daemon.lock");
    }
    if os_tag == 2 {
        return join_path_style(home, "AppData/Roaming/Rastra/daemon.lock");
    }
    join_path_style(home, ".config/rastra/daemon.lock")
}

pub fn parse_daemon_lock_meta(text: &str) -> Option<DaemonLockMeta> {
    let root: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let obj = root.as_object()?;
    let v = obj.get("v")?.as_u64()?;
    let pid = obj.get("pid")?.as_i64()?;
    let start_us = obj.get("start_us")?.as_i64()?;
    let exe = obj.get("exe")?.as_str()?.to_string();
    if v != 1 || pid <= 0 || start_us <= 0 || exe.is_empty() {
        return None;
    }
    Some(DaemonLockMeta {
        v,
        pid,
        start_us,
        exe,
    })
}

pub fn force_stop_from_lock(lock_path: &str, host: &dyn WallpaperHost) -> (u8, String) {
    if !Path::new(lock_path).exists() {
        return (0, format!("No daemon lock file found at {lock_path}."));
    }
    let text = match read_to_string_capped(lock_path, MAX_JSON_FILE_BYTES) {
        Ok(t) => t,
        Err(e) => {
            return (
                1,
                format!("failed to read daemon lock file {lock_path}: {e}"),
            );
        }
    };
    if text.trim().is_empty() {
        return (
            0,
            format!("Daemon lock file at {lock_path} is empty (no running daemon)."),
        );
    }
    let Some(meta) = parse_daemon_lock_meta(&text) else {
        return (1, format!("invalid daemon lock metadata in {lock_path}"));
    };
    let rc = host.force_stop(meta.pid, &meta.exe, meta.start_us);
    match rc {
        BP_OK => (0, format!("Force-stopped Rastra daemon PID {}", meta.pid)),
        BP_ERR_NOT_FOUND => (0, format!("Daemon PID {} is not running.", meta.pid)),
        BP_ERR_PERMISSION => (
            1,
            format!(
                "refused force-stop: PID {} did not match exe/start time or permission denied",
                meta.pid
            ),
        ),
        BP_ERR_UNSUPPORTED => (
            1,
            "force-stop is not supported on this host (BP_ERR_UNSUPPORTED)".to_string(),
        ),
        _ => (
            1,
            format!("force-stop failed for PID {} (code {rc})", meta.pid),
        ),
    }
}

pub fn resolve_display_id(display_id: &str, monitor_idx: i32, monitors: &[MonitorInfo]) -> String {
    if !display_id.is_empty() && display_id != "all" {
        return display_id.to_string();
    }
    if monitor_idx >= 0 {
        for m in monitors {
            if m.index == monitor_idx && !m.display_id.is_empty() {
                return m.display_id.clone();
            }
        }
    }
    "all".to_string()
}

pub fn resolve_monitor_idx(display_id: &str, monitor_idx: i32, monitors: &[MonitorInfo]) -> i32 {
    if !display_id.is_empty() && display_id != "all" {
        for m in monitors {
            if m.display_id == display_id {
                return m.index;
            }
        }
    }
    monitor_idx
}

pub fn match_builtin_shader_id(target: &str) -> Option<&'static str> {
    let candidate = target.strip_prefix("shader:").unwrap_or(target).trim();
    let lower = ascii_lower(candidate);
    library_ids().iter().copied().find(|&id| id == lower)
}

fn is_scene_target(target: &str) -> bool {
    let low = ascii_lower(target);
    low.ends_with(".pkg")
        || low == "scene.json"
        || low.ends_with("/scene.json")
        || low.ends_with("\\scene.json")
        || low.ends_with(".bp-scene.json")
}

fn scene_cache_key(target: &str) -> String {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for &b in target.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(1_099_511_628_211);
    }
    format!("{h:016x}")
}

fn is_abs_target_path(p: &str) -> bool {
    if p.starts_with('/') || p.starts_with("\\\\") {
        return true;
    }
    let bytes = p.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

/// Convert a relative filesystem path to an absolute path so daemon autostart restore
/// and `next` remain valid regardless of the daemon's working directory.
pub fn absolutize_fs_path(raw: &str) -> String {
    let trimmed = raw;
    if trimmed.is_empty() {
        return String::new();
    }
    let low = ascii_lower(trimmed);
    if low.starts_with("shader:")
        || low.starts_with("https://")
        || low.starts_with("http://")
        || is_abs_target_path(trimmed)
    {
        return trimmed.to_string();
    }
    let p = Path::new(trimmed);
    if p.exists()
        && let Ok(canon) = fs::canonicalize(p)
    {
        let s = canon.to_string_lossy();
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return stripped.to_string();
        }
        return s.into_owned();
    }
    if let Ok(cwd) = std::env::current_dir() {
        return cwd.join(p).to_string_lossy().into_owned();
    }
    trimmed.to_string()
}

fn resolve_project_entry(target: &str) -> Result<String, IpcError> {
    let bad = |msg: String| IpcError {
        code: "BP_ERR_INVALID_ARG".into(),
        msg,
    };
    if !Path::new(target).is_dir() {
        return Ok(target.to_owned());
    }
    let contained = |name: &str| {
        bp_core::project::resolve_project_subpath(target, name)
            .ok_or_else(|| bad("unsafe project path".into()))
    };
    let pj = contained("project.json")?;
    if !Path::new(&pj)
        .try_exists()
        .map_err(|e| bad(e.to_string()))?
    {
        return Ok(target.to_owned());
    }
    let txt = read_to_string_capped(&pj, MAX_JSON_FILE_BYTES).map_err(bad)?;
    let meta = parse_project_json(&txt).map_err(|e| bad(e.to_string()))?;
    if !meta.file.is_empty() {
        let path = contained(&meta.file)?;
        if Path::new(&path).is_file() {
            return Ok(path);
        }
    }
    if meta.wallpaper_type == WallpaperType::Scene {
        let path = contained("scene.pkg")?;
        if Path::new(&path).is_file() {
            return Ok(path);
        }
    }
    Err(bad("missing project entry file".into()))
}

fn prepare_scene_target(target: &str, env: &AppEnv) -> Result<String, IpcError> {
    let low = ascii_lower(target);
    if low.ends_with(".bp-scene.json") && is_abs_target_path(target) {
        let text = read_to_string_capped(target, MAX_JSON_FILE_BYTES).map_err(|e| IpcError {
            code: "BP_ERR_IO".to_string(),
            msg: format!("failed to read scene bundle: {e}"),
        })?;
        parse_scene_bundle_json(&text).map_err(|e| IpcError {
            code: "BP_ERR_INVALID_ARG".to_string(),
            msg: format!("invalid scene bundle: {e}"),
        })?;
        return Ok(target.to_string());
    }
    let doc = load_scene_from_path(target).map_err(|e| IpcError {
        code: "BP_ERR_INVALID_ARG".to_string(),
        msg: format!("failed to load scene: {e}"),
    })?;
    let dir = join_path_style(&env.scene_cache_base(), &scene_cache_key(target));
    export_scene_bundle(&doc, &dir).map_err(|e| IpcError {
        code: "BP_ERR_IO".to_string(),
        msg: format!("failed to export scene bundle: {e}"),
    })
}

fn attach_fx_v2_to_request(
    req: &mut IpcRequest,
    fx_v2: &FxConfigV2,
    is_windows: bool,
) -> Result<(), IpcError> {
    if !fx_v2_is_active(fx_v2) && !fx_v2.base.split_enabled {
        return Ok(());
    }
    let with_depth = fx_v2.depth_mode >= 0.5;
    let eff_mode = fx_v2.effective_mode();
    if is_windows {
        req.fx_hlsl = bp_core::effects::generate_fx_shader_for_mode(eff_mode, true, with_depth);
    } else {
        req.fx_msl = bp_core::effects::generate_fx_shader_for_mode(eff_mode, false, with_depth);
    }
    req.packed_fx = pack_fx_params_v2(fx_v2);
    req.fx_json = fx_config_to_json(&fx_v2.base).map_err(|e| IpcError {
        code: "BP_ERR_INVALID_ARG".to_string(),
        msg: format!("failed to serialize fx config: {e}"),
    })?;
    Ok(())
}

fn decode_image_rgba8_bounded(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|img| img.to_rgba8())
        .map_err(|e| e.to_string())
}

/// Build an `apply` `IpcRequest`, pre-compiling WGSL -> MSL / HLSL + packed params + optional FX.
#[allow(dead_code, clippy::too_many_arguments)]
pub fn prepare_apply_request(
    id: u64,
    raw_target: &str,
    display_id: &str,
    scale_mode: ScaleMode,
    fps_limit: i32,
    render_scale: f32,
    shader_speed: f32,
    volume: i32,
    muted: bool,
    pause_fs: bool,
    pause_bat: bool,
    fx: Option<&FxConfig>,
    env: &AppEnv,
) -> Result<IpcRequest, IpcError> {
    let fx_v2 = fx.map(|c| {
        let mut v2 = FxConfigV2::from(c);
        v2.speed = clamp_shader_speed(shader_speed);
        v2
    });
    prepare_apply_request_v2(
        id,
        raw_target,
        display_id,
        scale_mode,
        fps_limit,
        render_scale,
        shader_speed,
        volume,
        muted,
        pause_fs,
        pause_bat,
        fx_v2.as_ref(),
        env,
    )
}

/// Build an `apply` `IpcRequest` with full 256-byte `FxConfigV2` parity between Studio preview and daemon.
#[allow(clippy::too_many_arguments)]
pub fn prepare_apply_request_v2(
    id: u64,
    raw_target: &str,
    display_id: &str,
    scale_mode: ScaleMode,
    fps_limit: i32,
    render_scale: f32,
    shader_speed: f32,
    volume: i32,
    muted: bool,
    pause_fs: bool,
    pause_bat: bool,
    fx_v2: Option<&FxConfigV2>,
    env: &AppEnv,
) -> Result<IpcRequest, IpcError> {
    let resolved = resolve_project_entry(raw_target)?;
    let target = if !resolved.starts_with("shader:")
        && !resolved.starts_with("http://")
        && !resolved.starts_with("https://")
        && Path::new(&resolved).exists()
    {
        absolutize_fs_path(&resolved)
    } else {
        resolved
    };
    let clamped_rs = clamp_render_scale(render_scale);
    let clamped_speed = clamp_shader_speed(shader_speed);
    let clamped_fps = clamp_fps(fps_limit);
    let disp = if display_id.is_empty() {
        "all".to_string()
    } else {
        display_id.to_string()
    };
    let mut req = IpcRequest {
        v: 1,
        id,
        cmd: "apply".to_string(),
        target: target.clone(),
        display: disp,
        scale: scale_mode.as_str().to_string(),
        fps: clamped_fps,
        render_scale: clamped_rs,
        muted,
        volume: volume.clamp(0, 100),
        pause_fs,
        pause_bat,
        ..IpcRequest::default()
    };

    if let Some(fx_cfg) = fx_v2 {
        attach_fx_v2_to_request(&mut req, fx_cfg, env.is_windows())?;
    }

    if is_scene_target(&target) {
        let scene_path = prepare_scene_target(&target, env)?;
        req.target = scene_path;
        req.mode = "scene".to_string();
        return Ok(req);
    }

    let low = ascii_lower(&target);
    if low.ends_with(".html")
        || low.ends_with(".htm")
        || low.starts_with("https://")
        || low.starts_with("http://")
    {
        validate_web_target(&target).map_err(|e| IpcError {
            code: "BP_ERR_INVALID_ARG".to_string(),
            msg: format!("invalid web target: {e}"),
        })?;
        return Ok(req);
    } else if !is_abs_target_path(&target)
        && target.contains(':')
        && !target.starts_with("shader:")
        && !Path::new(&target).exists()
    {
        return Err(IpcError {
            code: "BP_ERR_INVALID_ARG".to_string(),
            msg: format!("invalid web target: {target}"),
        });
    }

    if let Some(shader_id) = match_builtin_shader_id(&target) {
        let payload = compile_library_shader_for_os(shader_id, env.os_shader_tag(), clamped_speed)
            .map_err(|e| IpcError {
                code: "BP_ERR_COMPILE_FAILED".to_string(),
                msg: format!("shader compile failed: {e}"),
            })?;
        req.target = format!("shader:{shader_id}");
        if env.is_windows() {
            req.hlsl = payload.hlsl;
        } else {
            req.msl = payload.msl;
        }
        req.packed_params = payload.params_bytes;
        return Ok(req);
    }

    if low.ends_with(".wgsl") {
        let src = read_to_string_capped(&target, MAX_JSON_FILE_BYTES).map_err(|e| IpcError {
            code: "BP_ERR_IO".to_string(),
            msg: format!("failed to read wgsl {target}: {e}"),
        })?;
        let payload =
            compile_custom_shader_for_os(&target, &src, env.os_shader_tag(), clamped_speed)
                .map_err(|e| IpcError {
                    code: "BP_ERR_COMPILE_FAILED".to_string(),
                    msg: format!("wgsl compile failed: {e}"),
                })?;
        if env.is_windows() {
            req.hlsl = payload.hlsl;
        } else {
            req.msl = payload.msl;
        }
        req.packed_params = payload.params_bytes;
    }

    Ok(req)
}

/// Build an `apply` `IpcRequest` to restore the persisted `WallpaperConfig` + `FxConfigV2` on daemon boot.
pub fn build_restore_request_from_config(
    cfg: &WallpaperConfig,
    env: &AppEnv,
) -> Result<IpcRequest, IpcError> {
    if cfg.active_id.trim().is_empty() {
        return Err(IpcError {
            code: "BP_ERR_INVALID_ARG".to_string(),
            msg: "no active_id configured for daemon restore".to_string(),
        });
    }
    let mut fx_v2 = FxConfigV2::from(&cfg.fx);
    fx_v2.speed = clamp_shader_speed(cfg.shader_speed);
    prepare_apply_request_v2(
        1,
        &cfg.active_id,
        &cfg.display_id,
        cfg.scale_mode,
        cfg.fps_limit,
        cfg.render_scale,
        cfg.shader_speed,
        cfg.volume,
        cfg.muted,
        cfg.pause_on_fullscreen,
        cfg.pause_on_battery,
        Some(&fx_v2),
        env,
    )
}

fn decode_ipc_reply(req_id: u64, raw: Result<String, i32>) -> IpcResponse {
    let raw_str = match raw {
        Ok(s) if !s.trim().is_empty() => s,
        Ok(_) => {
            return ipc_failure(
                req_id,
                "BP_ERR_IPC_DISCONNECT",
                "daemon not reachable over IPC",
            );
        }
        Err(code) => {
            return ipc_failure(
                req_id,
                bp_err_code_str(code),
                "daemon not reachable over IPC",
            );
        }
    };
    match decode_ipc_response(raw_str.trim().as_bytes()) {
        Ok(resp) => resp,
        Err(e) => ipc_failure(req_id, &e.code, &e.msg),
    }
}

pub fn ipc_send_raw(socket_path: &str, req: &IpcRequest, host: &dyn WallpaperHost) -> IpcResponse {
    let json = match encode_ipc_request(req) {
        Ok(j) => j,
        Err(e) => return ipc_failure(req.id, &e.code, &e.msg),
    };
    let frame = ipc_frame(&json);
    decode_ipc_reply(req.id, host.ipc_request(socket_path, &frame))
}

pub fn ipc_send_with_autospawn(
    socket_path: &str,
    exe_path: &str,
    req: &IpcRequest,
    host: &dyn WallpaperHost,
) -> IpcResponse {
    let json = match encode_ipc_request(req) {
        Ok(j) => j,
        Err(e) => return ipc_failure(req.id, &e.code, &e.msg),
    };
    let frame = ipc_frame(&json);
    match host.ipc_request(socket_path, &frame) {
        Err(bp_host::BP_ERR_IPC_DISCONNECT) | Err(bp_host::BP_ERR_NOT_FOUND) => (),
        other => return decode_ipc_reply(req.id, other),
    }
    // A client supplying the new wallpaper must not race the startup restore.
    let mut args = vec!["daemon", "--foreground", "--no-restore"];
    if !socket_path.is_empty() {
        args.extend(["--socket", socket_path]);
    }
    if let Err(rc) = host.spawn_detached(exe_path, &args) {
        return ipc_failure(req.id, bp_err_code_str(rc), "failed to spawn daemon");
    }
    let status = IpcRequest {
        v: 1,
        id: 1,
        cmd: "status".into(),
        ..IpcRequest::default()
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    for _ in 0..40 {
        let probe = ipc_send_raw(socket_path, &status, host);
        if probe.ok {
            return decode_ipc_reply(req.id, host.ipc_request(socket_path, &frame));
        }
        if probe.error_code == "BP_ERR_PERMISSION" || probe.error_code == "BP_ERR_IPC_BUSY" {
            return ipc_failure(req.id, &probe.error_code, &probe.error_msg);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    ipc_failure(req.id, "BP_ERR_IPC_DISCONNECT", "daemon startup timed out")
}

/// Collect ordered candidate wallpaper IDs for `rastra next`.
pub fn collect_next_candidates(cfg: &WallpaperConfig, shader_only: bool) -> Vec<String> {
    let mut items: Vec<String> = library_ids()
        .iter()
        .map(|id| format!("shader:{id}"))
        .collect();
    if !shader_only {
        for video in &cfg.local_videos {
            if Path::new(&video.path).is_file() {
                items.push(video.path.clone());
            }
        }
        for dir in &cfg.custom_dirs {
            for item in scan_directory(dir) {
                if !item.entry_path.is_empty() && !items.contains(&item.entry_path) {
                    items.push(item.entry_path);
                }
            }
        }
    }
    items
}

/// Select the next wallpaper target after `current_active` in `candidates` (wrapping around).
pub fn pick_next_target(current_active: &str, candidates: &[String]) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    let cur_norm = ascii_lower(current_active.trim());
    let cur_idx = candidates.iter().position(|c| {
        let c_low = ascii_lower(c);
        c_low == cur_norm
            || c_low
                .strip_prefix("shader:")
                .is_some_and(|bare| bare == cur_norm)
    });
    let next_idx = match cur_idx {
        Some(idx) => (idx + 1) % candidates.len(),
        None => 0,
    };
    Some(candidates[next_idx].clone())
}

fn print_help(out: &mut dyn Write) -> u8 {
    emit!(
        out,
        "Rastra {} - Live Wallpaper Engine & GPU Effects Studio (Rust + Metal/D3D11)",
        bp_core::VERSION
    );
    emit!(out, "Usage:");
    emit!(
        out,
        "  rastra [gui] [--headless-render <out.png> --frames N --view studio|library|displays --theme <id> --filters-open --query <text> --socket <path>]"
    );
    emit!(
        out,
        "  rastra daemon [--foreground] [--socket <path>] [--duration SEC] [--no-restore]"
    );
    emit!(
        out,
        "  rastra next [--display ID|all] [--shader-only] [--socket <path>]"
    );
    emit!(out, "  rastra shaders");
    for usage in [
        crate::cli::SUBMIT_USAGE,
        crate::cli::IMPORT_USAGE,
        crate::cli::SHADER_USAGE,
        crate::cli::FX_QA_USAGE,
        "rastra gui --selftest-resize <OUT_DIR>",
    ] {
        emit!(out, "  {usage}");
    }
    emit!(out, "  rastra monitors");
    emit!(out, "  rastra doctor");
    emit!(out, "  rastra scan [dir]");
    emit!(
        out,
        "  rastra catalog [--json|--policy|--verify [index.json|manifest.json]]"
    );
    emit!(
        out,
        "  rastra catalog search <query> [--wallhaven] [--min-res 1080p|2k|4k] [--aspect 16:9|16:10|21:9] [--category all|general|anime|people] [--page N] [--limit N] [--json]"
    );
    emit!(
        out,
        "  rastra cache status|gc [--root <dir>] [--quota-mib N]"
    );
    emit!(out, "  {}", crate::cli::DEPTH_MODEL_USAGE);
    emit!(
        out,
        "  rastra import <dir|shader.fs|.glsl|.wgsl|.hex|.gpl> [--out <path>]"
    );
    emit!(out, "  rastra inspect <path>");
    emit!(out, "  rastra unpack <file.pkg> <out_dir> [--decode-tex]");
    emit!(
        out,
        "  rastra play <target> [--fx <mode>] [--fx-palette <pal>] [--fx-bloom X] [--fx-glitch X] [--speed X] [--monitor N|all] [--display ID|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--volume 0..100] [--muted|--unmuted] [--duration SEC] [--no-pause-fullscreen] [--no-pause-battery] [--daemon] [--socket <path>]"
    );
    emit!(
        out,
        "  rastra set|update-params|apply [target] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-bayer N] [--fx-palette P] [--fx-crt X] [--fx-chroma X] [--fx-grain X] [--fx-bloom X] [--fx-glitch X] [--fx-split X] [--speed X] [--socket <path>]"
    );
    emit!(out, "  rastra stop [--force] [--socket <path>]");
    emit!(out, "  rastra status [--socket <path>]");
    emit!(out, "  rastra metrics [--socket <path>]");
    emit!(out, "  rastra pause on|off [--socket <path>]");
    emit!(out, "  rastra autostart enable|disable|status");
    emit!(
        out,
        "  rastra smoke-render <shader-id|image|scene.json|.bp-scene.json|.pkg> <out.png> [--width W] [--height H] [--time T] [--fx <mode>] [--fx-palette P] [--fx-bloom X] [--fx-glitch X] [--cpu]"
    );
    emit!(out, "  rastra --version | help");
    0
}

fn cmd_doctor(host: &dyn WallpaperHost, out: &mut dyn Write) -> u8 {
    let caps = host.host_caps();
    emit!(
        out,
        "Rastra {} host capabilities (ABI v{BP_HOST_ABI_VERSION})",
        bp_core::VERSION
    );
    emit!(out, "abi_version={BP_HOST_ABI_VERSION}");
    emit!(out, "caps={caps}");
    emit!(
        out,
        "BP_CAP_LIVE_SHADERS={}",
        u8::from(has_cap(caps, BP_CAP_LIVE_SHADERS))
    );
    emit!(
        out,
        "BP_CAP_VIDEO_LOOP={}",
        u8::from(has_cap(caps, BP_CAP_VIDEO_LOOP))
    );
    emit!(
        out,
        "BP_CAP_WEBVIEW={}",
        u8::from(has_cap(caps, BP_CAP_WEBVIEW))
    );
    emit!(
        out,
        "BP_CAP_GPU_COMPOSITOR={}",
        u8::from(has_cap(caps, BP_CAP_GPU_COMPOSITOR))
    );
    emit!(
        out,
        "BP_CAP_DISPLAY_LINK={}",
        u8::from(has_cap(caps, BP_CAP_DISPLAY_LINK))
    );
    emit!(
        out,
        "BP_CAP_IPC_NATIVE={}",
        u8::from(has_cap(caps, BP_CAP_IPC_NATIVE))
    );
    emit!(
        out,
        "BP_CAP_OFFSCREEN_GPU={}",
        u8::from(has_cap(caps, BP_CAP_OFFSCREEN_GPU))
    );
    emit!(
        out,
        "BP_CAP_PREVIEW_RGBA={}",
        u8::from(has_cap(caps, BP_CAP_PREVIEW_RGBA))
    );
    emit!(
        out,
        "BP_CAP_SCALED_DECODE={}",
        u8::from(has_cap(caps, BP_CAP_SCALED_DECODE))
    );
    emit!(
        out,
        "BP_CAP_HTTP_STREAM={}",
        u8::from(has_cap(caps, BP_CAP_HTTP_STREAM))
    );
    emit!(
        out,
        "BP_CAP_FILE_DIALOG={}",
        u8::from(has_cap(caps, BP_CAP_FILE_DIALOG))
    );
    emit!(
        out,
        "BP_CAP_HAPTIC={}",
        u8::from(has_cap(caps, BP_CAP_HAPTIC))
    );
    emit!(out, "BP_CAP_TRAY={}", u8::from(has_cap(caps, BP_CAP_TRAY)));
    emit!(
        out,
        "BP_CAP_TRANSITION={}",
        u8::from(has_cap(caps, BP_CAP_TRANSITION))
    );
    0
}

fn cmd_shaders(out: &mut dyn Write) -> u8 {
    for item in builtin_shader_items() {
        emit!(
            out,
            "{}\t{}\t({} params)\t{}",
            item.entry_path,
            item.title,
            item.param_count,
            item.description
        );
    }
    0
}

fn cmd_monitors(host: &dyn WallpaperHost, out: &mut dyn Write) -> u8 {
    let mons = host.list_monitors();
    if mons.is_empty() {
        emit!(out, "No displays reported.");
        return 0;
    }
    for m in &mons {
        emit!(out, "{}\tid={}", format_monitor(m), m.display_id);
    }
    0
}

#[derive(serde::Serialize)]
struct SearchMatchRow {
    id: String,
    title: String,
    source: String,
    width: u32,
    height: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(serde::Serialize)]
struct SearchJsonReport {
    outcome: &'static str,
    tier: &'static str,
    catalog_count: usize,
    wallhaven: bool,
    suggest_wallhaven: bool,
    matches: Vec<SearchMatchRow>,
}

fn parse_min_res_flag(raw: &str) -> Result<SearchResolution, String> {
    match ascii_lower(raw.trim()).as_str() {
        "1080p" | "1080p+" | "fhd" => Ok(SearchResolution::FullHd),
        "2k" | "2k+" | "2к" | "2к+" | "qhd" | "1440p" => Ok(SearchResolution::TwoK),
        "4k" | "4k+" | "4к" | "4к+" | "uhd" | "2160p" => Ok(SearchResolution::FourK),
        other => Err(format!(
            "invalid --min-res '{other}' (expected 1080p|2k|4k)"
        )),
    }
}

fn parse_aspect_flag(raw: &str) -> Result<SearchAspect, String> {
    match ascii_lower(raw.trim()).as_str() {
        "16:9" | "16x9" => Ok(SearchAspect::Wide),
        "16:10" | "16x10" => Ok(SearchAspect::Tall),
        "21:9" | "21x9" => Ok(SearchAspect::Ultrawide),
        other => Err(format!(
            "invalid --aspect '{other}' (expected 16:9|16:10|21:9)"
        )),
    }
}

fn parse_wh_category_flag(raw: &str) -> Result<WhCategory, String> {
    match ascii_lower(raw.trim()).as_str() {
        "all" => Ok(WhCategory::All),
        "general" | "gen" => Ok(WhCategory::General),
        "anime" => Ok(WhCategory::Anime),
        "people" | "ppl" => Ok(WhCategory::People),
        other => Err(format!(
            "invalid --category '{other}' (expected all|general|anime|people)"
        )),
    }
}

fn cmd_catalog_search(
    sa: &CatalogSearchArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let mut query = SearchQuery::parse(&sa.query);
    if let Some(res_raw) = &sa.min_res {
        match parse_min_res_flag(res_raw) {
            Ok(res) => query.resolution = query.resolution.max(Some(res)),
            Err(msg) => {
                emit!(err, "{msg}");
                return 2;
            }
        }
    }
    let mut flag_conflict = false;
    if let Some(asp_raw) = &sa.aspect {
        match parse_aspect_flag(asp_raw) {
            Ok(asp) => {
                if let Some(existing) = query.aspect
                    && existing != asp
                {
                    flag_conflict = true;
                } else {
                    query.aspect = Some(asp);
                }
            }
            Err(msg) => {
                emit!(err, "{msg}");
                return 2;
            }
        }
    }
    let wh_category = match sa.category.as_deref() {
        Some(raw) => match parse_wh_category_flag(raw) {
            Ok(c) => c,
            Err(msg) => {
                emit!(err, "{msg}");
                return 2;
            }
        },
        None => WhCategory::All,
    };

    let loaded = load_catalog(env);
    let tier_name = loaded.tier_name();
    let catalog_count = loaded.entry_count();
    let mut matches: Vec<SearchMatchRow> = Vec::new();

    if !flag_conflict {
        match &loaded.tier {
            CatalogTier::V2(v2) => {
                let tag_vecs: Vec<Vec<&str>> =
                    v2.index.iter().map(|e| v2.index.tag_names(e)).collect();
                let colors_vec: Vec<[u32; 1]> = v2
                    .index
                    .iter()
                    .map(|e| [v2_entry_color_u32(e.color)])
                    .collect();
                let rows: Vec<SearchItem<'_>> = v2
                    .index
                    .iter()
                    .enumerate()
                    .map(|(i, e)| SearchItem {
                        width: e.width,
                        height: e.height,
                        kind: SearchKind::Image,
                        luma: Some(e.luma()),
                        colors: &colors_vec[i],
                        category: None,
                        tags: &tag_vecs[i],
                    })
                    .collect();
                if let SearchOutcome::Matches(indices) = query.search(&rows, sa.wallhaven) {
                    for idx in indices.into_iter().take(sa.limit) {
                        let e = &v2.index.entries()[idx];
                        matches.push(SearchMatchRow {
                            id: e.id.clone(),
                            title: e.title.clone(),
                            source: v2.index.source_of(e).unwrap_or("Curated v2").to_string(),
                            width: e.width,
                            height: e.height,
                            tags: v2
                                .index
                                .tag_names(e)
                                .into_iter()
                                .map(str::to_string)
                                .collect(),
                            url: None,
                        });
                    }
                }
            }
            CatalogTier::V1(v1) => {
                let rows: Vec<SearchItem<'_>> = v1
                    .entries
                    .iter()
                    .map(|e| SearchItem {
                        width: e.width,
                        height: e.height,
                        kind: if e.kind == "video" {
                            SearchKind::Video
                        } else {
                            SearchKind::Image
                        },
                        luma: Some(e.luma),
                        colors: &[],
                        category: None,
                        tags: &[],
                    })
                    .collect();
                if let SearchOutcome::Matches(indices) = query.search(&rows, sa.wallhaven) {
                    for idx in indices.into_iter().take(sa.limit) {
                        let e = &v1.entries[idx];
                        matches.push(SearchMatchRow {
                            id: e.id.clone(),
                            title: e.title.clone(),
                            source: e.source.clone(),
                            width: e.width,
                            height: e.height,
                            tags: Vec::new(),
                            url: Some(e.master_url.clone()),
                        });
                    }
                }
            }
        }

        if sa.wallhaven && matches.len() < sa.limit {
            let cfg = load_config(&env.config_path());
            let api_key = resolve_wallhaven_api_key(&cfg, env);
            let mut wh_client = match WhClient::new(true, api_key.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    emit!(err, "Wallhaven client error: {e}");
                    return 1;
                }
            };
            let wh_search = WhSearch {
                query: query.clone(),
                category: wh_category,
                purity: WhPurity::Safe,
                sorting: if sa.query.trim().is_empty() {
                    WhSorting::Toplist
                } else {
                    WhSorting::Relevance
                },
                page: sa.page,
            };
            let mut transport = HostHttpFetcher::with_timeout(host, 15_000);
            match wh_client.search(&mut transport, wh_search) {
                Ok(SearchOutcome::Matches(items)) => {
                    let rem = sa.limit.saturating_sub(matches.len());
                    for item in items.into_iter().take(rem) {
                        matches.push(SearchMatchRow {
                            id: item.id,
                            title: item.title,
                            source: item.source,
                            width: item.width,
                            height: item.height,
                            tags: query.terms().iter().map(|t| t.name.clone()).collect(),
                            url: Some(item.page_url),
                        });
                    }
                }
                Ok(SearchOutcome::NoExactMatches { .. }) => {}
                Err(e) => {
                    emit!(err, "Wallhaven search error: {e}");
                    return 1;
                }
            }
        }
    }

    let is_empty = matches.is_empty();
    let report = SearchJsonReport {
        outcome: if is_empty {
            "NO EXACT MATCHES"
        } else {
            "MATCHES"
        },
        tier: tier_name,
        catalog_count,
        wallhaven: sa.wallhaven,
        suggest_wallhaven: is_empty && !sa.wallhaven,
        matches,
    };

    if sa.json {
        match serde_json::to_string(&report) {
            Ok(json) => {
                emit!(out, "{json}");
                0
            }
            Err(e) => {
                emit!(err, "catalog search JSON serialize failed: {e}");
                1
            }
        }
    } else if is_empty {
        if sa.wallhaven {
            emit!(
                out,
                "NO EXACT MATCHES (tier={tier_name}, catalog={catalog_count}, wallhaven=on)"
            );
        } else {
            emit!(
                out,
                "NO EXACT MATCHES (tier={tier_name}, catalog={catalog_count}; use --wallhaven for opt-in Wallhaven)"
            );
        }
        0
    } else {
        emit!(
            out,
            "MATCHES {} (tier={tier_name}, catalog={catalog_count}, wallhaven={})",
            report.matches.len(),
            if sa.wallhaven { "on" } else { "off" }
        );
        for m in &report.matches {
            let extra = if let Some(u) = &m.url { u.as_str() } else { "" };
            let tags_joined = m.tags.join(",");
            emit!(
                out,
                "{} | {} | {}x{} | {} | {} {}",
                m.id,
                m.source,
                m.width,
                m.height,
                m.title,
                tags_joined,
                extra
            );
        }
        0
    }
}

fn cmd_catalog(
    ca: &CatalogArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if let Some(sa) = &ca.search {
        return cmd_catalog_search(sa, host, env, out, err);
    }
    if ca.policy {
        emit!(out, "{}", policy_summary());
        return 0;
    }
    if let Some(verify_path) = &ca.verify_path {
        if !verify_path.is_empty() {
            let bytes = match read_file_capped(verify_path, MAX_JSON_FILE_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    emit!(err, "catalog read failed: {e}");
                    return 1;
                }
            };
            // Support verifying both v2 (`rastra.catalog.v2`) and v1 (`rastra.catalog.v1`) manifests.
            if let Ok(m) = V2Manifest::parse(&bytes) {
                match m.verify(None) {
                    Ok(()) => {
                        emit!(
                            out,
                            "OK schema={} revision={} entries={} shards={} digest={}",
                            m.schema,
                            m.revision,
                            m.entry_count,
                            m.details_shards.len(),
                            m.canonical_digest()
                        );
                        return 0;
                    }
                    Err(e) => {
                        emit!(err, "catalog verify failed: {e}");
                        return 1;
                    }
                }
            }
            let index = match Index::parse(&bytes) {
                Ok(i) => i,
                Err(e) => {
                    emit!(err, "catalog parse failed: {e}");
                    return 1;
                }
            };
            let summary = match index.verify(None) {
                Ok(s) => s,
                Err(e) => {
                    emit!(err, "catalog verify failed: {e}");
                    return 1;
                }
            };
            emit!(
                out,
                "OK schema={} revision={} entries={} digest={}",
                index.schema,
                index.revision,
                summary.entries,
                summary.digest
            );
            return 0;
        }
        let index = match builtin_index() {
            Ok(i) => i,
            Err(e) => {
                emit!(err, "catalog parse failed: {e}");
                return 1;
            }
        };
        let summary = match index.verify(None) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "catalog verify failed: {e}");
                return 1;
            }
        };
        emit!(
            out,
            "OK schema={} revision={} entries={} digest={}",
            index.schema,
            index.revision,
            summary.entries,
            summary.digest
        );
        return 0;
    }

    let mut entries = builtin_open_catalog();
    if let Ok(index) = builtin_index() {
        for e in index.entries {
            if !entries.iter().any(|x| x.id == e.id) {
                entries.push(CatalogEntry {
                    id: e.id,
                    title: e.title,
                    source: e.source,
                    category: e.collection,
                    resolution: format!("{}x{}", e.width, e.height),
                    license: e.license,
                    attribution: e.attribution,
                    url: e.master_url,
                    sha256: e.sha256,
                    kind: e.kind,
                });
            }
        }
    }
    if ca.json {
        match serde_json::to_string(&entries) {
            Ok(json) => {
                emit!(out, "{json}");
                0
            }
            Err(e) => {
                emit!(err, "catalog JSON serialize failed: {e}");
                1
            }
        }
    } else {
        emit!(out, "{}", format_catalog_table(&entries));
        0
    }
}

fn cmd_cache(ca: &CacheArgs, env: &AppEnv, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let root_str = ca.root.clone().unwrap_or_else(|| env.catalog_cache_dir());
    let root = Path::new(&root_str);
    let config = match ca.quota_mib {
        Some(mib) => CacheConfig::from_quota_mib(root, mib),
        None => Ok(CacheConfig::default_at(root)),
    };
    let config = match config {
        Ok(c) => c,
        Err(e) => {
            emit!(err, "cache config error: {e}");
            return 1;
        }
    };
    let mut cache = match DiskCache::open(config) {
        Ok(c) => c,
        Err(e) => {
            emit!(err, "cache open failed: {e}");
            return 1;
        }
    };
    match ca.action {
        CacheAction::Status => {
            emit!(out, "{}", format_status(&cache.status()));
            0
        }
        CacheAction::Gc => match cache.gc(unix_now()) {
            Ok(report) => {
                emit!(
                    out,
                    "gc removed_entries={} removed_objects={} removed_parts={} freed_bytes={} total_mib={:.2} quota_mib={:.2} pinned={}",
                    report.removed_entries,
                    report.removed_objects,
                    report.removed_parts,
                    report.freed_bytes,
                    report.total_bytes as f64 / (1024.0 * 1024.0),
                    report.quota_bytes as f64 / (1024.0 * 1024.0),
                    report.pinned
                );
                0
            }
            Err(e) => {
                emit!(err, "cache gc failed: {e}");
                1
            }
        },
    }
}

fn validate_shader_import_stem(stem: &str) -> Result<String, String> {
    if stem.is_empty()
        || stem == "."
        || stem == ".."
        || stem.contains(['/', '\\', ':', '\0'])
        || stem.chars().any(char::is_control)
    {
        return Err(format!("invalid shader import filename stem: {stem}"));
    }
    match sanitize_entry_path(&format!("{stem}.wgsl")) {
        Ok(s) if !s.contains(['/', '\\']) => Ok(s),
        _ => Err(format!("unsafe shader import filename stem: {stem}")),
    }
}

pub fn import_single_file(
    target: &str,
    out_path: Option<&str>,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let low = ascii_lower(target);
    let filename = Path::new(target)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("import");
    let stem = Path::new(target)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported");

    if low.ends_with(".hex") || low.ends_with(".gpl") || low.ends_with(".pal") {
        let bytes = match read_file_capped(target, 64 * 1024) {
            Ok(b) => b,
            Err(e) => {
                emit!(err, "palette read failed: {e}");
                return 1;
            }
        };
        let pal = match bp_importers::palette::import_palette(&bytes, filename) {
            Ok(p) => p,
            Err(e) => {
                emit!(err, "palette import failed: {e}");
                return 1;
            }
        };
        let hex_list: Vec<String> = pal
            .colors
            .iter()
            .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
            .collect();
        if let Some(dest) = out_path {
            let json = serde_json::json!({
                "name": pal.name,
                "colors": hex_list,
            });
            if let Err(e) = fs::write(dest, json.to_string()) {
                emit!(err, "failed to write palette output {dest}: {e}");
                return 1;
            }
        }
        emit!(
            out,
            "Imported palette \"{}\" ({} colors): {}",
            pal.name,
            pal.colors.len(),
            hex_list.join(", ")
        );
        return 0;
    }

    let wgsl = if low.ends_with(".fs") {
        let src = match read_to_string_capped(target, MAX_JSON_FILE_BYTES) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "ISF read failed: {e}");
                return 1;
            }
        };
        match bp_importers::isf::convert_isf_to_wgsl(&src) {
            Ok(w) => w,
            Err(e) => {
                emit!(err, "ISF import failed: {e}");
                return 1;
            }
        }
    } else if low.ends_with(".glsl") || low.ends_with(".frag") || low.ends_with(".shadertoy") {
        let src = match read_to_string_capped(target, MAX_JSON_FILE_BYTES) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "GLSL read failed: {e}");
                return 1;
            }
        };
        match bp_importers::shadertoy::convert_shadertoy_to_wgsl(&src) {
            Ok(w) => w,
            Err(e) => {
                emit!(err, "Shadertoy/GLSL import failed: {e}");
                return 1;
            }
        }
    } else if low.ends_with(".wgsl") {
        match read_to_string_capped(target, MAX_JSON_FILE_BYTES) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "WGSL read failed: {e}");
                return 1;
            }
        }
    } else {
        emit!(
            err,
            "unsupported import file type: {target} (expected dir, .fs, .glsl, .wgsl, .hex, .gpl)"
        );
        return 1;
    };

    if let Err(e) = bp_importers::validate::check_wgsl(&wgsl) {
        emit!(err, "WGSL validation failed: {e}");
        return 1;
    }
    if let Err(e) = compile_custom_shader_for_os(stem, &wgsl, env.os_shader_tag(), 1.0) {
        emit!(err, "shader target compile failed: {e}");
        return 1;
    }

    let dest = if let Some(p) = out_path {
        p.to_string()
    } else {
        let safe_name = match validate_shader_import_stem(stem) {
            Ok(s) => s,
            Err(msg) => {
                emit!(err, "{msg}");
                return 1;
            }
        };
        let base = env.imported_shaders_dir();
        if let Err(e) = fs::create_dir_all(&base) {
            emit!(err, "failed to create imported shaders dir {base}: {e}");
            return 1;
        }
        join_path_style(&base, &safe_name)
    };
    if let Some(parent) = Path::new(&dest).parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = fs::create_dir_all(parent)
    {
        emit!(err, "failed to create parent dir: {e}");
        return 1;
    }
    if let Err(e) = fs::write(&dest, wgsl.as_bytes()) {
        emit!(err, "failed to write imported WGSL {dest}: {e}");
        return 1;
    }
    emit!(out, "Imported shader {target} -> {dest} (naga validated)");
    0
}

fn cmd_import(
    target: &str,
    out_path: Option<&str>,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let meta = match fs::metadata(target) {
        Ok(m) => m,
        Err(_) => {
            emit!(err, "import path not found: {target}");
            return 1;
        }
    };
    if meta.is_file() {
        return import_single_file(target, out_path, env, out, err);
    }
    if !meta.is_dir() {
        emit!(
            err,
            "import path must be a directory or supported file: {target}"
        );
        return 1;
    }
    let abs_dir = absolutize_fs_path(target);
    let items = scan_directory(&abs_dir);
    let cfg_path = env.config_path();
    let original = cli_try!(err, load_config_checked(&cfg_path));
    let mut cfg = original.clone();
    let added = !cfg.custom_dirs.iter().any(|d| d == &abs_dir);
    if added {
        cfg.custom_dirs.push(abs_dir.clone());
    }
    if let Err(e) = save_config_checked(&cfg_path, &cfg, Some(&original)) {
        emit!(err, "failed to persist imported directory: {e}");
        return 1;
    }
    let status = if added {
        "updated"
    } else {
        "already contained path"
    };
    emit!(
        out,
        "Imported {} wallpaper(s) from {abs_dir}; custom_dirs {status}.",
        items.len()
    );
    0
}

fn cmd_scan(dir: &str, env: &AppEnv, out: &mut dyn Write) -> u8 {
    let mut roots: Vec<String> = Vec::new();
    if !dir.is_empty() {
        roots.push(dir.to_string());
    } else {
        roots.extend(discover_workshop_roots(env.os_tag, &env.home));
        let cfg = load_config(&env.config_path());
        for d in cfg.custom_dirs {
            if !roots.contains(&d) {
                roots.push(d);
            }
        }
    }
    let mut total = 0u64;
    for r in &roots {
        for it in scan_directory(r) {
            cli_try!(
                std::io::stderr(),
                write!(
                    out,
                    "{}\t{}\t{}",
                    it.wallpaper_type.label(),
                    it.title,
                    it.entry_path
                )
            );
            if !it.workshop_id.is_empty() {
                cli_try!(
                    std::io::stderr(),
                    write!(out, "\t[workshop:{}]", it.workshop_id)
                );
            }
            emit!(out);
            total += 1;
        }
    }
    emit!(out, "Found {total} wallpaper(s).");
    0
}

fn cmd_inspect(path: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let low = ascii_lower(path);
    if low.ends_with(".pkg") {
        let data = match read_file_capped(path, MAX_PKG_FILE_BYTES) {
            Ok(d) => d,
            Err(e) => {
                emit!(err, "read failed: {e}");
                return 1;
            }
        };
        let idx = match parse_pkg_index(&data) {
            Ok(i) => i,
            Err(e) => {
                emit!(err, "pkg parse failed: {}", e.msg);
                return 1;
            }
        };
        emit!(
            out,
            "PKG {}: {} entries (header {} bytes)",
            idx.magic,
            idx.entries.len(),
            idx.header_size
        );
        for en in &idx.entries {
            emit!(
                out,
                "  {}\t({} bytes @ {})",
                en.path,
                en.length,
                en.abs_offset
            );
        }
        if pkg_index_find(&idx, "scene.json").is_some() {
            match parse_scene_pkg(&data) {
                Ok(sc) => {
                    emit!(
                        out,
                        "SCENE ortho={}x{} clear=({},{},{}) objects={}",
                        sc.ortho_w,
                        sc.ortho_h,
                        sc.clear_r,
                        sc.clear_g,
                        sc.clear_b,
                        sc.objects.len()
                    );
                    for o in &sc.objects {
                        emit!(
                            out,
                            "  {}\timage={}\torigin=({},{})\tvisible={}",
                            o.name,
                            o.image,
                            o.origin_x,
                            o.origin_y,
                            o.visible
                        );
                    }
                }
                Err(e) => {
                    emit!(err, "scene.pkg parse failed: {e}");
                    return 1;
                }
            }
        }
        return 0;
    }
    if low.ends_with(".tex") {
        let data = match read_file_capped(path, MAX_TEX_FILE_BYTES) {
            Ok(d) => d,
            Err(e) => {
                emit!(err, "read failed: {e}");
                return 1;
            }
        };
        let tex = match parse_tex(&data) {
            Ok(t) => t,
            Err(e) => {
                emit!(err, "tex parse failed: {}", e.msg);
                return 1;
            }
        };
        emit!(
            out,
            "TEX container v{} format={:?} image_format={} size={}x{} tex={}x{} flags={} images={}",
            tex.container_version,
            tex.header.format,
            tex.image_format,
            tex.header.image_width,
            tex.header.image_height,
            tex.header.texture_width,
            tex.header.texture_height,
            tex.header.flags,
            tex.images.len()
        );
        return 0;
    }
    if low.ends_with("project.json") {
        let txt = match read_to_string_capped(path, MAX_JSON_FILE_BYTES) {
            Ok(t) => t,
            Err(e) => {
                emit!(err, "read failed: {e}");
                return 1;
            }
        };
        let meta = match parse_project_json(&txt) {
            Ok(m) => m,
            Err(e) => {
                emit!(err, "project.json parse failed: {}", e.msg);
                return 1;
            }
        };
        emit!(
            out,
            "PROJECT \"{}\" type={} file={} workshop={} props={}",
            meta.title,
            meta.wallpaper_type.label(),
            meta.file,
            meta.workshop_id,
            meta.properties.len()
        );
        return 0;
    }
    if low.ends_with(".bp-scene.json") {
        let txt = match read_to_string_capped(path, MAX_JSON_FILE_BYTES) {
            Ok(t) => t,
            Err(e) => {
                emit!(err, "read failed: {e}");
                return 1;
            }
        };
        let bundle = match parse_scene_bundle_json(&txt) {
            Ok(b) => b,
            Err(e) => {
                emit!(err, "scene bundle parse failed: {e}");
                return 1;
            }
        };
        emit!(
            out,
            "SCENE_BUNDLE ortho={}x{} clear=({},{},{}) layers={} parallax={}({:.2})",
            bundle.ortho_w,
            bundle.ortho_h,
            bundle.clear_r,
            bundle.clear_g,
            bundle.clear_b,
            bundle.layers.len(),
            bundle.parallax_enabled,
            bundle.parallax_amount
        );
        return 0;
    }
    if low.ends_with("scene.json") {
        let txt = match read_to_string_capped(path, MAX_JSON_FILE_BYTES) {
            Ok(t) => t,
            Err(e) => {
                emit!(err, "read failed: {e}");
                return 1;
            }
        };
        let sc = match parse_scene_json(&txt) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "scene.json parse failed: {}", e.msg);
                return 1;
            }
        };
        emit!(
            out,
            "SCENE ortho={}x{} clear=({},{},{}) objects={}",
            sc.ortho_w,
            sc.ortho_h,
            sc.clear_r,
            sc.clear_g,
            sc.clear_b,
            sc.objects.len()
        );
        for o in &sc.objects {
            emit!(
                out,
                "  {}\timage={}\torigin=({},{})\tvisible={}",
                o.name,
                o.image,
                o.origin_x,
                o.origin_y,
                o.visible
            );
        }
        return 0;
    }
    let pj = join_path_style(path, "project.json");
    if Path::new(&pj).exists() {
        let rc = cmd_inspect(&pj, out, err);
        let sj = join_path_style(path, "scene.json");
        if Path::new(&sj).exists() {
            return rc.max(cmd_inspect(&sj, out, err));
        } else {
            let scene_pkg = join_path_style(path, "scene.pkg");
            if Path::new(&scene_pkg).exists() {
                return rc.max(cmd_inspect(&scene_pkg, out, err));
            }
        }
        return rc;
    }
    emit!(err, "unrecognized Wallpaper Engine file: {path}");
    1
}

fn replace_ext_png(rel: &str) -> String {
    if rel.len() >= 4 && ascii_lower(rel).ends_with(".tex") {
        format!("{}.png", &rel[..rel.len() - 4])
    } else {
        format!("{rel}.png")
    }
}

fn cmd_unpack(
    pkg_path: &str,
    out_dir: &str,
    decode_tex: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let data = match read_file_capped(pkg_path, MAX_PKG_FILE_BYTES) {
        Ok(d) => d,
        Err(e) => {
            emit!(err, "read failed: {e}");
            return 1;
        }
    };
    let idx = match parse_pkg_index(&data) {
        Ok(i) => i,
        Err(e) => {
            emit!(err, "pkg parse failed: {}", e.msg);
            return 1;
        }
    };
    let count = match extract_pkg(&data, out_dir) {
        Ok(c) => c,
        Err(e) => {
            emit!(err, "extract failed: {}", e.msg);
            return 1;
        }
    };
    let mut decoded_count = 0u64;
    if decode_tex {
        for en in &idx.entries {
            if !ascii_lower(&en.path).ends_with(".tex") {
                continue;
            }
            let start = en.abs_offset as usize;
            let end = start.saturating_add(en.length as usize);
            if end > data.len() {
                continue;
            }
            let payload = &data[start..end];
            let Ok(tf) = parse_tex(payload) else {
                continue;
            };
            let Ok(DecodedTex::Rgba {
                width,
                height,
                pixels,
            }) = decode_tex_primary(&tf)
            else {
                continue;
            };
            let Some(img) = image::RgbaImage::from_raw(width, height, pixels) else {
                continue;
            };
            let out_png = replace_ext_png(&en.path);
            if let Err(e) = write_contained_file(Path::new(out_dir), &out_png, |file| {
                image::DynamicImage::ImageRgba8(img)
                    .write_to(file, image::ImageFormat::Png)
                    .map_err(std::io::Error::other)
            }) {
                if let Err(log) = writeln!(err, "write {out_png} failed: {e}") {
                    eprintln!("rastra: write {out_png} failed: {e}, log failed: {log}");
                }
                return 1;
            }
            decoded_count += 1;
        }
    }
    emit!(
        out,
        "Extracted {count} file(s) to {out_dir} (decoded {decoded_count} .tex -> .png)"
    );
    0
}

fn render_smoke_pixels(
    sa: &SmokeRenderArgs,
    pixels: &[u8],
    width: u32,
    height: u32,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    err: &mut dyn Write,
) -> u8 {
    let cfg = sa.fx.to_fx_config();
    if !fx_is_active(&cfg) && !cfg.split_enabled {
        let rc = host.save_rgba_png(pixels, width as i32, height as i32, &sa.out_path);
        if rc != BP_OK {
            emit!(err, "PNG write failed (code {rc})");
            return 1;
        }
        return 0;
    }
    let fx_bytes = pack_fx_params(&cfg);
    let fx_src = bp_core::effects::generate_fx_shader_for_mode(cfg.mode, env.is_windows(), false);
    let rc = host.render_image_fx_png(&RenderImageFxOpts {
        rgba: pixels,
        width: width as i32,
        height: height as i32,
        fx_src: &fx_src,
        fx_params: &fx_bytes,
        time_sec: sa.time_sec,
        out_png_path: &sa.out_path,
    });
    if rc != BP_OK {
        emit!(err, "FX offscreen render failed (code {rc})");
        return 1;
    }
    0
}

fn cmd_smoke_render(
    sa: &SmokeRenderArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    const SMOKE_MAX_PIXELS: u64 = 16_777_216;
    if sa.width == 0
        || sa.height == 0
        || sa.width > 16384
        || sa.height > 16384
        || u64::from(sa.width) * u64::from(sa.height) > SMOKE_MAX_PIXELS
    {
        emit!(
            err,
            "invalid smoke-render dimensions: {}x{} (max {SMOKE_MAX_PIXELS} pixels)",
            sa.width,
            sa.height
        );
        return 1;
    }

    let low = ascii_lower(&sa.target);
    let fx_cfg = sa.fx.to_fx_config();
    let has_fx = fx_is_active(&fx_cfg) || fx_cfg.split_enabled;

    if is_scene_target(&sa.target) {
        if sa.force_cpu {
            let doc = match load_scene_from_path(&sa.target) {
                Ok(d) => d,
                Err(e) => {
                    emit!(err, "scene load failed: {e}");
                    return 1;
                }
            };
            let pixels = composite_scene_rgba_at(&doc, sa.width, sa.height, f64::from(sa.time_sec));
            let rc = render_smoke_pixels(sa, &pixels, sa.width, sa.height, host, env, err);
            if rc == 0 {
                emit!(
                    out,
                    "Rendered scene via CPU FX={} -> {}",
                    sa.fx.mode,
                    sa.out_path
                );
            }
            return rc;
        }
        let scene_path = match prepare_scene_target(&sa.target, env) {
            Ok(p) => p,
            Err(e) => {
                emit!(err, "{}: {}", e.code, e.msg);
                return 1;
            }
        };
        let mut gpu_params = Vec::new();
        if has_fx {
            gpu_params.extend_from_slice(&pack_fx_params_compat_v2(&fx_cfg));
            gpu_params.extend_from_slice(
                bp_core::effects::generate_fx_shader_for_mode(
                    fx_cfg.mode,
                    env.is_windows(),
                    false,
                )
                .as_bytes(),
            );
        }
        let rc = host.render_shader_png(
            &scene_path,
            &gpu_params,
            sa.width as i32,
            sa.height as i32,
            sa.time_sec,
            &sa.out_path,
        );
        if rc != BP_OK {
            emit!(err, "GPU scene render failed (code {rc})");
            return 1;
        }
        emit!(
            out,
            "Rendered scene ({}x{} @ t={}s) via GPU FX={} -> {}",
            sa.width,
            sa.height,
            sa.time_sec,
            sa.fx.mode,
            sa.out_path
        );
        return 0;
    }

    if low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") {
        let img_bytes = match read_file_capped(&sa.target, MAX_IMAGE_FILE_BYTES) {
            Ok(b) => b,
            Err(e) => {
                emit!(err, "image read failed: {e}");
                return 1;
            }
        };
        let img = match decode_image_rgba8_bounded(&img_bytes) {
            Ok(i) => i,
            Err(e) => {
                emit!(err, "image decode failed: {e}");
                return 1;
            }
        };
        let (w, h) = img.dimensions();
        let rc = render_smoke_pixels(sa, img.as_raw(), w, h, host, env, err);
        if rc == 0 {
            emit!(
                out,
                "Rendered {} with FX {} -> {}",
                sa.target,
                sa.fx.mode,
                sa.out_path
            );
        }
        return rc;
    }

    let shader_id = match_builtin_shader_id(&sa.target).unwrap_or(sa.target.as_str());
    let caps = host.host_caps();
    if !sa.force_cpu && has_cap(caps, BP_CAP_OFFSCREEN_GPU) {
        let payload = match compile_library_shader_for_os(shader_id, env.os_shader_tag(), 1.0) {
            Ok(p) => p,
            Err(e) => {
                emit!(err, "shader compile failed: {e}");
                return 1;
            }
        };
        let shader_src = shader_source_for_os(env.os_shader_tag(), &payload);
        if has_fx {
            let mut pixels = vec![0; sa.width as usize * sa.height as usize * 4];
            let result = host.render_preview_rgba(
                shader_src,
                &payload.params_bytes,
                sa.width as i32,
                sa.height as i32,
                sa.time_sec,
                0,
                &mut pixels,
            );
            host.preview_release();
            if result != Ok(pixels.len()) {
                emit!(err, "GPU preview failed or incomplete: {result:?}");
                return 1;
            }
            if render_smoke_pixels(sa, &pixels, sa.width, sa.height, host, env, err) != 0 {
                return 1;
            }
        } else {
            let rc = host.render_shader_png(
                shader_src,
                &payload.params_bytes,
                sa.width as i32,
                sa.height as i32,
                sa.time_sec,
                &sa.out_path,
            );
            if rc != BP_OK {
                emit!(err, "GPU offscreen render failed (code {rc})");
                return 1;
            }
        }
        emit!(
            out,
            "Rendered {shader_id} ({}x{} @ t={}s) via GPU FX={} -> {}",
            sa.width,
            sa.height,
            sa.time_sec,
            sa.fx.mode,
            sa.out_path
        );
        return 0;
    }

    let pixels = match render_shader_cpu(shader_id, sa.width, sa.height, sa.time_sec) {
        Ok(p) => p,
        Err(e) => {
            emit!(err, "CPU shader render failed: {e}");
            return 1;
        }
    };
    let rc = render_smoke_pixels(sa, &pixels, sa.width, sa.height, host, env, err);
    if rc == 0 {
        emit!(
            out,
            "Rendered {shader_id} via CPU FX={} -> {}",
            sa.fx.mode,
            sa.out_path
        );
    }
    rc
}

fn cmd_fx_ipc(
    fa: &FxIpcArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let cfg_path = env.config_path();
    let original = cli_try!(err, load_config_checked(&cfg_path));
    let mut saved_cfg = original.clone();
    let speed = clamp_shader_speed(fa.speed.unwrap_or(saved_cfg.shader_speed));
    let mut fx_v2 = FxConfigV2::from(&saved_cfg.fx);
    fx_v2.speed = speed;
    if fa.fx.any_set {
        fx_v2 = fa.fx.patch_v2(fx_v2);
        fx_v2.speed = speed;
    }
    let req = if fa.cmd == "apply" || !fa.target.is_empty() {
        match prepare_apply_request_v2(
            1,
            &fa.target,
            &saved_cfg.display_id,
            saved_cfg.scale_mode,
            saved_cfg.fps_limit,
            saved_cfg.render_scale,
            speed,
            saved_cfg.volume,
            saved_cfg.muted,
            saved_cfg.pause_on_fullscreen,
            saved_cfg.pause_on_battery,
            Some(&fx_v2),
            env,
        ) {
            Ok(r) => r,
            Err(e) => {
                emit!(err, "{}: {}", e.code, e.msg);
                return 1;
            }
        }
    } else {
        let cmd_name = if fa.cmd == "set" {
            "set_params"
        } else {
            "update_params"
        };
        let mut r = IpcRequest {
            v: 1,
            id: 1,
            cmd: cmd_name.to_string(),
            display: saved_cfg.display_id.clone(),
            scale: saved_cfg.scale_mode.as_str().to_string(),
            fps: clamp_fps(saved_cfg.fps_limit),
            render_scale: clamp_render_scale(saved_cfg.render_scale),
            muted: saved_cfg.muted,
            volume: saved_cfg.volume,
            pause_fs: saved_cfg.pause_on_fullscreen,
            pause_bat: saved_cfg.pause_on_battery,
            ..IpcRequest::default()
        };
        let eff_mode = fx_v2.effective_mode();
        if env.is_windows() {
            r.fx_hlsl = bp_core::effects::generate_fx_shader_for_mode(eff_mode, true, false);
        } else {
            r.fx_msl = bp_core::effects::generate_fx_shader_for_mode(eff_mode, false, false);
        }
        r.packed_fx = pack_fx_params_v2(&fx_v2);
        match fx_config_to_json(&fx_v2.base) {
            Ok(j) => r.fx_json = j,
            Err(e) => {
                emit!(err, "FX JSON encode failed: {e}");
                return 1;
            }
        }
        if let Some(sp) = fa.speed {
            r.params_json = format!("{{\"speed\":{sp}}}");
            if let Some(sid) = match_builtin_shader_id(&saved_cfg.active_id) {
                match compile_library_shader_for_os(sid, env.os_shader_tag(), sp) {
                    Ok(p) => r.packed_params = p.params_bytes,
                    Err(e) => {
                        emit!(err, "shader compile failed: {e}");
                        return 1;
                    }
                }
            }
        }
        r
    };

    let exe = host.current_exe_path();
    let resp = ipc_send_with_autospawn(&fa.socket_path, &exe, &req, host);
    if !resp.ok {
        emit!(
            err,
            "{} failed ({}): {}",
            fa.cmd,
            resp.error_code,
            resp.error_msg
        );
        return 1;
    }
    if !fa.target.is_empty() {
        let raw_persisted = if req.mode == "scene" {
            cli_try!(err, resolve_project_entry(&fa.target).map_err(|e| e.msg))
        } else {
            req.target.clone()
        };
        saved_cfg.active_id = absolutize_fs_path(&raw_persisted);
    }
    saved_cfg.shader_speed = speed;
    if fa.fx.any_set {
        saved_cfg.fx = PersistedFxConfig::from(&fx_v2);
    }
    if let Err(e) = save_config_checked(&cfg_path, &saved_cfg, Some(&original)) {
        emit!(err, "config save failed: {e}");
        return 1;
    }
    emit!(out, "{} ok: {}", fa.cmd, resp.data_json);
    0
}

fn restore_owner_matches(reply: &str, request_id: u64, pid: u32) -> bool {
    let Ok(status) = decode_ipc_response(reply.trim().as_bytes()) else {
        return false;
    };
    status.ok
        && status.id == request_id
        && serde_json::from_str::<serde_json::Value>(&status.data_json)
            .is_ok_and(|data| data["pid"].as_u64() == Some(u64::from(pid)))
}

fn spawn_daemon_restore_worker(
    socket_path: String,
    req: IpcRequest,
    cancel: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let live = bp_host::LiveHost;
        let status_req = IpcRequest {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            ..IpcRequest::default()
        };
        let status_json = match encode_ipc_request(&status_req) {
            Ok(j) => j,
            Err(e) => {
                eprintln!(
                    "rastra: daemon autostart restore status encode failed ({}): {}",
                    e.code, e.msg
                );
                return;
            }
        };
        let status_frame = ipc_frame(&status_json);
        let apply_json = match encode_ipc_request(&req) {
            Ok(j) => j,
            Err(e) => {
                eprintln!(
                    "rastra: daemon autostart restore apply encode failed ({}): {}",
                    e.code, e.msg
                );
                return;
            }
        };
        let apply_frame = ipc_frame(&apply_json);

        let mut last_err: Option<i32> = None;
        for _ in 0..40 {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            match live.ipc_request(&socket_path, &status_frame) {
                Ok(reply) => {
                    if !restore_owner_matches(&reply, status_req.id, std::process::id())
                        || cancel.load(Ordering::Acquire)
                    {
                        return;
                    }
                    match live.ipc_request(&socket_path, &apply_frame) {
                        Err(rc) => {
                            eprintln!("rastra: daemon autostart restore apply failed (code {rc})");
                        }
                        Ok(apply_reply) => {
                            let parsed = decode_ipc_reply(req.id, Ok(apply_reply));
                            if !parsed.ok {
                                eprintln!(
                                    "rastra: daemon autostart restore rejected ({}): {}",
                                    parsed.error_code, parsed.error_msg
                                );
                            }
                        }
                    }
                    return;
                }
                Err(rc) => last_err = Some(rc),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !cancel.load(Ordering::Acquire) {
            eprintln!(
                "rastra: daemon autostart restore timed out waiting for IPC socket (last_err={:?})",
                last_err
            );
        }
    })
}

fn cmd_daemon(
    da: &DaemonArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let caps = host.host_caps();
    if !has_cap(caps, BP_CAP_IPC_NATIVE) {
        emit!(
            err,
            "BP_ERR_UNSUPPORTED: persistent native daemon is not supported on this platform yet"
        );
        return 1;
    }
    if da.foreground || da.duration_sec > 0 {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut restore_handle = None;
        if !da.no_restore {
            let cfg_path = env.config_path();
            if Path::new(&cfg_path).exists() {
                match load_config_checked(&cfg_path) {
                    Ok(raw_cfg) => {
                        let disp_ids: Vec<String> = host
                            .list_monitors()
                            .into_iter()
                            .map(|m| m.display_id)
                            .collect();
                        let cfg = migrate_config_display(raw_cfg, &disp_ids);
                        match build_restore_request_from_config(&cfg, env) {
                            Ok(req) => {
                                restore_handle = Some(spawn_daemon_restore_worker(
                                    da.socket_path.clone(),
                                    req,
                                    Arc::clone(&cancel),
                                ));
                            }
                            Err(e) => {
                                emit!(err, "warning: skipping daemon restore: {e}");
                            }
                        }
                    }
                    Err(e) => {
                        emit!(err, "warning: skipping daemon restore (corrupt config): {e}");
                    }
                }
            }
        }
        let rc = host.run_daemon(&da.socket_path, da.duration_sec);
        cancel.store(true, Ordering::Release);
        if restore_handle.is_some_and(|handle| handle.join().is_err()) {
            eprintln!("rastra: daemon restore worker panicked");
            return 1;
        }
        if rc != BP_OK {
            emit!(err, "daemon exited with error code {rc}");
            return 1;
        }
        return 0;
    }

    let probe = ipc_send_raw(
        &da.socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if probe.ok {
        emit!(out, "Rastra daemon already running.");
        return 0;
    }
    let exe = host.current_exe_path();
    if da.no_restore {
        let mut spawn_args: Vec<&str> = vec!["daemon", "--foreground", "--no-restore"];
        if !da.socket_path.is_empty() {
            spawn_args.push("--socket");
            spawn_args.push(&da.socket_path);
        }
        if let Err(rc) = host.spawn_detached(&exe, &spawn_args) {
            emit!(
                err,
                "failed to launch Rastra daemon with --no-restore (code {rc})"
            );
            return 1;
        }
        let status_req = IpcRequest {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            ..IpcRequest::default()
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        for _ in 0..40 {
            let probe = ipc_send_raw(&da.socket_path, &status_req, host);
            if probe.ok {
                emit!(out, "Started Rastra daemon (--no-restore).");
                return 0;
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        emit!(
            err,
            "daemon spawned with --no-restore did not become ready within 2s"
        );
        return 1;
    }
    let rc = host.spawn_daemon(&exe, &da.socket_path);
    if rc != BP_OK {
        emit!(err, "failed to launch Rastra daemon (code {rc})");
        return 1;
    }
    emit!(out, "Started Rastra daemon.");
    0
}

fn cmd_next(
    na: &NextArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let caps = host.host_caps();
    if !has_cap(caps, BP_CAP_IPC_NATIVE) {
        emit!(
            err,
            "BP_ERR_UNSUPPORTED: native daemon IPC is not supported on this host"
        );
        return 1;
    }
    let cfg_path = env.config_path();
    let original = cli_try!(err, load_config_checked(&cfg_path));
    let disp_ids: Vec<String> = host
        .list_monitors()
        .into_iter()
        .map(|m| m.display_id)
        .collect();
    let mut cfg = migrate_config_display(original.clone(), &disp_ids);
    let candidates = collect_next_candidates(&cfg, na.shader_only);
    let Some(next_target) = pick_next_target(&cfg.active_id, &candidates) else {
        emit!(err, "no wallpapers available to cycle");
        return 1;
    };
    let disp = if !na.display_id.is_empty() {
        na.display_id.clone()
    } else {
        cfg.display_id.clone()
    };
    let mut fx_v2 = FxConfigV2::from(&cfg.fx);
    fx_v2.speed = clamp_shader_speed(cfg.shader_speed);
    let req = match prepare_apply_request_v2(
        1,
        &next_target,
        &disp,
        cfg.scale_mode,
        cfg.fps_limit,
        cfg.render_scale,
        cfg.shader_speed,
        cfg.volume,
        cfg.muted,
        cfg.pause_on_fullscreen,
        cfg.pause_on_battery,
        Some(&fx_v2),
        env,
    ) {
        Ok(r) => r,
        Err(e) => {
            emit!(err, "{}: {}", e.code, e.msg);
            return 1;
        }
    };
    let exe = host.current_exe_path();
    let resp = ipc_send_with_autospawn(&na.socket_path, &exe, &req, host);
    if !resp.ok {
        emit!(err, "next failed ({}): {}", resp.error_code, resp.error_msg);
        return 1;
    }
    let persisted = if req.mode == "scene" {
        absolutize_fs_path(&cli_try!(
            err,
            resolve_project_entry(&next_target).map_err(|e| e.msg)
        ))
    } else {
        absolutize_fs_path(&req.target)
    };
    cfg.active_id = persisted.clone();
    cfg.display_id = req.display.clone();
    if let Err(e) = save_config_checked(&cfg_path, &cfg, Some(&original)) {
        emit!(err, "config save failed: {e}");
        return 1;
    }
    emit!(out, "Switched to {persisted} on display {}", req.display);
    0
}

fn cmd_play_daemon(
    pa: &PlayArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let caps = host.host_caps();
    if !has_cap(caps, BP_CAP_IPC_NATIVE) {
        emit!(
            err,
            "BP_ERR_UNSUPPORTED: native daemon IPC is not supported on this host"
        );
        return 1;
    }
    let mons = host.list_monitors();
    let cfg_path = env.config_path();
    let original = cli_try!(err, load_config_checked(&cfg_path));
    let disp_ids: Vec<String> = mons.iter().map(|m| m.display_id.clone()).collect();
    let prev_cfg = migrate_config_display(original.clone(), &disp_ids);
    let disp = if pa.has_flag("--display")
        || pa.has_flag("--monitor")
        || pa.display_id != "all"
        || pa.monitor_idx >= 0
    {
        resolve_display_id(&pa.display_id, pa.monitor_idx, &mons)
    } else {
        prev_cfg.display_id.clone()
    };
    let scale_mode = if pa.has_flag("--scale") {
        pa.scale_mode
    } else {
        prev_cfg.scale_mode
    };
    let fps_limit = if pa.has_flag("--fps") {
        pa.fps_limit
    } else {
        prev_cfg.fps_limit
    };
    let render_scale = if pa.has_flag("--render-scale") {
        pa.render_scale
    } else {
        prev_cfg.render_scale
    };
    let shader_speed = if pa.has_flag("--speed") {
        pa.shader_speed
    } else {
        prev_cfg.shader_speed
    };
    let volume = if pa.has_flag("--volume") {
        pa.volume
    } else {
        prev_cfg.volume
    };
    let muted = if pa.has_flag("--muted") || pa.has_flag("--unmuted") {
        pa.muted
    } else {
        prev_cfg.muted
    };
    let pause_fs = if pa.has_flag("--no-pause-fullscreen") {
        pa.pause_fs
    } else {
        prev_cfg.pause_on_fullscreen
    };
    let pause_bat = if pa.has_flag("--no-pause-battery") {
        pa.pause_bat
    } else {
        prev_cfg.pause_on_battery
    };
    let mut effective_fx_v2 = FxConfigV2::from(&prev_cfg.fx);
    if pa.fx.any_set {
        effective_fx_v2 = pa.fx.patch_v2(effective_fx_v2);
    }
    effective_fx_v2.speed = clamp_shader_speed(shader_speed);
    let fx_opt = if fx_v2_is_active(&effective_fx_v2) || effective_fx_v2.base.split_enabled {
        Some(&effective_fx_v2)
    } else {
        None
    };
    let req = match prepare_apply_request_v2(
        1,
        &pa.target,
        &disp,
        scale_mode,
        fps_limit,
        render_scale,
        shader_speed,
        volume,
        muted,
        pause_fs,
        pause_bat,
        fx_opt,
        env,
    ) {
        Ok(r) => r,
        Err(e) => {
            emit!(err, "{}: {}", e.code, e.msg);
            return 1;
        }
    };
    let exe = host.current_exe_path();
    let resp = ipc_send_with_autospawn(&pa.socket_path, &exe, &req, host);
    if !resp.ok {
        emit!(
            err,
            "apply failed ({}): {}",
            resp.error_code,
            resp.error_msg
        );
        return 1;
    }
    let raw_persisted = if req.mode == "scene" {
        cli_try!(err, resolve_project_entry(&pa.target).map_err(|e| e.msg))
    } else {
        req.target.clone()
    };
    let persisted_target = absolutize_fs_path(&raw_persisted);
    emit!(
        out,
        "Applied {persisted_target} on display {} (render_scale={})",
        req.display,
        req.render_scale
    );
    let persisted_fx = PersistedFxConfig::from(&effective_fx_v2);
    let cfg = WallpaperConfig {
        active_id: persisted_target,
        monitor_index: -1,
        display_id: req.display,
        scale_mode: scale_mode_from_str(&req.scale),
        fps_limit: req.fps,
        render_scale: req.render_scale,
        shader_speed: clamp_shader_speed(shader_speed),
        volume: req.volume,
        muted: req.muted,
        pause_on_fullscreen: req.pause_fs,
        pause_on_battery: req.pause_bat,
        fx: persisted_fx,
        ..prev_cfg
    };
    if let Err(e) = save_config_checked(&cfg_path, &cfg, Some(&original)) {
        emit!(err, "config save failed: {e}");
        return 1;
    }
    0
}

fn cmd_play(
    pa: &PlayArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if pa.daemon {
        return cmd_play_daemon(pa, host, env, out, err);
    }
    if pa.fx.any_set || pa.has_flag("--render-scale") {
        if pa.duration_sec > 0 {
            emit!(
                err,
                "BP_ERR_INVALID_ARG: --fx and --render-scale require daemon mode (pass --daemon or omit --duration)"
            );
            return 1;
        }
        return cmd_play_daemon(pa, host, env, out, err);
    }

    let caps = host.host_caps();
    let mons = host.list_monitors();
    let monitor_idx = resolve_monitor_idx(&pa.display_id, pa.monitor_idx, &mons);

    if let Some(shader_id) = match_builtin_shader_id(&pa.target) {
        let rc = if has_cap(caps, BP_CAP_LIVE_SHADERS) {
            let payload = match compile_library_shader_for_os(
                shader_id,
                env.os_shader_tag(),
                pa.shader_speed,
            ) {
                Ok(p) => p,
                Err(e) => {
                    emit!(err, "shader compile failed: {e}");
                    return 1;
                }
            };
            let shader_src = shader_source_for_os(env.os_shader_tag(), &payload);
            host.run_shader(&RunShaderOpts {
                shader_src,
                params: &payload.params_bytes,
                monitor_idx,
                fps_limit: pa.fps_limit,
                pause_fs: pa.pause_fs,
                pause_bat: pa.pause_bat,
                duration_sec: pa.duration_sec,
            })
        } else {
            BP_ERR_UNSUPPORTED
        };
        if rc == BP_ERR_UNSUPPORTED {
            let pixels = match render_shader_cpu(shader_id, 1280, 720, 1.5) {
                Ok(p) => p,
                Err(e) => {
                    emit!(err, "CPU shader fallback failed: {e}");
                    return 1;
                }
            };
            let r2 = host.run_rgba_image(
                &pixels,
                1280,
                720,
                monitor_idx,
                pa.scale_mode.to_i32(),
                pa.duration_sec,
            );
            return u8::from(r2 != BP_OK);
        }
        return u8::from(rc != BP_OK);
    }

    let target = cli_try!(err, resolve_project_entry(&pa.target).map_err(|e| e.msg));
    let low = ascii_lower(&target);

    if is_scene_target(&target) {
        let mut daemon_pa = pa.clone();
        daemon_pa.target = target;
        daemon_pa.daemon = true;
        return cmd_play_daemon(&daemon_pa, host, env, out, err);
    }

    if low.ends_with(".wgsl") {
        let src = match read_to_string_capped(&target, MAX_JSON_FILE_BYTES) {
            Ok(s) => s,
            Err(e) => {
                emit!(err, "read wgsl failed: {e}");
                return 1;
            }
        };
        if !has_cap(caps, BP_CAP_LIVE_SHADERS) {
            emit!(
                err,
                "BP_ERR_UNSUPPORTED: live shaders are not supported on this host"
            );
            return 1;
        }
        let payload =
            match compile_custom_shader_for_os(&target, &src, env.os_shader_tag(), pa.shader_speed)
            {
                Ok(p) => p,
                Err(e) => {
                    emit!(err, "wgsl compile failed: {e}");
                    return 1;
                }
            };
        let shader_src = shader_source_for_os(env.os_shader_tag(), &payload);
        let rc = host.run_shader(&RunShaderOpts {
            shader_src,
            params: &payload.params_bytes,
            monitor_idx,
            fps_limit: pa.fps_limit,
            pause_fs: pa.pause_fs,
            pause_bat: pa.pause_bat,
            duration_sec: pa.duration_sec,
        });
        return u8::from(rc != BP_OK);
    }

    if low.ends_with(".html")
        || low.ends_with(".htm")
        || low.starts_with("http://")
        || low.starts_with("https://")
    {
        if let Err(e) = validate_web_target(&target) {
            emit!(err, "BP_ERR_INVALID_ARG: {e}");
            return 1;
        }
        if !has_cap(caps, BP_CAP_WEBVIEW) {
            emit!(
                err,
                "BP_ERR_UNSUPPORTED: WebView wallpapers are not supported on this host"
            );
            return 1;
        }
        let rc = host.run_web(&RunWebOpts {
            url_or_path: &target,
            props_json: "{}",
            monitor_idx,
            pause_fs: pa.pause_fs,
            pause_bat: pa.pause_bat,
            duration_sec: pa.duration_sec,
        });
        return u8::from(rc != BP_OK);
    }

    if low.ends_with(".mp4")
        || low.ends_with(".mov")
        || low.ends_with(".m4v")
        || low.ends_with(".webm")
        || low.ends_with(".mkv")
    {
        let rc = host.run_video(&RunVideoOpts {
            path: &target,
            monitor_idx,
            scale_mode: pa.scale_mode.to_i32(),
            volume: pa.volume,
            muted: pa.muted,
            pause_fs: pa.pause_fs,
            pause_bat: pa.pause_bat,
            duration_sec: pa.duration_sec,
        });
        return u8::from(rc != BP_OK);
    }

    if low.ends_with(".tex") {
        let data = match read_file_capped(&target, MAX_TEX_FILE_BYTES) {
            Ok(d) => d,
            Err(e) => {
                emit!(err, "read tex failed: {e}");
                return 1;
            }
        };
        let tf = match parse_tex(&data) {
            Ok(t) => t,
            Err(e) => {
                emit!(err, "tex parse failed: {}", e.msg);
                return 1;
            }
        };
        match decode_tex_primary(&tf) {
            Ok(DecodedTex::Rgba {
                width,
                height,
                pixels,
            }) => {
                let rc = host.run_rgba_image(
                    &pixels,
                    width as i32,
                    height as i32,
                    monitor_idx,
                    pa.scale_mode.to_i32(),
                    pa.duration_sec,
                );
                return u8::from(rc != BP_OK);
            }
            Ok(_) => {
                emit!(
                    err,
                    "tex contains embedded video or encoded image; unpack it first"
                );
                return 1;
            }
            Err(e) => {
                emit!(err, "tex decode failed: {}", e.msg);
                return 1;
            }
        }
    }

    if low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") {
        let img_bytes = match read_file_capped(&target, MAX_IMAGE_FILE_BYTES) {
            Ok(b) => b,
            Err(e) => {
                emit!(err, "image read failed: {e}");
                return 1;
            }
        };
        let img = match decode_image_rgba8_bounded(&img_bytes) {
            Ok(i) => i,
            Err(e) => {
                emit!(err, "image decode failed: {e}");
                return 1;
            }
        };
        let (w, h) = img.dimensions();
        let rc = host.run_rgba_image(
            img.as_raw(),
            w as i32,
            h as i32,
            monitor_idx,
            pa.scale_mode.to_i32(),
            pa.duration_sec,
        );
        return u8::from(rc != BP_OK);
    }

    emit!(err, "unsupported wallpaper target: {target}");
    1
}

fn cmd_stop(
    sa: &StopArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if sa.force {
        let lock_path = daemon_lock_path_for(env.os_tag, &env.home, &env.appdata);
        let (code, msg) = force_stop_from_lock(&lock_path, host);
        if code == 0 {
            emit!(out, "{msg}");
        } else {
            emit!(err, "{msg}");
        }
        return code;
    }
    let resp = ipc_send_raw(
        &sa.socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "stop".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if resp.ok {
        emit!(out, "Stopped Rastra daemon.");
        return 0;
    }
    if resp.error_code == "BP_ERR_IPC_DISCONNECT" {
        emit!(out, "No running Rastra daemon reachable over IPC.");
        return 0;
    }
    emit!(err, "stop failed ({}): {}", resp.error_code, resp.error_msg);
    1
}

fn cmd_status(
    socket_path: &str,
    host: &dyn WallpaperHost,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let resp = ipc_send_raw(
        socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if !resp.ok {
        emit!(
            err,
            "status failed ({}): {}",
            resp.error_code,
            resp.error_msg
        );
        return 1;
    }
    emit!(out, "{}", resp.data_json);
    0
}

fn cmd_metrics(
    socket_path: &str,
    host: &dyn WallpaperHost,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let resp = ipc_send_raw(
        socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "metrics".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if !resp.ok {
        emit!(
            err,
            "metrics failed ({}): {}",
            resp.error_code,
            resp.error_msg
        );
        return 1;
    }
    emit!(out, "{}", resp.data_json);
    0
}

fn cmd_pause(
    paused: bool,
    socket_path: &str,
    host: &dyn WallpaperHost,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let resp = ipc_send_raw(
        socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "pause".to_string(),
            paused,
            ..IpcRequest::default()
        },
        host,
    );
    if !resp.ok {
        emit!(
            err,
            "pause failed ({}): {}",
            resp.error_code,
            resp.error_msg
        );
        return 1;
    }
    emit!(out, "Daemon {}.", if paused { "paused" } else { "resumed" });
    0
}

fn macos_launchctl_bootout_best_effort(plist_path: &str) {
    let Ok(id_out) = Command::new("/usr/bin/id").arg("-u").output() else {
        return;
    };
    if !id_out.status.success() {
        return;
    }
    let uid = String::from_utf8_lossy(&id_out.stdout).trim().to_string();
    if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
        return;
    }
    match Command::new("/bin/launchctl")
        .args(["bootout", &format!("gui/{uid}"), plist_path])
        .output()
    {
        Ok(r) if r.status.success() => (),
        Ok(r) => eprintln!(
            "rastra: bootout failed: {}",
            String::from_utf8_lossy(&r.stderr)
        ),
        Err(e) => eprintln!("rastra: launchctl failed: {e}"),
    }
}

fn run_win_reg(system_root: &str, args: &[String]) -> Option<std::process::Output> {
    let reg_exe = win_resolve_reg_exe(system_root)?;
    let mut cmd = Command::new(reg_exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args(args)
        .output()
        .map_err(|e| eprintln!("rastra: reg.exe: {e}"))
        .ok()
}

fn cmd_autostart(
    action: AutostartAction,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if env.os_tag == 1 {
        if !macos_validate_home_dir(&env.home) {
            emit!(
                err,
                "autostart failed: HOME environment variable is missing or invalid"
            );
            return 1;
        }
        let plist_path = macos_launch_agent_path(&env.home);
        match action {
            AutostartAction::Enable => {
                let exe = host.current_exe_path();
                if !autostart_validate_exe_path(&exe) {
                    emit!(
                        err,
                        "autostart failed: could not resolve valid absolute Rastra executable path"
                    );
                    return 1;
                }
                match macos_autostart_enable_at(&plist_path, &exe) {
                    Ok(st) => {
                        emit!(out, "Autostart enabled: {} ({})", st.target, st.detail);
                        return 0;
                    }
                    Err(e) => {
                        emit!(err, "autostart enable failed ({}): {}", e.code, e.msg);
                        return 1;
                    }
                }
            }
            AutostartAction::Disable => {
                macos_launchctl_bootout_best_effort(&plist_path);
                match macos_autostart_disable_at(&plist_path) {
                    Ok(st) => {
                        emit!(out, "Autostart disabled: {} ({})", st.target, st.detail);
                        return 0;
                    }
                    Err(e) => {
                        emit!(err, "autostart disable failed ({}): {}", e.code, e.msg);
                        return 1;
                    }
                }
            }
            AutostartAction::Status => {
                let st = macos_autostart_status_at(&plist_path);
                let word = if st.enabled { "enabled" } else { "disabled" };
                emit!(out, "Autostart {word}: {} ({})", st.target, st.detail);
                return 0;
            }
        }
    }

    if env.os_tag == 2 {
        match action {
            AutostartAction::Enable => {
                let exe = host.current_exe_path();
                let args = match win_reg_add_args(&exe) {
                    Ok(a) => a,
                    Err(e) => {
                        emit!(err, "autostart enable failed ({}): {}", e.code, e.msg);
                        return 1;
                    }
                };
                let Some(res) = run_win_reg(&env.system_root, &args) else {
                    emit!(
                        err,
                        "autostart enable failed: could not execute %SystemRoot%\\System32\\reg.exe"
                    );
                    return 1;
                };
                if res.status.success() {
                    emit!(
                        out,
                        "Autostart enabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME}"
                    );
                    return 0;
                }
                emit!(
                    err,
                    "autostart enable failed via reg.exe: {}",
                    String::from_utf8_lossy(&res.stderr).trim()
                );
                return 1;
            }
            AutostartAction::Disable => {
                let Some(res) = run_win_reg(&env.system_root, &win_reg_delete_args()) else {
                    emit!(
                        err,
                        "autostart disable failed: could not execute %SystemRoot%\\System32\\reg.exe"
                    );
                    return 1;
                };
                if res.status.success() {
                    emit!(
                        out,
                        "Autostart disabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME}"
                    );
                    return 0;
                }
                let parent_q = run_win_reg(&env.system_root, &win_reg_query_run_key_args());
                let val_q = run_win_reg(&env.system_root, &win_reg_query_args());
                if parent_q.is_some_and(|p| p.status.success())
                    && val_q.is_some_and(|v| !v.status.success())
                {
                    emit!(
                        out,
                        "Autostart already disabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME}"
                    );
                    return 0;
                }
                emit!(
                    err,
                    "autostart disable failed via reg.exe: {}",
                    String::from_utf8_lossy(&res.stderr).trim()
                );
                return 1;
            }
            AutostartAction::Status => {
                let Some(res) = run_win_reg(&env.system_root, &win_reg_query_args()) else {
                    emit!(
                        err,
                        "autostart status failed: could not execute %SystemRoot%\\System32\\reg.exe"
                    );
                    return 1;
                };
                if res.status.success() {
                    let stdout_s = String::from_utf8_lossy(&res.stdout);
                    if let Some(val) = win_parse_run_query_output(&stdout_s, WINDOWS_RUN_VALUE_NAME)
                    {
                        emit!(
                            out,
                            "Autostart enabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME} -> {val}"
                        );
                    } else {
                        emit!(
                            out,
                            "Autostart disabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME}"
                        );
                    }
                    return 0;
                }
                if run_win_reg(&env.system_root, &win_reg_query_run_key_args())
                    .is_some_and(|p| p.status.success())
                {
                    emit!(
                        out,
                        "Autostart disabled: {WINDOWS_RUN_REG_KEY}\\{WINDOWS_RUN_VALUE_NAME}"
                    );
                    return 0;
                }
                emit!(
                    err,
                    "autostart status failed via reg.exe: {}",
                    String::from_utf8_lossy(&res.stderr).trim()
                );
                return 1;
            }
        }
    }

    emit!(
        err,
        "BP_ERR_UNSUPPORTED: autostart is supported on macOS and Windows 11"
    );
    1
}

fn cmd_video(
    args: crate::cli::VideoArgs,
    env: &AppEnv,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let path = Path::new(&args.path);
    if let Some(license) = args.license {
        let submission = bp_core::video_submission::Submission::validate(
            path,
            args.title.as_deref().unwrap_or_default(),
            &license,
            args.author.as_deref(),
            args.tags.as_deref(),
        )?;
        let dir = Path::new(args.out_dir.as_deref().unwrap_or("."));
        submission.write_to(dir)?;
        let url = submission.issue_url();
        if args.json {
            writeln!(
                out,
                "{}",
                serde_json::json!({"submission":submission,"poster_status":"unsupported","issue_url":url})
            )?;
        } else {
            writeln!(
                out,
                "Wrote submission.json. Poster extraction unsupported by host.\n{url}"
            )?;
        }
    } else {
        let config = env.config_path();
        let original = load_config_checked(&config)?;
        let mut cfg = original.clone();
        let video = cfg.register_local_video(path, args.title.as_deref())?;
        save_config_checked(&config, &cfg, Some(&original))?;
        if args.json {
            writeln!(
                out,
                "{}",
                serde_json::json!({"video":video,"poster_status":"unsupported","count":cfg.local_videos.len()})
            )?;
        } else {
            writeln!(
                out,
                "Imported {} ({} bytes, {}). Poster extraction unsupported by host.",
                video.title, video.file_size_bytes, video.id
            )?;
        }
    }
    Ok(())
}

fn decode_depth_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Download, SHA-256 verify, and atomically commit the optional `Depth-Anything-V2-Small` model.
/// Shared by both `rastra depth-model install` and the Studio `INSTALL` UI button.
pub(crate) fn install_depth_model_verified(
    cache_root: &Path,
    host: &dyn WallpaperHost,
) -> Result<DepthModelStatus, String> {
    let _ = cleanup_stale_downloading_marker(cache_root);
    let current = model_status(cache_root);
    if current.is_ready() {
        return Ok(current);
    }
    if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    let manifest = DepthModelManifest::default_manifest();
    let expected = decode_depth_sha256_hex(&manifest.sha256)
        .ok_or_else(|| "invalid depth model manifest sha256".to_string())?;
    let dir = model_dir(cache_root);
    fs::create_dir_all(&dir).map_err(|e| format!("create depth model dir failed: {e}"))?;
    if let Err(e) = set_downloading_marker(cache_root, 10) {
        eprintln!("rastra: failed to write depth download marker: {e}");
    }
    let staged = dir.join(format!("{}.{}.part", manifest.filename, std::process::id()));
    let staged_str = staged.to_string_lossy().into_owned();
    let dl = host.http_download_ex(
        &manifest.download_url,
        &staged_str,
        DEPTH_MODEL_MAX_BYTES,
        180_000,
        Some(&expected),
        &[],
    );
    let res = match dl {
        Ok(info) if info.err_code == BP_OK && (info.http_status == 0 || info.http_status == 200) => {
            if let Err(e) = set_downloading_marker(cache_root, 95) {
                eprintln!("rastra: failed to update depth download marker: {e}");
            }
            commit_verified_model(cache_root, &staged, &manifest.sha256, &manifest.download_url)
        }
        Ok(info) => Err(format!(
            "depth model download failed (HTTP {}, code {})",
            info.http_status, info.err_code
        )),
        Err(code) => Err(format!(
            "depth model download failed ({})",
            bp_err_code_str(code)
        )),
    };
    if res.is_err() {
        clear_downloading_marker(cache_root);
        if let Err(e) = fs::remove_file(&staged)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to clean staged depth model {}: {e}", staged.display());
        }
    }
    res
}

fn cmd_depth_model(
    da: &DepthModelArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let cache_root = Path::new(&env.catalog_cache_dir()).to_path_buf();
    match da.action {
        DepthModelAction::Status => {
            let st = model_status(&cache_root);
            if da.json {
                emit!(out, "{}", status_to_json(&st, &cache_root));
            } else {
                match &st {
                    DepthModelStatus::NotInstalled => {
                        emit!(
                            out,
                            "depth-model: not_installed (run `rastra depth-model install` to fetch ~47 MiB Depth-Anything-V2-Small)"
                        );
                    }
                    DepthModelStatus::Downloading { progress_pct } => {
                        emit!(out, "depth-model: downloading ({progress_pct}%)");
                    }
                    DepthModelStatus::Ready {
                        model_path,
                        bytes,
                        backend,
                        ..
                    } => {
                        emit!(
                            out,
                            "depth-model: ready ({bytes} bytes, backend={backend}, path={})",
                            model_path.display()
                        );
                    }
                    DepthModelStatus::Error { message } => {
                        emit!(out, "depth-model: error ({message})");
                    }
                }
            }
            0
        }
        DepthModelAction::Install => match install_depth_model_verified(&cache_root, host) {
            Ok(st) => {
                if da.json {
                    emit!(out, "{}", status_to_json(&st, &cache_root));
                } else if let DepthModelStatus::Ready {
                    model_path,
                    bytes,
                    backend,
                    ..
                } = st
                {
                    emit!(
                        out,
                        "Installed depth-anything-v2-small ({bytes} bytes, backend={backend}) -> {}",
                        model_path.display()
                    );
                }
                0
            }
            Err(e) => {
                if da.json {
                    let st = DepthModelStatus::Error { message: e.clone() };
                    emit!(out, "{}", status_to_json(&st, &cache_root));
                } else {
                    emit!(err, "rastra depth-model install failed: {e}");
                }
                1
            }
        },
        DepthModelAction::Remove => match remove_model(&cache_root) {
            Ok(removed) => {
                let st = model_status(&cache_root);
                if da.json {
                    emit!(out, "{}", status_to_json(&st, &cache_root));
                } else if removed {
                    emit!(out, "Removed depth-anything-v2-small model cache.");
                } else {
                    emit!(out, "Depth model was not installed.");
                }
                0
            }
            Err(e) => {
                emit!(err, "rastra depth-model remove failed: {e}");
                1
            }
        },
    }
}

/// Dispatch parsed CLI arguments against `host` and `env`.
pub fn dispatch_cli(
    args: &[String],
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match parse_cli(args) {
        CliCmd::Gui(ga) => crate::gui::run_gui(&ga, host, env, out, err),
        CliCmd::Version => {
            emit!(out, "rastra {} (Rust + naga + clay.h)", bp_core::VERSION);
            0
        }
        CliCmd::Help => print_help(out),
        CliCmd::Usage(usage) => {
            emit!(out, "{usage}");
            0
        }
        CliCmd::ImportVideo(args) | CliCmd::SubmitVideo(args) => {
            cli_try!(err, cmd_video(args, env, out));
            0
        }
        CliCmd::ShaderQa { dir, json } => {
            cli_try!(
                err,
                crate::selftest::shader_qa(dir.as_deref(), json, host, env, out)
            );
            0
        }
        CliCmd::FxQa(fa) => crate::fx_qa::run_fx_qa(&fa, host, env, out, err),
        CliCmd::Resize(dir) => {
            cli_try!(err, crate::selftest::resize(&dir, host, env, out, err));
            0
        }
        CliCmd::Doctor => cmd_doctor(host, out),
        CliCmd::Shaders => cmd_shaders(out),
        CliCmd::Monitors => cmd_monitors(host, out),
        CliCmd::Scan { dir } => cmd_scan(&dir, env, out),
        CliCmd::Catalog(ca) => cmd_catalog(&ca, host, env, out, err),
        CliCmd::Cache(ca) => cmd_cache(&ca, env, out, err),
        CliCmd::DepthModel(da) => cmd_depth_model(&da, host, env, out, err),
        CliCmd::Import { target, out_path } => {
            cmd_import(&target, out_path.as_deref(), env, out, err)
        }
        CliCmd::Inspect { path } => cmd_inspect(&path, out, err),
        CliCmd::Unpack {
            pkg_path,
            out_dir,
            decode_tex,
        } => cmd_unpack(&pkg_path, &out_dir, decode_tex, out, err),
        CliCmd::Daemon(da) => cmd_daemon(&da, host, env, out, err),
        CliCmd::Next(na) => cmd_next(&na, host, env, out, err),
        CliCmd::Play(pa) => cmd_play(&pa, host, env, out, err),
        CliCmd::Stop(sa) => cmd_stop(&sa, host, env, out, err),
        CliCmd::Status { socket_path } => cmd_status(&socket_path, host, out, err),
        CliCmd::Metrics { socket_path } => cmd_metrics(&socket_path, host, out, err),
        CliCmd::Pause {
            paused,
            socket_path,
        } => cmd_pause(paused, &socket_path, host, out, err),
        CliCmd::Autostart(action) => cmd_autostart(action, host, env, out, err),
        CliCmd::SmokeRender(sa) => cmd_smoke_render(&sa, host, env, out, err),
        CliCmd::FxIpc(fa) => cmd_fx_ipc(&fa, host, env, out, err),
        CliCmd::Error(msg) => {
            emit!(err, "{msg}");
            2
        }
    }
}

#[cfg(test)]
mod restore_tests {
    use super::{ipc_send_with_autospawn, restore_owner_matches};
    use bp_core::ipc::IpcRequest;
    use bp_host::{
        BP_CAP_IPC_NATIVE, BP_ERR_NOT_FOUND, BP_ERR_UNSUPPORTED, BpErr, MonitorInfo,
        RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts, WallpaperHost,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn restore_requires_successful_status_from_this_process() {
        let valid = r#"{"v":1,"id":2,"ok":true,"data":{"pid":42}}"#;
        assert!(restore_owner_matches(valid, 2, 42));
        assert!(!restore_owner_matches(valid, 2, 43));
        assert!(!restore_owner_matches(valid, 3, 42));
        for reply in [
            "",
            "not JSON",
            r#"{"v":1,"id":2,"ok":true,"data":{}}"#,
            r#"{"v":1,"id":2,"ok":true,"data":{"pid":"42"}}"#,
            r#"{"v":1,"id":2,"ok":false,"data":{"pid":42},"error":{"code":"BP_ERR_IPC_BUSY"}}"#,
        ] {
            assert!(!restore_owner_matches(reply, 2, 42));
        }
    }

    #[test]
    fn ipc_autospawns_daemon_on_bp_err_not_found() {
        struct NotFoundThenReadyHost {
            spawned: AtomicBool,
            spawn_calls: AtomicUsize,
        }
        impl WallpaperHost for NotFoundThenReadyHost {
            fn host_caps(&self) -> u64 { BP_CAP_IPC_NATIVE }
            fn platform_os(&self) -> i32 { 2 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { "/bin/rastra".into() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> {
                if !self.spawned.load(Ordering::SeqCst) {
                    Err(BP_ERR_NOT_FOUND)
                } else {
                    Ok(r#"{"v":1,"id":7,"ok":true,"data":{}}"#.into())
                }
            }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> {
                self.spawn_calls.fetch_add(1, Ordering::SeqCst);
                self.spawned.store(true, Ordering::SeqCst);
                Ok(4242)
            }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
        }

        let host = NotFoundThenReadyHost {
            spawned: AtomicBool::new(false),
            spawn_calls: AtomicUsize::new(0),
        };
        let req = IpcRequest {
            v: 1,
            id: 7,
            cmd: "apply".into(),
            target: "shader:aurora".into(),
            ..IpcRequest::default()
        };
        let resp = ipc_send_with_autospawn("", "/bin/rastra", &req, &host);
        assert!(resp.ok, "expected apply to succeed after auto-spawn on BP_ERR_NOT_FOUND: {resp:?}");
        assert_eq!(host.spawn_calls.load(Ordering::SeqCst), 1);
    }

    #[cfg(unix)]
    #[test]
    fn import_single_file_rejects_posix_backslash_traversal_stem() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_import_trav_{}_{}",
            std::process::id(),
            super::unix_now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src_path = dir.join(r"..\..\evil.wgsl");
        let wgsl = bp_core::shader::builtin_wgsl_source("aurora").unwrap();
        std::fs::write(&src_path, wgsl).unwrap();

        let env = super::AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let mut out = Vec::new();
        let mut err = Vec::new();
        let rc = super::import_single_file(
            src_path.to_str().unwrap(),
            None,
            &env,
            &mut out,
            &mut err,
        );
        assert_eq!(rc, 1, "traversal filename stem must be rejected");
        let err_s = String::from_utf8_lossy(&err);
        assert!(
            err_s.contains("invalid shader import filename stem")
                || err_s.contains("unsafe shader import filename stem"),
            "unexpected error: {err_s}"
        );
        assert!(!dir.join(".config").join("evil.wgsl").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_shader_import_stem_rejects_traversal_and_separators() {
        for bad in [
            "",
            ".",
            "..",
            r"..\..\evil",
            "../evil",
            "sub/evil",
            r"sub\evil",
            "C:evil",
            "bad\0name",
            "bad\x07name",
        ] {
            assert!(
                super::validate_shader_import_stem(bad).is_err(),
                "expected stem {bad:?} to be rejected"
            );
        }
        assert_eq!(
            super::validate_shader_import_stem("clean_shader").as_deref(),
            Ok("clean_shader.wgsl")
        );
    }

    #[test]
    fn force_stop_from_lock_treats_empty_lock_as_clean_exit_0() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_empty_lock_{}_{}",
            std::process::id(),
            super::unix_now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("daemon.lock");
        std::fs::write(&lock, "").unwrap();
        let host = bp_host::MockHost::default();
        let (rc, msg) = super::force_stop_from_lock(lock.to_str().unwrap(), &host);
        assert_eq!(rc, 0, "empty daemon.lock must return exit 0, got: {msg}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_abs_target_path_rejects_drive_relative_and_non_alpha_drive() {
        assert!(super::is_abs_target_path("/usr/bin/a"));
        assert!(super::is_abs_target_path(r"\\server\share\a.mp4"));
        assert!(super::is_abs_target_path(r"C:\Users\a.mp4"));
        assert!(super::is_abs_target_path("D:/media/a.mp4"));
        assert!(!super::is_abs_target_path(r"\drive_relative\a.mp4"));
        assert!(!super::is_abs_target_path("1:/not_a_drive.mp4"));
    }
}
