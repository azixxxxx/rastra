//! Non-blocking cancellable background apply & verified download worker (`P1-08`, `P2-11`).
//!
//! Keeps catalog/Wallhaven downloads, SHA-256 verification, DiskCache pinning/unpinning,
//! and IPC apply strictly off the GUI event thread so clicking an uncached wallpaper never
//! freezes the UI or hangs on exit.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::cache::{CachePut, unix_now};
use bp_catalog::index::index_v2::{V2Details, V2Manifest};
use bp_catalog::license::is_license_allowed;
use bp_catalog::url::{is_allowed_host, is_byok_asset_url, is_catalog_asset_url};
use bp_catalog::{CacheConfig, DiskCache, Entry, IMAGE_MAX_BYTES, verify_file};
use bp_core::config::ScaleMode;
use bp_core::effects::FxConfigV2;
use bp_host::{BP_CAP_HTTP_STREAM, BP_OK, LiveHost, WallpaperHost, has_cap};

use crate::catalog_runtime::{HostHttpFetcher, resolve_v2_detail};
use crate::commands::{AppEnv, ipc_send_with_autospawn, prepare_apply_request_v2};
use crate::gui::wake_signal::WakeSignal;

use bp_ui::virtual_grid::AssetId;

const WORKER_DROP_GRACE: Duration = Duration::from_millis(600);

/// Source payload passed to the background apply worker.
#[derive(Clone)]
pub enum ApplyTargetSource {
    /// Local file path or built-in `shader:<id>`.
    Local(String),
    /// Built-in v1 curated catalog entry (already has URL + expected SHA-256).
    CatalogV1(Entry),
    /// External v2 curated catalog entry (lazily resolves `details-XX.lz4` on apply).
    CatalogV2 {
        bucket_root: PathBuf,
        local_v2_dir: Option<PathBuf>,
        manifest: Arc<V2Manifest>,
        entry_id: String,
        title: String,
        source: String,
        license: String,
        width: u32,
        height: u32,
        luma: f64,
        shard_id: u16,
        detail_index: u16,
    },
    /// Verified opt-in Wallhaven community item (downloaded from `w.wallhaven.cc` without API key).
    Wallhaven {
        id: String,
        master_url: String,
    },
    /// Verified v2.1 extra source item (`PolyHaven`, `SpaceFeeds`, `Konachan`, `AlphaCoders`).
    ExtraSource {
        id: String,
        master_url: String,
    },
}

/// One queued apply job.
pub struct ApplyJob {
    pub generation: u64,
    pub asset_id: AssetId,
    pub title: String,
    pub source: ApplyTargetSource,
    pub display_id: String,
    pub scale_mode: ScaleMode,
    pub fps_limit: i32,
    pub render_scale: f32,
    pub shader_speed: f32,
    pub volume: i32,
    pub muted: bool,
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
    pub fx: FxConfigV2,
    pub socket_path: String,
    pub env: AppEnv,
    pub prev_pinned_catalog_id: Option<String>,
}

/// Completed background apply result returned to the GUI thread.
pub struct ApplyOutcome {
    pub generation: u64,
    pub asset_id: AssetId,
    pub ok: bool,
    pub status: String,
    pub applied_target: Option<String>,
    pub pinned_catalog_id: Option<String>,
}

struct SharedState {
    pending: Option<ApplyJob>,
    shutdown: bool,
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if let Ok(mut done) = self.0.0.lock() {
            *done = true;
            self.0.1.notify_all();
        }
    }
}

/// Cancellable background worker for wallpaper downloads & IPC apply (`P1-08`).
pub struct ApplyWorker {
    latest_gen: Arc<AtomicU64>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    tx: Sender<ApplyOutcome>,
    rx: Receiver<ApplyOutcome>,
    handle: Option<JoinHandle<()>>,
}

impl ApplyWorker {
    #[allow(dead_code)]
    pub fn spawn() -> Self {
        Self::spawn_with_wake(None)
    }

    pub(crate) fn spawn_with_wake(wake: Option<Arc<WakeSignal>>) -> Self {
        let latest_gen = Arc::new(AtomicU64::new(0));
        let shared = Arc::new((
            Mutex::new(SharedState {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<ApplyOutcome>();

        let gen_bg = Arc::clone(&latest_gen);
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let tx_bg = tx.clone();
        let handle = match thread::Builder::new()
            .name("rastra-apply-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(gen_bg, shared_bg, tx_bg, wake);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn apply worker thread: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        Self {
            latest_gen,
            shared,
            done,
            tx,
            rx,
            handle,
        }
    }

    /// Submit a new apply job, cancelling/superseding any earlier pending or in-flight request.
    pub fn submit(&self, mut job: ApplyJob) -> u64 {
        let generation = self.latest_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        job.generation = generation;
        let worker_dead = self.handle.is_none() || self.done.0.lock().is_ok_and(|d| *d);
        if worker_dead {
            let outcome = ApplyOutcome {
                generation,
                asset_id: job.asset_id,
                ok: false,
                status: "APPLY ERR: WORKER UNAVAILABLE".to_string(),
                applied_target: None,
                pinned_catalog_id: job.prev_pinned_catalog_id,
            };
            if let Err(e) = self.tx.send(outcome) {
                eprintln!("rastra: apply outcome channel closed: {e}");
            }
            return generation;
        }
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = Some(job);
            self.shared.1.notify_all();
        }
        generation
    }

    pub fn current_generation(&self) -> u64 {
        self.latest_gen.load(Ordering::SeqCst)
    }

    /// Cancel any pending or in-flight apply job and drain queued outcomes immediately
    /// (used during Strict Instant Purge on `ContentPurity` step-down).
    pub fn cancel(&self) -> u64 {
        let generation = self
            .latest_gen
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = None;
            self.shared.1.notify_all();
        }
        while self.rx.try_recv().is_ok() {}
        generation
    }

    /// Non-blocking drain of completed outcomes matching the active generation.
    pub fn poll_latest(&self) -> Option<ApplyOutcome> {
        let cur = self.current_generation();
        let mut out = None;
        while let Ok(res) = self.rx.try_recv() {
            if res.generation == cur {
                out = Some(res);
            }
        }
        out
    }
}

impl Drop for ApplyWorker {
    fn drop(&mut self) {
        self.latest_gen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut st) = self.shared.0.lock() {
            st.shutdown = true;
            st.pending = None;
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut wait_left = WORKER_DROP_GRACE;
            let mut ok = *finished;
            while !ok && !wait_left.is_zero() {
                let start = Instant::now();
                match self.done.1.wait_timeout(finished, wait_left) {
                    Ok((next, _)) => {
                        finished = next;
                        ok = *finished;
                        wait_left = wait_left.saturating_sub(start.elapsed());
                    }
                    Err(_) => break,
                }
            }
            ok
        } else {
            false
        };
        if exited {
            if handle.join().is_err() {
                eprintln!("rastra: apply worker panicked on shutdown");
            }
        } else {
            eprintln!("rastra: apply worker still finishing download on exit; detaching");
            drop(handle);
        }
    }
}

fn worker_loop(
    latest_gen: Arc<AtomicU64>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: Sender<ApplyOutcome>,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    let mut shard_cache: HashMap<String, Arc<V2Details>> = HashMap::new();
    let mut shard_order: std::collections::VecDeque<String> = std::collections::VecDeque::new();

    loop {
        let job = {
            let (lock, cv) = &*shared;
            let Ok(mut st) = lock.lock() else {
                return;
            };
            while st.pending.is_none() && !st.shutdown {
                let Ok((next, _)) = cv.wait_timeout(st, Duration::from_millis(250)) else {
                    return;
                };
                st = next;
            }
            if st.shutdown {
                return;
            }
            let Some(j) = st.pending.take() else {
                continue;
            };
            j
        };

        if latest_gen.load(Ordering::SeqCst) != job.generation {
            continue;
        }

        let outcome =
            execute_apply_job(&job, &latest_gen, &host, &mut shard_cache, &mut shard_order);
        if latest_gen.load(Ordering::SeqCst) == job.generation {
            if let Err(e) = tx.send(outcome) {
                eprintln!("rastra: apply outcome channel closed: {e}");
            } else if let Some(w) = &wake {
                w.notify();
            }
        }
    }
}

fn is_stale(latest_gen: &AtomicU64, generation: u64) -> bool {
    latest_gen.load(Ordering::SeqCst) != generation
}

fn decode_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn media_ext_for_url(url: &str, default_ext: &'static str) -> &'static str {
    let base = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    for ext in ["png", "jpg", "jpeg", "webp", "mp4", "mov", "webm", "mkv"] {
        if base.ends_with(&format!(".{ext}")) {
            return ext;
        }
    }
    default_ext
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Atomically publish `obj_path` at `resolved_path` via unique temp hardlink/copy + rename so
/// concurrent callers can never open an existing hardlinked inode with `O_TRUNC`.
fn publish_resolved_atomically(obj_path: &Path, resolved_path: &Path) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let parent = resolved_path
        .parent()
        .ok_or_else(|| "invalid resolved path".to_string())?;
    let name = resolved_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let link_res = fs::hard_link(obj_path, &tmp);
    if link_res.is_err()
        && let Err(e) = fs::copy(obj_path, &tmp)
    {
        if let Err(rm_err) = fs::remove_file(&tmp)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to clean temp resolved copy: {rm_err}");
        }
        return Err(format!("cache link/copy failed: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, resolved_path) {
        if let Err(rm_err) = fs::remove_file(&tmp)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove temp resolved file: {rm_err}");
        }
        return Err(format!("cache resolved rename failed: {e}"));
    }
    Ok(())
}

/// Resolve a catalog `Entry` into a verified local file path with `P2-11` cached-file SHA-256
/// re-verification. Pin transitions are committed transactionally by
/// [`commit_catalog_pin_transition`] only AFTER apply succeeds.
pub(crate) fn resolve_verified_catalog_entry(
    entry: &Entry,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    // D05-P1-05: enforce host allowlist, license whitelist, and digest format BEFORE any network I/O.
    if !is_catalog_asset_url(&entry.master_url) {
        return Err("catalog master URL host rejected".to_string());
    }
    if !is_license_allowed(&entry.license) {
        return Err(format!("catalog license rejected: {}", entry.license));
    }
    let expected = decode_sha256_hex(&entry.sha256)
        .ok_or_else(|| "invalid catalog entry sha256".to_string())?;

    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let mut cache = DiskCache::open(CacheConfig::default_at(&cache_root))
        .map_err(|e| format!("cache open failed: {e}"))?;
    let cap = cache
        .config()
        .cap_for_kind(&entry.kind)
        .map_err(|e| format!("invalid catalog kind: {e}"))?;
    let now = unix_now();

    let resolved_dir = cache_root.join("resolved");
    let default_ext = if entry.kind == "video" { "mp4" } else { "jpg" };
    let sha_tag = &entry.sha256[..16];
    let resolved_path = resolved_dir.join(format!(
        "{}-{sha_tag}.{}",
        sanitize_id(&entry.id),
        media_ext_for_url(&entry.master_url, default_ext)
    ));

    // P2-11: verify cached file digest before reusing it; redownload if missing or corrupted.
    let cached_verified = cache.path_for(&entry.id).and_then(|existing| {
        if verify_file(&existing, &entry.sha256, cap).is_ok() {
            if let Err(e) = cache.touch(&entry.id, now) {
                eprintln!("rastra: cache touch failed for {}: {e}", entry.id);
            }
            Some(existing)
        } else {
            eprintln!(
                "rastra: cached catalog file {} failed SHA-256 verification; re-downloading",
                entry.id
            );
            if let Err(e) = fs::remove_file(&existing)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("rastra: failed to remove corrupt cached file: {e}");
            }
            if let Err(e) = fs::remove_file(&resolved_path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("rastra: failed to remove stale resolved file: {e}");
            }
            None
        }
    });

    let obj_path = if let Some(existing) = cached_verified {
        existing
    } else {
        if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
            return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
        }
        let objects_dir = cache_root.join("objects");
        fs::create_dir_all(&objects_dir)
            .map_err(|e| format!("cache objects dir failed: {e}"))?;
        let dest = objects_dir.join(&entry.sha256);
        let dest_str = dest.to_string_lossy().into_owned();
        let dl = host
            .http_download_ex(&entry.master_url, &dest_str, cap, 120_000, Some(&expected), &[])
            .map_err(|code| format!("download failed ({code})"))?;
        if dl.err_code != BP_OK || (dl.http_status != 0 && dl.http_status != 200) {
            return Err(format!("download HTTP {}", dl.http_status));
        }
        let mut fetcher = HostHttpFetcher::new(host);
        let outcome = match cache.put(&mut fetcher, &CachePut::from_entry(entry), now) {
            Ok(o) => o,
            Err(e) => {
                if let Err(rm_err) = fs::remove_file(&dest)
                    && rm_err.kind() != std::io::ErrorKind::NotFound
                {
                    eprintln!("rastra: failed to remove unindexed download: {rm_err}");
                }
                return Err(format!("cache index commit failed: {e}"));
            }
        };
        outcome.path
    };

    fs::create_dir_all(&resolved_dir).map_err(|e| format!("cache resolved dir failed: {e}"))?;
    let need_publish = !resolved_path.is_file()
        || verify_file(&resolved_path, &entry.sha256, cap).is_err();
    if need_publish {
        publish_resolved_atomically(&obj_path, &resolved_path)?;
    }
    Ok(resolved_path.to_string_lossy().into_owned())
}

/// Transactionally commit catalog pin state in a single atomic `index.json` save after apply
/// succeeds: pin `new_pinned_id` (if any) and unpin every other catalog entry (eliminates
/// cross-restart and overlapping-apply pin leaks).
fn commit_catalog_pin_transition(
    _prev_pinned_id: Option<&str>,
    new_pinned_id: Option<&str>,
    env: &AppEnv,
) {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    if new_pinned_id.is_none() && !cache_root.join("index.json").is_file() {
        return;
    }
    let mut cache = match DiskCache::open(CacheConfig::default_at(&cache_root)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rastra: failed to open catalog cache for pin commit: {e}");
            return;
        }
    };
    if let Err(e) = cache.replace_pins(new_pinned_id) {
        eprintln!("rastra: failed to commit catalog pin transition ({new_pinned_id:?}): {e}");
    }
}

/// Deterministic on-disk cache path for a Wallhaven full-resolution master.
pub(crate) fn wallhaven_master_cache_path(id: &str, master_url: &str, env: &AppEnv) -> PathBuf {
    let dir = PathBuf::from(env.catalog_cache_dir()).join("wallhaven");
    let ext = media_ext_for_url(master_url, "jpg");
    dir.join(format!("{}.{ext}", sanitize_id(id)))
}

/// Deterministic on-disk cache path for an ExtraSource full-resolution master.
pub(crate) fn extra_source_master_cache_path(id: &str, master_url: &str, env: &AppEnv) -> PathBuf {
    let dir = PathBuf::from(env.catalog_cache_dir()).join("extra_sources");
    let ext = media_ext_for_url(master_url, "jpg");
    dir.join(format!("{}.{ext}", sanitize_id(id)))
}

/// Return an already-cached local master file if present & within size limits (zero network).
pub(crate) fn existing_cached_master(path: &Path) -> Option<PathBuf> {
    if path.is_file() && fs::metadata(path).is_ok_and(|m| m.len() > 0 && m.len() <= IMAGE_MAX_BYTES)
    {
        Some(path.to_path_buf())
    } else {
        None
    }
}

pub(crate) fn download_wallhaven_master(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    if !is_allowed_host(master_url, &["w.wallhaven.cc"]) {
        return Err("Wallhaven master URL host rejected".to_string());
    }
    let dest = wallhaven_master_cache_path(id, master_url, env);
    if let Some(existing) = existing_cached_master(&dest) {
        return Ok(existing.to_string_lossy().into_owned());
    }
    if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("wallhaven cache dir failed: {e}"))?;
    }
    let dest_str = dest.to_string_lossy().into_owned();
    // Never pass X-API-Key to CDN host `w.wallhaven.cc`.
    let res = host
        .http_download_ex(master_url, &dest_str, IMAGE_MAX_BYTES, 90_000, None, &[])
        .map_err(|code| format!("Wallhaven download failed ({code})"))?;
    if res.err_code != BP_OK || (res.http_status != 0 && res.http_status != 200) {
        return Err(format!("Wallhaven download HTTP {}", res.http_status));
    }
    if res.bytes_written == 0 || res.sha256_hex.len() != 64 {
        if let Err(rm_err) = fs::remove_file(&dest)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove incomplete Wallhaven master: {rm_err}");
        }
        return Err("Wallhaven download integrity incomplete".to_string());
    }
    // Verify file on disk matches the streaming SHA-256 computed by the native transport.
    if let Err(e) = verify_file(Path::new(&dest), &res.sha256_hex, IMAGE_MAX_BYTES) {
        if let Err(rm_err) = fs::remove_file(&dest)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove unverified Wallhaven master: {rm_err}");
        }
        return Err(format!("Wallhaven downloaded file verification failed: {e}"));
    }
    Ok(dest_str)
}

/// Download & verify a full-resolution master from any of the 4 v2.1 extra sources
/// (`PolyHaven`, `SpaceFeeds`, `Konachan`, `AlphaCoders`). Shared between Studio & Apply.
pub(crate) fn download_extra_source_master(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    if !is_catalog_asset_url(master_url) && !is_byok_asset_url(master_url) {
        return Err("Extra source master URL host rejected".to_string());
    }
    let dest = extra_source_master_cache_path(id, master_url, env);
    if let Some(existing) = existing_cached_master(&dest) {
        return Ok(existing.to_string_lossy().into_owned());
    }
    if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("extra source cache dir failed: {e}"))?;
    }
    let dest_str = dest.to_string_lossy().into_owned();
    // Never send API credentials to asset CDN hosts.
    let res = host
        .http_download_ex(master_url, &dest_str, IMAGE_MAX_BYTES, 90_000, None, &[])
        .map_err(|code| format!("Extra source download failed ({code})"))?;
    if res.err_code != BP_OK || (res.http_status != 0 && res.http_status != 200) {
        return Err(format!("Extra source download HTTP {}", res.http_status));
    }
    if res.bytes_written == 0 || res.sha256_hex.len() != 64 {
        if let Err(rm_err) = fs::remove_file(&dest)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove incomplete extra-source master: {rm_err}");
        }
        return Err("Extra source download integrity incomplete".to_string());
    }
    if let Err(e) = verify_file(Path::new(&dest), &res.sha256_hex, IMAGE_MAX_BYTES) {
        if let Err(rm_err) = fs::remove_file(&dest)
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove unverified extra-source master: {rm_err}");
        }
        return Err(format!(
            "Extra source downloaded file verification failed: {e}"
        ));
    }
    Ok(dest_str)
}

fn execute_apply_job(
    job: &ApplyJob,
    latest_gen: &AtomicU64,
    host: &dyn WallpaperHost,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut std::collections::VecDeque<String>,
) -> ApplyOutcome {
    let mut new_pinned_id: Option<String> = None;

    let resolved_target = match &job.source {
        ApplyTargetSource::Local(target) => Ok(target.clone()),
        ApplyTargetSource::CatalogV1(entry) => {
            new_pinned_id = Some(entry.id.clone());
            resolve_verified_catalog_entry(entry, host, &job.env)
        }
        ApplyTargetSource::CatalogV2 {
            bucket_root,
            local_v2_dir,
            manifest,
            entry_id,
            title,
            source,
            license,
            width,
            height,
            luma,
            shard_id,
            detail_index,
        } => {
            new_pinned_id = Some(entry_id.clone());
            let res = resolve_v2_detail(
                bucket_root,
                local_v2_dir.as_deref(),
                manifest,
                *shard_id,
                *detail_index,
                shard_cache,
                Some(host),
            );
            crate::gui::cap_shard_cache_lru(shard_cache, shard_order, *shard_id);
            res.and_then(|detail| {
                if is_stale(latest_gen, job.generation) {
                    return Err("cancelled".to_string());
                }
                let entry = Entry {
                    id: entry_id.clone(),
                    title: title.clone(),
                    source: source.clone(),
                    collection: "Curated v2".to_string(),
                    kind: "image".to_string(),
                    master_url: detail.master_url,
                    thumb_480_url: detail.thumb_url,
                    lqip_b64: String::new(),
                    sha256: detail.sha256,
                    dhash64: format!("{:016x}", detail.dhash64),
                    width: *width,
                    height: *height,
                    luma: *luma,
                    license: license.clone(),
                    attribution: detail.attribution,
                    default_fx: detail.default_fx,
                };
                resolve_verified_catalog_entry(&entry, host, &job.env)
            })
        }
        ApplyTargetSource::Wallhaven { id, master_url } => {
            download_wallhaven_master(id, master_url, host, &job.env)
        }
        ApplyTargetSource::ExtraSource { id, master_url } => {
            download_extra_source_master(id, master_url, host, &job.env)
        }
    };

    if is_stale(latest_gen, job.generation) {
        return ApplyOutcome {
            generation: job.generation,
            asset_id: job.asset_id,
            ok: false,
            status: "CANCELLED".to_string(),
            applied_target: None,
            pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
        };
    }

    let effective_target = match resolved_target {
        Ok(path) => path,
        Err(e) => {
            return ApplyOutcome {
                generation: job.generation,
                asset_id: job.asset_id,
                ok: false,
                status: format!("CATALOG ERR: {e}"),
                applied_target: None,
                pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
            };
        }
    };

    if is_stale(latest_gen, job.generation) {
        return ApplyOutcome {
            generation: job.generation,
            asset_id: job.asset_id,
            ok: false,
            status: "CANCELLED".to_string(),
            applied_target: None,
            pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
        };
    }

    match prepare_apply_request_v2(
        1,
        &effective_target,
        &job.display_id,
        job.scale_mode,
        job.fps_limit,
        job.render_scale,
        job.shader_speed,
        job.volume,
        job.muted,
        job.pause_fullscreen,
        job.pause_battery,
        Some(&job.fx),
        &job.env,
    ) {
        Ok(req) => {
            if is_stale(latest_gen, job.generation) {
                return ApplyOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    ok: false,
                    status: "CANCELLED".to_string(),
                    applied_target: None,
                    pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
                };
            }
            let exe = host.current_exe_path();
            let resp = ipc_send_with_autospawn(&job.socket_path, &exe, &req, host);
            if is_stale(latest_gen, job.generation) {
                return ApplyOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    ok: false,
                    status: "CANCELLED".to_string(),
                    applied_target: None,
                    pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
                };
            }
            if resp.ok {
                commit_catalog_pin_transition(
                    job.prev_pinned_catalog_id.as_deref(),
                    new_pinned_id.as_deref(),
                    &job.env,
                );
                ApplyOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    ok: true,
                    status: format!("APPLIED {}", job.title),
                    applied_target: Some(effective_target),
                    pinned_catalog_id: new_pinned_id,
                }
            } else {
                ApplyOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    ok: false,
                    status: format!("APPLY ERR: {}", resp.error_code),
                    applied_target: None,
                    pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
                }
            }
        }
        Err(e) => ApplyOutcome {
            generation: job.generation,
            asset_id: job.asset_id,
            ok: false,
            status: format!("PREPARE ERR: {}", e.code),
            applied_target: None,
            pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_catalog::sha256::sha256_hex;

    #[test]
    fn p2_11_verifies_cached_digest_and_unpins_replaced_item() {
        let dir = std::env::temp_dir().join(format!(
            "rastra-p2-11-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&dir);
        let cache_root = dir.join("cache");
        let mut cache = DiskCache::open(CacheConfig::default_at(&cache_root)).unwrap();

        let body_a = b"verified-wallpaper-alpha-bytes".to_vec();
        let sha_a = sha256_hex(&body_a);
        let body_b = b"verified-wallpaper-beta-bytes".to_vec();
        let sha_b = sha256_hex(&body_b);

        let make_entry = |id: &str, sha: &str| Entry {
            id: id.into(),
            title: id.into(),
            source: "NASA".into(),
            collection: "Orbital 8K".into(),
            kind: "image".into(),
            master_url: format!("https://images-assets.nasa.gov/image/{id}/{id}.jpg"),
            thumb_480_url: format!("https://images-assets.nasa.gov/image/{id}/{id}~thumb.jpg"),
            lqip_b64: String::new(),
            sha256: sha.into(),
            dhash64: "0123456789abcdef".into(),
            width: 3840,
            height: 2160,
            luma: 0.4,
            license: "US-PD".into(),
            attribution: "NASA".into(),
            default_fx: "none".into(),
        };

        let entry_a = make_entry("item-a", &sha_a);
        let entry_b = make_entry("item-b", &sha_b);
        let mut mem = bp_catalog::fetcher::MemoryFetcher::default();
        mem.insert(&entry_a.master_url, 200, body_a.clone());
        mem.insert(&entry_b.master_url, 200, body_b.clone());
        cache.put(&mut mem, &CachePut::from_entry(&entry_a), 100).unwrap();
        cache.put(&mut mem, &CachePut::from_entry(&entry_b), 100).unwrap();
        cache.set_pinned("item-a", true).unwrap();
        drop(cache);

        let env = AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        // Point env.catalog_cache_dir() -> `<home>/.cache/rastra/catalog` by copying cache there.
        let env_cache = PathBuf::from(env.catalog_cache_dir());
        fs::create_dir_all(env_cache.parent().unwrap()).unwrap();
        fs::rename(&cache_root, &env_cache).unwrap();

        let mock_host = bp_host::MockHost::default();
        // Resolving cached item-b verifies digest without prematurely mutating pins.
        let resolved = resolve_verified_catalog_entry(&entry_b, &mock_host, &env)
            .expect("verified cached item-b resolves");
        assert!(Path::new(&resolved).is_file());

        let before_commit = DiskCache::open(CacheConfig::default_at(&env_cache)).unwrap();
        assert!(
            before_commit
                .entries()
                .iter()
                .find(|e| e.key == "item-a")
                .unwrap()
                .pinned,
            "item-a must remain pinned until apply succeeds"
        );
        assert!(
            !before_commit
                .entries()
                .iter()
                .find(|e| e.key == "item-b")
                .unwrap()
                .pinned,
            "item-b must not be pinned before apply succeeds"
        );
        drop(before_commit);

        // Committing the pin transition after apply succeeds swaps item-a -> item-b.
        commit_catalog_pin_transition(Some("item-a"), Some("item-b"), &env);

        let reopened = DiskCache::open(CacheConfig::default_at(&env_cache)).unwrap();
        let meta_a = reopened
            .entries()
            .iter()
            .find(|e| e.key == "item-a")
            .expect("item-a present");
        let meta_b = reopened
            .entries()
            .iter()
            .find(|e| e.key == "item-b")
            .expect("item-b present");
        assert!(!meta_a.pinned, "replaced catalog item-a must be unpinned");
        assert!(meta_b.pinned, "newly applied catalog item-b must be pinned");

        // Tamper with cached bytes of item-b -> digest verification catches corruption!
        let obj_b = reopened.path_for("item-b").unwrap();
        drop(reopened);
        fs::write(&obj_b, b"corrupted-bytes").unwrap();
        // MockHost has BP_CAP_HTTP_STREAM set, its default http_download_ex returns Err(UNSUPPORTED),
        // confirming that tampered cache was rejected and NOT silently reused!
        let err = resolve_verified_catalog_entry(&entry_b, &mock_host, &env)
            .expect_err("corrupt cached file must not be silently applied");
        assert!(err.contains("download failed"), "unexpected error: {err}");
        assert!(!obj_b.exists(), "corrupt cached object must be removed");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2_5_transactional_pin_preserved_on_apply_error_and_swapped_on_success() {
        use bp_host::{
            BP_CAP_IPC_NATIVE, BP_ERR_UNSUPPORTED, BpErr, MonitorInfo, RenderImageFxOpts,
            RunShaderOpts, RunVideoOpts, RunWebOpts,
        };
        use std::sync::atomic::AtomicBool;

        struct ApplyIpcHost {
            succeed_ipc: AtomicBool,
        }

        impl WallpaperHost for ApplyIpcHost {
            fn host_caps(&self) -> u64 { BP_CAP_IPC_NATIVE | BP_CAP_HTTP_STREAM }
            fn platform_os(&self) -> i32 { 1 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> {
                if self.succeed_ipc.load(Ordering::SeqCst) {
                    Ok(r#"{"v":1,"id":1,"ok":true,"data":{}}"#.into())
                } else {
                    Ok(r#"{"v":1,"id":1,"ok":false,"error":"APPLY_FAILED"}"#.into())
                }
            }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
        }

        let dir = std::env::temp_dir().join(format!(
            "rastra-p2-5-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&dir);
        let env = AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let env_cache = PathBuf::from(env.catalog_cache_dir());
        let mut cache = DiskCache::open(CacheConfig::default_at(&env_cache)).unwrap();

        let body_a = b"alpha-image-bytes".to_vec();
        let sha_a = sha256_hex(&body_a);
        let body_b = b"beta-image-bytes".to_vec();
        let sha_b = sha256_hex(&body_b);
        let make_entry = |id: &str, sha: &str| Entry {
            id: id.into(),
            title: id.into(),
            source: "NASA".into(),
            collection: "Orbital 8K".into(),
            kind: "image".into(),
            master_url: format!("https://images-assets.nasa.gov/image/{id}/{id}.jpg"),
            thumb_480_url: format!("https://images-assets.nasa.gov/image/{id}/{id}~thumb.jpg"),
            lqip_b64: String::new(),
            sha256: sha.into(),
            dhash64: "0123456789abcdef".into(),
            width: 3840,
            height: 2160,
            luma: 0.4,
            license: "US-PD".into(),
            attribution: "NASA".into(),
            default_fx: "none".into(),
        };
        let entry_a = make_entry("item-a", &sha_a);
        let entry_b = make_entry("item-b", &sha_b);
        let mut mem = bp_catalog::fetcher::MemoryFetcher::default();
        mem.insert(&entry_a.master_url, 200, body_a);
        mem.insert(&entry_b.master_url, 200, body_b);
        cache.put(&mut mem, &CachePut::from_entry(&entry_a), 100).unwrap();
        cache.put(&mut mem, &CachePut::from_entry(&entry_b), 100).unwrap();
        cache.set_pinned("item-a", true).unwrap();
        drop(cache);

        let is_pinned = |id: &str| -> bool {
            let c = DiskCache::open(CacheConfig::default_at(&env_cache)).unwrap();
            c.entries().iter().find(|e| e.key == id).unwrap().pinned
        };
        let mk_job = |source: ApplyTargetSource, prev: Option<&str>| ApplyJob {
            generation: 1,
            asset_id: 1,
            title: "Test".into(),
            source,
            display_id: "all".into(),
            scale_mode: ScaleMode::Fill,
            fps_limit: 60,
            render_scale: 1.0,
            shader_speed: 1.0,
            volume: 0,
            muted: true,
            pause_fullscreen: true,
            pause_battery: true,
            fx: FxConfigV2::default(),
            socket_path: "/tmp/nonexistent.sock".into(),
            env: env.clone(),
            prev_pinned_catalog_id: prev.map(str::to_string),
        };

        let latest_gen = AtomicU64::new(1);
        let mut shard_cache = HashMap::new();
        let mut shard_order = std::collections::VecDeque::new();
        let host = ApplyIpcHost { succeed_ipc: AtomicBool::new(false) };

        // 1. Wallhaven download error preserves `item-a` pin on disk and in ApplyOutcome.
        let wh_out = execute_apply_job(
            &mk_job(
                ApplyTargetSource::Wallhaven {
                    id: "wh1".into(),
                    master_url: "https://w.wallhaven.cc/full/ab/wallhaven-ab1234.jpg".into(),
                },
                Some("item-a"),
            ),
            &latest_gen,
            &host,
            &mut shard_cache,
            &mut shard_order,
        );
        assert!(!wh_out.ok);
        assert_eq!(wh_out.pinned_catalog_id.as_deref(), Some("item-a"));
        assert!(is_pinned("item-a"), "item-a must stay pinned after Wallhaven error");

        // 2. Local apply IPC failure preserves `item-a` pin.
        let local_err = execute_apply_job(
            &mk_job(ApplyTargetSource::Local("shader:aurora".into()), Some("item-a")),
            &latest_gen,
            &host,
            &mut shard_cache,
            &mut shard_order,
        );
        assert!(!local_err.ok);
        assert_eq!(local_err.pinned_catalog_id.as_deref(), Some("item-a"));
        assert!(is_pinned("item-a"), "item-a must stay pinned after local IPC error");

        // 3. CatalogV1 apply IPC failure preserves `item-a` pin and does NOT pin `item-b`.
        let cat_err = execute_apply_job(
            &mk_job(ApplyTargetSource::CatalogV1(entry_b.clone()), Some("item-a")),
            &latest_gen,
            &host,
            &mut shard_cache,
            &mut shard_order,
        );
        assert!(!cat_err.ok);
        assert_eq!(cat_err.pinned_catalog_id.as_deref(), Some("item-a"));
        assert!(is_pinned("item-a"), "item-a must stay pinned after catalog IPC error");
        assert!(!is_pinned("item-b"), "item-b must not be pinned after catalog IPC error");

        // 4. CatalogV1 apply IPC success commits pin swap (`item-a` unpinned, `item-b` pinned).
        host.succeed_ipc.store(true, Ordering::SeqCst);
        let cat_ok = execute_apply_job(
            &mk_job(ApplyTargetSource::CatalogV1(entry_b), Some("item-a")),
            &latest_gen,
            &host,
            &mut shard_cache,
            &mut shard_order,
        );
        assert!(cat_ok.ok, "got status: {}", cat_ok.status);
        assert_eq!(cat_ok.pinned_catalog_id.as_deref(), Some("item-b"));
        assert!(!is_pinned("item-a"), "item-a must be unpinned after replacement succeeds");
        assert!(is_pinned("item-b"), "item-b must be pinned after replacement succeeds");

        // 5. Local apply IPC success unpins `item-b` and clears active pinned catalog id.
        let local_ok = execute_apply_job(
            &mk_job(ApplyTargetSource::Local("shader:aurora".into()), Some("item-b")),
            &latest_gen,
            &host,
            &mut shard_cache,
            &mut shard_order,
        );
        assert!(local_ok.ok, "got status: {}", local_ok.status);
        assert_eq!(local_ok.pinned_catalog_id, None);
        assert!(!is_pinned("item-b"), "item-b must be unpinned after local apply succeeds");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disallowed_catalog_host_is_rejected_before_download() {
        let dir = std::env::temp_dir().join(format!(
            "rastra-apply-ssrf-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&dir);
        let env = AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let bad_entry = Entry {
            id: "evil-1".into(),
            title: "Evil".into(),
            source: "Evil".into(),
            collection: "Test".into(),
            kind: "image".into(),
            master_url: "https://evil.example/payload.jpg".into(),
            thumb_480_url: "https://evil.example/thumb.jpg".into(),
            lqip_b64: String::new(),
            sha256: "a".repeat(64),
            dhash64: "0123456789abcdef".into(),
            width: 3840,
            height: 2160,
            luma: 0.4,
            license: "US-PD".into(),
            attribution: "Test".into(),
            default_fx: "none".into(),
        };
        let mock_host = bp_host::MockHost::default();
        let err = resolve_verified_catalog_entry(&bad_entry, &mock_host, &env)
            .expect_err("disallowed host must fail before download");
        assert!(
            err.contains("host rejected"),
            "expected host rejection before network, got: {err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
