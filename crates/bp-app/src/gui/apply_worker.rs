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
use bp_catalog::url::is_allowed_host;
use bp_catalog::{CacheConfig, DiskCache, Entry, IMAGE_MAX_BYTES, verify_file};
use bp_core::config::ScaleMode;
use bp_core::effects::FxConfig;
use bp_host::{BP_CAP_HTTP_STREAM, BP_OK, LiveHost, WallpaperHost, has_cap};

use crate::catalog_runtime::{HostHttpFetcher, resolve_v2_detail};
use crate::commands::{AppEnv, ipc_send_with_autospawn, prepare_apply_request};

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
}

/// One queued apply job.
pub struct ApplyJob {
    pub generation: u64,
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
    pub fx: FxConfig,
    pub socket_path: String,
    pub env: AppEnv,
    pub prev_pinned_catalog_id: Option<String>,
}

/// Completed background apply result returned to the GUI thread.
pub struct ApplyOutcome {
    pub generation: u64,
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
    rx: Receiver<ApplyOutcome>,
    handle: Option<JoinHandle<()>>,
}

impl ApplyWorker {
    pub fn spawn() -> Self {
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
        let handle = match thread::Builder::new()
            .name("rastra-apply-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(gen_bg, shared_bg, tx);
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
            rx,
            handle,
        }
    }

    /// Submit a new apply job, cancelling/superseding any earlier pending or in-flight request.
    pub fn submit(&self, mut job: ApplyJob) -> u64 {
        let generation = self.latest_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        job.generation = generation;
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = Some(job);
            self.shared.1.notify_all();
        }
        generation
    }

    pub fn current_generation(&self) -> u64 {
        self.latest_gen.load(Ordering::SeqCst)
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
) {
    let host = LiveHost;
    let mut shard_cache: HashMap<u16, Arc<V2Details>> = HashMap::new();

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

        let outcome = execute_apply_job(&job, &latest_gen, &host, &mut shard_cache);
        if latest_gen.load(Ordering::SeqCst) == job.generation {
            let _ = tx.send(outcome);
        }
    }
}

fn is_stale(latest_gen: &AtomicU64, generation: u64) -> bool {
    latest_gen.load(Ordering::SeqCst) != generation
}

fn decode_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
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

/// Resolve a catalog `Entry` into a verified local file path with `P2-11` cached-file SHA-256
/// re-verification and unpinning of any previously pinned catalog item.
pub(crate) fn resolve_verified_catalog_entry(
    entry: &Entry,
    prev_pinned_id: Option<&str>,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let mut cache = DiskCache::open(CacheConfig::default_at(&cache_root))
        .map_err(|e| format!("cache open failed: {e}"))?;
    let cap = cache
        .config()
        .cap_for_kind(&entry.kind)
        .map_err(|e| format!("invalid catalog kind: {e}"))?;
    let now = unix_now();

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
            None
        }
    });

    let obj_path = if let Some(existing) = cached_verified {
        existing
    } else {
        if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
            return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
        }
        let expected = decode_sha256_hex(&entry.sha256)
            .ok_or_else(|| "invalid catalog entry sha256".to_string())?;
        let dest = cache_root.join("objects").join(&entry.sha256);
        let dest_str = dest.to_string_lossy().into_owned();
        let dl = host
            .http_download_ex(&entry.master_url, &dest_str, cap, 120_000, Some(&expected), &[])
            .map_err(|code| format!("download failed ({code})"))?;
        if dl.err_code != BP_OK || (dl.http_status != 0 && dl.http_status != 200) {
            return Err(format!("download HTTP {}", dl.http_status));
        }
        let mut fetcher = HostHttpFetcher::new(host);
        let outcome = cache
            .put(&mut fetcher, &CachePut::from_entry(entry), now)
            .map_err(|e| format!("cache index commit failed: {e}"))?;
        verify_file(&outcome.path, &entry.sha256, cap)
            .map_err(|e| format!("post-download digest check failed: {e}"))?;
        outcome.path
    };

    // P2-11: unpin the replaced catalog item so LRU GC can reclaim it cleanly.
    if let Some(prev) = prev_pinned_id
        && prev != entry.id
        && let Err(e) = cache.set_pinned(prev, false)
    {
        eprintln!("rastra: failed to unpin previous catalog item {prev}: {e}");
    }
    if let Err(e) = cache.set_pinned(&entry.id, true) {
        eprintln!("rastra: failed to pin active catalog item {}: {e}", entry.id);
    }

    let resolved_dir = cache_root.join("resolved");
    fs::create_dir_all(&resolved_dir).map_err(|e| format!("cache resolved dir failed: {e}"))?;
    let default_ext = if entry.kind == "video" { "mp4" } else { "jpg" };
    let resolved_path = resolved_dir.join(format!(
        "{}.{}",
        sanitize_id(&entry.id),
        media_ext_for_url(&entry.master_url, default_ext)
    ));
    if !resolved_path.is_file() && fs::hard_link(&obj_path, &resolved_path).is_err() {
        fs::copy(&obj_path, &resolved_path)
            .map_err(|e| format!("cache link/copy failed: {e}"))?;
    }
    Ok(resolved_path.to_string_lossy().into_owned())
}

fn unpin_previous_catalog_item(prev_pinned_id: Option<&str>, env: &AppEnv) {
    let Some(prev) = prev_pinned_id else {
        return;
    };
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    if let Ok(mut cache) = DiskCache::open(CacheConfig::default_at(&cache_root))
        && let Err(e) = cache.set_pinned(prev, false)
    {
        eprintln!("rastra: failed to unpin previous catalog item {prev}: {e}");
    }
}

fn download_wallhaven_master(
    id: &str,
    master_url: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    if !is_allowed_host(master_url, &["w.wallhaven.cc"]) {
        return Err("Wallhaven master URL host rejected".to_string());
    }
    if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    let dir = PathBuf::from(env.catalog_cache_dir()).join("wallhaven");
    fs::create_dir_all(&dir).map_err(|e| format!("wallhaven cache dir failed: {e}"))?;
    let ext = media_ext_for_url(master_url, "jpg");
    let dest = dir.join(format!("{}.{ext}", sanitize_id(id)));
    if dest.is_file() && fs::metadata(&dest).is_ok_and(|m| m.len() > 0 && m.len() <= IMAGE_MAX_BYTES)
    {
        return Ok(dest.to_string_lossy().into_owned());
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
        return Err("Wallhaven download integrity incomplete".to_string());
    }
    // Verify file on disk matches the streaming SHA-256 computed by the native transport.
    verify_file(Path::new(&dest), &res.sha256_hex, IMAGE_MAX_BYTES)
        .map_err(|e| format!("Wallhaven downloaded file verification failed: {e}"))?;
    Ok(dest_str)
}

fn execute_apply_job(
    job: &ApplyJob,
    latest_gen: &AtomicU64,
    host: &dyn WallpaperHost,
    shard_cache: &mut HashMap<u16, Arc<V2Details>>,
) -> ApplyOutcome {
    let mut new_pinned_id: Option<String> = None;

    let resolved_target = match &job.source {
        ApplyTargetSource::Local(target) => {
            unpin_previous_catalog_item(job.prev_pinned_catalog_id.as_deref(), &job.env);
            Ok(target.clone())
        }
        ApplyTargetSource::CatalogV1(entry) => {
            new_pinned_id = Some(entry.id.clone());
            resolve_verified_catalog_entry(
                entry,
                job.prev_pinned_catalog_id.as_deref(),
                host,
                &job.env,
            )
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
            resolve_v2_detail(
                bucket_root,
                local_v2_dir.as_deref(),
                manifest,
                *shard_id,
                *detail_index,
                shard_cache,
                Some(host),
            )
            .and_then(|detail| {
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
                resolve_verified_catalog_entry(
                    &entry,
                    job.prev_pinned_catalog_id.as_deref(),
                    host,
                    &job.env,
                )
            })
        }
        ApplyTargetSource::Wallhaven { id, master_url } => {
            unpin_previous_catalog_item(job.prev_pinned_catalog_id.as_deref(), &job.env);
            download_wallhaven_master(id, master_url, host, &job.env)
        }
    };

    if is_stale(latest_gen, job.generation) {
        return ApplyOutcome {
            generation: job.generation,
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
            ok: false,
            status: "CANCELLED".to_string(),
            applied_target: None,
            pinned_catalog_id: new_pinned_id.or_else(|| job.prev_pinned_catalog_id.clone()),
        };
    }

    match prepare_apply_request(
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
            let exe = host.current_exe_path();
            let resp = ipc_send_with_autospawn(&job.socket_path, &exe, &req, host);
            if resp.ok {
                ApplyOutcome {
                    generation: job.generation,
                    ok: true,
                    status: format!("APPLIED {}", job.title),
                    applied_target: Some(effective_target),
                    pinned_catalog_id: new_pinned_id,
                }
            } else {
                ApplyOutcome {
                    generation: job.generation,
                    ok: false,
                    status: format!("APPLY ERR: {}", resp.error_code),
                    applied_target: None,
                    pinned_catalog_id: new_pinned_id.or_else(|| job.prev_pinned_catalog_id.clone()),
                }
            }
        }
        Err(e) => ApplyOutcome {
            generation: job.generation,
            ok: false,
            status: format!("PREPARE ERR: {}", e.code),
            applied_target: None,
            pinned_catalog_id: new_pinned_id.or_else(|| job.prev_pinned_catalog_id.clone()),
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
        // Applying item-b verifies cached digest AND unpins item-a!
        let resolved = resolve_verified_catalog_entry(&entry_b, Some("item-a"), &mock_host, &env)
            .expect("verified cached item-b resolves");
        assert!(Path::new(&resolved).is_file());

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
        let err = resolve_verified_catalog_entry(&entry_b, None, &mock_host, &env)
            .expect_err("corrupt cached file must not be silently applied");
        assert!(err.contains("download failed"), "unexpected error: {err}");
        assert!(!obj_b.exists(), "corrupt cached object must be removed");

        let _ = fs::remove_dir_all(&dir);
    }
}
