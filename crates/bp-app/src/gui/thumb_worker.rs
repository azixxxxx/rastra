//! Non-blocking background thumbnail worker (`ADR-0009 §5`).
//!
//! Pipeline:
//! `VisibleWindow` priority queue -> pre-resolved cached path / bounded `<cache>/thumbs`
//! / `HostHttpFetcher` (`5s` timeout) -> `bp_host_decode_scaled_rgba` (`384x216`)
//! -> bounded RGBA channel (max 2 ready frames) -> UI thread `Presenter::upload_image`.
//!
//! Never calls `DiskCache::open(...)` on the worker thread because `DiskCache::open`
//! unconditionally rewrites `index.json`. Stale responses are dropped by `(generation, AssetId)`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use bp_catalog::index::index_v2::{V2Details, V2Manifest};
use bp_catalog::{FetchRequest, HttpFetcher};
use bp_host::{BP_CAP_HTTP_STREAM, BP_CAP_SCALED_DECODE, LiveHost, WallpaperHost, has_cap};
use bp_ui::artwork;
use bp_ui::virtual_grid::{AssetId, asset_id_from_key};

use crate::catalog_runtime::resolve_v2_detail;
use crate::gui::HostHttpFetcher;
use crate::gui::thumb_cache::{THUMB_DECODE_H, THUMB_DECODE_W};

/// Bounded ready-frame RGBA channel capacity (`ADR-0009 §5`: max 2 ready frames).
pub const READY_CHANNEL_CAP: usize = 2;
/// Per-thumbnail remote download ceiling (`4 MiB`).
const MAX_THUMB_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024;
/// Bounded disk budget for `<cache_root>/thumbs/` (`64 MiB`).
const MAX_THUMB_CACHE_BYTES: u64 = 64 * 1024 * 1024;
/// Short HTTP timeout for background thumbnails so exit never stalls.
const THUMB_FETCH_TIMEOUT_MS: u32 = 5_000;
/// Maximum time `Drop` waits for an in-flight worker iteration before detaching cleanly.
const WORKER_DROP_GRACE: Duration = Duration::from_millis(600);

/// External `catalog/v2` shard coordinates resolved off the GUI thread when the
/// `details-XX.lz4` shard is not yet present in local/bucket cache.
#[derive(Clone, Debug)]
pub struct ThumbV2DetailRef {
    pub bucket_root: PathBuf,
    pub local_v2_dir: Option<PathBuf>,
    pub manifest: Arc<V2Manifest>,
    pub shard_id: u16,
    pub detail_index: u16,
}

/// One prioritized thumbnail decode/fetch job derived from `VisibleWindow`.
#[derive(Clone, Debug)]
pub struct ThumbJob {
    pub asset_id: AssetId,
    pub generation: u64,
    pub local_image: Option<String>,
    /// Pre-resolved read-only `DiskCache` object path (never calls `DiskCache::open` in worker).
    pub cached_object_path: Option<PathBuf>,
    pub thumb_url: Option<String>,
    /// Lazy v2 details shard lookup executed off-thread when `thumb_url` is not yet cached.
    pub v2_detail: Option<ThumbV2DetailRef>,
    pub fallback_variant: usize,
    pub allow_network: bool,
}

/// Decoded RGBA8 frame ready for UI-thread `Presenter::upload_image`.
#[derive(Clone, Debug)]
pub struct ReadyThumb {
    pub asset_id: AssetId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct SharedState {
    generation: u64,
    queue: VecDeque<ThumbJob>,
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

/// Background thumbnail loader thread with bounded `2`-frame ready RGBA channel.
pub struct ThumbWorker {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    ready_rx: Receiver<ReadyThumb>,
    in_flight_or_queued: HashSet<(u64, AssetId)>,
    current_generation: u64,
    handle: Option<JoinHandle<()>>,
}

impl ThumbWorker {
    /// Spawn a background worker backed by `LiveHost` + `<cache_root>`.
    pub fn spawn(cache_root: PathBuf) -> Self {
        let shared = Arc::new((
            Mutex::new(SharedState {
                generation: 0,
                queue: VecDeque::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::sync_channel::<ReadyThumb>(READY_CHANNEL_CAP);
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let handle = match thread::Builder::new()
            .name("rastra-thumb-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(shared_bg, tx, cache_root);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn thumbnail worker thread: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        Self {
            shared,
            done,
            ready_rx: rx,
            in_flight_or_queued: HashSet::new(),
            current_generation: 0,
            handle,
        }
    }

    /// Replace the pending priority queue for the active `VisibleWindow` generation.
    /// Older-generation work is discarded immediately.
    pub fn schedule(&mut self, generation: u64, jobs: Vec<ThumbJob>) {
        if generation != self.current_generation {
            self.current_generation = generation;
            self.in_flight_or_queued.clear();
        }
        let mut fresh = VecDeque::with_capacity(jobs.len());
        for job in jobs {
            if job.generation != generation {
                continue;
            }
            if self.in_flight_or_queued.insert((generation, job.asset_id)) {
                fresh.push_back(job);
            }
        }
        if let Ok(mut st) = self.shared.0.lock() {
            if generation > st.generation {
                st.generation = generation;
                st.queue = fresh;
                self.shared.1.notify_all();
            } else if generation == st.generation && !fresh.is_empty() {
                // Keep newly prioritized cards at front without losing already-queued visible jobs.
                let fresh_ids: HashSet<AssetId> = fresh.iter().map(|j| j.asset_id).collect();
                st.queue.retain(|j| j.generation == generation && !fresh_ids.contains(&j.asset_id));
                while let Some(job) = fresh.pop_back() {
                    st.queue.push_front(job);
                }
                self.shared.1.notify_all();
            }
        }
    }

    /// Non-blocking drain of ready RGBA frames matching `expected_generation`.
    /// Frames with stale `generation` are dropped silently.
    pub fn drain_ready(&mut self, expected_generation: u64) -> Vec<ReadyThumb> {
        let mut ready = Vec::with_capacity(READY_CHANNEL_CAP);
        while let Ok(frame) = self.ready_rx.try_recv() {
            self.in_flight_or_queued
                .remove(&(frame.generation, frame.asset_id));
            if frame.generation == expected_generation {
                ready.push(frame);
            }
        }
        ready
    }

    /// Clear tracking for a specific `AssetId` (e.g. after LRU eviction so re-entry reloads it).
    pub fn forget_asset(&mut self, generation: u64, id: AssetId) {
        self.in_flight_or_queued.remove(&(generation, id));
    }

    #[allow(dead_code)]
    pub fn current_generation(&self) -> u64 {
        self.current_generation
    }

    #[cfg(test)]
    fn is_running(&self) -> bool {
        self.handle.is_some()
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.0.lock() {
            st.shutdown = true;
            st.queue.clear();
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut wait_left = WORKER_DROP_GRACE;
            let mut ok = *finished;
            while !ok && !wait_left.is_zero() {
                let start = std::time::Instant::now();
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
                eprintln!("rastra: thumbnail worker panicked on shutdown");
            }
        } else {
            eprintln!("rastra: thumbnail worker still finishing HTTP request on exit; detaching");
            drop(handle);
        }
    }
}

fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: SyncSender<ReadyThumb>,
    cache_root: PathBuf,
) {
    let host = LiveHost;
    let mut shard_cache: HashMap<u16, Arc<V2Details>> = HashMap::new();
    loop {
        let job = {
            let (lock, cv) = &*shared;
            let Ok(mut st) = lock.lock() else {
                return;
            };
            while st.queue.is_empty() && !st.shutdown {
                let Ok((next, _)) = cv.wait_timeout(st, Duration::from_millis(250)) else {
                    return;
                };
                st = next;
            }
            if st.shutdown {
                return;
            }
            let cur_gen = st.generation;
            let mut picked = None;
            while let Some(candidate) = st.queue.pop_front() {
                if candidate.generation == cur_gen {
                    picked = Some(candidate);
                    break;
                }
            }
            let Some(job) = picked else {
                continue;
            };
            job
        };

        let Some(frame) = execute_job(&job, &host, &cache_root, &mut shard_cache) else {
            continue;
        };

        // Check staleness before enqueueing into the bounded 2-frame RGBA channel.
        if is_stale_or_shutdown(&shared, job.generation) {
            continue;
        }
        if !try_send_until_room_or_stale(&shared, &tx, frame) && is_shutdown(&shared) {
            return;
        }
    }
}

fn is_shutdown(shared: &Arc<(Mutex<SharedState>, Condvar)>) -> bool {
    shared.0.lock().map_or(true, |st| st.shutdown)
}

fn is_stale_or_shutdown(shared: &Arc<(Mutex<SharedState>, Condvar)>, generation: u64) -> bool {
    shared
        .0
        .lock()
        .map_or(true, |st| st.shutdown || st.generation != generation)
}

fn try_send_until_room_or_stale(
    shared: &Arc<(Mutex<SharedState>, Condvar)>,
    tx: &SyncSender<ReadyThumb>,
    mut frame: ReadyThumb,
) -> bool {
    let generation = frame.generation;
    loop {
        match tx.try_send(frame) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(returned)) => {
                if is_stale_or_shutdown(shared, generation) {
                    return false;
                }
                frame = returned;
                thread::sleep(Duration::from_millis(4));
            }
        }
    }
}

fn execute_job(
    job: &ThumbJob,
    host: &dyn WallpaperHost,
    cache_root: &Path,
    shard_cache: &mut HashMap<u16, Arc<V2Details>>,
) -> Option<ReadyThumb> {
    let can_decode = has_cap(host.host_caps(), BP_CAP_SCALED_DECODE);

    // 1. Local image file on disk.
    if can_decode
        && let Some(path) = job.local_image.as_deref()
        && let Some(frame) = decode_path_to_ready(job, path, host)
    {
        return Some(frame);
    }

    // 2. Pre-resolved read-only DiskCache object path (zero writes to index.json).
    if can_decode
        && let Some(obj_path) = job.cached_object_path.as_deref()
        && obj_path.is_file()
        && let Some(p_str) = obj_path.to_str()
        && let Some(frame) = decode_path_to_ready(job, p_str, host)
    {
        return Some(frame);
    }

    // 2b. Resolve missing external catalog/v2 `details-XX.lz4` shard off the GUI thread.
    let mut resolved_thumb_url = job.thumb_url.clone();
    if resolved_thumb_url.is_none()
        && let Some(v2) = &job.v2_detail
    {
        let net_host = job.allow_network.then_some(host);
        if let Ok(detail) = resolve_v2_detail(
            &v2.bucket_root,
            v2.local_v2_dir.as_deref(),
            &v2.manifest,
            v2.shard_id,
            v2.detail_index,
            shard_cache,
            net_host,
        ) && !detail.thumb_url.is_empty()
        {
            resolved_thumb_url = Some(detail.thumb_url);
        }
    }

    // 3. Dedicated bounded thumbnail disk cache + optional HTTPS fetch via inbox OS TLS 1.3.
    if can_decode
        && let Some(url) = resolved_thumb_url.as_deref()
        && !url.is_empty()
    {
        let thumb_dir = cache_root.join("thumbs");
        let thumb_file = thumb_dir.join(format!("{:016x}.bin", asset_id_from_key(url)));
        if thumb_file.is_file() {
            if let Some(p_str) = thumb_file.to_str()
                && let Some(frame) = decode_path_to_ready(job, p_str, host)
            {
                return Some(frame);
            }
            // Corrupt/partial cached thumbnail: remove it and fall through to refetch.
            if let Err(e) = fs::remove_file(&thumb_file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!(
                    "rastra: failed to remove corrupt thumbnail {}: {e}",
                    thumb_file.display()
                );
            }
        }
        if job.allow_network
            && has_cap(host.host_caps(), BP_CAP_HTTP_STREAM)
            && download_thumb_via_host(host, url, &thumb_dir, &thumb_file)
            && let Some(p_str) = thumb_file.to_str()
            && let Some(frame) = decode_path_to_ready(job, p_str, host)
        {
            return Some(frame);
        }
    }

    // 4. Crisp procedural architectural tile fallback for built-in shaders or offline entries.
    let rgba = artwork::synth_library_tile(job.fallback_variant, THUMB_DECODE_W, THUMB_DECODE_H);
    Some(ReadyThumb {
        asset_id: job.asset_id,
        generation: job.generation,
        width: THUMB_DECODE_W,
        height: THUMB_DECODE_H,
        rgba,
    })
}

fn decode_path_to_ready(job: &ThumbJob, path: &str, host: &dyn WallpaperHost) -> Option<ReadyThumb> {
    let (rgba, w, h) = host
        .decode_scaled_rgba(path, THUMB_DECODE_W, THUMB_DECODE_H)
        .ok()?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if rgba.len() < expected {
        return None;
    }
    Some(ReadyThumb {
        asset_id: job.asset_id,
        generation: job.generation,
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn download_thumb_via_host(
    host: &dyn WallpaperHost,
    url: &str,
    thumb_dir: &Path,
    dest: &Path,
) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    if let Err(e) = fs::create_dir_all(thumb_dir) {
        eprintln!(
            "rastra: failed to create thumbnail cache dir {}: {e}",
            thumb_dir.display()
        );
        return false;
    }
    let tmp = dest.with_extension("part");
    let mut fetcher = HostHttpFetcher::with_timeout(host, THUMB_FETCH_TIMEOUT_MS);
    let req = FetchRequest {
        url: url.to_string(),
        max_bytes: MAX_THUMB_DOWNLOAD_BYTES,
        headers: Vec::new(),
    };
    let ok = match fetcher.fetch(&req) {
        Ok(resp) if resp.status == 200 && !resp.body.is_empty() => {
            if let Err(e) = fs::write(&tmp, &resp.body) {
                eprintln!(
                    "rastra: failed to write thumbnail temp file {}: {e}",
                    tmp.display()
                );
                false
            } else if let Err(e) = fs::rename(&tmp, dest) {
                eprintln!(
                    "rastra: failed to commit thumbnail {} -> {}: {e}",
                    tmp.display(),
                    dest.display()
                );
                false
            } else {
                true
            }
        }
        Ok(_) => false,
        Err(e) => {
            eprintln!("rastra: thumbnail fetch failed ({url}): {e}");
            false
        }
    };
    if !ok {
        if let Err(e) = fs::remove_file(&tmp)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "rastra: failed to remove partial thumbnail {}: {e}",
                tmp.display()
            );
        }
    } else {
        prune_thumb_dir(thumb_dir, MAX_THUMB_CACHE_BYTES);
    }
    ok
}

fn prune_thumb_dir(dir: &Path, max_bytes: u64) {
    let entries = match fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) => {
            eprintln!("rastra: failed to read thumbnail dir {}: {e}", dir.display());
            return;
        }
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for entry in entries {
        let entry = match entry {
            Ok(ev) => ev,
            Err(e) => {
                eprintln!("rastra: failed to inspect entry in {}: {e}", dir.display());
                continue;
            }
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        match entry.metadata() {
            Ok(meta) => {
                let len = meta.len();
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((modified, len, path));
            }
            Err(e) => {
                eprintln!("rastra: failed to stat thumbnail {}: {e}", path.display());
            }
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(m, _, _)| *m);
    for (_, len, path) in files {
        if total <= max_bytes {
            break;
        }
        match fs::remove_file(&path) {
            Ok(()) => total = total.saturating_sub(len),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("rastra: failed to prune thumbnail {}: {e}", path.display());
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_host::{
        BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, MonitorInfo, RenderImageFxOpts, RunShaderOpts,
        RunVideoOpts, RunWebOpts,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockThumbHost {
        decode_calls: AtomicUsize,
        download_calls: AtomicUsize,
        fail_first_decode: bool,
        download_payload: Vec<u8>,
    }

    impl WallpaperHost for MockThumbHost {
        fn host_caps(&self) -> u64 {
            BP_CAP_SCALED_DECODE | BP_CAP_HTTP_STREAM
        }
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
        fn decode_scaled_rgba(&self, path: &str, max_w: u32, max_h: u32) -> Result<(Vec<u8>, i32, i32), BpErr> {
            let n = self.decode_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_first_decode && n == 0 {
                return Err(BP_ERR_IO);
            }
            let raw = fs::read(path).map_err(|_| BP_ERR_IO)?;
            if raw != b"VALID_THUMB_BYTES" {
                return Err(BP_ERR_IO);
            }
            let len = (max_w * max_h * 4) as usize;
            Ok((vec![180u8; len], max_w as i32, max_h as i32))
        }
        fn http_download_ex(
            &self,
            _: &str,
            dest_path: &str,
            _: u64,
            timeout_ms: u32,
            _: Option<&[u8; 32]>,
            _: &[bp_host::HttpHeader],
        ) -> Result<bp_host::HttpDownloadResult, BpErr> {
            assert_eq!(timeout_ms, THUMB_FETCH_TIMEOUT_MS);
            self.download_calls.fetch_add(1, Ordering::SeqCst);
            fs::write(dest_path, &self.download_payload).map_err(|_| BP_ERR_IO)?;
            Ok(bp_host::HttpDownloadResult {
                err_code: bp_host::BP_OK,
                http_status: 200,
                retry_after_sec: 0,
                bytes_written: self.download_payload.len() as u64,
                sha256_hex: "0".repeat(64),
            })
        }
    }

    #[test]
    fn worker_drops_stale_generation_and_respects_bounded_channel() {
        let cache_dir = std::env::temp_dir().join(format!("rastra_thumb_test_{}", std::process::id()));
        let mut worker = ThumbWorker::spawn(cache_dir.clone());
        assert!(worker.is_running());

        let gen1: Vec<ThumbJob> = (1..=6)
            .map(|i| ThumbJob {
                asset_id: i,
                generation: 1,
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                v2_detail: None,
                fallback_variant: i as usize,
                allow_network: false,
            })
            .collect();
        worker.schedule(1, gen1);

        let gen2: Vec<ThumbJob> = (100..=103)
            .map(|i| ThumbJob {
                asset_id: i,
                generation: 2,
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                v2_detail: None,
                fallback_variant: i as usize,
                allow_network: false,
            })
            .collect();
        worker.schedule(2, gen2);

        let mut received = Vec::new();
        for _ in 0..200 {
            for f in worker.drain_ready(2) {
                assert_eq!(f.generation, 2, "stale gen 1 frame leaked through");
                assert!((100..=103).contains(&f.asset_id));
                assert_eq!(f.width, THUMB_DECODE_W);
                assert_eq!(f.height, THUMB_DECODE_H);
                assert_eq!(f.rgba.len(), (THUMB_DECODE_W * THUMB_DECODE_H * 4) as usize);
                received.push(f.asset_id);
            }
            if received.len() == 4 {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(received.len(), 4, "expected all 4 gen-2 thumbnails");
        let _ = fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn worker_never_writes_disk_cache_index_json() {
        let root = std::env::temp_dir().join(format!("rastra_thumb_no_write_{}", std::process::id()));
        let objects = root.join("objects");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&objects).expect("mkdir objects");
        let index_path = root.join("index.json");
        let original = br#"{"schema":"rastra.cache.v1","entries":[]}"#;
        fs::write(&index_path, original).expect("write index.json");
        let mtime_before = fs::metadata(&index_path).expect("meta").modified().expect("mtime");
        let obj_path = objects.join("deadbeef");
        fs::write(&obj_path, b"VALID_THUMB_BYTES").expect("write object");

        let host = MockThumbHost {
            decode_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            fail_first_decode: false,
            download_payload: Vec::new(),
        };
        let job = ThumbJob {
            asset_id: 7,
            generation: 1,
            local_image: None,
            cached_object_path: Some(obj_path),
            thumb_url: None,
            v2_detail: None,
            fallback_variant: 0,
            allow_network: false,
        };
        let mut shard_cache = HashMap::new();
        let frame = execute_job(&job, &host, &root, &mut shard_cache).expect("decoded frame");
        assert_eq!(frame.rgba[0], 180);
        assert_eq!(fs::read(&index_path).expect("read index"), original);
        assert_eq!(fs::metadata(&index_path).expect("meta").modified().expect("mtime"), mtime_before);
        assert!(!root.join("index.json.tmp").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_cached_thumbnail_is_removed_and_refetched() {
        let root = std::env::temp_dir().join(format!("rastra_thumb_corrupt_{}", std::process::id()));
        let thumb_dir = root.join("thumbs");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&thumb_dir).expect("mkdir thumbs");
        let url = "https://example.com/thumb.jpg";
        let thumb_file = thumb_dir.join(format!("{:016x}.bin", asset_id_from_key(url)));
        fs::write(&thumb_file, b"CORRUPT_PARTIAL_BYTES").expect("write corrupt");

        let host = MockThumbHost {
            decode_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            fail_first_decode: true,
            download_payload: b"VALID_THUMB_BYTES".to_vec(),
        };
        let job = ThumbJob {
            asset_id: 9,
            generation: 1,
            local_image: None,
            cached_object_path: None,
            thumb_url: Some(url.to_string()),
            v2_detail: None,
            fallback_variant: 0,
            allow_network: true,
        };
        let mut shard_cache = HashMap::new();
        let frame = execute_job(&job, &host, &root, &mut shard_cache).expect("refetched frame");
        assert_eq!(host.download_calls.load(Ordering::SeqCst), 1, "expected refetch after corrupt cache");
        assert_eq!(host.decode_calls.load(Ordering::SeqCst), 2, "expected decode retry on refetched file");
        assert_eq!(frame.rgba[0], 180, "expected decoded refetched bytes, not synth tile");
        assert_eq!(fs::read(&thumb_file).expect("read repaired"), b"VALID_THUMB_BYTES");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn execute_job_resolves_v2_detail_shard_off_thread() {
        use bp_catalog::index::index_v2::{
            DetailsEntry, ShardRef, V2_SCHEMA, compress_lz4, encode_details_raw,
        };
        use bp_catalog::sha256::sha256_hex;

        struct ShardAndThumbHost {
            shard_bytes: Vec<u8>,
            shard_fetches: AtomicUsize,
            thumb_fetches: AtomicUsize,
        }

        impl WallpaperHost for ShardAndThumbHost {
            fn host_caps(&self) -> u64 { BP_CAP_SCALED_DECODE | BP_CAP_HTTP_STREAM }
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
            fn decode_scaled_rgba(&self, path: &str, max_w: u32, max_h: u32) -> Result<(Vec<u8>, i32, i32), BpErr> {
                if fs::read(path).map_err(|_| BP_ERR_IO)? != b"VALID_THUMB_BYTES" {
                    return Err(BP_ERR_IO);
                }
                Ok((vec![210u8; (max_w * max_h * 4) as usize], max_w as i32, max_h as i32))
            }
            fn http_download_ex(
                &self,
                url: &str,
                dest_path: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[bp_host::HttpHeader],
            ) -> Result<bp_host::HttpDownloadResult, BpErr> {
                let payload = if url.ends_with(".lz4") {
                    self.shard_fetches.fetch_add(1, Ordering::SeqCst);
                    self.shard_bytes.as_slice()
                } else {
                    self.thumb_fetches.fetch_add(1, Ordering::SeqCst);
                    b"VALID_THUMB_BYTES"
                };
                fs::write(dest_path, payload).map_err(|_| BP_ERR_IO)?;
                Ok(bp_host::HttpDownloadResult {
                    err_code: bp_host::BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: payload.len() as u64,
                    sha256_hex: sha256_hex(payload),
                })
            }
        }

        let root = std::env::temp_dir().join(format!(
            "rastra_thumb_v2_offthread_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let bucket_root = root.join("v2_meta");
        let details = V2Details {
            shard_id: 0,
            entries: vec![DetailsEntry {
                master_url: "https://images-assets.nasa.gov/image/v2/orig.jpg".into(),
                thumb_url: "https://images-assets.nasa.gov/image/v2/thumb.jpg".into(),
                sha256: "b".repeat(64),
                dhash64: 1,
                attribution: "NASA".into(),
                license_url: "https://www.nasa.gov/nasa-brand-center/images-and-media/".into(),
                default_fx: "none".into(),
            }],
        };
        let raw = encode_details_raw(&details).unwrap();
        let compressed = compress_lz4(&raw);
        let manifest = Arc::new(V2Manifest {
            schema: V2_SCHEMA.into(),
            revision: 1,
            generated_at: "2026-12-26T00:00:00Z".into(),
            entry_count: 1,
            index_lz4_sha256: "0".repeat(64),
            index_lz4_bytes: 64,
            index_raw_bytes: 128,
            details_shards: vec![ShardRef {
                shard: 0,
                file: "details-00.lz4".into(),
                sha256: sha256_hex(&compressed),
                lz4_bytes: compressed.len() as u64,
                raw_bytes: raw.len() as u64,
                entry_count: 1,
            }],
            signature: None,
        });
        let host = ShardAndThumbHost {
            shard_bytes: compressed,
            shard_fetches: AtomicUsize::new(0),
            thumb_fetches: AtomicUsize::new(0),
        };
        let job = ThumbJob {
            asset_id: 42,
            generation: 1,
            local_image: None,
            cached_object_path: None,
            thumb_url: None,
            v2_detail: Some(ThumbV2DetailRef {
                bucket_root,
                local_v2_dir: None,
                manifest,
                shard_id: 0,
                detail_index: 0,
            }),
            fallback_variant: 0,
            allow_network: true,
        };
        let mut shard_cache = HashMap::new();
        let frame = execute_job(&job, &host, &root, &mut shard_cache).expect("decoded frame");
        assert_eq!(host.shard_fetches.load(Ordering::SeqCst), 1);
        assert_eq!(host.thumb_fetches.load(Ordering::SeqCst), 1);
        assert_eq!(frame.rgba[0], 210);
        let _ = fs::remove_dir_all(&root);
    }
}
