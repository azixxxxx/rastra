//! Non-blocking background thumbnail worker pool (`ADR-0009 §5`, `ADR-0010 D6`).
//!
//! Pipeline:
//! `VisibleWindow` priority queue -> `4` parallel worker threads (`2` on Windows, `512 KiB` stack,
//! bounded per-host network concurrency `<= 2`) -> pre-resolved cached path / bounded
//! `<cache>/thumbs` / `HostHttpFetcher` (`5s` timeout for both thumbs & v2 shards) ->
//! `bp_host_decode_scaled_rgba` (`640x360`) -> bounded RGBA channel (`READY_CHANNEL_CAP = 6`)
//! -> UI thread `Presenter::upload_image`.
//!
//! Never calls `DiskCache::open(...)` on a worker thread because `DiskCache::open`
//! unconditionally rewrites `index.json`. Stale responses are dropped by `(generation, AssetId)`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use bp_catalog::index::index_v2::{V2Details, V2Manifest};
use bp_catalog::url::{is_byok_asset_url, is_catalog_asset_url, parse_https, redact_url_for_log};
use bp_catalog::{FetchRequest, HttpFetcher, IMAGE_MAX_BYTES};
use bp_host::{BP_CAP_HTTP_STREAM, BP_CAP_SCALED_DECODE, LiveHost, WallpaperHost, has_cap};
use bp_ui::artwork;
use bp_ui::state::ItemSource;
use bp_ui::virtual_grid::{AssetId, asset_id_from_key};

use crate::catalog_runtime::{
    ensure_safe_dir, is_regular_file, is_regular_meta, is_symlink_or_reparse, remove_file_retry,
    rename_replace_retry, resolve_v2_detail_with_timeout,
};
use crate::gui::{HostHttpFetcher, cap_shard_cache_lru};
use crate::gui::thumb_cache::{THUMB_DECODE_H, THUMB_DECODE_W};
use crate::gui::wake_signal::WakeSignal;

/// Bounded ready-frame RGBA channel capacity (`6` ready frames = `~5.3 MiB` ceiling).
pub const READY_CHANNEL_CAP: usize = 6;
/// Maximum thumbnail GPU uploads performed per interactive UI frame (`O2.4`).
pub const MAX_THUMB_UPLOADS_PER_FRAME: usize = 2;
/// Maximum wall-clock time budget spent uploading thumbnails per interactive UI frame (`O2.4`).
pub const MAX_THUMB_UPLOAD_BUDGET: Duration = Duration::from_millis(1);
/// Parallel thumbnail worker thread count (`2` on Windows, `4` on macOS/Linux).
#[cfg(target_os = "windows")]
pub const THUMB_WORKER_COUNT: usize = 2;
/// Parallel thumbnail worker thread count (`2` on Windows, `4` on macOS/Linux).
#[cfg(not(target_os = "windows"))]
pub const THUMB_WORKER_COUNT: usize = 4;
/// Bounded worker thread stack size (`512 KiB`) trimming Windows commit charge.
pub const WORKER_THREAD_STACK_BYTES: usize = 512 * 1024;
/// Maximum concurrent network fetches per remote host across the pool.
const MAX_CONCURRENT_PER_HOST: usize = 2;
/// Per-thumbnail remote download ceiling (`4 MiB`).
const MAX_THUMB_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024;
/// Bounded disk budget for `<cache_root>/thumbs/` (`64 MiB`).
const MAX_THUMB_CACHE_BYTES: u64 = 64 * 1024 * 1024;
/// Short HTTP timeout for background thumbnails AND lazy v2 shard fetches so exit never stalls.
const THUMB_FETCH_TIMEOUT_MS: u32 = 5_000;
/// Maximum time `Drop` waits for in-flight worker iterations before detaching cleanly.
const WORKER_DROP_GRACE: Duration = Duration::from_millis(600);
/// Transient failure backoff schedule (5s -> 15s -> 60s).
const RETRY_BACKOFF_SECS: [u64; 3] = [5, 15, 60];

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
    pub source: ItemSource,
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

/// Per-host network concurrency limiter (`<= 2` concurrent requests per host across the pool).
#[derive(Clone, Default)]
struct HostLimiter {
    state: Arc<(Mutex<HashMap<String, usize>>, Condvar)>,
}

impl HostLimiter {
    fn acquire(
        &self,
        url: &str,
        shared: Option<&Arc<(Mutex<SharedState>, Condvar)>>,
        safety_epoch: u64,
        generation: u64,
        asset_id: AssetId,
        asset_epoch: u64,
    ) -> Option<HostPermit> {
        let host = parse_https(url)
            .map(|(host, _)| host.to_ascii_lowercase())
            .unwrap_or_else(|| {
                let authority = url
                    .split_once("://")
                    .map(|(_, rest)| rest)
                    .unwrap_or(url)
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or("");
                let no_user = authority
                    .rsplit_once('@')
                    .map(|(_, h)| h)
                    .unwrap_or(authority);
                no_user
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            });
        let (lock, cv) = &*self.state;
        let mut map = lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if shared.is_some_and(|sh| {
                is_job_stale_or_shutdown(sh, safety_epoch, generation, asset_id, asset_epoch)
            }) {
                return None;
            }
            let count = map.get(&host).copied().unwrap_or(0);
            if count < MAX_CONCURRENT_PER_HOST {
                map.insert(host.clone(), count + 1);
                break;
            }
            let (next, _) = cv
                .wait_timeout(map, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner());
            map = next;
        }
        Some(HostPermit {
            state: Arc::clone(&self.state),
            host,
        })
    }

    fn notify_all(&self) {
        let _guard = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        self.state.1.notify_all();
    }
}

/// Per-destination mutex registry preventing two worker threads from racing to download/rename
/// the exact same `<cache>/thumbs/<hash>.bin` path simultaneously on Windows.
#[derive(Clone, Default)]
struct DestLocks {
    map: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
}

impl DestLocks {
    fn lock_for(&self, path: &Path) -> Arc<Mutex<()>> {
        let mut guard = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 256 {
            guard.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(
            guard
                .entry(path.to_path_buf())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }
}

struct HostPermit {
    state: Arc<(Mutex<HashMap<String, usize>>, Condvar)>,
    host: String,
}

impl Drop for HostPermit {
    fn drop(&mut self) {
        let (lock, cv) = &*self.state;
        let mut map = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = map.get_mut(&self.host) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                map.remove(&self.host);
            }
        }
        cv.notify_all();
    }
}

struct ReadyFrame {
    safety_epoch: u64,
    asset_epoch: u64,
    thumb: ReadyThumb,
}

struct SharedState {
    safety_epoch: u64,
    generation: u64,
    queue: VecDeque<ThumbJob>,
    in_flight: HashSet<(u64, u64, AssetId, u64)>,
    asset_epochs: HashMap<AssetId, u64>,
    shutdown: bool,
}

struct DoneGuard(Arc<(Mutex<usize>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.0;
        let mut remaining = lock.lock().unwrap_or_else(|e| e.into_inner());
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0 {
            cv.notify_all();
        }
    }
}

type FailureMap = Arc<Mutex<HashMap<AssetId, (Instant, u32)>>>;

/// Condvar-backed race-free signal for ready-channel room (replaces 4 ms busy-poll).
#[derive(Default)]
struct ReadySpace {
    seq: Mutex<u64>,
    cv: Condvar,
}

impl ReadySpace {
    fn ticket(&self) -> u64 {
        *self.seq.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn notify_all(&self) {
        let mut seq = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        *seq = seq.wrapping_add(1);
        self.cv.notify_all();
    }

    fn wait_timeout(&self, seen: u64, dur: Duration) {
        let guard = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != seen {
            return;
        }
        let (_next, _) = self
            .cv
            .wait_timeout(guard, dur)
            .unwrap_or_else(|e| e.into_inner());
    }
}

/// Post-decode quality & scientific-plot screen for `ItemSource::Space` thumbnails.
///
/// Rejects obvious white-paper scientific plots (`>= 22%` pixels with `R,G,B > 235` or
/// `mean_luma > 0.75`) and extreme portrait/square/banner chart aspect ratios
/// (`aspect < 1.20 || aspect > 3.20`) so they are dropped cleanly from the Space grid.
pub fn is_rejected_space_thumb(rgba: &[u8], width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return true;
    }
    let aspect = width as f32 / height as f32;
    if !aspect.is_finite() || !(1.20..=3.20).contains(&aspect) {
        return true;
    }
    let total_px = (width as usize).saturating_mul(height as usize);
    if total_px == 0 || rgba.len() < total_px.saturating_mul(4) {
        return true;
    }
    let mut white_px = 0usize;
    let mut luma_sum = 0.0f64;
    for px in &rgba.as_chunks::<4>().0[..total_px] {
        let (r, g, b) = (px[0], px[1], px[2]);
        if r > 235 && g > 235 && b > 235 {
            white_px += 1;
        }
        luma_sum += (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0;
    }
    let white_ratio = white_px as f64 / total_px as f64;
    let mean_luma = luma_sum / total_px as f64;
    white_ratio >= 0.22 || mean_luma > 0.75
}

/// Background thumbnail loader pool with bounded `6`-frame ready RGBA channel.
pub struct ThumbWorker {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    commit_gate: Arc<Mutex<()>>,
    ready_space: Arc<ReadySpace>,
    failures: FailureMap,
    rejected_assets: Arc<Mutex<Vec<(u64, AssetId)>>>,
    limiter: HostLimiter,
    done: Arc<(Mutex<usize>, Condvar)>,
    ready_rx: Receiver<ReadyFrame>,
    pending_ready: VecDeque<ReadyFrame>,
    current_safety_epoch: u64,
    current_generation: u64,
    local_asset_epochs: HashMap<AssetId, u64>,
    handles: Vec<JoinHandle<()>>,
}

impl ThumbWorker {
    /// Spawn a `4`-thread background worker pool backed by `LiveHost` + `<cache_root>`.
    #[allow(dead_code)]
    pub fn spawn(cache_root: PathBuf) -> Self {
        Self::spawn_with_wake(cache_root, None)
    }

    /// Spawn the thumbnail worker pool with an optional UI [`WakeSignal`] notified on each ready frame.
    pub(crate) fn spawn_with_wake(cache_root: PathBuf, wake: Option<Arc<WakeSignal>>) -> Self {
        let shared = Arc::new((
            Mutex::new(SharedState {
                safety_epoch: 1,
                generation: 0,
                queue: VecDeque::new(),
                in_flight: HashSet::new(),
                asset_epochs: HashMap::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let commit_gate = Arc::new(Mutex::new(()));
        let ready_space = Arc::new(ReadySpace::default());
        let failures: FailureMap = Arc::new(Mutex::new(HashMap::new()));
        let rejected_assets: Arc<Mutex<Vec<(u64, AssetId)>>> = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new((Mutex::new(THUMB_WORKER_COUNT), Condvar::new()));
        let (tx, rx) = mpsc::sync_channel::<ReadyFrame>(READY_CHANNEL_CAP);
        let limiter = HostLimiter::default();
        let dest_locks = DestLocks::default();
        let mut handles = Vec::with_capacity(THUMB_WORKER_COUNT);
        for idx in 0..THUMB_WORKER_COUNT {
            let shared_bg = Arc::clone(&shared);
            let commit_gate_bg = Arc::clone(&commit_gate);
            let ready_bg = Arc::clone(&ready_space);
            let failures_bg = Arc::clone(&failures);
            let rejected_bg = Arc::clone(&rejected_assets);
            let done_bg = Arc::clone(&done);
            let tx_bg = tx.clone();
            let cache_bg = cache_root.clone();
            let limiter_bg = limiter.clone();
            let dest_locks_bg = dest_locks.clone();
            let wake_bg = wake.clone();
            match thread::Builder::new()
                .name(format!("rastra-thumb-worker-{idx}"))
                .stack_size(WORKER_THREAD_STACK_BYTES)
                .spawn(move || {
                    let _guard = DoneGuard(done_bg);
                    // Sweep orphaned `.part` files on worker 0 off the UI startup path.
                    if idx == 0 {
                        sweep_stale_thumb_parts(&cache_bg);
                    }
                    worker_loop(
                        shared_bg,
                        commit_gate_bg,
                        ready_bg,
                        failures_bg,
                        rejected_bg,
                        tx_bg,
                        cache_bg,
                        limiter_bg,
                        dest_locks_bg,
                        wake_bg,
                    );
                }) {
                Ok(h) => handles.push(h),
                Err(e) => {
                    eprintln!("rastra: failed to spawn thumbnail worker thread {idx}: {e}");
                    let (lock, cv) = &*done;
                    let mut remaining = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *remaining = remaining.saturating_sub(1);
                    if *remaining == 0 {
                        cv.notify_all();
                    }
                }
            }
        }
        drop(tx);

        Self {
            shared,
            commit_gate,
            ready_space,
            failures,
            rejected_assets,
            limiter,
            done,
            ready_rx: rx,
            pending_ready: VecDeque::with_capacity(READY_CHANNEL_CAP),
            current_safety_epoch: 1,
            current_generation: 0,
            local_asset_epochs: HashMap::new(),
            handles,
        }
    }

    /// Replace the pending priority queue for the active `VisibleWindow` generation.
    /// Older-generation work is discarded immediately; same-generation offscreen jobs are pruned
    /// so fast scrolling never wastes bandwidth on scrolled-past thumbnails.
    /// Never rolls back `safety_epoch` bumped by [`Self::bump_generation_and_drain`].
    pub fn schedule(&mut self, generation: u64, jobs: Vec<ThumbJob>) {
        let now = Instant::now();
        let gen_changed = generation != self.current_generation;
        if gen_changed {
            self.current_generation = generation;
            self.local_asset_epochs.clear();
        }
        let fresh: Vec<ThumbJob> = jobs
            .into_iter()
            .filter(|job| job.generation == generation)
            .collect();
        {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            if generation != st.generation {
                st.generation = generation;
                st.queue.clear();
                st.asset_epochs.clear();
            } else {
                // Rebuild queue in exact `fresh` center-first priority order.
                st.queue.clear();
            }
            let safety_epoch = st.safety_epoch;
            let fail = self.failures.lock().unwrap_or_else(|e| e.into_inner());
            let mut seen_ids: HashSet<AssetId> = HashSet::with_capacity(fresh.len());
            for job in fresh {
                let asset_epoch = st.asset_epochs.get(&job.asset_id).copied().unwrap_or(0);
                let key = (safety_epoch, generation, job.asset_id, asset_epoch);
                if st.in_flight.contains(&key) || !seen_ids.insert(job.asset_id) {
                    continue;
                }
                // Respect exponential backoff after transient failures; keep attempts intact
                // across layout generation bumps until a retry succeeds or explicit forget/purge.
                if let Some((retry_at, _attempts)) = fail.get(&job.asset_id).copied()
                    && now < retry_at
                {
                    continue;
                }
                st.queue.push_back(job);
            }
            drop(fail);
            if !st.queue.is_empty() {
                cv.notify_all();
            }
        }
        if gen_changed {
            self.limiter.notify_all();
            self.ready_space.notify_all();
        }
    }

    fn frame_matches(&self, frame: &ReadyFrame, expected_generation: u64) -> bool {
        if frame.safety_epoch != self.current_safety_epoch
            || frame.thumb.generation != expected_generation
        {
            return false;
        }
        let expected_asset_epoch = self
            .local_asset_epochs
            .get(&frame.thumb.asset_id)
            .copied()
            .unwrap_or(0);
        frame.asset_epoch == expected_asset_epoch
    }

    /// Move fresh decoded frames from `ready_rx` into the bounded `pending_ready` queue,
    /// discarding any stale-generation, pre-purge, or forgotten-asset frames immediately.
    fn pump_ready_queue(&mut self, expected_generation: u64) {
        let cur_safety = self.current_safety_epoch;
        let local_epochs = &self.local_asset_epochs;
        self.pending_ready.retain(|f| {
            f.safety_epoch == cur_safety
                && f.thumb.generation == expected_generation
                && f.asset_epoch == local_epochs.get(&f.thumb.asset_id).copied().unwrap_or(0)
        });
        let mut drained_any = false;
        while self.pending_ready.len() < READY_CHANNEL_CAP {
            match self.ready_rx.try_recv() {
                Ok(frame) => {
                    drained_any = true;
                    if self.frame_matches(&frame, expected_generation) {
                        self.pending_ready.push_back(frame);
                    }
                }
                Err(_) => break,
            }
        }
        if drained_any {
            // Wake any worker waiting for channel room.
            self.ready_space.notify_all();
        }
    }

    /// Non-blocking drain of ALL ready RGBA frames matching `expected_generation` (headless/tests).
    /// Frames with stale `generation`, pre-purge `safety_epoch`, or forgotten `asset_epoch` are dropped.
    #[allow(dead_code)]
    pub fn drain_ready(&mut self, expected_generation: u64) -> Vec<ReadyThumb> {
        self.pump_ready_queue(expected_generation);
        let mut ready: Vec<ReadyThumb> = self.pending_ready.drain(..).map(|f| f.thumb).collect();
        while let Ok(frame) = self.ready_rx.try_recv() {
            if self.frame_matches(&frame, expected_generation) {
                ready.push(frame.thumb);
            }
        }
        // Wake any worker waiting for channel room.
        self.ready_space.notify_all();
        ready
    }

    /// Non-blocking bounded pop of one ready RGBA frame matching `expected_generation` (`O2.4`).
    /// Leaves remaining decoded frames in the bounded `pending_ready` queue for subsequent frames.
    pub fn pop_ready(&mut self, expected_generation: u64) -> Option<ReadyThumb> {
        self.pump_ready_queue(expected_generation);
        let next = self.pending_ready.pop_front().map(|f| f.thumb);
        if next.is_some() {
            self.pump_ready_queue(expected_generation);
        }
        next
    }

    /// Non-blocking bounded drain of at most `max_items` ready frames matching `expected_generation`.
    #[allow(dead_code)]
    pub fn drain_ready_bounded(
        &mut self,
        expected_generation: u64,
        max_items: usize,
    ) -> Vec<ReadyThumb> {
        self.pump_ready_queue(expected_generation);
        let take = max_items.min(self.pending_ready.len());
        let mut out = Vec::with_capacity(take);
        for _ in 0..take {
            if let Some(frame) = self.pending_ready.pop_front() {
                out.push(frame.thumb);
            }
        }
        if !out.is_empty() {
            self.pump_ready_queue(expected_generation);
        }
        out
    }

    /// Returns `true` when at least one decoded frame matching `expected_generation` is queued.
    pub fn has_pending_ready(&mut self, expected_generation: u64) -> bool {
        self.pump_ready_queue(expected_generation);
        !self.pending_ready.is_empty()
    }

    /// Clear tracking for a specific `AssetId` (e.g. after LRU eviction or shader bake completion)
    /// and invalidate any queued, buffered, or in-flight stale job for that asset.
    pub fn forget_asset(&mut self, generation: u64, id: AssetId) {
        self.pending_ready
            .retain(|f| !(f.thumb.generation == generation && f.thumb.asset_id == id));
        let bumped_epoch = {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.queue
                .retain(|j| !(j.generation == generation && j.asset_id == id));
            // Only bump `asset_epochs` for the active generation so an eviction carrying an older
            // generation never desynchronizes `shared.asset_epochs` from `local_asset_epochs`.
            if generation == st.generation {
                let epoch = st.asset_epochs.entry(id).or_insert(0);
                *epoch = epoch.wrapping_add(1);
                Some(*epoch)
            } else {
                None
            }
        };
        if let Some(new_epoch) = bumped_epoch
            && generation == self.current_generation
        {
            self.local_asset_epochs.insert(id, new_epoch);
        }
        let mut fail = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        fail.remove(&id);
        self.ready_space.notify_all();
    }

    /// Non-blocking drain of `ItemSource::Space` assets rejected by the post-decode plot/aspect screen
    /// belonging to the active post-purge safety epoch.
    pub fn drain_rejected_assets(&mut self) -> Vec<AssetId> {
        let mut guard = self
            .rejected_assets
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cur_safety = self.current_safety_epoch;
        let drained = std::mem::take(&mut *guard);
        let mut out = Vec::with_capacity(drained.len());
        for (epoch, aid) in drained {
            if epoch == cur_safety && !out.contains(&aid) {
                out.push(aid);
            }
        }
        out
    }

    /// Monotonically bump safety epoch & worker generation, clear queued jobs, and drain all
    /// ready/pending frames immediately (used during Strict Instant Purge when stepping down
    /// `ContentPurity`). Subsequent `schedule(old_gen, ...)` calls cannot roll back `safety_epoch`.
    pub fn bump_generation_and_drain(&mut self) -> u64 {
        let next_safety = self.current_safety_epoch.wrapping_add(1).max(1);
        let next_gen = self.current_generation.wrapping_add(1).max(1);
        self.current_safety_epoch = next_safety;
        self.current_generation = next_gen;
        self.local_asset_epochs.clear();
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.safety_epoch = next_safety;
            st.generation = next_gen;
            st.queue.clear();
            st.asset_epochs.clear();
        }
        // Synchronize with any in-progress thumbnail rename commit section (after releasing
        // `shared.0` to preserve strict `commit_gate -> shared.0` lock order) so no stale
        // worker can publish a purged thumbnail back onto disk after this call returns.
        {
            let _gate = self.commit_gate.lock().unwrap_or_else(|e| e.into_inner());
        }
        self.pending_ready.clear();
        while self.ready_rx.try_recv().is_ok() {}
        self.failures.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.rejected_assets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.ready_space.notify_all();
        self.limiter.notify_all();
        next_gen
    }

    #[allow(dead_code)]
    pub fn current_generation(&self) -> u64 {
        self.current_generation
    }

    #[cfg(test)]
    fn is_running(&self) -> bool {
        !self.handles.is_empty()
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.safety_epoch = st.safety_epoch.wrapping_add(1).max(1);
            st.shutdown = true;
            st.queue.clear();
            self.shared.1.notify_all();
        }
        self.ready_space.notify_all();
        self.limiter.notify_all();
        let exited = {
            let mut remaining = self.done.0.lock().unwrap_or_else(|e| e.into_inner());
            let deadline = Instant::now() + WORKER_DROP_GRACE;
            loop {
                if *remaining == 0 {
                    break true;
                }
                let wait_left = deadline.saturating_duration_since(Instant::now());
                if wait_left.is_zero() {
                    break false;
                }
                let (next, _) = self
                    .done
                    .1
                    .wait_timeout(remaining, wait_left)
                    .unwrap_or_else(|e| e.into_inner());
                remaining = next;
            }
        };
        for handle in self.handles.drain(..) {
            if exited || handle.is_finished() {
                if handle.join().is_err() {
                    eprintln!("rastra: thumbnail worker panicked on shutdown");
                }
            } else {
                eprintln!("rastra: thumbnail worker still finishing HTTP request on exit; detaching");
                drop(handle);
            }
        }
    }
}

enum JobOutcome {
    Ready(ReadyThumb),
    /// Network fetch failed transiently: retry with backoff instead of caching a fake tile.
    TransientFailure,
    /// Decoded `ItemSource::Space` thumbnail failed post-decode scientific-plot / aspect check.
    RejectedSpace(AssetId),
}

fn record_failure(failures: &FailureMap, asset_id: AssetId) {
    let mut fail = failures.lock().unwrap_or_else(|e| e.into_inner());
    let attempts = fail.get(&asset_id).map(|(_, a)| *a).unwrap_or(0);
    let idx = (attempts as usize).min(RETRY_BACKOFF_SECS.len() - 1);
    let delay = Duration::from_secs(RETRY_BACKOFF_SECS[idx]);
    fail.insert(asset_id, (Instant::now() + delay, attempts.saturating_add(1)));
    while fail.len() > 1024 {
        let Some(oldest) = fail.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| *k) else {
            break;
        };
        fail.remove(&oldest);
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    commit_gate: Arc<Mutex<()>>,
    ready_space: Arc<ReadySpace>,
    failures: FailureMap,
    rejected_assets: Arc<Mutex<Vec<(u64, AssetId)>>>,
    tx: SyncSender<ReadyFrame>,
    cache_root: PathBuf,
    limiter: HostLimiter,
    dest_locks: DestLocks,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    let mut shard_cache: HashMap<String, Arc<V2Details>> = HashMap::new();
    let mut shard_order: VecDeque<String> = VecDeque::new();
    loop {
        let (job, safety_epoch, start_epoch) = {
            let (lock, cv) = &*shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            while st.queue.is_empty() && !st.shutdown {
                let (next, _) = cv
                    .wait_timeout(st, Duration::from_millis(250))
                    .unwrap_or_else(|e| e.into_inner());
                st = next;
            }
            if st.shutdown {
                return;
            }
            let cur_gen = st.generation;
            let cur_safety = st.safety_epoch;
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
            let epoch = st.asset_epochs.get(&job.asset_id).copied().unwrap_or(0);
            st.in_flight
                .insert((cur_safety, job.generation, job.asset_id, epoch));
            (job, cur_safety, epoch)
        };

        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute_job_gated(
                &job,
                &host,
                &cache_root,
                &mut shard_cache,
                &mut shard_order,
                &limiter,
                &dest_locks,
                Some(&shared),
                Some(&commit_gate),
                safety_epoch,
                start_epoch,
            )
        })) {
            Ok(out) => out,
            Err(_) => {
                eprintln!(
                    "rastra: thumbnail worker job panicked for asset {}; recovering thread",
                    job.asset_id
                );
                JobOutcome::TransientFailure
            }
        };
        // Update backoff/failure state BEFORE releasing `in_flight` so `schedule()` never sees a
        // window where an expired retry_at is dispatched before `attempts` is incremented.
        match &outcome {
            JobOutcome::TransientFailure => {
                if !is_job_stale_or_shutdown(
                    &shared,
                    safety_epoch,
                    job.generation,
                    job.asset_id,
                    start_epoch,
                ) {
                    record_failure(&failures, job.asset_id);
                }
            }
            JobOutcome::Ready(_) | JobOutcome::RejectedSpace(_) => {
                let mut fail = failures.lock().unwrap_or_else(|e| e.into_inner());
                fail.remove(&job.asset_id);
            }
        }
        let invalidated = {
            let mut st = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.in_flight
                .remove(&(safety_epoch, job.generation, job.asset_id, start_epoch));
            st.shutdown
                || st.safety_epoch != safety_epoch
                || st.generation != job.generation
                || st.asset_epochs.get(&job.asset_id).copied().unwrap_or(0) != start_epoch
        };

        match outcome {
            JobOutcome::TransientFailure => continue,
            JobOutcome::RejectedSpace(aid) => {
                if !invalidated && !is_shutdown(&shared) {
                    {
                        let mut rej = rejected_assets.lock().unwrap_or_else(|e| e.into_inner());
                        if rej.len() < 4096 && !rej.iter().any(|&(e, id)| e == safety_epoch && id == aid) {
                            rej.push((safety_epoch, aid));
                        }
                    }
                    if let Some(w) = &wake {
                        w.notify();
                    }
                }
            }
            JobOutcome::Ready(thumb) => {
                if invalidated {
                    continue;
                }
                let frame = ReadyFrame {
                    safety_epoch,
                    asset_epoch: start_epoch,
                    thumb,
                };
                if try_send_until_room_or_stale(&shared, &ready_space, &tx, frame) {
                    if let Some(w) = &wake {
                        w.notify();
                    }
                } else if is_shutdown(&shared) {
                    return;
                }
            }
        }
    }
}

fn is_shutdown(shared: &Arc<(Mutex<SharedState>, Condvar)>) -> bool {
    shared.0.lock().map_or(true, |st| st.shutdown)
}

fn is_job_stale_or_shutdown(
    shared: &Arc<(Mutex<SharedState>, Condvar)>,
    safety_epoch: u64,
    generation: u64,
    asset_id: AssetId,
    asset_epoch: u64,
) -> bool {
    shared.0.lock().map_or(true, |st| {
        st.shutdown
            || st.safety_epoch != safety_epoch
            || st.generation != generation
            || st.asset_epochs.get(&asset_id).copied().unwrap_or(0) != asset_epoch
    })
}

fn try_send_until_room_or_stale(
    shared: &Arc<(Mutex<SharedState>, Condvar)>,
    ready_space: &Arc<ReadySpace>,
    tx: &SyncSender<ReadyFrame>,
    mut frame: ReadyFrame,
) -> bool {
    let safety_epoch = frame.safety_epoch;
    let generation = frame.thumb.generation;
    let asset_id = frame.thumb.asset_id;
    let asset_epoch = frame.asset_epoch;
    loop {
        if is_job_stale_or_shutdown(shared, safety_epoch, generation, asset_id, asset_epoch) {
            return false;
        }
        let seen = ready_space.ticket();
        match tx.try_send(frame) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(returned)) => {
                if is_job_stale_or_shutdown(shared, safety_epoch, generation, asset_id, asset_epoch)
                {
                    return false;
                }
                frame = returned;
                ready_space.wait_timeout(seen, Duration::from_millis(50));
            }
        }
    }
}

enum DecodedThumb {
    Ready(ReadyThumb),
    RejectedSpace,
    Failed,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn execute_job(
    job: &ThumbJob,
    host: &dyn WallpaperHost,
    cache_root: &Path,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut VecDeque<String>,
    limiter: &HostLimiter,
    dest_locks: &DestLocks,
    shared: Option<&Arc<(Mutex<SharedState>, Condvar)>>,
    safety_epoch: u64,
    asset_epoch: u64,
) -> JobOutcome {
    execute_job_gated(
        job,
        host,
        cache_root,
        shard_cache,
        shard_order,
        limiter,
        dest_locks,
        shared,
        None,
        safety_epoch,
        asset_epoch,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_job_gated(
    job: &ThumbJob,
    host: &dyn WallpaperHost,
    cache_root: &Path,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut VecDeque<String>,
    limiter: &HostLimiter,
    dest_locks: &DestLocks,
    shared: Option<&Arc<(Mutex<SharedState>, Condvar)>>,
    commit_gate: Option<&Mutex<()>>,
    safety_epoch: u64,
    asset_epoch: u64,
) -> JobOutcome {
    let can_decode = has_cap(host.host_caps(), BP_CAP_SCALED_DECODE);

    // 1. Local image file on disk.
    if can_decode
        && let Some(path) = job.local_image.as_deref()
    {
        match decode_path_to_ready(job, path, host) {
            DecodedThumb::Ready(frame) => return JobOutcome::Ready(frame),
            DecodedThumb::RejectedSpace => return JobOutcome::RejectedSpace(job.asset_id),
            DecodedThumb::Failed => {}
        }
    }

    // 2. Pre-resolved read-only DiskCache object path (zero writes to index.json).
    if can_decode
        && let Some(obj_path) = job.cached_object_path.as_deref()
        && is_regular_file(obj_path)
        && let Some(p_str) = obj_path.to_str()
    {
        match decode_path_to_ready(job, p_str, host) {
            DecodedThumb::Ready(frame) => return JobOutcome::Ready(frame),
            DecodedThumb::RejectedSpace => return JobOutcome::RejectedSpace(job.asset_id),
            DecodedThumb::Failed => {}
        }
    }

    // 2b. Resolve missing external catalog/v2 `details-XX.lz4` shard off the GUI thread.
    let mut resolved_thumb_url = job.thumb_url.clone();
    if resolved_thumb_url.is_none()
        && let Some(v2) = &job.v2_detail
    {
        let net_host = job.allow_network.then_some(host);
        let res = resolve_v2_detail_with_timeout(
            &v2.bucket_root,
            v2.local_v2_dir.as_deref(),
            &v2.manifest,
            v2.shard_id,
            v2.detail_index,
            shard_cache,
            net_host,
            THUMB_FETCH_TIMEOUT_MS,
        );
        cap_shard_cache_lru(shard_cache, shard_order, v2.shard_id);
        match res {
            Ok(detail) if !detail.thumb_url.is_empty() => {
                resolved_thumb_url = Some(detail.thumb_url);
            }
            Ok(_) => {}
            Err(e) => {
                if job.allow_network {
                    eprintln!(
                        "rastra: thumbnail shard resolve failed ({}): {e}",
                        v2.manifest.revision
                    );
                    return JobOutcome::TransientFailure;
                }
            }
        }
    }

    // 3. Dedicated bounded thumbnail disk cache + optional HTTPS fetch via inbox OS TLS 1.3.
    if can_decode
        && let Some(url) = resolved_thumb_url.as_deref()
        && !url.is_empty()
    {
        let thumb_dir = cache_root.join("thumbs");
        let thumb_file = thumb_dir.join(format!("{:016x}.bin", asset_id_from_key(url)));
        if is_regular_file(&thumb_file) {
            if let Some(p_str) = thumb_file.to_str() {
                match decode_path_to_ready(job, p_str, host) {
                    DecodedThumb::Ready(frame) => return JobOutcome::Ready(frame),
                    DecodedThumb::RejectedSpace => {
                        if let Err(e) = remove_file_retry(&thumb_file) {
                            eprintln!(
                                "rastra: failed to remove rejected space thumbnail {}: {e}",
                                thumb_file.display()
                            );
                        }
                        return JobOutcome::RejectedSpace(job.asset_id);
                    }
                    DecodedThumb::Failed => {}
                }
            }
            // Corrupt/partial cached thumbnail: remove it and fall through to refetch.
            if let Err(e) = remove_file_retry(&thumb_file) {
                eprintln!(
                    "rastra: failed to remove corrupt thumbnail {}: {e}",
                    thumb_file.display()
                );
            }
        }
        if job.allow_network && has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
            // Serialize duplicate downloads targeting the exact same `<hash>.bin` path so two
            // worker threads never race on Windows `fs::rename` / `remove_file`.
            let file_mutex = dest_locks.lock_for(&thumb_file);
            let _file_guard = file_mutex.lock().unwrap_or_else(|e| e.into_inner());
            if shared.is_some_and(|sh| {
                is_job_stale_or_shutdown(sh, safety_epoch, job.generation, job.asset_id, asset_epoch)
            }) {
                return JobOutcome::TransientFailure;
            }
            // Re-check disk after acquiring per-destination lock: a peer worker may have just saved it.
            if is_regular_file(&thumb_file)
                && let Some(p_str) = thumb_file.to_str()
            {
                match decode_path_to_ready(job, p_str, host) {
                    DecodedThumb::Ready(frame) => return JobOutcome::Ready(frame),
                    DecodedThumb::RejectedSpace => {
                        if let Err(e) = remove_file_retry(&thumb_file) {
                            eprintln!(
                                "rastra: failed to remove rejected space thumbnail {}: {e}",
                                thumb_file.display()
                            );
                        }
                        return JobOutcome::RejectedSpace(job.asset_id);
                    }
                    DecodedThumb::Failed => {
                        if let Err(e) = remove_file_retry(&thumb_file) {
                            eprintln!(
                                "rastra: failed to remove corrupt cached thumbnail {}: {e}",
                                thumb_file.display()
                            );
                        }
                    }
                }
            }
            let downloaded = {
                let Some(_permit) = limiter.acquire(
                    url,
                    shared,
                    safety_epoch,
                    job.generation,
                    job.asset_id,
                    asset_epoch,
                ) else {
                    return JobOutcome::TransientFailure;
                };
                download_thumb_via_host(
                    host,
                    url,
                    &thumb_dir,
                    &thumb_file,
                    shared,
                    commit_gate,
                    safety_epoch,
                    job.generation,
                    job.asset_id,
                    asset_epoch,
                )
            };
            // Prune AFTER releasing `HostPermit` so disk scanning never blocks network permits.
            if downloaded {
                prune_thumb_dir_throttled(&thumb_dir, MAX_THUMB_CACHE_BYTES);
                if let Some(p_str) = thumb_file.to_str() {
                    match decode_path_to_ready(job, p_str, host) {
                        DecodedThumb::Ready(frame) => return JobOutcome::Ready(frame),
                        DecodedThumb::RejectedSpace => {
                            if let Err(e) = remove_file_retry(&thumb_file) {
                                eprintln!(
                                    "rastra: failed to remove rejected space thumbnail {}: {e}",
                                    thumb_file.display()
                                );
                            }
                            return JobOutcome::RejectedSpace(job.asset_id);
                        }
                        DecodedThumb::Failed => {}
                    }
                }
                // Un-decodable HTTP 200 payload (e.g. HTML error/CAPTCHA/truncated file):
                // delete the corrupt .bin and return TransientFailure so backoff kicks in
                // instead of permanently caching a fake procedural tile.
                if let Err(e) = remove_file_retry(&thumb_file) {
                    eprintln!(
                        "rastra: failed to remove undecodable thumbnail {}: {e}",
                        thumb_file.display()
                    );
                }
                return JobOutcome::TransientFailure;
            } else {
                // Remote fetch failed transiently: retry with backoff instead of caching a fake tile.
                return JobOutcome::TransientFailure;
            }
        }
    }

    // 4. Crisp procedural architectural tile fallback for built-in shaders or offline entries.
    let rgba = artwork::synth_library_tile(job.fallback_variant, THUMB_DECODE_W, THUMB_DECODE_H);
    JobOutcome::Ready(ReadyThumb {
        asset_id: job.asset_id,
        generation: job.generation,
        width: THUMB_DECODE_W,
        height: THUMB_DECODE_H,
        rgba,
    })
}

fn decode_path_to_ready(job: &ThumbJob, path: &str, host: &dyn WallpaperHost) -> DecodedThumb {
    // Enforce the repository's 64 MiB image size ceiling before handing local files to the native decoder.
    if let Ok(meta) = fs::metadata(path)
        && (!meta.is_file() || meta.len() == 0 || meta.len() > IMAGE_MAX_BYTES)
    {
        return DecodedThumb::Failed;
    }
    let Ok((rgba, w, h)) = host.decode_scaled_rgba(path, THUMB_DECODE_W, THUMB_DECODE_H) else {
        return DecodedThumb::Failed;
    };
    if w <= 0 || h <= 0 {
        return DecodedThumb::Failed;
    }
    let Some(expected) = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)) else {
        return DecodedThumb::Failed;
    };
    if rgba.len() < expected {
        return DecodedThumb::Failed;
    }
    let (uw, uh) = (w as u32, h as u32);
    if job.source == ItemSource::Space && is_rejected_space_thumb(&rgba, uw, uh) {
        return DecodedThumb::RejectedSpace;
    }
    DecodedThumb::Ready(ReadyThumb {
        asset_id: job.asset_id,
        generation: job.generation,
        width: uw,
        height: uh,
        rgba,
    })
}

#[allow(clippy::too_many_arguments)]
fn download_thumb_via_host(
    host: &dyn WallpaperHost,
    url: &str,
    thumb_dir: &Path,
    dest: &Path,
    shared: Option<&Arc<(Mutex<SharedState>, Condvar)>>,
    commit_gate: Option<&Mutex<()>>,
    safety_epoch: u64,
    generation: u64,
    asset_id: AssetId,
    asset_epoch: u64,
) -> bool {
    if !is_catalog_asset_url(url) && !is_byok_asset_url(url) {
        eprintln!(
            "rastra: thumbnail URL host rejected ({})",
            redact_url_for_log(url)
        );
        return false;
    }
    if let Err(e) = ensure_safe_dir(thumb_dir) {
        eprintln!("rastra: {e}");
        return false;
    }
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dest.with_extension(format!("{}.{}.{nanos:x}.part", std::process::id(), seq));
    let mut fetcher = HostHttpFetcher::with_timeout(host, THUMB_FETCH_TIMEOUT_MS);
    let req = FetchRequest {
        url: url.to_string(),
        max_bytes: MAX_THUMB_DOWNLOAD_BYTES,
        headers: Vec::new(),
    };
    let ok = match fetcher.fetch(&req) {
        Ok(resp) if resp.status == 200 && !resp.body.is_empty() => {
            if shared.is_some_and(|sh| {
                is_job_stale_or_shutdown(sh, safety_epoch, generation, asset_id, asset_epoch)
            }) {
                // Safety epoch / generation bumped (e.g. purity step-down purge) while HTTP
                // download was in-flight: refuse to commit a purged thumbnail back onto disk.
                false
            } else if let Err(e) = fs::write(&tmp, &resp.body) {
                eprintln!(
                    "rastra: failed to write thumbnail temp file {}: {e}",
                    tmp.display()
                );
                false
            } else {
                let _gate = commit_gate.map(|g| g.lock().unwrap_or_else(|e| e.into_inner()));
                if shared.is_some_and(|sh| {
                    is_job_stale_or_shutdown(sh, safety_epoch, generation, asset_id, asset_epoch)
                }) {
                    false
                } else if let Err(e) = rename_replace_retry(&tmp, dest) {
                    // Only reuse a locked existing `dest` on Windows if it is a regular non-reparse
                    // file whose bytes match the freshly downloaded `resp.body` exactly.
                    let dest_matches = fs::symlink_metadata(dest).is_ok_and(|m| {
                        is_regular_meta(&m) && m.len() == resp.body.len() as u64
                    }) && bp_core::binary::read_file_capped(dest, MAX_THUMB_DOWNLOAD_BYTES)
                        .is_ok_and(|existing| existing == resp.body);
                    if dest_matches {
                        if let Err(rm_err) = remove_file_retry(&tmp) {
                            eprintln!(
                                "rastra: failed to clean duplicate thumbnail temp {}: {rm_err}",
                                tmp.display()
                            );
                        }
                        true
                    } else {
                        eprintln!(
                            "rastra: failed to commit thumbnail {} -> {}: {e}",
                            tmp.display(),
                            dest.display()
                        );
                        false
                    }
                } else if shared.is_some_and(|sh| {
                    is_job_stale_or_shutdown(sh, safety_epoch, generation, asset_id, asset_epoch)
                }) {
                    // Post-rename staleness re-check closes the Strict Instant Purge check-then-rename window.
                    if let Err(rm_err) = remove_file_retry(dest) {
                        eprintln!(
                            "rastra: failed to remove post-purge thumbnail {}: {rm_err}",
                            dest.display()
                        );
                    }
                    false
                } else {
                    true
                }
            }
        }
        Ok(_) => false,
        Err(e) => {
            eprintln!(
                "rastra: thumbnail fetch failed ({}): {e}",
                redact_url_for_log(url)
            );
            false
        }
    };
    if !ok
        && let Err(e) = remove_file_retry(&tmp)
    {
        eprintln!(
            "rastra: failed to remove partial thumbnail {}: {e}",
            tmp.display()
        );
    }
    ok
}

/// Remove orphaned `.part` thumbnail temp files left by a previous crashed session (>10 min old).
fn sweep_stale_thumb_parts(cache_root: &Path) {
    let dir = cache_root.join("thumbs");
    let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
        return;
    };
    if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(600))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "part") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
            continue;
        }
        let old = meta.modified().map(|m| m < cutoff).unwrap_or(false);
        if old
            && let Err(e) = remove_file_retry(&path)
        {
            eprintln!(
                "rastra: failed to sweep stale thumbnail part {}: {e}",
                path.display()
            );
        }
    }
}

fn prune_thumb_dir_throttled(dir: &Path, max_bytes: u64) {
    static LAST_PRUNE_BY_DIR: OnceLock<Mutex<HashMap<PathBuf, Instant>>> = OnceLock::new();
    let map_lock = LAST_PRUNE_BY_DIR.get_or_init(|| Mutex::new(HashMap::new()));
    let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let now = Instant::now();
    {
        let mut guard = map_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&last) = guard.get(&key)
            && now.saturating_duration_since(last) < Duration::from_secs(30)
        {
            return;
        }
        if guard.len() >= 64 {
            guard.retain(|p, _| p.is_dir());
        }
        // Claim throttle slot up front so two peer workers at the 30 s boundary never scan simultaneously.
        guard.insert(key.clone(), now);
    }
    if !prune_thumb_dir(dir, max_bytes) {
        let mut guard = map_lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&key);
    }
}

fn prune_thumb_dir(dir: &Path, max_bytes: u64) -> bool {
    let entries = match fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) => {
            eprintln!("rastra: failed to read thumbnail dir {}: {e}", dir.display());
            return false;
        }
    };
    let fresh_cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(30))
        .unwrap_or(SystemTime::UNIX_EPOCH);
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
        // Never prune active `.part` temp files (handled solely by `sweep_stale_thumb_parts`).
        if path.extension().is_some_and(|e| e == "part") {
            continue;
        }
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_symlink_or_reparse(&meta) || !meta.file_type().is_file() {
                    continue;
                }
                let len = meta.len();
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total = total.saturating_add(len);
                if modified < fresh_cutoff {
                    files.push((modified, len, path));
                }
            }
            Err(e) => {
                eprintln!("rastra: failed to stat thumbnail {}: {e}", path.display());
            }
        }
    }
    if total <= max_bytes {
        return true;
    }
    files.sort_by_key(|(m, _, _)| *m);
    for (_, len, path) in files {
        if total <= max_bytes {
            break;
        }
        match remove_file_retry(&path) {
            Ok(()) => total = total.saturating_sub(len),
            Err(e) => {
                eprintln!("rastra: failed to prune thumbnail {}: {e}", path.display());
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_host::{
        BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, MonitorInfo, RenderImageFxOpts, RunShaderOpts,
        RunVideoOpts, RunWebOpts,
    };
    use std::sync::atomic::AtomicUsize;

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

    fn run_job(
        job: &ThumbJob,
        host: &dyn WallpaperHost,
        root: &Path,
        shard_cache: &mut HashMap<String, Arc<V2Details>>,
    ) -> Option<ReadyThumb> {
        let mut order = VecDeque::new();
        match execute_job(
            job,
            host,
            root,
            shard_cache,
            &mut order,
            &HostLimiter::default(),
            &DestLocks::default(),
            None,
            1,
            0,
        ) {
            JobOutcome::Ready(frame) => Some(frame),
            JobOutcome::TransientFailure | JobOutcome::RejectedSpace(_) => None,
        }
    }

    #[test]
    fn worker_pool_drops_stale_generation_and_respects_bounded_channel() {
        assert_eq!(READY_CHANNEL_CAP, 6);
        assert_eq!(WORKER_THREAD_STACK_BYTES, 512 * 1024);
        let cache_dir = std::env::temp_dir().join(format!("rastra_thumb_test_{}", std::process::id()));
        let mut worker = ThumbWorker::spawn(cache_dir.clone());
        assert!(worker.is_running());

        let gen1: Vec<ThumbJob> = (1..=6)
            .map(|i| ThumbJob {
                asset_id: i,
                generation: 1,
                source: ItemSource::Curated,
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
                source: ItemSource::Curated,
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
        for _ in 0..400 {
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
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: Some(obj_path),
            thumb_url: None,
            v2_detail: None,
            fallback_variant: 0,
            allow_network: false,
        };
        let mut shard_cache = HashMap::new();
        let frame = run_job(&job, &host, &root, &mut shard_cache).expect("decoded frame");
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
        let url = "https://images-assets.nasa.gov/image/test/thumb.jpg";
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
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: None,
            thumb_url: Some(url.to_string()),
            v2_detail: None,
            fallback_variant: 0,
            allow_network: true,
        };
        let mut shard_cache = HashMap::new();
        let frame = run_job(&job, &host, &root, &mut shard_cache).expect("refetched frame");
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
                timeout_ms: u32,
                _: Option<&[u8; 32]>,
                _: &[bp_host::HttpHeader],
            ) -> Result<bp_host::HttpDownloadResult, BpErr> {
                assert_eq!(timeout_ms, THUMB_FETCH_TIMEOUT_MS, "shard fetch must use 5s timeout");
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
            source: ItemSource::Curated,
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
        let frame = run_job(&job, &host, &root, &mut shard_cache).expect("decoded frame");
        assert_eq!(host.shard_fetches.load(Ordering::SeqCst), 1);
        assert_eq!(host.thumb_fetches.load(Ordering::SeqCst), 1);
        assert_eq!(frame.rgba[0], 210);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn undecodable_http_200_thumb_is_deleted_and_returns_transient_failure() {
        let root = std::env::temp_dir().join(format!(
            "rastra_thumb_undecodable_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let url = "https://images-assets.nasa.gov/image/bad200/thumb.jpg";
        let thumb_file = root
            .join("thumbs")
            .join(format!("{:016x}.bin", asset_id_from_key(url)));
        let host = MockThumbHost {
            decode_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            fail_first_decode: false,
            download_payload: b"<html>captcha</html>".to_vec(),
        };
        let job = ThumbJob {
            asset_id: 55,
            generation: 1,
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: None,
            thumb_url: Some(url.to_string()),
            v2_detail: None,
            fallback_variant: 0,
            allow_network: true,
        };
        let mut shard_cache = HashMap::new();
        let mut order = VecDeque::new();
        let outcome = execute_job(
            &job,
            &host,
            &root,
            &mut shard_cache,
            &mut order,
            &HostLimiter::default(),
            &DestLocks::default(),
            None,
            1,
            0,
        );
        assert!(
            matches!(outcome, JobOutcome::TransientFailure),
            "undecodable HTTP 200 must return TransientFailure, not a fake synth tile"
        );
        assert!(!thumb_file.exists(), "undecodable .bin must be deleted");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disallowed_thumb_host_is_rejected_before_network() {
        let root = std::env::temp_dir().join(format!(
            "rastra_thumb_ssrf_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let host = MockThumbHost {
            decode_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            fail_first_decode: false,
            download_payload: b"VALID_THUMB_BYTES".to_vec(),
        };
        let job = ThumbJob {
            asset_id: 56,
            generation: 1,
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: None,
            thumb_url: Some("https://internal.corp.example/secret?token=abc".to_string()),
            v2_detail: None,
            fallback_variant: 0,
            allow_network: true,
        };
        let mut shard_cache = HashMap::new();
        let mut order = VecDeque::new();
        let outcome = execute_job(
            &job,
            &host,
            &root,
            &mut shard_cache,
            &mut order,
            &HostLimiter::default(),
            &DestLocks::default(),
            None,
            1,
            0,
        );
        assert!(matches!(outcome, JobOutcome::TransientFailure));
        assert_eq!(host.download_calls.load(Ordering::SeqCst), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn exponential_backoff_advances_attempts_across_retries() {
        let failures: FailureMap = Arc::new(Mutex::new(HashMap::new()));
        record_failure(&failures, 77);
        let (t1, a1) = failures.lock().unwrap().get(&77).copied().unwrap();
        assert_eq!(a1, 1);
        record_failure(&failures, 77);
        let (t2, a2) = failures.lock().unwrap().get(&77).copied().unwrap();
        assert_eq!(a2, 2);
        assert!(t2 > t1 + Duration::from_secs(5), "second backoff should jump from 5s to 15s");
        record_failure(&failures, 77);
        let (t3, a3) = failures.lock().unwrap().get(&77).copied().unwrap();
        assert_eq!(a3, 3);
        assert!(t3 > t2 + Duration::from_secs(30), "third backoff should jump from 15s to 60s");
    }

    #[test]
    fn o24_bounded_drain_ready_respects_per_frame_cap_and_drops_stale_generations() {
        let cache_dir = std::env::temp_dir().join(format!(
            "rastra_thumb_bounded_o24_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&cache_dir);
        let mut worker = ThumbWorker::spawn(cache_dir.clone());

        let gen1: Vec<ThumbJob> = (1..=6)
            .map(|i| ThumbJob {
                asset_id: i,
                generation: 1,
                source: ItemSource::Curated,
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                v2_detail: None,
                fallback_variant: i as usize,
                allow_network: false,
            })
            .collect();
        worker.schedule(1, gen1);

        // Wait until at least 4 frames have been decoded into the bounded queue.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            worker.pump_ready_queue(1);
            if worker.pending_ready.len() >= 4 {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            worker.pending_ready.len() >= 4,
            "expected >= 4 queued frames, got {}",
            worker.pending_ready.len()
        );

        // Bounded drain MUST cap each call to MAX_THUMB_UPLOADS_PER_FRAME (<= 2)
        // while keeping remaining decoded frames queued for subsequent frames.
        let batch1 = worker.drain_ready_bounded(1, MAX_THUMB_UPLOADS_PER_FRAME);
        assert_eq!(batch1.len(), MAX_THUMB_UPLOADS_PER_FRAME);
        assert!(
            worker.has_pending_ready(1),
            "remaining decoded thumbnails must stay queued for next frame"
        );
        let batch2 = worker.drain_ready_bounded(1, MAX_THUMB_UPLOADS_PER_FRAME);
        assert_eq!(batch2.len(), MAX_THUMB_UPLOADS_PER_FRAME);

        // Advancing to generation 2 must immediately discard stale buffered gen-1 frames.
        assert!(!worker.has_pending_ready(2));
        assert!(worker.drain_ready_bounded(2, MAX_THUMB_UPLOADS_PER_FRAME).is_empty());

        let _ = fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn space_post_decode_rejects_white_plots_and_extreme_aspects_while_admitting_astrophotos() {
        // 1. Rich dark 16:9 astrophoto (640x360, aspect 1.78, low white%) -> ADMITTED!
        let mut nebula = vec![0u8; 640 * 360 * 4];
        for (i, px) in nebula.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let glow = if i % 50 == 0 { 245u8 } else { 28u8 }; // only 2% bright stars
            *px = [glow, glow / 2, (glow as u16 * 3 / 4).min(255) as u8, 255];
        }
        assert!(!is_rejected_space_thumb(&nebula, 640, 360));

        // 2. White-paper scientific plot (24% pure white background RGB > 235 on 16:9) -> REJECTED!
        let mut white_plot = vec![24u8; 100 * 60 * 4];
        for (i, px) in white_plot.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if i < (100 * 60 * 24) / 100 {
                *px = [242, 244, 240, 255];
            } else {
                *px = [30, 35, 45, 255];
            }
        }
        assert!(is_rejected_space_thumb(&white_plot, 100, 60));

        // 3. Light-gray scientific figure (`mean_luma > 0.75` even with RGB <= 235) -> REJECTED!
        let gray_fig = [215u8, 215, 215, 255].repeat(160 * 100);
        assert!(is_rejected_space_thumb(&gray_fig, 160, 100));

        // 4. Square / portrait / extreme wide banner charts (`aspect < 1.20 || aspect > 3.20`) -> REJECTED!
        let dark_sq = [25u8, 30, 45, 255].repeat(360 * 360);
        assert!(is_rejected_space_thumb(&dark_sq, 360, 360), "1:1 square chart must be rejected");
        let dark_portrait = [25u8, 30, 45, 255].repeat(240 * 360);
        assert!(is_rejected_space_thumb(&dark_portrait, 240, 360), "portrait chart must be rejected");
        let dark_strip = [25u8, 30, 45, 255].repeat(640 * 160);
        assert!(is_rejected_space_thumb(&dark_strip, 640, 160), "4:1 banner chart must be rejected");

        // 5. Non-Space sources (e.g. Curated / Wallhaven) are NOT rejected by the Space screen.
        let root = std::env::temp_dir().join(format!(
            "rastra_space_reject_job_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let thumb_dir = root.join("thumbs");
        fs::create_dir_all(&thumb_dir).unwrap();
        let url = "https://cdn.esawebb.org/archives/images/screen/plot1.jpg";
        let thumb_file = thumb_dir.join(format!("{:016x}.bin", asset_id_from_key(url)));
        fs::write(&thumb_file, b"VALID_THUMB_BYTES").unwrap();
        // MockThumbHost decodes `vec![180u8; 640*360*4]` -> mean_luma = 180/255 = 0.705 < 0.75,
        // so build a host returning a bright white-paper plot (`240u8`).
        struct WhitePlotHost;
        impl WallpaperHost for WhitePlotHost {
            fn host_caps(&self) -> u64 { BP_CAP_SCALED_DECODE }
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
            fn decode_scaled_rgba(&self, _: &str, max_w: u32, max_h: u32) -> Result<(Vec<u8>, i32, i32), BpErr> {
                Ok((vec![245u8; (max_w * max_h * 4) as usize], max_w as i32, max_h as i32))
            }
        }
        let space_job = ThumbJob {
            asset_id: 909,
            generation: 1,
            source: ItemSource::Space,
            local_image: None,
            cached_object_path: None,
            thumb_url: Some(url.to_string()),
            v2_detail: None,
            fallback_variant: 0,
            allow_network: false,
        };
        let mut sc = HashMap::new();
        let mut so = VecDeque::new();
        let out = execute_job(
            &space_job,
            &WhitePlotHost,
            &root,
            &mut sc,
            &mut so,
            &HostLimiter::default(),
            &DestLocks::default(),
            None,
            1,
            0,
        );
        assert!(matches!(out, JobOutcome::RejectedSpace(909)));
        assert!(!thumb_file.exists(), "rejected Space plot thumb file must be cleaned from disk");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn purity_purge_safety_epoch_cannot_be_rolled_back_by_old_generation_schedule() {
        let root = std::env::temp_dir().join(format!(
            "rastra_thumb_purge_epoch_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let mut worker = ThumbWorker::spawn(root.clone());

        // Queue generation 5 work, let frames arrive, then trigger Strict Instant Purge.
        let job_old = ThumbJob {
            asset_id: 500,
            generation: 5,
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: None,
            thumb_url: None,
            v2_detail: None,
            fallback_variant: 0,
            allow_network: false,
        };
        worker.schedule(5, vec![job_old]);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !worker.has_pending_ready(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(worker.has_pending_ready(5));

        let pre_purge_safety = worker.current_safety_epoch;
        let _ = worker.bump_generation_and_drain();
        let post_purge_safety = worker.current_safety_epoch;
        assert!(post_purge_safety > pre_purge_safety);

        // Simulate a stale rejected Space asset from before purge: must NOT leak out.
        worker
            .rejected_assets
            .lock()
            .unwrap()
            .push((pre_purge_safety, 999));
        assert!(
            worker.drain_rejected_assets().is_empty(),
            "pre-purge rejected asset must not leak after purge"
        );

        // Scheduling again with old layout generation 5 must NOT roll back `safety_epoch`.
        worker.schedule(5, Vec::new());
        assert_eq!(worker.current_safety_epoch, post_purge_safety);
        assert_eq!(worker.shared.0.lock().unwrap().safety_epoch, post_purge_safety);
        assert!(worker.pop_ready(5).is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn forget_asset_invalidates_buffered_frame_and_allows_immediate_reschedule() {
        let root = std::env::temp_dir().join(format!(
            "rastra_thumb_forget_epoch_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let mut worker = ThumbWorker::spawn(root.clone());

        let mk_job = |variant: usize| ThumbJob {
            asset_id: 707,
            generation: 3,
            source: ItemSource::Curated,
            local_image: None,
            cached_object_path: None,
            thumb_url: None,
            v2_detail: None,
            fallback_variant: variant,
            allow_network: false,
        };
        worker.schedule(3, vec![mk_job(1)]);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !worker.has_pending_ready(3) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(worker.has_pending_ready(3));

        // Forgetting asset 707 must drop buffered frame and bump asset_epoch so a fresh job
        // can be immediately scheduled even if an older epoch were still in flight.
        worker.forget_asset(3, 707);
        assert!(worker.pop_ready(3).is_none());

        worker.schedule(3, vec![mk_job(2)]);
        let deadline2 = Instant::now() + Duration::from_secs(2);
        let mut got = None;
        while Instant::now() < deadline2 {
            if let Some(frame) = worker.pop_ready(3) {
                got = Some(frame);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got.expect("rescheduled frame delivered").asset_id, 707);

        // Stale-generation `forget_asset` must NEVER desync `asset_epochs` for active generation 3.
        worker.forget_asset(2, 707);
        worker.schedule(3, vec![mk_job(3)]);
        let deadline3 = Instant::now() + Duration::from_secs(2);
        let mut got_after_stale_forget = None;
        while Instant::now() < deadline3 {
            if let Some(frame) = worker.pop_ready(3) {
                got_after_stale_forget = Some(frame);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            got_after_stale_forget
                .expect("stale-generation forget must not drop active generation frames")
                .asset_id,
            707
        );
        let _ = fs::remove_dir_all(&root);
    }
}
