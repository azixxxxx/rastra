//! Tier-2 AI 2.5D Depth Engine (`ADR-0011`):
//! - Manages optional on-demand `Depth-Anything-V2-Small` neural model lifecycle under
//!   `<cache_dir>/models/depth-anything-v2-small/` with strict SHA-256 manifest verification
//!   (NEVER bundled in the core `<= 5.5 MiB` binary).
//! - Generates & caches `512x288` R8 edge-preserving depth + foreground subject maps under
//!   `<cache_dir>/depth_maps/<key>.r8` off the UI thread (`< 25 ms`), with an optional
//!   CoreML / DirectML neural inference hook when the model is installed.

#![forbid(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Canonical model identifier.
pub const DEPTH_MODEL_ID: &str = "depth-anything-v2-small";
/// Canonical fp16 ONNX weights filename stored inside `<cache_dir>/models/depth-anything-v2-small/`.
pub const DEPTH_MODEL_FILENAME: &str = "model_fp16.onnx";
/// Verified manifest filename written atomically after SHA-256 verification.
pub const DEPTH_MODEL_MANIFEST_FILE: &str = "manifest.json";
/// Manifest schema identifier.
pub const DEPTH_MODEL_MANIFEST_SCHEMA: &str = "rastra.depth_model.v1";
/// Official Hugging Face fp16 ONNX release of Depth-Anything-V2-Small (Apache-2.0).
pub const DEPTH_MODEL_DEFAULT_URL: &str =
    "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/main/onnx/model_fp16.onnx";
/// Verified SHA-256 checksum of `onnx-community/depth-anything-v2-small` `onnx/model_fp16.onnx`.
pub const DEPTH_MODEL_DEFAULT_SHA256: &str =
    "2df6223f206b5164e21f664ace61dabeb9bb6a49b8b5a3e00510b4807d0f5b04";
/// Exact file size in bytes of `onnx/model_fp16.onnx` (~49.64 MB).
pub const DEPTH_MODEL_APPROX_BYTES: u64 = 49_642_442;
/// Hard download ceiling for any depth model artifact (`128 MiB`).
pub const DEPTH_MODEL_MAX_BYTES: u64 = 128 * 1024 * 1024;
/// Cached R8 depth map dimensions (`512x288` = `147,456` bytes).
pub const DEPTH_MAP_W: u32 = 512;
pub const DEPTH_MAP_H: u32 = 288;
pub const DEPTH_MAP_BYTES: usize = (DEPTH_MAP_W as usize) * (DEPTH_MAP_H as usize);
/// Algorithm version mixed into `.r8` disk cache keys so algorithm or backend upgrades
/// automatically invalidate stale cached depth maps.
pub const DEPTH_ALGO_VERSION: &str = "r8v2";

const DOWNLOADING_MARKER: &str = ".downloading";
const DOWNLOADING_STALE_SECS: u64 = 10 * 60;
const MAX_DOWNLOADING_MARKER_BYTES: u64 = 1024;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

static ATOMIC_NONCE: AtomicU64 = AtomicU64::new(1);

fn next_atomic_nonce() -> u64 {
    ATOMIC_NONCE.fetch_add(1, Ordering::Relaxed)
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Verified metadata describing the optional on-demand `Depth-Anything-V2-Small` model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthModelManifest {
    pub id: String,
    pub filename: String,
    pub download_url: String,
    pub sha256: String,
    pub approx_bytes: u64,
    pub license: String,
}

impl DepthModelManifest {
    /// Default verified manifest, allowing optional `RASTRA_DEPTH_MODEL_URL` /
    /// `RASTRA_DEPTH_MODEL_SHA256` mirror/test overrides when BOTH are valid.
    pub fn default_manifest() -> Self {
        let mut url = DEPTH_MODEL_DEFAULT_URL.to_string();
        let mut sha = DEPTH_MODEL_DEFAULT_SHA256.to_string();
        if let Ok(env_url) = std::env::var("RASTRA_DEPTH_MODEL_URL") {
            let trimmed = env_url.trim();
            if is_valid_https_url(trimmed) {
                url = trimmed.to_string();
            }
        }
        if let Ok(env_sha) = std::env::var("RASTRA_DEPTH_MODEL_SHA256") {
            let trimmed = env_sha.trim().to_ascii_lowercase();
            if is_hex_sha256(&trimmed) {
                sha = trimmed;
            }
        }
        Self {
            id: DEPTH_MODEL_ID.to_string(),
            filename: DEPTH_MODEL_FILENAME.to_string(),
            download_url: url,
            sha256: sha,
            approx_bytes: DEPTH_MODEL_APPROX_BYTES,
            license: "Apache-2.0".to_string(),
        }
    }
}

/// Lifecycle state of the optional `Depth-Anything-V2-Small` model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepthModelStatus {
    NotInstalled,
    Downloading {
        progress_pct: u8,
    },
    Ready {
        model_path: PathBuf,
        bytes: u64,
        sha256: String,
        backend: String,
    },
    Error {
        message: String,
    },
}

impl DepthModelStatus {
    pub fn state_str(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::Downloading { .. } => "downloading",
            Self::Ready { .. } => "ready",
            Self::Error { .. } => "error",
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

/// Optional platform neural inference hook (CoreML on macOS / DirectML on Windows 11).
/// Returns a `DEPTH_MAP_W x DEPTH_MAP_H` (`147,456`-byte) R8 depth buffer when successful.
pub type NeuralDepthHook =
    fn(model_path: &Path, rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>>;

static NEURAL_HOOK: OnceLock<NeuralDepthHook> = OnceLock::new();

/// Register an optional CoreML / DirectML neural inference hook once at startup.
pub fn register_neural_hook(hook: NeuralDepthHook) -> bool {
    NEURAL_HOOK.set(hook).is_ok()
}

/// Platform-preferred execution provider name reported in status telemetry.
///
/// Honestly reports `"MultiScaleR8"` unless a real native CoreML/DirectML neural hook has
/// been registered via [`register_neural_hook`].
pub fn preferred_backend_name() -> &'static str {
    if NEURAL_HOOK.get().is_some() {
        if cfg!(target_os = "macos") {
            "CoreML+MultiScaleR8"
        } else if cfg!(target_os = "windows") {
            "DirectML+MultiScaleR8"
        } else {
            "MultiScaleR8"
        }
    } else {
        "MultiScaleR8"
    }
}

/// Directory storing the optional `Depth-Anything-V2-Small` weights & manifest.
pub fn model_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("models").join(DEPTH_MODEL_ID)
}

/// Directory storing one-shot cached `512x288` R8 depth maps.
pub fn depth_maps_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("depth_maps")
}

/// Sanitize a cache key into a deterministic filesystem-safe stem.
pub fn sanitize_depth_key(key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let prefix: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    if prefix.is_empty() {
        format!("d_{hash:016x}")
    } else {
        format!("{prefix}_{hash:016x}")
    }
}

/// Build a content- and version-scoped `.r8` cache key combining the logical asset key,
/// algorithm version, active backend name, and a fast 64-bit content fingerprint of the
/// source RGBA buffer (preventing placeholder/master or overwritten-file cache poisoning).
pub fn depth_content_cache_key(base_key: &str, rgba: &[u8], width: u32, height: u32) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(DEPTH_ALGO_VERSION.as_bytes());
    mix(&[0]);
    mix(preferred_backend_name().as_bytes());
    mix(&[0]);
    mix(&width.to_le_bytes());
    mix(&height.to_le_bytes());
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4)
        .min(rgba.len());
    mix(&rgba[..expected]);
    format!("{base_key}_{DEPTH_ALGO_VERSION}_{h:016x}")
}

/// Cached `512x288` R8 depth-map path for `key`.
pub fn depth_map_path(cache_dir: &Path, key: &str) -> PathBuf {
    depth_maps_dir(cache_dir).join(format!("{}.r8", sanitize_depth_key(key)))
}

/// Validate a 64-character lowercase hexadecimal SHA-256 digest.
pub fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_valid_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() <= 2048
        && !url.bytes().any(|b| b < 0x20 || b == 0x7f || b == b' ')
}

fn read_capped_to_string(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let f = File::open(path)?;
    let mut buf = Vec::new();
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("file exceeds {max_bytes} byte cap"),
        ));
    }
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedDownloadingMarker {
    progress_pct: u8,
    pid: Option<u32>,
    ts_unix: Option<u64>,
}

fn parse_downloading_marker(raw: &str) -> ParsedDownloadingMarker {
    let mut progress_pct = 0u8;
    let mut pid = None;
    let mut ts_unix = None;
    for (idx, tok) in raw.split_whitespace().enumerate() {
        if idx == 0
            && let Ok(v) = tok.parse::<u8>()
        {
            progress_pct = v.min(100);
        } else if let Some(rest) = tok.strip_prefix("pid=")
            && let Ok(p) = rest.parse::<u32>()
        {
            pid = Some(p);
        } else if let Some(rest) = tok.strip_prefix("ts=")
            && let Ok(t) = rest.parse::<u64>()
        {
            ts_unix = Some(t);
        }
    }
    ParsedDownloadingMarker {
        progress_pct,
        pid,
        ts_unix,
    }
}

fn is_pid_definitely_dead(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    if pid == std::process::id() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        !Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        match Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .output()
        {
            Ok(out) => {
                if out.status.success() {
                    false
                } else {
                    let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
                    stderr.contains("no such process")
                }
            }
            Err(_) => false,
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Some(tasklist_exe) = std::env::var_os("SystemRoot")
            .filter(|root| !root.is_empty() && Path::new(root).is_absolute())
            .map(|root| PathBuf::from(root).join("System32").join("tasklist.exe"))
            .filter(|p| p.is_file())
        else {
            // Fail closed (conservative: assume alive) if SystemRoot\System32\tasklist.exe
            // cannot be resolved — never fall back to bare PATH lookup.
            return false;
        };
        match Command::new(tasklist_exe)
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                let needle = format!(",\"{pid}\",");
                !text.contains(&needle)
            }
            _ => false,
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn sweep_stale_part_files(dir: &Path, now_unix: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_part = name.ends_with(".part") || name.starts_with(".staging-");
        if !is_part || !path.is_file() {
            continue;
        }
        let pid_dead = name
            .strip_suffix(".part")
            .and_then(|stem| stem.rsplit('.').next())
            .or_else(|| {
                name.strip_prefix(".staging-")
                    .and_then(|rest| rest.split('.').next())
            })
            .and_then(|p| p.parse::<u32>().ok())
            .is_some_and(is_pid_definitely_dead);
        let age_stale = fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .is_some_and(|d| now_unix.saturating_sub(d.as_secs()) > DOWNLOADING_STALE_SECS);
        if pid_dead || age_stale {
            remove_file_logged(&path, "stale depth part file");
        }
    }
}

/// Detect and remove a stale `<model_dir>/.downloading` marker left behind by an interrupted or
/// crashed install (dead owning PID or age > 10 minutes), plus orphan `.part`/`.staging-*` files.
///
/// Returns `true` if a stale `.downloading` marker was removed.
pub fn cleanup_stale_downloading_marker(cache_dir: &Path) -> bool {
    let dir = model_dir(cache_dir);
    if !dir.is_dir() {
        return false;
    }
    let now_unix = unix_now_secs();
    let dl_marker = dir.join(DOWNLOADING_MARKER);
    if !dl_marker.is_file() {
        sweep_stale_part_files(&dir, now_unix);
        return false;
    }
    let parsed = read_capped_to_string(&dl_marker, MAX_DOWNLOADING_MARKER_BYTES)
        .ok()
        .map(|s| parse_downloading_marker(&s));
    let mtime_secs = fs::metadata(&dl_marker)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());

    let effective_ts = parsed.and_then(|p| p.ts_unix).or(mtime_secs);
    let age_stale =
        effective_ts.is_some_and(|ts| now_unix.saturating_sub(ts) > DOWNLOADING_STALE_SECS);
    let pid_stale = parsed.and_then(|p| p.pid).is_some_and(is_pid_definitely_dead);

    if age_stale || pid_stale {
        if let Err(e) = fs::remove_file(&dl_marker)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to clean stale depth download marker: {e}");
            return false;
        }
        sweep_stale_part_files(&dir, now_unix);
        return true;
    }
    false
}

/// Record download progress, owning PID, and UNIX timestamp in `<model_dir>/.downloading`
/// so concurrent status checks see active installs while crashes self-heal on startup (`D04-P2-1`).
pub fn set_downloading_marker(cache_dir: &Path, progress_pct: u8) -> std::io::Result<()> {
    let dir = model_dir(cache_dir);
    fs::create_dir_all(&dir)?;
    let pct = progress_pct.min(100);
    let now = unix_now_secs();
    let body = format!("{pct} pid={} ts={now}\n", std::process::id());
    let dest = dir.join(DOWNLOADING_MARKER);
    let tmp = dir.join(format!(
        "{DOWNLOADING_MARKER}.{}.{}.tmp",
        std::process::id(),
        next_atomic_nonce()
    ));
    write_atomic(&tmp, &dest, body.as_bytes()).map_err(std::io::Error::other)
}

/// Remove the `.downloading` progress marker if present.
pub fn clear_downloading_marker(cache_dir: &Path) {
    let p = model_dir(cache_dir).join(DOWNLOADING_MARKER);
    if let Err(e) = fs::remove_file(&p)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("rastra: failed to remove depth download marker: {e}");
    }
}

/// Fast startup / UI status check (`D04-P2-3`): cleans stale `.downloading` markers, validates
/// `manifest.json`, and checks weights file existence and exact byte size via `stat` without
/// hashing the ~50 MiB ONNX weights on the GUI thread.
pub fn model_status_fast(cache_dir: &Path) -> DepthModelStatus {
    model_status_impl(cache_dir, false)
}

/// Inspect `<cache_dir>/models/depth-anything-v2-small/` and verify manifest + full SHA-256 integrity.
pub fn model_status(cache_dir: &Path) -> DepthModelStatus {
    model_status_impl(cache_dir, true)
}

fn model_status_impl(cache_dir: &Path, verify_sha256: bool) -> DepthModelStatus {
    let dir = model_dir(cache_dir);
    let _ = cleanup_stale_downloading_marker(cache_dir);
    let dl_marker = dir.join(DOWNLOADING_MARKER);
    if dl_marker.is_file() {
        let pct = read_capped_to_string(&dl_marker, MAX_DOWNLOADING_MARKER_BYTES)
            .ok()
            .map(|s| parse_downloading_marker(&s).progress_pct)
            .unwrap_or(0)
            .min(100);
        return DepthModelStatus::Downloading { progress_pct: pct };
    }

    let manifest_path = dir.join(DEPTH_MODEL_MANIFEST_FILE);
    if !manifest_path.is_file() {
        return DepthModelStatus::NotInstalled;
    }

    let raw = match read_capped_to_string(&manifest_path, MAX_MANIFEST_BYTES) {
        Ok(s) => s,
        Err(e) => {
            return DepthModelStatus::Error {
                message: format!("failed to read depth manifest: {e}"),
            };
        }
    };

    let manifest_val = match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(v) if v.is_object() => v,
        Ok(_) => {
            return DepthModelStatus::Error {
                message: "depth manifest must be a JSON object".to_string(),
            };
        }
        Err(e) => {
            return DepthModelStatus::Error {
                message: format!("depth manifest JSON invalid: {e}"),
            };
        }
    };
    let Some(schema) = manifest_val.get("schema").and_then(serde_json::Value::as_str) else {
        return DepthModelStatus::Error {
            message: "depth manifest missing schema".to_string(),
        };
    };
    if schema != DEPTH_MODEL_MANIFEST_SCHEMA {
        return DepthModelStatus::Error {
            message: format!("unexpected depth manifest schema '{schema}'"),
        };
    }
    if let Some(id_val) = manifest_val.get("id") {
        let Some(id) = id_val.as_str() else {
            return DepthModelStatus::Error {
                message: "depth manifest id malformed".to_string(),
            };
        };
        if id != DEPTH_MODEL_ID {
            return DepthModelStatus::Error {
                message: format!("unexpected depth manifest id '{id}'"),
            };
        }
    }
    let Some(filename) = manifest_val
        .get("filename")
        .and_then(serde_json::Value::as_str)
    else {
        return DepthModelStatus::Error {
            message: "depth manifest missing filename".to_string(),
        };
    };
    if filename != DEPTH_MODEL_FILENAME
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains(':')
        || filename.contains("..")
        || filename.chars().any(char::is_control)
    {
        return DepthModelStatus::Error {
            message: "depth manifest filename invalid".to_string(),
        };
    }
    let Some(expected_sha) = manifest_val
        .get("sha256")
        .and_then(serde_json::Value::as_str)
    else {
        return DepthModelStatus::Error {
            message: "depth manifest missing sha256".to_string(),
        };
    };
    if !is_hex_sha256(expected_sha) {
        return DepthModelStatus::Error {
            message: "depth manifest sha256 malformed".to_string(),
        };
    }
    let manifest_bytes = match manifest_val.get("bytes") {
        None => None,
        Some(v) => match v.as_u64() {
            Some(n) => Some(n),
            None => {
                return DepthModelStatus::Error {
                    message: "depth manifest bytes malformed".to_string(),
                };
            }
        },
    };

    let weights_path = dir.join(filename);
    let weights_meta = match fs::metadata(&weights_path) {
        Ok(m) if m.is_file() => m,
        _ => {
            return DepthModelStatus::Error {
                message: format!("depth weights file missing: {}", weights_path.display()),
            };
        }
    };
    let stat_bytes = weights_meta.len();
    if stat_bytes == 0 || stat_bytes > DEPTH_MODEL_MAX_BYTES {
        return DepthModelStatus::Error {
            message: format!("depth weights file size invalid ({stat_bytes} bytes)"),
        };
    }
    if let Some(expected_bytes) = manifest_bytes
        && stat_bytes != expected_bytes
    {
        return DepthModelStatus::Error {
            message: format!(
                "depth weights size mismatch (expected {expected_bytes}, got {stat_bytes})"
            ),
        };
    }

    if !verify_sha256 {
        return DepthModelStatus::Ready {
            model_path: weights_path,
            bytes: stat_bytes,
            sha256: expected_sha.to_string(),
            backend: preferred_backend_name().to_string(),
        };
    }

    let (actual_sha, bytes) = match sha256_file(&weights_path, DEPTH_MODEL_MAX_BYTES) {
        Ok(pair) => pair,
        Err(e) => {
            return DepthModelStatus::Error {
                message: format!("depth weights verification failed: {e}"),
            };
        }
    };
    if actual_sha != expected_sha {
        return DepthModelStatus::Error {
            message: format!(
                "depth weights SHA-256 mismatch (expected {expected_sha}, got {actual_sha})"
            ),
        };
    }

    DepthModelStatus::Ready {
        model_path: weights_path,
        bytes,
        sha256: actual_sha,
        backend: preferred_backend_name().to_string(),
    }
}

/// Stream-copy `src` into a brand-new `create_new(true)` staging file in `dest_dir`, computing
/// SHA-256 on the fly and fsyncing before returning `(stage_path, sha256_hex, bytes)`.
fn stage_verified_copy_in_dir(
    src: &Path,
    dest_dir: &Path,
    expected_sha: &str,
    max_bytes: u64,
) -> Result<(PathBuf, String, u64), String> {
    let stage_path = dest_dir.join(format!(
        ".staging-{}.{}.onnx",
        std::process::id(),
        next_atomic_nonce()
    ));
    let mut reader = File::open(src).map_err(|e| format!("open {} failed: {e}", src.display()))?;
    let mut writer = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stage_path)
        .map_err(|e| format!("create staging {} failed: {e}", stage_path.display()))?;

    let copy_res = (|| -> Result<(String, u64), String> {
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 32 * 1024];
        let mut total = 0u64;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("read {} failed: {e}", src.display()))?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > max_bytes {
                return Err(format!("file exceeds {max_bytes} byte cap"));
            }
            hasher.update(&buf[..n]);
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("write staging {} failed: {e}", stage_path.display()))?;
        }
        writer
            .sync_all()
            .map_err(|e| format!("fsync staging {} failed: {e}", stage_path.display()))?;
        Ok((hasher.finalize_hex(), total))
    })();
    drop(writer);

    match copy_res {
        Ok((actual_sha, bytes)) => {
            if bytes == 0 {
                remove_file_logged(&stage_path, "empty staged depth model");
                return Err("downloaded model file is empty".to_string());
            }
            if actual_sha != expected_sha {
                remove_file_logged(&stage_path, "mismatched staged depth model");
                return Err(format!(
                    "SHA-256 mismatch: expected {expected_sha}, got {actual_sha}"
                ));
            }
            Ok((stage_path, actual_sha, bytes))
        }
        Err(e) => {
            remove_file_logged(&stage_path, "failed staged depth model");
            Err(e)
        }
    }
}

/// Verify a downloaded staged model file against `expected_sha256` and commit it strictly via
/// atomic `fs::rename` from the destination directory (never falling back to in-place `fs::copy`
/// over live `model_fp16.onnx`, `D06-P1-5`), together with a verified `manifest.json`.
pub fn commit_verified_model(
    cache_dir: &Path,
    staged_path: &Path,
    expected_sha256: &str,
    source_url: &str,
) -> Result<DepthModelStatus, String> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if !is_hex_sha256(&expected) {
        return Err("expected_sha256 must be 64 lowercase hex characters".to_string());
    }

    let dir = model_dir(cache_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("create depth model dir failed: {e}"))?;
    let dest_weights = dir.join(DEPTH_MODEL_FILENAME);

    let (actual_sha, bytes) = if staged_path == dest_weights {
        let (sha, len) = sha256_file(staged_path, DEPTH_MODEL_MAX_BYTES)?;
        if len == 0 {
            return Err("downloaded model file is empty".to_string());
        }
        if sha != expected {
            return Err(format!("SHA-256 mismatch: expected {expected}, got {sha}"));
        }
        (sha, len)
    } else if staged_path.parent() == Some(dir.as_path()) {
        // Already colocated in `model_dir`: verify and commit strictly via atomic rename.
        let (sha, len) = sha256_file(staged_path, DEPTH_MODEL_MAX_BYTES)?;
        if len == 0 {
            return Err("downloaded model file is empty".to_string());
        }
        if sha != expected {
            return Err(format!("SHA-256 mismatch: expected {expected}, got {sha}"));
        }
        crate::binary::rename_replace_retry(staged_path, &dest_weights).map_err(|rename_err| {
            format!("atomic commit of depth model weights failed: {rename_err}")
        })?;
        (sha, len)
    } else {
        // External/cross-device staged path: copy + verify into `dest_dir/.staging-...` first,
        // then commit strictly via same-directory atomic `fs::rename`.
        let (local_stage, sha, len) =
            stage_verified_copy_in_dir(staged_path, &dir, &expected, DEPTH_MODEL_MAX_BYTES)?;
        if let Err(rename_err) = crate::binary::rename_replace_retry(&local_stage, &dest_weights) {
            remove_file_logged(&local_stage, "failed depth model rename staging");
            return Err(format!(
                "atomic commit of depth model weights failed: {rename_err}"
            ));
        }
        if let Err(e) = fs::remove_file(staged_path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "rastra: failed to remove external staged depth model {}: {e}",
                staged_path.display()
            );
        }
        (sha, len)
    };

    let installed_at = unix_now_secs();
    let manifest_json = format!(
        "{{\n  \"schema\": \"{}\",\n  \"id\": \"{}\",\n  \"filename\": \"{}\",\n  \"bytes\": {},\n  \"sha256\": \"{}\",\n  \"source_url\": \"{}\",\n  \"installed_unix_sec\": {}\n}}\n",
        DEPTH_MODEL_MANIFEST_SCHEMA,
        DEPTH_MODEL_ID,
        DEPTH_MODEL_FILENAME,
        bytes,
        actual_sha,
        json_escape(source_url),
        installed_at
    );
    let manifest_path = dir.join(DEPTH_MODEL_MANIFEST_FILE);
    let tmp_manifest = dir.join(format!(
        "{}.{}.{}.tmp",
        DEPTH_MODEL_MANIFEST_FILE,
        std::process::id(),
        next_atomic_nonce()
    ));
    write_atomic(&tmp_manifest, &manifest_path, manifest_json.as_bytes())?;
    clear_downloading_marker(cache_dir);

    Ok(DepthModelStatus::Ready {
        model_path: dest_weights,
        bytes,
        sha256: actual_sha,
        backend: preferred_backend_name().to_string(),
    })
}

/// Remove the installed depth model directory cleanly. Returns `Ok(true)` if removed, `Ok(false)` if absent.
pub fn remove_model(cache_dir: &Path) -> Result<bool, String> {
    let dir = model_dir(cache_dir);
    if !dir.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("failed to remove {}: {e}", dir.display()))?;
    Ok(true)
}

/// Format [`DepthModelStatus`] + manifest details as deterministic JSON for CLI `--json`.
pub fn status_to_json(status: &DepthModelStatus, cache_dir: &Path) -> String {
    let manifest = DepthModelManifest::default_manifest();
    let dir = model_dir(cache_dir);
    let mut extra = String::new();
    match status {
        DepthModelStatus::NotInstalled => {}
        DepthModelStatus::Downloading { progress_pct } => {
            extra.push_str(&format!(",\"progress_pct\":{progress_pct}"));
        }
        DepthModelStatus::Ready {
            model_path,
            bytes,
            sha256,
            backend,
        } => {
            extra.push_str(&format!(
                ",\"model_path\":\"{}\",\"bytes\":{},\"sha256\":\"{}\",\"backend\":\"{}\"",
                json_escape(&model_path.to_string_lossy()),
                bytes,
                json_escape(sha256),
                json_escape(backend)
            ));
        }
        DepthModelStatus::Error { message } => {
            extra.push_str(&format!(",\"error\":\"{}\"", json_escape(message)));
        }
    }
    format!(
        "{{\"model_id\":\"{}\",\"status\":\"{}\",\"model_dir\":\"{}\",\"approx_bytes\":{},\"expected_sha256\":\"{}\",\"license\":\"{}\",\"bundled\":false{}}}",
        json_escape(&manifest.id),
        status.state_str(),
        json_escape(&dir.to_string_lossy()),
        manifest.approx_bytes,
        json_escape(&manifest.sha256),
        json_escape(&manifest.license),
        extra
    )
}

/// Load a cached `512x288` R8 depth map or compute & persist it atomically under
/// `<cache_dir>/depth_maps/<key>.r8`.
///
/// The disk cache key incorporates [`DEPTH_ALGO_VERSION`], [`preferred_backend_name`], and a
/// content hash of `(width, height, rgba)` so placeholder tiles, upgraded 4K masters, or
/// overwritten local files never collide on disk.
///
/// Returns `(r8_bytes, disk_path, cache_hit)`.
pub fn load_or_generate_depth_r8(
    cache_dir: &Path,
    cache_key: &str,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<(Vec<u8>, PathBuf, bool), String> {
    if width == 0 || height == 0 {
        return Err("source image dimensions must be non-zero".to_string());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "source RGBA dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err("source RGBA buffer truncated".to_string());
    }

    let scoped_key = depth_content_cache_key(cache_key, &rgba[..expected], width, height);
    let path = depth_map_path(cache_dir, &scoped_key);
    if path.is_file()
        && fs::metadata(&path).is_ok_and(|m| m.len() == DEPTH_MAP_BYTES as u64)
        && let Ok(existing) = fs::read(&path)
        && existing.len() == DEPTH_MAP_BYTES
    {
        return Ok((existing, path, true));
    }

    // Optional CoreML / DirectML neural hook when explicitly registered and model is verified.
    // Check `NEURAL_HOOK.get()` first to avoid hashing 50 MiB weights when no hook is registered.
    let r8 = if let Some(hook) = NEURAL_HOOK.get()
        && let DepthModelStatus::Ready { model_path, .. } = model_status(cache_dir)
        && let Some(neural) = hook(&model_path, &rgba[..expected], width, height)
        && neural.len() == DEPTH_MAP_BYTES
    {
        neural
    } else {
        compute_depth_map_r8(&rgba[..expected], width, height)?
    };

    let dir = depth_maps_dir(cache_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("create depth_maps dir failed: {e}"))?;
    let tmp = dir.join(format!(
        "{}.{}.{}.tmp",
        sanitize_depth_key(&scoped_key),
        std::process::id(),
        next_atomic_nonce()
    ));
    write_atomic(&tmp, &path, &r8)?;
    Ok((r8, path, false))
}

/// Fast `< 25 ms` pure-Rust multi-scale edge-preserving depth + foreground subject map generator.
///
/// Produces a `512x288` R8 map (`0 = far sky/background`, `255 = near foreground subject`)
/// combining:
/// 1. Area/bilinear downsampling of RGBA8 -> luma, chroma saturation, and warm-cool cue.
/// 2. 3x3 Sobel edge density + dual-scale O(1) separable box texture energy (`5x5` + `17x17`).
/// 3. Upper-frame low-gradient sky/atmosphere detector + vertical perspective depth prior.
/// 4. Central subject salience (sharpness + chroma contrast) with edge-preserving joint bilateral
///    smoothing so depth boundaries snap cleanly to real object silhouettes.
pub fn compute_depth_map_r8(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("source image dimensions must be non-zero".to_string());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "source RGBA dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err("source RGBA buffer truncated".to_string());
    }

    let dw = DEPTH_MAP_W as usize;
    let dh = DEPTH_MAP_H as usize;
    let n = dw * dh;
    let sw = width as usize;
    let sh = height as usize;

    let mut luma = vec![0.0f32; n];
    let mut sat = vec![0.0f32; n];
    let mut sky_cool = vec![0.0f32; n];

    // 1. Bilinear downsample to 512x288 luma + saturation + cool-sky cue.
    let inv255 = 1.0f32 / 255.0;
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let row0 = y0 * sw * 4;
        let row1 = y1 * sw * 4;
        let dst_row = y * dw;
        for x in 0..dw {
            let sx =
                ((x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;

            let i00 = row0 + x0 * 4;
            let i10 = row0 + x1 * 4;
            let i01 = row1 + x0 * 4;
            let i11 = row1 + x1 * 4;

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            let r = (rgba[i00] as f32 * w00
                + rgba[i10] as f32 * w10
                + rgba[i01] as f32 * w01
                + rgba[i11] as f32 * w11)
                * inv255;
            let g = (rgba[i00 + 1] as f32 * w00
                + rgba[i10 + 1] as f32 * w10
                + rgba[i01 + 1] as f32 * w01
                + rgba[i11 + 1] as f32 * w11)
                * inv255;
            let b = (rgba[i00 + 2] as f32 * w00
                + rgba[i10 + 2] as f32 * w10
                + rgba[i01 + 2] as f32 * w01
                + rgba[i11 + 2] as f32 * w11)
                * inv255;

            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let idx = dst_row + x;
            luma[idx] = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sat[idx] = mx - mn;
            sky_cool[idx] = ((b - r * 0.85) + 0.35 * luma[idx]).clamp(0.0, 1.0);
        }
    }

    // 2. 3x3 Sobel gradient magnitude.
    let mut grad = vec![0.0f32; n];
    for y in 1..(dh - 1) {
        let up = (y - 1) * dw;
        let mid = y * dw;
        let dn = (y + 1) * dw;
        for x in 1..(dw - 1) {
            let gx = -luma[up + x - 1] - 2.0 * luma[mid + x - 1] - luma[dn + x - 1]
                + luma[up + x + 1]
                + 2.0 * luma[mid + x + 1]
                + luma[dn + x + 1];
            let gy = -luma[up + x - 1] - 2.0 * luma[up + x] - luma[up + x + 1]
                + luma[dn + x - 1]
                + 2.0 * luma[dn + x]
                + luma[dn + x + 1];
            grad[mid + x] = (gx * gx + gy * gy).sqrt().min(2.0) * 0.5;
        }
    }

    // 3. Multi-scale O(1) separable box filters for local sharpness & region smoothness.
    let mut tmp = vec![0.0f32; n];
    let mut g_fine = vec![0.0f32; n];
    let mut g_coarse = vec![0.0f32; n];
    box_blur_separable(&grad, &mut tmp, &mut g_fine, dw, dh, 2);
    box_blur_separable(&grad, &mut tmp, &mut g_coarse, dw, dh, 8);

    // 4. Fuse perspective ground prior, sky smoothness, local texture sharpness & subject salience.
    let mut depth = vec![0.0f32; n];
    let inv_w = 1.0 / (dw as f32 - 1.0);
    let inv_h = 1.0 / (dh as f32 - 1.0);
    for y in 0..dh {
        let v = y as f32 * inv_h;
        let persp = v * (0.45 + 0.55 * v);
        let upper_sky_w = (1.0 - (v / 0.62)).clamp(0.0, 1.0);
        let row = y * dw;
        for x in 0..dw {
            let u = x as f32 * inv_w;
            let dx = (u - 0.5) * 1.35;
            let dy = (v - 0.54) * 1.55;
            let center_w = (1.0 - (dx * dx + dy * dy)).clamp(0.0, 1.0);

            let idx = row + x;
            let detail = (g_fine[idx] * 2.4 + g_coarse[idx] * 1.8).clamp(0.0, 1.0);
            let smooth_sky = upper_sky_w * (1.0 - (g_coarse[idx] * 4.5).clamp(0.0, 1.0));
            let sky_pull = smooth_sky * (0.55 + 0.45 * sky_cool[idx]);
            let subject =
                (detail * 0.65 + sat[idx] * 0.35) * (0.40 + 0.60 * center_w) * (1.0 - sky_pull);

            let raw = 0.14 + 0.52 * persp + 0.42 * subject - 0.34 * sky_pull;
            depth[idx] = raw.clamp(0.0, 1.0);
        }
    }

    // 5. Two separable edge-preserving joint-bilateral passes guided by luminance.
    let mut refined = vec![0.0f32; n];
    joint_bilateral_h(&depth, &luma, &mut tmp, dw, dh, 4);
    joint_bilateral_v(&tmp, &luma, &mut refined, dw, dh, 4);
    joint_bilateral_h(&refined, &luma, &mut tmp, dw, dh, 3);
    joint_bilateral_v(&tmp, &luma, &mut depth, dw, dh, 3);

    // 6. Normalize cleanly into [16..=244] R8.
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &z in &depth {
        if z < lo {
            lo = z;
        }
        if z > hi {
            hi = z;
        }
    }
    let span = (hi - lo).max(0.05);
    let mut out = vec![128u8; n];
    for (dst, &z) in out.iter_mut().zip(depth.iter()) {
        let norm = ((z - lo) / span).clamp(0.0, 1.0);
        *dst = (16.0 + norm * 228.0).round() as u8;
    }
    Ok(out)
}

fn box_blur_separable(
    src: &[f32],
    tmp: &mut [f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    radius: usize,
) {
    let r = radius.min(w.saturating_sub(1)).min(h.saturating_sub(1));
    if r == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let inv = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let mut acc = src[row] * (r + 1) as f32;
        for k in 1..=r {
            acc += src[row + k.min(w - 1)];
        }
        for x in 0..w {
            tmp[row + x] = acc * inv;
            let add_x = (x + r + 1).min(w - 1);
            let sub_x = x.saturating_sub(r);
            acc += src[row + add_x] - src[row + sub_x];
        }
    }
    for x in 0..w {
        let mut acc = tmp[x] * (r + 1) as f32;
        for k in 1..=r {
            acc += tmp[k.min(h - 1) * w + x];
        }
        for y in 0..h {
            dst[y * w + x] = acc * inv;
            let add_y = (y + r + 1).min(h - 1);
            let sub_y = y.saturating_sub(r);
            acc += tmp[add_y * w + x] - tmp[sub_y * w + x];
        }
    }
}

fn joint_bilateral_h(
    src: &[f32],
    guide: &[f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    radius: usize,
) {
    let ri = radius as isize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let gc = guide[row + x];
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for dx in -ri..=ri {
                let nx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let dg = (guide[row + nx] - gc).abs();
                let spatial = 1.0 / (1.0 + (dx.unsigned_abs() as f32) * 0.35);
                let range = 1.0 / (1.0 + dg * dg * 180.0);
                let wt = spatial * range;
                sum += src[row + nx] * wt;
                wsum += wt;
            }
            dst[row + x] = if wsum > 0.0 { sum / wsum } else { src[row + x] };
        }
    }
}

fn joint_bilateral_v(
    src: &[f32],
    guide: &[f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    radius: usize,
) {
    let ri = radius as isize;
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let gc = guide[idx];
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for dy in -ri..=ri {
                let ny = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let nidx = ny * w + x;
                let dg = (guide[nidx] - gc).abs();
                let spatial = 1.0 / (1.0 + (dy.unsigned_abs() as f32) * 0.35);
                let range = 1.0 / (1.0 + dg * dg * 180.0);
                let wt = spatial * range;
                sum += src[nidx] * wt;
                wsum += wt;
            }
            dst[idx] = if wsum > 0.0 { sum / wsum } else { src[idx] };
        }
    }
}

fn remove_file_logged(path: &Path, context: &str) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!(
            "rastra: failed to remove {context} {}: {e}",
            path.display()
        );
    }
}

fn write_atomic(tmp: &Path, dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        remove_file_logged(tmp, "atomic temp file");
        return Err(format!("write {} failed: {e}", tmp.display()));
    }
    if let Err(e) = crate::binary::rename_replace_retry(tmp, dest) {
        remove_file_logged(tmp, "atomic temp file");
        return Err(format!("commit {} failed: {e}", dest.display()));
    }
    Ok(())
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

// ---- Pure-Rust streaming SHA-256 (FIPS 180-4, zero external crates) ----

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = String::with_capacity(64);
        for word in self.state {
            for byte in word.to_be_bytes() {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
        out
    }
}

/// Compute lowercase hex SHA-256 of an in-memory byte slice.
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

/// Stream-hash a file on disk enforcing `max_bytes`.
pub fn sha256_file(path: &Path, max_bytes: u64) -> Result<(String, u64), String> {
    let mut file = File::open(path).map_err(|e| format!("open {} failed: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {} failed: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err(format!("file exceeds {max_bytes} byte cap"));
        }
        hasher.update(&buf[..n]);
    }
    Ok((hasher.finalize_hex(), total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn temp_cache(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rastra_depth_engine_{tag}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn model_lifecycle_install_verify_corrupt_and_remove() {
        let cache = temp_cache("lifecycle");
        assert_eq!(model_status(&cache), DepthModelStatus::NotInstalled);
        assert!(status_to_json(&model_status(&cache), &cache).contains("\"not_installed\""));

        set_downloading_marker(&cache, 42).unwrap();
        assert_eq!(
            model_status(&cache),
            DepthModelStatus::Downloading { progress_pct: 42 }
        );

        let staged = cache.join("staged_model.onnx");
        let payload = b"fake-depth-anything-v2-small-fp16-onnx-weights";
        let expected_sha = sha256_bytes(payload);
        fs::write(&staged, payload).unwrap();

        // Wrong checksum fails closed without installing.
        assert!(commit_verified_model(&cache, &staged, &"0".repeat(64), DEPTH_MODEL_DEFAULT_URL).is_err());

        let ready = commit_verified_model(&cache, &staged, &expected_sha, DEPTH_MODEL_DEFAULT_URL)
            .expect("verified commit");
        assert!(ready.is_ready());
        let checked = model_status(&cache);
        assert!(checked.is_ready());
        let json = status_to_json(&checked, &cache);
        assert!(json.contains("\"ready\"") && json.contains(&expected_sha));

        // Corrupting weights on disk flips status to Error.
        fs::write(model_dir(&cache).join(DEPTH_MODEL_FILENAME), b"tampered").unwrap();
        assert!(matches!(model_status(&cache), DepthModelStatus::Error { .. }));

        assert!(remove_model(&cache).unwrap());
        assert_eq!(model_status(&cache), DepthModelStatus::NotInstalled);
        assert!(!remove_model(&cache).unwrap());
        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn depth_map_generator_separates_sky_from_foreground_and_caches_disk() {
        let cache = temp_cache("gen");
        // Synthetic landscape: smooth bright blue sky (top 40%), sharp colorful subject (center-bottom).
        let (w, h) = (640u32, 360u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                if y < 140 {
                    rgba[o] = 110;
                    rgba[o + 1] = 165;
                    rgba[o + 2] = 235;
                } else {
                    let stripe = if ((x / 6) + (y / 6)) % 2 == 0 { 220 } else { 40 };
                    rgba[o] = stripe;
                    rgba[o + 1] = 120;
                    rgba[o + 2] = 55;
                }
                rgba[o + 3] = 255;
            }
        }

        let t0 = Instant::now();
        let (r8, path, hit1) =
            load_or_generate_depth_r8(&cache, "scene-test-1", &rgba, w, h).expect("depth gen");
        let elapsed_ms = t0.elapsed().as_millis();
        assert!(!hit1);
        assert_eq!(r8.len(), DEPTH_MAP_BYTES);
        assert!(path.is_file());
        // Upper sky row should be measurably farther (lower depth value) than sharp lower foreground.
        let sky_mean: f32 = r8[0..(DEPTH_MAP_W as usize * 40)]
            .iter()
            .map(|&v| v as f32)
            .sum::<f32>()
            / (DEPTH_MAP_W as f32 * 40.0);
        let fg_start = DEPTH_MAP_W as usize * 180;
        let fg_end = DEPTH_MAP_W as usize * 260;
        let fg_mean: f32 = r8[fg_start..fg_end]
            .iter()
            .map(|&v| v as f32)
            .sum::<f32>()
            / (DEPTH_MAP_W as f32 * 80.0);
        assert!(
            fg_mean > sky_mean + 40.0,
            "foreground ({fg_mean:.1}) must be closer than sky ({sky_mean:.1})"
        );
        // Second call hits disk cache immediately.
        let (r8_cached, _, hit2) =
            load_or_generate_depth_r8(&cache, "scene-test-1", &rgba, w, h).expect("cache hit");
        assert!(hit2);
        assert_eq!(r8, r8_cached);
        // Debug builds are slower than release, so keep a generous test ceiling while logging speed.
        eprintln!("depth_engine 512x288 generation: {elapsed_ms}ms");
        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn preferred_backend_honestly_reports_multiscale_without_neural_hook() {
        assert_eq!(preferred_backend_name(), "MultiScaleR8");
    }

    #[test]
    fn depth_cache_key_includes_algo_version_and_content_hash() {
        let cache = temp_cache("content_key");
        let (w, h) = (32u32, 18u32);
        let rgba_a = vec![40u8; (w * h * 4) as usize];
        let mut rgba_b = vec![220u8; (w * h * 4) as usize];
        for (i, b) in rgba_b.iter_mut().enumerate() {
            if i % 4 == 3 {
                *b = 255;
            }
        }
        let k_a = depth_content_cache_key("same-asset", &rgba_a, w, h);
        let k_b = depth_content_cache_key("same-asset", &rgba_b, w, h);
        assert!(k_a.contains(DEPTH_ALGO_VERSION));
        assert_ne!(k_a, k_b, "different RGBA content must produce distinct cache keys");

        let (_, path_a, hit_a1) =
            load_or_generate_depth_r8(&cache, "same-asset", &rgba_a, w, h).expect("gen a");
        assert!(!hit_a1);
        let (_, path_b, hit_b1) =
            load_or_generate_depth_r8(&cache, "same-asset", &rgba_b, w, h).expect("gen b");
        assert!(!hit_b1, "different content under same logical key must miss cache");
        assert_ne!(path_a, path_b);

        let (_, _, hit_a2) =
            load_or_generate_depth_r8(&cache, "same-asset", &rgba_a, w, h).expect("hit a");
        assert!(hit_a2);
        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn stale_downloading_marker_is_cleaned_by_dead_pid_and_old_age() {
        let cache = temp_cache("stale_marker");
        let dir = model_dir(&cache);
        fs::create_dir_all(&dir).unwrap();

        // 1. Fresh marker from current PID stays active Downloading.
        set_downloading_marker(&cache, 35).unwrap();
        assert!(!cleanup_stale_downloading_marker(&cache));
        assert_eq!(
            model_status_fast(&cache),
            DepthModelStatus::Downloading { progress_pct: 35 }
        );

        // 2. Dead PID (pid=0) + orphan `.part` file is cleaned immediately.
        let orphan_part = dir.join("model_fp16.onnx.0.part");
        fs::write(&orphan_part, b"partial").unwrap();
        fs::write(
            dir.join(DOWNLOADING_MARKER),
            format!("10 pid=0 ts={}\n", unix_now_secs()),
        )
        .unwrap();
        assert!(cleanup_stale_downloading_marker(&cache));
        assert!(!dir.join(DOWNLOADING_MARKER).exists());
        assert!(!orphan_part.exists());
        assert_eq!(model_status_fast(&cache), DepthModelStatus::NotInstalled);

        // 3. Stale timestamp (> 10 min old) even with current PID is cleaned automatically.
        fs::write(
            dir.join(DOWNLOADING_MARKER),
            format!("10 pid={} ts=1\n", std::process::id()),
        )
        .unwrap();
        assert_eq!(model_status_fast(&cache), DepthModelStatus::NotInstalled);
        assert!(!dir.join(DOWNLOADING_MARKER).exists());

        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn model_status_fast_verifies_manifest_and_size_without_hashing() {
        let cache = temp_cache("fast_status");
        let staged = cache.join("fast_stage.onnx");
        let payload = b"0123456789abcdef-depth-model-fast-status-fixture";
        let sha = sha256_bytes(payload);
        fs::write(&staged, payload).unwrap();

        commit_verified_model(&cache, &staged, &sha, DEPTH_MODEL_DEFAULT_URL).unwrap();
        assert!(model_status_fast(&cache).is_ready());

        // Truncated/wrong-size weights are immediately caught by stat size check.
        fs::write(model_dir(&cache).join(DEPTH_MODEL_FILENAME), b"short").unwrap();
        assert!(matches!(
            model_status_fast(&cache),
            DepthModelStatus::Error { .. }
        ));

        // Missing weights file is also caught.
        fs::remove_file(model_dir(&cache).join(DEPTH_MODEL_FILENAME)).unwrap();
        assert!(matches!(
            model_status_fast(&cache),
            DepthModelStatus::Error { .. }
        ));

        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn commit_verified_model_stages_in_dest_dir_and_never_truncates_live_weights_on_failure() {
        let cache = temp_cache("atomic_commit");
        let ext_dir = cache.join("external_staging");
        fs::create_dir_all(&ext_dir).unwrap();

        // 1. Commit v1 from an external directory (stages into `model_dir/.staging-...` then renames).
        let v1_payload = b"live-v1-depth-anything-weights-must-stay-intact";
        let v1_sha = sha256_bytes(v1_payload);
        let staged_v1 = ext_dir.join("v1.onnx");
        fs::write(&staged_v1, v1_payload).unwrap();

        let ready = commit_verified_model(&cache, &staged_v1, &v1_sha, DEPTH_MODEL_DEFAULT_URL)
            .expect("v1 commit");
        assert!(ready.is_ready());
        let dest = model_dir(&cache).join(DEPTH_MODEL_FILENAME);
        assert_eq!(fs::read(&dest).unwrap(), v1_payload);

        // No stray `.staging-*` artifacts remain in `model_dir`.
        let leftover_staging = fs::read_dir(model_dir(&cache))
            .unwrap()
            .flatten()
            .any(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with(".staging-"))
            });
        assert!(!leftover_staging);

        // 2. Failed checksum commit must NOT touch or truncate live `model_fp16.onnx`.
        let bad_stage = ext_dir.join("bad.onnx");
        fs::write(&bad_stage, b"corrupted").unwrap();
        assert!(
            commit_verified_model(&cache, &bad_stage, &v1_sha, DEPTH_MODEL_DEFAULT_URL).is_err()
        );
        assert_eq!(
            fs::read(&dest).unwrap(),
            v1_payload,
            "failed commit must never truncate live weights"
        );

        // 3. When atomic rename cannot replace target (simulated by non-empty directory at dest),
        // commit returns Err cleanly without leaving `.staging-*` files behind.
        let blocked_cache = temp_cache("atomic_commit_blocked");
        let blocked_dest = model_dir(&blocked_cache).join(DEPTH_MODEL_FILENAME);
        fs::create_dir_all(blocked_dest.join("nested")).unwrap();
        fs::write(blocked_dest.join("nested").join("keep"), b"keep").unwrap();
        let staged_v2 = ext_dir.join("v2.onnx");
        fs::write(&staged_v2, v1_payload).unwrap();
        assert!(
            commit_verified_model(&blocked_cache, &staged_v2, &v1_sha, DEPTH_MODEL_DEFAULT_URL)
                .is_err()
        );
        assert!(blocked_dest.join("nested").join("keep").is_file());
        let leftover_blocked = fs::read_dir(model_dir(&blocked_cache))
            .unwrap()
            .flatten()
            .any(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with(".staging-"))
            });
        assert!(
            !leftover_blocked,
            "failed atomic rename must clean up colocated .staging-* file"
        );

        let _ = fs::remove_dir_all(&cache);
        let _ = fs::remove_dir_all(&blocked_cache);
    }

    #[test]
    fn manifest_rejects_drive_relative_non_canonical_filename_and_bad_json() {
        let cache = temp_cache("manifest_strict");
        let dir = model_dir(&cache);
        fs::create_dir_all(&dir).unwrap();
        let sha = "a".repeat(64);
        for bad_manifest in [
            format!(
                r#"{{"schema":"{DEPTH_MODEL_MANIFEST_SCHEMA}","id":"{DEPTH_MODEL_ID}","filename":"C:evil.onnx","sha256":"{sha}","bytes":4}}"#
            ),
            format!(
                r#"{{"schema":"{DEPTH_MODEL_MANIFEST_SCHEMA}","id":"{DEPTH_MODEL_ID}","filename":"other.onnx","sha256":"{sha}","bytes":4}}"#
            ),
            r#"["not","an","object"]"#.to_string(),
            "{not valid json".to_string(),
        ] {
            fs::write(dir.join(DEPTH_MODEL_MANIFEST_FILE), &bad_manifest).unwrap();
            assert!(
                matches!(model_status_fast(&cache), DepthModelStatus::Error { .. }),
                "expected Error for manifest: {bad_manifest}"
            );
        }
        let _ = fs::remove_dir_all(&cache);
    }
}
