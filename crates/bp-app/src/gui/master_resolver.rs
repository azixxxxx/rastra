//! Non-blocking background 4K Master Resolver, Tier-2 AI 2.5D Depth Map Generator, and
//! on-demand `Depth-Anything-V2-Small` Model Installer (`ADR-0011`).
//!
//! Shares exact on-disk cache paths with `ApplyWorker` (`<cache>/wallhaven/<id>.<ext>`,
//! `<cache>/extra_sources/<id>.<ext>`, and verified `DiskCache` catalog entries) so opening
//! a card in Studio upgrades smoothly from the `640x360` Library thumb to a crisp 4K
//! (`<= 3840x2160`) master off the UI thread, and clicking `APPLY` reuses that exact file.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::Entry;
use bp_catalog::index::index_v2::{V2Details, V2Manifest};
use bp_core::binary::read_file_capped;
use bp_core::depth_engine::{
    DEPTH_MAP_H, DEPTH_MAP_W, DepthModelStatus, load_or_generate_depth_r8,
};
use bp_core::shader::{
    ShaderPayload, compile_custom_shader_for_os, compile_library_shader_for_os,
};
use bp_host::{LiveHost, WallpaperHost};
use bp_ui::state::DepthModelUiState;
use bp_ui::virtual_grid::AssetId;

use crate::catalog_runtime::resolve_v2_detail;
use crate::commands::{AppEnv, install_depth_model_verified};
use crate::gui::apply_worker::{
    download_extra_source_master_gated, download_wallhaven_master_gated,
    resolve_verified_catalog_entry_gated,
};
use crate::gui::studio_preview::{
    FileMetaStamp, MAX_CUSTOM_WGSL_BYTES, compact_shader_err, decode_studio_image,
    extract_video_poster_frame, file_meta_stamp, fnv1a_64,
};
use crate::gui::wake_signal::WakeSignal;

const RESOLVER_DROP_GRACE: Duration = Duration::from_millis(500);
const FAILED_BACKOFF_BASE_SECS: u64 = 8;
const FAILED_BACKOFF_MAX_SECS: u64 = 60;
const FAILED_BACKOFF_MAX_ENTRIES: usize = 64;

fn backoff_duration(attempts: u8) -> Duration {
    let shift = attempts.saturating_sub(1).min(4);
    let secs = FAILED_BACKOFF_BASE_SECS
        .saturating_mul(1u64 << shift)
        .min(FAILED_BACKOFF_MAX_SECS);
    Duration::from_secs(secs)
}

fn record_failure(map: &mut HashMap<AssetId, (Instant, u8)>, asset_id: AssetId) {
    if map.len() >= FAILED_BACKOFF_MAX_ENTRIES
        && !map.contains_key(&asset_id)
        && let Some((&oldest_id, _)) = map.iter().min_by_key(|(_, (when, _))| *when)
    {
        map.remove(&oldest_id);
    }
    let entry = map.entry(asset_id).or_insert((Instant::now(), 0));
    entry.0 = Instant::now();
    entry.1 = entry.1.saturating_add(1);
}

fn in_failure_backoff(map: &HashMap<AssetId, (Instant, u8)>, asset_id: AssetId) -> bool {
    map.get(&asset_id)
        .is_some_and(|(when, attempts)| when.elapsed() < backoff_duration(*attempts))
}

fn rgba_sample_fingerprint(rgba: &[u8], width: u32, height: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &width.to_le_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for &b in &height.to_le_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let step = (rgba.len() / 256).max(1);
    for &b in rgba.iter().step_by(step) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Local, video, cached, or remote source description handed to [`MasterResolver`] for
/// off-thread Studio 4K decode / poster extraction (`D04-P1-8`).
#[derive(Clone)]
pub(crate) enum MasterSource {
    LocalFile(PathBuf),
    VideoPoster {
        video_path: PathBuf,
    },
    CatalogV1(Entry),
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
    Wallhaven {
        id: String,
        master_url: String,
    },
    ExtraSource {
        id: String,
        master_url: String,
    },
}

/// Queued 4K master fetch + decode job.
pub(crate) struct MasterJob {
    pub generation: u64,
    pub asset_id: AssetId,
    pub source: MasterSource,
    pub env: AppEnv,
}

/// Decoded 4K master frame (or failure) returned to the GUI thread.
pub(crate) struct MasterOutcome {
    pub generation: u64,
    pub asset_id: AssetId,
    pub result: Result<DecodedMaster, String>,
}

/// Decoded full-resolution Studio image ready for `HERO_IMAGE_SLOT` upload.
pub(crate) struct DecodedMaster {
    pub local_path: PathBuf,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Queued one-shot `512x288` R8 depth-map generation job.
pub(crate) struct DepthJob {
    pub generation: u64,
    pub asset_id: AssetId,
    pub cache_dir: PathBuf,
    pub cache_key: String,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Completed `512x288` R8 depth map ready for `Presenter::upload_depth_r8`.
pub(crate) struct DepthOutcome {
    pub generation: u64,
    pub asset_id: AssetId,
    pub result: Result<(Vec<u8>, u32, u32), String>,
}

/// Queued off-thread Studio shader compile job (custom WGSL file read + Naga or built-in shader, `O2.4`).
pub(crate) struct ShaderCompileJob {
    pub generation: u64,
    pub asset_id: AssetId,
    pub key: String,
    pub is_custom_path: bool,
    pub os_shader_tag: &'static str,
}

/// Completed off-thread Studio shader compilation result guarded by `(asset_id, generation)`.
pub(crate) struct ShaderCompileOutcome {
    pub generation: u64,
    pub asset_id: AssetId,
    pub key: String,
    pub is_custom_path: bool,
    pub stamp: Option<FileMetaStamp>,
    pub content_hash: u64,
    pub result: Result<ShaderPayload, String>,
}

/// Completed background `Depth-Anything-V2-Small` installation outcome.
pub(crate) struct ModelInstallOutcome {
    pub ui_state: DepthModelUiState,
    pub status_msg: String,
}

struct MasterShared {
    pending: Option<MasterJob>,
    shutdown: bool,
}

struct DepthShared {
    pending_depth: Option<DepthJob>,
    shutdown: bool,
}

struct ShaderShared {
    pending: Option<ShaderCompileJob>,
    shutdown: bool,
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let mut done = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.0.1.notify_all();
    }
}

fn bump_gen(atom: &AtomicU64) -> u64 {
    let mut cur = atom.load(Ordering::SeqCst);
    loop {
        let next = cur.wrapping_add(1).max(1);
        match atom.compare_exchange_weak(cur, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next,
            Err(obs) => cur = obs,
        }
    }
}

/// Triple-lane background worker:
/// 1. `rastra-master-resolver` — resolves & decodes local/remote 4K Studio masters and video
///    posters off the UI thread (`D04-P1-8`), dropping stale jobs on card switch.
/// 2. `rastra-depth-worker` — computes cached `512x288` R8 depth maps (`< 25 ms`) with zero
///    head-of-line blocking from model downloads (`D04-P2-10`).
/// 3. `rastra-depth-installer` — dedicated on-demand thread for 180s `Depth-Anything-V2-Small`
///    downloads & SHA-256 verification (`D04-P2-10`), with liveness & panic recovery (`D04-P2-4`).
pub(crate) struct MasterResolver {
    wake: Option<Arc<WakeSignal>>,

    master_gen: Arc<AtomicU64>,
    master_commit_gate: Arc<Mutex<()>>,
    master_shared: Arc<(Mutex<MasterShared>, Condvar)>,
    master_done: Arc<(Mutex<bool>, Condvar)>,
    master_rx: Receiver<MasterOutcome>,
    master_handle: Option<JoinHandle<()>>,
    active_master_asset: Option<AssetId>,
    failed_master: HashMap<AssetId, (Instant, u8)>,

    shader_gen: Arc<AtomicU64>,
    shader_shared: Arc<(Mutex<ShaderShared>, Condvar)>,
    shader_done: Arc<(Mutex<bool>, Condvar)>,
    shader_rx: Receiver<ShaderCompileOutcome>,
    shader_handle: Option<JoinHandle<()>>,
    active_shader_target: Option<(AssetId, String, bool)>,

    depth_gen: Arc<AtomicU64>,
    depth_shared: Arc<(Mutex<DepthShared>, Condvar)>,
    depth_done: Arc<(Mutex<bool>, Condvar)>,
    depth_rx: Receiver<DepthOutcome>,
    depth_handle: Option<JoinHandle<()>>,
    active_depth_asset: Option<(AssetId, u64)>,
    failed_depth: HashMap<AssetId, (Instant, u8)>,

    install_tx: Sender<(u64, ModelInstallOutcome)>,
    install_rx: Receiver<(u64, ModelInstallOutcome)>,
    install_gen: u64,
    install_cancel: Arc<AtomicBool>,
    install_done: Arc<(Mutex<bool>, Condvar)>,
    install_handle: Option<JoinHandle<()>>,
    install_in_flight: bool,
}

impl MasterResolver {
    #[allow(dead_code)]
    pub(crate) fn spawn() -> Self {
        Self::spawn_with_wake(None)
    }

    pub(crate) fn spawn_with_wake(wake: Option<Arc<WakeSignal>>) -> Self {
        let master_gen = Arc::new(AtomicU64::new(0));
        let master_commit_gate = Arc::new(Mutex::new(()));
        let master_shared = Arc::new((
            Mutex::new(MasterShared {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let master_done = Arc::new((Mutex::new(false), Condvar::new()));
        let (master_tx, master_rx) = mpsc::channel::<MasterOutcome>();

        let m_gen_bg = Arc::clone(&master_gen);
        let m_gate_bg = Arc::clone(&master_commit_gate);
        let m_sh_bg = Arc::clone(&master_shared);
        let m_done_bg = Arc::clone(&master_done);
        let m_wake_bg = wake.clone();
        let master_handle = match thread::Builder::new()
            .name("rastra-master-resolver".to_string())
            .spawn(move || {
                let _guard = DoneGuard(m_done_bg);
                master_worker_loop(m_gen_bg, m_gate_bg, m_sh_bg, master_tx, m_wake_bg);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn master resolver thread: {e}");
                if let Ok(mut d) = master_done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        let shader_gen = Arc::new(AtomicU64::new(0));
        let shader_shared = Arc::new((
            Mutex::new(ShaderShared {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let shader_done = Arc::new((Mutex::new(false), Condvar::new()));
        let (shader_tx, shader_rx) = mpsc::channel::<ShaderCompileOutcome>();

        let s_gen_bg = Arc::clone(&shader_gen);
        let s_sh_bg = Arc::clone(&shader_shared);
        let s_done_bg = Arc::clone(&shader_done);
        let s_wake_bg = wake.clone();
        let shader_handle = match thread::Builder::new()
            .name("rastra-shader-compiler".to_string())
            .spawn(move || {
                let _guard = DoneGuard(s_done_bg);
                shader_worker_loop(s_gen_bg, s_sh_bg, shader_tx, s_wake_bg);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn shader compiler thread: {e}");
                if let Ok(mut d) = shader_done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        let depth_gen = Arc::new(AtomicU64::new(0));
        let depth_shared = Arc::new((
            Mutex::new(DepthShared {
                pending_depth: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let depth_done = Arc::new((Mutex::new(false), Condvar::new()));
        let (depth_tx, depth_rx) = mpsc::channel::<DepthOutcome>();
        let (install_tx, install_rx) = mpsc::channel::<(u64, ModelInstallOutcome)>();
        let install_done = Arc::new((Mutex::new(true), Condvar::new()));

        let d_gen_bg = Arc::clone(&depth_gen);
        let d_sh_bg = Arc::clone(&depth_shared);
        let d_done_bg = Arc::clone(&depth_done);
        let d_wake_bg = wake.clone();
        let depth_handle = match thread::Builder::new()
            .name("rastra-depth-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(d_done_bg);
                depth_worker_loop(d_gen_bg, d_sh_bg, depth_tx, d_wake_bg);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn depth worker thread: {e}");
                if let Ok(mut d) = depth_done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        Self {
            wake,
            master_gen,
            master_commit_gate,
            master_shared,
            master_done,
            master_rx,
            master_handle,
            active_master_asset: None,
            failed_master: HashMap::new(),
            shader_gen,
            shader_shared,
            shader_done,
            shader_rx,
            shader_handle,
            active_shader_target: None,
            depth_gen,
            depth_shared,
            depth_done,
            depth_rx,
            depth_handle,
            active_depth_asset: None,
            failed_depth: HashMap::new(),
            install_tx,
            install_rx,
            install_gen: 0,
            install_cancel: Arc::new(AtomicBool::new(false)),
            install_done,
            install_handle: None,
            install_in_flight: false,
        }
    }

    pub(crate) fn current_master_generation(&self) -> u64 {
        self.master_gen.load(Ordering::SeqCst)
    }

    pub(crate) fn current_shader_generation(&self) -> u64 {
        self.shader_gen.load(Ordering::SeqCst)
    }

    /// Schedule off-thread Naga/library/custom shader compilation for `(asset_id, key)`.
    /// Deduplicates when the exact `(asset_id, key)` is already compiling; cancels stale work on switch.
    pub(crate) fn schedule_shader(
        &mut self,
        asset_id: AssetId,
        key: String,
        is_custom_path: bool,
        os_shader_tag: &'static str,
    ) -> Option<u64> {
        if self.shader_handle.as_ref().is_none_or(|h| h.is_finished()) {
            return None;
        }
        if self
            .active_shader_target
            .as_ref()
            .is_some_and(|(aid, k, custom)| *aid == asset_id && k == &key && *custom == is_custom_path)
        {
            return Some(self.current_shader_generation());
        }
        let mut st = self.shader_shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let generation = bump_gen(&self.shader_gen);
        self.active_shader_target = Some((asset_id, key.clone(), is_custom_path));
        st.pending = Some(ShaderCompileJob {
            generation,
            asset_id,
            key,
            is_custom_path,
            os_shader_tag,
        });
        self.shader_shared.1.notify_all();
        Some(generation)
    }

    /// Cancel any in-flight Studio shader compilation job and drain stale outcomes.
    pub(crate) fn cancel_shader(&mut self) {
        if self.active_shader_target.is_some() {
            bump_gen(&self.shader_gen);
            self.active_shader_target = None;
            let mut st = self.shader_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.pending = None;
        }
        while self.shader_rx.try_recv().is_ok() {}
    }

    /// Non-blocking drain of the latest completed shader compilation matching `shader_gen`.
    pub(crate) fn poll_shader(&mut self) -> Option<ShaderCompileOutcome> {
        let cur = self.shader_gen.load(Ordering::SeqCst);
        let mut latest = None;
        while let Ok(out) = self.shader_rx.try_recv() {
            if out.generation == cur {
                latest = Some(out);
            }
        }
        if latest.is_some() {
            self.active_shader_target = None;
            return latest;
        }
        if let Some((aid, key, is_custom_path)) = self.active_shader_target.clone()
            && self.shader_handle.as_ref().is_none_or(|h| h.is_finished())
        {
            if let Some(h) = self.shader_handle.take()
                && h.join().is_err()
            {
                eprintln!("rastra: shader compiler worker panicked on exit");
            }
            while let Ok(out) = self.shader_rx.try_recv() {
                if out.generation == cur {
                    latest = Some(out);
                }
            }
            self.active_shader_target = None;
            if latest.is_some() {
                return latest;
            }
            return Some(ShaderCompileOutcome {
                generation: cur,
                asset_id: aid,
                key,
                is_custom_path,
                stamp: None,
                content_hash: 0,
                result: Err("shader compiler worker exited unexpectedly".to_string()),
            });
        }
        None
    }

    /// Schedule a 4K master resolve + decode for `asset_id` (deduplicated if already active).
    /// Returns `true` if a new background job was queued.
    pub(crate) fn schedule_master(
        &mut self,
        asset_id: AssetId,
        source: MasterSource,
        env: AppEnv,
    ) -> bool {
        if self.master_handle.as_ref().is_none_or(|h| h.is_finished()) {
            return false;
        }
        if self.active_master_asset == Some(asset_id) {
            return false;
        }
        if in_failure_backoff(&self.failed_master, asset_id) {
            return false;
        }
        let mut st = self.master_shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let generation = bump_gen(&self.master_gen);
        self.active_master_asset = Some(asset_id);
        st.pending = Some(MasterJob {
            generation,
            asset_id,
            source,
            env,
        });
        self.master_shared.1.notify_all();
        true
    }

    /// Cancel any in-flight 4K master job (e.g. when switching to a shader or local cached card,
    /// or during Strict Instant Purge) and immediately synchronize with any in-progress disk
    /// publish rename so no cancelled download can publish files after `cancel_master()` returns.
    /// Preserves per-asset failure cooldowns so alternating offline cards does not bypass backoff.
    pub(crate) fn cancel_master(&mut self) {
        bump_gen(&self.master_gen);
        self.active_master_asset = None;
        {
            let mut st = self.master_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.pending = None;
        }
        // Synchronize after releasing `master_shared` so an in-flight publish rename completes
        // or aborts before callers purge disk files / ledger entries.
        {
            let _gate = self.master_commit_gate.lock().unwrap_or_else(|e| e.into_inner());
        }
        while self.master_rx.try_recv().is_ok() {}
    }

    /// Synchronize with any in-progress publish/rename critical section on the master resolver
    /// without cancelling an allowed in-flight job.
    pub(crate) fn sync_commit_gate(&self) {
        let _gate = self.master_commit_gate.lock().unwrap_or_else(|e| e.into_inner());
    }

    /// Returns `true` when `asset_id` currently has an in-flight 4K master job.
    pub(crate) fn is_master_active(&self, asset_id: AssetId) -> bool {
        self.active_master_asset == Some(asset_id)
    }

    /// Record a master upload/install failure so the caller does not spin-retry every frame.
    pub(crate) fn note_master_failure(&mut self, asset_id: AssetId) {
        record_failure(&mut self.failed_master, asset_id);
    }

    /// Non-blocking drain of the latest completed 4K master matching the active generation.
    pub(crate) fn poll_master(&mut self) -> Option<MasterOutcome> {
        let cur = self.master_gen.load(Ordering::SeqCst);
        let mut latest = None;
        while let Ok(out) = self.master_rx.try_recv() {
            if out.generation == cur {
                latest = Some(out);
            }
        }
        if let Some(ref out) = latest {
            self.active_master_asset = None;
            if out.result.is_err() {
                record_failure(&mut self.failed_master, out.asset_id);
            } else {
                self.failed_master.remove(&out.asset_id);
            }
            return latest;
        }
        // D04-P2-4: worker liveness recovery so UI never wedges on "LOADING HD...".
        if let Some(aid) = self.active_master_asset
            && self.master_handle.as_ref().is_none_or(|h| h.is_finished())
        {
            if let Some(h) = self.master_handle.take()
                && h.join().is_err()
            {
                eprintln!("rastra: master resolver worker panicked on exit");
            }
            while let Ok(out) = self.master_rx.try_recv() {
                if out.generation == cur {
                    latest = Some(out);
                }
            }
            self.active_master_asset = None;
            if let Some(ref out) = latest {
                if out.result.is_err() {
                    record_failure(&mut self.failed_master, out.asset_id);
                } else {
                    self.failed_master.remove(&out.asset_id);
                }
                return latest;
            }
            record_failure(&mut self.failed_master, aid);
            return Some(MasterOutcome {
                generation: cur,
                asset_id: aid,
                result: Err("master resolver worker exited unexpectedly".to_string()),
            });
        }
        None
    }

    /// Cancel any in-flight depth job (e.g., on 4K master upgrade, selection change, or Depth AI OFF)
    /// and release any unread depth outcome immediately.
    pub(crate) fn cancel_depth(&mut self) {
        bump_gen(&self.depth_gen);
        self.active_depth_asset = None;
        {
            let mut st = self.depth_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_depth = None;
        }
        while self.depth_rx.try_recv().is_ok() {}
    }

    /// Record a depth failure (e.g. GPU upload failure) into per-asset exponential backoff.
    pub(crate) fn note_depth_failure(&mut self, asset_id: AssetId) {
        record_failure(&mut self.failed_depth, asset_id);
    }

    /// Clear any cached depth failure backoff for `asset_id` (e.g. after 4K master arrives).
    pub(crate) fn clear_depth_failure(&mut self, asset_id: AssetId) {
        self.failed_depth.remove(&asset_id);
    }

    /// Queue off-thread `512x288` R8 depth-map generation for `asset_id`.
    pub(crate) fn schedule_depth(
        &mut self,
        asset_id: AssetId,
        cache_dir: PathBuf,
        cache_key: String,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) -> bool {
        if self.depth_handle.as_ref().is_none_or(|h| h.is_finished()) {
            return false;
        }
        let sample_fp = rgba_sample_fingerprint(&rgba, width, height);
        if self.active_depth_asset == Some((asset_id, sample_fp)) {
            return false;
        }
        if in_failure_backoff(&self.failed_depth, asset_id) {
            return false;
        }
        let mut st = self.depth_shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let generation = bump_gen(&self.depth_gen);
        self.active_depth_asset = Some((asset_id, sample_fp));
        st.pending_depth = Some(DepthJob {
            generation,
            asset_id,
            cache_dir,
            cache_key,
            rgba,
            width,
            height,
        });
        self.depth_shared.1.notify_all();
        true
    }

    /// Non-blocking drain of the latest completed `512x288` R8 depth map.
    pub(crate) fn poll_depth(&mut self) -> Option<DepthOutcome> {
        let cur = self.depth_gen.load(Ordering::SeqCst);
        let mut latest = None;
        while let Ok(out) = self.depth_rx.try_recv() {
            if out.generation == cur {
                latest = Some(out);
            }
        }
        if let Some(ref out) = latest {
            self.active_depth_asset = None;
            if out.result.is_err() {
                record_failure(&mut self.failed_depth, out.asset_id);
            } else {
                self.failed_depth.remove(&out.asset_id);
            }
            return latest;
        }
        // D04-P2-4: worker liveness recovery if the depth thread exited unexpectedly.
        if let Some((aid, _)) = self.active_depth_asset
            && self.depth_handle.as_ref().is_none_or(|h| h.is_finished())
        {
            if let Some(h) = self.depth_handle.take()
                && h.join().is_err()
            {
                eprintln!("rastra: depth worker panicked on exit");
            }
            while let Ok(out) = self.depth_rx.try_recv() {
                if out.generation == cur {
                    latest = Some(out);
                }
            }
            self.active_depth_asset = None;
            if let Some(ref out) = latest {
                if out.result.is_err() {
                    record_failure(&mut self.failed_depth, out.asset_id);
                } else {
                    self.failed_depth.remove(&out.asset_id);
                }
                return latest;
            }
            record_failure(&mut self.failed_depth, aid);
            return Some(DepthOutcome {
                generation: cur,
                asset_id: aid,
                result: Err("depth worker exited unexpectedly".to_string()),
            });
        }
        None
    }

    /// Start background download & SHA-256 verification of `Depth-Anything-V2-Small` on a
    /// dedicated installer thread completely separate from `rastra-depth-worker` (`D04-P2-10`).
    pub(crate) fn schedule_model_install(&mut self, cache_root: PathBuf) -> bool {
        self.spawn_model_install_task(move || {
            let host = LiveHost;
            match install_depth_model_verified(&cache_root, &host) {
                Ok(DepthModelStatus::Ready { .. }) => ModelInstallOutcome {
                    ui_state: DepthModelUiState::Ready,
                    status_msg: "DEPTH AI MODEL READY".to_string(),
                },
                Ok(_) => ModelInstallOutcome {
                    ui_state: DepthModelUiState::Error,
                    status_msg: "DEPTH AI ERR: UNEXPECTED STATUS".to_string(),
                },
                Err(e) => ModelInstallOutcome {
                    ui_state: DepthModelUiState::Error,
                    status_msg: format!("DEPTH AI ERR: {e}"),
                },
            }
        })
    }

    fn spawn_model_install_task<F>(&mut self, task: F) -> bool
    where
        F: FnOnce() -> ModelInstallOutcome + Send + 'static,
    {
        if self.install_in_flight
            && self.install_handle.as_ref().is_some_and(|h| !h.is_finished())
        {
            return false;
        }
        if let Some(prev) = self.install_handle.take()
            && prev.is_finished()
            && prev.join().is_err()
        {
            eprintln!("rastra: previous depth installer thread panicked");
        }
        while self.install_rx.try_recv().is_ok() {}
        let next_gen = self.install_gen.wrapping_add(1).max(1);
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let done_bg = Arc::clone(&done);
        let cancel_bg = Arc::clone(&self.install_cancel);
        let tx = self.install_tx.clone();
        let wake_bg = self.wake.clone();
        match thread::Builder::new()
            .name("rastra-depth-installer".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                if cancel_bg.load(Ordering::SeqCst) {
                    return;
                }
                let outcome =
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)) {
                        Ok(out) => out,
                        Err(_) => ModelInstallOutcome {
                            ui_state: DepthModelUiState::Error,
                            status_msg: "DEPTH AI ERR: INSTALLER PANICKED".to_string(),
                        },
                    };
                if !cancel_bg.load(Ordering::SeqCst) {
                    if let Err(e) = tx.send((next_gen, outcome)) {
                        eprintln!("rastra: depth install channel closed: {e}");
                    } else if let Some(w) = &wake_bg {
                        w.notify();
                    }
                }
            }) {
            Ok(h) => {
                self.install_gen = next_gen;
                self.install_done = done;
                self.install_handle = Some(h);
                self.install_in_flight = true;
                true
            }
            Err(e) => {
                eprintln!("rastra: failed to spawn depth installer thread: {e}");
                false
            }
        }
    }

    /// Non-blocking drain of completed `Depth-Anything-V2-Small` installation.
    pub(crate) fn poll_model_install(&mut self) -> Option<ModelInstallOutcome> {
        let cur_gen = self.install_gen;
        let mut latest = None;
        while let Ok((g, out)) = self.install_rx.try_recv() {
            if g == cur_gen {
                latest = Some(out);
            }
        }
        // Reap finished installer thread handle promptly even after `install_in_flight` cleared.
        if !self.install_in_flight
            && let Some(h) = self.install_handle.take()
        {
            if h.is_finished() {
                if h.join().is_err() {
                    eprintln!("rastra: depth installer thread panicked");
                }
            } else {
                self.install_handle = Some(h);
            }
        }
        if latest.is_some() {
            self.install_in_flight = false;
            if let Some(h) = self.install_handle.take() {
                if h.is_finished() {
                    if h.join().is_err() {
                        eprintln!("rastra: depth installer thread panicked");
                    }
                } else {
                    self.install_handle = Some(h);
                }
            }
            return latest;
        }
        // D04-P2-4: liveness recovery if installer thread exited without sending an outcome.
        // Join first to establish happens-before with the thread's final `tx.send(...)`, then
        // re-drain `install_rx` so a normal completion right after the initial `try_recv` is never
        // misreported as `INSTALLER EXITED`.
        if self.install_in_flight
            && self.install_handle.as_ref().is_none_or(|h| h.is_finished())
        {
            self.install_in_flight = false;
            if let Some(h) = self.install_handle.take()
                && h.join().is_err()
            {
                eprintln!("rastra: depth installer thread panicked on exit");
            }
            while let Ok((g, out)) = self.install_rx.try_recv() {
                if g == cur_gen {
                    latest = Some(out);
                }
            }
            if latest.is_some() {
                return latest;
            }
            return Some(ModelInstallOutcome {
                ui_state: DepthModelUiState::Error,
                status_msg: "DEPTH AI ERR: INSTALLER EXITED".to_string(),
            });
        }
        None
    }
}

fn wait_and_join_until(
    done: &Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
    deadline: Instant,
    label: &str,
) {
    let Some(h) = handle else {
        return;
    };
    let exited = {
        let mut finished = done.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut ok = *finished;
        while !ok {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let (next, _) = done
                .1
                .wait_timeout(finished, left)
                .unwrap_or_else(|e| e.into_inner());
            finished = next;
            ok = *finished;
        }
        ok
    };
    if exited || h.is_finished() {
        if h.join().is_err() {
            eprintln!("rastra: {label} panicked on shutdown");
        }
    } else {
        eprintln!("rastra: {label} still finishing on exit; detaching");
        drop(h);
    }
}

impl Drop for MasterResolver {
    fn drop(&mut self) {
        bump_gen(&self.master_gen);
        bump_gen(&self.shader_gen);
        bump_gen(&self.depth_gen);
        self.install_cancel.store(true, Ordering::SeqCst);
        {
            let mut st = self.master_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
            self.master_shared.1.notify_all();
        }
        {
            let mut st = self.shader_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
            self.shader_shared.1.notify_all();
        }
        {
            let mut st = self.depth_shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending_depth = None;
            self.depth_shared.1.notify_all();
        }
        let mh = self.master_handle.take();
        let sh = self.shader_handle.take();
        let dh = self.depth_handle.take();
        let ih = self.install_handle.take();
        // Share ONE bounded shutdown deadline across all 4 worker lanes (never 4 x 500 ms).
        let deadline = Instant::now() + RESOLVER_DROP_GRACE;
        wait_and_join_until(&self.master_done, mh, deadline, "master resolver");
        wait_and_join_until(&self.shader_done, sh, deadline, "shader compiler");
        wait_and_join_until(&self.depth_done, dh, deadline, "depth worker");
        wait_and_join_until(&self.install_done, ih, deadline, "depth installer");
    }
}

fn is_stale(gen_atom: &AtomicU64, expected: u64) -> bool {
    gen_atom.load(Ordering::SeqCst) != expected
}

fn resolve_master_job(
    job: &MasterJob,
    gen_atom: &AtomicU64,
    commit_gate: &Mutex<()>,
    host: &dyn WallpaperHost,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    shard_order: &mut std::collections::VecDeque<String>,
) -> Result<DecodedMaster, String> {
    let cancel = Some((gen_atom, job.generation));
    let gate = Some(commit_gate);
    let path_str = match &job.source {
        MasterSource::LocalFile(p) => p.to_string_lossy().into_owned(),
        MasterSource::VideoPoster { video_path } => {
            let cache_root = PathBuf::from(job.env.catalog_cache_dir());
            let poster = extract_video_poster_frame(video_path, &cache_root).ok_or_else(|| {
                format!("failed to extract video poster {}", video_path.display())
            })?;
            poster.to_string_lossy().into_owned()
        }
        MasterSource::CatalogV1(entry) => {
            resolve_verified_catalog_entry_gated(entry, host, &job.env, cancel, gate)?
        }
        MasterSource::CatalogV2 {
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
            let detail = res?;
            if is_stale(gen_atom, job.generation) {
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
            resolve_verified_catalog_entry_gated(&entry, host, &job.env, cancel, gate)?
        }
        MasterSource::Wallhaven { id, master_url } => {
            download_wallhaven_master_gated(id, master_url, host, &job.env, cancel, gate)?
        }
        MasterSource::ExtraSource { id, master_url } => {
            download_extra_source_master_gated(id, master_url, host, &job.env, cancel, gate)?
        }
    };

    if is_stale(gen_atom, job.generation) {
        return Err("cancelled".to_string());
    }
    let path = PathBuf::from(&path_str);
    let (rgba, width, height) = decode_studio_image(&path, host)
        .ok_or_else(|| format!("failed to decode 4K master {}", path.display()))?;
    Ok(DecodedMaster {
        local_path: path,
        rgba,
        width,
        height,
    })
}

fn master_worker_loop(
    gen_atom: Arc<AtomicU64>,
    commit_gate: Arc<Mutex<()>>,
    shared: Arc<(Mutex<MasterShared>, Condvar)>,
    tx: Sender<MasterOutcome>,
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
        if is_stale(&gen_atom, job.generation) {
            continue;
        }
        let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            resolve_master_job(
                &job,
                &gen_atom,
                &commit_gate,
                &host,
                &mut shard_cache,
                &mut shard_order,
            )
        })) {
            Ok(r) => r,
            Err(_) => Err("master resolver job panicked".to_string()),
        };
        if !is_stale(&gen_atom, job.generation) {
            if let Err(e) = tx.send(MasterOutcome {
                generation: job.generation,
                asset_id: job.asset_id,
                result: res,
            }) {
                eprintln!("rastra: master resolver channel closed: {e}");
            } else if let Some(w) = &wake {
                w.notify();
            }
        }
    }
}

fn shader_worker_loop(
    gen_atom: Arc<AtomicU64>,
    shared: Arc<(Mutex<ShaderShared>, Condvar)>,
    tx: Sender<ShaderCompileOutcome>,
    wake: Option<Arc<WakeSignal>>,
) {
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
        if is_stale(&gen_atom, job.generation) {
            continue;
        }
        let (stamp, content_hash, result) = if job.is_custom_path {
            let cur_stamp = file_meta_stamp(&job.key);
            match read_file_capped(&job.key, MAX_CUSTOM_WGSL_BYTES) {
                Ok(bytes) => {
                    if is_stale(&gen_atom, job.generation) {
                        continue;
                    }
                    let hash = fnv1a_64(&bytes);
                    match String::from_utf8(bytes) {
                        Ok(wgsl) => {
                            if is_stale(&gen_atom, job.generation) {
                                continue;
                            }
                            let compiled =
                                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    compile_custom_shader_for_os(
                                        &job.key,
                                        &wgsl,
                                        job.os_shader_tag,
                                        1.0,
                                    )
                                })) {
                                    Ok(Ok(payload)) => Ok(payload),
                                    Ok(Err(e)) => Err(compact_shader_err(&e.to_string())),
                                    Err(_) => Err("custom shader compile panicked".to_string()),
                                };
                            (cur_stamp, hash, compiled)
                        }
                        Err(e) => (
                            cur_stamp,
                            hash,
                            Err(compact_shader_err(&format!("invalid UTF-8: {e}"))),
                        ),
                    }
                }
                Err(e) => (cur_stamp, 0, Err(compact_shader_err(&e.to_string()))),
            }
        } else {
            let compiled = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                compile_library_shader_for_os(&job.key, job.os_shader_tag, 1.0)
            })) {
                Ok(Ok(payload)) => Ok(payload),
                Ok(Err(e)) => Err(compact_shader_err(&e.to_string())),
                Err(_) => Err("library shader compile panicked".to_string()),
            };
            (None, 0, compiled)
        };
        if !is_stale(&gen_atom, job.generation) {
            if let Err(e) = tx.send(ShaderCompileOutcome {
                generation: job.generation,
                asset_id: job.asset_id,
                key: job.key,
                is_custom_path: job.is_custom_path,
                stamp,
                content_hash,
                result,
            }) {
                eprintln!("rastra: shader compiler channel closed: {e}");
            } else if let Some(w) = &wake {
                w.notify();
            }
        }
    }
}

fn depth_worker_loop(
    gen_atom: Arc<AtomicU64>,
    shared: Arc<(Mutex<DepthShared>, Condvar)>,
    depth_tx: Sender<DepthOutcome>,
    wake: Option<Arc<WakeSignal>>,
) {
    loop {
        let depth_job = {
            let (lock, cv) = &*shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            while st.pending_depth.is_none() && !st.shutdown {
                let (next, _) = cv
                    .wait_timeout(st, Duration::from_millis(250))
                    .unwrap_or_else(|e| e.into_inner());
                st = next;
            }
            if st.shutdown {
                return;
            }
            st.pending_depth.take()
        };

        if let Some(job) = depth_job
            && !is_stale(&gen_atom, job.generation)
        {
            let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                load_or_generate_depth_r8(
                    &job.cache_dir,
                    &job.cache_key,
                    &job.rgba,
                    job.width,
                    job.height,
                )
                .map(|(r8, _path, _hit)| (r8, DEPTH_MAP_W, DEPTH_MAP_H))
            })) {
                Ok(r) => r,
                Err(_) => Err("depth worker job panicked".to_string()),
            };
            if !is_stale(&gen_atom, job.generation) {
                if let Err(e) = depth_tx.send(DepthOutcome {
                    generation: job.generation,
                    asset_id: job.asset_id,
                    result: res,
                }) {
                    eprintln!("rastra: depth worker channel closed: {e}");
                } else if let Some(w) = &wake {
                    w.notify();
                }
            }
        }
    }
}

/// Convert core [`DepthModelStatus`] into UI badge state [`DepthModelUiState`].
pub(crate) fn core_depth_status_to_ui(status: &DepthModelStatus) -> DepthModelUiState {
    match status {
        DepthModelStatus::NotInstalled => DepthModelUiState::NotInstalled,
        DepthModelStatus::Downloading { progress_pct } => {
            DepthModelUiState::Downloading(*progress_pct)
        }
        DepthModelStatus::Ready { .. } => DepthModelUiState::Ready,
        DepthModelStatus::Error { .. } => DepthModelUiState::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn master_resolver_decodes_local_image_and_generates_cached_r8_depth_off_thread() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_master_resolver_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Create a valid 128x72 synthetic PNG on disk.
        let img_path = dir.join("sample_4k_stub.png");
        let mut img = image::RgbaImage::new(128, 72);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let r = ((x * 2) & 0xff) as u8;
            let g = ((y * 3) & 0xff) as u8;
            *px = image::Rgba([r, g, 120, 255]);
        }
        img.save(&img_path).unwrap();

        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };

        let mut resolver = MasterResolver::spawn();
        assert!(resolver.schedule_master(
            42,
            MasterSource::LocalFile(img_path.clone()),
            env.clone()
        ));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut master = None;
        while Instant::now() < deadline {
            if let Some(out) = resolver.poll_master() {
                master = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let outcome = master.expect("master resolver produced decoded image");
        assert_eq!(outcome.asset_id, 42);
        let decoded = outcome.result.expect("decoded master ok");
        assert_eq!((decoded.width, decoded.height), (128, 72));
        assert_eq!(decoded.rgba.len(), 128 * 72 * 4);

        // Now test off-thread 512x288 R8 depth map generation.
        let cache_dir = PathBuf::from(env.catalog_cache_dir());
        assert!(resolver.schedule_depth(
            42,
            cache_dir.clone(),
            "asset-42".to_string(),
            decoded.rgba,
            decoded.width,
            decoded.height,
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut depth = None;
        while Instant::now() < deadline {
            if let Some(out) = resolver.poll_depth() {
                depth = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let depth_out = depth.expect("depth worker produced R8 depth map");
        assert_eq!(depth_out.asset_id, 42);
        let (r8, dw, dh) = depth_out.result.expect("depth generation ok");
        assert_eq!((dw, dh), (DEPTH_MAP_W, DEPTH_MAP_H));
        assert_eq!(r8.len(), (DEPTH_MAP_W * DEPTH_MAP_H) as usize);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn master_resolver_cancel_depth_and_failure_backoff() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_depth_backoff_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut resolver = MasterResolver::spawn();
        // Trigger a guaranteed depth error (0x0 dimensions) and verify backoff suppresses immediate retry.
        assert!(resolver.schedule_depth(
            99,
            dir.clone(),
            "bad-asset".to_string(),
            Vec::new(),
            0,
            0,
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got_err = false;
        while Instant::now() < deadline {
            if let Some(out) = resolver.poll_depth() {
                assert_eq!(out.asset_id, 99);
                assert!(out.result.is_err());
                got_err = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(got_err, "expected depth worker to report error");
        assert!(
            !resolver.schedule_depth(99, dir.clone(), "bad-asset".to_string(), Vec::new(), 0, 0),
            "depth failure backoff must prevent 60 FPS retry storm"
        );

        // Clearing backoff (e.g. after 4K master upgrade) + cancel_depth invalidates stale jobs.
        resolver.clear_depth_failure(99);
        let rgba = vec![128u8; 32 * 18 * 4];
        assert!(resolver.schedule_depth(99, dir.clone(), "ok-asset".to_string(), rgba.clone(), 32, 18));
        resolver.cancel_depth();
        assert!(
            resolver.active_depth_asset.is_none(),
            "cancel_depth must clear active_depth_asset"
        );
        // Immediate re-schedule with updated RGBA sample must succeed after cancel_depth.
        assert!(resolver.schedule_depth(99, dir.clone(), "ok-asset".to_string(), rgba, 32, 18));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_install_runs_on_dedicated_lane_without_blocking_depth_jobs() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_depth_no_hol_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut resolver = MasterResolver::spawn();
        // Launch a slow 600 ms model download on the dedicated installer lane.
        assert!(resolver.spawn_model_install_task(|| {
            thread::sleep(Duration::from_millis(600));
            ModelInstallOutcome {
                ui_state: DepthModelUiState::Ready,
                status_msg: "DEPTH AI MODEL READY".to_string(),
            }
        }));
        // Duplicate install while in-flight must be rejected.
        assert!(!resolver.spawn_model_install_task(|| ModelInstallOutcome {
            ui_state: DepthModelUiState::Error,
            status_msg: "DUPLICATE".to_string(),
        }));

        // Immediately schedule a fast depth job; it MUST complete long before the 600 ms install.
        let t0 = Instant::now();
        let rgba = vec![96u8; 32 * 18 * 4];
        assert!(resolver.schedule_depth(77, dir.clone(), "hol-test".to_string(), rgba, 32, 18));
        let depth_deadline = Instant::now() + Duration::from_secs(3);
        let mut depth_out = None;
        while Instant::now() < depth_deadline {
            if let Some(out) = resolver.poll_depth() {
                depth_out = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let depth_elapsed = t0.elapsed();
        assert!(depth_out.expect("depth completed").result.is_ok());
        assert!(
            depth_elapsed < Duration::from_millis(450),
            "depth job was HOL-blocked by model install (took {depth_elapsed:?})"
        );
        assert!(
            resolver.install_in_flight,
            "model install should still be running on its own lane"
        );

        // Wait for the dedicated model installer to complete.
        let install_deadline = Instant::now() + Duration::from_secs(3);
        let mut install_out = None;
        while Instant::now() < install_deadline {
            if let Some(out) = resolver.poll_model_install() {
                install_out = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            install_out.expect("install outcome").ui_state,
            DepthModelUiState::Ready
        );
        assert!(!resolver.install_in_flight);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_install_panic_recovers_cleanly_without_wedging() {
        let mut resolver = MasterResolver::spawn();
        assert!(resolver.spawn_model_install_task(|| -> ModelInstallOutcome {
            panic!("simulated installer panic");
        }));
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut outcome = None;
        while Instant::now() < deadline {
            if let Some(out) = resolver.poll_model_install() {
                outcome = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let out = outcome.expect("panic must surface an Error outcome");
        assert_eq!(out.ui_state, DepthModelUiState::Error);
        assert!(!resolver.install_in_flight);
    }

    #[test]
    fn master_resolver_drop_shares_single_grace_budget_and_reaps_cleanly() {
        let mut resolver = MasterResolver::spawn();
        // Launch a slow installer task exceeding RESOLVER_DROP_GRACE; Drop must share ONE
        // 500 ms deadline across all 4 lanes instead of waiting 4 x 500 ms = 2000 ms.
        assert!(resolver.spawn_model_install_task(|| {
            thread::sleep(Duration::from_millis(900));
            ModelInstallOutcome {
                ui_state: DepthModelUiState::Ready,
                status_msg: "DONE".to_string(),
            }
        }));
        let start = Instant::now();
        drop(resolver);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(850),
            "MasterResolver::drop exceeded shared grace deadline: {elapsed:?}"
        );
    }

    #[test]
    fn master_resolver_custom_shader_compile_and_cancellation() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_shader_cancel_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let wgsl_path = dir.join("invalid.wgsl");
        fs::write(&wgsl_path, "this is not valid wgsl").unwrap();

        let mut resolver = MasterResolver::spawn();
        let g1 = resolver
            .schedule_shader(10, wgsl_path.to_string_lossy().into_owned(), true, "windows")
            .expect("scheduled shader");
        assert!(g1 >= 1);
        resolver.cancel_shader();
        assert!(
            resolver.poll_shader().is_none(),
            "cancelled shader outcome must not be delivered"
        );

        let g2 = resolver
            .schedule_shader(11, "aurora".to_string(), false, "windows")
            .expect("scheduled builtin shader");
        assert!(g2 > g1);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut compiled = None;
        while Instant::now() < deadline {
            if let Some(out) = resolver.poll_shader() {
                compiled = Some(out);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let out = compiled.expect("builtin shader compiled off-thread");
        assert_eq!(out.generation, g2);
        assert_eq!(out.asset_id, 11);
        assert!(out.result.is_ok(), "aurora HLSL compile failed: {:?}", out.result.err());
        let _ = fs::remove_dir_all(&dir);
    }
}
