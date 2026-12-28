//! Persisted `WallpaperConfig`, `PersistedFxConfig`, config path helpers, and pause policy.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::binary::{
    MAX_JSON_FILE_BYTES, ascii_lower, join_path_style, rename_replace_retry, win_retry,
};

/// How a wallpaper scales onto a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScaleMode {
    #[default]
    Fill,
    Fit,
    Stretch,
}

impl<'de> Deserialize<'de> for ScaleMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(scale_mode_from_str(&raw))
    }
}

impl ScaleMode {
    pub fn to_i32(self) -> i32 {
        match self {
            Self::Fill => 0,
            Self::Fit => 1,
            Self::Stretch => 2,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Fit => "fit",
            Self::Stretch => "stretch",
        }
    }
}

pub fn scale_mode_from_str(s: &str) -> ScaleMode {
    match ascii_lower(s.trim()).as_str() {
        "fit" => ScaleMode::Fit,
        "stretch" => ScaleMode::Stretch,
        _ => ScaleMode::Fill,
    }
}

/// Persisted Real-Time GPU Effects Studio configuration (`ADR-0004`/`ADR-0006`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedFxConfig {
    pub mode: String,
    pub density: f32,
    pub scale: f32,
    pub bayer_size: i32,
    pub palette: String,
    pub crt: f32,
    pub chromatic: f32,
    pub grain: f32,
    pub bloom: f32,
    pub glitch: f32,
    pub split_enabled: bool,
    pub split_pos: f32,
    pub color_mix: f32,
    pub contrast: f32,
    pub tint_r: f32,
    pub tint_g: f32,
    pub tint_b: f32,
    pub motion: f32,
    pub param_a: f32,
    pub param_b: f32,
    pub param_c: f32,
}

impl Default for PersistedFxConfig {
    fn default() -> Self {
        Self {
            mode: "none".to_string(),
            density: 64.0,
            scale: 0.75,
            bayer_size: 4,
            palette: "original".to_string(),
            crt: 0.0,
            chromatic: 0.0,
            grain: 0.0,
            bloom: 0.0,
            glitch: 0.0,
            split_enabled: false,
            split_pos: 0.5,
            color_mix: 0.85,
            contrast: 1.0,
            tint_r: 1.0,
            tint_g: 1.0,
            tint_b: 1.0,
            motion: 0.0,
            param_a: 0.5,
            param_b: 0.5,
            param_c: 0.5,
        }
    }
}

/// Optional user secret string stored in config (always redacted in `Debug` output).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RedactedSecret(pub String);

impl std::fmt::Debug for RedactedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_empty() {
            f.write_str("\"\"")
        } else {
            f.write_str("\"<redacted>\"")
        }
    }
}

impl RedactedSecret {
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    pub fn as_opt_str(&self) -> Option<&str> {
        let trimmed = self.0.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalVideoEntry {
    pub id: String,
    pub title: String,
    pub path: String,
    pub poster_path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub file_size_bytes: u64,
    pub sha256: String,
    pub added_unix_sec: u64,
}

impl WallpaperConfig {
    fn register_local_video_with_info(
        &mut self,
        canonical: std::path::PathBuf,
        info: crate::video_submission::VideoInfo,
        title: Option<&str>,
    ) -> io::Result<LocalVideoEntry> {
        let raw_path = canonical
            .to_str()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "expected UTF-8 path"))?;
        let normalized_path;
        let path = if let Some(unc) = raw_path.strip_prefix(r"\\?\UNC\") {
            normalized_path = format!(r"\\{unc}");
            normalized_path.as_str()
        } else if let Some(stripped) = raw_path.strip_prefix(r"\\?\") {
            stripped
        } else {
            raw_path
        };
        let existing = self.local_videos.iter().find(|e| e.sha256 == info.sha256);
        let title = title
            .or_else(|| existing.map(|e| e.title.as_str()))
            .or_else(|| canonical.file_stem()?.to_str())
            .unwrap_or_default()
            .trim();
        if title.is_empty()
            || title.len() > 256
            || title.chars().any(char::is_control)
            || path.chars().any(char::is_control)
        {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid local video title or path",
            ));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let entry = LocalVideoEntry {
            id: format!("video:{}", info.sha256),
            title: title.into(),
            path: path.into(),
            poster_path: existing.and_then(|e| e.poster_path.clone()),
            width: info.width,
            height: info.height,
            duration_ms: info.duration_ms,
            file_size_bytes: info.file_size_bytes,
            sha256: info.sha256,
            added_unix_sec: existing.map_or(now, |e| e.added_unix_sec),
        };
        self.local_videos
            .retain(|e| e.path != path && e.sha256 != entry.sha256);
        self.local_videos.push(entry.clone());
        Ok(entry)
    }

    pub fn register_local_video(
        &mut self,
        path: &Path,
        title: Option<&str>,
    ) -> io::Result<LocalVideoEntry> {
        let (canonical, info) = crate::video_submission::inspect_video(path)?;
        self.register_local_video_with_info(canonical, info, title)
    }

    /// Register a local library video (up to 4 GiB) using a fast non-blocking fingerprint
    /// so importing large 4K loops from GUI never rejects or stalls the UI thread.
    pub fn register_local_video_fast(
        &mut self,
        path: &Path,
        title: Option<&str>,
    ) -> io::Result<LocalVideoEntry> {
        let (canonical, info) = crate::video_submission::inspect_local_video_fast(path)?;
        self.register_local_video_with_info(canonical, info, title)
    }

    /// Keep unavailable entries on permission errors instead of losing the library.
    pub fn prune_missing_local_videos(&mut self) -> io::Result<usize> {
        let mut missing = Vec::new();
        for (i, e) in self.local_videos.iter().enumerate() {
            match fs::metadata(&e.path) {
                Ok(m) if m.is_file() => continue,
                Ok(_) => (),
                Err(err) if err.kind() == ErrorKind::NotFound => (),
                Err(err) => return Err(err),
            }
            missing.push(i);
        }
        let count = missing.len();
        for i in missing.into_iter().rev() {
            self.local_videos.remove(i);
        }
        Ok(count)
    }
}

/// Persisted Rastra user configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperConfig {
    pub active_id: String,
    pub monitor_index: i32,
    pub display_id: String,
    pub scale_mode: ScaleMode,
    pub fps_limit: i32,
    pub render_scale: f32,
    pub shader_speed: f32,
    pub volume: i32,
    pub muted: bool,
    pub pause_on_fullscreen: bool,
    pub pause_on_battery: bool,
    #[serde(default)]
    pub local_videos: Vec<LocalVideoEntry>,
    pub custom_dirs: Vec<String>,
    pub theme_id: String,
    pub theme_auto_adapt: bool,
    #[serde(default)]
    pub konachan_enabled: bool,
    #[serde(default, skip_serializing_if = "RedactedSecret::is_empty")]
    pub wallhaven_api_key: RedactedSecret,
    #[serde(default, skip_serializing_if = "RedactedSecret::is_empty")]
    pub alphacoders_api_key: RedactedSecret,
    pub fx: PersistedFxConfig,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            active_id: "shader:aurora".to_string(),
            monitor_index: -1,
            display_id: "all".to_string(),
            scale_mode: ScaleMode::Fill,
            fps_limit: 60,
            render_scale: 1.0,
            shader_speed: 1.0,
            volume: 50,
            muted: true,
            pause_on_fullscreen: true,
            pause_on_battery: true,
            local_videos: Vec::new(),
            custom_dirs: Vec::new(),
            theme_id: "twilight_slate".to_string(),
            theme_auto_adapt: false,
            konachan_enabled: false,
            wallhaven_api_key: RedactedSecret::default(),
            alphacoders_api_key: RedactedSecret::default(),
            fx: PersistedFxConfig::default(),
        }
    }
}

/// Return the config file path for the given OS tag (`1 = MacOs`, `2 = Windows`, `0 = Linux`).
pub fn config_path_for(os_tag: u8, home: &str, appdata: &str) -> String {
    if os_tag == 2 && !appdata.is_empty() {
        return join_path_style(appdata, "Rastra/config.json");
    }
    if os_tag == 2 {
        return join_path_style(home, "AppData/Roaming/Rastra/config.json");
    }
    join_path_style(home, ".config/rastra/config.json")
}

/// Return the PID file path for tracking the running wallpaper daemon.
pub fn pid_path_for(os_tag: u8, home: &str, appdata: &str) -> String {
    if os_tag == 2 && !appdata.is_empty() {
        return join_path_style(appdata, "Rastra/daemon.pid");
    }
    if os_tag == 2 {
        return join_path_style(home, "AppData/Roaming/Rastra/daemon.pid");
    }
    join_path_style(home, ".config/rastra/daemon.pid")
}

/// Resolve a legacy monitor index against the current stable display IDs.
/// New configs already carrying a non-default `display_id` are left unchanged.
pub fn migrate_config_display<T: AsRef<str>>(
    cfg: WallpaperConfig,
    display_ids: &[T],
) -> WallpaperConfig {
    let mut out = cfg;
    if out.display_id == "all" && out.monitor_index >= 0 {
        let idx = out.monitor_index as usize;
        if let Some(id) = display_ids.get(idx) {
            out.display_id = id.as_ref().to_string();
        }
    }
    out
}

/// Return the backup config file path paired with `path`.
pub fn config_backup_path(path: &str) -> String {
    format!("{path}.bak")
}

fn open_read_retry(path: &str) -> io::Result<File> {
    win_retry(|| File::open(path))
}

fn symlink_metadata_retry(path: &str) -> io::Result<fs::Metadata> {
    win_retry(|| fs::symlink_metadata(path))
}

pub fn load_config_checked(path: &str) -> io::Result<WallpaperConfig> {
    match symlink_metadata_retry(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(WallpaperConfig::default()),
        Err(e) => {
            return Err(io::Error::new(
                e.kind(),
                format!("cannot stat config {path}: {e}"),
            ));
        }
        Ok(m) if m.is_dir() => {
            return Err(io::Error::new(
                ErrorKind::IsADirectory,
                format!("config path is a directory: {path}"),
            ));
        }
        Ok(m) if !m.is_file() => {
            return Err(io::Error::other(format!(
                "expected a regular config file: {path}"
            )));
        }
        Ok(_) => (),
    }
    let mut bytes = Vec::new();
    open_read_retry(path)
        .map_err(|e| io::Error::new(e.kind(), format!("cannot open config {path}: {e}")))?
        .take(MAX_JSON_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_JSON_FILE_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("config {path} exceeds 4 MiB"),
        ));
    }
    let mut cfg: WallpaperConfig = serde_json::from_slice(&bytes).map_err(|e| {
        let bak = config_backup_path(path);
        let hint = if Path::new(&bak).is_file() {
            format!(" (backup available at {bak})")
        } else {
            String::new()
        };
        io::Error::new(
            ErrorKind::InvalidData,
            format!("cannot parse config {path}: {e}{hint}"),
        )
    })?;
    cfg.fps_limit = if cfg.fps_limit <= 0 {
        60
    } else {
        cfg.fps_limit.clamp(15, 120)
    };
    cfg.render_scale = cfg.render_scale.clamp(0.5, 1.0);
    cfg.shader_speed = cfg.shader_speed.clamp(0.25, 2.0);
    cfg.volume = cfg.volume.clamp(0, 100);
    cfg.fx = PersistedFxConfig::from(&crate::effects::FxConfigV2::from(&cfg.fx));
    Ok(cfg)
}

/// Legacy read-only callers can still display defaults (or recover from `.bak`).
/// Never saves over a corrupt config file.
pub fn load_config(path: &str) -> WallpaperConfig {
    match load_config_checked(path) {
        Ok(cfg) => cfg,
        Err(e) => {
            if e.kind() == ErrorKind::InvalidData {
                let bak = config_backup_path(path);
                if Path::new(&bak).is_file() {
                    match load_config_checked(&bak) {
                        Ok(recovered) => {
                            eprintln!(
                                "rastra: {e}; recovered last known-good config from {bak}"
                            );
                            return recovered;
                        }
                        Err(bak_err) => {
                            eprintln!(
                                "rastra: {e}; backup recovery also failed ({bak_err})"
                            );
                            return WallpaperConfig::default();
                        }
                    }
                }
            }
            eprintln!("rastra: cannot read config {path}: {e}");
            WallpaperConfig::default()
        }
    }
}

pub fn save_config(path: &str, cfg: &WallpaperConfig) -> io::Result<()> {
    save_config_checked(path, cfg, None)
}

fn validate_config_finite(cfg: &WallpaperConfig) -> io::Result<()> {
    let fx = &cfg.fx;
    let floats = [
        cfg.render_scale,
        cfg.shader_speed,
        fx.density,
        fx.scale,
        fx.crt,
        fx.chromatic,
        fx.grain,
        fx.bloom,
        fx.glitch,
        fx.split_pos,
        fx.color_mix,
        fx.contrast,
        fx.tint_r,
        fx.tint_g,
        fx.tint_b,
        fx.motion,
        fx.param_a,
        fx.param_b,
        fx.param_c,
    ];
    if floats.iter().any(|v| !v.is_finite()) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "config contains non-finite float",
        ));
    }
    Ok(())
}

fn atomic_write_0600(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let mut tmp = std::path::PathBuf::new();
    let mut file_opt = None;
    for _ in 0..64 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut tmp_name = dest.as_os_str().to_owned();
        tmp_name.push(format!(".{}.{seq}.tmp", std::process::id()));
        tmp = std::path::PathBuf::from(tmp_name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&tmp) {
            Ok(f) => {
                file_opt = Some(f);
                break;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(io::Error::new(
                    e.kind(),
                    format!("cannot create config temp file: {e}"),
                ));
            }
        }
    }
    let mut file = file_opt.ok_or_else(|| {
        io::Error::new(
            ErrorKind::AlreadyExists,
            "exhausted unique config temp file names",
        )
    })?;

    let write_res = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        rename_replace_retry(&tmp, dest)?;
        #[cfg(not(windows))]
        {
            if let Some(parent) = dest.parent()
                && !parent.as_os_str().is_empty()
                && let Ok(dir) = File::open(parent)
                && let Err(e) = dir.sync_all()
            {
                eprintln!("rastra: config parent dir sync failed: {e}");
            }
        }
        Ok(())
    })();
    if write_res.is_err()
        && let Err(e) = fs::remove_file(&tmp)
        && e.kind() != ErrorKind::NotFound
    {
        eprintln!("rastra: config cleanup failed: {e}");
    }
    write_res
}

/// Synchronize config writes using a cross-platform OS advisory lock (`File::lock`: `flock` on
/// Unix, `LockFileEx` on Windows) plus an in-process mutex, then atomically stage to a unique
/// temp file and rename over `path`. Automatically recovers if an earlier process crashed.
#[allow(clippy::incompatible_msrv)] // File::lock/unlock stabilized in Rust 1.89; workspace uses rustc 1.95+ with zero unsafe.
pub fn save_config_checked(
    path: &str,
    cfg: &WallpaperConfig,
    expected: Option<&WallpaperConfig>,
) -> io::Result<()> {
    use std::sync::{Mutex, OnceLock};

    validate_config_finite(cfg)?;

    let dest = Path::new(path);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    static IN_PROCESS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _in_proc_guard = IN_PROCESS_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let mut lock_name = dest.as_os_str().to_owned();
    lock_name.push(".lock");
    let lock_path = Path::new(&lock_name);
    let mut lock_opts = OpenOptions::new();
    lock_opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        lock_opts.mode(0o600);
    }
    let lock_file = win_retry(|| lock_opts.open(lock_path))
        .map_err(|e| io::Error::new(e.kind(), format!("cannot open config lock file: {e}")))?;
    lock_file
        .lock()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot lock config file: {e}")))?;

    let result = (|| {
        let current = load_config_checked(path)?;
        if expected.is_some_and(|c| *c != current) {
            return Err(io::Error::other("config changed, retry the operation"));
        }
        let bytes = serde_json::to_vec(cfg)?;
        if bytes.len() as u64 > MAX_JSON_FILE_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "config exceeds 4 MiB",
            ));
        }

        // Preserve the previous known-good config in `<path>.bak` before atomic replacement.
        if dest.is_file()
            && let Ok(prev_bytes) = serde_json::to_vec(&current)
            && prev_bytes.len() as u64 <= MAX_JSON_FILE_BYTES
        {
            let bak = config_backup_path(path);
            if let Err(e) = atomic_write_0600(Path::new(&bak), &prev_bytes) {
                eprintln!("rastra: config backup {bak} failed: {e}");
            }
        }

        atomic_write_0600(dest, &bytes)
    })();

    if let Err(e) = lock_file.unlock() {
        eprintln!("rastra: config unlock failed: {e}");
    }
    result
}

/// Return whether wallpaper playback should pause under the current system conditions.
pub fn should_pause(
    cfg: &WallpaperConfig,
    is_fullscreen: bool,
    on_battery: bool,
    low_power: bool,
) -> bool {
    if cfg.pause_on_fullscreen && is_fullscreen {
        return true;
    }
    if cfg.pause_on_battery && (on_battery || low_power) {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::join_path_style;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!("bp_core_cfg_{tag}_{}", std::process::id()));
            if p.exists() {
                std::fs::remove_dir_all(&p).expect("clean stale temp dir");
            }
            std::fs::create_dir_all(&p).expect("create temp dir");
            Self(p)
        }

        fn path(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            if self.0.exists()
                && let Err(e) = std::fs::remove_dir_all(&self.0)
            {
                eprintln!("temp cleanup failed: {e}");
            }
        }
    }

    #[test]
    fn wallpaper_config_defaults_match_legacy_and_fx_defaults() {
        let c = WallpaperConfig::default();
        assert_eq!(c.active_id, "shader:aurora");
        assert_eq!(c.monitor_index, -1);
        assert_eq!(c.display_id, "all");
        assert_eq!(c.scale_mode, ScaleMode::Fill);
        assert_eq!(c.fps_limit, 60);
        assert_eq!(c.render_scale, 1.0);
        assert_eq!(c.shader_speed, 1.0);
        assert_eq!(c.volume, 50);
        assert!(c.muted);
        assert!(c.pause_on_fullscreen);
        assert!(c.pause_on_battery);
        assert!(c.custom_dirs.is_empty());
        assert_eq!(c.theme_id, "twilight_slate");
        assert!(!c.theme_auto_adapt);
        assert!(!c.konachan_enabled);
        let f = &c.fx;
        assert_eq!(f.mode, "none");
        assert_eq!(f.density, 64.0);
        assert_eq!(f.scale, 0.75);
        assert_eq!(f.bayer_size, 4);
        assert_eq!(f.palette, "original");
        assert_eq!(f.crt, 0.0);
        assert_eq!(f.chromatic, 0.0);
        assert_eq!(f.grain, 0.0);
        assert_eq!(f.bloom, 0.0);
        assert_eq!(f.glitch, 0.0);
        assert!(!f.split_enabled);
        assert_eq!(f.split_pos, 0.5);
        assert_eq!(f.color_mix, 0.85);
        assert_eq!(f.contrast, 1.0);
        assert_eq!(f.tint_r, 1.0);
        assert_eq!(f.tint_g, 1.0);
        assert_eq!(f.tint_b, 1.0);
    }

    #[test]
    fn config_json_roundtrip_persists_fx_speed_and_theme() {
        let tmp = TempDir::new("roundtrip");
        let path = join_path_style(&tmp.path(), "nested/rastra/config.json");
        let cfg = WallpaperConfig {
            active_id: "shader:liquid_metal".to_string(),
            monitor_index: 0,
            display_id: "builtin".to_string(),
            scale_mode: ScaleMode::Fit,
            fps_limit: 30,
            render_scale: 0.75,
            shader_speed: 1.5,
            volume: 25,
            muted: false,
            pause_on_fullscreen: true,
            pause_on_battery: false,
            local_videos: Vec::new(),
            custom_dirs: vec!["/wallpapers".to_string()],
            theme_id: "celadon_sage".to_string(),
            theme_auto_adapt: true,
            konachan_enabled: true,
            wallhaven_api_key: RedactedSecret("wh_secret_test_key".into()),
            alphacoders_api_key: RedactedSecret("ac_secret_test_key".into()),
            fx: PersistedFxConfig {
                mode: "halftone".to_string(),
                density: 100.0,
                scale: 1.5,
                bayer_size: 8,
                palette: "pico8".to_string(),
                crt: 0.25,
                chromatic: 0.5,
                grain: 0.75,
                bloom: 0.4,
                glitch: 0.2,
                split_enabled: true,
                split_pos: 0.4,
                color_mix: 0.6,
                contrast: 1.25,
                tint_r: 0.9,
                tint_g: 0.8,
                tint_b: 0.7,
                motion: 0.45,
                param_a: 0.6,
                param_b: 0.35,
                param_c: 0.8,
            },
        };
        save_config(&path, &cfg).expect("save");
        let loaded = load_config(&path);
        assert_eq!(loaded, cfg);
        let raw = std::fs::read_to_string(&path).expect("read raw");
        assert!(raw.contains("\"shader_speed\":1.5"));
        assert!(raw.contains("\"scale_mode\":\"fit\""));
        assert!(raw.contains("\"split_enabled\":true"));
        assert!(!raw.contains("\"split_enabled\":\"true\""));
        assert!(raw.contains("\"bloom\":0.4"));
        assert!(raw.contains("\"glitch\":0.2"));
        assert!(raw.contains("\"theme_id\":\"celadon_sage\""));
        assert!(raw.contains("\"konachan_enabled\":true"));
        let dbg = format!("{loaded:?}");
        assert!(!dbg.contains("wh_secret_test_key"));
        assert!(!dbg.contains("ac_secret_test_key"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "config with API keys must be 0600 on Unix");
        }
    }

    #[test]
    fn partial_legacy_config_uses_serde_defaults() {
        let tmp = TempDir::new("partial");
        let path = join_path_style(&tmp.path(), "old.json");
        std::fs::write(
            &path,
            r#"{"active_id":"shader:aurora","monitor_index":1,"fps_limit":30,"fx":{"mode":"ascii","split_enabled":true}}"#,
        )
        .expect("write old");
        let old = load_config(&path);
        assert_eq!(old.monitor_index, 1);
        assert_eq!(old.fps_limit, 30);
        assert_eq!(old.display_id, "all");
        assert_eq!(old.theme_id, "twilight_slate");
        assert!(!old.theme_auto_adapt);
        assert!(!old.konachan_enabled);
        assert_eq!(old.render_scale, 1.0);
        assert_eq!(old.shader_speed, 1.0);
        assert_eq!(old.scale_mode, ScaleMode::Fill);
        assert!(old.muted);
        assert_eq!(old.fx.mode, "ascii");
        assert!(old.fx.split_enabled);
        assert_eq!(old.fx.density, 64.0);
        assert_eq!(old.fx.bayer_size, 4);
        assert_eq!(old.fx.palette, "original");
        assert_eq!(old.fx.bloom, 0.0);
        assert_eq!(old.fx.glitch, 0.0);
        assert_eq!(old.fx.color_mix, 0.85);
    }

    #[test]
    fn migrate_config_display_resolves_legacy_monitor_index() {
        let tmp = TempDir::new("migrate");
        let path = join_path_style(&tmp.path(), "old.json");
        std::fs::write(
            &path,
            r#"{"active_id":"shader:aurora","monitor_index":1,"fps_limit":30}"#,
        )
        .expect("write old");
        let old = load_config(&path);
        assert_eq!(old.monitor_index, 1);
        assert_eq!(old.display_id, "all");
        let migrated = migrate_config_display(old, &["builtin", "studio"]);
        assert_eq!(migrated.display_id, "studio");

        let explicit = WallpaperConfig {
            monitor_index: 1,
            display_id: "all".to_string(),
            ..WallpaperConfig::default()
        };
        assert_eq!(
            migrate_config_display(explicit, &["builtin", "studio"]).display_id,
            "studio"
        );
        let out_of_range = WallpaperConfig {
            monitor_index: 9,
            display_id: "all".to_string(),
            ..WallpaperConfig::default()
        };
        assert_eq!(
            migrate_config_display(out_of_range, &["builtin", "studio"]).display_id,
            "all"
        );
        let pinned = WallpaperConfig {
            monitor_index: 1,
            display_id: "builtin".to_string(),
            ..WallpaperConfig::default()
        };
        assert_eq!(
            migrate_config_display(pinned, &["builtin", "studio"]).display_id,
            "builtin"
        );
        let no_index = WallpaperConfig::default();
        assert_eq!(
            migrate_config_display(no_index, &["builtin", "studio"]).display_id,
            "all"
        );
    }

    #[test]
    fn should_pause_respects_fullscreen_battery_and_low_power_flags() {
        let c = WallpaperConfig::default();
        assert!(!should_pause(&c, false, false, false));
        assert!(should_pause(&c, true, false, false));
        assert!(should_pause(&c, false, true, false));
        assert!(should_pause(&c, false, false, true));
        let c2 = WallpaperConfig {
            pause_on_fullscreen: false,
            pause_on_battery: false,
            ..WallpaperConfig::default()
        };
        assert!(!should_pause(&c2, true, true, true));
        let only_fs = WallpaperConfig {
            pause_on_fullscreen: true,
            pause_on_battery: false,
            ..WallpaperConfig::default()
        };
        assert!(should_pause(&only_fs, true, true, true));
        assert!(!should_pause(&only_fs, false, true, true));
    }

    #[test]
    fn config_and_pid_paths_match_platform_rules() {
        assert_eq!(
            config_path_for(1, "/Users/demo", ""),
            "/Users/demo/.config/rastra/config.json"
        );
        assert_eq!(
            config_path_for(0, "/home/demo", ""),
            "/home/demo/.config/rastra/config.json"
        );
        assert_eq!(
            config_path_for(2, "C:\\Users\\demo", ""),
            "C:\\Users\\demo\\AppData\\Roaming\\Rastra\\config.json"
        );
        assert_eq!(
            config_path_for(2, "C:\\Users\\demo", "C:\\AppData\\Roaming"),
            "C:\\AppData\\Roaming\\Rastra\\config.json"
        );
        assert_eq!(
            pid_path_for(1, "/Users/demo", ""),
            "/Users/demo/.config/rastra/daemon.pid"
        );
        assert_eq!(
            pid_path_for(2, "C:\\Users\\demo", ""),
            "C:\\Users\\demo\\AppData\\Roaming\\Rastra\\daemon.pid"
        );
        assert_eq!(
            pid_path_for(2, "C:\\Users\\demo", "C:\\AppData\\Roaming"),
            "C:\\AppData\\Roaming\\Rastra\\daemon.pid"
        );
        assert_eq!(
            pid_path_for(0, "/home/demo", ""),
            "/home/demo/.config/rastra/daemon.pid"
        );
    }

    #[test]
    fn save_and_load_work_for_windows_style_paths_and_bad_files_fall_back() {
        let tmp = TempDir::new("winpaths");
        let root = tmp.path();
        let cfg_path = join_path_style(&root, "Rastra/config.json");
        let cfg = WallpaperConfig {
            active_id: "shader:liquid_metal".to_string(),
            theme_id: "celadon_sage".to_string(),
            monitor_index: 0,
            scale_mode: ScaleMode::Fit,
            ..WallpaperConfig::default()
        };
        save_config(&cfg_path, &cfg).expect("save nested");
        let loaded = load_config(&cfg_path);
        assert_eq!(loaded.active_id, "shader:liquid_metal");
        assert_eq!(loaded.theme_id, "celadon_sage");
        assert_eq!(loaded.scale_mode, ScaleMode::Fit);

        let bad_path = join_path_style(&root, "bad.json");
        std::fs::write(&bad_path, "{not-json").expect("write bad");
        assert_eq!(load_config(&bad_path), WallpaperConfig::default());
        assert_eq!(
            load_config(&join_path_style(&root, "missing.json")),
            WallpaperConfig::default()
        );
    }

    #[test]
    fn scale_mode_conversions_and_serde_cover_all_variants() {
        assert_eq!(ScaleMode::Fill.to_i32(), 0);
        assert_eq!(ScaleMode::Fit.to_i32(), 1);
        assert_eq!(ScaleMode::Stretch.to_i32(), 2);
        assert_eq!(scale_mode_from_str(" FIT "), ScaleMode::Fit);
        assert_eq!(scale_mode_from_str("stretch"), ScaleMode::Stretch);
        assert_eq!(scale_mode_from_str("unknown"), ScaleMode::Fill);
        assert_eq!(ScaleMode::default(), ScaleMode::Fill);

        let fit: ScaleMode = serde_json::from_str("\"fit\"").expect("fit");
        assert_eq!(fit, ScaleMode::Fit);
        let stretch: ScaleMode = serde_json::from_str("\"Stretch\"").expect("stretch alias");
        assert_eq!(stretch, ScaleMode::Stretch);
        assert_eq!(
            serde_json::to_string(&ScaleMode::Fill).expect("serialize"),
            "\"fill\""
        );
        // D06-P2-4: unknown future variants fall back safely to Fill instead of breaking config load.
        assert_eq!(
            serde_json::from_str::<ScaleMode>("\"cover\"").expect("fallback"),
            ScaleMode::Fill
        );
        assert_eq!(
            serde_json::from_str::<ScaleMode>("\"bogus\"").expect("fallback"),
            ScaleMode::Fill
        );
        let partial_video: LocalVideoEntry =
            serde_json::from_str(r#"{"id":"v1","path":"/tmp/a.mp4"}"#).expect("partial video");
        assert_eq!(partial_video.id, "v1");
        assert_eq!(partial_video.path, "/tmp/a.mp4");
        assert_eq!(partial_video.file_size_bytes, 0);
    }

    #[test]
    fn persisted_fx_config_partial_json_and_unknown_fields_are_tolerant() {
        let fx: PersistedFxConfig = serde_json::from_str(
            r#"{"mode":"bayer_dither","palette":"cga","bayer_size":8,"crt":0.3,"bloom":0.5,"glitch":0.1,"split_enabled":true,"future_field":123}"#,
        )
        .expect("parse fx");
        assert_eq!(fx.mode, "bayer_dither");
        assert_eq!(fx.palette, "cga");
        assert_eq!(fx.bayer_size, 8);
        assert_eq!(fx.crt, 0.3);
        assert_eq!(fx.bloom, 0.5);
        assert_eq!(fx.glitch, 0.1);
        assert!(fx.split_enabled);
        assert_eq!(fx.density, 64.0);
        assert_eq!(fx.scale, 0.75);
        assert_eq!(fx.contrast, 1.0);
        assert_eq!(fx.tint_r, 1.0);

        let empty: PersistedFxConfig = serde_json::from_str("{}").expect("defaults");
        assert_eq!(empty, PersistedFxConfig::default());
        assert!(serde_json::from_str::<PersistedFxConfig>(r#"{"split_enabled":"true"}"#).is_err());
    }

    #[test]
    fn save_config_rejects_invalid_path_only_as_io_error() {
        let tmp = TempDir::new("badpath");
        let cfg = WallpaperConfig::default();
        let directory_path = tmp.path();
        let err = save_config(&directory_path, &cfg).expect_err("writing to dir must fail");
        assert!(matches!(
            err.kind(),
            ErrorKind::IsADirectory | ErrorKind::PermissionDenied | ErrorKind::Other
        ));
    }

    #[test]
    fn video_registration_roundtrip_dedupe_prune_and_budget() {
        let tmp = TempDir::new("videos");
        let path = tmp.0.join("clip.WEBM");
        let copy = tmp.0.join("copy.mkv");
        let cfg_path = tmp.0.join("config.json");
        let file = cfg_path.to_str().unwrap();
        let mut cfg: WallpaperConfig = serde_json::from_str("{}").unwrap();
        assert!(cfg.local_videos.is_empty());
        fs::write(&path, [0x1a, 0x45, 0xdf, 0xa3, 1, 2, 3, 4]).unwrap();
        let first = cfg.register_local_video(&path, None).unwrap();
        assert_eq!(first.title, "clip");
        assert!(!first.path.starts_with(r"\\?\"));
        assert_eq!(
            Path::new(&first.path).canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        fs::copy(&path, &copy).unwrap();
        let second = cfg.register_local_video(&copy, Some("New")).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(cfg.local_videos.len(), 1);
        save_config(file, &cfg).unwrap();
        assert_eq!(load_config_checked(file).unwrap(), cfg);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                cfg_path.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_file(copy).unwrap();
        assert_eq!(cfg.prune_missing_local_videos().unwrap(), 1);
        assert!(cfg.local_videos.is_empty());
        File::create(&path)
            .unwrap()
            .set_len(crate::video_submission::MAX_VIDEO_BYTES + 1)
            .unwrap();
        assert!(
            cfg.register_local_video(&path, None)
                .unwrap_err()
                .to_string()
                .contains("256 MiB")
        );
    }

    #[test]
    fn save_refuses_corrupt_stale_non_finite_and_recovers_stale_pending() {
        let tmp = TempDir::new("config-conflicts");
        let path = tmp.0.join("config.json");
        let file = path.to_str().unwrap();
        let saved = WallpaperConfig {
            wallhaven_api_key: RedactedSecret("saved-key".into()),
            ..Default::default()
        };
        let stale = WallpaperConfig::default();
        save_config(file, &saved).unwrap();
        assert!(save_config_checked(file, &stale, Some(&stale)).is_err());
        assert_eq!(load_config_checked(file).unwrap(), saved);

        // D06-P1-2: stale legacy `.pending` file must NOT cause permanent config save DoS.
        let legacy_pending = tmp.0.join("config.json.pending");
        fs::write(&legacy_pending, "stale-crash-file").unwrap();
        save_config(file, &saved).expect("save must succeed despite stale .pending");
        fs::remove_file(&legacy_pending).unwrap();

        // D06-P2-3: non-finite f32 values must be rejected before serialization.
        let nan_cfg = WallpaperConfig {
            shader_speed: f32::NAN,
            ..Default::default()
        };
        assert_eq!(
            save_config(file, &nan_cfg).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        let mut inf_fx = WallpaperConfig::default();
        inf_fx.fx.bloom = f32::INFINITY;
        assert_eq!(
            save_config(file, &inf_fx).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(load_config_checked(file).unwrap(), saved);

        // Corrupt existing config must still refuse blind overwrite.
        fs::write(file, b"{bad").unwrap();
        assert!(save_config(file, &stale).is_err());
        assert_eq!(fs::read(file).unwrap(), b"{bad");
    }

    #[test]
    fn save_config_writes_backup_and_load_config_recovers_corrupt_primary() {
        let tmp = TempDir::new("config_bak_recover");
        let path = tmp.0.join("config.json");
        let file = path.to_str().unwrap();
        let v1 = WallpaperConfig {
            active_id: "shader:monolith_shaft".to_string(),
            shader_speed: 1.5,
            ..Default::default()
        };
        let v2 = WallpaperConfig {
            active_id: "shader:celadon_dew".to_string(),
            shader_speed: 0.75,
            ..Default::default()
        };
        save_config(file, &v1).unwrap();
        save_config(file, &v2).unwrap();

        let bak = config_backup_path(file);
        assert!(Path::new(&bak).is_file(), "second save must keep .bak");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&bak).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        // Corrupt primary JSON: checked load fails with path + backup hint, while read-only
        // load_config recovers v1 from .bak without overwriting the corrupt primary file.
        fs::write(file, b"{truncated").unwrap();
        let err = load_config_checked(file).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(err.to_string().contains(file), "err missing path: {err}");
        assert!(
            err.to_string().contains(".bak"),
            "err missing backup hint: {err}"
        );
        assert_eq!(load_config(file), v1);
        assert_eq!(fs::read(file).unwrap(), b"{truncated");
    }

    #[test]
    fn concurrent_save_and_load_survive_sharing_contention() {
        let tmp = TempDir::new("config_concurrent");
        let path = tmp.0.join("config.json");
        let file = path.to_string_lossy().into_owned();
        save_config(&file, &WallpaperConfig::default()).unwrap();

        let mut handles = Vec::new();
        for tid in 0..4usize {
            let f = file.clone();
            handles.push(std::thread::spawn(move || {
                for iter in 0..10usize {
                    let cfg = WallpaperConfig {
                        active_id: format!("shader:thread_{tid}_{iter}"),
                        fps_limit: 30 + ((tid * 10 + iter) % 60) as i32,
                        ..WallpaperConfig::default()
                    };
                    save_config(&f, &cfg).expect("concurrent save");
                    let loaded = load_config_checked(&f).expect("concurrent load");
                    assert!(loaded.active_id.starts_with("shader:thread_"));
                }
            }));
        }
        for h in handles {
            h.join().expect("worker thread panicked");
        }
        let final_cfg = load_config_checked(&file).expect("final load");
        assert!(final_cfg.active_id.starts_with("shader:thread_"));
    }
}
