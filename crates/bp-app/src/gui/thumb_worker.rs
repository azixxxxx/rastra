//! Non-blocking background thumbnail worker (`ADR-0009 §5`).
//!
//! Pipeline:
//! `VisibleWindow` priority queue -> `DiskCache` / thumbnail file cache / `HostHttpFetcher`
//! -> `bp_host_decode_scaled_rgba` (`384x216`) -> bounded RGBA channel (max 2 ready frames)
//! -> UI thread `Presenter::upload_image`.
//!
//! Stale responses are dropped by `(generation, AssetId)` on both worker and UI sides.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use bp_catalog::{CacheConfig, DiskCache, FetchRequest, HttpFetcher};
use bp_host::{BP_CAP_HTTP_STREAM, BP_CAP_SCALED_DECODE, LiveHost, WallpaperHost, has_cap};
use bp_ui::artwork;
use bp_ui::virtual_grid::{AssetId, asset_id_from_key};

use crate::gui::HostHttpFetcher;
use crate::gui::thumb_cache::{THUMB_DECODE_H, THUMB_DECODE_W};

/// Bounded ready-frame RGBA channel capacity (`ADR-0009 §5`: max 2 ready frames).
pub const READY_CHANNEL_CAP: usize = 2;
/// Per-thumbnail remote download ceiling (`4 MiB`).
const MAX_THUMB_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024;
/// Bounded disk budget for `<cache_root>/thumbs/` (`64 MiB`).
const MAX_THUMB_CACHE_BYTES: u64 = 64 * 1024 * 1024;

/// One prioritized thumbnail decode/fetch job derived from `VisibleWindow`.
#[derive(Clone, Debug)]
pub struct ThumbJob {
    pub asset_id: AssetId,
    pub generation: u64,
    pub local_image: Option<String>,
    pub catalog_key: Option<String>,
    pub thumb_url: Option<String>,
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

/// Background thumbnail loader thread with bounded `2`-frame ready RGBA channel.
pub struct ThumbWorker {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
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
        let (tx, rx) = mpsc::sync_channel::<ReadyThumb>(READY_CHANNEL_CAP);
        let shared_bg = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("rastra-thumb-worker".to_string())
            .spawn(move || worker_loop(shared_bg, tx, cache_root))
            .ok();

        Self {
            shared,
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
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            eprintln!("rastra: thumbnail worker panicked on shutdown");
        }
    }
}

fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: SyncSender<ReadyThumb>,
    cache_root: PathBuf,
) {
    let host = LiveHost;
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

        let Some(frame) = execute_job(&job, &host, &cache_root) else {
            continue;
        };

        // Check staleness before enqueueing into the bounded 2-frame RGBA channel.
        if is_stale_or_shutdown(&shared, job.generation) {
            continue;
        }
        if !try_send_until_room_or_stale(&shared, &tx, frame) {
            // Either shutdown requested or frame became stale before UI drained it.
            if is_shutdown(&shared) {
                return;
            }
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

fn execute_job(job: &ThumbJob, host: &dyn WallpaperHost, cache_root: &Path) -> Option<ReadyThumb> {
    let can_decode = has_cap(host.host_caps(), BP_CAP_SCALED_DECODE);

    // 1. Local image file on disk.
    if can_decode
        && let Some(path) = job.local_image.as_deref()
        && let Some(frame) = decode_path_to_ready(job, path, host)
    {
        return Some(frame);
    }

    // 2. Existing DiskCache entry (master object already cached locally).
    if can_decode
        && let Some(key) = job.catalog_key.as_deref()
        && let Ok(cache) = DiskCache::open(CacheConfig::default_at(cache_root))
        && let Some(obj_path) = cache.path_for(key)
        && let Some(p_str) = obj_path.to_str()
        && let Some(frame) = decode_path_to_ready(job, p_str, host)
    {
        return Some(frame);
    }

    // 3. Dedicated bounded thumbnail disk cache + optional HTTPS fetch via inbox OS TLS 1.3.
    if can_decode && let Some(url) = job.thumb_url.as_deref() && !url.is_empty() {
        let thumb_dir = cache_root.join("thumbs");
        let thumb_file = thumb_dir.join(format!("{:016x}.bin", asset_id_from_key(url)));
        if thumb_file.is_file() {
            if let Some(p_str) = thumb_file.to_str()
                && let Some(frame) = decode_path_to_ready(job, p_str, host)
            {
                return Some(frame);
            }
        } else if job.allow_network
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
    let (rgba, w, h) = host.decode_scaled_rgba(path, THUMB_DECODE_W, THUMB_DECODE_H).ok()?;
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
    if fs::create_dir_all(thumb_dir).is_err() {
        return false;
    }
    let tmp = dest.with_extension("part");
    let mut fetcher = HostHttpFetcher::new(host);
    let req = FetchRequest {
        url: url.to_string(),
        max_bytes: MAX_THUMB_DOWNLOAD_BYTES,
        headers: Vec::new(),
    };
    let ok = match fetcher.fetch(&req) {
        Ok(resp) if resp.status == 200 && !resp.body.is_empty() => {
            fs::write(&tmp, &resp.body).is_ok() && fs::rename(&tmp, dest).is_ok()
        }
        _ => false,
    };
    if !ok {
        if let Err(e) = fs::remove_file(&tmp)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("rastra: failed to remove partial thumbnail {}: {e}", tmp.display());
        }
    } else {
        prune_thumb_dir(thumb_dir, MAX_THUMB_CACHE_BYTES);
    }
    ok
}

fn prune_thumb_dir(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            files.push((modified, len, path));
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
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_drops_stale_generation_and_respects_bounded_channel() {
        let cache_dir = std::env::temp_dir().join(format!("rastra_thumb_test_{}", std::process::id()));
        let mut worker = ThumbWorker::spawn(cache_dir.clone());
        assert!(worker.is_running());

        // Schedule generation 1, then immediately supersede with generation 2.
        let gen1: Vec<ThumbJob> = (1..=6)
            .map(|i| ThumbJob {
                asset_id: i,
                generation: 1,
                local_image: None,
                catalog_key: None,
                thumb_url: None,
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
                catalog_key: None,
                thumb_url: None,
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
}
