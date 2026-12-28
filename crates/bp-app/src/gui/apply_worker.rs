//! Non-blocking cancellable background apply & verified download worker (`P1-08`, `P2-11`).
//!
//! Keeps catalog/Wallhaven downloads, SHA-256 verification, DiskCache pinning/unpinning,
//! and IPC apply strictly off the GUI event thread so clicking an uncached wallpaper never
//! freezes the UI or hangs on exit.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io;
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

use crate::catalog_runtime::{
    HostHttpFetcher, ensure_safe_dir, is_regular_file, is_regular_meta, remove_file_retry,
    rename_replace_retry, resolve_v2_detail,
};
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

struct ActiveJobInfo {
    generation: u64,
    asset_id: AssetId,
    prev_pinned_catalog_id: Option<String>,
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let mut done = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.0.1.notify_all();
    }
}

/// Cancellable background worker for wallpaper downloads & IPC apply (`P1-08`).
pub struct ApplyWorker {
    latest_gen: Arc<AtomicU64>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    commit_gate: Arc<Mutex<()>>,
    active_job: Mutex<Option<ActiveJobInfo>>,
    wake: Option<Arc<WakeSignal>>,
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
        let commit_gate = Arc::new(Mutex::new(()));
        let (tx, rx) = mpsc::channel::<ApplyOutcome>();

        let gen_bg = Arc::clone(&latest_gen);
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let gate_bg = Arc::clone(&commit_gate);
        let tx_bg = tx.clone();
        let wake_bg = wake.clone();
        let handle = match thread::Builder::new()
            .name("rastra-apply-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(gen_bg, shared_bg, gate_bg, tx_bg, wake_bg);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn apply worker thread: {e}");
                let mut d = done.0.lock().unwrap_or_else(|p| p.into_inner());
                *d = true;
                None
            }
        };

        Self {
            latest_gen,
            shared,
            done,
            commit_gate,
            active_job: Mutex::new(None),
            wake,
            tx,
            rx,
            handle,
        }
    }

    fn is_worker_dead(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_finished())
            || *self.done.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump_gen(&self) -> u64 {
        let mut cur = self.latest_gen.load(Ordering::SeqCst);
        loop {
            let next = cur.wrapping_add(1).max(1);
            match self
                .latest_gen
                .compare_exchange_weak(cur, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return next,
                Err(obs) => cur = obs,
            }
        }
    }

    /// Submit a new apply job, cancelling/superseding any earlier pending or in-flight request.
    pub fn submit(&self, mut job: ApplyJob) -> u64 {
        let generation = self.bump_gen();
        job.generation = generation;
        if self.is_worker_dead() {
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
            } else if let Some(w) = &self.wake {
                w.notify();
            }
            return generation;
        }
        *self.active_job.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveJobInfo {
            generation,
            asset_id: job.asset_id,
            prev_pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
        });
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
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
        let generation = self.bump_gen();
        *self.active_job.lock().unwrap_or_else(|e| e.into_inner()) = None;
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.pending = None;
            self.shared.1.notify_all();
        }
        // Synchronize with any in-progress publish/pin commit section so a cancelled job cannot
        // commit files or pins after `cancel()` returns.
        let _gate = self.commit_gate.lock().unwrap_or_else(|e| e.into_inner());
        while self.rx.try_recv().is_ok() {}
        generation
    }

    /// Synchronize with any in-progress publish/rename critical section on the apply worker
    /// without cancelling an allowed in-flight job.
    pub fn sync_commit_gate(&self) {
        let _gate = self.commit_gate.lock().unwrap_or_else(|e| e.into_inner());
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
        if out.is_some() {
            *self.active_job.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return out;
        }
        if self.is_worker_dead() {
            // Re-drain `rx` after observing worker exit so an outcome sent right before thread
            // termination is never replaced by a false `WORKER EXITED` error.
            while let Ok(res) = self.rx.try_recv() {
                if res.generation == cur {
                    out = Some(res);
                }
            }
            if out.is_some() {
                *self.active_job.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return out;
            }
            let mut active = self.active_job.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(info) = active.take()
                && info.generation == cur
            {
                return Some(ApplyOutcome {
                    generation: cur,
                    asset_id: info.asset_id,
                    ok: false,
                    status: "APPLY ERR: WORKER EXITED".to_string(),
                    applied_target: None,
                    pinned_catalog_id: info.prev_pinned_catalog_id,
                });
            }
        }
        None
    }
}

impl Drop for ApplyWorker {
    fn drop(&mut self) {
        self.bump_gen();
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = {
            let mut finished = self.done.0.lock().unwrap_or_else(|e| e.into_inner());
            let mut wait_left = WORKER_DROP_GRACE;
            let mut ok = *finished;
            while !ok && !wait_left.is_zero() {
                let start = Instant::now();
                let (next, _) = self
                    .done
                    .1
                    .wait_timeout(finished, wait_left)
                    .unwrap_or_else(|e| e.into_inner());
                finished = next;
                ok = *finished;
                wait_left = wait_left.saturating_sub(start.elapsed());
            }
            ok
        };
        if exited || handle.is_finished() {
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
    commit_gate: Arc<Mutex<()>>,
    tx: Sender<ApplyOutcome>,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    let mut shard_cache: HashMap<String, Arc<V2Details>> = HashMap::new();
    let mut shard_order: std::collections::VecDeque<String> = std::collections::VecDeque::new();

    loop {
        let job = {
            let (lock, cv) = &*shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            while st.pending.is_none() && !st.shutdown {
                let (next, _) = cv
                    .wait_timeout(st, Duration::from_millis(250))
                    .unwrap_or_else(|e| e.into_inner());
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

        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute_apply_job_gated(
                &job,
                &latest_gen,
                Some(&commit_gate),
                &host,
                &mut shard_cache,
                &mut shard_order,
            )
        })) {
            Ok(out) => out,
            Err(_) => ApplyOutcome {
                generation: job.generation,
                asset_id: job.asset_id,
                ok: false,
                status: "APPLY ERR: WORKER PANICKED".to_string(),
                applied_target: None,
                pinned_catalog_id: job.prev_pinned_catalog_id.clone(),
            },
        };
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

fn is_cancelled(cancel: Option<(&AtomicU64, u64)>) -> bool {
    cancel.is_some_and(|(atom, expected)| atom.load(Ordering::SeqCst) != expected)
}

fn unique_temp_path(parent: &Path, name: &str, suffix: &str) -> PathBuf {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(
        ".{name}.{}.{seq}.{nanos:x}.{suffix}",
        std::process::id()
    ))
}

fn copy_create_new(src: &Path, dst: &Path) -> io::Result<()> {
    let mut reader = fs::File::open(src)?;
    let mut writer = OpenOptions::new().write(true).create_new(true).open(dst)?;
    io::copy(&mut reader, &mut writer)?;
    Ok(())
}

/// Atomically publish `obj_path` at `resolved_path` via unique temp hardlink/create_new-copy
/// and Windows-safe retry rename so concurrent callers never truncate an active inode and Windows
/// `ERROR_ACCESS_DENIED` / `ERROR_SHARING_VIOLATION` / `ERROR_ALREADY_EXISTS` recover cleanly.
fn publish_resolved_atomically_verified(
    obj_path: &Path,
    resolved_path: &Path,
    expected_sha256: Option<(&str, u64)>,
) -> Result<(), String> {
    let parent = resolved_path
        .parent()
        .ok_or_else(|| "invalid resolved path".to_string())?;
    ensure_safe_dir(parent)?;
    let name = resolved_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    let tmp = unique_temp_path(parent, name, "tmp");
    if fs::hard_link(obj_path, &tmp).is_err()
        && let Err(e) = copy_create_new(obj_path, &tmp)
    {
        if let Err(rm_err) = remove_file_retry(&tmp) {
            eprintln!("rastra: failed to clean temp resolved copy: {rm_err}");
        }
        return Err(format!("cache link/copy failed: {e}"));
    }
    if let Err(e) = rename_replace_retry(&tmp, resolved_path) {
        if let Err(rm_err) = remove_file_retry(&tmp) {
            eprintln!("rastra: failed to remove temp resolved file: {rm_err}");
        }
        // On Windows, if `resolved_path` is held open by the live daemon or WIC decoder and
        // ALREADY holds the exact verified content-addressed bytes, reuse it cleanly.
        if is_regular_file(resolved_path) {
            let already_valid = match expected_sha256 {
                Some((sha, cap)) => verify_file(resolved_path, sha, cap).is_ok(),
                None => fs::metadata(obj_path)
                    .ok()
                    .zip(fs::metadata(resolved_path).ok())
                    .is_some_and(|(a, b)| a.len() > 0 && a.len() == b.len()),
            };
            if already_valid {
                return Ok(());
            }
        }
        return Err(format!("cache resolved rename failed: {e}"));
    }
    Ok(())
}

#[cfg(test)]
fn publish_resolved_atomically(obj_path: &Path, resolved_path: &Path) -> Result<(), String> {
    publish_resolved_atomically_verified(obj_path, resolved_path, None)
}

/// Resolve a catalog `Entry` into a verified local file path with `P2-11` cached-file SHA-256
/// re-verification. Pin transitions are committed transactionally by
/// [`commit_catalog_pin_transition`] only AFTER apply succeeds.
#[allow(dead_code)]
pub(crate) fn resolve_verified_catalog_entry(
    entry: &Entry,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    resolve_verified_catalog_entry_cancellable(entry, host, env, None)
}

pub(crate) fn resolve_verified_catalog_entry_cancellable(
    entry: &Entry,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<String, String> {
    resolve_verified_catalog_entry_gated(entry, host, env, cancel, None)
}

pub(crate) fn resolve_verified_catalog_entry_gated(
    entry: &Entry,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
    commit_gate: Option<&Mutex<()>>,
) -> Result<String, String> {
    if is_cancelled(cancel) {
        return Err("cancelled".to_string());
    }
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
            if let Err(e) = remove_file_retry(&existing) {
                eprintln!("rastra: failed to remove corrupt cached file: {e}");
            }
            if let Err(e) = remove_file_retry(&resolved_path) {
                eprintln!("rastra: failed to remove stale resolved file: {e}");
            }
            None
        }
    });

    let obj_path = if let Some(existing) = cached_verified {
        existing
    } else {
        if is_cancelled(cancel) {
            return Err("cancelled".to_string());
        }
        if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
            return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
        }
        let objects_dir = cache_root.join("objects");
        ensure_safe_dir(&objects_dir)?;
        let staged = unique_temp_path(&objects_dir, &entry.sha256, "part");
        let staged_str = staged.to_string_lossy().into_owned();
        let dl = host
            .http_download_ex(
                &entry.master_url,
                &staged_str,
                cap,
                120_000,
                Some(&expected),
                &[],
            )
            .map_err(|code| {
                if let Err(rm_err) = remove_file_retry(&staged) {
                    eprintln!("rastra: failed to remove failed catalog stage: {rm_err}");
                }
                format!("download failed ({code})")
            })?;
        if dl.err_code != BP_OK || (dl.http_status != 0 && dl.http_status != 200) {
            if let Err(rm_err) = remove_file_retry(&staged) {
                eprintln!("rastra: failed to remove failed catalog stage: {rm_err}");
            }
            return Err(format!("download HTTP {}", dl.http_status));
        }
        let dest = objects_dir.join(&entry.sha256);
        {
            let _gate = commit_gate.map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
            if is_cancelled(cancel) {
                if let Err(rm_err) = remove_file_retry(&staged) {
                    eprintln!("rastra: failed to remove cancelled catalog stage: {rm_err}");
                }
                return Err("cancelled".to_string());
            }
            let need_move =
                !is_regular_file(&dest) || verify_file(&dest, &entry.sha256, cap).is_err();
            if need_move {
                if let Err(e) = rename_replace_retry(&staged, &dest) {
                    if let Err(rm_err) = remove_file_retry(&staged) {
                        eprintln!("rastra: failed to remove uncommitted catalog stage: {rm_err}");
                    }
                    if !is_regular_file(&dest) || verify_file(&dest, &entry.sha256, cap).is_err() {
                        return Err(format!("cache object commit failed: {e}"));
                    }
                }
            } else if let Err(rm_err) = remove_file_retry(&staged) {
                eprintln!("rastra: failed to remove duplicate catalog stage: {rm_err}");
            }
        }
        let mut fetcher = HostHttpFetcher::new(host);
        let outcome = match cache.put(&mut fetcher, &CachePut::from_entry(entry), now) {
            Ok(o) => o,
            Err(e) => {
                // Re-read fresh `index.json` before deciding to delete `dest` so a concurrent
                // publisher (e.g. `MasterResolver`) never loses an already-indexed object.
                let safely_unreferenced = DiskCache::open(CacheConfig::default_at(&cache_root))
                    .map(|fresh| !fresh.entries().iter().any(|m| m.sha256 == entry.sha256))
                    .unwrap_or(false);
                if safely_unreferenced
                    && let Err(rm_err) = remove_file_retry(&dest)
                {
                    eprintln!("rastra: failed to remove unindexed download: {rm_err}");
                }
                return Err(format!("cache index commit failed: {e}"));
            }
        };
        outcome.path
    };

    ensure_safe_dir(&resolved_dir)?;
    {
        let _gate = commit_gate.map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
        if is_cancelled(cancel) {
            return Err("cancelled".to_string());
        }
        let need_publish = !is_regular_file(&resolved_path)
            || verify_file(&resolved_path, &entry.sha256, cap).is_err();
        if need_publish {
            publish_resolved_atomically_verified(
                &obj_path,
                &resolved_path,
                Some((&entry.sha256, cap)),
            )?;
        }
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
) -> Result<(), String> {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    if new_pinned_id.is_none() && !cache_root.join("index.json").is_file() {
        return Ok(());
    }
    let mut cache = DiskCache::open(CacheConfig::default_at(&cache_root))
        .map_err(|e| format!("failed to open catalog cache for pin commit: {e}"))?;
    cache
        .replace_pins(new_pinned_id)
        .map_err(|e| format!("failed to commit catalog pin transition ({new_pinned_id:?}): {e}"))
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

/// Return an already-cached local master file if present as a regular file & within size limits
/// (single `symlink_metadata` call; never follows symlinks or Windows reparse points; zero network).
pub(crate) fn existing_cached_master(path: &Path) -> Option<PathBuf> {
    if fs::symlink_metadata(path)
        .is_ok_and(|m| is_regular_meta(&m) && m.len() > 0 && m.len() <= IMAGE_MAX_BYTES)
    {
        Some(path.to_path_buf())
    } else {
        None
    }
}

fn download_staged_master(
    label: &str,
    master_url: &str,
    dest: &Path,
    host: &dyn WallpaperHost,
    cancel: Option<(&AtomicU64, u64)>,
    commit_gate: Option<&Mutex<()>>,
) -> Result<String, String> {
    if is_cancelled(cancel) {
        return Err("cancelled".to_string());
    }
    if let Some(existing) = existing_cached_master(dest) {
        return Ok(existing.to_string_lossy().into_owned());
    }
    if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{label} cache dir invalid"))?;
    ensure_safe_dir(parent)?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("master");
    let staged = unique_temp_path(parent, name, "part");
    let staged_str = staged.to_string_lossy().into_owned();
    // Never pass API credentials to asset CDN hosts.
    let res = host
        .http_download_ex(master_url, &staged_str, IMAGE_MAX_BYTES, 90_000, None, &[])
        .map_err(|code| {
            if let Err(rm_err) = remove_file_retry(&staged) {
                eprintln!("rastra: failed to remove failed {label} stage: {rm_err}");
            }
            format!("{label} download failed ({code})")
        })?;
    if res.err_code != BP_OK || (res.http_status != 0 && res.http_status != 200) {
        if let Err(rm_err) = remove_file_retry(&staged) {
            eprintln!("rastra: failed to remove failed {label} stage: {rm_err}");
        }
        return Err(format!("{label} download HTTP {}", res.http_status));
    }
    if is_cancelled(cancel) {
        if let Err(rm_err) = remove_file_retry(&staged) {
            eprintln!("rastra: failed to remove cancelled {label} stage: {rm_err}");
        }
        return Err("cancelled".to_string());
    }
    if res.bytes_written == 0 || res.sha256_hex.len() != 64 {
        if let Err(rm_err) = remove_file_retry(&staged) {
            eprintln!("rastra: failed to remove incomplete {label} stage: {rm_err}");
        }
        return Err(format!("{label} download integrity incomplete"));
    }
    // Verify staged file BEFORE publishing so concurrent threads never see unverified bytes
    // and verification errors never delete a valid file written by another thread.
    if let Err(e) = verify_file(&staged, &res.sha256_hex, IMAGE_MAX_BYTES) {
        if let Err(rm_err) = remove_file_retry(&staged) {
            eprintln!("rastra: failed to remove unverified {label} stage: {rm_err}");
        }
        return Err(format!("{label} downloaded file verification failed: {e}"));
    }
    {
        let _gate = commit_gate.map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
        if is_cancelled(cancel) {
            if let Err(rm_err) = remove_file_retry(&staged) {
                eprintln!("rastra: failed to remove cancelled {label} stage: {rm_err}");
            }
            return Err("cancelled".to_string());
        }
        if let Err(e) = rename_replace_retry(&staged, dest) {
            if let Err(rm_err) = remove_file_retry(&staged) {
                eprintln!("rastra: failed to clean uncommitted {label} stage: {rm_err}");
            }
            // Only reuse an existing locked `dest` on Windows if it is a regular non-reparse file
            // whose SHA-256 matches the verified transport digest (never accept a tampered/corrupt file).
            if existing_cached_master(dest).is_some()
                && verify_file(dest, &res.sha256_hex, IMAGE_MAX_BYTES).is_ok()
            {
                return Ok(dest.to_string_lossy().into_owned());
            }
            return Err(format!("{label} publish rename failed: {e}"));
        }
        if is_cancelled(cancel) {
            if let Err(rm_err) = remove_file_retry(dest) {
                eprintln!("rastra: failed to remove post-cancel {label} file: {rm_err}");
            }
            return Err("cancelled".to_string());
        }
    }
    Ok(dest.to_string_lossy().into_owned())
}

#[allow(dead_code)]
pub(crate) fn download_wallhaven_master(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    download_wallhaven_master_cancellable(id, master_url, host, env, None)
}

pub(crate) fn download_wallhaven_master_cancellable(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<String, String> {
    download_wallhaven_master_gated(id, master_url, host, env, cancel, None)
}

pub(crate) fn download_wallhaven_master_gated(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
    commit_gate: Option<&Mutex<()>>,
) -> Result<String, String> {
    if !is_allowed_host(master_url, &["w.wallhaven.cc"]) {
        return Err("Wallhaven master URL host rejected".to_string());
    }
    let dest = wallhaven_master_cache_path(id, master_url, env);
    download_staged_master("Wallhaven", master_url, &dest, host, cancel, commit_gate)
}

/// Download & verify a full-resolution master from any of the 4 v2.1 extra sources
/// (`PolyHaven`, `SpaceFeeds`, `Konachan`, `AlphaCoders`). Shared between Studio & Apply.
#[allow(dead_code)]
pub(crate) fn download_extra_source_master(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    download_extra_source_master_cancellable(id, master_url, host, env, None)
}

pub(crate) fn download_extra_source_master_cancellable(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
) -> Result<String, String> {
    download_extra_source_master_gated(id, master_url, host, env, cancel, None)
}

pub(crate) fn download_extra_source_master_gated(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    cancel: Option<(&AtomicU64, u64)>,
    commit_gate: Option<&Mutex<()>>,
) -> Result<String, String> {
    if !is_catalog_asset_url(master_url) && !is_byok_asset_url(master_url) {
        return Err("Extra source master URL host rejected".to_string());
    }
    let dest = extra_source_master_cache_path(id, master_url, env);
    download_staged_master("Extra source", master_url, &dest, host, cancel, commit_gate)
}

#[cfg(test)]
fn execute_apply_job(
    job: &ApplyJob,
    latest_gen: &AtomicU64,
    host: &dyn WallpaperHost,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut std::collections::VecDeque<String>,
) -> ApplyOutcome {
    execute_apply_job_gated(job, latest_gen, None, host, shard_cache, shard_order)
}

fn execute_apply_job_gated(
    job: &ApplyJob,
    latest_gen: &AtomicU64,
    commit_gate: Option<&Mutex<()>>,
    host: &dyn WallpaperHost,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut std::collections::VecDeque<String>,
) -> ApplyOutcome {
    let mut new_pinned_id: Option<String> = None;
    let cancel = Some((latest_gen, job.generation));

    let resolved_target = match &job.source {
        ApplyTargetSource::Local(target) => Ok(target.clone()),
        ApplyTargetSource::CatalogV1(entry) => {
            new_pinned_id = Some(entry.id.clone());
            resolve_verified_catalog_entry_gated(entry, host, &job.env, cancel, commit_gate)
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
                resolve_verified_catalog_entry_gated(&entry, host, &job.env, cancel, commit_gate)
            })
        }
        ApplyTargetSource::Wallhaven { id, master_url } => {
            download_wallhaven_master_gated(id, master_url, host, &job.env, cancel, commit_gate)
        }
        ApplyTargetSource::ExtraSource { id, master_url } => {
            download_extra_source_master_gated(id, master_url, host, &job.env, cancel, commit_gate)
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
                let _gate = commit_gate.map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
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
                let effective_pin = match commit_catalog_pin_transition(
                    job.prev_pinned_catalog_id.as_deref(),
                    new_pinned_id.as_deref(),
                    &job.env,
                ) {
                    Ok(()) => new_pinned_id,
                    Err(e) => {
                        eprintln!("rastra: {e}");
                        job.prev_pinned_catalog_id.clone()
                    }
                };
                ApplyOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    ok: true,
                    status: format!("APPLIED {}", job.title),
                    applied_target: Some(effective_target),
                    pinned_catalog_id: effective_pin,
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
        commit_catalog_pin_transition(Some("item-a"), Some("item-b"), &env)
            .expect("pin commit succeeds");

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

    #[test]
    fn publish_resolved_atomically_overwrites_existing_and_cleans_temps() {
        let dir = std::env::temp_dir().join(format!(
            "rastra-publish-atomic-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let obj = dir.join("obj.bin");
        let resolved = dir.join("resolved.jpg");
        fs::write(&obj, b"fresh-verified-payload").unwrap();
        fs::write(&resolved, b"stale-payload").unwrap();

        publish_resolved_atomically(&obj, &resolved).expect("atomic overwrite succeeds");
        assert_eq!(fs::read(&resolved).unwrap(), b"fresh-verified-payload");
        let leftover_tmps: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty(), "temp files must be cleaned up");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn publish_resolved_atomically_reuses_verified_target_when_locked_by_daemon_on_windows() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = std::env::temp_dir().join(format!(
            "rastra-publish-locked-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let payload = b"daemon-open-verified-image-bytes";
        let sha = sha256_hex(payload);
        let obj = dir.join("obj.bin");
        let resolved = dir.join("item-1234.jpg");
        fs::write(&obj, payload).unwrap();
        fs::write(&resolved, payload).unwrap();

        // Hold `resolved` open without FILE_SHARE_DELETE (simulates daemon/WIC holding file open).
        let _daemon_handle = OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ only (no delete/rename)
            .open(&resolved)
            .expect("open resolved with FILE_SHARE_READ only");

        publish_resolved_atomically_verified(&obj, &resolved, Some((&sha, IMAGE_MAX_BYTES)))
            .expect("verified content-addressed file open by daemon must succeed without error");
        let leftover_tmps: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty(), "temp files must be cleaned up");
        drop(_daemon_handle);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wallhaven_download_cancelled_mid_flight_never_publishes_to_cache() {
        use bp_host::{
            BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, HttpDownloadResult, HttpHeader, MonitorInfo,
            RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts,
        };

        struct CancellingHost {
            gen_atom: Arc<AtomicU64>,
        }
        impl WallpaperHost for CancellingHost {
            fn host_caps(&self) -> u64 { BP_CAP_HTTP_STREAM }
            fn platform_os(&self) -> i32 { 0 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn http_download_ex(
                &self,
                _: &str,
                dest_path: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[HttpHeader],
            ) -> Result<HttpDownloadResult, BpErr> {
                let bytes = b"purged-nsfw-payload";
                fs::write(dest_path, bytes).map_err(|_| BP_ERR_IO)?;
                // Simulate purity step-down purge cancelling the generation mid-download.
                self.gen_atom.fetch_add(1, Ordering::SeqCst);
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: bytes.len() as u64,
                    sha256_hex: sha256_hex(bytes),
                })
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "rastra-wh-cancel-{}-{}",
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
        let gen_atom = Arc::new(AtomicU64::new(7));
        let host = CancellingHost {
            gen_atom: Arc::clone(&gen_atom),
        };
        let url = "https://w.wallhaven.cc/full/ab/wallhaven-ab9999.jpg";
        let err = download_wallhaven_master_cancellable(
            "ab9999",
            url,
            &host,
            &env,
            Some((&gen_atom, 7)),
        )
        .expect_err("cancelled download must not succeed");
        assert_eq!(err, "cancelled");
        let final_dest = wallhaven_master_cache_path("ab9999", url, &env);
        assert!(
            !final_dest.exists(),
            "cancelled/purged download must never publish to final cache path"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn download_staged_master_rejects_mismatched_locked_dest_on_windows() {
        use bp_host::{
            BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, HttpDownloadResult, HttpHeader, MonitorInfo,
            RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts,
        };
        use std::os::windows::fs::OpenOptionsExt;

        struct TamperTestHost {
            dest: PathBuf,
            lock_slot: Mutex<Option<fs::File>>,
        }
        impl WallpaperHost for TamperTestHost {
            fn host_caps(&self) -> u64 { BP_CAP_HTTP_STREAM }
            fn platform_os(&self) -> i32 { 2 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn http_download_ex(
                &self,
                _: &str,
                staged_path: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[HttpHeader],
            ) -> Result<HttpDownloadResult, BpErr> {
                let fresh = b"fresh-verified-download-payload";
                fs::write(staged_path, fresh).map_err(|_| BP_ERR_IO)?;
                // Plant a DIFFERENT non-empty file at `dest` and lock it without FILE_SHARE_DELETE
                // so `rename_replace_retry` fails. The fallback MUST reject mismatched bytes.
                fs::write(&self.dest, b"DIFFERENT-CORRUPT-BYTES").map_err(|_| BP_ERR_IO)?;
                let locked = OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&self.dest)
                    .map_err(|_| BP_ERR_IO)?;
                *self.lock_slot.lock().unwrap() = Some(locked);
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: fresh.len() as u64,
                    sha256_hex: sha256_hex(fresh),
                })
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "rastra-wh-tamper-fallback-{}-{}",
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
        let url = "https://w.wallhaven.cc/full/zz/wallhaven-zz1111.jpg";
        let dest = wallhaven_master_cache_path("zz1111", url, &env);
        let host = TamperTestHost {
            dest: dest.clone(),
            lock_slot: Mutex::new(None),
        };
        let err = download_wallhaven_master_cancellable("zz1111", url, &host, &env, None)
            .expect_err("mismatched locked dest must NEVER be accepted by rename fallback");
        assert!(err.contains("publish rename failed"), "unexpected error: {err}");
        *host.lock_slot.lock().unwrap() = None;
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v240_mt28_cancel_before_rename_blocks_nsfw_publish_deterministically() {
        use bp_host::{
            BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, HttpDownloadResult, HttpHeader, MonitorInfo,
            RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts,
        };
        use std::sync::{Arc, Barrier};

        struct BarrierDownloadHost {
            before_rename: Arc<Barrier>,
            after_cancel: Arc<Barrier>,
        }
        impl WallpaperHost for BarrierDownloadHost {
            fn host_caps(&self) -> u64 { BP_CAP_HTTP_STREAM }
            fn platform_os(&self) -> i32 { 1 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn http_download_ex(
                &self,
                _: &str,
                staged_path: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[HttpHeader],
            ) -> Result<HttpDownloadResult, BpErr> {
                let payload = b"nsfw-master-bytes-must-never-publish";
                fs::write(staged_path, payload).map_err(|_| BP_ERR_IO)?;
                // Pause right after staging & before `download_staged_master` enters `commit_gate` + `rename_replace_retry`.
                self.before_rename.wait();
                self.after_cancel.wait();
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: payload.len() as u64,
                    sha256_hex: sha256_hex(payload),
                })
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "rastra-mt28-cancel-before-rename-{}-{}",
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
        let url = "https://w.wallhaven.cc/full/ns/wallhaven-ns9999.jpg";
        let dest = wallhaven_master_cache_path("ns9999", url, &env);

        let gen_atom = Arc::new(AtomicU64::new(1));
        let commit_gate = Arc::new(Mutex::new(()));
        let before_rename = Arc::new(Barrier::new(2));
        let after_cancel = Arc::new(Barrier::new(2));

        let g_bg = Arc::clone(&gen_atom);
        let gate_bg = Arc::clone(&commit_gate);
        let b1 = Arc::clone(&before_rename);
        let b2 = Arc::clone(&after_cancel);
        let env_bg = env.clone();
        let worker = std::thread::spawn(move || {
            let host = BarrierDownloadHost {
                before_rename: b1,
                after_cancel: b2,
            };
            download_wallhaven_master_gated(
                "ns9999",
                url,
                &host,
                &env_bg,
                Some((&g_bg, 1)),
                Some(&gate_bg),
            )
        });

        // Wait until the downloader has written the `.part` file and is paused immediately before
        // returning from `http_download_ex`. Hold `commit_gate` BEFORE releasing the worker so the
        // worker passes the pre-gate `is_cancelled` + `verify_file` checks and blocks directly at
        // the `commit_gate` lock right before `rename_replace_retry`.
        before_rename.wait();
        {
            let _held_gate = commit_gate.lock().unwrap_or_else(|e| e.into_inner());
            after_cancel.wait();
            // Give the worker a moment to finish `verify_file` and reach `commit_gate.lock()`.
            std::thread::sleep(Duration::from_millis(25));
            // Simulate purity step-down cancellation while holding `commit_gate` before releasing.
            gen_atom.store(2, Ordering::SeqCst);
        }

        let err = worker
            .join()
            .expect("downloader thread join")
            .expect_err("cancelled NSFW download must return Err");
        assert_eq!(err, "cancelled");
        assert!(
            !dest.exists(),
            "cancelled NSFW master must NEVER be published after purity step-down purge: {}",
            dest.display()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
