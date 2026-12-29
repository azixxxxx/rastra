//! Live & headless `clay.h` (`bp-ui`) Studio Control Center wired to `bp-core`, `bp-catalog`,
//! `bp-importers`, and `bp-host` ABI v3.1 (`ADR-0006`, `ADR-0008`, `ADR-0009`, `docs/DESIGN.md`).

mod apply_worker;
mod extra_sources_worker;
mod master_resolver;
mod studio_preview;
mod thumb_cache;
mod thumb_worker;
mod wake_signal;
mod wallhaven_worker;

pub use crate::catalog_runtime::HostHttpFetcher;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::connectors::space_feeds::is_rejected_space_image_id;
use bp_catalog::connectors::wallhaven::{
    Categories as WhCategories, Purity as WhPurity, Sorting as WhSorting, TopRange as WhTopRange,
};
use bp_catalog::index::index_v2::{CatalogTier, V2Details, V2Manifest};
use bp_catalog::{Entry, ExtraSourceConfig, ExtraSourceKind, IMAGE_MAX_BYTES};
use bp_core::autostart::{
    WINDOWS_RUN_VALUE_NAME, autostart_validate_exe_path, macos_autostart_disable_at,
    macos_autostart_enable_at, macos_autostart_status_at, macos_launch_agent_path,
    macos_validate_home_dir, win_parse_run_query_output, win_reg_add_args, win_reg_delete_args,
    win_reg_query_args, win_reg_query_run_key_args, win_resolve_reg_exe,
};
use bp_core::binary::{MAX_JSON_FILE_BYTES, ascii_lower, read_file_capped};
use bp_core::config::{
    PersistedFxConfig, RedactedSecret, ScaleMode, WallpaperConfig, load_config_checked,
    save_config_checked,
};
use bp_core::effects::{FxConfig, FxMode as CoreFxMode, FxPalette as CoreFxPalette};
use bp_core::ipc::IpcRequest;
use bp_core::project::{WallpaperType, scan_directory};
use bp_core::shader::builtin_shader_metas;
use bp_host::{BP_CAP_IPC_NATIVE, LiveHost, MonitorInfo, WallpaperHost, has_cap};
use bp_ui::clay::{ExtendedHitAction, HitAction, HitRegion};
use bp_ui::ffi::*;
use bp_ui::motion::OPTICAL_FADE_LQIP_SEC;
use bp_ui::state::{
    ALL_FX_PALETTES, ActiveDrag, AspectFilter, ContentPurity, ContentRating, FilterTab, FitMode,
    FxMode, FxPalette, GuiState, GuiView, ItemKind, ItemSource, KindFilter, LibraryItem,
    MonitorSpec, ResolutionFilter, SavedWallpaperItem, SourceFetchStatus, StatusTag, StudioFxId,
    WallhavenCategory, WallhavenSorting, WallhavenTopRange, WallhavenTopic, is_error_status,
};
use bp_ui::theme::{ALL_THEMES, ThemeId, theme_palette};
use bp_ui::views::{AUTOSTART_DISABLE_SENTINEL, AUTOSTART_ENABLE_SENTINEL};
use bp_ui::virtual_grid::{AssetId, VisibleWindow, asset_id_from_key};
use bp_ui::{DetentTracker, Presenter, UiContext};

use apply_worker::{
    ApplyJob, ApplyTargetSource, ApplyWorker, extra_source_master_cache_path,
    wallhaven_master_cache_path,
};
use extra_sources_worker::{
    ExtraSourceUpdate, ExtraSourcesWorker, extra_source_tags, source_slot as extra_source_backoff_slot,
};
use master_resolver::{MasterResolver, MasterSource, core_depth_status_to_ui};
use studio_preview::{
    ShaderThumbBaker, StudioPreviewEngine, bake_shader_thumb_file, build_studio_fx_v2,
    core_mode_to_live_fx_id, core_mode_to_studio_fx_id, default_theme_shader,
    legacy_ui_mode_to_studio_fx_id, live_fx_id_to_core_mode, shader_thumb_path,
    studio_fx_id_to_core_mode,
};
use thumb_cache::{GpuThumbLru, INACTIVE_GPU_THUMB_BUDGET_BYTES};
use thumb_worker::{
    MAX_THUMB_UPLOAD_BUDGET, MAX_THUMB_UPLOADS_PER_FRAME, ThumbJob, ThumbV2DetailRef, ThumbWorker,
};
use wake_signal::WakeSignal;
use wallhaven_worker::{VerifiedWallhavenCard, WallhavenSearchSpec, WallhavenWorker};

use crate::catalog_runtime::{
    builtin_shader_tags, load_catalog, resolve_alphacoders_api_key, resolve_v2_detail,
    resolve_wallhaven_api_key, v2_entry_color_u32,
};
use crate::cli::{GuiArgs, clamp_fps, clamp_render_scale, clamp_shader_speed};
use crate::commands::{AppEnv, import_single_file, ipc_send_raw, match_builtin_shader_id};

/// Map a CLI `--theme` string (full ID or short alias) to a `ThemeId`.
pub fn parse_theme_arg(raw: &str) -> ThemeId {
    match ascii_lower(raw.trim()).as_str() {
        "morning_mist" | "mist" | "02" => ThemeId::MorningMist,
        "limestone_braun" | "limestone" | "03" => ThemeId::LimestoneBraun,
        "blueprint_fog" | "blueprint" | "04" => ThemeId::BlueprintFog,
        "celadon_sage" | "celadon" | "05" => ThemeId::CeladonSage,
        _ => ThemeId::TwilightSlate,
    }
}

fn parse_view_arg(raw: &str) -> GuiView {
    match ascii_lower(raw.trim()).as_str() {
        "library" => GuiView::Library,
        "displays" => GuiView::Displays,
        _ => GuiView::Studio,
    }
}

fn normalize_ui_bayer(sz: i32) -> u8 {
    match sz {
        2 => 2,
        8 => 8,
        _ => 4,
    }
}

fn core_fx_to_ui_mode(m: CoreFxMode) -> FxMode {
    match m {
        CoreFxMode::None => FxMode::Clean,
        CoreFxMode::Ascii => FxMode::Ascii,
        CoreFxMode::Halftone => FxMode::Halftone,
        CoreFxMode::BayerDither => FxMode::Dither,
        CoreFxMode::RetroQuantize => FxMode::Quantize,
        _ => FxMode::Clean,
    }
}

/// Convert native pixel pointer coordinates to logical UI points.
pub(crate) fn scale_event_point(x: f32, y: f32, ui_scale: f32) -> (f32, f32) {
    let s = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let lx = if x.is_finite() { x / s } else { 0.0 };
    let ly = if y.is_finite() { y / s } else { 0.0 };
    (lx, ly)
}

/// Merge GUI FX controls onto the persisted base FX config without clobbering
/// CLI-configured fields (`bloom`, `glitch`, `color_mix`, `contrast`, `tint_*`,
/// or advanced modes/palettes) unless the user modified FX inside the GUI.
pub(crate) fn build_effective_fx_config(
    s: &GuiState,
    base: &PersistedFxConfig,
    fx_touched: bool,
) -> FxConfig {
    let mut cfg = FxConfig::from(base);
    if !fx_touched {
        return cfg;
    }
    let sel_fx = s.fx_state.selected_fx;
    let is_legacy_fx = matches!(
        sel_fx,
        StudioFxId::Clean
            | StudioFxId::Ascii
            | StudioFxId::Halftone
            | StudioFxId::BayerDither
            | StudioFxId::Quantize
    );
    if let Some(live_fx) = s.fx_state.live_fx {
        cfg.mode = live_fx_id_to_core_mode(live_fx);
    } else if !is_legacy_fx
        && let Some(core_mode) = studio_fx_id_to_core_mode(sel_fx)
    {
        cfg.mode = core_mode;
    } else {
        cfg.mode = match s.fx_mode {
            FxMode::Clean => CoreFxMode::None,
            FxMode::Ascii => CoreFxMode::Ascii,
            FxMode::Halftone => CoreFxMode::Halftone,
            FxMode::Dither => CoreFxMode::BayerDither,
            FxMode::Quantize => CoreFxMode::RetroQuantize,
        };
    }
    let mapped_pal = match cfg.palette {
        CoreFxPalette::OneBit => FxPalette::OneBit,
        CoreFxPalette::GameBoy => FxPalette::GameBoy,
        CoreFxPalette::Cga => FxPalette::Cga,
        CoreFxPalette::Pico8 => FxPalette::Pico8,
        _ => FxPalette::Orig,
    };
    if mapped_pal != s.fx_palette {
        cfg.palette = match s.fx_palette {
            FxPalette::Orig => CoreFxPalette::Original,
            FxPalette::OneBit => CoreFxPalette::OneBit,
            FxPalette::GameBoy => CoreFxPalette::GameBoy,
            FxPalette::Cga => CoreFxPalette::Cga,
            FxPalette::Pico8 => CoreFxPalette::Pico8,
        };
    }
    cfg.density = s.fx_density.clamp(16.0, 128.0);
    cfg.scale = s.fx_scale.clamp(0.25, 2.0);
    cfg.bayer_size = i32::from(s.fx_bayer);
    cfg.crt = if s.post_crt { s.fx_crt.clamp(0.0, 1.0) } else { 0.0 };
    cfg.chromatic = if s.post_chroma {
        s.fx_chroma.clamp(0.0, 1.0)
    } else {
        0.0
    };
    cfg.grain = if s.post_grain {
        (s.fx_grain / 40.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    cfg.split_enabled = s.split_enabled;
    cfg.split_pos = s.split_pos.clamp(0.0, 1.0);
    cfg
}

fn ui_fit_to_scale_mode(fit: FitMode) -> ScaleMode {
    match fit {
        FitMode::Fill => ScaleMode::Fill,
        FitMode::Fit => ScaleMode::Fit,
        FitMode::Stretch => ScaleMode::Stretch,
    }
}

fn scale_mode_to_ui_fit(sm: ScaleMode) -> FitMode {
    match sm {
        ScaleMode::Fill => FitMode::Fill,
        ScaleMode::Fit => FitMode::Fit,
        ScaleMode::Stretch => FitMode::Stretch,
    }
}

/// Maximum decompressed `V2Details` shards retained in memory per cache (`LRU 4`).
pub(crate) const SHARD_CACHE_CAP: usize = 4;

/// Enforce strict `LRU 4` cap on decompressed `CatalogV2` detail shard maps across UI & workers.
pub(crate) fn cap_shard_cache_lru(
    cache: &mut HashMap<String, Arc<V2Details>>,
    order: &mut VecDeque<String>,
    shard_id: u16,
) {
    let prefix = format!("{shard_id}:");
    let legacy_2 = format!("details-{shard_id:02}.lz4");
    let legacy_3 = format!("details-{shard_id:03}.lz4");
    let mut matched: Vec<String> = cache
        .keys()
        .filter(|k| k.starts_with(&prefix) || *k == &legacy_2 || *k == &legacy_3)
        .cloned()
        .collect();
    matched.sort();
    for candidate in matched {
        if let Some(pos) = order.iter().position(|k| k == &candidate) {
            order.remove(pos);
        }
        order.push_back(candidate);
    }
    if cache.len() > order.len() {
        let mut missing: Vec<String> = cache
            .keys()
            .filter(|k| !order.iter().any(|o| o == *k))
            .cloned()
            .collect();
        missing.sort();
        for k in missing {
            order.push_back(k);
        }
    }
    order.retain(|k| cache.contains_key(k));
    while cache.len() > SHARD_CACHE_CAP {
        if let Some(oldest) = order.pop_front() {
            cache.remove(&oldest);
        } else if let Some(any_key) = cache.keys().next().cloned() {
            cache.remove(&any_key);
        } else {
            break;
        }
    }
}

#[derive(Clone)]
struct V2SourceRef {
    entry_id: String,
    title: String,
    source: String,
    license: String,
    width: u32,
    height: u32,
    luma: f64,
    shard_id: u16,
    detail_index: u16,
}

struct CatalogV2Context {
    manifest: Arc<V2Manifest>,
    local_v2_dir: Option<PathBuf>,
    bucket_root: PathBuf,
    shard_cache: HashMap<String, Arc<V2Details>>,
    shard_order: VecDeque<String>,
}

pub(crate) struct LibrarySource {
    pub(crate) target: String,
    pub(crate) local_image: Option<String>,
    pub(crate) cached_object_path: Option<PathBuf>,
    thumb_url: Option<String>,
    catalog_v1: Option<Entry>,
    catalog_v2: Option<V2SourceRef>,
    wallhaven_item: Option<(String, String)>,
    pub(crate) extra_source_item: Option<(String, String)>,
    pub(crate) fallback_variant: usize,
}

/// Read-only snapshot of `<cache_root>/index.json` mapping `key -> verified object path`.
/// Avoids calling `DiskCache::open(...)`, which unconditionally rewrites `index.json`.
fn read_cached_object_paths(cache_root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let index_path = cache_root.join("index.json");
    if !index_path.is_file() {
        return map;
    }
    let Ok(bytes) = read_file_capped(&index_path, MAX_JSON_FILE_BYTES) else {
        return map;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return map;
    };
    let Some(entries) = val.get("entries").and_then(|v| v.as_array()) else {
        return map;
    };
    let objects_dir = cache_root.join("objects");
    for entry in entries {
        let Some(key) = entry.get("key").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(sha) = entry.get("sha256").and_then(|v| v.as_str()) else {
            continue;
        };
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            continue;
        }
        let path = objects_dir.join(sha);
        if path.is_file() {
            map.insert(key.to_string(), path);
        }
    }
    map
}

fn hover_asset_from_hits(
    hits: &[HitRegion],
    px: f32,
    py: f32,
    items: &[LibraryItem],
) -> Option<AssetId> {
    hits.iter()
        .rev()
        .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h)
        .and_then(|h| match h.action {
            HitAction::SelectAsset(id)
            | HitAction::ApplyAsset(id)
            | HitAction::OpenAssetStudio(id) => Some(id),
            HitAction::SelectItem(i)
            | HitAction::ApplyItem(i)
            | HitAction::OpenItemStudio(i) => items.get(i).map(|it| it.id),
            _ => None,
        })
}

fn unique_asset_id(key: &str, used: &mut HashSet<AssetId>) -> AssetId {
    let mut id = asset_id_from_key(key);
    while !used.insert(id) {
        id = id.wrapping_add(1).max(1);
    }
    id
}

/// Normalize catalog/feed titles without mid-word truncation (pixel-exact fitting runs in `bp-ui`).
fn normalize_library_title(raw: &str) -> String {
    const MAX_TITLE_CHARS: usize = 96;
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let up = collapsed.to_uppercase();
    if up.chars().count() <= MAX_TITLE_CHARS {
        return up;
    }
    let mut cut = 0usize;
    let mut last_ws = 0usize;
    for (idx, (b, ch)) in up.char_indices().enumerate() {
        if idx >= MAX_TITLE_CHARS {
            break;
        }
        if ch.is_whitespace() && b > 0 {
            last_ws = b;
        }
        cut = b + ch.len_utf8();
    }
    let end = if last_ws > 0 { last_ws } else { cut };
    up[..end].trim_end().to_string()
}

fn rebuild_item_index_map(items: &[LibraryItem]) -> HashMap<AssetId, usize> {
    items.iter().enumerate().map(|(i, it)| (it.id, i)).collect()
}

/// Build one visible card's thumbnail job on the GUI thread without ever touching the network.
///
/// Only in-memory `shard_cache`, local `ManifestBucket`, and `local_v2_dir` are consulted on the
/// UI thread (`host = None`). If a `details-XX.lz4` shard is still missing locally, the job
/// carries `ThumbV2DetailRef` so `ThumbWorker` performs the lazy network fetch off-thread.
fn prepare_visible_thumb_job(
    aid: AssetId,
    generation: u64,
    item_source: ItemSource,
    src: &mut LibrarySource,
    v2_ctx: &mut Option<CatalogV2Context>,
    allow_network: bool,
) -> ThumbJob {
    let mut v2_detail = None;
    if src.thumb_url.is_none()
        && let Some(v2_ref) = &src.catalog_v2
        && let Some(ctx) = v2_ctx.as_mut()
    {
        let res = resolve_v2_detail(
            &ctx.bucket_root,
            ctx.local_v2_dir.as_deref(),
            &ctx.manifest,
            v2_ref.shard_id,
            v2_ref.detail_index,
            &mut ctx.shard_cache,
            None,
        );
        cap_shard_cache_lru(&mut ctx.shard_cache, &mut ctx.shard_order, v2_ref.shard_id);
        match res {
            Ok(detail) => {
                if !detail.thumb_url.is_empty() {
                    src.thumb_url = Some(detail.thumb_url);
                }
                if src.target.is_empty() {
                    src.target = detail.master_url;
                }
            }
            Err(_) if allow_network => {
                v2_detail = Some(ThumbV2DetailRef {
                    bucket_root: ctx.bucket_root.clone(),
                    local_v2_dir: ctx.local_v2_dir.clone(),
                    manifest: Arc::clone(&ctx.manifest),
                    shard_id: v2_ref.shard_id,
                    detail_index: v2_ref.detail_index,
                });
            }
            Err(_) => {}
        }
    }
    ThumbJob {
        asset_id: aid,
        generation,
        source: item_source,
        local_image: src.local_image.clone(),
        cached_object_path: src.cached_object_path.clone(),
        thumb_url: src.thumb_url.clone(),
        v2_detail,
        fallback_variant: src.fallback_variant,
        allow_network,
    }
}

/// Maximum strictly on-screen thumbnails pinned simultaneously under the `20 MiB` (Mac) /
/// `16 MiB` (Win) GPU thumbnail budget (`20 * 921,600 B = 17.58 MiB <= 20 MiB`;
/// `16 * 921,600 B = 14.06 MiB <= 16 MiB`), leaving headroom for unpinned overscan cards.
#[cfg(target_os = "windows")]
const MAX_PINNED_ONSCREEN_THUMBS: usize = 16;
#[cfg(not(target_os = "windows"))]
const MAX_PINNED_ONSCREEN_THUMBS: usize = 20;

/// Compute the strictly on-screen pinned set (`<= MAX_PINNED_ONSCREEN_THUMBS`), prioritizing
/// cards closest to viewport center.
fn pinned_onscreen_ids(window: &VisibleWindow) -> HashSet<AssetId> {
    let mut onscreen: Vec<(f32, AssetId)> = window
        .cards
        .iter()
        .filter(|c| c.on_screen)
        .map(|c| (c.dist_from_center, c.asset_id))
        .collect();
    onscreen.sort_by(|a, b| a.0.total_cmp(&b.0));
    onscreen
        .into_iter()
        .take(MAX_PINNED_ONSCREEN_THUMBS)
        .map(|(_, id)| id)
        .collect()
}

/// Defense-in-depth display target resolution (`APPLY ERR: BP_ERR_NOT_FOUND` fix):
/// preserves `"all"`, validates non-`"all"` persisted IDs against live detected monitors,
/// and never lets demo placeholder IDs (`"d1"`/`"d2"`) leak into production apply calls.
pub(crate) fn resolve_gui_target_display(
    cfg_display_id: &str,
    detected: &[MonitorInfo],
) -> String {
    let trimmed = cfg_display_id.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return "all".to_string();
    }
    if detected.is_empty() {
        return "all".to_string();
    }
    if detected
        .iter()
        .any(|m| !m.display_id.is_empty() && m.display_id == trimmed)
    {
        return trimmed.to_string();
    }
    "all".to_string()
}

/// Sanitize `state.target_display` right before sending an IPC `apply` request so demo
/// `"d1"`/`"d2"` placeholders or unplugged monitor IDs always fall back safely to `"all"`.
pub(crate) fn sanitize_production_display_id(
    target_display: &str,
    monitors: &[MonitorSpec],
    has_real_monitors: bool,
) -> String {
    let trimmed = target_display.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") || !has_real_monitors {
        return "all".to_string();
    }
    if monitors.iter().any(|m| m.id == trimmed) {
        trimmed.to_string()
    } else {
        "all".to_string()
    }
}

fn set_saved_item_thumb(saved_items: &mut [SavedWallpaperItem], aid: AssetId, slot: u32) {
    for sv in saved_items {
        if sv.id == aid {
            sv.thumb_image_id = slot;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SyncVisibleOutcome {
    resident: usize,
    uploaded: usize,
    has_pending: bool,
}

struct ThumbPipeline {
    lru: GpuThumbLru,
    worker: ThumbWorker,
}

impl ThumbPipeline {
    fn new(cache_root: PathBuf) -> Self {
        Self::new_with_wake(cache_root, None)
    }

    fn new_with_wake(cache_root: PathBuf, wake: Option<Arc<WakeSignal>>) -> Self {
        Self {
            lru: GpuThumbLru::with_default_budget(),
            worker: ThumbWorker::spawn_with_wake(cache_root, wake),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_visible(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        window: &VisibleWindow,
        sources_by_id: &mut HashMap<AssetId, LibrarySource>,
        v2_ctx: &mut Option<CatalogV2Context>,
        item_idx_by_id: &HashMap<AssetId, usize>,
        allow_network: bool,
        instant_fade: bool,
    ) -> usize {
        self.sync_visible_budgeted(
            pres,
            state,
            window,
            sources_by_id,
            v2_ctx,
            item_idx_by_id,
            allow_network,
            instant_fade,
            None,
        )
        .resident
    }

    /// Synchronize visible thumbnail slots with an optional per-frame upload budget
    /// `(max_uploads, max_duration)` (`O2.4`: `<= 2` uploads OR `<= 1 ms` per frame in live mode,
    /// leaving remaining decoded frames in the bounded queue for subsequent frames).
    #[allow(clippy::too_many_arguments)]
    fn sync_visible_budgeted(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        window: &VisibleWindow,
        sources_by_id: &mut HashMap<AssetId, LibrarySource>,
        v2_ctx: &mut Option<CatalogV2Context>,
        item_idx_by_id: &HashMap<AssetId, usize>,
        allow_network: bool,
        instant_fade: bool,
        upload_budget: Option<(usize, Duration)>,
    ) -> SyncVisibleOutcome {
        if window.is_empty() {
            return SyncVisibleOutcome::default();
        }
        let prio_ids = window.thumbnail_priority_ids();
        let allowed_set: HashSet<AssetId> = prio_ids.iter().copied().collect();
        let pinned = pinned_onscreen_ids(window);
        self.lru.touch_visible(&prio_ids);

        // 1. Non-blocking drain of bounded ready RGBA queue; drop stale frames and enforce per-frame cap.
        let mut uploaded = 0usize;
        let upload_t0 = Instant::now();
        loop {
            if let Some((max_uploads, max_dur)) = upload_budget
                && (uploaded >= max_uploads || upload_t0.elapsed() >= max_dur)
            {
                break;
            }
            let Some(ready) = self.worker.pop_ready(window.generation) else {
                break;
            };
            if !allowed_set.contains(&ready.asset_id) {
                continue;
            }
            let incoming_bytes = (ready.width as u64)
                .saturating_mul(ready.height as u64)
                .saturating_mul(4);
            let Ok(plan) = self.lru.prepare_insert(ready.asset_id, incoming_bytes, &pinned) else {
                continue;
            };
            // Free evicted offscreen LRU slots BEFORE uploading so GPU bytes never spike past budget.
            for (evicted_id, evicted_slot) in &plan.evicted {
                pres.free_image(*evicted_slot);
                self.worker.forget_asset(window.generation, *evicted_id);
                if let Some(&idx) = item_idx_by_id.get(evicted_id)
                    && let Some(it) = state.items.get_mut(idx)
                {
                    it.thumb_image_id = 0;
                    it.sharp_alpha = 0.0;
                }
                set_saved_item_thumb(&mut state.saved_items, *evicted_id, 0);
            }
            match pres.upload_image(plan.slot, &ready.rgba, ready.width, ready.height) {
                Ok(()) => {
                    uploaded += 1;
                    self.lru.commit_insert(
                        ready.asset_id,
                        plan.slot,
                        ready.width,
                        ready.height,
                        ready.generation,
                    );
                    if let Some(&idx) = item_idx_by_id.get(&ready.asset_id)
                        && let Some(it) = state.items.get_mut(idx)
                    {
                        it.thumb_image_id = plan.slot;
                        it.sharp_alpha = if instant_fade || state.motion.reduced_motion {
                            1.0
                        } else {
                            0.0
                        };
                    }
                    set_saved_item_thumb(&mut state.saved_items, ready.asset_id, plan.slot);
                }
                Err(rc) => {
                    eprintln!(
                        "rastra: thumbnail upload_image failed (slot {}, code {rc})",
                        plan.slot
                    );
                    self.lru.abort_plan(&plan);
                }
            }
        }
        let has_pending = self.worker.has_pending_ready(window.generation);

        // 2. Ensure resident slot IDs match items and queue missing visible thumbnails by priority.
        let mut jobs = Vec::new();
        let mut resident = 0usize;
        for aid in prio_ids {
            if let Some(slot) = self.lru.peek_slot(aid) {
                resident += 1;
                if let Some(&idx) = item_idx_by_id.get(&aid)
                    && let Some(it) = state.items.get_mut(idx)
                {
                    it.thumb_image_id = slot;
                    if instant_fade {
                        it.sharp_alpha = 1.0;
                    }
                }
                set_saved_item_thumb(&mut state.saved_items, aid, slot);
                continue;
            }
            if let Some(src) = sources_by_id.get_mut(&aid) {
                let item_source = item_idx_by_id
                    .get(&aid)
                    .and_then(|&idx| state.items.get(idx))
                    .map(|it| it.source)
                    .unwrap_or(ItemSource::Local);
                jobs.push(prepare_visible_thumb_job(
                    aid,
                    window.generation,
                    item_source,
                    src,
                    v2_ctx,
                    allow_network,
                ));
            }
        }
        if !jobs.is_empty() {
            self.worker.schedule(window.generation, jobs);
        }
        SyncVisibleOutcome {
            resident,
            uploaded,
            has_pending,
        }
    }

    /// Trim resident GPU thumbnails down to `target_bytes` (e.g. `4 MiB` when leaving Library
    /// or minimizing), preserving `keep` if present.
    fn trim_to_bytes(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        item_idx_by_id: &HashMap<AssetId, usize>,
        target_bytes: u64,
        keep: Option<AssetId>,
        generation: u64,
    ) -> usize {
        let evicted = self.lru.trim_to_bytes(target_bytes, keep);
        let count = evicted.len();
        for (aid, slot) in evicted {
            pres.free_image(slot);
            self.worker.forget_asset(generation, aid);
            if let Some(&idx) = item_idx_by_id.get(&aid)
                && let Some(it) = state.items.get_mut(idx)
            {
                it.thumb_image_id = 0;
                it.sharp_alpha = 0.0;
            }
            set_saved_item_thumb(&mut state.saved_items, aid, 0);
        }
        count
    }

    /// Schedule and upload lazy background thumbnails for visible rows in Studio's `SAVED` drawer.
    #[allow(clippy::too_many_arguments)]
    fn sync_saved_drawer_budgeted(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        sources_by_id: &mut HashMap<AssetId, LibrarySource>,
        v2_ctx: &mut Option<CatalogV2Context>,
        item_idx_by_id: &HashMap<AssetId, usize>,
        generation: u64,
        upload_budget: Option<(usize, Duration)>,
    ) -> SyncVisibleOutcome {
        let visible_ids: Vec<AssetId> = state
            .visible_saved_items()
            .into_iter()
            .map(|sv| sv.id)
            .collect();
        if !state.studio_drawer_open || visible_ids.is_empty() {
            return SyncVisibleOutcome::default();
        }
        let drawer_gen = generation.max(1);
        let (_, _, _, dh) = bp_ui::views::studio_drawer_rect(state);
        let list_h = (dh - bp_ui::views::STUDIO_DRAWER_HEADER_H).max(1.0);
        let max_scroll = bp_ui::views::studio_drawer_max_scroll_y(state);
        let scroll = if state.studio_drawer_scroll_y.is_finite() {
            state.studio_drawer_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let row_h = bp_ui::views::STUDIO_DRAWER_ROW_H;
        let first_vis = (scroll / row_h).floor().max(0.0) as usize;
        let vis_rows = (list_h / row_h).ceil().max(1.0) as usize + 1;
        let start = first_vis.saturating_sub(2);
        let end = (first_vis + vis_rows + 2).min(visible_ids.len());
        if start >= end {
            return SyncVisibleOutcome::default();
        }

        let mut prio_ids: Vec<AssetId> = Vec::with_capacity(end - start);
        let mut pinned: HashSet<AssetId> = HashSet::new();
        for (offset, &sv_id) in visible_ids[start..end].iter().enumerate() {
            let row_idx = start + offset;
            prio_ids.push(sv_id);
            if row_idx >= first_vis
                && row_idx < first_vis + vis_rows
                && pinned.len() < MAX_PINNED_ONSCREEN_THUMBS
            {
                pinned.insert(sv_id);
            }
        }
        let allowed_set: HashSet<AssetId> = prio_ids.iter().copied().collect();
        self.lru.touch_visible(&prio_ids);

        let mut uploaded = 0usize;
        let upload_t0 = Instant::now();
        loop {
            if let Some((max_uploads, max_dur)) = upload_budget
                && (uploaded >= max_uploads || upload_t0.elapsed() >= max_dur)
            {
                break;
            }
            let Some(ready) = self.worker.pop_ready(drawer_gen) else {
                break;
            };
            if !allowed_set.contains(&ready.asset_id) {
                continue;
            }
            let incoming_bytes = (ready.width as u64)
                .saturating_mul(ready.height as u64)
                .saturating_mul(4);
            let Ok(plan) = self.lru.prepare_insert(ready.asset_id, incoming_bytes, &pinned) else {
                continue;
            };
            for (evicted_id, evicted_slot) in &plan.evicted {
                pres.free_image(*evicted_slot);
                self.worker.forget_asset(drawer_gen, *evicted_id);
                if let Some(&idx) = item_idx_by_id.get(evicted_id)
                    && let Some(it) = state.items.get_mut(idx)
                {
                    it.thumb_image_id = 0;
                    it.sharp_alpha = 0.0;
                }
                set_saved_item_thumb(&mut state.saved_items, *evicted_id, 0);
            }
            match pres.upload_image(plan.slot, &ready.rgba, ready.width, ready.height) {
                Ok(()) => {
                    uploaded += 1;
                    self.lru.commit_insert(
                        ready.asset_id,
                        plan.slot,
                        ready.width,
                        ready.height,
                        ready.generation,
                    );
                    if let Some(&idx) = item_idx_by_id.get(&ready.asset_id)
                        && let Some(it) = state.items.get_mut(idx)
                    {
                        it.thumb_image_id = plan.slot;
                        it.sharp_alpha = 1.0;
                    }
                    set_saved_item_thumb(&mut state.saved_items, ready.asset_id, plan.slot);
                }
                Err(rc) => {
                    eprintln!(
                        "rastra: saved drawer upload_image failed (slot {}, code {rc})",
                        plan.slot
                    );
                    self.lru.abort_plan(&plan);
                }
            }
        }
        let has_pending = self.worker.has_pending_ready(drawer_gen);

        let mut jobs = Vec::new();
        let mut resident = 0usize;
        for aid in prio_ids {
            if let Some(slot) = self.lru.peek_slot(aid) {
                resident += 1;
                if let Some(&idx) = item_idx_by_id.get(&aid)
                    && let Some(it) = state.items.get_mut(idx)
                {
                    it.thumb_image_id = slot;
                }
                set_saved_item_thumb(&mut state.saved_items, aid, slot);
                continue;
            }
            if let Some(src) = sources_by_id.get_mut(&aid) {
                let has_local = src
                    .local_image
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_file())
                    || src
                        .cached_object_path
                        .as_ref()
                        .is_some_and(|p| p.is_file());
                if has_local {
                    jobs.push(prepare_visible_thumb_job(
                        aid,
                        drawer_gen,
                        ItemSource::Local,
                        src,
                        v2_ctx,
                        false,
                    ));
                }
            }
        }
        if !jobs.is_empty() {
            self.worker.schedule(drawer_gen, jobs);
        }
        SyncVisibleOutcome {
            resident,
            uploaded,
            has_pending,
        }
    }

    /// Drop any `ItemSource::Space` items flagged by `ThumbWorker`'s post-decode scientific-plot
    /// and extreme-aspect screen cleanly from the Library grid.
    fn drain_rejected_space_items(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        sources_by_id: &mut HashMap<AssetId, LibrarySource>,
        item_idx_by_id: &mut HashMap<AssetId, usize>,
        generation: u64,
    ) -> usize {
        let rejected = self.worker.drain_rejected_assets();
        if rejected.is_empty() {
            return 0;
        }
        let rej_set: HashSet<AssetId> = rejected.into_iter().collect();
        for &aid in &rej_set {
            if let Some(slot) = self.lru.remove(aid) {
                pres.free_image(slot);
            }
            self.worker.forget_asset(generation, aid);
            sources_by_id.remove(&aid);
        }
        let before = state.items.len();
        state.items.retain(|it| !rej_set.contains(&it.id));
        let removed = before.saturating_sub(state.items.len());
        if removed > 0 {
            *item_idx_by_id = rebuild_item_index_map(&state.items);
            state.reconcile_selection();
            state.mark_library_dirty();
            state.sync_layout();
        }
        removed
    }

    fn invalidate_asset(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        aid: AssetId,
        item_idx_by_id: &HashMap<AssetId, usize>,
        generation: u64,
    ) {
        if let Some(slot) = self.lru.remove(aid) {
            pres.free_image(slot);
        }
        self.worker.forget_asset(generation, aid);
        if let Some(&idx) = item_idx_by_id.get(&aid)
            && let Some(it) = state.items.get_mut(idx)
        {
            it.thumb_image_id = 0;
            it.sharp_alpha = 0.0;
        }
        set_saved_item_thumb(&mut state.saved_items, aid, 0);
    }

    fn gpu_used_bytes(&self) -> u64 {
        self.lru.used_bytes()
    }

    fn gpu_budget_bytes(&self) -> u64 {
        self.lru.budget_bytes()
    }
}

fn build_gui_state_and_sources(
    ga: &GuiArgs,
    cfg: &WallpaperConfig,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> (
    GuiState,
    HashMap<AssetId, LibrarySource>,
    Option<CatalogV2Context>,
    &'static str,
    bool,
) {
    let view = parse_view_arg(&ga.view);
    let theme_id = ga
        .theme
        .as_deref()
        .map(parse_theme_arg)
        .unwrap_or_else(|| ThemeId::from_id(&cfg.theme_id));
    let reduced = host.prefers_reduced_motion();
    let mut state = GuiState::new(view, theme_id, reduced);
    state.viewport_w = ga.width as f32;
    state.viewport_h = ga.height as f32;
    state.ui_scale = ga.scale;
    state.set_auto_adapt(cfg.theme_auto_adapt);
    state.filters_open = ga.filters_open;

    // Sync FX & playback parameters from persisted WallpaperConfig.
    let core_fx = FxConfig::from(&cfg.fx);
    state.fx_mode = core_fx_to_ui_mode(core_fx.mode);
    state.fx_state.selected_fx = core_mode_to_studio_fx_id(core_fx.mode);
    state.fx_state.live_fx = core_mode_to_live_fx_id(core_fx.mode);
    state.fx_state.matrix_rain = core_fx.mode == CoreFxMode::MatrixRain;
    state.fx_state.motion = if cfg.fx.motion.is_finite() {
        cfg.fx.motion.clamp(0.0, 1.0)
    } else {
        core_fx.mode.default_motion()
    };
    state.fx_state.param_a = if cfg.fx.param_a.is_finite() {
        cfg.fx.param_a.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.param_b = if cfg.fx.param_b.is_finite() {
        cfg.fx.param_b.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.param_c = if cfg.fx.param_c.is_finite() {
        cfg.fx.param_c.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.active_category = if state.fx_state.live_fx.is_some() {
        bp_ui::FxCategory::Live
    } else {
        bp_ui::state::studio_fx_desc(state.fx_state.selected_fx).category
    };
    state.fx_palette = match core_fx.palette {
        CoreFxPalette::OneBit => FxPalette::OneBit,
        CoreFxPalette::GameBoy => FxPalette::GameBoy,
        CoreFxPalette::Cga => FxPalette::Cga,
        CoreFxPalette::Pico8 => FxPalette::Pico8,
        _ => FxPalette::Orig,
    };
    state.fx_bayer = normalize_ui_bayer(core_fx.bayer_size);
    state.fx_scale = core_fx.scale.clamp(0.25, 2.0);
    state.fx_density = core_fx.density.clamp(16.0, 128.0);
    state.fx_speed = clamp_shader_speed(cfg.shader_speed);
    state.post_crt = core_fx.crt > 0.001;
    if state.post_crt {
        state.fx_crt = core_fx.crt;
    }
    state.post_chroma = core_fx.chromatic > 0.001;
    if state.post_chroma {
        state.fx_chroma = core_fx.chromatic;
    }
    state.post_grain = core_fx.grain > 0.001;
    state.fx_grain = if state.post_grain {
        (core_fx.grain * 40.0).clamp(0.0, 40.0)
    } else {
        0.0
    };
    state.split_enabled = core_fx.split_enabled;
    state.set_split_pos(core_fx.split_pos, true);
    state.fit_mode = scale_mode_to_ui_fit(cfg.scale_mode);
    state.render_scale = clamp_render_scale(cfg.render_scale);
    state.fps_limit = clamp_fps(cfg.fps_limit) as u32;
    state.pause_fullscreen = cfg.pause_on_fullscreen;
    state.pause_battery = cfg.pause_on_battery;
    state.konachan_enabled = cfg.konachan_enabled || env_konachan_opt_in();
    if let Some(key) = resolve_wallhaven_api_key(cfg, env) {
        state.wh_api_key_input = key;
    }
    if let Some(key) = resolve_alphacoders_api_key(cfg, env) {
        state.ac_api_key_input = key;
    }

    // Populate real detected monitors from ABI v3 host; never retain demo "d1"/"d2" when empty.
    let detected = host.list_monitors();
    let has_real_monitors = !detected.is_empty();
    state.monitors = monitors_to_specs(&detected);
    state.target_display = resolve_gui_target_display(&cfg.display_id, &detected);
    let (auto_sup, auto_en) = query_os_autostart(env);
    state.autostart_supported = auto_sup;
    state.autostart_enabled = auto_en;

    // Populate real Library items: 28 built-in WGSL shaders + imported shaders + local dirs +
    // external `catalog/v2/` (5,399 curated items via `load_v2_or_v1`, or 60-item built-in v1 fallback).
    let mut items = Vec::new();
    let mut sources: HashMap<AssetId, LibrarySource> = HashMap::new();
    let mut used_ids: HashSet<AssetId> = HashSet::new();
    let ratios = [0.76f32, 1.04, 0.68, 1.12, 0.88, 0.96, 0.82, 1.08];

    let cache_root_dir = PathBuf::from(env.catalog_cache_dir());
    for (idx, meta) in builtin_shader_metas().iter().enumerate() {
        let target = format!("shader:{}", meta.id);
        let id = unique_asset_id(&target, &mut used_ids);
        let baked_thumb = shader_thumb_path(&cache_root_dir, meta.id);
        let local_image = if baked_thumb.is_file() {
            Some(baked_thumb.to_string_lossy().into_owned())
        } else {
            None
        };
        items.push(LibraryItem {
            id,
            title: meta.name.to_ascii_uppercase(),
            kind: ItemKind::Shader,
            source: ItemSource::BuiltinShader,
            rating: ContentRating::Sfw,
            width: 0,
            height: 0,
            tags: builtin_shader_tags(meta.id),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratios[idx % ratios.len()],
        });
        sources.insert(
            id,
            LibrarySource {
                target,
                local_image,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: idx,
            },
        );
    }

    // Include user-imported WGSL shaders saved under `env.imported_shaders_dir()`.
    let imported_dir = env.imported_shaders_dir();
    if let Ok(entries) = fs::read_dir(&imported_dir) {
        let mut wgsl_paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("wgsl"))
            })
            .collect();
        wgsl_paths.sort();
        for wp in wgsl_paths {
            let title = wp
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("IMPORTED")
                .to_ascii_uppercase();
            let target = wp.to_string_lossy().into_owned();
            let id = unique_asset_id(&target, &mut used_ids);
            let variant = items.len();
            let r = ratios[variant % ratios.len()];
            items.push(LibraryItem {
                id,
                title,
                kind: ItemKind::Shader,
                source: ItemSource::Local,
                rating: ContentRating::Sfw,
                width: 0,
                height: 0,
                tags: Vec::new(),
                category: None,
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: r,
            });
            sources.insert(
                id,
                LibrarySource {
                    target,
                    local_image: None,
                    cached_object_path: None,
                    thumb_url: None,
                    catalog_v1: None,
                    catalog_v2: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    fallback_variant: variant,
                },
            );
        }
    }

    // Include persisted user-imported local videos (`ADR-0010 D6`) and deduplicate against custom_dirs.
    let mut seen_local_paths: HashSet<String> = HashSet::new();
    for video in &cfg.local_videos {
        if !Path::new(&video.path).is_file() {
            continue;
        }
        seen_local_paths.insert(ascii_lower(&video.path));
        let id = unique_asset_id(&video.path, &mut used_ids);
        let variant = items.len();
        let ratio = match (video.width, video.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (h as f32 / w as f32).clamp(0.58, 1.28),
            _ => 0.5625,
        };
        let cached_poster = cache_root_dir
            .join("video_thumbs_v2")
            .join(format!("{:016x}.png", asset_id_from_key(&video.path)));
        let local_image = video
            .poster_path
            .as_deref()
            .filter(|p| Path::new(p).is_file())
            .map(str::to_string)
            .or_else(|| {
                cached_poster
                    .is_file()
                    .then(|| cached_poster.to_string_lossy().into_owned())
            });
        items.push(LibraryItem {
            id,
            title: video.title.to_ascii_uppercase(),
            kind: ItemKind::Video,
            source: ItemSource::Local,
            rating: ContentRating::Sfw,
            width: video.width.unwrap_or(0),
            height: video.height.unwrap_or(0),
            tags: vec!["video".to_string(), "local".to_string()],
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratio,
        });
        sources.insert(
            id,
            LibrarySource {
                target: video.path.clone(),
                local_image,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: variant,
            },
        );
    }

    for dir in &cfg.custom_dirs {
        for local in scan_directory(dir) {
            if seen_local_paths.contains(&ascii_lower(&local.entry_path)) {
                continue;
            }
            let kind = match local.wallpaper_type {
                WallpaperType::Shader => ItemKind::Shader,
                WallpaperType::Video => ItemKind::Video,
                WallpaperType::Scene => ItemKind::Scene,
                _ => ItemKind::Image,
            };
            let img_opt = if kind == ItemKind::Image {
                Some(local.entry_path.clone())
            } else if !local.preview_path.is_empty() {
                Some(local.preview_path.clone())
            } else {
                None
            };
            let id = unique_asset_id(&local.entry_path, &mut used_ids);
            let variant = items.len();
            let r = ratios[variant % ratios.len()];
            items.push(LibraryItem {
                id,
                title: local.title.to_ascii_uppercase(),
                kind,
                source: ItemSource::Local,
                rating: ContentRating::Sfw,
                width: 0,
                height: 0,
                tags: Vec::new(),
                category: None,
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: r,
            });
            sources.insert(
                id,
                LibrarySource {
                    target: local.entry_path,
                    local_image: img_opt,
                    cached_object_path: None,
                    thumb_url: None,
                    catalog_v1: None,
                    catalog_v2: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    fallback_variant: variant,
                },
            );
        }
    }

    let cached_objects = read_cached_object_paths(Path::new(&env.catalog_cache_dir()));
    let loaded = load_catalog(env);
    let tier_name = loaded.tier_name();
    let v2_ctx = match loaded.tier {
        CatalogTier::V2(v2) => {
            items.reserve(v2.index.len());
            sources.reserve(v2.index.len());
            for entry in v2.index.iter() {
                let title = normalize_library_title(&entry.title);
                let variant = items.len();
                let ratio = if entry.width > 0 && entry.height > 0 {
                    (entry.height as f32 / entry.width as f32).clamp(0.58, 1.28)
                } else {
                    ratios[variant % ratios.len()]
                };
                let id = unique_asset_id(&format!("catalog-v2:{}", entry.id), &mut used_ids);
                let tags: Vec<String> = v2
                    .index
                    .tag_names(entry)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                let color_rgb = v2_entry_color_u32(entry.color);
                items.push(LibraryItem {
                    id,
                    title,
                    kind: ItemKind::Image,
                    source: ItemSource::Curated,
                    rating: ContentRating::Sfw,
                    width: entry.width,
                    height: entry.height,
                    tags,
                    category: None,
                    luma: Some(entry.luma() as f32),
                    colors: vec![color_rgb],
                    thumb_image_id: 0,
                    lqip_image_id: 0,
                    sharp_alpha: 1.0,
                    height_ratio: ratio,
                });
                sources.insert(
                    id,
                    LibrarySource {
                        target: String::new(),
                        local_image: None,
                        cached_object_path: cached_objects.get(&entry.id).cloned(),
                        thumb_url: None,
                        catalog_v1: None,
                        catalog_v2: Some(V2SourceRef {
                            entry_id: entry.id.clone(),
                            title: entry.title.clone(),
                            source: v2
                                .index
                                .source_of(entry)
                                .unwrap_or("Curated Open Archive")
                                .to_string(),
                            license: v2
                                .index
                                .license_of(entry)
                                .unwrap_or("CC0-1.0")
                                .to_string(),
                            width: entry.width,
                            height: entry.height,
                            luma: entry.luma(),
                            shard_id: entry.shard_id,
                            detail_index: entry.detail_index,
                        }),
                        wallhaven_item: None,
                        extra_source_item: None,
                        fallback_variant: variant,
                    },
                );
            }
            Some(CatalogV2Context {
                manifest: Arc::new(v2.manifest),
                local_v2_dir: loaded.local_v2_dir,
                bucket_root: loaded.bucket_root,
                shard_cache: HashMap::new(),
                shard_order: VecDeque::new(),
            })
        }
        CatalogTier::V1(index) => {
            for entry in &index.entries {
                let kind = if entry.kind == "video" {
                    ItemKind::Video
                } else {
                    ItemKind::Image
                };
                let title = normalize_library_title(&entry.title);
                let variant = items.len();
                let ratio = if entry.width > 0 && entry.height > 0 {
                    (entry.height as f32 / entry.width as f32).clamp(0.58, 1.28)
                } else {
                    ratios[variant % ratios.len()]
                };
                let id = unique_asset_id(&format!("catalog:{}", entry.id), &mut used_ids);
                items.push(LibraryItem {
                    id,
                    title,
                    kind,
                    source: ItemSource::Curated,
                    rating: ContentRating::Sfw,
                    width: entry.width,
                    height: entry.height,
                    tags: Vec::new(),
                    category: None,
                    luma: Some(entry.luma as f32),
                    colors: Vec::new(),
                    thumb_image_id: 0,
                    lqip_image_id: 0,
                    sharp_alpha: 1.0,
                    height_ratio: ratio,
                });
                sources.insert(
                    id,
                    LibrarySource {
                        target: entry.master_url.clone(),
                        local_image: None,
                        cached_object_path: cached_objects.get(&entry.id).cloned(),
                        thumb_url: if entry.thumb_480_url.is_empty() {
                            None
                        } else {
                            Some(entry.thumb_480_url.clone())
                        },
                        catalog_v1: Some(entry.clone()),
                        catalog_v2: None,
                        wallhaven_item: None,
                        extra_source_item: None,
                        fallback_variant: variant,
                    },
                );
            }
            None
        }
    };

    if !items.is_empty() {
        let active_low = ascii_lower(&cfg.active_id);
        let sel = items
            .iter()
            .position(|it| {
                sources
                    .get(&it.id)
                    .is_some_and(|s| !s.target.is_empty() && ascii_lower(&s.target) == active_low)
            })
            .unwrap_or(0);
        state.selected_idx = sel;
        state.selected_asset_id = Some(items[sel].id);
        state.items = items;
        if let Some(q) = &ga.query
            && !q.trim().is_empty()
        {
            state.search_open = true;
            state.query = q.clone();
        }
        state.mark_library_dirty();
        state.sync_layout();
    }

    refresh_saved_items(&mut state, &mut sources, cfg, env, None);

    (state, sources, v2_ctx, tier_name, has_real_monitors)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WallhavenKeyOrigin {
    None,
    Env,
    KeyFile,
    Config,
    UserEdited,
}

fn env_konachan_opt_in() -> bool {
    std::env::var("RASTRA_KONACHAN_OPT_IN")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn resolve_wallhaven_api_key_with_origin(
    cfg: &WallpaperConfig,
    env: &AppEnv,
) -> (Option<String>, WallhavenKeyOrigin) {
    if let Ok(raw) = std::env::var("RASTRA_WALLHAVEN_API_KEY") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return (Some(trimmed.to_string()), WallhavenKeyOrigin::Env);
        }
    }
    if let Some(k) = cfg.wallhaven_api_key.as_opt_str() {
        return (Some(k.to_string()), WallhavenKeyOrigin::Config);
    }
    if let Some(k) = resolve_wallhaven_api_key(cfg, env) {
        return (Some(k), WallhavenKeyOrigin::KeyFile);
    }
    (None, WallhavenKeyOrigin::None)
}

fn resolve_alphacoders_api_key_with_origin(
    cfg: &WallpaperConfig,
    env: &AppEnv,
) -> (Option<String>, WallhavenKeyOrigin) {
    if let Ok(raw) = std::env::var("RASTRA_ALPHACODERS_API_KEY") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return (Some(trimmed.to_string()), WallhavenKeyOrigin::Env);
        }
    }
    if let Some(k) = cfg.alphacoders_api_key.as_opt_str() {
        return (Some(k.to_string()), WallhavenKeyOrigin::Config);
    }
    if let Some(k) = resolve_alphacoders_api_key(cfg, env) {
        return (Some(k), WallhavenKeyOrigin::KeyFile);
    }
    (None, WallhavenKeyOrigin::None)
}

fn build_extra_source_config(state: &GuiState) -> ExtraSourceConfig {
    ExtraSourceConfig {
        alphacoders_api_key: state
            .has_alphacoders_api_key()
            .then(|| state.ac_api_key_input.trim().to_string()),
        konachan_opt_in: state.konachan_enabled,
        ..ExtraSourceConfig::default()
    }
}

#[derive(Clone, Copy, Debug)]
struct GuiSecretOrigins {
    wallhaven: WallhavenKeyOrigin,
    alphacoders: WallhavenKeyOrigin,
    konachan_persist: bool,
}

fn sanitize_live_ui_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 8.0)
    } else {
        1.0
    }
}

/// Watchdog ceiling so a stalled/crashed apply worker can never latch `ipc_busy` forever.
const IPC_BUSY_WATCHDOG: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlobalShortcut {
    ViewLibrary,
    ViewStudio,
    ViewDisplays,
    ToggleSearch,
}

fn shortcut_action_from_text_event(mods: u32, utf8_char: u32) -> Option<GlobalShortcut> {
    let ctrl = (mods & BP_MOD_CTRL) != 0;
    let alt = (mods & BP_MOD_ALT) != 0;
    let super_mod = (mods & BP_MOD_SUPER) != 0;
    let is_altgr = ctrl && alt && !super_mod;
    let primary_cmd = super_mod || (ctrl && !is_altgr);
    if !primary_cmd || alt {
        return None;
    }
    let ch = char::from_u32(utf8_char)?;
    match ch.to_ascii_lowercase() {
        '1' => Some(GlobalShortcut::ViewLibrary),
        '2' => Some(GlobalShortcut::ViewStudio),
        '3' => Some(GlobalShortcut::ViewDisplays),
        'f' | '\x06' => Some(GlobalShortcut::ToggleSearch),
        _ => None,
    }
}

fn hover_chrome_region(hits: &[HitRegion], px: f32, py: f32) -> Option<HitRegion> {
    let top = hits
        .iter()
        .rev()
        .copied()
        .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h)?;
    match top.action {
        HitAction::TabLibrary
        | HitAction::TabStudio
        | HitAction::TabDisplays
        | HitAction::TogglePause
        | HitAction::Apply
        | HitAction::ThemeSwatch(_)
        | HitAction::DismissStatus
        | HitAction::ToggleStudioDrawer
        | HitAction::SelectSavedAsset(_)
        | HitAction::ApplySavedAsset(_)
        | HitAction::SetFxMode(_)
        | HitAction::SetFxCategory(_)
        | HitAction::SelectStudioFx(_)
        | HitAction::SetFxPalette(_)
        | HitAction::SetFxBayer(_)
        | HitAction::ToggleSplit
        | HitAction::DragSplitWipe
        | HitAction::ToggleFxMotion
        | HitAction::DragScale
        | HitAction::DragDensity
        | HitAction::DragSpeed
        | HitAction::DragGrain
        | HitAction::DragFxMotion
        | HitAction::DragFxParam(_)
        | HitAction::DragFxChipScroll
        | HitAction::FocusFxSearch
        | HitAction::ClearFxSearch
        | HitAction::ApplyAsset(_)
        | HitAction::OpenAssetStudio(_)
        | HitAction::SetFilter(_)
        | HitAction::ToggleFilters
        | HitAction::SetResolutionFilter(_)
        | HitAction::SetAspectFilter(_)
        | HitAction::SetKindFilter(_)
        | HitAction::SetWallhavenCategory(_)
        | HitAction::ToggleSearch
        | HitAction::ToggleImport
        | HitAction::ResetFilters
        | HitAction::EnableWallhaven
        | HitAction::SelectMonitor(_)
        | HitAction::TargetAll
        | HitAction::SetFit(_)
        | HitAction::SetRenderScale(_)
        | HitAction::SetFps(_)
        | HitAction::TogglePauseFs
        | HitAction::TogglePauseBat
        | HitAction::SetAutoAdapt(_) => Some(top),
        HitAction::SelectItem(_)
            if matches!(
                top.action.extended(),
                Some(
                    ExtendedHitAction::SetWallhavenTopic(_)
                        | ExtendedHitAction::SetContentPurity(_)
                        | ExtendedHitAction::SetNsfwOnly(_)
                        | ExtendedHitAction::SetWallhavenSorting(_)
                        | ExtendedHitAction::SetWallhavenTopRange(_)
                        | ExtendedHitAction::SetColorFilter(_)
                        | ExtendedHitAction::FocusAlphaCodersKey
                        | ExtendedHitAction::FocusWallhavenKey
                        | ExtendedHitAction::ToggleWallhavenKeyEdit
                        | ExtendedHitAction::ClearWallhavenKey
                        | ExtendedHitAction::ToggleAlphaCodersKeyEdit
                        | ExtendedHitAction::ClearAlphaCodersKey
                        | ExtendedHitAction::ToggleKonachanEnabled
                        | ExtendedHitAction::SelectLiveFx(_)
                        | ExtendedHitAction::ToggleDepthAi
                        | ExtendedHitAction::InstallDepthModel
                )
            ) =>
        {
            Some(top)
        }
        HitAction::SelectItem(i) if i < 100_000 && top.action.extended().is_none() => Some(top),
        _ => None,
    }
}

#[cfg(test)]
fn hover_chrome_hit(hits: &[HitRegion], px: f32, py: f32) -> Option<HitAction> {
    hover_chrome_region(hits, px, py).map(|r| r.action)
}

fn is_text_input_hit(action: HitAction) -> bool {
    if matches!(
        action,
        HitAction::FocusSearch
            | HitAction::ToggleSearch
            | HitAction::SetFilter(bp_ui::views::LIB_CLEAR_SEARCH_SENTINEL)
            | HitAction::FocusImport
            | HitAction::ToggleImport
            | HitAction::FocusFxSearch
            | HitAction::ClearFxSearch
    ) {
        return true;
    }
    matches!(
        action.extended(),
        Some(
            ExtendedHitAction::ToggleWallhavenKeyEdit
                | ExtendedHitAction::FocusWallhavenKey
                | ExtendedHitAction::ToggleAlphaCodersKeyEdit
                | ExtendedHitAction::FocusAlphaCodersKey
        )
    )
}

/// Handle outside-click dismissal and click-through blocking while Library's `FILTERS` popover
/// is open. Returns `true` when the click was consumed (popover dismissed or absorbed by the
/// popover's own blocker) so underlying Library cards can never be accidentally triggered.
fn handle_filters_outside_click(
    state: &mut GuiState,
    hit: Option<HitRegion>,
    px: f32,
    py: f32,
) -> bool {
    if !state.filters_open || state.view != GuiView::Library {
        return false;
    }
    let inside_popover = bp_ui::views::filters_popover_rect(state).is_some_and(|(x, y, w, h)| {
        px >= x && px <= x + w && py >= y && py <= y + h
    });
    if inside_popover {
        return hit.is_some_and(|h| h.action.is_blocker());
    }
    match hit.map(|h| h.action) {
        None => {
            state.filters_open = false;
            true
        }
        Some(
            HitAction::SelectAsset(_)
            | HitAction::ApplyAsset(_)
            | HitAction::OpenAssetStudio(_),
        ) => {
            state.filters_open = false;
            true
        }
        Some(act) if act.is_blocker() => {
            state.filters_open = false;
            true
        }
        _ => false,
    }
}

/// Translate raw internal error strings (`BP_ERR_*`, `io::Error`, HTTP/transport errors,
/// Naga compiler diagnostics, worker failures) into concise, plain-English user-facing copy.
fn humanize_status_error(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "SOMETHING WENT WRONG — PLEASE RETRY".to_string();
    }
    let up = trimmed.to_ascii_uppercase();
    if up.contains("BP_ERR_NOT_FOUND") {
        return "COULD NOT APPLY — DISPLAY NOT FOUND".to_string();
    }
    if up.contains("BP_ERR_IPC_DISCONNECT")
        || up.contains("PIPE CLOSED")
        || up.contains("CONNECTION REFUSED")
    {
        return "WALLPAPER ENGINE OFFLINE — RETRY APPLY".to_string();
    }
    if up.contains("BP_ERR_IPC_BUSY") {
        return "ENGINE BUSY — TRY AGAIN IN A MOMENT".to_string();
    }
    if up.contains("BP_ERR_UNSUPPORTED") {
        return "NOT SUPPORTED ON THIS SYSTEM".to_string();
    }
    if up.contains("BP_ERR_INVALID_ARG") {
        return "INVALID WALLPAPER OR DISPLAY SETTING".to_string();
    }
    if up.contains("BP_ERR_TIMEOUT") || up.contains("TIMEOUT") || up.contains("TIMED OUT") {
        return "REQUEST TIMED OUT — CHECK CONNECTION".to_string();
    }
    if up.contains("HTTP 429") || up.contains("RATE LIMIT") || up.contains("COOLDOWN") {
        return "RATE LIMITED — PLEASE WAIT A MOMENT".to_string();
    }
    if up.contains("HTTP 401") || up.contains("HTTP 403") || up.contains("UNAUTHORIZED") {
        return "ACCESS DENIED — CHECK API KEY".to_string();
    }
    if up.contains("HTTP 404") {
        return "WALLPAPER NO LONGER AVAILABLE".to_string();
    }
    if up.contains("HTTP 5") {
        return "SERVER TEMPORARILY UNAVAILABLE".to_string();
    }
    if up.contains("LICENSE REJECTED") {
        return "SKIPPED — INCOMPATIBLE LICENSE".to_string();
    }
    if up.contains("VERIFICATION FAILED") || up.contains("SHA") || up.contains("CHECKSUM") {
        return "DOWNLOAD CORRUPTED — PLEASE RETRY".to_string();
    }
    if up.contains("NO SUCH FILE") || up.contains("OS ERROR 2") || up.contains("NOT FOUND") {
        return "FILE NOT FOUND — CHECK PATH".to_string();
    }
    if up.contains("PERMISSION DENIED") || up.contains("OS ERROR 13") {
        return "PERMISSION DENIED".to_string();
    }
    if up.contains("SHADER ERR") {
        return "SHADER COULD NOT COMPILE".to_string();
    }
    if up.contains("GPU UPLOAD FAILED") {
        return "COULD NOT LOAD PREVIEW ON GPU".to_string();
    }
    if up.contains("CATALOG V2 CONTEXT") {
        return "CATALOG STILL LOADING — TRY AGAIN".to_string();
    }
    if up.contains("DEPTH AI")
        && (up.contains("PANICKED")
            || up.contains("EXITED")
            || up.contains("UNEXPECTED")
            || up.contains("ERR"))
    {
        return "DEPTH MODEL INSTALL FAILED — RETRY".to_string();
    }
    if up.contains("WORKER UNAVAILABLE")
        || up.contains("INSTALLER PANICKED")
        || up.contains("INSTALLER EXITED")
        || up.contains("UNEXPECTED STATUS")
    {
        return "BACKGROUND TASK STOPPED — PLEASE RETRY".to_string();
    }
    if up.contains("TRANSPORT")
        || up.contains("DNS")
        || up.contains("OFFLINE")
        || up.contains("NETWORK")
        || up.contains("REDIRECT REJECTED")
        || up.contains("INVALID JSON")
    {
        return "COULD NOT REACH CATALOG — CHECK CONNECTION".to_string();
    }
    if up.starts_with("IMPORT ERR") || up.starts_with("IMPORT SAVE ERR") {
        return "COULD NOT IMPORT FILE".to_string();
    }
    if up.starts_with("HD ERR") {
        return "COULD NOT LOAD HD PREVIEW".to_string();
    }
    if up.starts_with("APPLY ERR") || up.starts_with("PREPARE ERR") {
        return "COULD NOT APPLY WALLPAPER — PLEASE RETRY".to_string();
    }
    if up.starts_with("CATALOG ERR") {
        return "COULD NOT DOWNLOAD WALLPAPER".to_string();
    }
    // Strip any stray raw `BP_ERR_*` token or `(os error N)` suffix if an unknown error reaches here.
    if up.contains("BP_ERR_") || up.contains("OS ERROR") || up.contains("ERR:") {
        return "OPERATION FAILED — PLEASE RETRY".to_string();
    }
    trimmed.to_string()
}

fn set_human_error(state: &mut GuiState, raw: &str) {
    eprintln!("rastra: ui error: {}", raw.trim());
    state.set_status_error(humanize_status_error(raw));
}

/// Classify a source fetch error into a structured [`SourceFetchStatus`] for Library empty states.
fn classify_fetch_status(raw: &str, rate_limited: bool) -> SourceFetchStatus {
    let up = raw.trim().to_ascii_uppercase();
    if rate_limited || up.contains("429") || up.contains("RATE LIMIT") || up.contains("COOLDOWN") {
        return SourceFetchStatus::RateLimited;
    }
    if up.contains("401")
        || up.contains("403")
        || up.contains("UNAUTHORIZED")
        || up.contains("INVALID API KEY")
        || up.contains("ACCESS DENIED")
    {
        return SourceFetchStatus::AuthError;
    }
    if up.contains("OFFLINE")
        || up.contains("TRANSPORT")
        || up.contains("DNS")
        || up.contains("TIMEOUT")
        || up.contains("TIMED OUT")
        || up.contains("CONNECTION")
        || up.contains("NETWORK")
        || up.contains("UNREACHABLE")
    {
        return SourceFetchStatus::Offline;
    }
    SourceFetchStatus::Error(humanize_status_error(raw))
}

fn should_accept_text_input(mods: u32, utf8_char: u32) -> Option<char> {
    let ctrl = (mods & BP_MOD_CTRL) != 0;
    let alt = (mods & BP_MOD_ALT) != 0;
    let super_mod = (mods & BP_MOD_SUPER) != 0;
    // Allow Windows AltGr (`CTRL | ALT` without `SUPER`) for international keyboards.
    let is_altgr = ctrl && alt && !super_mod;
    if super_mod || (ctrl && !is_altgr) {
        return None;
    }
    let ch = char::from_u32(utf8_char)?;
    if ch.is_control() || (0xF700..=0xF8FF).contains(&utf8_char) {
        return None;
    }
    Some(ch)
}

fn run_win_reg_gui(system_root: &str, args: &[String]) -> Option<std::process::Output> {
    let reg_exe = win_resolve_reg_exe(system_root)?;
    let mut cmd = std::process::Command::new(reg_exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args(args)
        .output()
        .map_err(|e| eprintln!("rastra: gui reg.exe: {e}"))
        .ok()
}

/// Query current OS-level Launch-at-Login state cleanly (`(supported, enabled)`).
fn query_os_autostart(env: &AppEnv) -> (bool, bool) {
    if env.os_tag == 1 {
        if !macos_validate_home_dir(&env.home) {
            return (true, false);
        }
        let plist_path = macos_launch_agent_path(&env.home);
        return (true, macos_autostart_status_at(&plist_path).enabled);
    }
    if env.os_tag == 2 {
        let Some(res) = run_win_reg_gui(&env.system_root, &win_reg_query_args()) else {
            return (true, false);
        };
        if !res.status.success() {
            return (true, false);
        }
        let stdout_s = String::from_utf8_lossy(&res.stdout);
        return (
            true,
            win_parse_run_query_output(&stdout_s, WINDOWS_RUN_VALUE_NAME).is_some(),
        );
    }
    (false, false)
}

#[cfg(target_os = "macos")]
fn macos_bootout_launch_agent_best_effort(plist_path: &str) {
    let uid_out = std::process::Command::new("/usr/bin/id").arg("-u").output();
    let uid = match uid_out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => return,
    };
    if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
        return;
    }
    let domain = format!("gui/{uid}");
    if let Err(e) = std::process::Command::new("/bin/launchctl")
        .args(["bootout", &domain, plist_path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        eprintln!("rastra: launchctl bootout skipped: {e}");
    }
}

#[cfg(not(target_os = "macos"))]
fn macos_bootout_launch_agent_best_effort(_plist_path: &str) {}

/// Enable or disable OS-level Launch-at-Login without blocking the UI thread.
fn apply_os_autostart(
    enable: bool,
    env: &AppEnv,
    host: &dyn WallpaperHost,
) -> Result<bool, String> {
    if env.os_tag == 1 {
        if !macos_validate_home_dir(&env.home) {
            return Err("HOME DIRECTORY INVALID".to_string());
        }
        let plist_path = macos_launch_agent_path(&env.home);
        if enable {
            let exe = host.current_exe_path();
            if !autostart_validate_exe_path(&exe) {
                return Err("EXECUTABLE PATH INVALID".to_string());
            }
            macos_autostart_enable_at(&plist_path, &exe)
                .map(|st| st.enabled)
                .map_err(|e| e.msg)
        } else {
            macos_bootout_launch_agent_best_effort(&plist_path);
            macos_autostart_disable_at(&plist_path)
                .map(|st| st.enabled)
                .map_err(|e| e.msg)
        }
    } else if env.os_tag == 2 {
        if enable {
            let exe = host.current_exe_path();
            let args = win_reg_add_args(&exe).map_err(|e| e.msg)?;
            let res = run_win_reg_gui(&env.system_root, &args)
                .ok_or_else(|| "COULD NOT RUN REG.EXE".to_string())?;
            if res.status.success() {
                Ok(true)
            } else {
                let err_s = String::from_utf8_lossy(&res.stderr).trim().to_string();
                Err(if err_s.is_empty() {
                    "REGISTRY WRITE DENIED".to_string()
                } else {
                    err_s
                })
            }
        } else {
            let res = run_win_reg_gui(&env.system_root, &win_reg_delete_args())
                .ok_or_else(|| "COULD NOT RUN REG.EXE".to_string())?;
            if res.status.success() {
                return Ok(false);
            }
            let parent_q = run_win_reg_gui(&env.system_root, &win_reg_query_run_key_args());
            let val_q = run_win_reg_gui(&env.system_root, &win_reg_query_args());
            if parent_q.is_some_and(|p| p.status.success())
                && val_q.is_some_and(|v| !v.status.success())
            {
                return Ok(false);
            }
            let err_s = String::from_utf8_lossy(&res.stderr).trim().to_string();
            Err(if err_s.is_empty() {
                "REGISTRY DELETE DENIED".to_string()
            } else {
                err_s
            })
        }
    } else {
        Err("UNSUPPORTED ON THIS OS".to_string())
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct DaemonTelemetry {
    daemon_running: bool,
    daemon_paused: Option<bool>,
    daemon_auto_paused: Option<bool>,
    daemon_fps: Option<u32>,
    daemon_rss_mb: Option<f32>,
    daemon_gpu_ms: Option<f32>,
}

enum DaemonIpcCmd {
    PollTelemetry,
    SetPaused(bool),
    UpdateParams {
        fps: i32,
        render_scale: f32,
        scale_mode: String,
        pause_fs: bool,
        pause_bat: bool,
    },
    ReloadDisplays,
    SetAutostart {
        enable: bool,
        env: AppEnv,
    },
    Shutdown,
}

enum DaemonIpcUpdate {
    Telemetry(DaemonTelemetry),
    PauseResult {
        ok: bool,
        paused: bool,
    },
    ParamsResult {
        ok: bool,
        error: Option<String>,
    },
    ReloadDisplaysResult {
        ok: bool,
    },
    AutostartResult {
        ok: bool,
        enabled: bool,
        error: Option<String>,
    },
}

/// Decouple manual user pause (`"manual_paused"`) from desktop battery/fullscreen auto-pause
/// (`"paused" && !"manual_paused"`) so Studio Preview never freezes on desktop auto-pause while
/// `DISPLAYS` reports `AUTO-PAUSED` accurately.
fn parse_daemon_pause_flags(v: &serde_json::Value) -> (Option<bool>, Option<bool>) {
    let paused = v.get("paused").and_then(|b| b.as_bool());
    let manual_paused = v.get("manual_paused").and_then(|b| b.as_bool());
    let daemon_paused = manual_paused.or(paused);
    let daemon_auto_paused = match (paused, manual_paused) {
        (Some(p), Some(mp)) => Some(p && !mp),
        _ => Some(false),
    };
    (daemon_paused, daemon_auto_paused)
}

fn poll_daemon_telemetry(socket_path: &str, host: &dyn WallpaperHost) -> DaemonTelemetry {
    if !has_cap(host.host_caps(), BP_CAP_IPC_NATIVE) {
        return DaemonTelemetry::default();
    }
    let st = ipc_send_raw(
        socket_path,
        &IpcRequest {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if !st.ok {
        // Skip `metrics` whenever `status` fails or times out (`D03-P1-01`).
        return DaemonTelemetry::default();
    }
    let mut snap = DaemonTelemetry {
        daemon_running: true,
        ..DaemonTelemetry::default()
    };
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&st.data_json) {
        let (manual_p, auto_p) = parse_daemon_pause_flags(&v);
        snap.daemon_paused = manual_p;
        snap.daemon_auto_paused = auto_p;
        snap.daemon_fps = v
            .get("fps")
            .and_then(|n| n.as_u64())
            .map(|f| clamp_fps(f as i32) as u32);
    }
    let mt = ipc_send_raw(
        socket_path,
        &IpcRequest {
            v: 1,
            id: 2,
            cmd: "metrics".to_string(),
            ..IpcRequest::default()
        },
        host,
    );
    if mt.ok
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&mt.data_json)
    {
        if let Some(rss) = v.get("rss_bytes").and_then(|n| n.as_u64()) {
            snap.daemon_rss_mb = Some((rss as f32) / (1024.0 * 1024.0));
        }
        if let Some(us) = v
            .get("gpu_frame_us")
            .or_else(|| v.get("render_us"))
            .and_then(|n| n.as_u64())
        {
            snap.daemon_gpu_ms = Some((us as f32) / 1000.0);
        }
    }
    snap
}

/// Apply daemon telemetry to UI state without ever overwriting the user's `state.fps_limit` (`D03-P1-15`).
fn apply_daemon_telemetry(state: &mut GuiState, snap: DaemonTelemetry) {
    let was_running = state.daemon_running;
    state.daemon_running = snap.daemon_running;
    if !snap.daemon_running {
        if was_running {
            state.applied_dirty = true;
        }
        state.daemon_paused = false;
        state.daemon_auto_paused = false;
        state.daemon_fps = None;
        state.daemon_rss_mb = 0.0;
        state.daemon_gpu_ms = 0.0;
        return;
    }
    if let Some(p) = snap.daemon_paused {
        state.daemon_paused = p;
    }
    if let Some(ap) = snap.daemon_auto_paused {
        state.daemon_auto_paused = ap;
    }
    if let Some(fps) = snap.daemon_fps {
        state.daemon_fps = Some(fps);
    }
    if let Some(rss) = snap.daemon_rss_mb {
        state.daemon_rss_mb = rss;
    }
    if let Some(gpu_ms) = snap.daemon_gpu_ms {
        state.daemon_gpu_ms = gpu_ms;
    }
}

struct DaemonIpcDoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DaemonIpcDoneGuard {
    fn drop(&mut self) {
        if let Ok(mut done) = self.0.0.lock() {
            *done = true;
            self.0.1.notify_all();
        }
    }
}

/// Lightweight non-blocking background worker for 2s daemon telemetry and `TogglePause` IPC (`D03-P1-01`).
struct DaemonIpcWorker {
    tx: Sender<DaemonIpcCmd>,
    rx: Receiver<DaemonIpcUpdate>,
    poll_in_flight: Arc<AtomicBool>,
    done: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl DaemonIpcWorker {
    #[allow(dead_code)]
    fn spawn(socket_path: String) -> Self {
        Self::spawn_with_wake(socket_path, None)
    }

    fn spawn_with_wake(socket_path: String, wake: Option<Arc<WakeSignal>>) -> Self {
        let (tx, cmd_rx) = mpsc::channel::<DaemonIpcCmd>();
        let (upd_tx, rx) = mpsc::channel::<DaemonIpcUpdate>();
        let poll_in_flight = Arc::new(AtomicBool::new(false));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let in_flight_bg = Arc::clone(&poll_in_flight);
        let done_bg = Arc::clone(&done);
        let handle = match thread::Builder::new()
            .name("rastra-daemon-ipc".to_string())
            .spawn(move || {
                let _guard = DaemonIpcDoneGuard(done_bg);
                let host = LiveHost;
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        DaemonIpcCmd::Shutdown => break,
                        DaemonIpcCmd::PollTelemetry => {
                            let snap = poll_daemon_telemetry(&socket_path, &host);
                            in_flight_bg.store(false, Ordering::Release);
                            if upd_tx.send(DaemonIpcUpdate::Telemetry(snap)).is_err() {
                                break;
                            }
                            if let Some(w) = &wake {
                                w.notify();
                            }
                        }
                        DaemonIpcCmd::SetPaused(next_p) => {
                            let ok = if has_cap(host.host_caps(), BP_CAP_IPC_NATIVE) {
                                ipc_send_raw(
                                    &socket_path,
                                    &IpcRequest {
                                        v: 1,
                                        id: 1,
                                        cmd: "pause".to_string(),
                                        paused: next_p,
                                        ..IpcRequest::default()
                                    },
                                    &host,
                                )
                                .ok
                            } else {
                                false
                            };
                            if upd_tx
                                .send(DaemonIpcUpdate::PauseResult { ok, paused: next_p })
                                .is_err()
                            {
                                break;
                            }
                            if let Some(w) = &wake {
                                w.notify();
                            }
                        }
                        DaemonIpcCmd::UpdateParams {
                            fps,
                            render_scale,
                            scale_mode,
                            pause_fs,
                            pause_bat,
                        } => {
                            let (ok, error) = if has_cap(host.host_caps(), BP_CAP_IPC_NATIVE) {
                                let resp = ipc_send_raw(
                                    &socket_path,
                                    &IpcRequest {
                                        v: 1,
                                        id: 3,
                                        cmd: "set_params".to_string(),
                                        scale: scale_mode,
                                        fps,
                                        render_scale,
                                        pause_fs,
                                        pause_bat,
                                        ..IpcRequest::default()
                                    },
                                    &host,
                                );
                                if resp.ok {
                                    (true, None)
                                } else {
                                    let msg = if resp.error_msg.trim().is_empty() {
                                        "ENGINE UNREACHABLE".to_string()
                                    } else {
                                        resp.error_msg
                                    };
                                    (false, Some(msg))
                                }
                            } else {
                                (false, Some("IPC UNAVAILABLE".to_string()))
                            };
                            if upd_tx
                                .send(DaemonIpcUpdate::ParamsResult { ok, error })
                                .is_err()
                            {
                                break;
                            }
                            if let Some(w) = &wake {
                                w.notify();
                            }
                        }
                        DaemonIpcCmd::ReloadDisplays => {
                            let ok = if has_cap(host.host_caps(), BP_CAP_IPC_NATIVE) {
                                ipc_send_raw(
                                    &socket_path,
                                    &IpcRequest {
                                        v: 1,
                                        id: 4,
                                        cmd: "reload_displays".to_string(),
                                        ..IpcRequest::default()
                                    },
                                    &host,
                                )
                                .ok
                            } else {
                                false
                            };
                            if upd_tx
                                .send(DaemonIpcUpdate::ReloadDisplaysResult { ok })
                                .is_err()
                            {
                                break;
                            }
                            if let Some(w) = &wake {
                                w.notify();
                            }
                        }
                        DaemonIpcCmd::SetAutostart { enable, env } => {
                            let upd = match apply_os_autostart(enable, &env, &host) {
                                Ok(actual) => DaemonIpcUpdate::AutostartResult {
                                    ok: true,
                                    enabled: actual,
                                    error: None,
                                },
                                Err(err_msg) => {
                                    let (_, actual) = query_os_autostart(&env);
                                    DaemonIpcUpdate::AutostartResult {
                                        ok: false,
                                        enabled: actual,
                                        error: Some(err_msg),
                                    }
                                }
                            };
                            if upd_tx.send(upd).is_err() {
                                break;
                            }
                            if let Some(w) = &wake {
                                w.notify();
                            }
                        }
                    }
                }
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn daemon IPC worker: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };
        Self {
            tx,
            rx,
            poll_in_flight,
            done,
            handle,
        }
    }

    fn request_telemetry(&self) {
        if self.handle.is_none() {
            return;
        }
        if self
            .poll_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            && self.tx.send(DaemonIpcCmd::PollTelemetry).is_err()
        {
            self.poll_in_flight.store(false, Ordering::Release);
        }
    }

    fn request_pause(&self, paused: bool) {
        if self.handle.is_some()
            && let Err(e) = self.tx.send(DaemonIpcCmd::SetPaused(paused))
        {
            eprintln!("rastra: daemon IPC pause channel closed: {e}");
        }
    }

    fn request_update_params(
        &self,
        fps: i32,
        render_scale: f32,
        scale_mode: &str,
        pause_fs: bool,
        pause_bat: bool,
    ) {
        if self.handle.is_some()
            && let Err(e) = self.tx.send(DaemonIpcCmd::UpdateParams {
                fps,
                render_scale,
                scale_mode: scale_mode.to_string(),
                pause_fs,
                pause_bat,
            })
        {
            eprintln!("rastra: daemon IPC update_params channel closed: {e}");
        }
    }

    fn request_reload_displays(&self) {
        if self.handle.is_some()
            && let Err(e) = self.tx.send(DaemonIpcCmd::ReloadDisplays)
        {
            eprintln!("rastra: daemon IPC reload_displays channel closed: {e}");
        }
    }

    fn request_autostart(&self, enable: bool, env: AppEnv) {
        if self.handle.is_some()
            && let Err(e) = self.tx.send(DaemonIpcCmd::SetAutostart { enable, env })
        {
            eprintln!("rastra: daemon IPC autostart channel closed: {e}");
        }
    }

    fn drain_updates(&self) -> Vec<DaemonIpcUpdate> {
        let mut out = Vec::new();
        while let Ok(u) = self.rx.try_recv() {
            out.push(u);
        }
        out
    }
}

impl Drop for DaemonIpcWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(DaemonIpcCmd::Shutdown);
        let Some(h) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut left = Duration::from_millis(200);
            let mut ok = *finished;
            while !ok && !left.is_zero() {
                let t0 = Instant::now();
                match self.done.1.wait_timeout(finished, left) {
                    Ok((next, _)) => {
                        finished = next;
                        ok = *finished;
                        left = left.saturating_sub(t0.elapsed());
                    }
                    Err(_) => break,
                }
            }
            ok
        } else {
            false
        };
        if exited {
            if h.join().is_err() {
                eprintln!("rastra: daemon IPC worker panicked on shutdown");
            }
        } else {
            drop(h);
        }
    }
}

/// Fast read-only Stage-1 config load (no filesystem pruning or fsync before first Present, `O2.1`).
fn load_config_fast(env: &AppEnv) -> WallpaperConfig {
    match load_config_checked(&env.config_path()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rastra: cannot read GUI config: {e}");
            WallpaperConfig::default()
        }
    }
}

/// Apply common theme, FX, and playback preferences from `WallpaperConfig` onto `GuiState`.
fn apply_base_config_to_gui_state(state: &mut GuiState, cfg: &WallpaperConfig, ga: &GuiArgs) {
    state.viewport_w = ga.width as f32;
    state.viewport_h = ga.height as f32;
    state.ui_scale = ga.scale;
    state.set_auto_adapt(cfg.theme_auto_adapt);
    state.filters_open = ga.filters_open;

    let core_fx = FxConfig::from(&cfg.fx);
    state.fx_mode = core_fx_to_ui_mode(core_fx.mode);
    state.fx_state.selected_fx = core_mode_to_studio_fx_id(core_fx.mode);
    state.fx_state.live_fx = core_mode_to_live_fx_id(core_fx.mode);
    state.fx_state.matrix_rain = core_fx.mode == CoreFxMode::MatrixRain;
    state.fx_state.motion = if cfg.fx.motion.is_finite() {
        cfg.fx.motion.clamp(0.0, 1.0)
    } else {
        core_fx.mode.default_motion()
    };
    state.fx_state.param_a = if cfg.fx.param_a.is_finite() {
        cfg.fx.param_a.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.param_b = if cfg.fx.param_b.is_finite() {
        cfg.fx.param_b.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.param_c = if cfg.fx.param_c.is_finite() {
        cfg.fx.param_c.clamp(0.0, 1.0)
    } else {
        0.5
    };
    state.fx_state.active_category = if state.fx_state.live_fx.is_some() {
        bp_ui::FxCategory::Live
    } else {
        bp_ui::state::studio_fx_desc(state.fx_state.selected_fx).category
    };
    state.fx_palette = match core_fx.palette {
        CoreFxPalette::OneBit => FxPalette::OneBit,
        CoreFxPalette::GameBoy => FxPalette::GameBoy,
        CoreFxPalette::Cga => FxPalette::Cga,
        CoreFxPalette::Pico8 => FxPalette::Pico8,
        _ => FxPalette::Orig,
    };
    state.fx_bayer = normalize_ui_bayer(core_fx.bayer_size);
    state.fx_scale = core_fx.scale.clamp(0.25, 2.0);
    state.fx_density = core_fx.density.clamp(16.0, 128.0);
    state.fx_speed = clamp_shader_speed(cfg.shader_speed);
    state.post_crt = core_fx.crt > 0.001;
    if state.post_crt {
        state.fx_crt = core_fx.crt;
    }
    state.post_chroma = core_fx.chromatic > 0.001;
    if state.post_chroma {
        state.fx_chroma = core_fx.chromatic;
    }
    state.post_grain = core_fx.grain > 0.001;
    state.fx_grain = if state.post_grain {
        (core_fx.grain * 40.0).clamp(0.0, 40.0)
    } else {
        0.0
    };
    state.split_enabled = core_fx.split_enabled;
    state.set_split_pos(core_fx.split_pos, true);
    state.fit_mode = scale_mode_to_ui_fit(cfg.scale_mode);
    state.render_scale = clamp_render_scale(cfg.render_scale);
    state.fps_limit = clamp_fps(cfg.fps_limit) as u32;
    state.pause_fullscreen = cfg.pause_on_fullscreen;
    state.pause_battery = cfg.pause_on_battery;
    state.konachan_enabled = cfg.konachan_enabled || env_konachan_opt_in();
    if let Some(q) = &ga.query
        && !q.trim().is_empty()
    {
        state.search_open = true;
        state.query = q.clone();
    }
}

/// Stage-1 instant startup state (`O2.1`): purely in-memory, zero catalog/FS/monitor/depth/network I/O.
fn build_minimal_startup_state(
    ga: &GuiArgs,
    cfg: &WallpaperConfig,
    reduced_motion: bool,
) -> (GuiState, HashMap<AssetId, LibrarySource>) {
    let view = parse_view_arg(&ga.view);
    let theme_id = ga
        .theme
        .as_deref()
        .map(parse_theme_arg)
        .unwrap_or_else(|| ThemeId::from_id(&cfg.theme_id));
    let mut state = GuiState::new(view, theme_id, reduced_motion);
    apply_base_config_to_gui_state(&mut state, cfg, ga);
    state.monitors.clear();
    state.target_display = "all".to_string();
    // Live startup starts neutral until real IPC telemetry arrives (no fake demo metrics).
    state.daemon_running = false;
    state.daemon_rss_mb = 0.0;
    state.daemon_gpu_ms = 0.0;

    // Seed purely in-memory built-in shaders (no disk `is_file()` probes) so Frame 0 is immediately interactive.
    let mut items = Vec::with_capacity(builtin_shader_metas().len());
    let mut sources: HashMap<AssetId, LibrarySource> =
        HashMap::with_capacity(builtin_shader_metas().len());
    let mut used_ids: HashSet<AssetId> = HashSet::with_capacity(builtin_shader_metas().len());
    let ratios = [0.76f32, 1.04, 0.68, 1.12, 0.88, 0.96, 0.82, 1.08];
    for (idx, meta) in builtin_shader_metas().iter().enumerate() {
        let target = format!("shader:{}", meta.id);
        let id = unique_asset_id(&target, &mut used_ids);
        items.push(LibraryItem {
            id,
            title: meta.name.to_ascii_uppercase(),
            kind: ItemKind::Shader,
            source: ItemSource::BuiltinShader,
            rating: ContentRating::Sfw,
            width: 0,
            height: 0,
            tags: builtin_shader_tags(meta.id),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratios[idx % ratios.len()],
        });
        sources.insert(
            id,
            LibrarySource {
                target,
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: idx,
            },
        );
    }
    if !items.is_empty() {
        let active_low = ascii_lower(&cfg.active_id);
        let sel = items
            .iter()
            .position(|it| {
                sources
                    .get(&it.id)
                    .is_some_and(|s| !s.target.is_empty() && ascii_lower(&s.target) == active_low)
            })
            .unwrap_or(0);
        state.selected_idx = sel;
        state.selected_asset_id = Some(items[sel].id);
        state.items = items;
        state.mark_library_dirty();
        state.sync_layout();
    }
    (state, sources)
}

/// Convert live [`MonitorInfo`] list into UI [`MonitorSpec`] records.
fn monitors_to_specs(detected: &[MonitorInfo]) -> Vec<MonitorSpec> {
    detected
        .iter()
        .enumerate()
        .map(|(i, m)| MonitorSpec {
            id: if m.display_id.is_empty() {
                format!("display-{}", i + 1)
            } else {
                m.display_id.clone()
            },
            label: if m.is_primary {
                "MAIN".to_string()
            } else {
                format!("EXT-{}", i + 1)
            },
            is_primary: m.is_primary,
            x: m.x,
            y: m.y,
            width: m.width.max(1) as u32,
            height: m.height.max(1) as u32,
        })
        .collect()
}

/// Apply a monitor snapshot without overwriting user display selections when still connected.
/// Returns `(topology_changed, target_display_changed)`.
fn apply_monitor_snapshot(
    state: &mut GuiState,
    has_real_monitors: &mut bool,
    detected: &[MonitorInfo],
    cfg_display_id: &str,
    user_touched_display: bool,
) -> (bool, bool) {
    let prev_sig: Vec<(String, i32, i32, u32, u32)> = state
        .monitors
        .iter()
        .map(|m| (m.id.clone(), m.x, m.y, m.width, m.height))
        .collect();
    let prev_target = state.target_display.clone();

    *has_real_monitors = !detected.is_empty();
    state.monitors = monitors_to_specs(detected);
    if user_touched_display {
        state.target_display =
            sanitize_production_display_id(&state.target_display, &state.monitors, *has_real_monitors);
    } else {
        state.target_display = resolve_gui_target_display(cfg_display_id, detected);
    }

    let next_sig: Vec<(String, i32, i32, u32, u32)> = state
        .monitors
        .iter()
        .map(|m| (m.id.clone(), m.x, m.y, m.width, m.height))
        .collect();
    (prev_sig != next_sig, prev_target != state.target_display)
}

/// Tracks user interactions performed before Stage-2 background hydration completes (`O2.1`),
/// guaranteeing hydration never overwrites user actions.
#[derive(Clone, Debug, Default)]
struct StartupUserEdits {
    touched_selection: bool,
    touched_display: bool,
    touched_theme: bool,
    touched_autostart: bool,
    touched_wh_key: bool,
    touched_ac_key: bool,
    touched_konachan: bool,
    touched_depth: bool,
}

/// Immutable Stage-2 background hydration snapshot tagged with a monotonic `generation` ID (`O2.1`).
struct HydrationSnapshot {
    generation: u64,
    pruned_cfg: WallpaperConfig,
    items: Vec<LibraryItem>,
    sources: HashMap<AssetId, LibrarySource>,
    v2_ctx: Option<CatalogV2Context>,
    #[allow(dead_code)]
    catalog_tier: &'static str,
    preferred_active_asset_id: Option<AssetId>,
    monitors: Vec<MonitorInfo>,
    autostart_supported: bool,
    autostart_enabled: bool,
    depth_model_state: bp_ui::state::DepthModelUiState,
    wh_key: Option<String>,
    wh_key_origin: WallhavenKeyOrigin,
    ac_key: Option<String>,
    ac_key_origin: WallhavenKeyOrigin,
}

/// Build the full Library catalog, local file scan, pruned config, depth state, API keys,
/// and monitor list completely off the UI thread (`O2.1`).
fn build_hydration_snapshot(
    generation: u64,
    ga: &GuiArgs,
    env: &AppEnv,
    host: &dyn WallpaperHost,
) -> HydrationSnapshot {
    let pruned_cfg = load_and_prune_gui_config(env);
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    bp_core::depth_engine::cleanup_stale_downloading_marker(&cache_root);
    let depth_model_state =
        core_depth_status_to_ui(&bp_core::depth_engine::model_status_fast(&cache_root));
    let (wh_key, wh_key_origin) = resolve_wallhaven_api_key_with_origin(&pruned_cfg, env);
    let (ac_key, ac_key_origin) = resolve_alphacoders_api_key_with_origin(&pruned_cfg, env);
    let monitors = host.list_monitors();
    let (autostart_supported, autostart_enabled) = query_os_autostart(env);
    let (hydrated_state, sources, v2_ctx, catalog_tier, _) =
        build_gui_state_and_sources(ga, &pruned_cfg, host, env);
    let preferred_active_asset_id = hydrated_state.selected_asset_id;
    HydrationSnapshot {
        generation,
        pruned_cfg,
        items: hydrated_state.items,
        sources,
        v2_ctx,
        catalog_tier,
        preferred_active_asset_id,
        monitors,
        autostart_supported,
        autostart_enabled,
        depth_model_state,
        wh_key,
        wh_key_origin,
        ac_key,
        ac_key_origin,
    }
}

/// Merge an immutable [`HydrationSnapshot`] into live UI state while enforcing monotonic
/// `generation` ordering and preserving every user interaction made since Frame 0 (`O2.1`).
#[allow(clippy::too_many_arguments)]
fn apply_hydration_snapshot(
    snapshot: HydrationSnapshot,
    applied_generation: &mut u64,
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    v2_ctx: &mut Option<CatalogV2Context>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    cfg: &mut WallpaperConfig,
    secret_origins: &mut GuiSecretOrigins,
    has_real_monitors: &mut bool,
    edits: &StartupUserEdits,
    env: &AppEnv,
) -> bool {
    if snapshot.generation <= *applied_generation {
        return false;
    }
    *applied_generation = snapshot.generation;
    *cfg = snapshot.pruned_cfg;

    // Preserve already-uploaded GPU thumbnail slots & fade alpha across hydration swap.
    let existing_thumbs: HashMap<AssetId, (u32, u32, f32)> = state
        .items
        .iter()
        .filter(|it| it.thumb_image_id > 0 || it.lqip_image_id > 0)
        .map(|it| (it.id, (it.thumb_image_id, it.lqip_image_id, it.sharp_alpha)))
        .collect();

    // Preserve any user-imported local items or already-loaded remote items added after Frame 0.
    let mut extra_items: Vec<(LibraryItem, LibrarySource)> = Vec::new();
    let snapshot_targets: HashSet<String> = snapshot
        .sources
        .values()
        .filter(|s| !s.target.is_empty())
        .map(|s| ascii_lower(&s.target))
        .collect();
    for it in state.items.drain(..) {
        if snapshot.sources.contains_key(&it.id) {
            continue;
        }
        if matches!(
            it.source,
            ItemSource::Local
                | ItemSource::Wallhaven
                | ItemSource::PolyHaven
                | ItemSource::Space
                | ItemSource::Konachan
                | ItemSource::AlphaCoders
        ) && let Some(src) = sources_by_id.remove(&it.id)
        {
            if !src.target.is_empty() && snapshot_targets.contains(&ascii_lower(&src.target)) {
                continue;
            }
            extra_items.push((it, src));
        }
    }

    let mut merged_items = snapshot.items;
    let mut merged_sources = snapshot.sources;
    for (it, src) in extra_items {
        merged_sources.insert(it.id, src);
        merged_items.push(it);
    }
    for it in &mut merged_items {
        if let Some(&(tid, lqid, alpha)) = existing_thumbs.get(&it.id) {
            it.thumb_image_id = tid;
            it.lqip_image_id = lqid;
            it.sharp_alpha = alpha;
        }
    }

    state.items = merged_items;
    *sources_by_id = merged_sources;
    *v2_ctx = snapshot.v2_ctx;
    *item_idx_by_id = rebuild_item_index_map(&state.items);

    if !edits.touched_selection
        && let Some(pref) = snapshot.preferred_active_asset_id
        && let Some(&idx) = item_idx_by_id.get(&pref)
    {
        state.selected_idx = idx;
        state.selected_asset_id = Some(pref);
    } else {
        state.reconcile_selection();
    }

    let _ = apply_monitor_snapshot(
        state,
        has_real_monitors,
        &snapshot.monitors,
        &cfg.display_id,
        edits.touched_display,
    );

    if !edits.touched_autostart {
        state.autostart_supported = snapshot.autostart_supported;
        state.autostart_enabled = snapshot.autostart_enabled;
    }

    if !edits.touched_depth {
        state.depth_model_state = snapshot.depth_model_state;
    }
    if !edits.touched_wh_key {
        state.wh_api_key_input = snapshot.wh_key.unwrap_or_default();
        secret_origins.wallhaven = snapshot.wh_key_origin;
    }
    if !edits.touched_ac_key {
        state.ac_api_key_input = snapshot.ac_key.unwrap_or_default();
        secret_origins.alphacoders = snapshot.ac_key_origin;
    }
    if !edits.touched_konachan {
        secret_origins.konachan_persist = cfg.konachan_enabled;
    }

    state.mark_library_dirty();
    state.sync_layout();
    refresh_saved_items(state, sources_by_id, cfg, env, None);
    true
}

/// One-shot Stage-2 startup hydration background worker (`O2.1`).
struct StartupHydrationWorker {
    rx: Receiver<HydrationSnapshot>,
    done: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl StartupHydrationWorker {
    fn spawn(generation: u64, ga: GuiArgs, env: AppEnv, wake: Arc<WakeSignal>) -> Self {
        let (tx, rx) = mpsc::channel::<HydrationSnapshot>();
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let done_bg = Arc::clone(&done);
        let handle = match thread::Builder::new()
            .name("rastra-startup-hydrate".to_string())
            .spawn(move || {
                let _guard = DaemonIpcDoneGuard(done_bg);
                let host = LiveHost;
                let snap = build_hydration_snapshot(generation, &ga, &env, &host);
                if tx.send(snap).is_ok() {
                    wake.notify();
                }
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn startup hydration worker: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };
        Self { rx, done, handle }
    }

    fn poll(&mut self) -> Option<HydrationSnapshot> {
        let mut latest = None;
        while let Ok(snap) = self.rx.try_recv() {
            latest = Some(snap);
        }
        if latest.is_some()
            && let Some(h) = self.handle.take()
            && h.is_finished()
            && h.join().is_err()
        {
            eprintln!("rastra: startup hydration worker panicked");
        }
        latest
    }
}

impl Drop for StartupHydrationWorker {
    fn drop(&mut self) {
        let Some(h) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut left = Duration::from_millis(200);
            let mut ok = *finished;
            while !ok && !left.is_zero() {
                let t0 = Instant::now();
                match self.done.1.wait_timeout(finished, left) {
                    Ok((next, _)) => {
                        finished = next;
                        ok = *finished;
                        left = left.saturating_sub(t0.elapsed());
                    }
                    Err(_) => break,
                }
            }
            ok
        } else {
            false
        };
        if exited {
            if h.join().is_err() {
                eprintln!("rastra: daemon IPC worker panicked on shutdown");
            }
        } else {
            drop(h);
        }
    }
}

#[derive(Default)]
struct MonitorProbeState {
    pending_gen: Option<u64>,
    shutdown: bool,
}

/// Non-blocking background monitor enumeration worker for instant `DISPLAYS` navigation (`O2.3`).
struct MonitorProbeWorker {
    latest_gen: Arc<AtomicU64>,
    shared: Arc<(Mutex<MonitorProbeState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    rx: Receiver<(u64, Vec<MonitorInfo>)>,
    handle: Option<JoinHandle<()>>,
}

impl MonitorProbeWorker {
    fn spawn(wake: Arc<WakeSignal>) -> Self {
        let latest_gen = Arc::new(AtomicU64::new(0));
        let shared = Arc::new((Mutex::new(MonitorProbeState::default()), Condvar::new()));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<(u64, Vec<MonitorInfo>)>();

        let gen_bg = Arc::clone(&latest_gen);
        let sh_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let handle = match thread::Builder::new()
            .name("rastra-monitor-probe".to_string())
            .spawn(move || {
                let _guard = DaemonIpcDoneGuard(done_bg);
                let host = LiveHost;
                loop {
                    let req_gen = {
                        let (lock, cv) = &*sh_bg;
                        let Ok(mut st) = lock.lock() else {
                            return;
                        };
                        while st.pending_gen.is_none() && !st.shutdown {
                            let Ok((next, _)) = cv.wait_timeout(st, Duration::from_millis(250))
                            else {
                                return;
                            };
                            st = next;
                        }
                        if st.shutdown {
                            return;
                        }
                        let Some(g) = st.pending_gen.take() else {
                            continue;
                        };
                        g
                    };
                    let mons = host.list_monitors();
                    if gen_bg.load(Ordering::SeqCst) == req_gen {
                        if tx.send((req_gen, mons)).is_err() {
                            return;
                        }
                        wake.notify();
                    }
                }
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn monitor probe worker: {e}");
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

    fn request_refresh(&self) -> u64 {
        let next_gen = self.latest_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending_gen = Some(next_gen);
            self.shared.1.notify_one();
        }
        next_gen
    }

    fn poll_latest(&self) -> Option<Vec<MonitorInfo>> {
        let cur = self.latest_gen.load(Ordering::SeqCst);
        let mut latest = None;
        while let Ok((g, mons)) = self.rx.try_recv() {
            if g == cur {
                latest = Some(mons);
            }
        }
        latest
    }
}

impl Drop for MonitorProbeWorker {
    fn drop(&mut self) {
        self.latest_gen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut st) = self.shared.0.lock() {
            st.shutdown = true;
            st.pending_gen = None;
            self.shared.1.notify_all();
        }
        let Some(h) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut left = Duration::from_millis(200);
            let mut ok = *finished;
            while !ok && !left.is_zero() {
                let t0 = Instant::now();
                match self.done.1.wait_timeout(finished, left) {
                    Ok((next, _)) => {
                        finished = next;
                        ok = *finished;
                        left = left.saturating_sub(t0.elapsed());
                    }
                    Err(_) => break,
                }
            }
            ok
        } else {
            false
        };
        if exited {
            if h.join().is_err() {
                eprintln!("rastra: daemon IPC worker panicked on shutdown");
            }
        } else {
            drop(h);
        }
    }
}

/// Debounce ceiling for unchanged-state inspection snapshots (`RASTRA_UI_TEST_INSPECT_FILE`).
const UI_INSPECT_DEBOUNCE: Duration = Duration::from_millis(50);

/// Opt-in, test-only deterministic live GUI state & hit-region inspector (`RASTRA_UI_TEST_INSPECT_FILE`).
///
/// 100% no-op when the env var is unset. Writes compact JSON atomically (temp sibling + replace)
/// after `Present`, flushing immediately on any semantic state or hit-rect change and debouncing
/// pure idle/animation ticks to keep disk I/O negligible. Never serializes API keys or secrets.
struct UiTestInspector {
    path: PathBuf,
    seq: u64,
    last_write_at: Option<Instant>,
    last_state_sig: u64,
    last_error_msg: Option<String>,
}

fn round2_finite(v: f32) -> f64 {
    if v.is_finite() {
        ((v as f64) * 100.0).round() / 100.0
    } else {
        0.0
    }
}

fn round3_finite(v: f32) -> f64 {
    if v.is_finite() {
        ((v as f64) * 1000.0).round() / 1000.0
    } else {
        1.0
    }
}

fn gui_view_inspect_name(v: GuiView) -> &'static str {
    match v {
        GuiView::Library => "library",
        GuiView::Studio => "studio",
        GuiView::Displays => "displays",
    }
}

fn filter_tab_inspect_name(f: FilterTab) -> &'static str {
    match f {
        FilterTab::All => "all",
        FilterTab::Curated => "curated",
        FilterTab::Wallhaven => "wallhaven",
        FilterTab::Space => "space",
        FilterTab::Konachan => "konachan",
        FilterTab::AlphaCoders => "alphacoders",
        FilterTab::Shaders => "shaders",
    }
}

fn content_purity_inspect_name(p: ContentPurity) -> &'static str {
    match p {
        ContentPurity::Sfw => "sfw",
        ContentPurity::Sketchy => "sketchy",
        ContentPurity::Nsfw => "nsfw",
    }
}

fn res_filter_inspect_name(r: ResolutionFilter) -> &'static str {
    match r {
        ResolutionFilter::Any => "any",
        ResolutionFilter::Fhd1080p => "1080p",
        ResolutionFilter::Qhd2k => "2k",
        ResolutionFilter::Uhd4k => "4k",
    }
}

fn aspect_filter_inspect_name(a: AspectFilter) -> &'static str {
    match a {
        AspectFilter::Any => "any",
        AspectFilter::Ratio16x9 => "16x9",
        AspectFilter::Ratio16x10 => "16x10",
        AspectFilter::Ratio21x9 => "21x9",
    }
}

fn kind_filter_inspect_name(k: KindFilter) -> &'static str {
    match k {
        KindFilter::All => "all",
        KindFilter::Images => "images",
        KindFilter::Video => "video",
        KindFilter::Scenes => "scenes",
    }
}

fn wh_category_inspect_name(c: WallhavenCategory) -> &'static str {
    match c {
        WallhavenCategory::All => "all",
        WallhavenCategory::General => "general",
        WallhavenCategory::Anime => "anime",
        WallhavenCategory::People => "people",
    }
}

fn hit_action_inspect_name(action: HitAction) -> String {
    if action.is_blocker() {
        return "Block".to_string();
    }
    if let Some(ext) = action.extended() {
        return match ext {
            ExtendedHitAction::ToggleWallhavenKeyEdit => "ToggleWallhavenKeyEdit".to_string(),
            ExtendedHitAction::ClearWallhavenKey => "ClearWallhavenKey".to_string(),
            ExtendedHitAction::ToggleDepthAi => "ToggleDepthAi".to_string(),
            ExtendedHitAction::InstallDepthModel => "InstallDepthModel".to_string(),
            ExtendedHitAction::ToggleKonachanEnabled => "ToggleKonachanEnabled".to_string(),
            ExtendedHitAction::ToggleAlphaCodersKeyEdit => "ToggleAlphaCodersKeyEdit".to_string(),
            ExtendedHitAction::ClearAlphaCodersKey => "ClearAlphaCodersKey".to_string(),
            ExtendedHitAction::FocusAlphaCodersKey => "FocusAlphaCodersKey".to_string(),
            ExtendedHitAction::FocusWallhavenKey => "FocusWallhavenKey".to_string(),
            ExtendedHitAction::SelectLiveFx(c) => format!("SelectLiveFx:{c}"),
            ExtendedHitAction::SetWallhavenSorting(c) => format!("SetWallhavenSorting:{c}"),
            ExtendedHitAction::SetWallhavenTopRange(c) => format!("SetWallhavenTopRange:{c}"),
            ExtendedHitAction::SetWallhavenTopic(c) => format!("SetWallhavenTopic:{c}"),
            ExtendedHitAction::SetContentPurity(c) => format!("SetContentPurity:{c}"),
            ExtendedHitAction::SetNsfwOnly(on) => format!("SetNsfwOnly:{on}"),
            ExtendedHitAction::SetColorFilter(None) => "SetColorFilter:none".to_string(),
            ExtendedHitAction::SetColorFilter(Some(rgb)) => format!("SetColorFilter:{rgb:06x}"),
        };
    }
    match action {
        HitAction::TabLibrary => "TabLibrary".to_string(),
        HitAction::TabStudio => "TabStudio".to_string(),
        HitAction::TabDisplays => "TabDisplays".to_string(),
        HitAction::TogglePause => "TogglePause".to_string(),
        HitAction::Apply => "Apply".to_string(),
        HitAction::ThemeSwatch(i) => format!("ThemeSwatch:{i}"),
        HitAction::SelectItem(i) => format!("SelectItem:{i}"),
        HitAction::ApplyItem(i) => format!("ApplyItem:{i}"),
        HitAction::OpenItemStudio(i) => format!("OpenItemStudio:{i}"),
        HitAction::SelectAsset(id) => format!("SelectAsset:{id:016x}"),
        HitAction::ApplyAsset(id) => format!("ApplyAsset:{id:016x}"),
        HitAction::OpenAssetStudio(id) => format!("OpenAssetStudio:{id:016x}"),
        HitAction::ToggleStudioDrawer => "ToggleStudioDrawer".to_string(),
        HitAction::SelectSavedAsset(id) => format!("SelectSavedAsset:{id:016x}"),
        HitAction::ApplySavedAsset(id) => format!("ApplySavedAsset:{id:016x}"),
        HitAction::SetFxMode(c) => format!("SetFxMode:{c}"),
        HitAction::SetFxCategory(c) => format!("SetFxCategory:{c}"),
        HitAction::SelectStudioFx(c) => format!("SelectStudioFx:{c}"),
        HitAction::SetFxPalette(c) => format!("SetFxPalette:{c}"),
        HitAction::SetFxBayer(c) => format!("SetFxBayer:{c}"),
        HitAction::TogglePostCrt => "TogglePostCrt".to_string(),
        HitAction::TogglePostChroma => "TogglePostChroma".to_string(),
        HitAction::TogglePostGrain => "TogglePostGrain".to_string(),
        HitAction::ToggleSplit => "ToggleSplit".to_string(),
        HitAction::DismissStatus => "DismissStatus".to_string(),
        HitAction::DragScale => "DragScale".to_string(),
        HitAction::DragDensity => "DragDensity".to_string(),
        HitAction::DragSpeed => "DragSpeed".to_string(),
        HitAction::DragGrain => "DragGrain".to_string(),
        HitAction::DragCrt => "DragCrt".to_string(),
        HitAction::DragChroma => "DragChroma".to_string(),
        HitAction::DragSplitWipe => "DragSplitWipe".to_string(),
        HitAction::ToggleFxMotion => "ToggleFxMotion".to_string(),
        HitAction::DragFxMotion => "DragFxMotion".to_string(),
        HitAction::DragFxParam(i) => format!("DragFxParam:{i}"),
        HitAction::DragFxChipScroll => "DragFxChipScroll".to_string(),
        HitAction::FocusFxSearch => "FocusFxSearch".to_string(),
        HitAction::ClearFxSearch => "ClearFxSearch".to_string(),
        HitAction::SetFilter(c) => format!("SetFilter:{c}"),
        HitAction::ToggleFilters => "ToggleFilters".to_string(),
        HitAction::SetResolutionFilter(c) => format!("SetResolutionFilter:{c}"),
        HitAction::SetAspectFilter(c) => format!("SetAspectFilter:{c}"),
        HitAction::SetKindFilter(c) => format!("SetKindFilter:{c}"),
        HitAction::SetWallhavenEnabled(on) => format!("SetWallhavenEnabled:{on}"),
        HitAction::SetWallhavenCategory(c) => format!("SetWallhavenCategory:{c}"),
        HitAction::EnableWallhaven => "EnableWallhaven".to_string(),
        HitAction::ResetFilters => "ResetFilters".to_string(),
        HitAction::ToggleSearch => "ToggleSearch".to_string(),
        HitAction::ToggleImport => "ToggleImport".to_string(),
        HitAction::FocusSearch => "FocusSearch".to_string(),
        HitAction::FocusImport => "FocusImport".to_string(),
        HitAction::SelectMonitor(i) => format!("SelectMonitor:{i}"),
        HitAction::TargetAll => "TargetAll".to_string(),
        HitAction::SetFit(c) => format!("SetFit:{c}"),
        HitAction::SetRenderScale(c) => format!("SetRenderScale:{c}"),
        HitAction::SetFps(f) => format!("SetFps:{f}"),
        HitAction::TogglePauseFs => "TogglePauseFs".to_string(),
        HitAction::TogglePauseBat => "TogglePauseBat".to_string(),
        HitAction::SetAutoAdapt(on) => format!("SetAutoAdapt:{on}"),
    }
}

fn active_drag_inspect_name(d: ActiveDrag) -> &'static str {
    match d {
        ActiveDrag::None => "none",
        ActiveDrag::Scale => "scale",
        ActiveDrag::Density => "density",
        ActiveDrag::Speed => "speed",
        ActiveDrag::Grain => "grain",
        ActiveDrag::Crt => "crt",
        ActiveDrag::Chroma => "chroma",
        ActiveDrag::SplitWipe => "split_wipe",
        ActiveDrag::FxMotion => "fx_motion",
        ActiveDrag::FxParam(0) => "fx_param_0",
        ActiveDrag::FxParam(1) => "fx_param_1",
        ActiveDrag::FxParam(_) => "fx_param_2",
        ActiveDrag::FxChipScroll => "fx_chip_scroll",
    }
}

fn depth_model_state_inspect_name(s: bp_ui::state::DepthModelUiState) -> String {
    match s {
        bp_ui::state::DepthModelUiState::NotInstalled => "not_installed".to_string(),
        bp_ui::state::DepthModelUiState::Downloading(pct) => format!("downloading:{pct}"),
        bp_ui::state::DepthModelUiState::Ready => "ready".to_string(),
        bp_ui::state::DepthModelUiState::Error => "error".to_string(),
    }
}

fn ui_inspect_state_sig(state: &GuiState, preview_pending: bool, hits: &[HitRegion]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut h = DefaultHasher::new();
    (round2_finite(state.viewport_w).to_bits()).hash(&mut h);
    (round2_finite(state.viewport_h).to_bits()).hash(&mut h);
    (round3_finite(state.ui_scale).to_bits()).hash(&mut h);
    gui_view_inspect_name(state.view).hash(&mut h);
    state.theme_id.as_id().hash(&mut h);
    filter_tab_inspect_name(state.filter).hash(&mut h);
    content_purity_inspect_name(state.content_purity).hash(&mut h);
    (state.content_purity == ContentPurity::Nsfw && state.nsfw_only).hash(&mut h);
    state.effective_selected_id().hash(&mut h);
    state.applied_asset_id.hash(&mut h);
    state.applied_dirty.hash(&mut h);
    state.ipc_busy.hash(&mut h);
    preview_pending.hash(&mut h);
    state.studio_drawer_open.hash(&mut h);
    (round2_finite(state.studio_drawer_scroll_y).to_bits()).hash(&mut h);
    (round2_finite(bp_ui::views::studio_drawer_max_scroll_y(state)).to_bits()).hash(&mut h);
    state.fx_state.active_category.label().hash(&mut h);
    (state.fx_state.selected_fx as u8).hash(&mut h);
    state.fx_state.live_fx.map(|id| id as u8).hash(&mut h);
    state.fx_mode.short_label().hash(&mut h);
    state.fx_palette.label().hash(&mut h);
    state.fx_bayer.hash(&mut h);
    state.fx_is_active().hash(&mut h);
    state.fx_is_modified().hash(&mut h);
    (round2_finite(state.fx_scale).to_bits()).hash(&mut h);
    (round2_finite(state.fx_density).to_bits()).hash(&mut h);
    (round2_finite(state.fx_speed).to_bits()).hash(&mut h);
    (round2_finite(state.fx_grain).to_bits()).hash(&mut h);
    (round2_finite(state.fx_state.motion).to_bits()).hash(&mut h);
    (round2_finite(state.fx_state.param_a).to_bits()).hash(&mut h);
    (round2_finite(state.fx_state.param_b).to_bits()).hash(&mut h);
    (round2_finite(state.fx_state.param_c).to_bits()).hash(&mut h);
    state.post_crt.hash(&mut h);
    state.post_chroma.hash(&mut h);
    state.post_grain.hash(&mut h);
    state.split_enabled.hash(&mut h);
    (round3_finite(state.split_pos).to_bits()).hash(&mut h);
    (round3_finite(state.motion.split_pos.value).to_bits()).hash(&mut h);
    active_drag_inspect_name(state.active_drag).hash(&mut h);
    state.depth_ai_enabled.hash(&mut h);
    state.depth_model_state.hash(&mut h);
    (round2_finite(state.fx_state.chip_scroll_y).to_bits()).hash(&mut h);
    (round2_finite(bp_ui::views::fx_chip_max_scroll_y(state)).to_bits()).hash(&mut h);
    state.fx_state.fx_search.hash(&mut h);
    state.fx_state.fx_search_focused.hash(&mut h);
    state.hero_image_id.hash(&mut h);
    state.selected_item_is_shader().hash(&mut h);
    state.filters_open.hash(&mut h);
    state.search_open.hash(&mut h);
    state.import_open.hash(&mut h);
    state.wh_api_key_editing.hash(&mut h);
    state.ac_api_key_editing.hash(&mut h);
    state.has_wallhaven_api_key().hash(&mut h);
    state.has_alphacoders_api_key().hash(&mut h);
    (!state.wh_api_key_draft.trim().is_empty()).hash(&mut h);
    (!state.ac_api_key_draft.trim().is_empty()).hash(&mut h);
    res_filter_inspect_name(state.res_filter).hash(&mut h);
    aspect_filter_inspect_name(state.aspect_filter).hash(&mut h);
    kind_filter_inspect_name(state.kind_filter).hash(&mut h);
    wh_category_inspect_name(state.wallhaven_category).hash(&mut h);
    state.wallhaven_sorting.label().hash(&mut h);
    state.wallhaven_top_range.label().hash(&mut h);
    state.color_filter.hash(&mut h);
    state.konachan_enabled.hash(&mut h);
    state.active_popover_filter_count().hash(&mut h);
    state
        .items
        .iter()
        .filter(|it| it.rating != ContentRating::Sfw)
        .count()
        .hash(&mut h);
    state.query.hash(&mut h);
    state.wallhaven_topic.label().hash(&mut h);
    state.wallhaven_page.hash(&mut h);
    state.wallhaven_loading_more.hash(&mut h);
    state.wallhaven_searching.hash(&mut h);
    (round2_finite(state.scroll_y).to_bits()).hash(&mut h);
    (round2_finite(state.masonry.max_scroll_y()).to_bits()).hash(&mut h);
    state.masonry.item_count().hash(&mut h);
    state.hovered_asset_id.hash(&mut h);
    state.hovered_hit.map(hit_action_inspect_name).hash(&mut h);
    state.auto_adapt.hash(&mut h);
    state.target_display.hash(&mut h);
    state.monitors.len().hash(&mut h);
    ui_fit_to_scale_mode(state.fit_mode).as_str().hash(&mut h);
    (round2_finite(state.render_scale).to_bits()).hash(&mut h);
    state.fps_limit.hash(&mut h);
    state.pause_fullscreen.hash(&mut h);
    state.pause_battery.hash(&mut h);
    state.autostart_supported.hash(&mut h);
    state.autostart_enabled.hash(&mut h);
    state.motion.theme_fade.current().is_dark.hash(&mut h);
    state.daemon_fps.hash(&mut h);
    state.drag_over_window.hash(&mut h);
    state.daemon_running.hash(&mut h);
    state.daemon_paused.hash(&mut h);
    state.daemon_auto_paused.hash(&mut h);
    state.visible_saved_items().len().hash(&mut h);
    state.items.len().hash(&mut h);
    state.status.hash(&mut h);
    state.status_is_visible().hash(&mut h);
    state.status_is_error().hash(&mut h);
    hits.len().hash(&mut h);
    for hr in hits {
        hit_action_inspect_name(hr.action).hash(&mut h);
        (hr.x.round() as i32).hash(&mut h);
        (hr.y.round() as i32).hash(&mut h);
        (hr.w.round() as i32).hash(&mut h);
        (hr.h.round() as i32).hash(&mut h);
    }
    h.finish()
}

fn build_ui_inspect_json(
    frame_id: u64,
    present_id: u64,
    state: &GuiState,
    preview_pending: bool,
    hits: &[HitRegion],
) -> String {
    #[derive(serde::Serialize)]
    struct InspectHit {
        action: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }
    #[derive(serde::Serialize)]
    struct InspectPayload<'a> {
        frame_id: u64,
        present_id: u64,
        viewport_w: f64,
        viewport_h: f64,
        ui_scale: f64,
        view: &'static str,
        theme_id: &'static str,
        filter: &'static str,
        purity: &'static str,
        nsfw_only: bool,
        selected_id: Option<String>,
        applied_id: Option<String>,
        applied_dirty: bool,
        ipc_busy: bool,
        preview_pending: bool,
        studio_drawer_open: bool,
        studio_drawer_scroll_y: f64,
        studio_drawer_max_scroll_y: f64,
        fx_category: &'static str,
        selected_fx: &'static str,
        selected_fx_id: u8,
        live_fx: Option<&'static str>,
        fx_mode: &'static str,
        fx_palette: &'static str,
        fx_bayer: u8,
        fx_param_labels: [&'static str; 3],
        fx_is_active: bool,
        fx_is_modified: bool,
        fx_scale: f64,
        fx_density: f64,
        fx_speed: f64,
        fx_grain: f64,
        fx_motion: f64,
        fx_param_a: f64,
        fx_param_b: f64,
        fx_param_c: f64,
        post_crt: bool,
        post_chroma: bool,
        post_grain: bool,
        split_enabled: bool,
        split_pos: f64,
        split_visual_pos: f64,
        active_drag: &'static str,
        depth_ai_enabled: bool,
        depth_model_state: String,
        studio_max_scroll_y: f64,
        fx_chip_scroll_y: f64,
        fx_chip_max_scroll_y: f64,
        fx_search: &'a str,
        fx_search_focused: bool,
        hero_image_id: u32,
        selected_is_shader: bool,
        filters_open: bool,
        search_open: bool,
        import_open: bool,
        wh_key_editing: bool,
        ac_key_editing: bool,
        has_wallhaven_key: bool,
        has_alphacoders_key: bool,
        wh_key_draft_nonempty: bool,
        ac_key_draft_nonempty: bool,
        res_filter: &'static str,
        aspect_filter: &'static str,
        kind_filter: &'static str,
        wallhaven_category: &'static str,
        wallhaven_sorting: String,
        wallhaven_top_range: String,
        color_filter: Option<String>,
        konachan_enabled: bool,
        active_popover_filter_count: usize,
        non_sfw_items_count: usize,
        query: &'a str,
        wallhaven_topic: &'static str,
        wallhaven_page: u32,
        wallhaven_loading_more: bool,
        wallhaven_searching: bool,
        scroll_y: f64,
        max_scroll_y: f64,
        filtered_count: usize,
        hovered_asset_id: Option<String>,
        hovered_hit: Option<String>,
        auto_adapt: bool,
        target_display: &'a str,
        monitors_count: usize,
        fit_mode: &'static str,
        render_scale: f64,
        fps_limit: u32,
        pause_fullscreen: bool,
        pause_battery: bool,
        autostart_supported: bool,
        autostart_enabled: bool,
        effective_theme_dark: bool,
        daemon_fps: Option<u32>,
        drag_over_window: bool,
        daemon_running: bool,
        daemon_paused: bool,
        daemon_auto_paused: bool,
        saved_count: usize,
        items_count: usize,
        status: &'a str,
        status_visible: bool,
        status_is_error: bool,
        hits: Vec<InspectHit>,
    }

    let hits_json: Vec<InspectHit> = hits
        .iter()
        .map(|hr| InspectHit {
            action: hit_action_inspect_name(hr.action),
            x: round2_finite(hr.x),
            y: round2_finite(hr.y),
            w: round2_finite(hr.w),
            h: round2_finite(hr.h),
        })
        .collect();
    let studio_max_scroll = state
        .items
        .len()
        .saturating_sub(bp_ui::state::STUDIO_INDEX_VISIBLE_ROWS) as f32
        * bp_ui::state::STUDIO_INDEX_ROW_H;
    let payload = InspectPayload {
        frame_id,
        present_id,
        viewport_w: round2_finite(state.viewport_w),
        viewport_h: round2_finite(state.viewport_h),
        ui_scale: round3_finite(state.ui_scale),
        view: gui_view_inspect_name(state.view),
        theme_id: state.theme_id.as_id(),
        filter: filter_tab_inspect_name(state.filter),
        purity: content_purity_inspect_name(state.content_purity),
        nsfw_only: state.content_purity == ContentPurity::Nsfw && state.nsfw_only,
        selected_id: state.effective_selected_id().map(|id| format!("{id:016x}")),
        applied_id: state.applied_asset_id.map(|id| format!("{id:016x}")),
        applied_dirty: state.applied_dirty,
        ipc_busy: state.ipc_busy,
        preview_pending,
        studio_drawer_open: state.studio_drawer_open,
        studio_drawer_scroll_y: round2_finite(state.studio_drawer_scroll_y),
        studio_drawer_max_scroll_y: round2_finite(bp_ui::views::studio_drawer_max_scroll_y(state)),
        fx_category: state.fx_state.active_category.label(),
        selected_fx: bp_ui::studio_fx_desc(state.fx_state.selected_fx).short_label,
        selected_fx_id: state.fx_state.selected_fx as u8,
        live_fx: state
            .fx_state
            .live_fx
            .map(|id| bp_ui::live_fx_desc(id).short_label),
        fx_mode: state.fx_mode.short_label(),
        fx_palette: state.fx_palette.label(),
        fx_bayer: state.fx_bayer,
        fx_param_labels: bp_ui::studio_fx_desc(state.fx_state.selected_fx).param_labels,
        fx_is_active: state.fx_is_active(),
        fx_is_modified: state.fx_is_modified(),
        fx_scale: round2_finite(state.fx_scale),
        fx_density: round2_finite(state.fx_density),
        fx_speed: round2_finite(state.fx_speed),
        fx_grain: round2_finite(state.fx_grain),
        fx_motion: round2_finite(state.fx_state.motion),
        fx_param_a: round2_finite(state.fx_state.param_a),
        fx_param_b: round2_finite(state.fx_state.param_b),
        fx_param_c: round2_finite(state.fx_state.param_c),
        post_crt: state.post_crt,
        post_chroma: state.post_chroma,
        post_grain: state.post_grain,
        split_enabled: state.split_enabled,
        split_pos: round3_finite(state.split_pos),
        split_visual_pos: round3_finite(state.motion.split_pos.value),
        active_drag: active_drag_inspect_name(state.active_drag),
        depth_ai_enabled: state.depth_ai_enabled,
        depth_model_state: depth_model_state_inspect_name(state.depth_model_state),
        studio_max_scroll_y: round2_finite(studio_max_scroll),
        fx_chip_scroll_y: round2_finite(state.fx_state.chip_scroll_y),
        fx_chip_max_scroll_y: round2_finite(bp_ui::views::fx_chip_max_scroll_y(state)),
        fx_search: &state.fx_state.fx_search,
        fx_search_focused: state.fx_state.fx_search_focused,
        hero_image_id: state.hero_image_id,
        selected_is_shader: state.selected_item_is_shader(),
        filters_open: state.filters_open,
        search_open: state.search_open,
        import_open: state.import_open,
        wh_key_editing: state.wh_api_key_editing,
        ac_key_editing: state.ac_api_key_editing,
        has_wallhaven_key: state.has_wallhaven_api_key(),
        has_alphacoders_key: state.has_alphacoders_api_key(),
        wh_key_draft_nonempty: !state.wh_api_key_draft.trim().is_empty(),
        ac_key_draft_nonempty: !state.ac_api_key_draft.trim().is_empty(),
        res_filter: res_filter_inspect_name(state.res_filter),
        aspect_filter: aspect_filter_inspect_name(state.aspect_filter),
        kind_filter: kind_filter_inspect_name(state.kind_filter),
        wallhaven_category: wh_category_inspect_name(state.wallhaven_category),
        wallhaven_sorting: state.wallhaven_sorting.label().to_ascii_lowercase(),
        wallhaven_top_range: state.wallhaven_top_range.label().to_ascii_lowercase(),
        color_filter: state.color_filter.map(|c| format!("{c:06x}")),
        konachan_enabled: state.konachan_enabled,
        active_popover_filter_count: state.active_popover_filter_count(),
        non_sfw_items_count: state
            .items
            .iter()
            .filter(|it| it.rating != ContentRating::Sfw)
            .count(),
        query: &state.query,
        wallhaven_topic: state.wallhaven_topic.label(),
        wallhaven_page: state.wallhaven_page,
        wallhaven_loading_more: state.wallhaven_loading_more,
        wallhaven_searching: state.wallhaven_searching,
        scroll_y: round2_finite(state.scroll_y),
        max_scroll_y: round2_finite(state.masonry.max_scroll_y()),
        filtered_count: state.masonry.item_count(),
        hovered_asset_id: state.hovered_asset_id.map(|id| format!("{id:016x}")),
        hovered_hit: state.hovered_hit.map(hit_action_inspect_name),
        auto_adapt: state.auto_adapt,
        target_display: &state.target_display,
        monitors_count: state.monitors.len(),
        fit_mode: ui_fit_to_scale_mode(state.fit_mode).as_str(),
        render_scale: round2_finite(state.render_scale),
        fps_limit: state.fps_limit,
        pause_fullscreen: state.pause_fullscreen,
        pause_battery: state.pause_battery,
        autostart_supported: state.autostart_supported,
        autostart_enabled: state.autostart_enabled,
        effective_theme_dark: state.motion.theme_fade.current().is_dark,
        daemon_fps: state.daemon_fps,
        drag_over_window: state.drag_over_window,
        daemon_running: state.daemon_running,
        daemon_paused: state.daemon_paused,
        daemon_auto_paused: state.daemon_auto_paused,
        saved_count: state.visible_saved_items().len(),
        items_count: state.items.len(),
        status: &state.status,
        status_visible: state.status_is_visible(),
        status_is_error: state.status_is_error(),
        hits: hits_json,
    };
    serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string())
}

impl UiTestInspector {
    fn from_env() -> Option<Self> {
        let raw = std::env::var_os("RASTRA_UI_TEST_INSPECT_FILE")?;
        if raw.is_empty() || raw.to_string_lossy().trim().is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        if path.file_name().is_none() {
            eprintln!(
                "rastra: ignoring RASTRA_UI_TEST_INSPECT_FILE without file name: {}",
                path.display()
            );
            return None;
        }
        Some(Self::new(path))
    }

    fn new(path: PathBuf) -> Self {
        Self {
            path,
            seq: 0,
            last_write_at: None,
            last_state_sig: 0,
            last_error_msg: None,
        }
    }

    fn log_error_once(&mut self, msg: String) {
        if self.last_error_msg.as_deref() != Some(msg.as_str()) {
            eprintln!("{msg}");
            self.last_error_msg = Some(msg);
        }
    }

    fn cleanup_owned_tmp(&mut self, tmp_path: &Path) {
        if let Err(e) = fs::remove_file(tmp_path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.log_error_once(format!(
                "rastra: ui inspect tmp cleanup failed ({}): {e}",
                tmp_path.display()
            ));
        }
    }

    fn is_transient_rename_err(e: &std::io::Error) -> bool {
        #[cfg(windows)]
        {
            e.kind() == std::io::ErrorKind::PermissionDenied
                || matches!(e.raw_os_error(), Some(5 | 32 | 33))
        }
        #[cfg(not(windows))]
        {
            e.kind() == std::io::ErrorKind::PermissionDenied
        }
    }

    fn on_present(
        &mut self,
        frame_id: u64,
        present_id: u64,
        state: &GuiState,
        preview_pending: bool,
        hits: &[HitRegion],
        now: Instant,
    ) -> bool {
        let sig = ui_inspect_state_sig(state, preview_pending, hits);
        let due = match self.last_write_at {
            None => true,
            Some(prev) => {
                let elapsed = now.duration_since(prev);
                if self.last_error_msg.is_some() {
                    // Rate-limit retries on persistent I/O errors so we never stall every frame.
                    elapsed >= UI_INSPECT_DEBOUNCE
                } else {
                    sig != self.last_state_sig || elapsed >= UI_INSPECT_DEBOUNCE
                }
            }
        };
        if !due {
            return false;
        }
        let Some(file_name_os) = self.path.file_name() else {
            self.last_write_at = Some(now);
            self.log_error_once(format!(
                "rastra: ui inspect path missing file name: {}",
                self.path.display()
            ));
            return false;
        };
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if meta.file_type().is_symlink() || meta.is_dir() => {
                self.last_write_at = Some(now);
                self.log_error_once(format!(
                    "rastra: ui inspect refused non-regular target: {}",
                    self.path.display()
                ));
                return false;
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                self.last_write_at = Some(now);
                self.log_error_once(format!("rastra: ui inspect metadata check failed: {e}"));
                return false;
            }
        }
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = fs::create_dir_all(parent)
        {
            self.last_write_at = Some(now);
            self.log_error_once(format!("rastra: ui inspect mkdir failed: {e}"));
            return false;
        }

        let file_name = file_name_os.to_string_lossy().into_owned();
        let mut created: Option<(PathBuf, fs::File)> = None;
        for _ in 0..16u8 {
            self.seq = self.seq.wrapping_add(1);
            let tmp_name = format!("{file_name}.{}.{}.tmp", std::process::id(), self.seq);
            let candidate = self.path.with_file_name(tmp_name);
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => {
                    created = Some((candidate, f));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.last_write_at = Some(now);
                    self.log_error_once(format!("rastra: ui inspect tmp create failed: {e}"));
                    return false;
                }
            }
        }
        let Some((tmp_path, mut tmp_file)) = created else {
            self.last_write_at = Some(now);
            self.log_error_once("rastra: ui inspect could not allocate unique tmp file".to_string());
            return false;
        };

        let json = build_ui_inspect_json(frame_id, present_id, state, preview_pending, hits);
        if let Err(e) = tmp_file.write_all(json.as_bytes()) {
            drop(tmp_file);
            self.cleanup_owned_tmp(&tmp_path);
            self.last_write_at = Some(now);
            self.log_error_once(format!("rastra: ui inspect tmp write failed: {e}"));
            return false;
        }
        drop(tmp_file);

        let mut last_err = None;
        for attempt in 0..6u8 {
            match fs::rename(&tmp_path, &self.path) {
                Ok(()) => {
                    self.last_write_at = Some(now);
                    self.last_state_sig = sig;
                    self.last_error_msg = None;
                    return true;
                }
                Err(e) if Self::is_transient_rename_err(&e) && attempt < 5 => {
                    last_err = Some(e);
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        self.cleanup_owned_tmp(&tmp_path);
        self.last_write_at = Some(now);
        if let Some(e) = last_err {
            self.log_error_once(format!("rastra: ui inspect atomic replace failed: {e}"));
        }
        false
    }
}

/// Inputs governing event-driven UI loop pacing (`O2.2`: zero fixed 8/16/33 ms post-Present sleeps).
#[derive(Clone, Copy, Debug)]
struct FramePacerInput {
    frame_dirty: bool,
    has_pending_thumb_uploads: bool,
    motion_active: bool,
    fade_active: bool,
    dragging: bool,
    studio_preview_animated: bool,
    daemon_paused: bool,
    studio_next_tick_in: Option<Duration>,
    recent_input: bool,
    workers_active: bool,
    frame_elapsed: Duration,
}

/// Compute the adaptive condvar wait timeout between main-loop iterations (`O2.2`).
///
/// - Returns `None` when another frame or bounded thumbnail upload is immediately due (`0 ms` lag).
/// - Keeps active animations/drags within `<= 2 ms` budget if vsync did not block.
/// - Preserves 30 FPS Studio cadence while keeping input-to-frame latency `< 4..=6 ms` (`< 8 ms` target)
///   and 0% busy-spin CPU in static idle (waking instantaneously on any worker `WakeSignal`).
fn compute_loop_wait(input: FramePacerInput) -> Option<Duration> {
    if input.frame_dirty || input.has_pending_thumb_uploads {
        return None;
    }
    if input.motion_active || input.fade_active || input.dragging {
        let min_step = Duration::from_millis(2);
        return (input.frame_elapsed < min_step).then(|| min_step - input.frame_elapsed);
    }
    if input.studio_preview_animated && !input.daemon_paused {
        let next_tick = input.studio_next_tick_in.unwrap_or(Duration::from_millis(33));
        return Some(next_tick.min(Duration::from_millis(4)));
    }
    if input.recent_input || input.workers_active {
        return Some(Duration::from_millis(2));
    }
    Some(Duration::from_millis(6))
}

fn load_and_prune_gui_config(env: &AppEnv) -> WallpaperConfig {
    let cfg_path = env.config_path();
    let original = match load_config_checked(&cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rastra: cannot read GUI config: {e}");
            return WallpaperConfig::default();
        }
    };
    let mut cfg = original.clone();
    match cfg.prune_missing_local_videos() {
        Ok(removed) if removed > 0 => {
            if let Err(e) = save_config_checked(&cfg_path, &cfg, Some(&original)) {
                eprintln!("rastra: failed to persist pruned local_videos: {e}");
            }
        }
        Ok(_) => {}
        Err(e) => {
            eprintln!("rastra: skipped pruning local_videos: {e}");
        }
    }
    cfg
}

/// Trailing debounce window for coalescing rapid GUI preference changes into a single
/// `config.json` `fsync` (`D03-P1-18`).
const CONFIG_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

/// Coalesces rapid GUI setting changes (sliders) into a single trailing `fsync` while flushing
/// immediately on discrete Displays/Theme toggles, `APPLY`, API-key commit, and exit (`D03-P1-18`).
struct DebouncedConfigSaver {
    dirty_since: Option<Instant>,
    /// Prevent pre-hydration saves from clobbering a persisted `display_id` with Stage-1 `"all"`.
    persist_display_id: bool,
    /// Prevent CLI `--theme` preview override from silently overwriting persisted `theme_id`.
    persist_theme_id: bool,
}

impl Default for DebouncedConfigSaver {
    fn default() -> Self {
        Self {
            dirty_since: None,
            persist_display_id: true,
            persist_theme_id: true,
        }
    }
}

impl DebouncedConfigSaver {
    fn for_live_session(persist_theme_id: bool) -> Self {
        Self {
            dirty_since: None,
            persist_display_id: false,
            persist_theme_id,
        }
    }

    fn mark_dirty(&mut self, now: Instant) {
        self.dirty_since = Some(now);
    }

    fn is_dirty(&self) -> bool {
        self.dirty_since.is_some()
    }

    fn should_flush(&self, now: Instant) -> bool {
        self.dirty_since
            .is_some_and(|t| now.saturating_duration_since(t) >= CONFIG_SAVE_DEBOUNCE)
    }

    fn flush_if_due(
        &mut self,
        now: Instant,
        state: &GuiState,
        base_fx: &PersistedFxConfig,
        fx_touched: bool,
        origins: GuiSecretOrigins,
        env: &AppEnv,
    ) -> Result<bool, String> {
        if !self.should_flush(now) {
            return Ok(false);
        }
        self.flush_now(state, base_fx, fx_touched, None, origins, env)?;
        Ok(true)
    }

    fn flush_if_dirty(
        &mut self,
        state: &GuiState,
        base_fx: &PersistedFxConfig,
        fx_touched: bool,
        origins: GuiSecretOrigins,
        env: &AppEnv,
    ) -> Result<bool, String> {
        if !self.is_dirty() {
            return Ok(false);
        }
        self.flush_now(state, base_fx, fx_touched, None, origins, env)?;
        Ok(true)
    }

    fn flush_now(
        &mut self,
        state: &GuiState,
        base_fx: &PersistedFxConfig,
        fx_touched: bool,
        target: Option<&str>,
        origins: GuiSecretOrigins,
        env: &AppEnv,
    ) -> Result<(), String> {
        let res = persist_gui_config_scoped(
            state,
            base_fx,
            fx_touched,
            target,
            origins,
            env,
            self.persist_display_id,
            self.persist_theme_id,
        );
        if res.is_ok() {
            self.dirty_since = None;
        }
        res
    }
}

fn should_apply_depth_outcome(state: &GuiState, asset_id: AssetId) -> bool {
    state.depth_ai_enabled && state.effective_selected_id() == Some(asset_id)
}

fn handle_toggle_depth_ai(
    state: &mut GuiState,
    master_resolver: &mut MasterResolver,
    preview_engine: &mut StudioPreviewEngine,
    pres: &mut Presenter,
) {
    if state.selected_item_is_shader() {
        state.depth_ai_enabled = false;
        master_resolver.cancel_depth();
        if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
            eprintln!("rastra: clear depth texture failed (code {rc})");
        }
        preview_engine.set_uploaded_depth(None);
        state.set_status_info("3D DEPTH PARALLAX REQUIRES A PHOTO WALLPAPER".to_string());
        return;
    }
    state.toggle_depth_ai();
    if !state.depth_ai_enabled {
        master_resolver.cancel_depth();
        if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
            eprintln!("rastra: clear depth texture failed (code {rc})");
        }
        preview_engine.set_uploaded_depth(None);
        state.set_status_info("3D DEPTH PARALLAX: OFF".to_string());
    } else {
        state.set_status_info("3D DEPTH PARALLAX: ON".to_string());
    }
}

/// Cancel stale background Studio jobs and free the previous wallpaper's GPU depth texture
/// whenever selection changes (keyboard Up/Down, Swiss Index click, or Library open).
fn cancel_studio_selection_jobs(
    master_resolver: &mut MasterResolver,
    preview_engine: &mut StudioPreviewEngine,
    pres: &mut Presenter,
    next_asset: Option<AssetId>,
) {
    master_resolver.cancel_master();
    master_resolver.cancel_shader();
    master_resolver.cancel_depth();
    if preview_engine.uploaded_depth_asset() != next_asset {
        if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
            eprintln!("rastra: clear stale depth texture failed (code {rc})");
        }
        preview_engine.set_uploaded_depth(None);
    }
}

#[allow(dead_code)]
fn persist_gui_config(
    state: &GuiState,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
    target: Option<&str>,
    origins: GuiSecretOrigins,
    env: &AppEnv,
) -> Result<(), String> {
    persist_gui_config_scoped(state, base_fx, fx_touched, target, origins, env, true, true)
}

#[allow(clippy::too_many_arguments)]
fn persist_gui_config_scoped(
    state: &GuiState,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
    target: Option<&str>,
    origins: GuiSecretOrigins,
    env: &AppEnv,
    persist_display_id: bool,
    persist_theme_id: bool,
) -> Result<(), String> {
    let cfg_path = env.config_path();
    for attempt in 0..2 {
        let original = load_config_checked(&cfg_path).map_err(|e| {
            eprintln!("rastra: GUI config read failed before save: {e}");
            e.to_string()
        })?;
        let mut cfg = original.clone();
        if let Some(t) = target {
            cfg.active_id = t.to_string();
        }
        if persist_display_id {
            cfg.display_id = state.target_display.clone();
        }
        cfg.scale_mode = ui_fit_to_scale_mode(state.fit_mode);
        cfg.fps_limit = clamp_fps(state.fps_limit as i32);
        cfg.render_scale = clamp_render_scale(state.render_scale);
        cfg.shader_speed = clamp_shader_speed(state.fx_speed);
        cfg.pause_on_fullscreen = state.pause_fullscreen;
        cfg.pause_on_battery = state.pause_battery;
        if persist_theme_id {
            cfg.theme_id = state.theme_id.as_id().to_string();
        }
        cfg.theme_auto_adapt = state.auto_adapt;
        if origins.konachan_persist {
            cfg.konachan_enabled = state.konachan_enabled;
        }
        // Never copy env-var or `*.key` secrets into `config.json` on unrelated saves (`D03-P1-05`).
        if matches!(
            origins.wallhaven,
            WallhavenKeyOrigin::Config | WallhavenKeyOrigin::UserEdited
        ) {
            cfg.wallhaven_api_key = RedactedSecret(state.wh_api_key_input.trim().to_string());
        }
        if matches!(
            origins.alphacoders,
            WallhavenKeyOrigin::Config | WallhavenKeyOrigin::UserEdited
        ) {
            cfg.alphacoders_api_key = RedactedSecret(state.ac_api_key_input.trim().to_string());
        }
        let fx_v2 = build_studio_fx_v2(state, base_fx, fx_touched);
        cfg.fx = PersistedFxConfig::from(&fx_v2);
        match save_config_checked(&cfg_path, &cfg, Some(&original)) {
            Ok(()) => return Ok(()),
            Err(e) if attempt == 0 && e.to_string().to_ascii_lowercase().contains("changed") => {
                continue;
            }
            Err(e) => {
                eprintln!("rastra: GUI config save failed: {e}");
                return Err(e.to_string());
            }
        }
    }
    Err("CONFIG SAVE CONFLICT".to_string())
}

fn flush_config_or_toast(
    config_saver: &mut DebouncedConfigSaver,
    state: &mut GuiState,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
    target: Option<&str>,
    origins: GuiSecretOrigins,
    env: &AppEnv,
) -> bool {
    match config_saver.flush_now(state, base_fx, fx_touched, target, origins, env) {
        Ok(()) => true,
        Err(e) => {
            // Clear dirty after surfacing error toast so read-only FS errors don't spam every tick.
            config_saver.dirty_since = None;
            state.set_status_error(format!("SETTINGS SAVE FAILED: {e}"));
            false
        }
    }
}

fn push_live_daemon_params(daemon_ipc: &DaemonIpcWorker, state: &GuiState) {
    if state.daemon_running {
        daemon_ipc.request_update_params(
            clamp_fps(state.fps_limit as i32),
            clamp_render_scale(state.render_scale),
            ui_fit_to_scale_mode(state.fit_mode).as_str(),
            state.pause_fullscreen,
            state.pause_battery,
        );
    }
}

fn active_desktop_asset_id(
    state: &GuiState,
    cfg: &WallpaperConfig,
    sources_by_id: &HashMap<AssetId, LibrarySource>,
) -> Option<AssetId> {
    if let Some(aid) = state.applied_asset_id
        && sources_by_id.contains_key(&aid)
    {
        return Some(aid);
    }
    let active_low = ascii_lower(cfg.active_id.trim());
    if active_low.is_empty() {
        return None;
    }
    state.items.iter().find_map(|it| {
        sources_by_id
            .get(&it.id)
            .filter(|s| !s.target.is_empty() && ascii_lower(&s.target) == active_low)
            .map(|_| it.id)
    })
}

#[allow(clippy::too_many_arguments)]
fn submit_apply_async(
    state: &mut GuiState,
    apply_worker: &ApplyWorker,
    sources_by_id: &HashMap<AssetId, LibrarySource>,
    v2_ctx: &Option<CatalogV2Context>,
    item_idx_by_id: &HashMap<AssetId, usize>,
    asset_id: AssetId,
    base_cfg: &WallpaperConfig,
    fx_touched: bool,
    socket_path: &str,
    env: &AppEnv,
    active_pinned_catalog_id: Option<&str>,
    has_real_monitors: bool,
) -> bool {
    let Some(src) = sources_by_id.get(&asset_id) else {
        return false;
    };
    let title = item_idx_by_id
        .get(&asset_id)
        .and_then(|&idx| state.items.get(idx))
        .map(|it| it.title.clone())
        .or_else(|| {
            state
                .saved_items
                .iter()
                .find(|sv| sv.id == asset_id)
                .map(|sv| sv.title.clone())
        });
    let Some(title) = title else {
        return false;
    };
    let source = if let Some(entry) = &src.catalog_v1 {
        state.set_status_busy(format!("DOWNLOADING {title}..."), Some(StatusTag::Applying));
        ApplyTargetSource::CatalogV1(entry.clone())
    } else if let Some(v2_ref) = &src.catalog_v2 {
        let Some(ctx) = v2_ctx else {
            set_human_error(state, "CATALOG V2 CONTEXT UNAVAILABLE");
            return false;
        };
        state.set_status_busy(format!("DOWNLOADING {title}..."), Some(StatusTag::Applying));
        ApplyTargetSource::CatalogV2 {
            bucket_root: ctx.bucket_root.clone(),
            local_v2_dir: ctx.local_v2_dir.clone(),
            manifest: Arc::clone(&ctx.manifest),
            entry_id: v2_ref.entry_id.clone(),
            title: v2_ref.title.clone(),
            source: v2_ref.source.clone(),
            license: v2_ref.license.clone(),
            width: v2_ref.width,
            height: v2_ref.height,
            luma: v2_ref.luma,
            shard_id: v2_ref.shard_id,
            detail_index: v2_ref.detail_index,
        }
    } else if let Some((id, master_url)) = &src.wallhaven_item {
        state.set_status_busy(format!("DOWNLOADING {title}..."), Some(StatusTag::Applying));
        ApplyTargetSource::Wallhaven {
            id: id.clone(),
            master_url: master_url.clone(),
        }
    } else if let Some((id, master_url)) = &src.extra_source_item {
        state.set_status_busy(format!("DOWNLOADING {title}..."), Some(StatusTag::Applying));
        ApplyTargetSource::ExtraSource {
            id: id.clone(),
            master_url: master_url.clone(),
        }
    } else {
        state.set_status_busy(format!("APPLYING {title}..."), Some(StatusTag::Applying));
        ApplyTargetSource::Local(src.target.clone())
    };

    state.ipc_busy = true;
    let fx = build_studio_fx_v2(state, &base_cfg.fx, fx_touched);
    let safe_display =
        sanitize_production_display_id(&state.target_display, &state.monitors, has_real_monitors);
    apply_worker.submit(ApplyJob {
        generation: 0,
        asset_id,
        title,
        source,
        display_id: safe_display,
        scale_mode: ui_fit_to_scale_mode(state.fit_mode),
        fps_limit: clamp_fps(state.fps_limit as i32),
        render_scale: state.render_scale,
        shader_speed: state.fx_speed,
        volume: base_cfg.volume,
        muted: base_cfg.muted,
        pause_fullscreen: state.pause_fullscreen,
        pause_battery: state.pause_battery,
        fx,
        socket_path: socket_path.to_string(),
        env: env.clone(),
        prev_pinned_catalog_id: active_pinned_catalog_id.map(str::to_string),
    });
    true
}

fn replace_wallhaven_items(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    cards: Vec<VerifiedWallhavenCard>,
    results_query: Option<String>,
) {
    // Remove previous Wallhaven items cleanly before inserting the fresh verified batch.
    let old_ids: Vec<AssetId> = state
        .items
        .iter()
        .filter(|it| {
            it.source == ItemSource::Wallhaven
                && sources_by_id
                    .get(&it.id)
                    .is_some_and(|s| s.wallhaven_item.is_some())
        })
        .map(|it| it.id)
        .collect();
    let old_set: HashSet<AssetId> = old_ids.iter().copied().collect();
    for old_id in old_ids {
        sources_by_id.remove(&old_id);
    }
    state.items.retain(|it| !old_set.contains(&it.id));
    state.wallhaven_results_query = results_query;
    append_wallhaven_items(state, sources_by_id, item_idx_by_id, cards, None);
}

/// Append a subsequent Wallhaven infinite-scroll page with Wallhaven-ID deduplication while
/// preserving `scroll_y`, selection, and resident thumbnail GPU slots.
fn append_wallhaven_items(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    cards: Vec<VerifiedWallhavenCard>,
    results_query: Option<String>,
) -> usize {
    if let Some(rq) = results_query {
        state.wallhaven_results_query = Some(rq);
    }
    let mut existing_wh_ids: HashSet<String> = sources_by_id
        .values()
        .filter_map(|s| s.wallhaven_item.as_ref().map(|(id, _)| id.clone()))
        .collect();
    let mut used_ids: HashSet<AssetId> = state.items.iter().map(|it| it.id).collect();
    let mut added = 0usize;

    let only_nsfw = state.content_purity == ContentPurity::Nsfw && state.nsfw_only;
    let wh_allowed = if state.content_purity == ContentPurity::Nsfw && !state.has_wallhaven_api_key()
    {
        ContentPurity::Sketchy
    } else {
        state.content_purity
    };
    for card in cards {
        let rating = ContentRating::from(card.item.rating);
        if !wh_allowed.allows(rating) || (only_nsfw && rating != ContentRating::Nsfw) {
            continue;
        }
        if !existing_wh_ids.insert(card.item.id.clone()) {
            continue;
        }
        let ratio = if card.item.width > 0 && card.item.height > 0 {
            (card.item.height as f32 / card.item.width as f32).clamp(0.58, 1.28)
        } else {
            0.78
        };
        let id = unique_asset_id(&format!("wh:{}", card.item.id), &mut used_ids);
        let variant = state.items.len();
        state.items.push(LibraryItem {
            id,
            title: card.item.title.to_ascii_uppercase(),
            kind: ItemKind::Image,
            source: ItemSource::Wallhaven,
            rating,
            width: card.item.width,
            height: card.item.height,
            tags: card.tags,
            category: Some(card.category),
            luma: None,
            colors: card.colors,
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratio,
        });
        sources_by_id.insert(
            id,
            LibrarySource {
                target: card.item.master_url.clone(),
                local_image: None,
                cached_object_path: None,
                thumb_url: Some(card.item.thumb_url),
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: Some((card.item.id, card.item.master_url)),
                extra_source_item: None,
                fallback_variant: variant,
            },
        );
        added += 1;
    }
    *item_idx_by_id = rebuild_item_index_map(&state.items);
    if state.selected_idx >= state.items.len() {
        state.selected_idx = 0;
        state.selected_asset_id = state.items.first().map(|it| it.id);
    }
    state.mark_library_dirty();
    state.sync_layout();
    added
}

const SPACE_FEEDS_CACHE_PREFIX_V2: &str = "space_feeds_v2";

fn extra_source_cache_prefix(source: ExtraSourceKind) -> &'static str {
    match source {
        ExtraSourceKind::SpaceFeeds => SPACE_FEEDS_CACHE_PREFIX_V2,
        other => other.id(),
    }
}

/// Purge legacy unscreened `space_feeds_*` cached master files and any rejected observatory IDs
/// on disk so stale junk never lingers in `<cache_root>/extra_sources/` or Studio's `SAVED` drawer.
fn purge_stale_space_feed_cache(cache_root: &Path) {
    let Ok(cache_canon) = fs::canonicalize(cache_root) else {
        return;
    };
    let extra_dir = cache_canon.join("extra_sources");
    let Ok(entries) = fs::read_dir(&extra_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let low = ascii_lower(fname);
        if !low.starts_with("space_feeds_") {
            continue;
        }
        let Some(v2_rest) = low.strip_prefix("space_feeds_v2_") else {
            remove_cache_bounded_file(&path, &cache_canon);
            continue;
        };
        let stem = Path::new(v2_rest)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(v2_rest);
        let raw_id = stem
            .strip_prefix("esawebb-")
            .or_else(|| stem.strip_prefix("esahubble-"))
            .or_else(|| stem.strip_prefix("eso-"))
            .unwrap_or(stem);
        if is_rejected_space_image_id(raw_id) {
            remove_cache_bounded_file(&path, &cache_canon);
        }
    }
}

const MAX_SAVED_WALLPAPERS: usize = 200;

fn sanitize_id_for_saved_match(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn strip_resolved_sha_suffix(stem: &str) -> &str {
    if stem.len() > 17 {
        let split_at = stem.len() - 17;
        let bytes = stem.as_bytes();
        if bytes[split_at] == b'-' && bytes[split_at + 1..].iter().all(u8::is_ascii_hexdigit) {
            return &stem[..split_at];
        }
    }
    stem
}

fn derive_saved_title_from_path(path: &str, source_label: &str) -> String {
    let raw_stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("WALLPAPER");
    let stem = if source_label == "GALLERY" {
        strip_resolved_sha_suffix(raw_stem)
    } else {
        raw_stem
    };
    let mut cleaned = stem.trim();
    for prefix in [
        "space_feeds_v2_esawebb-",
        "space_feeds_v2_esahubble-",
        "space_feeds_v2_eso-",
        "space_feeds_v2_",
        "space_feeds_",
        "konachan_konachan-",
        "konachan_",
        "alphacoders_alphacoders-",
        "alphacoders_",
        "polyhaven_",
        "wallhaven-",
        "wh_",
        "wh-",
    ] {
        if cleaned.len() > prefix.len()
            && cleaned[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            cleaned = &cleaned[prefix.len()..];
            break;
        }
    }
    let human: String = cleaned
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    if human.is_empty() {
        format!("{source_label} WALLPAPER")
    } else if human.chars().all(|c| c.is_ascii_digit()) {
        format!("{source_label} #{human}")
    } else {
        human
    }
}

fn inspect_saved_candidate_file(
    path: &Path,
    cache_confined_root: Option<&Path>,
) -> Option<(String, ItemKind, u64)> {
    let fname = path.file_name()?.to_str()?;
    let low_name = ascii_lower(fname);
    if low_name.starts_with('.')
        || low_name.ends_with(".tmp")
        || low_name.ends_with(".part")
        || low_name.ends_with(".lock")
        || low_name.ends_with(".bak")
    {
        return None;
    }
    if cache_confined_root.is_some() {
        let lmeta = fs::symlink_metadata(path).ok()?;
        if lmeta.file_type().is_symlink() {
            return None;
        }
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let kind = if is_supported_image_ext(&low_name) {
        ItemKind::Image
    } else if low_name.ends_with(".mp4")
        || low_name.ends_with(".mov")
        || low_name.ends_with(".webm")
        || low_name.ends_with(".mkv")
        || low_name.ends_with(".m4v")
    {
        ItemKind::Video
    } else if low_name.ends_with(".wgsl")
        || low_name.ends_with(".fs")
        || low_name.ends_with(".glsl")
        || low_name.ends_with(".frag")
    {
        ItemKind::Shader
    } else if low_name.ends_with(".pkg") || low_name.ends_with(".bp-scene.json") {
        ItemKind::Scene
    } else {
        return None;
    };
    if matches!(kind, ItemKind::Image | ItemKind::Shader) && meta.len() > IMAGE_MAX_BYTES {
        return None;
    }
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(root) = cache_confined_root
        && !canon.starts_with(root)
    {
        return None;
    }
    let norm_path = strip_windows_verbatim_prefix(&canon.to_string_lossy());
    let mtime_sec = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((norm_path, kind, mtime_sec))
}

const NON_SFW_LEDGER_FILENAME: &str = "non_sfw_ratings.json";

/// Canonical normalized path key used uniformly across `NonSfwLedger`, `refresh_saved_items`,
/// and purity step-down purge path matching.
fn norm_path_key(p: &Path) -> String {
    let c = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    ascii_lower(&strip_windows_verbatim_prefix(&c.to_string_lossy()))
}

fn item_source_ledger_tag(s: ItemSource) -> &'static str {
    match s {
        ItemSource::Wallhaven => "wallhaven",
        ItemSource::Konachan => "konachan",
        ItemSource::AlphaCoders => "alphacoders",
        ItemSource::Space => "space",
        ItemSource::Curated => "curated",
        ItemSource::PolyHaven => "polyhaven",
        ItemSource::BuiltinShader => "shader",
        ItemSource::Local => "local",
    }
}

fn item_source_from_ledger_tag(tag: &str) -> ItemSource {
    match tag {
        "wallhaven" => ItemSource::Wallhaven,
        "konachan" => ItemSource::Konachan,
        "alphacoders" => ItemSource::AlphaCoders,
        "space" => ItemSource::Space,
        "curated" => ItemSource::Curated,
        "polyhaven" => ItemSource::PolyHaven,
        "shader" => ItemSource::BuiltinShader,
        _ => ItemSource::Local,
    }
}

/// Returns `true` ONLY when `symlink_metadata` explicitly confirms `ErrorKind::NotFound`.
/// Permission, access, and other I/O errors return `false` (fail-closed).
fn is_confirmed_not_found(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn remove_cache_bounded_file(path: &Path, cache_canon: &Path) -> bool {
    let resolved = match fs::canonicalize(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if is_confirmed_not_found(path) {
                return true;
            }
            // Broken symlink still exists at `path`: resolve parent so we can remove it if bounded.
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return false;
            };
            match fs::canonicalize(parent) {
                Ok(cp) => cp.join(name),
                Err(pe) if pe.kind() == std::io::ErrorKind::NotFound => return true,
                Err(pe) => {
                    eprintln!(
                        "rastra: canonicalize parent failed during purge (fail-closed) {}: {pe}",
                        path.display()
                    );
                    return false;
                }
            }
        }
        Err(e) => {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                eprintln!(
                    "rastra: canonicalize failed during purge (fail-closed) {}: {e}",
                    path.display()
                );
                return false;
            };
            match fs::canonicalize(parent) {
                Ok(cp) => cp.join(name),
                Err(pe) if pe.kind() == std::io::ErrorKind::NotFound => {
                    return is_confirmed_not_found(path);
                }
                Err(pe) => {
                    eprintln!(
                        "rastra: canonicalize parent failed during purge (fail-closed) {}: {pe}",
                        path.display()
                    );
                    return false;
                }
            }
        }
    };
    if resolved.starts_with(cache_canon) {
        remove_cached_file_logged(&resolved)
    } else {
        true
    }
}

/// Hard cap on tracked non-SFW metadata entries in `non_sfw_ratings.json` so long browsing
/// sessions can never grow past `MAX_JSON_FILE_BYTES` (4 MiB) and trip `corrupt_fail_closed`.
/// Disk-backed records (whose files exist on disk) are always preserved first.
const MAX_NON_SFW_LEDGER_ENTRIES: usize = 2048;

/// Persisted + session-wide registry of every non-SFW item seen in Rastra so purity step-down,
/// Wallhaven key-clear purges, and cold-start `saved_items` scans remain 100% fail-closed even
/// after items rotate out of `state.items` or across process restarts.
#[derive(Clone, Debug)]
struct NonSfwRecord {
    source: ItemSource,
    rating: ContentRating,
    thumb_url: Option<String>,
    wallhaven_item: Option<(String, String)>,
    extra_source_item: Option<(String, String)>,
    cached_object_paths: Vec<PathBuf>,
    master_disk_path: Option<PathBuf>,
}

#[derive(Default)]
struct NonSfwLedger {
    by_id: HashMap<AssetId, NonSfwRecord>,
    /// Set to `true` if `non_sfw_ratings.json` existed on disk but was corrupt/unreadable,
    /// forcing cold-start discovery to fail closed on community/BYOK cache directories.
    corrupt_fail_closed: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedNonSfwEntry {
    asset_id: u64,
    source: String,
    rating: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thumb_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    master_disk_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cached_object_paths: Vec<String>,
}

impl NonSfwLedger {
    fn ledger_path(cache_root: &Path) -> PathBuf {
        cache_root.join(NON_SFW_LEDGER_FILENAME)
    }

    fn load_from_cache_root(cache_root: &Path) -> Self {
        let path = Self::ledger_path(cache_root);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("rastra: non_sfw ledger metadata failed (failing closed): {e}");
                return Self {
                    by_id: HashMap::new(),
                    corrupt_fail_closed: true,
                };
            }
        };
        if !crate::catalog_runtime::is_regular_meta(&meta) {
            eprintln!("rastra: refusing non-regular non_sfw ledger (failing closed)");
            return Self {
                by_id: HashMap::new(),
                corrupt_fail_closed: true,
            };
        }
        let Ok(bytes) = read_file_capped(&path, MAX_JSON_FILE_BYTES) else {
            eprintln!("rastra: failed reading non_sfw ledger (failing closed)");
            return Self {
                by_id: HashMap::new(),
                corrupt_fail_closed: true,
            };
        };
        let Ok(entries) = serde_json::from_slice::<Vec<PersistedNonSfwEntry>>(&bytes) else {
            eprintln!("rastra: corrupt non_sfw ledger JSON (failing closed)");
            return Self {
                by_id: HashMap::new(),
                corrupt_fail_closed: true,
            };
        };
        let mut by_id = HashMap::with_capacity(entries.len());
        for e in entries {
            let rating = match e.rating {
                1 => ContentRating::Sketchy,
                2 => ContentRating::Nsfw,
                _ => continue,
            };
            let source = item_source_from_ledger_tag(&e.source);
            by_id.insert(
                e.asset_id,
                NonSfwRecord {
                    source,
                    rating,
                    thumb_url: e.thumb_url,
                    wallhaven_item: None,
                    extra_source_item: None,
                    cached_object_paths: e
                        .cached_object_paths
                        .into_iter()
                        .map(PathBuf::from)
                        .collect(),
                    master_disk_path: e.master_disk_path.map(PathBuf::from),
                },
            );
        }
        Self {
            by_id,
            corrupt_fail_closed: false,
        }
    }

    fn has_existing_disk_file(rec: &NonSfwRecord) -> bool {
        rec.master_disk_path
            .as_deref()
            .is_some_and(|p| !is_confirmed_not_found(p))
            || rec
                .cached_object_paths
                .iter()
                .any(|p| !is_confirmed_not_found(p))
    }

    fn prune_to_budget(&mut self, active_ids: &HashSet<AssetId>) -> bool {
        if self.by_id.len() <= MAX_NON_SFW_LEDGER_ENTRIES {
            return false;
        }
        let before = self.by_id.len();
        // First pass: drop scrolled-past browsing entries that have no files on disk and are not
        // currently in `state.items` (disk-backed non-SFW entries are never dropped here).
        self.by_id
            .retain(|id, rec| active_ids.contains(id) || Self::has_existing_disk_file(rec));
        if self.by_id.len() > MAX_NON_SFW_LEDGER_ENTRIES {
            // Second pass: if still over cap, evict non-disk entries even if active, keeping
            // every disk-backed non-SFW record intact.
            let mut non_disk: Vec<AssetId> = self
                .by_id
                .iter()
                .filter_map(|(&id, rec)| (!Self::has_existing_disk_file(rec)).then_some(id))
                .collect();
            non_disk.sort_unstable();
            let need_drop = self.by_id.len().saturating_sub(MAX_NON_SFW_LEDGER_ENTRIES);
            for id in non_disk.into_iter().take(need_drop) {
                self.by_id.remove(&id);
            }
        }
        self.by_id.len() != before
    }

    fn persist_to_cache_root(&self, cache_root: &Path) {
        // Never replace a corrupt/untrusted ledger file with partial in-memory state; preserve
        // `corrupt_fail_closed` across restarts so previously cached community files never
        // resurface as SFW.
        if self.corrupt_fail_closed {
            return;
        }
        let path = Self::ledger_path(cache_root);
        if let Ok(meta) = fs::symlink_metadata(&path)
            && (crate::catalog_runtime::is_symlink_or_reparse(&meta) || meta.is_dir())
        {
            eprintln!("rastra: refusing to overwrite non-regular non_sfw ledger");
            return;
        }
        if let Err(e) = fs::create_dir_all(cache_root) {
            eprintln!("rastra: mkdir for non_sfw ledger failed: {e}");
            return;
        }
        let build_entries = |disk_only: bool| -> Vec<PersistedNonSfwEntry> {
            let mut entries: Vec<PersistedNonSfwEntry> = self
                .by_id
                .iter()
                .filter(|(_, rec)| {
                    rec.rating != ContentRating::Sfw
                        && (!disk_only || Self::has_existing_disk_file(rec))
                })
                .map(|(&aid, rec)| PersistedNonSfwEntry {
                    asset_id: aid,
                    source: item_source_ledger_tag(rec.source).to_string(),
                    rating: rec.rating as u8,
                    thumb_url: rec.thumb_url.clone(),
                    master_disk_path: rec
                        .master_disk_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    cached_object_paths: rec
                        .cached_object_paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                })
                .collect();
            entries.sort_by_key(|e| e.asset_id);
            entries
        };
        let mut entries = build_entries(false);
        let mut json = match serde_json::to_vec(&entries) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("rastra: failed serializing non_sfw ledger: {e}");
                return;
            }
        };
        if json.len() as u64 > MAX_JSON_FILE_BYTES {
            entries = build_entries(true);
            json = match serde_json::to_vec(&entries) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("rastra: failed serializing compacted non_sfw ledger: {e}");
                    return;
                }
            };
            if json.len() as u64 > MAX_JSON_FILE_BYTES {
                eprintln!(
                    "rastra: compacted non_sfw ledger exceeds {MAX_JSON_FILE_BYTES} bytes ({} bytes); skipping write",
                    json.len()
                );
                return;
            }
        }
        let pid = std::process::id();
        static LEDGER_SEQ: AtomicU64 = AtomicU64::new(1);
        for _ in 0..8u8 {
            let seq = LEDGER_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = cache_root.join(format!("{NON_SFW_LEDGER_FILENAME}.{pid}.{seq}.tmp"));
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&tmp) {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(&json) {
                        eprintln!(
                            "rastra: failed writing temp non_sfw ledger {}: {e}",
                            tmp.display()
                        );
                        drop(f);
                        if let Err(re) = crate::catalog_runtime::remove_file_retry(&tmp)
                            && re.kind() != std::io::ErrorKind::NotFound
                        {
                            eprintln!(
                                "rastra: failed cleaning temp non_sfw ledger {}: {re}",
                                tmp.display()
                            );
                        }
                        return;
                    }
                    drop(f);
                    if let Err(e) = crate::catalog_runtime::rename_replace_retry(&tmp, &path) {
                        eprintln!(
                            "rastra: failed persisting non_sfw ledger {}: {e}",
                            path.display()
                        );
                        if let Err(re) = crate::catalog_runtime::remove_file_retry(&tmp)
                            && re.kind() != std::io::ErrorKind::NotFound
                        {
                            eprintln!(
                                "rastra: failed cleaning temp non_sfw ledger {}: {re}",
                                tmp.display()
                            );
                        }
                    }
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    eprintln!(
                        "rastra: failed creating temp non_sfw ledger {}: {e}",
                        tmp.display()
                    );
                    return;
                }
            }
        }
        eprintln!(
            "rastra: exhausted temp file attempts persisting non_sfw ledger {}",
            path.display()
        );
    }

    fn push_unique_path(paths: &mut Vec<PathBuf>, p: PathBuf) -> bool {
        let key = norm_path_key(&p);
        if paths.iter().any(|existing| norm_path_key(existing) == key) {
            return false;
        }
        paths.push(p);
        true
    }

    fn record_items(
        &mut self,
        items: &[LibraryItem],
        sources_by_id: &HashMap<AssetId, LibrarySource>,
        env: &AppEnv,
    ) {
        let mut changed = false;
        for it in items {
            if it.rating == ContentRating::Sfw {
                continue;
            }
            let src = sources_by_id.get(&it.id);
            let master_disk_path = src.and_then(|s| {
                s.wallhaven_item
                    .as_ref()
                    .map(|(id, url)| wallhaven_master_cache_path(id, url, env))
                    .or_else(|| {
                        s.extra_source_item
                            .as_ref()
                            .map(|(id, url)| extra_source_master_cache_path(id, url, env))
                    })
            });
            let mut initial_paths = Vec::new();
            if let Some(cp) = src.and_then(|s| s.cached_object_path.clone()) {
                Self::push_unique_path(&mut initial_paths, cp);
            }
            if let Some(entry) = self.by_id.get_mut(&it.id) {
                if (it.rating as u8) > (entry.rating as u8) {
                    entry.rating = it.rating;
                    changed = true;
                }
                if entry.thumb_url.is_none()
                    && let Some(tu) = src.and_then(|s| s.thumb_url.clone())
                {
                    entry.thumb_url = Some(tu);
                    changed = true;
                }
                if entry.wallhaven_item.is_none()
                    && let Some(wi) = src.and_then(|s| s.wallhaven_item.clone())
                {
                    entry.wallhaven_item = Some(wi);
                    changed = true;
                }
                if entry.extra_source_item.is_none()
                    && let Some(ei) = src.and_then(|s| s.extra_source_item.clone())
                {
                    entry.extra_source_item = Some(ei);
                    changed = true;
                }
                if entry.master_disk_path.is_none() && master_disk_path.is_some() {
                    entry.master_disk_path = master_disk_path;
                    changed = true;
                }
                for p in initial_paths {
                    if Self::push_unique_path(&mut entry.cached_object_paths, p) {
                        changed = true;
                    }
                }
            } else {
                self.by_id.insert(
                    it.id,
                    NonSfwRecord {
                        source: it.source,
                        rating: it.rating,
                        thumb_url: src.and_then(|s| s.thumb_url.clone()),
                        wallhaven_item: src.and_then(|s| s.wallhaven_item.clone()),
                        extra_source_item: src.and_then(|s| s.extra_source_item.clone()),
                        cached_object_paths: initial_paths,
                        master_disk_path,
                    },
                );
                changed = true;
            }
        }
        let active_ids: HashSet<AssetId> = items.iter().map(|it| it.id).collect();
        if self.prune_to_budget(&active_ids) {
            changed = true;
        }
        if changed {
            let cache_root = PathBuf::from(env.catalog_cache_dir());
            self.persist_to_cache_root(&cache_root);
        }
    }

    fn record_locked_saved_file(
        &mut self,
        aid: AssetId,
        source: ItemSource,
        rating: ContentRating,
        path: &Path,
        cache_root: &Path,
    ) {
        if rating == ContentRating::Sfw {
            return;
        }
        let mut changed = false;
        if let Some(entry) = self.by_id.get_mut(&aid) {
            if (rating as u8) > (entry.rating as u8) {
                entry.rating = rating;
                changed = true;
            }
            if Self::push_unique_path(&mut entry.cached_object_paths, path.to_path_buf()) {
                changed = true;
            }
        } else {
            self.by_id.insert(
                aid,
                NonSfwRecord {
                    source,
                    rating,
                    thumb_url: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    cached_object_paths: vec![path.to_path_buf()],
                    master_disk_path: None,
                },
            );
            changed = true;
        }
        if changed {
            self.persist_to_cache_root(cache_root);
        }
    }

    fn record_applied_path(&mut self, aid: AssetId, path: &Path, env: &AppEnv) {
        if let Some(rec) = self.by_id.get_mut(&aid)
            && Self::push_unique_path(&mut rec.cached_object_paths, path.to_path_buf())
        {
            let cache_root = PathBuf::from(env.catalog_cache_dir());
            self.persist_to_cache_root(&cache_root);
        }
    }

    fn lookup_by_norm_path(&self, low_path: &str) -> Option<(ItemSource, ContentRating)> {
        let mut best: Option<(ItemSource, ContentRating)> = None;
        for rec in self.by_id.values() {
            let matches_master = rec
                .master_disk_path
                .as_deref()
                .is_some_and(|p| norm_path_key(p) == low_path);
            let matches_cached = rec
                .cached_object_paths
                .iter()
                .any(|p| norm_path_key(p) == low_path);
            if matches_master || matches_cached {
                match best {
                    None => best = Some((rec.source, rec.rating)),
                    Some((_, r)) if (rec.rating as u8) > (r as u8) => {
                        best = Some((rec.source, rec.rating));
                    }
                    _ => {}
                }
            }
        }
        best
    }

    /// Purge matching records fail-closed: invoke `delete_fn(rec)` FIRST and only remove the
    /// record from `self.by_id` (and `non_sfw_ratings.json`) if all disk files were confirmed
    /// deleted or already absent. Locked files keep their ledger entry so `refresh_saved_items`
    /// never resurfaces them as `SFW`.
    fn purge_matching<F, D>(
        &mut self,
        mut pred: F,
        mut delete_fn: D,
        cache_root: &Path,
    ) -> Vec<(AssetId, NonSfwRecord)>
    where
        F: FnMut(&NonSfwRecord) -> bool,
        D: FnMut(&NonSfwRecord) -> bool,
    {
        let ids: Vec<AssetId> = self
            .by_id
            .iter()
            .filter_map(|(&id, rec)| pred(rec).then_some(id))
            .collect();
        let mut out = Vec::with_capacity(ids.len());
        let mut removed_any = false;
        for id in ids {
            let Some(rec) = self.by_id.get(&id).cloned() else {
                continue;
            };
            if delete_fn(&rec) {
                self.by_id.remove(&id);
                removed_any = true;
            } else {
                eprintln!(
                    "rastra: retaining non_sfw ledger entry {id:016x} after failed file removal (fail-closed)"
                );
            }
            out.push((id, rec));
        }
        if removed_any {
            self.persist_to_cache_root(cache_root);
        }
        out
    }
}

fn delete_non_sfw_record_disk_files(rec: &NonSfwRecord, cache_root: &Path, env: &AppEnv) -> bool {
    let cache_canon = match fs::canonicalize(cache_root) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Err(e) => {
            eprintln!(
                "rastra: canonicalize cache_root {} failed during purge (fail-closed): {e}",
                cache_root.display()
            );
            return false;
        }
    };
    let mut all_removed = true;
    if let Some(url) = rec.thumb_url.as_deref()
        && !url.is_empty()
    {
        let thumb_file = cache_root
            .join("thumbs")
            .join(format!("{:016x}.bin", asset_id_from_key(url)));
        all_removed &= remove_cache_bounded_file(&thumb_file, &cache_canon);
    }
    if let Some((wh_id, wh_url)) = &rec.wallhaven_item {
        let wh_master = wallhaven_master_cache_path(wh_id, wh_url, env);
        all_removed &= remove_cache_bounded_file(&wh_master, &cache_canon);
    }
    if let Some((ex_id, ex_url)) = &rec.extra_source_item {
        let ex_master = extra_source_master_cache_path(ex_id, ex_url, env);
        all_removed &= remove_cache_bounded_file(&ex_master, &cache_canon);
    }
    if let Some(mp) = &rec.master_disk_path {
        all_removed &= remove_cache_bounded_file(mp, &cache_canon);
    }
    for cp in &rec.cached_object_paths {
        all_removed &= remove_cache_bounded_file(cp, &cache_canon);
    }
    all_removed
}

/// Scan local downloaded/cached/imported wallpapers on disk and synchronize `state.saved_items`
/// and `sources_by_id` (capped to [`MAX_SAVED_WALLPAPERS`] most recent by `mtime` descending).
///
/// Automatically hydrates the persisted `<cache_root>/non_sfw_ratings.json` ledger on cold start
/// so previously cached NSFW/Sketchy files never bypass `ContentPurity::Sfw`.
fn refresh_saved_items(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    cfg: &WallpaperConfig,
    env: &AppEnv,
    just_touched_path: Option<&str>,
) {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let persisted_ledger = NonSfwLedger::load_from_cache_root(&cache_root);
    refresh_saved_items_with_ledger(
        state,
        sources_by_id,
        cfg,
        env,
        just_touched_path,
        Some(&persisted_ledger),
    );
}

fn refresh_saved_items_with_ledger(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    cfg: &WallpaperConfig,
    env: &AppEnv,
    just_touched_path: Option<&str>,
    non_sfw_ledger: Option<&NonSfwLedger>,
) {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    purge_stale_space_feed_cache(&cache_root);

    let now_sec = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let touched_key: Option<String> = just_touched_path
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("shader:") && !s.starts_with("http"))
        .and_then(|raw| {
            let p = Path::new(raw);
            if !p.is_file() {
                return None;
            }
            let canon = fs::canonicalize(p).ok();
            // Touch mtime on Rastra-owned cache files so recency order persists across restarts
            // without ever mutating timestamps on personal user files outside `catalog_cache_dir`.
            if let (Some(c_file), Some(c_root)) =
                (canon.as_deref(), fs::canonicalize(&cache_root).ok())
                && c_file.starts_with(&c_root)
                && let Ok(f) = fs::OpenOptions::new().write(true).open(c_file)
                && let Err(e) = f.set_modified(std::time::SystemTime::now())
            {
                eprintln!("rastra: set_modified on cached master skipped: {e}");
            }
            let key_path = canon.as_deref().unwrap_or(p);
            Some(ascii_lower(&strip_windows_verbatim_prefix(
                &key_path.to_string_lossy(),
            )))
        });

    #[derive(Clone)]
    struct DiskCandidate {
        norm_path: String,
        source: ItemSource,
        source_label: &'static str,
        kind: ItemKind,
        mtime_sec: u64,
    }

    let mut seen_paths: HashMap<String, usize> = HashMap::new();
    let mut candidates: Vec<DiskCandidate> = Vec::new();
    let mut push_candidate =
        |norm_path: String, source: ItemSource, source_label: &'static str, kind: ItemKind, mtime_sec: u64| {
            let key = norm_path_key(Path::new(&norm_path));
            if let Some(&existing_idx) = seen_paths.get(&key) {
                if mtime_sec > candidates[existing_idx].mtime_sec {
                    candidates[existing_idx].mtime_sec = mtime_sec;
                }
                return;
            }
            let idx = candidates.len();
            seen_paths.insert(key, idx);
            candidates.push(DiskCandidate {
                norm_path,
                source,
                source_label,
                kind,
                mtime_sec,
            });
        };

    const MAX_SAVED_SCAN_PER_DIR: usize = 2048;
    if let Ok(cache_canon) = fs::canonicalize(&cache_root) {
        // 1. catalog_cache_dir/wallhaven/*
        if let Ok(entries) = fs::read_dir(cache_canon.join("wallhaven")) {
            for e in entries.flatten().take(MAX_SAVED_SCAN_PER_DIR) {
                if let Some((p, kind, mtime)) =
                    inspect_saved_candidate_file(&e.path(), Some(&cache_canon))
                {
                    push_candidate(p, ItemSource::Wallhaven, "WALLHAVEN", kind, mtime);
                }
            }
        }

        // 2. catalog_cache_dir/extra_sources/*
        if let Ok(entries) = fs::read_dir(cache_canon.join("extra_sources")) {
            for e in entries.flatten().take(MAX_SAVED_SCAN_PER_DIR) {
                let path = e.path();
                let low_name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(ascii_lower)
                    .unwrap_or_default();
                let (src_kind, label) = if low_name.starts_with("space_feeds") {
                    (ItemSource::Space, "OBSERVATORY")
                } else if low_name.starts_with("konachan") {
                    (ItemSource::Konachan, "ANIME")
                } else if low_name.starts_with("alphacoders") {
                    (ItemSource::AlphaCoders, "ALPHA")
                } else {
                    (ItemSource::Local, "DOWNLOADED")
                };
                if let Some((p, kind, mtime)) =
                    inspect_saved_candidate_file(&path, Some(&cache_canon))
                {
                    push_candidate(p, src_kind, label, kind, mtime);
                }
            }
        }

        // 3. catalog_cache_dir/resolved/*
        if let Ok(entries) = fs::read_dir(cache_canon.join("resolved")) {
            for e in entries.flatten().take(MAX_SAVED_SCAN_PER_DIR) {
                if let Some((p, kind, mtime)) =
                    inspect_saved_candidate_file(&e.path(), Some(&cache_canon))
                {
                    push_candidate(p, ItemSource::Curated, "GALLERY", kind, mtime);
                }
            }
        }
    }

    // 4. Persisted local_videos, session/custom-dir Local items, and active local file
    for video in &cfg.local_videos {
        if let Some((p, kind, mtime)) = inspect_saved_candidate_file(Path::new(&video.path), None) {
            push_candidate(p, ItemSource::Local, "LOCAL", kind, mtime.max(video.added_unix_sec));
        }
    }
    for it in &state.items {
        if it.source == ItemSource::Local
            && let Some(src) = sources_by_id.get(&it.id)
            && !src.target.is_empty()
            && !src.target.starts_with("shader:")
            && let Some((p, kind, mtime)) =
                inspect_saved_candidate_file(Path::new(&src.target), None)
        {
            push_candidate(p, ItemSource::Local, "LOCAL", kind, mtime);
        }
    }
    let active_trim = cfg.active_id.trim();
    if !active_trim.is_empty()
        && !active_trim.starts_with("shader:")
        && !active_trim.starts_with("http://")
        && !active_trim.starts_with("https://")
        && let Some((p, kind, mtime)) = inspect_saved_candidate_file(Path::new(active_trim), None)
    {
        push_candidate(p, ItemSource::Local, "LOCAL", kind, mtime);
    }
    if let Some(raw_tp) = just_touched_path
        && let Some((p, kind, mtime)) =
            inspect_saved_candidate_file(Path::new(raw_tp.trim()), None)
    {
        push_candidate(p, ItemSource::Local, "LOCAL", kind, mtime);
    }

    if let Some(ref tk) = touched_key {
        let top_mtime = candidates
            .iter()
            .map(|c| c.mtime_sec)
            .max()
            .unwrap_or(now_sec)
            .max(now_sec)
            .saturating_add(1);
        if let Some(&idx) = seen_paths.get(tk) {
            candidates[idx].mtime_sec = top_mtime;
        }
    }

    candidates.sort_by(|a, b| {
        b.mtime_sec
            .cmp(&a.mtime_sec)
            .then_with(|| a.norm_path.cmp(&b.norm_path))
    });
    candidates.truncate(MAX_SAVED_WALLPAPERS);

    // Build O(N) lookup maps against existing items & sources so matched files inherit clean titles, ratings & resident thumbs.
    let item_by_id: HashMap<AssetId, (String, u32, ItemSource, ContentRating)> = state
        .items
        .iter()
        .map(|it| (it.id, (it.title.clone(), it.thumb_image_id, it.source, it.rating)))
        .collect();
    let prev_saved_thumbs: HashMap<AssetId, u32> = state
        .saved_items
        .iter()
        .filter(|sv| sv.thumb_image_id >= 2)
        .map(|sv| (sv.id, sv.thumb_image_id))
        .collect();
    let prev_saved_ratings: HashMap<String, ContentRating> = state
        .saved_items
        .iter()
        .filter(|sv| sv.rating != ContentRating::Sfw)
        .map(|sv| (norm_path_key(Path::new(&sv.path)), sv.rating))
        .collect();

    let mut by_path: HashMap<String, AssetId> = HashMap::new();
    let mut by_resolved_prefix: HashMap<String, AssetId> = HashMap::new();
    for (&aid, src) in sources_by_id.iter() {
        if !src.target.is_empty()
            && !src.target.starts_with("shader:")
            && !src.target.starts_with("http://")
            && !src.target.starts_with("https://")
        {
            by_path.entry(norm_path_key(Path::new(&src.target))).or_insert(aid);
        }
        if let Some(ref li) = src.local_image {
            by_path.entry(norm_path_key(Path::new(li))).or_insert(aid);
        }
        if let Some(ref co) = src.cached_object_path {
            by_path.entry(norm_path_key(co)).or_insert(aid);
        }
        if let Some((ref wh_id, ref wh_url)) = src.wallhaven_item {
            let wh_p = wallhaven_master_cache_path(wh_id, wh_url, env);
            by_path.entry(norm_path_key(&wh_p)).or_insert(aid);
        }
        if let Some((ref ex_id, ref ex_url)) = src.extra_source_item {
            let ex_p = extra_source_master_cache_path(ex_id, ex_url, env);
            by_path.entry(norm_path_key(&ex_p)).or_insert(aid);
        }
        if let Some(ref v1) = src.catalog_v1 {
            by_resolved_prefix
                .entry(sanitize_id_for_saved_match(&v1.id))
                .or_insert(aid);
        }
        if let Some(ref v2) = src.catalog_v2 {
            by_resolved_prefix
                .entry(sanitize_id_for_saved_match(&v2.entry_id))
                .or_insert(aid);
        }
    }

    let fail_closed_community = non_sfw_ledger.is_some_and(|l| l.corrupt_fail_closed);
    let mut saved = Vec::with_capacity(candidates.len());
    for (rank, cand) in candidates.into_iter().enumerate() {
        let low_path = norm_path_key(Path::new(&cand.norm_path));
        if fail_closed_community
            && state.content_purity != ContentPurity::Nsfw
            && matches!(
                cand.source,
                ItemSource::Wallhaven | ItemSource::Konachan | ItemSource::AlphaCoders
            )
        {
            continue;
        }
        let matched_aid = by_path.get(&low_path).copied().or_else(|| {
            if cand.source != ItemSource::Curated {
                return None;
            }
            let stem = Path::new(&cand.norm_path).file_stem()?.to_str()?;
            let prefix = strip_resolved_sha_suffix(stem).to_ascii_lowercase();
            by_resolved_prefix.get(&prefix).copied()
        });

        let ledger_info = non_sfw_ledger.and_then(|l| l.lookup_by_norm_path(&low_path));
        let (aid, title, source, source_label, thumb_image_id, rating) = if let Some(existing_aid) = matched_aid {
            if let Some(src) = sources_by_id.get_mut(&existing_aid)
                && cand.kind == ItemKind::Image
                && src.local_image.is_none()
                && src.cached_object_path.is_none()
            {
                src.cached_object_path = Some(PathBuf::from(&cand.norm_path));
            }
            if let Some((it_title, it_thumb, it_src, it_rating)) = item_by_id.get(&existing_aid) {
                let lbl = match it_src {
                    ItemSource::Wallhaven => "WALLHAVEN",
                    ItemSource::Space => "OBSERVATORY",
                    ItemSource::Konachan => "ANIME",
                    ItemSource::AlphaCoders => "ALPHA",
                    ItemSource::Curated => "GALLERY",
                    ItemSource::Local => "LOCAL",
                    _ => cand.source_label,
                };
                let th = if *it_thumb >= 2 {
                    *it_thumb
                } else {
                    prev_saved_thumbs.get(&existing_aid).copied().unwrap_or(0)
                };
                let r = ledger_info
                    .map(|(_, lr)| if (lr as u8) > (*it_rating as u8) { lr } else { *it_rating })
                    .unwrap_or(*it_rating);
                (existing_aid, it_title.clone(), *it_src, lbl, th, r)
            } else {
                let fallback_title = sources_by_id
                    .get(&existing_aid)
                    .and_then(|s| {
                        s.catalog_v2
                            .as_ref()
                            .map(|v| v.title.to_ascii_uppercase())
                            .or_else(|| s.catalog_v1.as_ref().map(|v| v.title.to_ascii_uppercase()))
                    })
                    .unwrap_or_else(|| {
                        derive_saved_title_from_path(&cand.norm_path, cand.source_label)
                    });
                let th = prev_saved_thumbs.get(&existing_aid).copied().unwrap_or(0);
                let src = ledger_info.map(|(ls, _)| ls).unwrap_or(cand.source);
                let r = ledger_info
                    .map(|(_, lr)| lr)
                    .or_else(|| prev_saved_ratings.get(&low_path).copied())
                    .unwrap_or(ContentRating::Sfw);
                (existing_aid, fallback_title, src, cand.source_label, th, r)
            }
        } else {
            let mut det_id = asset_id_from_key(&format!("saved:{low_path}"));
            while sources_by_id
                .get(&det_id)
                .is_some_and(|s| norm_path_key(Path::new(&s.target)) != low_path)
            {
                det_id = det_id.wrapping_add(1).max(1);
            }
            let local_image = if cand.kind == ItemKind::Image {
                Some(cand.norm_path.clone())
            } else if cand.kind == ItemKind::Video {
                let poster = cache_root
                    .join("video_thumbs_v2")
                    .join(format!("{:016x}.png", asset_id_from_key(&cand.norm_path)));
                poster.is_file().then(|| poster.to_string_lossy().into_owned())
            } else {
                None
            };
            let derived = derive_saved_title_from_path(&cand.norm_path, cand.source_label);
            let th = prev_saved_thumbs.get(&det_id).copied().unwrap_or(0);
            let src = ledger_info.map(|(ls, _)| ls).unwrap_or(cand.source);
            let r = ledger_info
                .map(|(_, lr)| lr)
                .or_else(|| prev_saved_ratings.get(&low_path).copied())
                .unwrap_or(ContentRating::Sfw);
            let is_wh_keyless_nsfw = src == ItemSource::Wallhaven
                && r == ContentRating::Nsfw
                && !state.has_wallhaven_api_key();
            if !state.content_purity.allows(r) || is_wh_keyless_nsfw {
                continue;
            }
            sources_by_id.insert(
                det_id,
                LibrarySource {
                    target: cand.norm_path.clone(),
                    local_image,
                    cached_object_path: None,
                    thumb_url: None,
                    catalog_v1: None,
                    catalog_v2: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    fallback_variant: rank,
                },
            );
            (det_id, derived, src, cand.source_label, th, r)
        };

        let is_wh_keyless_nsfw = source == ItemSource::Wallhaven
            && rating == ContentRating::Nsfw
            && !state.has_wallhaven_api_key();
        if !state.content_purity.allows(rating) || is_wh_keyless_nsfw {
            continue;
        }

        saved.push(SavedWallpaperItem {
            id: aid,
            title,
            source,
            source_label: source_label.to_string(),
            kind: cand.kind,
            rating,
            path: cand.norm_path,
            thumb_image_id,
            mtime_sec: cand.mtime_sec,
        });
    }

    state.saved_items = saved;
    let max_drawer = bp_ui::views::studio_drawer_max_scroll_y(state);
    state.studio_drawer_scroll_y = if state.studio_drawer_scroll_y.is_finite() {
        state.studio_drawer_scroll_y.clamp(0.0, max_drawer)
    } else {
        0.0
    };
}

/// Clear stale previous-query items belonging to extra sources (`source_filter == None` clears
/// all 4 extra sources; `Some(kind)` clears only that source) while preserving shaders, curated
/// catalog entries, local files, and Wallhaven cards (`D03-P1-19`).
fn clear_extra_source_items(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    source_filter: Option<ExtraSourceKind>,
) -> usize {
    let prefix = source_filter.map(|k| format!("{}:", extra_source_cache_prefix(k)));
    let legacy_prefix = source_filter.map(|k| format!("{}:", k.id()));
    let old_ids: Vec<AssetId> = state
        .items
        .iter()
        .filter(|it| {
            sources_by_id
                .get(&it.id)
                .and_then(|s| s.extra_source_item.as_ref())
                .is_some_and(|(key, _)| {
                    prefix.as_deref().is_none_or(|p| {
                        key.starts_with(p)
                            || legacy_prefix
                                .as_deref()
                                .is_some_and(|lp| key.starts_with(lp))
                    })
                })
        })
        .map(|it| it.id)
        .collect();
    if source_filter.is_none() {
        state.extra_results_query = None;
    }
    if old_ids.is_empty() {
        return 0;
    }
    let removed = old_ids.len();
    let old_set: HashSet<AssetId> = old_ids.iter().copied().collect();
    for old_id in old_ids {
        sources_by_id.remove(&old_id);
    }
    state.items.retain(|it| !old_set.contains(&it.id));
    *item_idx_by_id = rebuild_item_index_map(&state.items);
    if state.selected_idx >= state.items.len() {
        state.selected_idx = 0;
        state.selected_asset_id = state.items.first().map(|it| it.id);
    } else if state
        .selected_asset_id
        .is_some_and(|id| !item_idx_by_id.contains_key(&id))
    {
        state.selected_asset_id = state.items.get(state.selected_idx).map(|it| it.id);
    }
    state.mark_library_dirty();
    state.sync_layout();
    removed
}

/// Merge normalized items from any of the 4 v2.1 extra sources (`PolyHaven`, `SpaceFeeds`,
/// `Konachan`, `AlphaCoders`) with ID deduplication, stale page-1 pruning (`D03-P1-19`), and
/// mandatory license/attribution tags.
fn merge_extra_source_items(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    update: ExtraSourceUpdate,
) -> usize {
    let source_prefix = format!("{}:", extra_source_cache_prefix(update.source));
    let legacy_prefix = format!("{}:", update.source.id());
    let mut removed_any = false;
    if update.page <= 1 {
        let incoming_keys: HashSet<String> = update
            .items
            .iter()
            .map(|item| format!("{source_prefix}{}", item.id))
            .collect();
        let stale_ids: Vec<AssetId> = state
            .items
            .iter()
            .filter(|it| {
                sources_by_id
                    .get(&it.id)
                    .and_then(|s| s.extra_source_item.as_ref())
                    .is_some_and(|(key, _)| {
                        (key.starts_with(&source_prefix) || key.starts_with(&legacy_prefix))
                            && !incoming_keys.contains(key)
                    })
            })
            .map(|it| it.id)
            .collect();
        if !stale_ids.is_empty() {
            let stale_set: HashSet<AssetId> = stale_ids.iter().copied().collect();
            for sid in stale_ids {
                sources_by_id.remove(&sid);
            }
            state.items.retain(|it| !stale_set.contains(&it.id));
            removed_any = true;
        }
    }
    if update.items.is_empty() {
        if removed_any {
            *item_idx_by_id = rebuild_item_index_map(&state.items);
            if state.selected_idx >= state.items.len() {
                state.selected_idx = 0;
                state.selected_asset_id = state.items.first().map(|it| it.id);
            }
            state.mark_library_dirty();
            state.sync_layout();
        }
        return 0;
    }
    let mut existing_extra_ids: HashSet<String> = sources_by_id
        .values()
        .filter_map(|s| s.extra_source_item.as_ref().map(|(id, _)| id.clone()))
        .collect();
    let mut used_ids: HashSet<AssetId> = state.items.iter().map(|it| it.id).collect();
    let item_source = match update.source {
        ExtraSourceKind::PolyHaven => ItemSource::PolyHaven,
        ExtraSourceKind::SpaceFeeds => ItemSource::Space,
        ExtraSourceKind::Konachan => ItemSource::Konachan,
        ExtraSourceKind::AlphaCoders => ItemSource::AlphaCoders,
    };
    state.extra_results_query = Some(update.query_text.clone());
    let category = match update.source {
        ExtraSourceKind::Konachan => Some("anime".to_string()),
        _ => Some("general".to_string()),
    };
    let mut added = 0usize;

    let only_nsfw = state.content_purity == ContentPurity::Nsfw && state.nsfw_only;
    for item in update.items {
        let rating = ContentRating::from(item.rating);
        if !state.content_purity.allows(rating) || (only_nsfw && rating != ContentRating::Nsfw) {
            continue;
        }
        let stable_key = format!("{source_prefix}{}", item.id);
        if !existing_extra_ids.insert(stable_key.clone()) {
            continue;
        }
        let ratio = if item.width > 0 && item.height > 0 {
            (item.height as f32 / item.width as f32).clamp(0.58, 1.28)
        } else {
            0.75
        };
        let id = unique_asset_id(&format!("extra:{stable_key}"), &mut used_ids);
        let variant = state.items.len();
        let mut tags = extra_source_tags(update.source, &item);
        if let Some(banner) = update.attribution
            && !tags.iter().any(|t| t == banner)
        {
            tags.push(banner.to_string());
        }
        let title = normalize_library_title(&item.title);
        state.items.push(LibraryItem {
            id,
            title,
            kind: ItemKind::Image,
            source: item_source,
            rating,
            width: item.width,
            height: item.height,
            tags,
            category: category.clone(),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratio,
        });
        sources_by_id.insert(
            id,
            LibrarySource {
                target: item.master_url.clone(),
                local_image: None,
                cached_object_path: None,
                thumb_url: (!item.thumb_url.is_empty()).then_some(item.thumb_url),
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: Some((stable_key, item.master_url)),
                fallback_variant: variant,
            },
        );
        added += 1;
    }
    if added > 0 || removed_any {
        *item_idx_by_id = rebuild_item_index_map(&state.items);
        if state.selected_idx >= state.items.len() {
            state.selected_idx = 0;
            state.selected_asset_id = state.items.first().map(|it| it.id);
        }
        state.mark_library_dirty();
        state.sync_layout();
    }
    added
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct WallhavenQuerySig {
    enabled: bool,
    query: String,
    res: ResolutionFilter,
    aspect: AspectFilter,
    category: WallhavenCategory,
    sorting: WallhavenSorting,
    top_range: WallhavenTopRange,
    topic: WallhavenTopic,
    purity: ContentPurity,
    nsfw_only: bool,
    color: Option<u32>,
    api_key_hash: u64,
}

fn hash_secret_fingerprint(s: &str) -> u64 {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return 0;
    }
    asset_id_from_key(trimmed)
}

fn wallhaven_query_signature(state: &GuiState) -> WallhavenQuerySig {
    WallhavenQuerySig {
        enabled: state.wallhaven_enabled,
        query: state.query.trim().to_string(),
        res: state.res_filter,
        aspect: state.aspect_filter,
        category: state.wallhaven_category,
        sorting: state.wallhaven_sorting,
        top_range: state.wallhaven_top_range,
        topic: state.wallhaven_topic,
        purity: state.content_purity,
        nsfw_only: state.content_purity == ContentPurity::Nsfw && state.nsfw_only,
        color: state.color_filter,
        api_key_hash: hash_secret_fingerprint(&state.wh_api_key_input),
    }
}

fn build_wallhaven_search_spec(state: &GuiState) -> WallhavenSearchSpec {
    let mut parts = Vec::new();
    let trimmed = state.query.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    if let Some(term) = state.wallhaven_topic.query_term()
        && !ascii_lower(trimmed).contains(term)
    {
        parts.push(term.to_string());
    }
    let raw_query = parts.join(" ");

    let sorting = match state.wallhaven_sorting {
        WallhavenSorting::Toplist => WhSorting::Toplist,
        WallhavenSorting::Hot => WhSorting::Hot,
        WallhavenSorting::Latest => WhSorting::DateAdded,
        WallhavenSorting::Favorites => WhSorting::Favorites,
        WallhavenSorting::Random => WhSorting::Random,
        WallhavenSorting::Relevance => WhSorting::Relevance,
    };
    let top_range = match state.wallhaven_top_range {
        WallhavenTopRange::Day1 => WhTopRange::Day1,
        WallhavenTopRange::Week1 => WhTopRange::Week1,
        WallhavenTopRange::Month1 => WhTopRange::Month1,
        WallhavenTopRange::Month6 => WhTopRange::Month6,
        WallhavenTopRange::Year1 => WhTopRange::Year1,
    };
    let categories = match state.wallhaven_category {
        WallhavenCategory::All => WhCategories::ALL,
        WallhavenCategory::General => WhCategories::GENERAL,
        WallhavenCategory::Anime => WhCategories::ANIME,
        WallhavenCategory::People => WhCategories::PEOPLE,
    };
    let api_key = state.has_wallhaven_api_key().then(|| state.wh_api_key_input.trim().to_string());
    let purity = match state.content_purity {
        ContentPurity::Sfw => WhPurity::Safe,
        ContentPurity::Sketchy => WhPurity::IncludeSketchy,
        ContentPurity::Nsfw => {
            if api_key.is_some() {
                if state.nsfw_only {
                    WhPurity::OnlyNsfw
                } else {
                    WhPurity::IncludeNsfw
                }
            } else {
                // Gracefully cap keyless Wallhaven to Sketchy (110) while Konachan/AlphaCoders run full NSFW.
                WhPurity::IncludeSketchy
            }
        }
    };
    let atleast = match state.res_filter {
        ResolutionFilter::Any => Some((1920, 1080)),
        ResolutionFilter::Fhd1080p => Some((1920, 1080)),
        ResolutionFilter::Qhd2k => Some((2560, 1440)),
        ResolutionFilter::Uhd4k => Some((3840, 2160)),
    };
    let ratio = match state.aspect_filter {
        AspectFilter::Any => None,
        AspectFilter::Ratio16x9 => Some("16x9".to_string()),
        AspectFilter::Ratio16x10 => Some("16x10".to_string()),
        AspectFilter::Ratio21x9 => Some("21x9".to_string()),
    };

    WallhavenSearchSpec {
        raw_query,
        sorting,
        top_range,
        categories,
        purity,
        atleast,
        ratio,
        color: state.color_filter,
        api_key,
    }
}

/// True when `ONLY NSFW` is active without a personal Wallhaven API key, making any
/// Wallhaven network fetch guaranteed to yield 0 displayable cards.
fn wallhaven_blocked_by_nsfw_only(state: &GuiState) -> bool {
    state.content_purity == ContentPurity::Nsfw
        && state.nsfw_only
        && !state.has_wallhaven_api_key()
}

/// Schedule next Wallhaven page automatically when within `1.5 * viewport_h` of bottom.
fn maybe_trigger_wallhaven_infinite_scroll(
    state: &mut GuiState,
    wh_worker: &mut WallhavenWorker,
    wh_seed: &Option<String>,
    now: Instant,
    rate_limit_until: Instant,
) {
    if state.view != GuiView::Library
        || !state.wallhaven_enabled
        || wallhaven_blocked_by_nsfw_only(state)
        || !matches!(state.filter, FilterTab::Wallhaven | FilterTab::All)
        || state.wallhaven_page == 0
        || state.wallhaven_page >= state.wallhaven_last_page
        || state.wallhaven_loading_more
        || wh_worker.is_busy()
        || now < rate_limit_until
    {
        return;
    }
    let remaining_px = state.masonry.max_scroll_y() - state.scroll_y;
    if remaining_px <= 1.5 * state.viewport_h.max(420.0) {
        let next_page = state.wallhaven_page.saturating_add(1).min(u16::MAX as u32) as u16;
        let spec = build_wallhaven_search_spec(state);
        state.wallhaven_loading_more = true;
        wh_worker.schedule_page(spec, next_page, true, wh_seed.clone());
    }
}

/// Schedule next page for Space / PolyHaven / Konachan / AlphaCoders when near bottom of scroll.
fn maybe_trigger_extra_infinite_scroll(
    state: &mut GuiState,
    extra_worker: &mut ExtraSourcesWorker,
    now: Instant,
    backoff_until: &[Instant; 4],
) {
    if state.view != GuiView::Library {
        return;
    }
    let remaining_px = state.masonry.max_scroll_y() - state.scroll_y;
    if remaining_px > 1.5 * state.viewport_h.max(420.0) {
        return;
    }
    let only_nsfw = state.content_purity == ContentPurity::Nsfw && state.nsfw_only;
    let (source, next_page) = match state.filter {
        FilterTab::Space
            if !only_nsfw
                && state.space_page > 0
                && state.space_has_more
                && !state.extra_loading_space =>
        {
            (
                ExtraSourceKind::SpaceFeeds,
                state.space_page.saturating_add(1),
            )
        }
        FilterTab::Konachan
            if state.konachan_enabled
                && state.konachan_page > 0
                && state.konachan_has_more
                && !state.extra_loading_konachan =>
        {
            (
                ExtraSourceKind::Konachan,
                state.konachan_page.saturating_add(1),
            )
        }
        FilterTab::AlphaCoders
            if state.has_alphacoders_api_key()
                && state.alphacoders_page > 0
                && state.alphacoders_has_more
                && !state.extra_loading_alphacoders =>
        {
            (
                ExtraSourceKind::AlphaCoders,
                state.alphacoders_page.saturating_add(1),
            )
        }
        _ => return,
    };
    if now < backoff_until[extra_source_backoff_slot(source)] {
        return;
    }
    let q = state.query.trim().to_string();
    if extra_worker
        .schedule_source_immediate(source, &q, next_page)
        .is_some()
    {
        match source {
            ExtraSourceKind::PolyHaven => state.extra_loading_poly = true,
            ExtraSourceKind::SpaceFeeds => state.extra_loading_space = true,
            ExtraSourceKind::Konachan => state.extra_loading_konachan = true,
            ExtraSourceKind::AlphaCoders => state.extra_loading_alphacoders = true,
        }
    }
}

fn handle_slider_drag(
    state: &mut GuiState,
    detents: &mut DetentTracker,
    hit_x: f32,
    hit_w: f32,
    px: f32,
    shift: bool,
    host: &dyn WallpaperHost,
) {
    let raw_ratio = if hit_x.is_finite() && hit_w.is_finite() && px.is_finite() {
        (px - hit_x) / hit_w.max(1.0)
    } else {
        return;
    };
    if !raw_ratio.is_finite() {
        return;
    }
    let ratio = raw_ratio.clamp(0.0, 1.0);
    let mut haptic = || {
        state.haptic_count += 1;
        host.haptic_tick();
    };
    match state.active_drag {
        ActiveDrag::Scale => {
            state.fx_scale = detents.snap_scale(0.25 + ratio * 1.75, shift, &mut haptic);
        }
        ActiveDrag::Density => {
            state.fx_density = detents.snap_density(16.0 + ratio * 112.0, shift, &mut haptic);
        }
        ActiveDrag::Speed => {
            state.fx_speed = detents
                .snap_speed(0.25 + ratio * 1.75, shift, &mut haptic)
                .clamp(0.25, 2.0);
        }
        ActiveDrag::Grain => {
            if ratio < 0.015 {
                state.fx_grain = 0.0;
                state.post_grain = false;
                state.sync_split_guard();
            } else {
                state.fx_grain = (ratio * 40.0).clamp(0.0, 40.0);
                state.post_grain = true;
            }
        }
        ActiveDrag::Crt => {
            state.fx_crt = ratio;
        }
        ActiveDrag::Chroma => {
            state.fx_chroma = ratio;
        }
        ActiveDrag::SplitWipe => {
            let vw = if state.viewport_w.is_finite() {
                state.viewport_w.max(1.0)
            } else {
                1280.0
            };
            let v = detents.snap_split((px / vw).clamp(0.05, 0.95), shift, &mut haptic);
            state.split_pos = v;
            // Lock UI hairline 1:1 with the GPU split shader during active drag (zero double-line lag).
            state.motion.split_pos.set_target(v, true);
        }
        ActiveDrag::FxMotion => {
            state.set_fx_motion(ratio);
        }
        ActiveDrag::FxParam(slot) => {
            let prev = match slot {
                0 => state.fx_state.param_a,
                1 => state.fx_state.param_b,
                _ => state.fx_state.param_c,
            };
            let snapped = if !shift && (ratio - 0.5).abs() <= 0.025 {
                if (prev - 0.5).abs() > 0.001 {
                    haptic();
                }
                0.5
            } else {
                ratio
            };
            match slot {
                0 => state.fx_state.param_a = snapped,
                1 => state.fx_state.param_b = snapped,
                _ => state.fx_state.param_c = snapped,
            }
        }
        ActiveDrag::FxChipScroll | ActiveDrag::None => {}
    }
}

fn normalize_import_path(raw: &str, env: &AppEnv) -> PathBuf {
    let trimmed = raw.trim();
    let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    if let Some(rest) = unquoted.strip_prefix("~/").or_else(|| unquoted.strip_prefix("~\\"))
        && !env.home.trim().is_empty()
    {
        return PathBuf::from(&env.home).join(rest);
    }
    PathBuf::from(unquoted)
}

fn is_supported_image_ext(low: &str) -> bool {
    low.ends_with(".png")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".webp")
        || low.ends_with(".bmp")
        || low.ends_with(".gif")
        || low.ends_with(".heic")
        || low.ends_with(".avif")
        || low.ends_with(".tif")
        || low.ends_with(".tiff")
}

fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = path.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        path.to_string()
    }
}

fn import_dropped_or_picked_path(
    path_str: &str,
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    env: &AppEnv,
) -> bool {
    let candidate = normalize_import_path(path_str, env);
    if candidate.as_os_str().is_empty() {
        state.set_status_error("ENTER A FILE PATH TO IMPORT".to_string());
        return false;
    }
    let canon = match fs::canonicalize(&candidate) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            state.set_status_error("FILE NOT FOUND — CHECK PATH".to_string());
            return false;
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            state.set_status_error("PERMISSION DENIED".to_string());
            return false;
        }
        Err(e) => {
            set_human_error(state, &format!("IMPORT ERR: {e}"));
            return false;
        }
    };
    let meta = match fs::metadata(&canon) {
        Ok(m) => m,
        Err(e) => {
            set_human_error(state, &format!("IMPORT ERR: {e}"));
            return false;
        }
    };
    if !meta.is_file() {
        state.set_status_error("SELECT A FILE, NOT A FOLDER".to_string());
        return false;
    }
    if meta.len() == 0 {
        state.set_status_error("FILE IS EMPTY".to_string());
        return false;
    }
    let canon_str = strip_windows_verbatim_prefix(&canon.to_string_lossy());
    let low = ascii_lower(&canon_str);
    let is_video = low.ends_with(".mp4")
        || low.ends_with(".mov")
        || low.ends_with(".webm")
        || low.ends_with(".mkv")
        || low.ends_with(".m4v");
    let is_importable_shader = low.ends_with(".fs")
        || low.ends_with(".glsl")
        || low.ends_with(".frag")
        || low.ends_with(".hex")
        || low.ends_with(".gpl");
    let is_shader = is_importable_shader || low.ends_with(".wgsl");
    let is_scene = low.ends_with(".pkg") || low.ends_with(".bp-scene.json");
    let is_image = is_supported_image_ext(&low);
    if !is_video && !is_shader && !is_scene && !is_image {
        state.set_status_error("UNSUPPORTED FILE TYPE".to_string());
        return false;
    }
    // Enforce the 64 MiB image/shader import ceiling while allowing local streamed 4K videos.
    if !is_video && !is_scene && meta.len() > IMAGE_MAX_BYTES {
        state.set_status_error("FILE TOO LARGE — MAX 64 MB".to_string());
        return false;
    }

    let final_target = if is_importable_shader {
        let mut sink_out = Vec::new();
        let mut sink_err = Vec::new();
        let rc = import_single_file(&canon_str, None, env, &mut sink_out, &mut sink_err);
        if rc != 0 {
            let err_txt = String::from_utf8_lossy(&sink_err);
            set_human_error(state, &format!("IMPORT ERR: {}", err_txt.trim()));
            return false;
        }
        let stem = canon
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported");
        let wgsl_dest = PathBuf::from(env.imported_shaders_dir()).join(format!("{stem}.wgsl"));
        if wgsl_dest.exists() {
            wgsl_dest.to_string_lossy().into_owned()
        } else {
            let label = stem.to_ascii_uppercase();
            state.set_status_info(format!("IMPORTED {label}"));
            return true;
        }
    } else {
        canon_str.clone()
    };

    let kind = if is_video {
        ItemKind::Video
    } else if is_shader {
        ItemKind::Shader
    } else if is_scene {
        ItemKind::Scene
    } else {
        ItemKind::Image
    };

    let (final_target, title, item_w, item_h, local_image, item_tags, ratio) = if is_video {
        let cfg_path = env.config_path();
        let original = match load_config_checked(&cfg_path) {
            Ok(c) => c,
            Err(e) => {
                set_human_error(state, &format!("IMPORT ERR: {e}"));
                return false;
            }
        };
        let mut next_cfg = original.clone();
        let video = match next_cfg.register_local_video_fast(&canon, None) {
            Ok(v) => v,
            Err(e) => {
                set_human_error(state, &format!("IMPORT ERR: {e}"));
                return false;
            }
        };
        if let Err(e) = save_config_checked(&cfg_path, &next_cfg, Some(&original)) {
            set_human_error(state, &format!("IMPORT SAVE ERR: {e}"));
            return false;
        }
        let ratio = match (video.width, video.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (h as f32 / w as f32).clamp(0.58, 1.28),
            _ => 0.5625,
        };
        (
            video.path,
            video.title.to_ascii_uppercase(),
            video.width.unwrap_or(0),
            video.height.unwrap_or(0),
            video.poster_path.filter(|pp| Path::new(pp).is_file()),
            vec!["video".to_string(), "local".to_string()],
            ratio,
        )
    } else {
        let title = Path::new(&final_target)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("IMPORTED")
            .to_ascii_uppercase();
        (
            final_target,
            title,
            0,
            0,
            if kind == ItemKind::Image {
                Some(canon_str)
            } else {
                None
            },
            Vec::new(),
            0.86,
        )
    };

    if let Some((&existing_id, _)) = sources_by_id
        .iter()
        .find(|(_, src)| ascii_lower(&src.target) == ascii_lower(&final_target))
        && let Some(&existing_idx) = item_idx_by_id.get(&existing_id)
    {
        state.selected_idx = existing_idx;
        state.selected_asset_id = Some(existing_id);
        state.set_status_info(format!("IMPORTED {title}"));
        return true;
    }

    let mut id = asset_id_from_key(&final_target);
    while sources_by_id.contains_key(&id) || item_idx_by_id.contains_key(&id) {
        id = id.wrapping_add(1).max(1);
    }
    let idx = state.items.len();
    state.items.push(LibraryItem {
        id,
        title: title.clone(),
        kind,
        source: ItemSource::Local,
        rating: ContentRating::Sfw,
        width: item_w,
        height: item_h,
        tags: item_tags,
        category: None,
        luma: None,
        colors: Vec::new(),
        thumb_image_id: 0,
        lqip_image_id: 0,
        sharp_alpha: 1.0,
        height_ratio: ratio,
    });
    sources_by_id.insert(
        id,
        LibrarySource {
            target: final_target,
            local_image,
            cached_object_path: None,
            thumb_url: None,
            catalog_v1: None,
            catalog_v2: None,
            wallhaven_item: None,
            extra_source_item: None,
            fallback_variant: idx,
        },
    );
    item_idx_by_id.insert(id, idx);
    state.selected_idx = idx;
    state.selected_asset_id = Some(id);
    state.mark_library_dirty();
    state.sync_layout();
    state.set_status_info(format!("IMPORTED {title}"));
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ApplySignature {
    asset_id: AssetId,
    target_display: String,
    fit_mode: FitMode,
    render_scale_bits: u32,
    fps_limit: u32,
    fx_speed_bits: u32,
    depth_ai_enabled: bool,
    pause_fullscreen: bool,
    pause_battery: bool,
    fx_packed: Vec<u8>,
}

#[derive(Clone, Debug)]
struct InFlightApply {
    sig: ApplySignature,
    applied_fx: PersistedFxConfig,
}

fn current_apply_signature(
    state: &GuiState,
    asset_id: AssetId,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
) -> ApplySignature {
    let fx = build_studio_fx_v2(state, base_fx, fx_touched);
    ApplySignature {
        asset_id,
        target_display: state.target_display.clone(),
        fit_mode: state.fit_mode,
        render_scale_bits: state.render_scale.to_bits(),
        fps_limit: state.fps_limit,
        fx_speed_bits: state.fx_speed.to_bits(),
        depth_ai_enabled: state.depth_ai_enabled,
        pause_fullscreen: state.pause_fullscreen,
        pause_battery: state.pause_battery,
        fx_packed: bp_core::effects::pack_fx_params_v2(&fx),
    }
}

fn current_in_flight_apply(
    state: &GuiState,
    asset_id: AssetId,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
) -> InFlightApply {
    let fx = build_studio_fx_v2(state, base_fx, fx_touched);
    InFlightApply {
        sig: ApplySignature {
            asset_id,
            target_display: state.target_display.clone(),
            fit_mode: state.fit_mode,
            render_scale_bits: state.render_scale.to_bits(),
            fps_limit: state.fps_limit,
            fx_speed_bits: state.fx_speed.to_bits(),
            depth_ai_enabled: state.depth_ai_enabled,
            pause_fullscreen: state.pause_fullscreen,
            pause_battery: state.pause_battery,
            fx_packed: bp_core::effects::pack_fx_params_v2(&fx),
        },
        applied_fx: PersistedFxConfig::from(&fx),
    }
}

fn remove_cached_file_logged(path: &Path) -> bool {
    match crate::catalog_runtime::remove_file_retry(path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            eprintln!("rastra: failed to remove purged cache file {}: {e}", path.display());
            false
        }
    }
}

/// Delete on-disk cached thumbnail and Wallhaven/ExtraSource master files for a purged item,
/// strictly bounded inside canonical `cache_root`.
fn delete_purged_source_disk_files(src: &LibrarySource, cache_root: &Path, env: &AppEnv) {
    let Ok(cache_canon) = fs::canonicalize(cache_root) else {
        return;
    };
    if let Some(url) = src.thumb_url.as_deref()
        && !url.is_empty()
    {
        let thumb_file = cache_root
            .join("thumbs")
            .join(format!("{:016x}.bin", asset_id_from_key(url)));
        remove_cache_bounded_file(&thumb_file, &cache_canon);
    }
    if let Some((wh_id, wh_url)) = &src.wallhaven_item {
        let wh_master = wallhaven_master_cache_path(wh_id, wh_url, env);
        remove_cache_bounded_file(&wh_master, &cache_canon);
    }
    if let Some((ex_id, ex_url)) = &src.extra_source_item {
        let ex_master = extra_source_master_cache_path(ex_id, ex_url, env);
        remove_cache_bounded_file(&ex_master, &cache_canon);
    }
    if let Some(cached_obj) = &src.cached_object_path
        && (src.wallhaven_item.is_some() || src.extra_source_item.is_some())
    {
        remove_cache_bounded_file(cached_obj, &cache_canon);
    }
}

/// Select the theme's default built-in shader item via `sources_by_id` (falling back to
/// `GuiState::select_default_shader_fallback`) when a Studio hero is purged.
fn select_theme_default_shader(
    state: &mut GuiState,
    sources_by_id: &HashMap<AssetId, LibrarySource>,
) {
    let target_shader = format!("shader:{}", default_theme_shader(state.theme_id));
    if let Some(aid) = state.items.iter().find_map(|it| {
        sources_by_id
            .get(&it.id)
            .filter(|s| s.target == target_shader)
            .map(|_| it.id)
    }) {
        state.select_asset(aid);
    } else {
        state.select_default_shader_fallback();
    }
}

/// Strict Instant Purge when stepping down `ContentPurity` (`NSFW -> SKETCHY -> SFW`):
/// removes disallowed items from `state.items` & `sources_by_id`, clears `filter_cache`,
/// frees GPU slots in `GpuThumbLru`, deletes cached thumb & master files on disk, bumps worker
/// generations & drains pending queues, and resets Studio hero to the theme default shader
/// if the purged item was open in Studio.
#[allow(clippy::too_many_arguments)]
fn apply_purity_step_down_purge(
    purged_ids: &[AssetId],
    hero_or_sel_purged: bool,
    next_purity: ContentPurity,
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    pres: &mut Presenter,
    thumb_pipe: &mut ThumbPipeline,
    wh_worker: &mut WallhavenWorker,
    wh_loaded_sig: &mut Option<WallhavenQuerySig>,
    extra_worker: &mut ExtraSourcesWorker,
    apply_worker: &ApplyWorker,
    ipc_busy_since: &mut Option<Instant>,
    in_flight_apply_asset: &mut Option<AssetId>,
    in_flight_apply_sig: &mut Option<InFlightApply>,
    master_resolver: &mut MasterResolver,
    preview_engine: &mut StudioPreviewEngine,
    non_sfw_ledger: &mut NonSfwLedger,
    cache_root: &Path,
    env: &AppEnv,
    preview_dirty: &mut bool,
) -> usize {
    // 0. Collect candidate purged IDs and paths BEFORE cancelling workers or deleting files.
    let mut all_purged: HashSet<AssetId> = purged_ids.iter().copied().collect();
    let mut purged_path_keys: HashSet<String> = HashSet::new();
    for (&aid, rec) in &non_sfw_ledger.by_id {
        if !next_purity.allows(rec.rating) {
            all_purged.insert(aid);
            if let Some(mp) = &rec.master_disk_path {
                purged_path_keys.insert(norm_path_key(mp));
            }
            for cp in &rec.cached_object_paths {
                purged_path_keys.insert(norm_path_key(cp));
            }
        }
    }
    for sv in &state.saved_items {
        let low_p = norm_path_key(Path::new(&sv.path));
        if !next_purity.allows(sv.rating)
            || all_purged.contains(&sv.id)
            || purged_path_keys.contains(&low_p)
        {
            all_purged.insert(sv.id);
        }
    }

    // 1. Cancel & synchronize ALL background downloaders BEFORE deleting any disk files or
    //    dropping ledger entries so no in-flight worker can publish a disallowed file after purge.
    let in_flight_allowed = in_flight_apply_asset.is_none_or(|aid| {
        !all_purged.contains(&aid)
            && (state
                .items
                .iter()
                .any(|it| it.id == aid && next_purity.allows(it.rating))
                || state
                    .saved_items
                    .iter()
                    .any(|sv| sv.id == aid && next_purity.allows(sv.rating)))
    });
    if !in_flight_allowed {
        apply_worker.cancel();
        state.ipc_busy = false;
        *ipc_busy_since = None;
        *in_flight_apply_asset = None;
        *in_flight_apply_sig = None;
        state.clear_status_tag(StatusTag::Applying);
    } else {
        apply_worker.sync_commit_gate();
    }
    if !all_purged.is_empty() || hero_or_sel_purged {
        master_resolver.cancel_master();
    } else {
        master_resolver.sync_commit_gate();
    }
    wh_worker.cancel_and_drain();
    *wh_loaded_sig = None;
    state.wallhaven_searching = false;
    state.wallhaven_loading_more = false;
    extra_worker.purge_and_set_purity(next_purity.into());
    state.extra_loading_space = false;
    state.extra_loading_konachan = false;
    state.extra_loading_alphacoders = false;
    thumb_pipe.worker.bump_generation_and_drain();

    let cache_canon = match fs::canonicalize(cache_root) {
        Ok(c) => Some(c),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!(
                "rastra: canonicalize cache_root {} failed during purge (fail-closed): {e}",
                cache_root.display()
            );
            None
        }
    };

    // 2. Purge all tracked non-SFW records exceeding `next_purity`, including items that
    //    previously rotated out of `state.items` and were re-discovered in `saved_items` from disk.
    //    Fail closed: only drop ledger entries whose disk files were confirmed deleted/absent.
    let drained_records = non_sfw_ledger.purge_matching(
        |rec| !next_purity.allows(rec.rating),
        |rec| delete_non_sfw_record_disk_files(rec, cache_root, env),
        cache_root,
    );
    for (aid, rec) in &drained_records {
        all_purged.insert(*aid);
        if let Some(mp) = &rec.master_disk_path {
            purged_path_keys.insert(norm_path_key(mp));
        }
        for cp in &rec.cached_object_paths {
            purged_path_keys.insert(norm_path_key(cp));
        }
    }

    // 3. Also purge any `saved_items` matching a disallowed rating or drained disk path.
    for sv in &state.saved_items {
        let low_p = norm_path_key(Path::new(&sv.path));
        if !next_purity.allows(sv.rating)
            || all_purged.contains(&sv.id)
            || purged_path_keys.contains(&low_p)
        {
            all_purged.insert(sv.id);
            let removed = match cache_canon.as_deref() {
                Some(canon) => remove_cache_bounded_file(Path::new(&sv.path), canon),
                None => is_confirmed_not_found(Path::new(&sv.path)),
            };
            if !removed && sv.rating != ContentRating::Sfw {
                non_sfw_ledger.record_locked_saved_file(
                    sv.id,
                    sv.source,
                    sv.rating,
                    Path::new(&sv.path),
                    cache_root,
                );
            }
        }
    }

    for &aid in &all_purged {
        if let Some(slot) = thumb_pipe.lru.remove(aid) {
            pres.free_image(slot);
        }
        preview_engine.forget_hero(aid);
        if let Some(src) = sources_by_id.remove(&aid) {
            delete_purged_source_disk_files(&src, cache_root, env);
        }
    }
    *item_idx_by_id = rebuild_item_index_map(&state.items);

    let cur_cfg = load_config_fast(env);
    refresh_saved_items_with_ledger(state, sources_by_id, &cur_cfg, env, None, Some(non_sfw_ledger));
    state.saved_items.retain(|sv| !all_purged.contains(&sv.id));

    let sel_was_purged = hero_or_sel_purged
        || state
            .effective_selected_id()
            .is_some_and(|sid| all_purged.contains(&sid));
    let hero_still_allowed = preview_engine.uploaded_hero_id().is_none_or(|hid| {
        !all_purged.contains(&hid)
            && (state
                .items
                .iter()
                .any(|it| it.id == hid && next_purity.allows(it.rating))
                || state
                    .saved_items
                    .iter()
                    .any(|sv| sv.id == hid && next_purity.allows(sv.rating)))
    });
    if sel_was_purged || !hero_still_allowed {
        master_resolver.cancel_shader();
        master_resolver.cancel_depth();
        if sel_was_purged {
            select_theme_default_shader(state, sources_by_id);
        }
        preview_engine.release_hero(pres, state);
        *preview_dirty = true;
    }
    all_purged.len()
}

/// Immediately purge any `ContentRating::Nsfw` Wallhaven items, GPU slots, disk cache files,
/// `saved_items` entries (including rotated-out items), and Studio hero whenever the user clears
/// their personal Wallhaven API key (since keyless Wallhaven is strictly capped to `Sketchy`).
#[allow(clippy::too_many_arguments)]
fn purge_wallhaven_nsfw_on_key_cleared(
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    pres: &mut Presenter,
    thumb_pipe: &mut ThumbPipeline,
    wh_worker: &mut WallhavenWorker,
    wh_loaded_sig: &mut Option<WallhavenQuerySig>,
    apply_worker: &ApplyWorker,
    ipc_busy_since: &mut Option<Instant>,
    in_flight_apply_asset: &mut Option<AssetId>,
    in_flight_apply_sig: &mut Option<InFlightApply>,
    master_resolver: &mut MasterResolver,
    preview_engine: &mut StudioPreviewEngine,
    non_sfw_ledger: &mut NonSfwLedger,
    cache_root: &Path,
    env: &AppEnv,
    preview_dirty: &mut bool,
) {
    wh_worker.cancel_and_drain();
    *wh_loaded_sig = None;
    state.wallhaven_searching = false;
    state.wallhaven_loading_more = false;

    let mut hero_or_sel_purged = state
        .effective_selected_id()
        .and_then(|id| item_idx_by_id.get(&id))
        .and_then(|&idx| state.items.get(idx))
        .is_some_and(|it| {
            it.source == ItemSource::Wallhaven && it.rating == ContentRating::Nsfw
        })
        || preview_engine
            .uploaded_hero_id()
            .and_then(|id| item_idx_by_id.get(&id))
            .and_then(|&idx| state.items.get(idx))
            .is_some_and(|it| {
                it.source == ItemSource::Wallhaven && it.rating == ContentRating::Nsfw
            });

    let mut all_purged: HashSet<AssetId> = state.purge_wallhaven_nsfw_items().into_iter().collect();
    let mut purged_path_keys: HashSet<String> = HashSet::new();
    for (&aid, rec) in &non_sfw_ledger.by_id {
        if rec.source == ItemSource::Wallhaven && rec.rating == ContentRating::Nsfw {
            all_purged.insert(aid);
            if let Some(mp) = &rec.master_disk_path {
                purged_path_keys.insert(norm_path_key(mp));
            }
            for cp in &rec.cached_object_paths {
                purged_path_keys.insert(norm_path_key(cp));
            }
        }
    }
    for sv in &state.saved_items {
        let low_p = norm_path_key(Path::new(&sv.path));
        if (sv.source == ItemSource::Wallhaven && sv.rating == ContentRating::Nsfw)
            || all_purged.contains(&sv.id)
            || purged_path_keys.contains(&low_p)
        {
            all_purged.insert(sv.id);
        }
    }

    if all_purged.is_empty() {
        return;
    }

    // Cancel & synchronize all downloaders BEFORE deleting files or dropping ledger entries.
    let in_flight_wh_nsfw = in_flight_apply_asset.is_some_and(|aid| all_purged.contains(&aid));
    if in_flight_wh_nsfw {
        apply_worker.cancel();
        state.ipc_busy = false;
        *ipc_busy_since = None;
        *in_flight_apply_asset = None;
        *in_flight_apply_sig = None;
        state.clear_status_tag(StatusTag::Applying);
    } else {
        apply_worker.sync_commit_gate();
    }
    master_resolver.cancel_master();
    thumb_pipe.worker.bump_generation_and_drain();

    let cache_canon = match fs::canonicalize(cache_root) {
        Ok(c) => Some(c),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!(
                "rastra: canonicalize cache_root {} failed during key-clear purge (fail-closed): {e}",
                cache_root.display()
            );
            None
        }
    };

    let drained_records = non_sfw_ledger.purge_matching(
        |rec| rec.source == ItemSource::Wallhaven && rec.rating == ContentRating::Nsfw,
        |rec| delete_non_sfw_record_disk_files(rec, cache_root, env),
        cache_root,
    );
    for (aid, rec) in &drained_records {
        all_purged.insert(*aid);
        if let Some(mp) = &rec.master_disk_path {
            purged_path_keys.insert(norm_path_key(mp));
        }
        for cp in &rec.cached_object_paths {
            purged_path_keys.insert(norm_path_key(cp));
        }
    }

    for sv in &state.saved_items {
        let low_p = norm_path_key(Path::new(&sv.path));
        if (sv.source == ItemSource::Wallhaven && sv.rating == ContentRating::Nsfw)
            || all_purged.contains(&sv.id)
            || purged_path_keys.contains(&low_p)
        {
            all_purged.insert(sv.id);
            let removed = match cache_canon.as_deref() {
                Some(canon) => remove_cache_bounded_file(Path::new(&sv.path), canon),
                None => is_confirmed_not_found(Path::new(&sv.path)),
            };
            if !removed && sv.rating != ContentRating::Sfw {
                non_sfw_ledger.record_locked_saved_file(
                    sv.id,
                    sv.source,
                    sv.rating,
                    Path::new(&sv.path),
                    cache_root,
                );
            }
        }
    }

    if state
        .effective_selected_id()
        .is_some_and(|sid| all_purged.contains(&sid))
        || preview_engine
            .uploaded_hero_id()
            .is_some_and(|hid| all_purged.contains(&hid))
    {
        hero_or_sel_purged = true;
    }

    for &aid in &all_purged {
        if let Some(slot) = thumb_pipe.lru.remove(aid) {
            pres.free_image(slot);
        }
        preview_engine.forget_hero(aid);
        if let Some(src) = sources_by_id.remove(&aid) {
            delete_purged_source_disk_files(&src, cache_root, env);
        }
    }
    *item_idx_by_id = rebuild_item_index_map(&state.items);
    let cur_cfg = load_config_fast(env);
    refresh_saved_items_with_ledger(state, sources_by_id, &cur_cfg, env, None, Some(non_sfw_ledger));
    state.saved_items.retain(|sv| !all_purged.contains(&sv.id));
    if hero_or_sel_purged {
        master_resolver.cancel_shader();
        master_resolver.cancel_depth();
        select_theme_default_shader(state, sources_by_id);
        preview_engine.release_hero(pres, state);
        *preview_dirty = true;
    }
}

/// Switch GUI views while enforcing GUI RAM budgets:
/// - Leaving `GuiView::Studio` frees `HERO_IMAGE_SLOT` and clears `preview_engine` hero state.
/// - Leaving `GuiView::Library` trims `GpuThumbLru` down to `4 MiB` (keeping selected item).
#[allow(clippy::too_many_arguments)]
fn switch_gui_view(
    next_view: GuiView,
    state: &mut GuiState,
    pres: &mut Presenter,
    preview_engine: &mut StudioPreviewEngine,
    master_resolver: &mut MasterResolver,
    thumb_pipe: &mut ThumbPipeline,
    item_idx_by_id: &HashMap<AssetId, usize>,
    generation: u64,
) {
    let prev_view = state.view;
    if prev_view == next_view {
        state.set_view(next_view);
        return;
    }
    if prev_view == GuiView::Studio {
        master_resolver.cancel_master();
        master_resolver.cancel_shader();
        master_resolver.cancel_depth();
        preview_engine.release_hero(pres, state);
    }
    if prev_view == GuiView::Library {
        let keep = state.effective_selected_id();
        thumb_pipe.trim_to_bytes(
            pres,
            state,
            item_idx_by_id,
            INACTIVE_GPU_THUMB_BUDGET_BYTES,
            keep,
            generation,
        );
    }
    state.set_view(next_view);
}

/// Entry point for `rastra [gui] [--headless-render <out.png> --frames N --view ... --theme ...]`.
pub fn run_gui(
    ga: &GuiArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if !bp_ui::has_native_presenter() {
        let _ = writeln!(
            err,
            "BP_ERR_UNSUPPORTED: native GPU presenter not available on this target"
        );
        return 1;
    }

    // Headless QA path remains 100% synchronous and deterministic (`O2.1`).
    if let Some(out_png) = &ga.headless_out {
        let cfg = load_and_prune_gui_config(env);
        let (mut state, mut sources_by_id, mut v2_ctx, catalog_tier, _has_real_monitors) =
            build_gui_state_and_sources(ga, &cfg, host, env);
        let cache_root = PathBuf::from(env.catalog_cache_dir());
        bp_core::depth_engine::cleanup_stale_downloading_marker(&cache_root);
        state.depth_model_state =
            core_depth_status_to_ui(&bp_core::depth_engine::model_status_fast(&cache_root));
        let mut item_idx_by_id = rebuild_item_index_map(&state.items);
        let mut thumb_pipe = ThumbPipeline::new(cache_root.clone());
        let mut preview_engine = StudioPreviewEngine::new(env.is_windows());
        preview_engine.set_sync_local_decode(true);
        let fx_touched = false;

        let w_pt = ga.width.max(640);
        let h_pt = ga.height.max(420);
        let scale = ga.scale.clamp(1.0, 3.0);
        let w_px = (w_pt as f32 * scale).round() as u32;
        let h_px = (h_pt as f32 * scale).round() as u32;

        let mut ui_ctx = match UiContext::init(w_pt as f32, h_pt as f32) {
            Ok(ctx) => ctx,
            Err(rc) => {
                let _ = writeln!(err, "clay init failed (code {rc})");
                return 1;
            }
        };
        let (arena_used, arena_cap) = (ui_ctx.arena_used(), ui_ctx.arena_capacity());
        let mut pres = match Presenter::new_headless(w_px, h_px, scale) {
            Ok(p) => p,
            Err(msg) => {
                let _ = writeln!(err, "headless presenter init failed: {msg}");
                return 1;
            }
        };

        preview_engine.upload_initial_hero(
            &mut pres,
            &mut state,
            &sources_by_id,
            &cfg.fx,
            fx_touched,
            host,
            env,
        );
        if state.view == GuiView::Library && state.items.len() > 5 {
            state.selected_idx = 5;
            state.selected_asset_id = Some(state.items[5].id);
        }
        state.sync_layout();

        // Pump the real async LRU thumbnail pipeline in headless Library mode (offline-deterministic).
        if state.view == GuiView::Library {
            let win = state.masonry.visible_window(
                state.scroll_y,
                state.viewport_h,
                bp_ui::virtual_grid::DEFAULT_OVERSCAN_PX,
            );
            // Bake real GPU shader thumbnails for visible built-in shaders within a bounded budget.
            let bake_deadline = Instant::now() + Duration::from_millis(1800);
            for card in &win.cards {
                if Instant::now() >= bake_deadline {
                    break;
                }
                if let Some(src) = sources_by_id.get_mut(&card.asset_id)
                    && src.local_image.is_none()
                    && let Some(sid) = match_builtin_shader_id(&src.target)
                    && let Some(p) =
                        bake_shader_thumb_file(&cache_root, sid, host, env.os_shader_tag())
                {
                    src.local_image = Some(p.to_string_lossy().into_owned());
                }
            }
            host.preview_release();
            let mut target_count = win.cards.len();
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                let rejected = thumb_pipe.drain_rejected_space_items(
                    &mut pres,
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    win.generation,
                );
                if rejected > 0 {
                    target_count = target_count.saturating_sub(rejected);
                }
                let resident = thumb_pipe.sync_visible(
                    &mut pres,
                    &mut state,
                    &win,
                    &mut sources_by_id,
                    &mut v2_ctx,
                    &item_idx_by_id,
                    false,
                    true,
                );
                if resident >= target_count {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        } else if state.view == GuiView::Studio && state.studio_drawer_open {
            let target_count = state.visible_saved_items().len().min(16);
            let deadline = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < deadline {
                let out = thumb_pipe.sync_saved_drawer_budgeted(
                    &mut pres,
                    &mut state,
                    &mut sources_by_id,
                    &mut v2_ctx,
                    &item_idx_by_id,
                    1,
                    None,
                );
                if out.resident >= target_count && !out.has_pending {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        let out_path = Path::new(out_png);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = fs::create_dir_all(parent)
        {
            let _ = writeln!(err, "failed to create output dir: {e}");
            host.preview_release();
            return 1;
        }

        // Step motion springs cleanly for `ga.frames` frames; render the final lifetime-bound Frame.
        let total_frames = ga.frames.max(1);
        for _ in 0..total_frames.saturating_sub(1) {
            state.motion.step(1.0 / 60.0, state.ipc_busy);
            let (_frame, _hits, _win) = ui_ctx.build_frame_with_window(&state, 1.0 / 60.0);
        }
        state.motion.step(1.0 / 60.0, state.ipc_busy);
        let render_res = {
            let (frame, _hits, _win) = ui_ctx.build_frame_with_window(&state, 1.0 / 60.0);
            pres.render_headless_png(&frame, w_px, h_px, scale, out_path)
        };
        if let Err(rc) = render_res {
            let _ = writeln!(err, "headless GUI render failed (code {rc})");
            host.preview_release();
            return 1;
        }
        let gpu_bytes = pres.gpu_bytes();
        let thumb_used = thumb_pipe.gpu_used_bytes();
        let thumb_budget = thumb_pipe.gpu_budget_bytes();
        host.preview_release();
        let file_bytes = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
        let _ = writeln!(
            out,
            "Rendered GUI ({:?}, {:?}, {}x{}@{}x, {} frames, catalog={} items={}) -> {} ({file_bytes} bytes, clay={arena_used}/{arena_cap} B, gpu={gpu_bytes} B, thumb_lru={thumb_used}/{thumb_budget} B)",
            state.view,
            state.theme_id,
            w_pt,
            h_pt,
            scale,
            ga.frames,
            catalog_tier,
            state.items.len(),
            out_png
        );
        return 0;
    }

    // Live interactive window mode (`rastra` / `rastra gui`) — Stage 1: Instant Window Open (`O2.1`).
    // Open window, initialize Clay & presenter, and Present Frame 0 IMMEDIATELY using only minimal
    // config (zero catalog JSON/LZ4, local scans, config pruning, monitor enum, depth check, or workers).
    let start_t = Instant::now();
    let mut cfg = load_config_fast(env);
    let (mut state, mut sources_by_id) =
        build_minimal_startup_state(ga, &cfg, host.prefers_reduced_motion());
    let mut v2_ctx: Option<CatalogV2Context> = None;
    let mut has_real_monitors = false;
    let mut item_idx_by_id = rebuild_item_index_map(&state.items);
    let mut fx_touched = false;

    let w_pt = ga.width.max(1120);
    let h_pt = ga.height.max(680);
    let mut ui_ctx = match UiContext::init(w_pt as f32, h_pt as f32) {
        Ok(ctx) => ctx,
        Err(rc) => {
            let _ = writeln!(err, "clay init failed (code {rc})");
            return 1;
        }
    };
    let mut pres = match Presenter::new_window(w_pt, h_pt, "Rastra") {
        Ok(p) => p,
        Err(msg) => {
            let _ = writeln!(err, "GUI window init failed: {msg}");
            return 1;
        }
    };
    let (ww, wh, ws) = pres.window_size();
    state.viewport_w = ww.max(640) as f32;
    state.viewport_h = wh.max(420) as f32;
    state.ui_scale = sanitize_live_ui_scale(ws);
    state.sync_layout();

    let mut ui_inspector = UiTestInspector::from_env();
    let mut frame_id: u64 = 0;
    let mut present_id: u64 = 0;

    // Render and Present Frame 0 IMMEDIATELY (zero blocking `upload_initial_hero` / CPU synth).
    let (mut last_hits, mut last_window) = {
        frame_id = frame_id.wrapping_add(1);
        let (frame, hits, window) = ui_ctx.build_frame_with_window(&state, 1.0 / 60.0);
        if let Err(rc) = pres.present(&frame, state.ui_scale) {
            let _ = writeln!(err, "GUI initial present failed (code {rc})");
            host.preview_release();
            return 1;
        }
        present_id = present_id.wrapping_add(1);
        (hits, window)
    };
    if let Some(insp) = ui_inspector.as_mut() {
        insp.on_present(
            frame_id,
            present_id,
            &state,
            pres.preview_pending(),
            &last_hits,
            Instant::now(),
        );
    }
    if std::env::var_os("RASTRA_PERF_LOG").is_some() {
        let _ = writeln!(
            out,
            "GUI first interactive present: {:.2} ms",
            start_t.elapsed().as_secs_f64() * 1000.0
        );
    }

    // Stage 2 (immediately after first Present): spawn background hydration + async workers (`O2.1`/`O2.2`).
    let wake = Arc::new(WakeSignal::new());
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let mut hydration_worker =
        StartupHydrationWorker::spawn(1, ga.clone(), env.clone(), Arc::clone(&wake));
    let mut applied_hydration_gen: u64 = 0;
    let mut hydration_done = false;
    let mut user_edits = StartupUserEdits::default();
    let monitor_probe = MonitorProbeWorker::spawn(Arc::clone(&wake));

    let mut thumb_pipe = ThumbPipeline::new_with_wake(cache_root.clone(), Some(Arc::clone(&wake)));
    let mut preview_engine = StudioPreviewEngine::new(env.is_windows());
    preview_engine.set_async_shader_compile(true);
    let daemon_ipc = DaemonIpcWorker::spawn_with_wake(ga.socket_path.clone(), Some(Arc::clone(&wake)));
    daemon_ipc.request_telemetry();

    let mut secret_origins = GuiSecretOrigins {
        wallhaven: WallhavenKeyOrigin::None,
        alphacoders: WallhavenKeyOrigin::None,
        konachan_persist: cfg.konachan_enabled,
    };
    let apply_worker = ApplyWorker::spawn_with_wake(Some(Arc::clone(&wake)));
    let mut master_resolver = MasterResolver::spawn_with_wake(Some(Arc::clone(&wake)));
    let mut wh_worker = WallhavenWorker::spawn_with_wake(None, Some(Arc::clone(&wake)));
    let mut extra_worker =
        ExtraSourcesWorker::spawn_with_wake(build_extra_source_config(&state), Some(Arc::clone(&wake)));
    extra_worker.set_purity(state.content_purity.into());
    let mut shader_baker =
        ShaderThumbBaker::spawn_with_wake(cache_root.clone(), env.os_shader_tag(), Some(Arc::clone(&wake)));
    let mut wh_loaded_sig: Option<WallhavenQuerySig> = None;
    let mut wh_seed: Option<String> = None;
    let mut wh_silent_startup = false;
    let mut wh_rate_limit_until = Instant::now();
    let mut extra_backoff_until = [Instant::now(); 4];
    let mut last_extra_sig = (
        state.query.trim().to_string(),
        state.content_purity,
        state.content_purity == ContentPurity::Nsfw && state.nsfw_only,
    );
    let mut non_sfw_ledger = NonSfwLedger::load_from_cache_root(&cache_root);
    let mut active_pinned_catalog_id: Option<String> = None;
    let mut network_sources_booted = false;
    let mut was_minimized = false;

    let mut detents = DetentTracker::default();
    let mut config_saver = DebouncedConfigSaver::for_live_session(ga.theme.is_none());
    let mut events = [BpUiEvent::default(); 64];
    let mut last_cursor: Option<(f32, f32)> = None;
    let mut scroll_hover_dirty = false;
    let mut active_slider_rect: (f32, f32) = (0.0, 1.0);
    let mut preview_dirty = state.view == GuiView::Studio;
    let mut preview_animated = false;
    let mut frame_dirty = false;
    let mut last_input_at = start_t;
    let mut last_tick = start_t;
    let mut last_preview_tick = start_t - Duration::from_secs(1);
    let mut last_ipc_poll = start_t;
    let mut last_depth_dl_poll = start_t;
    let mut ipc_busy_since: Option<Instant> = None;
    let mut in_flight_apply_asset: Option<AssetId> = None;
    let mut in_flight_apply_sig: Option<InFlightApply> = None;
    let mut pause_ipc_pending = false;
    let mut autostart_ipc_pending = false;
    let mut exit_code: u8 = 0;

    while !state.quit_requested {
        let loop_t0 = Instant::now();
        let now = loop_t0;
        let real_dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
        let dt = real_dt.max(0.001);
        last_tick = now;
        let _ = wake.take();

        // 1. Drain window geometry & user input FIRST (`O2.2`: input -> state -> layout -> present -> upload).
        // Per-frame live window size & DPI sync (`A01`/`A05`, `D03-P1-08/09`):
        // skip `0x0` minimized rects so layout does not collapse while minimized.
        let (live_w, live_h, live_s) = pres.window_size();
        if live_w > 0 && live_h > 0 {
            let restored = was_minimized;
            was_minimized = false;
            let next_w = live_w.max(640) as f32;
            let next_h = live_h.max(420) as f32;
            let next_s = sanitize_live_ui_scale(live_s);
            if restored
                || (next_w - state.viewport_w).abs() > 0.5
                || (next_h - state.viewport_h).abs() > 0.5
                || (next_s - state.ui_scale).abs() > 0.01
            {
                state.viewport_w = next_w;
                state.viewport_h = next_h;
                state.ui_scale = next_s;
                state.sync_layout();
                preview_dirty = true;
                frame_dirty = true;
            }
        } else if !was_minimized {
            was_minimized = true;
            let keep = state.effective_selected_id();
            thumb_pipe.trim_to_bytes(
                &mut pres,
                &mut state,
                &item_idx_by_id,
                INACTIVE_GPU_THUMB_BUDGET_BYTES,
                keep,
                last_window.generation,
            );
        }

        let n = pres.poll_events(&mut events);
        if n > 0 {
            last_input_at = now;
            frame_dirty = true;
        }
        for ev in &events[..n] {
            let shift = (ev.mods & BP_MOD_SHIFT) != 0;
            let (px, py) = scale_event_point(ev.x, ev.y, state.ui_scale);
            match ev.ev_type {
                BP_EV_CLOSE => state.quit_requested = true,
                BP_EV_RESIZE => {
                    let (rw, rh, rs) = pres.window_size();
                    if rw > 0 && rh > 0 {
                        state.active_drag = ActiveDrag::None;
                        state.viewport_w = rw.max(640) as f32;
                        state.viewport_h = rh.max(420) as f32;
                        state.ui_scale = sanitize_live_ui_scale(rs);
                        state.sync_layout();
                        let max_chip = bp_ui::views::fx_chip_max_scroll_y(&state);
                        state.fx_state.chip_scroll_y =
                            state.fx_state.chip_scroll_y.clamp(0.0, max_chip);
                        let max_drawer = bp_ui::views::studio_drawer_max_scroll_y(&state);
                        state.studio_drawer_scroll_y =
                            state.studio_drawer_scroll_y.clamp(0.0, max_drawer);
                        preview_dirty = true;
                        maybe_trigger_wallhaven_infinite_scroll(
                            &mut state,
                            &mut wh_worker,
                            &wh_seed,
                            now,
                            wh_rate_limit_until,
                        );
                        maybe_trigger_extra_infinite_scroll(
                            &mut state,
                            &mut extra_worker,
                            now,
                            &extra_backoff_until,
                        );
                    }
                }
                BP_EV_DROP_ENTER => state.set_drag_over(true),
                BP_EV_DROP_LEAVE => state.set_drag_over(false),
                BP_EV_DROP_FILES => {
                    state.set_drag_over(false);
                    while let Some(dropped) = pres.take_dropped_path() {
                        if import_dropped_or_picked_path(
                            &dropped,
                            &mut state,
                            &mut sources_by_id,
                            &mut item_idx_by_id,
                            env,
                        ) {
                            cfg = load_config_fast(env);
                            refresh_saved_items_with_ledger(
                                &mut state,
                                &mut sources_by_id,
                                &cfg,
                                env,
                                Some(&dropped),
                                Some(&non_sfw_ledger),
                            );
                            preview_dirty = true;
                        }
                    }
                }
                BP_EV_SCROLL => {
                    let cursor_pt = last_cursor.or_else(|| {
                        (ev.x.abs() > 0.01 || ev.y.abs() > 0.01).then_some((px, py))
                    });
                    let in_studio_drawer = state.view == GuiView::Studio
                        && state.studio_drawer_open
                        && cursor_pt.is_some_and(|(cx, cy)| {
                            let (dx, dy, dw, dh) = bp_ui::views::studio_drawer_rect(&state);
                            cx >= dx && cx <= dx + dw && cy >= dy && cy <= dy + dh
                        });
                    let in_fx_slab = state.view == GuiView::Studio
                        && cursor_pt.is_some_and(|(cx, cy)| {
                            let (sx, sy, sw, sh) = bp_ui::views::fx_slab_rect(&state);
                            cx >= sx && cx <= sx + sw && cy >= sy && cy <= sy + sh
                        });
                    if in_studio_drawer {
                        let max_drawer = bp_ui::views::studio_drawer_max_scroll_y(&state);
                        state.studio_drawer_scroll_y =
                            (state.studio_drawer_scroll_y - ev.dy * 28.0).clamp(0.0, max_drawer);
                    } else if in_fx_slab {
                        let max_chip = bp_ui::views::fx_chip_max_scroll_y(&state);
                        state.fx_state.chip_scroll_y =
                            (state.fx_state.chip_scroll_y - ev.dy * 24.0).clamp(0.0, max_chip);
                    } else if !(state.view == GuiView::Studio && state.studio_drawer_open) {
                        let raw = (state.scroll_y - ev.dy * 24.0).max(0.0);
                        state.scroll_y = match state.view {
                            GuiView::Library => raw.min(state.masonry.max_scroll_y()),
                            GuiView::Studio => {
                                let max_studio = state.items.len().saturating_sub(5) as f32 * 30.0;
                                raw.min(max_studio)
                            }
                            GuiView::Displays => 0.0,
                        };
                    }
                    if last_cursor.is_some() {
                        scroll_hover_dirty = true;
                    }
                    maybe_trigger_wallhaven_infinite_scroll(
                        &mut state,
                        &mut wh_worker,
                        &wh_seed,
                        now,
                        wh_rate_limit_until,
                    );
                    maybe_trigger_extra_infinite_scroll(
                        &mut state,
                        &mut extra_worker,
                        now,
                        &extra_backoff_until,
                    );
                }
                BP_EV_KEY_DOWN => match ev.key_code {
                    BP_KEY_ESCAPE => {
                        let was_dragging = state.active_drag != ActiveDrag::None;
                        state.handle_escape();
                        if was_dragging {
                            preview_dirty = true;
                        }
                    }
                    BP_KEY_TAB if !state.has_text_input_focus() => {
                        let next_view = match (state.view, shift) {
                            (GuiView::Library, false) | (GuiView::Displays, true) => {
                                GuiView::Studio
                            }
                            (GuiView::Studio, false) | (GuiView::Library, true) => {
                                GuiView::Displays
                            }
                            (GuiView::Displays, false) | (GuiView::Studio, true) => {
                                GuiView::Library
                            }
                        };
                        switch_gui_view(
                            next_view,
                            &mut state,
                            &mut pres,
                            &mut preview_engine,
                            &mut master_resolver,
                            &mut thumb_pipe,
                            &item_idx_by_id,
                            last_window.generation,
                        );
                        match next_view {
                            GuiView::Library => state.sync_layout(),
                            GuiView::Studio => {
                                preview_engine.invalidate();
                                preview_dirty = true;
                            }
                            GuiView::Displays => {
                                monitor_probe.request_refresh();
                            }
                        }
                    }
                    BP_KEY_SPACE if !state.has_text_input_focus() && !state.filters_open => {
                        if !state.daemon_running {
                            state.set_status_info(
                                "WALLPAPER ENGINE OFFLINE — CLICK APPLY TO START".to_string(),
                            );
                        } else if !pause_ipc_pending {
                            pause_ipc_pending = true;
                            // Toggle manual pause only; auto-pause is read-only occlusion/battery state.
                            let next_paused = !state.daemon_paused;
                            daemon_ipc.request_pause(next_paused);
                        }
                    }
                    BP_KEY_LEFT
                        if state.view == GuiView::Library
                            && !state.has_text_input_focus()
                            && !state.filters_open =>
                    {
                        if let Some(aid) = state.step_library_selection(-1) {
                            user_edits.touched_selection = true;
                            cancel_studio_selection_jobs(
                                &mut master_resolver,
                                &mut preview_engine,
                                &mut pres,
                                Some(aid),
                            );
                            preview_dirty = true;
                        }
                    }
                    BP_KEY_RIGHT
                        if state.view == GuiView::Library
                            && !state.has_text_input_focus()
                            && !state.filters_open =>
                    {
                        if let Some(aid) = state.step_library_selection(1) {
                            user_edits.touched_selection = true;
                            cancel_studio_selection_jobs(
                                &mut master_resolver,
                                &mut preview_engine,
                                &mut pres,
                                Some(aid),
                            );
                            preview_dirty = true;
                            maybe_trigger_wallhaven_infinite_scroll(
                                &mut state,
                                &mut wh_worker,
                                &wh_seed,
                                now,
                                wh_rate_limit_until,
                            );
                            maybe_trigger_extra_infinite_scroll(
                                &mut state,
                                &mut extra_worker,
                                now,
                                &extra_backoff_until,
                            );
                        }
                    }
                    BP_KEY_UP if !state.has_text_input_focus() && !state.filters_open => {
                        let next_aid = if state.view == GuiView::Library {
                            state.step_library_selection(
                                -(bp_ui::virtual_grid::MASONRY_COLS as isize),
                            )
                        } else {
                            state.selected_idx = state.selected_idx.saturating_sub(1);
                            state.selected_asset_id =
                                state.items.get(state.selected_idx).map(|i| i.id);
                            state.ensure_studio_selection_visible();
                            state.selected_asset_id
                        };
                        if next_aid.is_some() {
                            user_edits.touched_selection = true;
                            cancel_studio_selection_jobs(
                                &mut master_resolver,
                                &mut preview_engine,
                                &mut pres,
                                next_aid,
                            );
                            preview_dirty = true;
                        }
                    }
                    BP_KEY_DOWN if !state.has_text_input_focus() && !state.filters_open => {
                        let next_aid = if state.view == GuiView::Library {
                            state.step_library_selection(bp_ui::virtual_grid::MASONRY_COLS as isize)
                        } else if state.selected_idx + 1 < state.items.len() {
                            state.selected_idx += 1;
                            state.selected_asset_id =
                                state.items.get(state.selected_idx).map(|i| i.id);
                            state.ensure_studio_selection_visible();
                            state.selected_asset_id
                        } else {
                            None
                        };
                        if next_aid.is_some() {
                            user_edits.touched_selection = true;
                            cancel_studio_selection_jobs(
                                &mut master_resolver,
                                &mut preview_engine,
                                &mut pres,
                                next_aid,
                            );
                            preview_dirty = true;
                            if state.view == GuiView::Library {
                                maybe_trigger_wallhaven_infinite_scroll(
                                    &mut state,
                                    &mut wh_worker,
                                    &wh_seed,
                                    now,
                                    wh_rate_limit_until,
                                );
                                maybe_trigger_extra_infinite_scroll(
                                    &mut state,
                                    &mut extra_worker,
                                    now,
                                    &extra_backoff_until,
                                );
                            }
                        }
                    }
                    BP_KEY_BACKSP if state.view == GuiView::Library => {
                        if state.wh_api_key_editing {
                            state.pop_wh_api_key_char();
                        } else if state.ac_api_key_editing {
                            state.pop_ac_api_key_char();
                        } else if state.search_open {
                            state.pop_query_char();
                        } else if state.import_open {
                            state.import_path.pop();
                        }
                    }
                    BP_KEY_BACKSP
                        if state.view == GuiView::Studio && state.fx_state.fx_search_focused =>
                    {
                        state.pop_fx_search_char();
                    }
                    BP_KEY_ENTER => {
                        if state.view == GuiView::Library && state.wh_api_key_editing {
                            let changed = state.commit_wh_api_key();
                            if changed {
                                user_edits.touched_wh_key = true;
                                secret_origins.wallhaven = WallhavenKeyOrigin::UserEdited;
                                let next_key = state
                                    .has_wallhaven_api_key()
                                    .then(|| state.wh_api_key_input.trim().to_string());
                                wh_worker.set_api_key(next_key.clone());
                                if next_key.is_none() {
                                    purge_wallhaven_nsfw_on_key_cleared(
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        &mut pres,
                                        &mut thumb_pipe,
                                        &mut wh_worker,
                                        &mut wh_loaded_sig,
                                        &apply_worker,
                                        &mut ipc_busy_since,
                                        &mut in_flight_apply_asset,
                                        &mut in_flight_apply_sig,
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut non_sfw_ledger,
                                        &cache_root,
                                        env,
                                        &mut preview_dirty,
                                    );
                                }
                                if flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                ) {
                                    state.set_status(if next_key.is_some() {
                                        "WALLHAVEN API KEY SAVED".to_string()
                                    } else {
                                        "WALLHAVEN API KEY CLEARED".to_string()
                                    });
                                }
                            }
                        } else if state.view == GuiView::Library && state.ac_api_key_editing {
                            let changed = state.commit_ac_api_key();
                            if changed {
                                user_edits.touched_ac_key = true;
                                secret_origins.alphacoders = WallhavenKeyOrigin::UserEdited;
                                extra_worker.update_config(build_extra_source_config(&state));
                                clear_extra_source_items(
                                    &mut state,
                                    &mut sources_by_id,
                                    &mut item_idx_by_id,
                                    Some(ExtraSourceKind::AlphaCoders),
                                );
                                state.alphacoders_page = 0;
                                state.alphacoders_has_more = false;
                                let saved = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.has_alphacoders_api_key() {
                                    let q_now = state.query.trim().to_string();
                                    state.extra_loading_alphacoders = extra_worker
                                        .schedule_source_immediate(
                                            ExtraSourceKind::AlphaCoders,
                                            &q_now,
                                            1,
                                        )
                                        .is_some();
                                    if saved {
                                        state.set_status("ALPHA CODERS API KEY SAVED".to_string());
                                    }
                                } else {
                                    state.extra_loading_alphacoders = false;
                                    if saved {
                                        state.set_status("ALPHA CODERS API KEY CLEARED".to_string());
                                    }
                                }
                            }
                        } else if state.view == GuiView::Library && state.search_open {
                            // A05-10: Search Enter submits the search query and NEVER applies a wallpaper.
                            state.reset_scroll_and_hover();
                            state.sync_layout();
                            let q_trim = state.query.trim().to_string();
                            let eff_q = state.effective_wallhaven_query();
                            let cur_nsfw_only =
                                state.content_purity == ContentPurity::Nsfw && state.nsfw_only;
                            if state.wallhaven_enabled
                                && !wallhaven_blocked_by_nsfw_only(&state)
                                && matches!(state.filter, FilterTab::Wallhaven | FilterTab::All)
                            {
                                wh_silent_startup = false;
                                if state.wallhaven_results_query.as_deref() != Some(eff_q.as_str())
                                {
                                    replace_wallhaven_items(
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        Vec::new(),
                                        None,
                                    );
                                }
                                wh_seed = None;
                                state.wallhaven_page = 0;
                                state.wallhaven_last_page = 0;
                                state.wallhaven_loading_more = false;
                                state.clear_source_fetch_status(FilterTab::Wallhaven);
                                let spec = build_wallhaven_search_spec(&state);
                                wh_worker.schedule_page_immediate(spec, 1, false, None);
                                wh_loaded_sig = Some(wallhaven_query_signature(&state));
                                state.wallhaven_searching = true;
                            }
                            if q_trim != last_extra_sig.0 || cur_nsfw_only != last_extra_sig.2 {
                                clear_extra_source_items(
                                    &mut state,
                                    &mut sources_by_id,
                                    &mut item_idx_by_id,
                                    None,
                                );
                                state.space_page = 0;
                                state.space_has_more = false;
                                state.polyhaven_page = 0;
                                state.polyhaven_has_more = false;
                                state.konachan_page = 0;
                                state.konachan_has_more = false;
                                state.alphacoders_page = 0;
                                state.alphacoders_has_more = false;
                            }
                            last_extra_sig = (
                                q_trim.clone(),
                                state.content_purity,
                                cur_nsfw_only,
                            );
                            state.clear_source_fetch_status(FilterTab::Space);
                            state.clear_source_fetch_status(FilterTab::Konachan);
                            state.clear_source_fetch_status(FilterTab::AlphaCoders);
                            extra_worker.set_purity(state.content_purity.into());
                            extra_worker.set_nsfw_only(state.nsfw_only);
                            state.extra_loading_space = true;
                            state.extra_loading_konachan = state.konachan_enabled;
                            state.extra_loading_alphacoders = state.has_alphacoders_api_key();
                            extra_worker.schedule_all_enabled_immediate(&q_trim, 1);
                        } else if state.view == GuiView::Library && state.import_open {
                            // D03-P1-16: Enter on open Import bar never falls through to APPLY.
                            let path_in = state.import_path.trim().to_string();
                            if path_in.is_empty() {
                                state.set_status_info("ENTER A FILE PATH TO IMPORT".to_string());
                            } else if import_dropped_or_picked_path(
                                &path_in,
                                &mut state,
                                &mut sources_by_id,
                                &mut item_idx_by_id,
                                env,
                            ) {
                                state.import_open = false;
                                state.import_path.clear();
                                cfg = load_config_fast(env);
                                refresh_saved_items_with_ledger(
                                    &mut state,
                                    &mut sources_by_id,
                                    &cfg,
                                    env,
                                    Some(&path_in),
                                    Some(&non_sfw_ledger),
                                );
                                preview_dirty = true;
                            }
                        } else if state.view == GuiView::Studio
                            && state.fx_state.fx_search_focused
                        {
                            // Keep the active FX search filter and unfocus without applying.
                            state.fx_state.fx_search_focused = false;
                        } else if !state.has_text_input_focus()
                            && !state.filters_open
                            && let Some(aid) = state.effective_selected_id()
                            && !(state.ipc_busy && in_flight_apply_asset == Some(aid))
                            && submit_apply_async(
                                &mut state,
                                &apply_worker,
                                &sources_by_id,
                                &v2_ctx,
                                &item_idx_by_id,
                                aid,
                                &cfg,
                                fx_touched,
                                &ga.socket_path,
                                env,
                                active_pinned_catalog_id.as_deref(),
                                has_real_monitors,
                            )
                        {
                            ipc_busy_since = Some(now);
                            in_flight_apply_asset = Some(aid);
                            in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                        }
                    }
                    _ => {}
                },
                BP_EV_TEXT_INPUT => {
                    if let Some(shortcut) = shortcut_action_from_text_event(ev.mods, ev.utf8_char) {
                        match shortcut {
                            GlobalShortcut::ViewLibrary => {
                                switch_gui_view(
                                    GuiView::Library,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                state.sync_layout();
                            }
                            GlobalShortcut::ViewStudio => {
                                switch_gui_view(
                                    GuiView::Studio,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                preview_engine.invalidate();
                                preview_dirty = true;
                            }
                            GlobalShortcut::ViewDisplays => {
                                switch_gui_view(
                                    GuiView::Displays,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                monitor_probe.request_refresh();
                            }
                            GlobalShortcut::ToggleSearch => {
                                if state.view != GuiView::Library {
                                    switch_gui_view(
                                        GuiView::Library,
                                        &mut state,
                                        &mut pres,
                                        &mut preview_engine,
                                        &mut master_resolver,
                                        &mut thumb_pipe,
                                        &item_idx_by_id,
                                        last_window.generation,
                                    );
                                    state.sync_layout();
                                }
                                state.search_open = true;
                                state.import_open = false;
                                state.filters_open = false;
                                state.cancel_wh_api_key_edit();
                                state.cancel_ac_api_key_edit();
                            }
                        }
                    } else if let Some(ch) = should_accept_text_input(ev.mods, ev.utf8_char) {
                        // A05-10 & D03-P1-06: hidden Library inputs never capture keystrokes in Studio/Displays,
                        // and Cmd/Ctrl shortcuts never inject literal characters (except Windows AltGr).
                        if state.view == GuiView::Library {
                            if state.wh_api_key_editing {
                                state.push_wh_api_key_char(ch);
                            } else if state.ac_api_key_editing {
                                state.push_ac_api_key_char(ch);
                            } else if state.search_open {
                                state.push_query_char(ch);
                            } else if state.import_open {
                                state.push_import_char(ch);
                            }
                        } else if state.view == GuiView::Studio {
                            if state.fx_state.fx_search_focused {
                                state.push_fx_search_char(ch);
                            } else if ch == '[' && !state.has_text_input_focus() {
                                state.studio_drawer_open = !state.studio_drawer_open;
                                if state.studio_drawer_open {
                                    refresh_saved_items_with_ledger(
                                        &mut state,
                                        &mut sources_by_id,
                                        &cfg,
                                        env,
                                        None,
                                        Some(&non_sfw_ledger),
                                    );
                                }
                                let max_drawer =
                                    bp_ui::views::studio_drawer_max_scroll_y(&state);
                                state.studio_drawer_scroll_y =
                                    state.studio_drawer_scroll_y.clamp(0.0, max_drawer);
                            } else if ch == '/' {
                                state.set_fx_category(bp_ui::FxCategory::All);
                                state.fx_state.fx_search_focused = true;
                            } else if ch == '\\' && state.toggle_split_shortcut() {
                                fx_touched = true;
                                state.applied_dirty = true;
                                preview_dirty = true;
                            }
                        }
                    }
                }
                BP_EV_MOUSE_MOVE => {
                    last_cursor = Some((px, py));
                    ui_ctx.set_pointer(px, py, state.active_drag != ActiveDrag::None);
                    if state.active_drag == ActiveDrag::FxChipScroll {
                        let max_chip = bp_ui::views::fx_chip_max_scroll_y(&state);
                        let raw_ratio = (py - active_slider_rect.0) / active_slider_rect.1.max(1.0);
                        if raw_ratio.is_finite() {
                            state.fx_state.chip_scroll_y = raw_ratio.clamp(0.0, 1.0) * max_chip;
                        }
                    } else if state.active_drag != ActiveDrag::None {
                        if state.active_drag != ActiveDrag::Speed {
                            fx_touched = true;
                        }
                        state.applied_dirty = true;
                        handle_slider_drag(
                            &mut state,
                            &mut detents,
                            active_slider_rect.0,
                            active_slider_rect.1,
                            px,
                            shift,
                            host,
                        );
                        preview_dirty = true;
                    } else {
                        let next_chrome_region = hover_chrome_region(&last_hits, px, py);
                        let next_chrome_hover = next_chrome_region.map(|r| r.action);
                        let next_chrome_rect = next_chrome_region.map(|r| (r.x, r.y, r.w, r.h));
                        if state.hovered_hit != next_chrome_hover
                            || state.hovered_hit_rect != next_chrome_rect
                        {
                            state.hovered_hit = next_chrome_hover;
                            state.hovered_hit_rect = next_chrome_rect;
                            frame_dirty = true;
                        }
                        let hovered = if state.filters_open {
                            None
                        } else {
                            hover_asset_from_hits(&last_hits, px, py, &state.items)
                        };
                        state.set_hovered_asset(hovered);
                    }
                }
                BP_EV_MOUSE_UP => {
                    ui_ctx.set_pointer(px, py, false);
                    if state.active_drag != ActiveDrag::None {
                        state.active_drag = ActiveDrag::None;
                        // Snap Studio preview back from 0.75x drag scale to 1.0x full native res.
                        preview_dirty = true;
                    }
                }
                BP_EV_MOUSE_DOWN => {
                    ui_ctx.set_pointer(px, py, true);
                    let hit = last_hits
                        .iter()
                        .rev()
                        .copied()
                        .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h);
                    if !hit.is_some_and(|h| is_text_input_hit(h.action)) {
                        state.blur_text_inputs();
                    }
                    if handle_filters_outside_click(&mut state, hit, px, py) {
                        continue;
                    }
                    if let Some(h) = hit {
                        match h.action {
                            HitAction::TabLibrary => {
                                switch_gui_view(
                                    GuiView::Library,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                state.sync_layout();
                            }
                            HitAction::TabStudio => {
                                switch_gui_view(
                                    GuiView::Studio,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                preview_engine.invalidate();
                                preview_dirty = true;
                            }
                            HitAction::TabDisplays => {
                                // O2.3: Render immediately from cached monitor snapshot; probe async.
                                switch_gui_view(
                                    GuiView::Displays,
                                    &mut state,
                                    &mut pres,
                                    &mut preview_engine,
                                    &mut master_resolver,
                                    &mut thumb_pipe,
                                    &item_idx_by_id,
                                    last_window.generation,
                                );
                                monitor_probe.request_refresh();
                            }
                            HitAction::ThemeSwatch(i) => {
                                if let Some(&tid) = ALL_THEMES.get(i) {
                                    user_edits.touched_theme = true;
                                    config_saver.persist_theme_id = true;
                                    // Explicit theme selection takes immediate effect even if Auto Adapt was ON.
                                    let was_auto = state.auto_adapt;
                                    if was_auto {
                                        state.set_auto_adapt(false);
                                    }
                                    state.set_theme(tid);
                                    let tp = theme_palette(tid);
                                    if flush_config_or_toast(
                                        &mut config_saver,
                                        &mut state,
                                        &cfg.fx,
                                        fx_touched,
                                        None,
                                        secret_origins,
                                        env,
                                    ) {
                                        state.set_status_info(if was_auto {
                                            format!("THEME: {} (AUTO ADAPT OFF)", tp.display_name)
                                        } else {
                                            format!("THEME: {}", tp.display_name)
                                        });
                                    }
                                }
                            }
                            HitAction::SetAutoAdapt(on) => {
                                if on != state.auto_adapt {
                                    state.set_auto_adapt(on);
                                    if flush_config_or_toast(
                                        &mut config_saver,
                                        &mut state,
                                        &cfg.fx,
                                        fx_touched,
                                        None,
                                        secret_origins,
                                        env,
                                    ) {
                                        state.set_status_info(if on {
                                            "AUTO ADAPT: ON".to_string()
                                        } else {
                                            "AUTO ADAPT: OFF".to_string()
                                        });
                                    }
                                }
                            }
                            HitAction::TogglePause => {
                                if !state.daemon_running {
                                    state.set_status_info(
                                        "WALLPAPER ENGINE OFFLINE — CLICK APPLY TO START"
                                            .to_string(),
                                    );
                                } else if !pause_ipc_pending {
                                    pause_ipc_pending = true;
                                    // Toggle manual pause only; auto-pause is read-only occlusion/battery state.
                                    let next_paused = !state.daemon_paused;
                                    daemon_ipc.request_pause(next_paused);
                                }
                            }
                            HitAction::Apply => {
                                if let Some(aid) = state.effective_selected_id()
                                    && !(state.ipc_busy && in_flight_apply_asset == Some(aid))
                                    && submit_apply_async(
                                        &mut state,
                                        &apply_worker,
                                        &sources_by_id,
                                        &v2_ctx,
                                        &item_idx_by_id,
                                        aid,
                                        &cfg,
                                        fx_touched,
                                        &ga.socket_path,
                                        env,
                                        active_pinned_catalog_id.as_deref(),
                                        has_real_monitors,
                                    )
                                {
                                    ipc_busy_since = Some(now);
                                    in_flight_apply_asset = Some(aid);
                                    in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                }
                            }
                            HitAction::ToggleStudioDrawer => {
                                state.studio_drawer_open = !state.studio_drawer_open;
                                if state.studio_drawer_open {
                                    refresh_saved_items_with_ledger(
                                        &mut state,
                                        &mut sources_by_id,
                                        &cfg,
                                        env,
                                        None,
                                        Some(&non_sfw_ledger),
                                    );
                                }
                                let max_drawer =
                                    bp_ui::views::studio_drawer_max_scroll_y(&state);
                                state.studio_drawer_scroll_y =
                                    state.studio_drawer_scroll_y.clamp(0.0, max_drawer);
                            }
                            HitAction::SelectSavedAsset(aid) => {
                                if sources_by_id.contains_key(&aid) {
                                    state.selected_asset_id = Some(aid);
                                    if let Some(&idx) = item_idx_by_id.get(&aid) {
                                        state.selected_idx = idx;
                                        state.ensure_studio_selection_visible();
                                    }
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(aid),
                                    );
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::ApplySavedAsset(aid) => {
                                if sources_by_id.contains_key(&aid) {
                                    state.selected_asset_id = Some(aid);
                                    if let Some(&idx) = item_idx_by_id.get(&aid) {
                                        state.selected_idx = idx;
                                        state.ensure_studio_selection_visible();
                                    }
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(aid),
                                    );
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                    if !(state.ipc_busy && in_flight_apply_asset == Some(aid))
                                        && submit_apply_async(
                                            &mut state,
                                            &apply_worker,
                                            &sources_by_id,
                                            &v2_ctx,
                                            &item_idx_by_id,
                                            aid,
                                            &cfg,
                                            fx_touched,
                                            &ga.socket_path,
                                            env,
                                            active_pinned_catalog_id.as_deref(),
                                            has_real_monitors,
                                        )
                                    {
                                        ipc_busy_since = Some(now);
                                        in_flight_apply_asset = Some(aid);
                                        in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                    }
                                }
                            }
                            HitAction::SelectAsset(aid) => {
                                state.filters_open = false;
                                state.select_asset(aid);
                                user_edits.touched_selection = true;
                                cancel_studio_selection_jobs(
                                    &mut master_resolver,
                                    &mut preview_engine,
                                    &mut pres,
                                    Some(aid),
                                );
                                preview_dirty = true;
                            }
                            HitAction::ApplyAsset(aid) => {
                                state.filters_open = false;
                                if state.select_asset(aid).is_some() {
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(aid),
                                    );
                                    preview_dirty = true;
                                    if !(state.ipc_busy && in_flight_apply_asset == Some(aid))
                                        && submit_apply_async(
                                            &mut state,
                                            &apply_worker,
                                            &sources_by_id,
                                            &v2_ctx,
                                            &item_idx_by_id,
                                            aid,
                                            &cfg,
                                            fx_touched,
                                            &ga.socket_path,
                                            env,
                                            active_pinned_catalog_id.as_deref(),
                                            has_real_monitors,
                                        )
                                    {
                                        ipc_busy_since = Some(now);
                                        in_flight_apply_asset = Some(aid);
                                        in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                    }
                                }
                            }
                            HitAction::OpenAssetStudio(aid) => {
                                state.filters_open = false;
                                if state.select_asset(aid).is_some() {
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(aid),
                                    );
                                    switch_gui_view(
                                        GuiView::Studio,
                                        &mut state,
                                        &mut pres,
                                        &mut preview_engine,
                                        &mut master_resolver,
                                        &mut thumb_pipe,
                                        &item_idx_by_id,
                                        last_window.generation,
                                    );
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SelectItem(i) => {
                                if let Some(ext) = h.action.extended() {
                                    match ext {
                                        ExtendedHitAction::ToggleDepthAi => {
                                            user_edits.touched_depth = true;
                                            state.applied_dirty = true;
                                            handle_toggle_depth_ai(
                                                &mut state,
                                                &mut master_resolver,
                                                &mut preview_engine,
                                                &mut pres,
                                            );
                                            preview_dirty = true;
                                        }
                                        ExtendedHitAction::InstallDepthModel => {
                                            if master_resolver.schedule_model_install(cache_root.clone()) {
                                                user_edits.touched_depth = true;
                                                state.depth_model_state =
                                                    bp_ui::state::DepthModelUiState::Downloading(0);
                                                last_depth_dl_poll = now;
                                                state.set_status_busy(
                                                    "DOWNLOADING 3D DEPTH MODEL...".to_string(),
                                                    Some(StatusTag::DepthInstall),
                                                );
                                            } else {
                                                state.set_status_info(
                                                    "3D DEPTH MODEL DOWNLOAD ALREADY IN PROGRESS"
                                                        .to_string(),
                                                );
                                            }
                                        }
                                        ExtendedHitAction::SelectLiveFx(_) => {
                                            fx_touched = true;
                                            state.applied_dirty = true;
                                            state.apply_extended_action(ext);
                                            preview_dirty = true;
                                        }
                                        ExtendedHitAction::ToggleWallhavenKeyEdit => {
                                            if state.wh_api_key_editing {
                                                if state.commit_wh_api_key() {
                                                    user_edits.touched_wh_key = true;
                                                    secret_origins.wallhaven =
                                                        WallhavenKeyOrigin::UserEdited;
                                                    let next_key = state
                                                        .has_wallhaven_api_key()
                                                        .then(|| state.wh_api_key_input.trim().to_string());
                                                    wh_worker.set_api_key(next_key.clone());
                                                    if next_key.is_none() {
                                                        purge_wallhaven_nsfw_on_key_cleared(
                                                            &mut state,
                                                            &mut sources_by_id,
                                                            &mut item_idx_by_id,
                                                            &mut pres,
                                                            &mut thumb_pipe,
                                                            &mut wh_worker,
                                                            &mut wh_loaded_sig,
                                                            &apply_worker,
                                                            &mut ipc_busy_since,
                                                            &mut in_flight_apply_asset,
                                                            &mut in_flight_apply_sig,
                                                            &mut master_resolver,
                                                            &mut preview_engine,
                                                            &mut non_sfw_ledger,
                                                            &cache_root,
                                                            env,
                                                            &mut preview_dirty,
                                                        );
                                                    }
                                                    if flush_config_or_toast(
                                                        &mut config_saver,
                                                        &mut state,
                                                        &cfg.fx,
                                                        fx_touched,
                                                        None,
                                                        secret_origins,
                                                        env,
                                                    ) {
                                                        state.set_status(if next_key.is_some() {
                                                            "WALLHAVEN API KEY SAVED".to_string()
                                                        } else {
                                                            "WALLHAVEN API KEY CLEARED".to_string()
                                                        });
                                                    }
                                                }
                                            } else {
                                                state.start_wh_api_key_edit();
                                            }
                                        }
                                        ExtendedHitAction::ClearWallhavenKey => {
                                            state.clear_wallhaven_key();
                                            user_edits.touched_wh_key = true;
                                            secret_origins.wallhaven =
                                                WallhavenKeyOrigin::UserEdited;
                                            wh_worker.set_api_key(None);
                                            purge_wallhaven_nsfw_on_key_cleared(
                                                &mut state,
                                                &mut sources_by_id,
                                                &mut item_idx_by_id,
                                                &mut pres,
                                                &mut thumb_pipe,
                                                &mut wh_worker,
                                                &mut wh_loaded_sig,
                                                &apply_worker,
                                                &mut ipc_busy_since,
                                                &mut in_flight_apply_asset,
                                                &mut in_flight_apply_sig,
                                                &mut master_resolver,
                                                &mut preview_engine,
                                                &mut non_sfw_ledger,
                                                &cache_root,
                                                env,
                                                &mut preview_dirty,
                                            );
                                            if flush_config_or_toast(
                                                &mut config_saver,
                                                &mut state,
                                                &cfg.fx,
                                                fx_touched,
                                                None,
                                                secret_origins,
                                                env,
                                            ) {
                                                state.set_status("WALLHAVEN API KEY CLEARED".to_string());
                                            }
                                        }
                                        ExtendedHitAction::ToggleKonachanEnabled => {
                                            state.toggle_konachan_enabled();
                                            user_edits.touched_konachan = true;
                                            secret_origins.konachan_persist = true;
                                            extra_worker
                                                .update_config(build_extra_source_config(&state));
                                            config_saver.mark_dirty(now);
                                            if state.konachan_enabled {
                                                let q_now = state.query.trim().to_string();
                                                state.extra_loading_konachan = extra_worker
                                                    .schedule_source_immediate(
                                                        ExtraSourceKind::Konachan,
                                                        &q_now,
                                                        1,
                                                    )
                                                    .is_some();
                                                state.set_status_info(format!(
                                                    "KONACHAN {} ENABLED",
                                                    state.content_purity.pill_label()
                                                ));
                                            } else {
                                                clear_extra_source_items(
                                                    &mut state,
                                                    &mut sources_by_id,
                                                    &mut item_idx_by_id,
                                                    Some(ExtraSourceKind::Konachan),
                                                );
                                                state.konachan_page = 0;
                                                state.konachan_has_more = false;
                                                state.extra_loading_konachan = false;
                                                state.set_status_info(format!(
                                                    "KONACHAN {} DISABLED",
                                                    state.content_purity.pill_label()
                                                ));
                                            }
                                        }
                                        ExtendedHitAction::ToggleAlphaCodersKeyEdit => {
                                            if state.ac_api_key_editing {
                                                if state.commit_ac_api_key() {
                                                    user_edits.touched_ac_key = true;
                                                    secret_origins.alphacoders =
                                                        WallhavenKeyOrigin::UserEdited;
                                                    extra_worker.update_config(
                                                        build_extra_source_config(&state),
                                                    );
                                                    clear_extra_source_items(
                                                        &mut state,
                                                        &mut sources_by_id,
                                                        &mut item_idx_by_id,
                                                        Some(ExtraSourceKind::AlphaCoders),
                                                    );
                                                    state.alphacoders_page = 0;
                                                    state.alphacoders_has_more = false;
                                                    let saved = flush_config_or_toast(
                                                        &mut config_saver,
                                                        &mut state,
                                                        &cfg.fx,
                                                        fx_touched,
                                                        None,
                                                        secret_origins,
                                                        env,
                                                    );
                                                    if state.has_alphacoders_api_key() {
                                                        let q_now = state.query.trim().to_string();
                                                        state.extra_loading_alphacoders =
                                                            extra_worker
                                                                .schedule_source_immediate(
                                                                    ExtraSourceKind::AlphaCoders,
                                                                    &q_now,
                                                                    1,
                                                                )
                                                                .is_some();
                                                        if saved {
                                                            state.set_status(
                                                                "ALPHA CODERS API KEY SAVED".to_string(),
                                                            );
                                                        }
                                                    } else {
                                                        state.extra_loading_alphacoders = false;
                                                        if saved {
                                                            state.set_status(
                                                                "ALPHA CODERS API KEY CLEARED"
                                                                    .to_string(),
                                                            );
                                                        }
                                                    }
                                                }
                                            } else {
                                                state.start_ac_api_key_edit();
                                            }
                                        }
                                        ExtendedHitAction::ClearAlphaCodersKey => {
                                            state.clear_alphacoders_key();
                                            user_edits.touched_ac_key = true;
                                            secret_origins.alphacoders =
                                                WallhavenKeyOrigin::UserEdited;
                                            extra_worker
                                                .update_config(build_extra_source_config(&state));
                                            clear_extra_source_items(
                                                &mut state,
                                                &mut sources_by_id,
                                                &mut item_idx_by_id,
                                                Some(ExtraSourceKind::AlphaCoders),
                                            );
                                            state.alphacoders_page = 0;
                                            state.alphacoders_has_more = false;
                                            state.extra_loading_alphacoders = false;
                                            if flush_config_or_toast(
                                                &mut config_saver,
                                                &mut state,
                                                &cfg.fx,
                                                fx_touched,
                                                None,
                                                secret_origins,
                                                env,
                                            ) {
                                                state.set_status(
                                                    "ALPHA CODERS API KEY CLEARED".to_string(),
                                                );
                                            }
                                        }
                                        ExtendedHitAction::FocusAlphaCodersKey => {
                                            state.focus_alphacoders_key_input();
                                        }
                                        ExtendedHitAction::FocusWallhavenKey => {
                                            state.focus_wallhaven_key_input();
                                        }
                                        ExtendedHitAction::SetContentPurity(code) => {
                                            if let Some(next_p) = ContentPurity::from_u8(code) {
                                                let prev_p = state.content_purity;
                                                let hero_or_sel_purged = (next_p as u8)
                                                    < (prev_p as u8)
                                                    && (state
                                                        .effective_selected_id()
                                                        .and_then(|id| item_idx_by_id.get(&id))
                                                        .and_then(|&idx| state.items.get(idx))
                                                        .is_some_and(|it| !next_p.allows(it.rating))
                                                        || preview_engine
                                                            .uploaded_hero_id()
                                                            .and_then(|id| item_idx_by_id.get(&id))
                                                            .and_then(|&idx| state.items.get(idx))
                                                            .is_some_and(|it| {
                                                                !next_p.allows(it.rating)
                                                            }));
                                                let purged = state.set_content_purity(next_p);
                                                if (next_p as u8) < (prev_p as u8) {
                                                    let total_purged = apply_purity_step_down_purge(
                                                        &purged,
                                                        hero_or_sel_purged,
                                                        next_p,
                                                        &mut state,
                                                        &mut sources_by_id,
                                                        &mut item_idx_by_id,
                                                        &mut pres,
                                                        &mut thumb_pipe,
                                                        &mut wh_worker,
                                                        &mut wh_loaded_sig,
                                                        &mut extra_worker,
                                                        &apply_worker,
                                                        &mut ipc_busy_since,
                                                        &mut in_flight_apply_asset,
                                                        &mut in_flight_apply_sig,
                                                        &mut master_resolver,
                                                        &mut preview_engine,
                                                        &mut non_sfw_ledger,
                                                        &cache_root,
                                                        env,
                                                        &mut preview_dirty,
                                                    );
                                                    let msg = if total_purged == 0 {
                                                        format!("CONTENT: {}", next_p.label())
                                                    } else if total_purged == 1 {
                                                        format!(
                                                            "CONTENT: {} · PURGED 1 ITEM",
                                                            next_p.label()
                                                        )
                                                    } else {
                                                        format!(
                                                            "CONTENT: {} · PURGED {} ITEMS",
                                                            next_p.label(),
                                                            total_purged
                                                        )
                                                    };
                                                    state.set_status_info(msg);
                                                } else if next_p != prev_p {
                                                    extra_worker.set_purity(next_p.into());
                                                    let msg = if next_p == ContentPurity::Nsfw
                                                        && !state.has_wallhaven_api_key()
                                                    {
                                                        "CONTENT: NSFW · ADD WH KEY FOR WALLHAVEN 18+"
                                                            .to_string()
                                                    } else {
                                                        format!("CONTENT: {}", next_p.label())
                                                    };
                                                    state.set_status_info(msg);
                                                }
                                            }
                                        }
                                        ExtendedHitAction::SetNsfwOnly(on) => {
                                            state.set_nsfw_only(on);
                                            extra_worker.set_nsfw_only(state.nsfw_only);
                                        }
                                        ExtendedHitAction::SetWallhavenSorting(_)
                                        | ExtendedHitAction::SetWallhavenTopRange(_)
                                        | ExtendedHitAction::SetWallhavenTopic(_)
                                        | ExtendedHitAction::SetColorFilter(_) => {
                                            state.apply_extended_action(ext);
                                        }
                                    }
                                } else if let Some(it) = state.items.get(i) {
                                    let next_id = it.id;
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(next_id);
                                    state.ensure_studio_selection_visible();
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(next_id),
                                    );
                                    preview_dirty = true;
                                }
                            }
                            HitAction::ApplyItem(i) => {
                                if let Some(aid) = state.items.get(i).map(|it| it.id) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(aid);
                                    state.ensure_studio_selection_visible();
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(aid),
                                    );
                                    preview_dirty = true;
                                    if !(state.ipc_busy && in_flight_apply_asset == Some(aid))
                                        && submit_apply_async(
                                            &mut state,
                                            &apply_worker,
                                            &sources_by_id,
                                            &v2_ctx,
                                            &item_idx_by_id,
                                            aid,
                                            &cfg,
                                            fx_touched,
                                            &ga.socket_path,
                                            env,
                                            active_pinned_catalog_id.as_deref(),
                                            has_real_monitors,
                                        )
                                    {
                                        ipc_busy_since = Some(now);
                                        in_flight_apply_asset = Some(aid);
                                        in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                    }
                                }
                            }
                            HitAction::OpenItemStudio(i) => {
                                if let Some(it) = state.items.get(i) {
                                    let next_id = it.id;
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(next_id);
                                    state.ensure_studio_selection_visible();
                                    user_edits.touched_selection = true;
                                    cancel_studio_selection_jobs(
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut pres,
                                        Some(next_id),
                                    );
                                    switch_gui_view(
                                        GuiView::Studio,
                                        &mut state,
                                        &mut pres,
                                        &mut preview_engine,
                                        &mut master_resolver,
                                        &mut thumb_pipe,
                                        &item_idx_by_id,
                                        last_window.generation,
                                    );
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SetFxMode(code) => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                if code == bp_ui::views::FX_RESET_SENTINEL {
                                    state.reset_studio_fx();
                                    master_resolver.cancel_depth();
                                    if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
                                        eprintln!("rastra: clear depth texture on reset failed (code {rc})");
                                    }
                                    preview_engine.set_uploaded_depth(None);
                                    state.set_status_info("FX RESET TO ORIGINAL".to_string());
                                } else {
                                    let legacy_mode = match code {
                                        1 => FxMode::Ascii,
                                        2 => FxMode::Halftone,
                                        3 => FxMode::Dither,
                                        4 => FxMode::Quantize,
                                        _ => FxMode::Clean,
                                    };
                                    state.select_studio_fx(legacy_ui_mode_to_studio_fx_id(
                                        legacy_mode,
                                    ));
                                    state.sync_split_guard();
                                }
                                preview_dirty = true;
                            }
                            HitAction::SetFxCategory(cat) => {
                                if let Some(c) = bp_ui::FxCategory::from_u8(cat) {
                                    state.set_fx_category(c);
                                }
                            }
                            HitAction::SelectStudioFx(id) => {
                                if let Some(fx_id) = bp_ui::studio_fx_from_u8(id) {
                                    fx_touched = true;
                                    state.applied_dirty = true;
                                    state.select_studio_fx(fx_id);
                                    preview_dirty = true;
                                }
                            }
                            HitAction::DismissStatus => {
                                state.dismiss_status();
                            }
                            HitAction::SetFxPalette(pi) => {
                                if let Some(&p) = ALL_FX_PALETTES.get(pi as usize) {
                                    fx_touched = true;
                                    state.applied_dirty = true;
                                    state.fx_palette = p;
                                    state.sync_split_guard();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SetFxBayer(sz) => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.fx_bayer = normalize_ui_bayer(i32::from(sz));
                                preview_dirty = true;
                            }
                            HitAction::TogglePostCrt => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.post_crt = !state.post_crt;
                                preview_dirty = true;
                            }
                            HitAction::TogglePostChroma => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.post_chroma = !state.post_chroma;
                                preview_dirty = true;
                            }
                            HitAction::TogglePostGrain => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.post_grain = !state.post_grain;
                                preview_dirty = true;
                            }
                            HitAction::ToggleSplit => {
                                if state.toggle_split_shortcut() {
                                    fx_touched = true;
                                    state.applied_dirty = true;
                                    preview_dirty = true;
                                }
                            }
                            HitAction::DragScale => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Scale;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragDensity => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Density;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragSpeed => {
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Speed;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragGrain => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Grain;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragCrt => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Crt;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragChroma => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::Chroma;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragSplitWipe => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                let vw = state.viewport_w;
                                state.active_drag = ActiveDrag::SplitWipe;
                                active_slider_rect = (0.0, vw);
                                handle_slider_drag(
                                    &mut state, &mut detents, 0.0, vw, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::ToggleFxMotion => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.toggle_fx_motion();
                                preview_dirty = true;
                            }
                            HitAction::DragFxMotion => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::FxMotion;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragFxParam(slot) => {
                                fx_touched = true;
                                state.applied_dirty = true;
                                state.active_drag = ActiveDrag::FxParam(slot);
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragFxChipScroll => {
                                state.active_drag = ActiveDrag::FxChipScroll;
                                active_slider_rect = (h.y, h.h);
                                let max_chip = bp_ui::views::fx_chip_max_scroll_y(&state);
                                let raw_ratio = (py - h.y) / h.h.max(1.0);
                                if raw_ratio.is_finite() {
                                    state.fx_state.chip_scroll_y =
                                        raw_ratio.clamp(0.0, 1.0) * max_chip;
                                }
                            }
                            HitAction::FocusFxSearch => {
                                state.fx_state.fx_search_focused = true;
                            }
                            HitAction::ClearFxSearch => {
                                state.clear_fx_search();
                                state.fx_state.fx_search_focused = false;
                            }
                            HitAction::SetFilter(fi) => {
                                if fi == bp_ui::views::LIB_CLEAR_SEARCH_SENTINEL {
                                    state.clear_query();
                                    state.search_open = true;
                                    state.import_open = false;
                                    state.filters_open = false;
                                    continue;
                                }
                                if fi == bp_ui::views::LIB_RETRY_SENTINEL {
                                    wh_rate_limit_until = now;
                                    extra_backoff_until = [now; 4];
                                    wh_silent_startup = false;
                                    state.clear_source_fetch_status(state.filter);
                                    let q_now = state.query.trim().to_string();
                                    match state.filter {
                                        FilterTab::Wallhaven => {
                                            if wallhaven_blocked_by_nsfw_only(&state) {
                                                state.focus_wallhaven_key_input();
                                            } else {
                                                state.wallhaven_enabled = true;
                                                wh_seed = None;
                                                state.wallhaven_page = 0;
                                                state.wallhaven_last_page = 0;
                                                state.wallhaven_loading_more = false;
                                                let spec = build_wallhaven_search_spec(&state);
                                                wh_worker.schedule_page_immediate(spec, 1, false, None);
                                                wh_loaded_sig = Some(wallhaven_query_signature(&state));
                                                state.wallhaven_searching = true;
                                            }
                                        }
                                        FilterTab::Space => {
                                            state.extra_loading_space = extra_worker
                                                .schedule_source_immediate(
                                                    ExtraSourceKind::SpaceFeeds,
                                                    &q_now,
                                                    1,
                                                )
                                                .is_some();
                                        }
                                        FilterTab::Konachan => {
                                            state.konachan_enabled = true;
                                            extra_worker
                                                .update_config(build_extra_source_config(&state));
                                            state.extra_loading_konachan = extra_worker
                                                .schedule_source_immediate(
                                                    ExtraSourceKind::Konachan,
                                                    &q_now,
                                                    1,
                                                )
                                                .is_some();
                                        }
                                        FilterTab::AlphaCoders => {
                                            if state.has_alphacoders_api_key() {
                                                state.extra_loading_alphacoders = extra_worker
                                                    .schedule_source_immediate(
                                                        ExtraSourceKind::AlphaCoders,
                                                        &q_now,
                                                        1,
                                                    )
                                                    .is_some();
                                            } else {
                                                state.focus_alphacoders_key_input();
                                            }
                                        }
                                        FilterTab::All => {
                                            if state.wallhaven_enabled
                                                && !wallhaven_blocked_by_nsfw_only(&state)
                                            {
                                                wh_seed = None;
                                                state.wallhaven_page = 0;
                                                state.wallhaven_last_page = 0;
                                                state.wallhaven_loading_more = false;
                                                let spec = build_wallhaven_search_spec(&state);
                                                wh_worker.schedule_page_immediate(
                                                    spec, 1, false, None,
                                                );
                                                wh_loaded_sig =
                                                    Some(wallhaven_query_signature(&state));
                                                state.wallhaven_searching = true;
                                            }
                                            extra_worker.set_purity(state.content_purity.into());
                                            extra_worker.set_nsfw_only(state.nsfw_only);
                                            state.extra_loading_space = true;
                                            state.extra_loading_konachan = state.konachan_enabled;
                                            state.extra_loading_alphacoders =
                                                state.has_alphacoders_api_key();
                                            extra_worker.schedule_all_enabled_immediate(&q_now, 1);
                                        }
                                        _ => {}
                                    }
                                    continue;
                                }
                                let tab = FilterTab::from_u8(fi).unwrap_or(FilterTab::All);
                                let was_konachan = state.konachan_enabled;
                                state.set_filter(tab);
                                let q_now = state.query.trim().to_string();
                                match tab {
                                    FilterTab::Space if !state.extra_loading_space => {
                                        state.clear_source_fetch_status(FilterTab::Space);
                                        state.extra_loading_space = extra_worker
                                            .schedule_source_immediate(
                                                ExtraSourceKind::SpaceFeeds,
                                                &q_now,
                                                1,
                                            )
                                            .is_some();
                                    }
                                    FilterTab::Konachan => {
                                        if !was_konachan {
                                            user_edits.touched_konachan = true;
                                            secret_origins.konachan_persist = true;
                                            extra_worker.update_config(build_extra_source_config(
                                                &state,
                                            ));
                                            config_saver.mark_dirty(now);
                                        }
                                        let has_konachan_items = state
                                            .items
                                            .iter()
                                            .any(|it| it.source == ItemSource::Konachan);
                                        if (!was_konachan || !has_konachan_items)
                                            && !state.extra_loading_konachan
                                        {
                                            state.clear_source_fetch_status(FilterTab::Konachan);
                                            state.extra_loading_konachan = extra_worker
                                                .schedule_source_immediate(
                                                    ExtraSourceKind::Konachan,
                                                    &q_now,
                                                    1,
                                                )
                                                .is_some();
                                        }
                                    }
                                    FilterTab::AlphaCoders
                                        if state.has_alphacoders_api_key() =>
                                    {
                                        let has_ac_items = state
                                            .items
                                            .iter()
                                            .any(|it| it.source == ItemSource::AlphaCoders);
                                        if !has_ac_items && !state.extra_loading_alphacoders {
                                            state.clear_source_fetch_status(
                                                FilterTab::AlphaCoders,
                                            );
                                            state.extra_loading_alphacoders = extra_worker
                                                .schedule_source_immediate(
                                                    ExtraSourceKind::AlphaCoders,
                                                    &q_now,
                                                    1,
                                                )
                                                .is_some();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            HitAction::ToggleFilters => {
                                state.filters_open = !state.filters_open;
                                if state.filters_open {
                                    state.set_hovered_asset(None);
                                } else {
                                    state.cancel_wh_api_key_edit();
                                    state.cancel_ac_api_key_edit();
                                }
                            }
                            HitAction::SetResolutionFilter(ri) => {
                                state.set_resolution_filter(match ri {
                                    1 => ResolutionFilter::Fhd1080p,
                                    2 => ResolutionFilter::Qhd2k,
                                    3 => ResolutionFilter::Uhd4k,
                                    _ => ResolutionFilter::Any,
                                });
                            }
                            HitAction::SetAspectFilter(ai) => {
                                state.set_aspect_filter(match ai {
                                    1 => AspectFilter::Ratio16x9,
                                    2 => AspectFilter::Ratio16x10,
                                    3 => AspectFilter::Ratio21x9,
                                    _ => AspectFilter::Any,
                                });
                            }
                            HitAction::SetKindFilter(ki) => {
                                state.set_kind_filter(match ki {
                                    1 => KindFilter::Images,
                                    2 => KindFilter::Video,
                                    3 => KindFilter::Scenes,
                                    _ => KindFilter::All,
                                });
                            }
                            HitAction::SetWallhavenEnabled(on) => {
                                state.set_wallhaven_enabled(on);
                            }
                            HitAction::SetWallhavenCategory(ci) => {
                                state.set_wallhaven_category(match ci {
                                    1 => WallhavenCategory::General,
                                    2 => WallhavenCategory::Anime,
                                    3 => WallhavenCategory::People,
                                    _ => WallhavenCategory::All,
                                });
                            }
                            HitAction::EnableWallhaven => {
                                state.set_wallhaven_enabled(true);
                            }
                            HitAction::ResetFilters => {
                                let had_any = state.has_any_filter();
                                let prev_p = state.content_purity;
                                let purged_before: Vec<AssetId> = if prev_p != ContentPurity::Sfw {
                                    state
                                        .items
                                        .iter()
                                        .filter(|it| !ContentPurity::Sfw.allows(it.rating))
                                        .map(|it| it.id)
                                        .collect()
                                } else {
                                    Vec::new()
                                };
                                let hero_or_sel_purged = !purged_before.is_empty()
                                    && (state
                                        .effective_selected_id()
                                        .is_some_and(|id| purged_before.contains(&id))
                                        || preview_engine
                                            .uploaded_hero_id()
                                            .is_some_and(|id| purged_before.contains(&id)));
                                state.reset_filters();
                                state.clear_source_fetch_status(FilterTab::All);
                                if prev_p != ContentPurity::Sfw {
                                    let _ = apply_purity_step_down_purge(
                                        &purged_before,
                                        hero_or_sel_purged,
                                        ContentPurity::Sfw,
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        &mut pres,
                                        &mut thumb_pipe,
                                        &mut wh_worker,
                                        &mut wh_loaded_sig,
                                        &mut extra_worker,
                                        &apply_worker,
                                        &mut ipc_busy_since,
                                        &mut in_flight_apply_asset,
                                        &mut in_flight_apply_sig,
                                        &mut master_resolver,
                                        &mut preview_engine,
                                        &mut non_sfw_ledger,
                                        &cache_root,
                                        env,
                                        &mut preview_dirty,
                                    );
                                }
                                if had_any {
                                    state.set_status_info("FILTERS RESET".to_string());
                                }
                            }
                            HitAction::ToggleSearch => {
                                state.search_open = !state.search_open;
                                if state.search_open {
                                    state.import_open = false;
                                    state.filters_open = false;
                                    state.cancel_wh_api_key_edit();
                                    state.cancel_ac_api_key_edit();
                                }
                            }
                            HitAction::FocusSearch => {
                                // A05-10: clicking an open Search input keeps it focused (never closes).
                                state.search_open = true;
                                state.import_open = false;
                                state.filters_open = false;
                                state.cancel_wh_api_key_edit();
                                state.cancel_ac_api_key_edit();
                            }
                            HitAction::FocusImport => {
                                state.import_open = true;
                                state.search_open = false;
                                state.cancel_wh_api_key_edit();
                                state.cancel_ac_api_key_edit();
                            }
                            HitAction::ToggleImport => {
                                state.cancel_wh_api_key_edit();
                                state.cancel_ac_api_key_edit();
                                if let Ok(picked) = host.open_file_dialog(
                                    Some("Import Wallpaper or Shader"),
                                    Some("png,jpg,jpeg,mp4,mov,webm,mkv,m4v,wgsl,fs,glsl,hex,gpl,pkg"),
                                ) {
                                    if import_dropped_or_picked_path(
                                        &picked,
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        env,
                                    ) {
                                        cfg = load_config_fast(env);
                                        refresh_saved_items_with_ledger(
                                            &mut state,
                                            &mut sources_by_id,
                                            &cfg,
                                            env,
                                            Some(&picked),
                                            Some(&non_sfw_ledger),
                                        );
                                        preview_dirty = true;
                                    }
                                } else {
                                    state.import_open = !state.import_open;
                                    if state.import_open {
                                        state.search_open = false;
                                    }
                                }
                            }
                            HitAction::SelectMonitor(idx) => {
                                if has_real_monitors
                                    && let Some(m) = state.monitors.get(idx)
                                {
                                    if state.target_display == m.id
                                        && user_edits.touched_display
                                        && !state.applied_dirty
                                    {
                                        continue;
                                    }
                                    user_edits.touched_display = true;
                                    config_saver.persist_display_id = true;
                                    state.target_display = m.id.clone();
                                    let saved = flush_config_or_toast(
                                        &mut config_saver,
                                        &mut state,
                                        &cfg.fx,
                                        fx_touched,
                                        None,
                                        secret_origins,
                                        env,
                                    );
                                    if state.daemon_running {
                                        if let Some(aid) = active_desktop_asset_id(&state, &cfg, &sources_by_id)
                                            && !state.ipc_busy
                                            && submit_apply_async(
                                                &mut state,
                                                &apply_worker,
                                                &sources_by_id,
                                                &v2_ctx,
                                                &item_idx_by_id,
                                                aid,
                                                &cfg,
                                                fx_touched,
                                                &ga.socket_path,
                                                env,
                                                active_pinned_catalog_id.as_deref(),
                                                has_real_monitors,
                                            )
                                        {
                                            ipc_busy_since = Some(now);
                                            in_flight_apply_asset = Some(aid);
                                            in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                        } else {
                                            state.applied_dirty = true;
                                            if saved {
                                                state.set_status_info(format!("TARGET D{} SAVED — CLICK APPLY", idx + 1));
                                            }
                                        }
                                    } else {
                                        state.applied_dirty = true;
                                    }
                                } else {
                                    user_edits.touched_display = true;
                                    config_saver.persist_display_id = true;
                                    state.target_display = "all".to_string();
                                    state.applied_dirty = true;
                                    if flush_config_or_toast(
                                        &mut config_saver,
                                        &mut state,
                                        &cfg.fx,
                                        fx_touched,
                                        None,
                                        secret_origins,
                                        env,
                                    ) {
                                        state.set_status_info("DETECTING DISPLAYS — TARGET SET TO ALL".to_string());
                                    }
                                }
                            }
                            HitAction::TargetAll => {
                                if state.target_display == "all"
                                    && user_edits.touched_display
                                    && !state.applied_dirty
                                {
                                    continue;
                                }
                                user_edits.touched_display = true;
                                config_saver.persist_display_id = true;
                                state.target_display = "all".to_string();
                                let saved = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.daemon_running {
                                    if let Some(aid) = active_desktop_asset_id(&state, &cfg, &sources_by_id)
                                        && !state.ipc_busy
                                        && submit_apply_async(
                                            &mut state,
                                            &apply_worker,
                                            &sources_by_id,
                                            &v2_ctx,
                                            &item_idx_by_id,
                                            aid,
                                            &cfg,
                                            fx_touched,
                                            &ga.socket_path,
                                            env,
                                            active_pinned_catalog_id.as_deref(),
                                            has_real_monitors,
                                        )
                                    {
                                        ipc_busy_since = Some(now);
                                        in_flight_apply_asset = Some(aid);
                                        in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                    } else {
                                        state.applied_dirty = true;
                                        if saved {
                                            state.set_status_info("TARGET ALL SAVED — CLICK APPLY".to_string());
                                        }
                                    }
                                } else {
                                    state.applied_dirty = true;
                                }
                            }
                            HitAction::SetFit(fi) => {
                                let next_fit = match fi {
                                    1 => FitMode::Fit,
                                    2 => FitMode::Stretch,
                                    _ => FitMode::Fill,
                                };
                                if next_fit == state.fit_mode && !state.applied_dirty {
                                    continue;
                                }
                                state.fit_mode = next_fit;
                                let _ = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.daemon_running {
                                    if let Some(aid) = active_desktop_asset_id(&state, &cfg, &sources_by_id)
                                        && !state.ipc_busy
                                        && submit_apply_async(
                                            &mut state,
                                            &apply_worker,
                                            &sources_by_id,
                                            &v2_ctx,
                                            &item_idx_by_id,
                                            aid,
                                            &cfg,
                                            fx_touched,
                                            &ga.socket_path,
                                            env,
                                            active_pinned_catalog_id.as_deref(),
                                            has_real_monitors,
                                        )
                                    {
                                        ipc_busy_since = Some(now);
                                        in_flight_apply_asset = Some(aid);
                                        in_flight_apply_sig = Some(current_in_flight_apply(&state, aid, &cfg.fx, fx_touched));
                                    } else {
                                        push_live_daemon_params(&daemon_ipc, &state);
                                        state.applied_dirty = true;
                                    }
                                } else {
                                    state.applied_dirty = true;
                                }
                            }
                            HitAction::SetRenderScale(ri) => {
                                if ri == AUTOSTART_ENABLE_SENTINEL || ri == AUTOSTART_DISABLE_SENTINEL {
                                    if !state.autostart_supported {
                                        state.set_status_error(
                                            "LAUNCH AT LOGIN UNAVAILABLE ON THIS OS".to_string(),
                                        );
                                    } else {
                                        let want = ri == AUTOSTART_ENABLE_SENTINEL;
                                        if want != state.autostart_enabled && !autostart_ipc_pending {
                                            user_edits.touched_autostart = true;
                                            state.autostart_enabled = want;
                                            autostart_ipc_pending = true;
                                            daemon_ipc.request_autostart(want, env.clone());
                                        }
                                    }
                                } else {
                                    let next_rs = match ri {
                                        0 => 0.50,
                                        2 => 1.00,
                                        _ => 0.75,
                                    };
                                    if (next_rs - state.render_scale).abs() < 1e-3 && !state.applied_dirty {
                                        continue;
                                    }
                                    state.render_scale = next_rs;
                                    let _ = flush_config_or_toast(
                                        &mut config_saver,
                                        &mut state,
                                        &cfg.fx,
                                        fx_touched,
                                        None,
                                        secret_origins,
                                        env,
                                    );
                                    if state.daemon_running {
                                        push_live_daemon_params(&daemon_ipc, &state);
                                    } else {
                                        state.applied_dirty = true;
                                    }
                                }
                            }
                            HitAction::SetFps(fps) => {
                                let next_fps = clamp_fps(fps as i32) as u32;
                                if next_fps == state.fps_limit && !state.applied_dirty {
                                    continue;
                                }
                                state.fps_limit = next_fps;
                                let _ = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.daemon_running {
                                    push_live_daemon_params(&daemon_ipc, &state);
                                } else {
                                    state.applied_dirty = true;
                                }
                            }
                            HitAction::TogglePauseFs => {
                                state.pause_fullscreen = !state.pause_fullscreen;
                                let _ = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.daemon_running {
                                    push_live_daemon_params(&daemon_ipc, &state);
                                } else {
                                    state.applied_dirty = true;
                                }
                            }
                            HitAction::TogglePauseBat => {
                                state.pause_battery = !state.pause_battery;
                                let _ = flush_config_or_toast(
                                    &mut config_saver,
                                    &mut state,
                                    &cfg.fx,
                                    fx_touched,
                                    None,
                                    secret_origins,
                                    env,
                                );
                                if state.daemon_running {
                                    push_live_daemon_params(&daemon_ipc, &state);
                                } else {
                                    state.applied_dirty = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // 2. Drain non-blocking Stage-2 hydration, monitor probe, and background worker channels.
        if !hydration_done
            && let Some(snap) = hydration_worker.poll()
        {
            hydration_done = true;
            if apply_hydration_snapshot(
                snap,
                &mut applied_hydration_gen,
                &mut state,
                &mut sources_by_id,
                &mut v2_ctx,
                &mut item_idx_by_id,
                &mut cfg,
                &mut secret_origins,
                &mut has_real_monitors,
                &user_edits,
                env,
            ) {
                config_saver.persist_display_id = true;
                if !user_edits.touched_wh_key {
                    let wh_key = state
                        .has_wallhaven_api_key()
                        .then(|| state.wh_api_key_input.trim().to_string());
                    wh_worker.set_api_key(wh_key);
                }
                if !user_edits.touched_ac_key || !user_edits.touched_konachan {
                    extra_worker.update_config(build_extra_source_config(&state));
                }
                if !network_sources_booted {
                    network_sources_booted = true;
                    if state.wallhaven_enabled
                        && matches!(state.filter, FilterTab::All | FilterTab::Wallhaven)
                    {
                        wh_silent_startup =
                            state.filter == FilterTab::All && state.query.trim().is_empty();
                        let spec = build_wallhaven_search_spec(&state);
                        wh_worker.schedule_page(spec, 1, false, None);
                        wh_loaded_sig = Some(wallhaven_query_signature(&state));
                        state.wallhaven_searching = true;
                    }
                    let boot_q = state.query.trim().to_string();
                    last_extra_sig = (
                        boot_q.clone(),
                        state.content_purity,
                        state.content_purity == ContentPurity::Nsfw && state.nsfw_only,
                    );
                    extra_worker.set_purity(state.content_purity.into());
                    extra_worker.set_nsfw_only(state.nsfw_only);
                    state.extra_loading_space = true;
                    state.extra_loading_konachan = state.konachan_enabled;
                    state.extra_loading_alphacoders = state.has_alphacoders_api_key();
                    extra_worker.schedule_all_enabled(&boot_q, 1);
                }
                if state.view == GuiView::Studio {
                    preview_dirty = true;
                }
                frame_dirty = true;
            }
        }

        if let Some(detected_monitors) = monitor_probe.poll_latest() {
            let (topology_changed, target_changed) = apply_monitor_snapshot(
                &mut state,
                &mut has_real_monitors,
                &detected_monitors,
                &cfg.display_id,
                user_edits.touched_display,
            );
            if target_changed {
                config_saver.persist_display_id = true;
                config_saver.mark_dirty(now);
            }
            if topology_changed && state.daemon_running {
                daemon_ipc.request_reload_displays();
            }
            frame_dirty = true;
        }

        // Drain non-blocking daemon telemetry, TogglePause, live params, reload_displays & autostart.
        for ipc_upd in daemon_ipc.drain_updates() {
            frame_dirty = true;
            match ipc_upd {
                DaemonIpcUpdate::Telemetry(snap) => apply_daemon_telemetry(&mut state, snap),
                DaemonIpcUpdate::PauseResult { ok, paused } => {
                    pause_ipc_pending = false;
                    if ok {
                        state.daemon_paused = paused;
                        state.daemon_auto_paused = false;
                        daemon_ipc.request_telemetry();
                        state.set_status_info(if paused {
                            "WALLPAPER PAUSED".to_string()
                        } else {
                            "WALLPAPER RESUMED".to_string()
                        });
                    } else {
                        state.set_status_error("COULD NOT REACH WALLPAPER ENGINE".to_string());
                    }
                }
                DaemonIpcUpdate::ParamsResult { ok, error } => {
                    if ok {
                        daemon_ipc.request_telemetry();
                    } else {
                        state.applied_dirty = true;
                        let detail = error.unwrap_or_else(|| "UNREACHABLE".to_string());
                        state.set_status_error(format!("ENGINE UPDATE FAILED: {detail}"));
                    }
                }
                DaemonIpcUpdate::ReloadDisplaysResult { ok } => {
                    if !ok {
                        state.set_status_error("COULD NOT RELOAD DISPLAYS ON ENGINE".to_string());
                    }
                }
                DaemonIpcUpdate::AutostartResult { ok, enabled, error } => {
                    autostart_ipc_pending = false;
                    state.autostart_enabled = enabled;
                    if ok {
                        state.set_status_info(if enabled {
                            "LAUNCH AT LOGIN ENABLED".to_string()
                        } else {
                            "LAUNCH AT LOGIN DISABLED".to_string()
                        });
                    } else {
                        let detail = error.unwrap_or_else(|| "OS ERROR".to_string());
                        state.set_status_error(format!("LAUNCH AT LOGIN FAILED: {detail}"));
                    }
                }
            }
        }

        // Poll non-blocking background apply/download worker (`P1-08`).
        if let Some(outcome) = apply_worker.poll_latest() {
            frame_dirty = true;
            state.ipc_busy = false;
            ipc_busy_since = None;
            in_flight_apply_asset = None;
            let applied_sig = in_flight_apply_sig.take();
            active_pinned_catalog_id = outcome.pinned_catalog_id;
            if outcome.ok {
                state.daemon_running = true;
                state.applied_asset_id = Some(outcome.asset_id);
                let current_sig =
                    current_apply_signature(&state, outcome.asset_id, &cfg.fx, fx_touched);
                let sig_still_current = applied_sig
                    .as_ref()
                    .is_none_or(|applied| applied.sig == current_sig);
                if let Some(applied) = applied_sig {
                    cfg.fx = applied.applied_fx;
                }
                state.applied_dirty = !sig_still_current;
                state.set_status_info(outcome.status);
                if let Some(applied_path) = outcome.applied_target.as_deref()
                    && Path::new(applied_path).is_file()
                    && let Some(src) = sources_by_id.get_mut(&outcome.asset_id)
                {
                    // Link downloaded 4K master back into Studio and forget any synthetic hero (`D04-P1-7`).
                    src.cached_object_path = Some(PathBuf::from(applied_path));
                    non_sfw_ledger.record_applied_path(outcome.asset_id, Path::new(applied_path), env);
                    preview_engine.forget_hero(outcome.asset_id);
                    if state.view == GuiView::Studio
                        && state.effective_selected_id() == Some(outcome.asset_id)
                    {
                        preview_engine.invalidate();
                        preview_dirty = true;
                    }
                }
                if let Some(ref applied_path) = outcome.applied_target {
                    cfg.active_id = applied_path.clone();
                }
                let _ = flush_config_or_toast(
                    &mut config_saver,
                    &mut state,
                    &cfg.fx,
                    fx_touched && sig_still_current,
                    outcome.applied_target.as_deref(),
                    secret_origins,
                    env,
                );
                refresh_saved_items_with_ledger(
                    &mut state,
                    &mut sources_by_id,
                    &cfg,
                    env,
                    outcome.applied_target.as_deref(),
                    Some(&non_sfw_ledger),
                );
            } else if outcome.status.eq_ignore_ascii_case("CANCELLED") {
                state.applied_dirty = true;
                state.set_status_info("CANCELLED".to_string());
            } else {
                state.applied_dirty = true;
                set_human_error(&mut state, &outcome.status);
            }
        } else if state.ipc_busy
            && ipc_busy_since.is_some_and(|t0| now.duration_since(t0) >= IPC_BUSY_WATCHDOG)
        {
            state.ipc_busy = false;
            ipc_busy_since = None;
            in_flight_apply_asset = None;
            in_flight_apply_sig = None;
            state.applied_dirty = true;
            state.set_status_error("APPLY TIMED OUT — PLEASE RETRY".to_string());
            frame_dirty = true;
        }

        // Poll non-blocking 4K Studio MasterResolver, off-thread Shader Compiler, Tier-2 Depth Worker,
        // and Depth Model installer — guarded by `(asset_id, generation)` (`O2.4`).
        if let Some(master_out) = master_resolver.poll_master() {
            let gen_ok = master_out.generation == master_resolver.current_master_generation();
            let is_video = item_idx_by_id
                .get(&master_out.asset_id)
                .and_then(|&idx| state.items.get(idx))
                .map(|it| it.kind == ItemKind::Video)
                .or_else(|| {
                    state
                        .saved_items
                        .iter()
                        .find(|sv| sv.id == master_out.asset_id)
                        .map(|sv| sv.kind == ItemKind::Video)
                })
                .unwrap_or(false);
            match master_out.result {
                Ok(decoded) => {
                    if gen_ok && state.effective_selected_id() == Some(master_out.asset_id) {
                        if preview_engine.install_resolved_master(
                            &mut pres,
                            master_out.asset_id,
                            &decoded.rgba,
                            decoded.width,
                            decoded.height,
                        ) {
                            if let Some(src) = sources_by_id.get_mut(&master_out.asset_id) {
                                if is_video {
                                    src.local_image =
                                        Some(decoded.local_path.to_string_lossy().into_owned());
                                } else {
                                    src.cached_object_path = Some(decoded.local_path);
                                }
                            }
                            master_resolver.cancel_depth();
                            master_resolver.clear_depth_failure(master_out.asset_id);
                            preview_dirty = true;
                            frame_dirty = true;
                            state.clear_status_tag(StatusTag::LoadingHd);
                        } else {
                            master_resolver.note_master_failure(master_out.asset_id);
                            if state.status_tag == Some(StatusTag::LoadingHd) {
                                set_human_error(&mut state, "HD ERR: GPU UPLOAD FAILED");
                                frame_dirty = true;
                            }
                        }
                    } else if let Some(src) = sources_by_id.get_mut(&master_out.asset_id) {
                        if is_video {
                            src.local_image =
                                Some(decoded.local_path.to_string_lossy().into_owned());
                        } else {
                            src.cached_object_path = Some(decoded.local_path);
                        }
                    }
                }
                Err(msg) if msg != "cancelled" => {
                    if gen_ok && state.status_tag == Some(StatusTag::LoadingHd) {
                        set_human_error(&mut state, &format!("HD ERR: {msg}"));
                        frame_dirty = true;
                    }
                }
                Err(_) => {}
            }
        }
        if let Some(shader_out) = master_resolver.poll_shader() {
            let gen_ok = shader_out.generation == master_resolver.current_shader_generation();
            let asset_matches = shader_out.asset_id == 0
                || state.effective_selected_id() == Some(shader_out.asset_id);
            let is_current = gen_ok && asset_matches;
            let err_toast = preview_engine.install_compiled_shader(
                shader_out.key,
                shader_out.is_custom_path,
                shader_out.stamp,
                shader_out.content_hash,
                shader_out.result,
                is_current,
            );
            if is_current {
                if let Some(msg) = err_toast {
                    set_human_error(&mut state, &msg);
                }
                preview_dirty = true;
                frame_dirty = true;
            }
        }
        if let Some(depth_out) = master_resolver.poll_depth()
            && should_apply_depth_outcome(&state, depth_out.asset_id)
        {
            match depth_out.result {
                Ok((r8, dw, dh)) => {
                    if let Err(rc) = pres.upload_depth_r8(Some(&r8), dw, dh) {
                        eprintln!("rastra: upload_depth_r8 failed (code {rc})");
                        master_resolver.note_depth_failure(depth_out.asset_id);
                        set_human_error(&mut state, "DEPTH ERR: GPU UPLOAD FAILED");
                        frame_dirty = true;
                    } else {
                        preview_engine.set_uploaded_depth(Some(depth_out.asset_id));
                        preview_dirty = true;
                        frame_dirty = true;
                    }
                }
                Err(e) => {
                    eprintln!("rastra: depth map generation failed: {e}");
                    set_human_error(&mut state, &format!("DEPTH ERR: {e}"));
                    frame_dirty = true;
                }
            }
        }
        if let Some(install_out) = master_resolver.poll_model_install() {
            state.depth_model_state = install_out.ui_state;
            if state.depth_model_state == bp_ui::state::DepthModelUiState::Error
                || is_error_status(&install_out.status_msg)
            {
                set_human_error(&mut state, &install_out.status_msg);
            } else {
                state.set_status_info(install_out.status_msg);
            }
            if state.depth_model_state == bp_ui::state::DepthModelUiState::Ready
                && !state.selected_item_is_shader()
            {
                state.depth_ai_enabled = true;
                preview_dirty = true;
            }
            frame_dirty = true;
        } else if matches!(
            state.depth_model_state,
            bp_ui::state::DepthModelUiState::Downloading(_)
        ) && now.duration_since(last_depth_dl_poll) >= Duration::from_millis(250)
        {
            last_depth_dl_poll = now;
            if let bp_core::depth_engine::DepthModelStatus::Downloading { progress_pct } =
                bp_core::depth_engine::model_status_fast(&cache_root)
            {
                let next = bp_ui::state::DepthModelUiState::Downloading(progress_pct.min(99));
                if state.depth_model_state != next {
                    state.depth_model_state = next;
                    frame_dirty = true;
                }
            }
        }

        // Schedule / cancel debounced live Wallhaven search on query, filter, sort, topic, purity, or color change.
        // Wait until Stage-2 hydration has booted network sources (or user explicitly opened Wallhaven tab/search).
        let wh_blocked_by_nsfw_only = wallhaven_blocked_by_nsfw_only(&state);
        let want_wallhaven = (network_sources_booted
            || state.filter == FilterTab::Wallhaven
            || !state.query.trim().is_empty())
            && state.wallhaven_enabled
            && !wh_blocked_by_nsfw_only
            && matches!(state.filter, FilterTab::Wallhaven | FilterTab::All);
        let cur_wh_sig = wallhaven_query_signature(&state);
        if want_wallhaven {
            if wh_loaded_sig.as_ref() != Some(&cur_wh_sig) {
                wh_loaded_sig = Some(cur_wh_sig);
                wh_silent_startup = false;
                replace_wallhaven_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    Vec::new(),
                    None,
                );
                wh_seed = None;
                state.wallhaven_page = 0;
                state.wallhaven_last_page = 0;
                state.wallhaven_total = 0;
                state.wallhaven_loading_more = false;
                state.clear_source_fetch_status(FilterTab::Wallhaven);
                let spec = build_wallhaven_search_spec(&state);
                wh_worker.schedule_page(spec, 1, false, None);
                state.wallhaven_searching = true;
                frame_dirty = true;
            }
        } else {
            if state.wallhaven_searching || state.wallhaven_loading_more {
                wh_worker.cancel();
                state.wallhaven_searching = false;
                state.wallhaven_loading_more = false;
                frame_dirty = true;
            }
            if (!state.wallhaven_enabled || wh_blocked_by_nsfw_only) && wh_loaded_sig.is_some() {
                wh_loaded_sig = None;
                replace_wallhaven_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    Vec::new(),
                    None,
                );
                state.wallhaven_page = 0;
                state.wallhaven_last_page = 0;
                state.wallhaven_total = 0;
                frame_dirty = true;
            }
        }

        // D03-P1-19: ExtraSources query & purity scheduling is decoupled from Wallhaven and
        // debounced at 350 ms; clear stale previous-query extra-source items when query changes,
        // and bump generation + refetch whenever either query or ContentPurity changes.
        let cur_extra_query = state.query.trim().to_string();
        let cur_extra_nsfw_only = state.content_purity == ContentPurity::Nsfw && state.nsfw_only;
        let cur_extra_sig = (
            cur_extra_query.clone(),
            state.content_purity,
            cur_extra_nsfw_only,
        );
        if network_sources_booted && cur_extra_sig != last_extra_sig {
            let query_changed = cur_extra_sig.0 != last_extra_sig.0;
            let nsfw_only_changed = cur_extra_sig.2 != last_extra_sig.2;
            last_extra_sig = cur_extra_sig;
            if query_changed || nsfw_only_changed {
                clear_extra_source_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    None,
                );
            }
            state.space_page = 0;
            state.space_has_more = false;
            state.polyhaven_page = 0;
            state.polyhaven_has_more = false;
            state.konachan_page = 0;
            state.konachan_has_more = false;
            state.alphacoders_page = 0;
            state.alphacoders_has_more = false;
            extra_worker.set_purity(state.content_purity.into());
            extra_worker.set_nsfw_only(cur_extra_nsfw_only);
            state.extra_loading_space = true;
            state.extra_loading_konachan = state.konachan_enabled;
            state.extra_loading_alphacoders = state.has_alphacoders_api_key();
            extra_worker.schedule_all_enabled(&cur_extra_query, 1);
            frame_dirty = true;
        }

        // Non-blocking drain of ALL verified Wallhaven page batches (initial + infinite scroll appends).
        for update in wh_worker.drain_updates() {
            frame_dirty = true;
            state.wallhaven_searching = !update.done;
            state.wallhaven_loading_more = false;
            if update.rate_limited {
                wh_rate_limit_until = wh_rate_limit_until.max(now + Duration::from_secs(10));
            } else if update.append && update.page == 0 && update.done && update.items.is_empty() {
                wh_rate_limit_until = wh_rate_limit_until.max(now + Duration::from_secs(5));
            }
            if update.page > 0 {
                state.wallhaven_page = update.page;
            }
            if update.last_page > 0 {
                state.wallhaven_last_page = update.last_page;
            }
            if update.total > 0 {
                state.wallhaven_total = update.total.min(u32::MAX as u64) as u32;
            }
            if let Some(seed) = update.seed {
                wh_seed = Some(seed);
            }
            if update.rate_limited || is_error_status(&update.status) {
                state.wh_fetch_status = classify_fetch_status(&update.status, update.rate_limited);
            } else if !update.items.is_empty() || update.done {
                state.wh_fetch_status = SourceFetchStatus::Idle;
            }
            if !update.status.is_empty() {
                let wh_tab_visible = matches!(state.filter, FilterTab::Wallhaven | FilterTab::All);
                if (wh_silent_startup && state.filter == FilterTab::All && state.query.trim().is_empty())
                    || !wh_tab_visible
                {
                    eprintln!("rastra: background Wallhaven status: {}", update.status);
                } else if is_error_status(&update.status) {
                    set_human_error(&mut state, &update.status);
                } else {
                    state.set_status_info(update.status);
                }
            }
            if update.done {
                wh_silent_startup = false;
            }
            if update.append {
                append_wallhaven_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    update.items,
                    Some(update.raw_query),
                );
            } else {
                replace_wallhaven_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    update.items,
                    Some(update.raw_query),
                );
            }
            non_sfw_ledger.record_items(&state.items, &sources_by_id, env);
            maybe_trigger_wallhaven_infinite_scroll(
                &mut state,
                &mut wh_worker,
                &wh_seed,
                now,
                wh_rate_limit_until,
            );
        }

        // Non-blocking drain of the 4 v2.1 extra sources (Poly Haven, ESA/ESO Space, Konachan, AlphaCoders).
        for extra_update in extra_worker.drain_updates() {
            frame_dirty = true;
            let slot = extra_source_backoff_slot(extra_update.source);
            match extra_update.source {
                ExtraSourceKind::PolyHaven => state.extra_loading_poly = false,
                ExtraSourceKind::SpaceFeeds => state.extra_loading_space = false,
                ExtraSourceKind::Konachan => state.extra_loading_konachan = false,
                ExtraSourceKind::AlphaCoders => state.extra_loading_alphacoders = false,
            }
            if let Some(err_msg) = &extra_update.error {
                extra_backoff_until[slot] = now + Duration::from_secs(10);
                let status_kind = classify_fetch_status(err_msg, false);
                match extra_update.source {
                    ExtraSourceKind::SpaceFeeds => state.space_fetch_status = status_kind,
                    ExtraSourceKind::Konachan => state.konachan_fetch_status = status_kind,
                    ExtraSourceKind::AlphaCoders => state.alphacoders_fetch_status = status_kind,
                    ExtraSourceKind::PolyHaven => {}
                }
                eprintln!(
                    "rastra: extra source {} offline/unavailable: {err_msg}",
                    extra_update.source.id()
                );
                let active_tab_matches = matches!(
                    (state.filter, extra_update.source),
                    (FilterTab::Space, ExtraSourceKind::SpaceFeeds)
                        | (FilterTab::Konachan, ExtraSourceKind::Konachan)
                        | (FilterTab::AlphaCoders, ExtraSourceKind::AlphaCoders)
                );
                if active_tab_matches {
                    set_human_error(
                        &mut state,
                        &format!(
                            "{} ERR: {}",
                            extra_update.source.display_name().to_ascii_uppercase(),
                            err_msg
                        ),
                    );
                }
            } else {
                match extra_update.source {
                    ExtraSourceKind::PolyHaven => {
                        state.polyhaven_page = extra_update.page;
                        state.polyhaven_has_more = extra_update.has_more;
                    }
                    ExtraSourceKind::SpaceFeeds => {
                        state.space_fetch_status = SourceFetchStatus::Idle;
                        state.space_page = extra_update.page;
                        state.space_has_more = extra_update.has_more;
                    }
                    ExtraSourceKind::Konachan => {
                        state.konachan_fetch_status = SourceFetchStatus::Idle;
                        state.konachan_page = extra_update.page;
                        state.konachan_has_more = extra_update.has_more;
                    }
                    ExtraSourceKind::AlphaCoders => {
                        state.alphacoders_fetch_status = SourceFetchStatus::Idle;
                        state.alphacoders_page = extra_update.page;
                        state.alphacoders_has_more = extra_update.has_more;
                    }
                }
                merge_extra_source_items(
                    &mut state,
                    &mut sources_by_id,
                    &mut item_idx_by_id,
                    extra_update,
                );
                non_sfw_ledger.record_items(&state.items, &sources_by_id, env);
            }
        }

        // Drain lazy background GPU shader thumbnails and promote real PNGs into Library cards.
        for (aid, png_path) in shader_baker.drain_ready() {
            if let Some(src) = sources_by_id.get_mut(&aid) {
                src.local_image = Some(png_path.to_string_lossy().into_owned());
                thumb_pipe.invalidate_asset(
                    &mut pres,
                    &mut state,
                    aid,
                    &item_idx_by_id,
                    last_window.generation,
                );
                frame_dirty = true;
            }
        }

        // Check infinite scroll near bottom on layout/viewport updates too.
        maybe_trigger_wallhaven_infinite_scroll(
            &mut state,
            &mut wh_worker,
            &wh_seed,
            now,
            wh_rate_limit_until,
        );
        maybe_trigger_extra_infinite_scroll(
            &mut state,
            &mut extra_worker,
            now,
            &extra_backoff_until,
        );

        // Live WYSIWYG Studio Preview: Shader/Image/Video -> GPU FX pass + MasterResolver + Depth AI.
        // O2.4: shader Naga/file compile & 4K image/video decode both run off-thread in MasterResolver
        // while the resident thumbnail placeholder renders immediately.
        if state.view == GuiView::Studio {
            let sel_id = state.effective_selected_id();
            if let Some((aid, key, is_custom)) =
                preview_engine.shader_compile_target(sel_id, &state, &sources_by_id)
            {
                master_resolver.cancel_master();
                if state.clear_status_tag(StatusTag::LoadingHd) {
                    frame_dirty = true;
                }
                if !preview_engine.has_compiled_shader(&key, is_custom) {
                    master_resolver.schedule_shader(aid, key, is_custom, env.os_shader_tag());
                } else {
                    master_resolver.cancel_shader();
                }
            } else {
                master_resolver.cancel_shader();
                let master_plan: Option<(AssetId, MasterSource, bool)> = sel_id.and_then(|aid| {
                    if preview_engine.has_master_hero(aid) {
                        return None;
                    }
                    let src = sources_by_id.get(&aid)?;
                    let is_video = item_idx_by_id
                        .get(&aid)
                        .and_then(|&idx| state.items.get(idx))
                        .map(|it| it.kind == ItemKind::Video)
                        .or_else(|| {
                            state
                                .saved_items
                                .iter()
                                .find(|sv| sv.id == aid)
                                .map(|sv| sv.kind == ItemKind::Video)
                        })
                        .unwrap_or(false);
                    if let Some(local_path) =
                        StudioPreviewEngine::resolve_local_master_path(src, is_video, env)
                    {
                        return Some((aid, MasterSource::LocalFile(local_path), false));
                    }
                    if is_video && Path::new(&src.target).is_file() {
                        return Some((
                            aid,
                            MasterSource::VideoPoster {
                                video_path: PathBuf::from(&src.target),
                            },
                            true,
                        ));
                    }
                    if let Some(entry) = &src.catalog_v1 {
                        Some((aid, MasterSource::CatalogV1(entry.clone()), true))
                    } else if let Some(v2_ref) = &src.catalog_v2 {
                        v2_ctx.as_ref().map(|ctx| {
                            (
                                aid,
                                MasterSource::CatalogV2 {
                                    bucket_root: ctx.bucket_root.clone(),
                                    local_v2_dir: ctx.local_v2_dir.clone(),
                                    manifest: Arc::clone(&ctx.manifest),
                                    entry_id: v2_ref.entry_id.clone(),
                                    title: v2_ref.title.clone(),
                                    source: v2_ref.source.clone(),
                                    license: v2_ref.license.clone(),
                                    width: v2_ref.width,
                                    height: v2_ref.height,
                                    luma: v2_ref.luma,
                                    shard_id: v2_ref.shard_id,
                                    detail_index: v2_ref.detail_index,
                                },
                                true,
                            )
                        })
                    } else if let Some((id, url)) = &src.wallhaven_item {
                        Some((
                            aid,
                            MasterSource::Wallhaven {
                                id: id.clone(),
                                master_url: url.clone(),
                            },
                            true,
                        ))
                    } else if let Some((id, url)) = &src.extra_source_item {
                        Some((
                            aid,
                            MasterSource::ExtraSource {
                                id: id.clone(),
                                master_url: url.clone(),
                            },
                            true,
                        ))
                    } else {
                        None
                    }
                });
                if let Some((aid, ms, show_loading_toast)) = master_plan {
                    if master_resolver.schedule_master(aid, ms, env.clone()) && show_loading_toast {
                        state.set_status_busy(
                            "LOADING HD PREVIEW...".to_string(),
                            Some(StatusTag::LoadingHd),
                        );
                        frame_dirty = true;
                    } else if !master_resolver.is_master_active(aid)
                        && state.clear_status_tag(StatusTag::LoadingHd)
                    {
                        frame_dirty = true;
                    }
                } else {
                    master_resolver.cancel_master();
                    if state.clear_status_tag(StatusTag::LoadingHd) {
                        frame_dirty = true;
                    }
                }
            }

            let preview_pending_now = pres.preview_pending();
            if preview_dirty
                || (preview_pending_now
                    && now.duration_since(last_preview_tick) >= Duration::from_millis(16))
                || (preview_animated
                    && !state.daemon_paused
                    && now.duration_since(last_preview_tick) >= Duration::from_millis(33))
            {
                let force_now = preview_dirty || preview_pending_now;
                preview_dirty = false;
                last_preview_tick = now;
                let t = start_t.elapsed().as_secs_f32();
                preview_animated = preview_engine.render_studio(
                    &mut pres,
                    &mut state,
                    &sources_by_id,
                    &cfg.fx,
                    fx_touched,
                    t,
                    force_now,
                    host,
                    env,
                );
                frame_dirty = true;
            }

            // Tier-2 AI 2.5D Depth Map scheduling when Depth AI toggle is ON.
            if state.depth_ai_enabled
                && let Some(aid) = sel_id
                && preview_engine.uploaded_depth_asset() != Some(aid)
                && let Some((rgba, dw, dh)) = preview_engine.hero_depth_sample(aid)
            {
                let cache_key = sources_by_id
                    .get(&aid)
                    .map(|s| {
                        if !s.target.is_empty() {
                            s.target.clone()
                        } else {
                            format!("asset-{aid:016x}")
                        }
                    })
                    .unwrap_or_else(|| format!("asset-{aid:016x}"));
                master_resolver.schedule_depth(
                    aid,
                    cache_root.clone(),
                    cache_key,
                    rgba.to_vec(),
                    dw,
                    dh,
                );
            }
        }

        if now.duration_since(last_ipc_poll) >= Duration::from_secs(2) {
            last_ipc_poll = now;
            daemon_ipc.request_telemetry();
            if state.view == GuiView::Displays {
                monitor_probe.request_refresh();
            }
        }
        if let Err(e) = config_saver.flush_if_due(now, &state, &cfg.fx, fx_touched, secret_origins, env) {
            config_saver.dirty_since = None;
            state.set_status_error(format!("SETTINGS SAVE FAILED: {e}"));
            frame_dirty = true;
        }

        // Advance optical fade-in, hover, status TTL, and motion springs.
        let mut fade_active = false;
        if state.view == GuiView::Library {
            let fade_step = dt / OPTICAL_FADE_LQIP_SEC;
            for card in &last_window.cards {
                if let Some(it) = state.items.get_mut(card.item_idx)
                    && it.thumb_image_id > 0
                    && it.sharp_alpha < 0.999
                {
                    it.sharp_alpha = (it.sharp_alpha + fade_step).min(1.0);
                    fade_active = true;
                }
            }
            if state.motion.tick_hover_asset(state.hovered_asset_id, dt).is_some() {
                frame_dirty = true;
            }
        }
        let status_was_visible = state.status_is_visible();
        let _ = state.tick_status(real_dt);
        let status_changed = status_was_visible != state.status_is_visible();
        let motion_active = state.motion.step(dt, state.ipc_busy);
        if motion_active || fade_active || status_changed || scroll_hover_dirty {
            frame_dirty = true;
        }

        // 3. Layout & Present ONLY when dirty (`O2.2`: 0 GPU draws when static idle!).
        if frame_dirty {
            if state.view == GuiView::Library {
                state.sync_layout();
            }
            frame_id = frame_id.wrapping_add(1);
            let present_res = {
                let (frame, hits, window) = ui_ctx.build_frame_with_window(&state, dt);
                last_hits = hits;
                last_window = window;
                pres.present(&frame, state.ui_scale)
            };
            let mut hover_dirty_next = false;
            if scroll_hover_dirty {
                scroll_hover_dirty = false;
                if let Some((cx, cy)) = last_cursor {
                    let prev_hovered = state.hovered_asset_id;
                    let prev_chrome = state.hovered_hit;
                    let prev_chrome_rect = state.hovered_hit_rect;
                    let hovered = if state.filters_open {
                        None
                    } else {
                        hover_asset_from_hits(&last_hits, cx, cy, &state.items)
                    };
                    state.set_hovered_asset(hovered);
                    let next_chrome_region = hover_chrome_region(&last_hits, cx, cy);
                    state.hovered_hit = next_chrome_region.map(|r| r.action);
                    state.hovered_hit_rect = next_chrome_region.map(|r| (r.x, r.y, r.w, r.h));
                    hover_dirty_next = state.hovered_asset_id != prev_hovered
                        || state.hovered_hit != prev_chrome
                        || state.hovered_hit_rect != prev_chrome_rect;
                }
            }
            if let Err(rc) = present_res {
                let _ = writeln!(err, "GUI present failed (code {rc})");
                exit_code = 1;
                break;
            }
            present_id = present_id.wrapping_add(1);
            if let Some(insp) = ui_inspector.as_mut() {
                insp.on_present(
                    frame_id,
                    present_id,
                    &state,
                    pres.preview_pending(),
                    &last_hits,
                    now,
                );
            }
            frame_dirty = motion_active
                || fade_active
                || state.active_drag != ActiveDrag::None
                || hover_dirty_next
                || (state.view == GuiView::Studio && preview_dirty);
        }

        // 4. Bounded background thumbnail uploads AFTER Present (`O2.2`/`O2.4`: <= 2 uploads or <= 1 ms/frame).
        let mut has_pending_thumb_uploads = false;
        if state.view == GuiView::Library {
            if thumb_pipe.drain_rejected_space_items(
                &mut pres,
                &mut state,
                &mut sources_by_id,
                &mut item_idx_by_id,
                last_window.generation,
            ) > 0
            {
                frame_dirty = true;
            }
            let mut missing_shaders: Vec<(AssetId, String)> = Vec::new();
            for aid in last_window.thumbnail_priority_ids() {
                if let Some(src) = sources_by_id.get(&aid)
                    && src.local_image.is_none()
                    && let Some(sid) = match_builtin_shader_id(&src.target)
                {
                    let candidate = shader_thumb_path(shader_baker.cache_root(), sid);
                    if !candidate.is_file() {
                        missing_shaders.push((aid, sid.to_string()));
                    }
                }
            }
            if !missing_shaders.is_empty() {
                shader_baker.enqueue(&missing_shaders);
            }
            let sync_out = thumb_pipe.sync_visible_budgeted(
                &mut pres,
                &mut state,
                &last_window,
                &mut sources_by_id,
                &mut v2_ctx,
                &item_idx_by_id,
                true,
                false,
                Some((MAX_THUMB_UPLOADS_PER_FRAME, MAX_THUMB_UPLOAD_BUDGET)),
            );
            has_pending_thumb_uploads = sync_out.has_pending;
            if sync_out.uploaded > 0 || sync_out.has_pending {
                frame_dirty = true;
            }
        } else if state.view == GuiView::Studio && state.studio_drawer_open {
            let sync_out = thumb_pipe.sync_saved_drawer_budgeted(
                &mut pres,
                &mut state,
                &mut sources_by_id,
                &mut v2_ctx,
                &item_idx_by_id,
                last_window.generation,
                Some((MAX_THUMB_UPLOADS_PER_FRAME, MAX_THUMB_UPLOAD_BUDGET)),
            );
            has_pending_thumb_uploads = sync_out.has_pending;
            if sync_out.uploaded > 0 || sync_out.has_pending {
                frame_dirty = true;
            }
        }

        // 5. Event-driven wakeup wait (`O2.2`: zero fixed 8/16/33 ms post-Present sleeps).
        let preview_pending_wait = state.view == GuiView::Studio && pres.preview_pending();
        let studio_animated_now =
            state.view == GuiView::Studio && (preview_animated || preview_pending_wait);
        let studio_tick_interval = if preview_pending_wait {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(33)
        };
        let studio_next_tick_in = studio_animated_now
            .then(|| studio_tick_interval.saturating_sub(now.duration_since(last_preview_tick)));
        let workers_active = !hydration_done
            || state.ipc_busy
            || state.wallhaven_searching
            || state.wallhaven_loading_more
            || state.extra_loading_space
            || state.extra_loading_poly
            || state.extra_loading_konachan
            || state.extra_loading_alphacoders;
        let wait_opt = compute_loop_wait(FramePacerInput {
            frame_dirty,
            has_pending_thumb_uploads,
            motion_active,
            fade_active,
            dragging: state.active_drag != ActiveDrag::None,
            studio_preview_animated: studio_animated_now,
            daemon_paused: state.daemon_paused && !preview_pending_wait,
            studio_next_tick_in,
            recent_input: now.duration_since(last_input_at) < Duration::from_millis(250),
            workers_active,
            frame_elapsed: loop_t0.elapsed(),
        });
        if let Some(wait_dur) = wait_opt {
            let _ = wake.wait_timeout(wait_dur);
        }
    }

    // D03-P1-18: flush any trailing dirty GUI config edits cleanly before exit.
    if let Err(e) = config_saver.flush_if_dirty(&state, &cfg.fx, fx_touched, secret_origins, env) {
        eprintln!("rastra: final GUI config flush failed: {e}");
    }
    host.preview_release();
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_catalog::index::index_v2::{ShardRef, V2_SCHEMA};

    #[test]
    fn gui_sync_visible_never_fetches_details_over_network_on_ui_thread() {
        let root = std::env::temp_dir().join(format!(
            "rastra_gui_sync_no_net_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let bucket_root = root.join("v2_meta");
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
                sha256: "c".repeat(64),
                lz4_bytes: 128,
                raw_bytes: 256,
                entry_count: 1,
            }],
            signature: None,
        });
        let mut v2_ctx = Some(CatalogV2Context {
            manifest: Arc::clone(&manifest),
            local_v2_dir: None,
            bucket_root: bucket_root.clone(),
            shard_cache: HashMap::new(),
            shard_order: VecDeque::new(),
        });
        let aid: AssetId = 9001;
        let mut src = LibrarySource {
            target: String::new(),
            local_image: None,
            cached_object_path: None,
            thumb_url: None,
            catalog_v1: None,
            catalog_v2: Some(V2SourceRef {
                entry_id: "v2-missing-shard".into(),
                title: "Missing Shard".into(),
                source: "NASA".into(),
                license: "US-PD".into(),
                width: 3840,
                height: 2160,
                luma: 0.4,
                shard_id: 0,
                detail_index: 0,
            }),
            wallhaven_item: None,
            extra_source_item: None,
            fallback_variant: 0,
        };

        // 1. UI-thread job prep with allow_network=true must NOT perform any HTTP fetch;
        //    instead it leaves `thumb_url` unresolved locally and delegates via `v2_detail`.
        let job = prepare_visible_thumb_job(aid, 7, ItemSource::Curated, &mut src, &mut v2_ctx, true);
        assert!(src.thumb_url.is_none(), "UI thread must not block to fetch remote details");
        assert!(v2_ctx.as_ref().unwrap().shard_cache.is_empty());
        let delegated = job.v2_detail.expect("missing shard must be handed off to ThumbWorker");
        assert_eq!(delegated.shard_id, 0);
        assert_eq!(delegated.detail_index, 0);
        assert!(job.allow_network);

        // 2. When allow_network=false, no network handoff is attached either.
        let offline_job =
            prepare_visible_thumb_job(aid, 8, ItemSource::Curated, &mut src, &mut v2_ctx, false);
        assert!(offline_job.v2_detail.is_none());
        assert!(!offline_job.allow_network);

        // 3. Full `ThumbPipeline::sync_visible` smoke test on native presenter: completes immediately
        //    without touching any network host (sync_visible does not even accept a WallpaperHost).
        if bp_ui::has_native_presenter()
            && let Ok(mut pres) = Presenter::new_headless(128, 128, 1.0)
        {
            let mut pipe = ThumbPipeline::new(root.join("cache"));
            let mut state = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
            state.items = vec![LibraryItem {
                id: aid,
                title: "Missing Shard".into(),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 3840,
                height: 2160,
                tags: vec!["space".into()],
                category: None,
                luma: Some(0.4),
                colors: vec![0x334455],
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 0.0,
                height_ratio: 0.5625,
            }];
            state.sync_layout();
            let win = state.masonry.visible_window(0.0, 760.0, 0.0);
            let idx_map = rebuild_item_index_map(&state.items);
            let mut sources = HashMap::new();
            sources.insert(aid, src);
            let t0 = Instant::now();
            let resident = pipe.sync_visible(
                &mut pres,
                &mut state,
                &win,
                &mut sources,
                &mut v2_ctx,
                &idx_map,
                false,
                true,
            );
            assert_eq!(resident, 0);
            assert!(t0.elapsed() < Duration::from_secs(1));
            assert!(v2_ctx.as_ref().unwrap().shard_cache.is_empty());
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn studio_28_fx_config_mapping_and_auto_adapt_luma_wiring() {
        let base = PersistedFxConfig::default();
        let mut s = GuiState::new(GuiView::Studio, ThemeId::CeladonSage, true);
        s.set_auto_adapt(true);
        s.set_wallpaper_luma(0.12, 0.12);
        assert!(s.auto_adapt_dark, "dark wallpaper must flip auto-adapt dark");
        s.set_wallpaper_luma(0.88, 0.88);
        assert!(!s.auto_adapt_dark, "bright wallpaper must flip auto-adapt light");

        for desc in bp_ui::ALL_STUDIO_FX {
            s.select_studio_fx(desc.id);
            let cfg = build_effective_fx_config(&s, &base, true);
            if let Some(expected_mode) = studio_fx_id_to_core_mode(desc.id) {
                assert_eq!(cfg.mode, expected_mode, "mismatch for {:?}", desc.id);
            }
        }
    }

    #[test]
    fn clean_and_legacy_fx_chips_always_overwrite_persisted_advanced_modes() {
        for persisted_mode in [
            "matrix_rain",
            "halftone_cmyk",
            "blue_noise_dither",
            "pixel_art",
            "braille_led",
            "gaussian_blur",
            "vhs",
        ] {
            let base = PersistedFxConfig {
                mode: persisted_mode.to_string(),
                ..PersistedFxConfig::default()
            };
            let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            s.select_studio_fx(StudioFxId::Clean);
            let clean_cfg = build_effective_fx_config(&s, &base, true);
            assert_eq!(
                clean_cfg.mode,
                CoreFxMode::None,
                "Clean must overwrite persisted {persisted_mode}"
            );
            let clean_v2 = build_studio_fx_v2(&s, &base, true);
            assert!(!clean_v2.matrix_rain, "Clean must clear matrix_rain for {persisted_mode}");
            assert_eq!(clean_v2.base.mode, CoreFxMode::None);
        }

        // Legacy chips directly overwrite colliding advanced modes as well.
        for (persisted_mode, chip, expected) in [
            ("braille_led", StudioFxId::Ascii, CoreFxMode::Ascii),
            ("halftone_cmyk", StudioFxId::Halftone, CoreFxMode::Halftone),
            ("blue_noise_dither", StudioFxId::BayerDither, CoreFxMode::BayerDither),
            ("pixel_art", StudioFxId::Quantize, CoreFxMode::RetroQuantize),
        ] {
            let base = PersistedFxConfig {
                mode: persisted_mode.to_string(),
                ..PersistedFxConfig::default()
            };
            let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            s.select_studio_fx(chip);
            let cfg = build_effective_fx_config(&s, &base, true);
            assert_eq!(cfg.mode, expected, "{chip:?} must overwrite {persisted_mode}");
        }
    }

    #[test]
    fn studio_fx_desc_animated_flags_match_bp_core_1_to_1() {
        for desc in bp_ui::ALL_STUDIO_FX {
            let mode = studio_fx_id_to_core_mode(desc.id).expect("primary studio mode");
            let core_animated = bp_core::effects::is_animated(&FxConfig {
                mode,
                ..FxConfig::default()
            });
            assert_eq!(
                desc.animated, core_animated,
                "StudioFxDesc.animated mismatch for {:?}",
                desc.id
            );
        }
    }

    #[test]
    fn studio_preview_and_apply_ipc_send_identical_256b_fx_v2_payloads() {
        let dir = std::env::temp_dir().join(format!("rastra_wysiwyg_parity_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base = PersistedFxConfig::default();
        for desc in bp_ui::ALL_STUDIO_FX {
            if matches!(desc.id, StudioFxId::Clean) {
                continue;
            }
            let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            s.post_grain = false;
            s.select_studio_fx(StudioFxId::Clean);
            s.select_studio_fx(desc.id);
            s.fx_state.motion = 0.65;
            s.fx_state.param_a = 0.35;
            s.fx_state.param_b = 0.72;
            s.fx_state.param_c = 0.24;
            s.fx_speed = 1.45;
            let fx_v2 = build_studio_fx_v2(&s, &base, true);
            let expected_bytes = bp_core::effects::pack_fx_params_v2(&fx_v2);
            assert_eq!(expected_bytes.len(), 256);

            let req = crate::commands::prepare_apply_request_v2(
                1,
                "shader:blueprint_iso_grid",
                "all",
                ScaleMode::Fill,
                60,
                0.75,
                s.fx_speed,
                50,
                true,
                true,
                true,
                Some(&fx_v2),
                &env,
            )
            .expect("prepare apply v2");
            assert_eq!(
                req.packed_fx, expected_bytes,
                "WYSIWYG <-> APPLY 256B FX mismatch for {:?}",
                desc.id
            );
            assert!(!req.fx_msl.is_empty(), "missing FX shader for {:?}", desc.id);

            // Also verify full Studio -> PersistedFxConfig -> daemon restore round-trip parity
            // including modular `motion`, `param_a/b/c`, and `speed`!
            let persisted_cfg = WallpaperConfig {
                active_id: "shader:blueprint_iso_grid".to_string(),
                display_id: "all".to_string(),
                scale_mode: ScaleMode::Fill,
                fps_limit: 60,
                render_scale: 0.75,
                shader_speed: s.fx_speed,
                volume: 50,
                muted: true,
                pause_on_fullscreen: true,
                pause_on_battery: true,
                fx: PersistedFxConfig::from(&fx_v2),
                ..WallpaperConfig::default()
            };
            let restore_req =
                crate::commands::build_restore_request_from_config(&persisted_cfg, &env)
                    .expect("build restore request");
            assert_eq!(
                restore_req.packed_fx, expected_bytes,
                "Studio -> PersistedFxConfig -> Restore 256B FX mismatch for {:?}",
                desc.id
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gui_imports_large_4k_video_above_256mib_without_blocking() {
        let dir = std::env::temp_dir().join(format!("rastra_large_4k_video_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let video_path = dir.join("loop_4k.mp4");
        let file = fs::File::create(&video_path).unwrap();
        let mut head = vec![0u8; 32];
        head[..8].copy_from_slice(&[0, 0, 0, 24, b'f', b't', b'y', b'p']);
        head[8..12].copy_from_slice(b"isom");
        use std::io::Write as _;
        (&file).write_all(&head).unwrap();
        let large_len = bp_core::video_submission::MAX_VIDEO_BYTES + 44 * 1024 * 1024;
        file.set_len(large_len).unwrap();
        drop(file);

        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&state.items);
        let t0 = std::time::Instant::now();
        import_dropped_or_picked_path(
            video_path.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "GUI local 4K video import stalled: {:?}",
            t0.elapsed()
        );
        assert!(
            !state.status.starts_with("IMPORT ERR"),
            "GUI rejected >256 MiB local 4K video: {}",
            state.status
        );
        let saved = load_config_checked(&env.config_path()).unwrap();
        assert_eq!(saved.local_videos.len(), 1);
        assert_eq!(saved.local_videos[0].file_size_bytes, large_len);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn instant_wallhaven_tab_autoload_and_natural_queries_avoid_false_empty_state() {
        use bp_catalog::connectors::byok::ByokItem;
        use bp_catalog::Origin;

        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&s.items);
        assert!(s.wallhaven_enabled);
        s.set_wallhaven_enabled(false);
        assert!(!s.wallhaven_enabled);

        // Clicking WALLHAVEN tab auto-enables Wallhaven without any hidden toggle.
        s.set_filter(FilterTab::Wallhaven);
        assert!(s.wallhaven_enabled);

        for (query_str, category) in [
            ("", "general"),
            ("cyberpunk", "general"),
            ("goku", "anime"),
            ("гоку", "anime"),
            ("аниме", "anime"),
        ] {
            s.set_query(query_str.to_string());
            let card = VerifiedWallhavenCard {
                item: ByokItem {
                    rating: bp_catalog::ContentRating::Sfw,
                    id: "wallhaven-abc123".into(),
                    title: "Wallhaven abc123".into(),
                    width: 3840,
                    height: 2160,
                    master_url: "https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg".into(),
                    thumb_url: "https://th.wallhaven.cc/lg/ab/abc123.jpg".into(),
                    page_url: "https://wallhaven.cc/w/abc123".into(),
                    source: "Wallhaven".into(),
                    license: "Unverified".into(),
                    attribution: "Wallhaven".into(),
                    origin: Origin::OptInWallhaven,
                },
                category: category.to_string(),
                // Instant 1-request Wallhaven /search returns empty tags[].
                tags: Vec::new(),
                colors: vec![0x0066cc],
            };
            replace_wallhaven_items(
                &mut s,
                &mut sources,
                &mut idx_map,
                vec![card],
                Some(query_str.to_string()),
            );
            let hits = s.filtered_indices();
            assert_eq!(
                hits.len(),
                1,
                "instant Wallhaven query {query_str:?} must NOT produce false NO EXACT MATCHES"
            );
            assert_eq!(s.items[hits[0]].source, ItemSource::Wallhaven);
        }
    }

    #[test]
    fn gui_persists_imported_local_videos_loads_on_startup_and_prunes_missing() {
        let dir = std::env::temp_dir().join(format!("rastra_gui_local_vid_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let video_path = dir.join("studio_loop.webm");
        let mut bytes = vec![0u8; 4096];
        bytes[..4].copy_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
        fs::write(&video_path, &bytes).unwrap();

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&s.items);

        // 1. GUI import registers and persists local video via config::register_local_video + save_config_checked.
        import_dropped_or_picked_path(
            video_path.to_str().unwrap(),
            &mut s,
            &mut sources,
            &mut idx_map,
            &env,
        );
        let persisted = load_config_checked(&env.config_path()).expect("config saved");
        assert_eq!(persisted.local_videos.len(), 1);
        assert_eq!(persisted.local_videos[0].title, "studio_loop");
        assert!(s.items.iter().any(|it| it.kind == ItemKind::Video && it.title == "STUDIO_LOOP"));

        // 2. Startup loads persisted local_videos into Library items immediately.
        let host = bp_host::MockHost::default();
        let ga = GuiArgs::default();
        let startup_cfg = load_and_prune_gui_config(&env);
        let (startup_state, startup_sources, _, _, _) =
            build_gui_state_and_sources(&ga, &startup_cfg, &host, &env);
        let loaded_vid = startup_state
            .items
            .iter()
            .find(|it| it.kind == ItemKind::Video && it.source == ItemSource::Local && it.title == "STUDIO_LOOP")
            .expect("persisted local video must appear on GUI startup");
        assert_eq!(
            startup_sources.get(&loaded_vid.id).map(|v| v.target.as_str()),
            Some(persisted.local_videos[0].path.as_str())
        );

        // 3. Deleting the file causes startup pruning to remove the stale entry safely.
        fs::remove_file(&video_path).unwrap();
        let pruned_cfg = load_and_prune_gui_config(&env);
        assert!(pruned_cfg.local_videos.is_empty());
        let reloaded = load_config_checked(&env.config_path()).expect("pruned config saved");
        assert!(reloaded.local_videos.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v21_pin_cap_prevents_budget_pinned_with_48_640x360_cards() {
        use bp_ui::virtual_grid::VisibleCard;
        use thumb_cache::{THUMB_DECODE_H, THUMB_DECODE_W};

        let thumb_bytes = (THUMB_DECODE_W as u64) * (THUMB_DECODE_H as u64) * 4; // 921,600 B
        let mut lru = GpuThumbLru::with_default_budget();
        let mut cards = Vec::new();
        for i in 0..48usize {
            cards.push(VisibleCard {
                item_idx: i,
                asset_id: (i + 1) as AssetId,
                col: i % 4,
                x: (i % 4) as f32 * 300.0,
                y: (i / 4) as f32 * 200.0,
                w: 280.0,
                h: 180.0,
                on_screen: i < 36, // even if 36 report on_screen, pin cap clamps strictly to 32!
                dist_from_center: i as f32 * 10.0,
            });
        }
        let win = VisibleWindow {
            generation: 1,
            cards,
            ..VisibleWindow::default()
        };
        let pinned = pinned_onscreen_ids(&win);
        assert!(
            pinned.len() <= MAX_PINNED_ONSCREEN_THUMBS,
            "pin cap exceeded: {}",
            pinned.len()
        );
        // Inserting all 48 cards (on-screen + offscreen overscan) must NEVER hit BudgetPinned.
        for id in 1u64..=48 {
            let plan = lru
                .prepare_insert(id, thumb_bytes, &pinned)
                .expect("640x360 card within 32 MiB must never hit BudgetPinned");
            lru.commit_insert(id, plan.slot, THUMB_DECODE_W, THUMB_DECODE_H, 1);
            assert!(lru.used_bytes() <= lru.budget_bytes());
        }
        for pid in &pinned {
            assert!(lru.contains(*pid), "pinned on-screen card {pid} evicted");
        }
    }

    #[test]
    fn v21_append_wallhaven_items_dedups_and_preserves_scroll_selection_and_thumbs() {
        use bp_catalog::connectors::byok::ByokItem;
        use bp_catalog::Origin;

        let make_card = |id: &str| VerifiedWallhavenCard {
            item: ByokItem {
                rating: bp_catalog::ContentRating::Sfw,
                id: id.into(),
                title: format!("WH {id}"),
                width: 3840,
                height: 2160,
                master_url: format!("https://w.wallhaven.cc/full/aa/wallhaven-{id}.jpg"),
                thumb_url: format!("https://th.wallhaven.cc/lg/aa/{id}.jpg"),
                page_url: format!("https://wallhaven.cc/w/{id}"),
                source: "Wallhaven".into(),
                license: "Unverified".into(),
                attribution: "Wallhaven".into(),
                origin: Origin::OptInWallhaven,
            },
            category: "general".into(),
            tags: Vec::new(),
            colors: vec![0x0066cc],
        };

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.viewport_w = 1280.0;
        s.viewport_h = 760.0;
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&s.items);

        // Page 1: 24 cards.
        let p1: Vec<_> = (1..=24).map(|n| make_card(&format!("p1_{n}"))).collect();
        replace_wallhaven_items(&mut s, &mut sources, &mut idx_map, p1, Some(String::new()));
        s.set_filter(FilterTab::Wallhaven);
        let kept_id = s.items.iter().find(|it| it.source == ItemSource::Wallhaven).unwrap().id;
        s.select_asset(kept_id);
        let kept_idx = *idx_map.get(&kept_id).unwrap();
        s.items[kept_idx].thumb_image_id = 7;
        s.scroll_y = 420.0;
        s.library_scroll_y = 420.0;

        // Page 2: 2 duplicates from page 1 + 22 fresh cards -> adds exactly 22.
        let mut p2: Vec<_> = vec![make_card("p1_1"), make_card("p1_24")];
        p2.extend((1..=22).map(|n| make_card(&format!("p2_{n}"))));
        let added = append_wallhaven_items(&mut s, &mut sources, &mut idx_map, p2, Some(String::new()));
        assert_eq!(added, 22);
        assert_eq!(s.selected_asset_id, Some(kept_id));
        assert!((s.scroll_y - 420.0).abs() < 0.01, "scroll_y changed: {}", s.scroll_y);
        assert_eq!(
            s.items[*idx_map.get(&kept_id).unwrap()].thumb_image_id,
            7,
            "resident thumbnail texture must be preserved across infinite-scroll append"
        );
    }

    #[test]
    fn v21_target_display_keeps_all_validates_live_monitors_and_blocks_demo_ids() {
        let live_mons = vec![
            MonitorInfo {
                index: 0,
                display_id: "display-69733382".into(),
                name: "Built-in".into(),
                x: 0,
                y: 0,
                width: 3024,
                height: 1964,
                scale_factor: 2.0,
                is_primary: true,
            },
            MonitorInfo {
                index: 1,
                display_id: "display-99112233".into(),
                name: "Studio Display".into(),
                x: 3024,
                y: 0,
                width: 5120,
                height: 2880,
                scale_factor: 2.0,
                is_primary: false,
            },
        ];
        // Keeps "all" intact.
        assert_eq!(resolve_gui_target_display("all", &live_mons), "all");
        assert_eq!(resolve_gui_target_display("", &live_mons), "all");
        // Valid live monitor preserved.
        assert_eq!(
            resolve_gui_target_display("display-99112233", &live_mons),
            "display-99112233"
        );
        // Stale or demo IDs fall back cleanly to "all".
        assert_eq!(resolve_gui_target_display("d1", &live_mons), "all");
        assert_eq!(resolve_gui_target_display("d2", &live_mons), "all");
        assert_eq!(resolve_gui_target_display("unplugged-999", &live_mons), "all");
        assert_eq!(resolve_gui_target_display("display-69733382", &[]), "all");

        // Production apply sanitizer never leaks demo "d1"/"d2" IDs.
        let demo = bp_ui::state::default_monitors();
        assert_eq!(sanitize_production_display_id("d1", &demo, false), "all");
        assert_eq!(sanitize_production_display_id("d2", &demo, false), "all");
        let real_specs = vec![MonitorSpec {
            id: "display-69733382".into(),
            label: "MAIN".into(),
            is_primary: true,
            x: 0,
            y: 0,
            width: 3024,
            height: 1964,
        }];
        assert_eq!(
            sanitize_production_display_id("display-69733382", &real_specs, true),
            "display-69733382"
        );
        assert_eq!(sanitize_production_display_id("d1", &real_specs, true), "all");
    }

    #[test]
    fn v21_extra_source_items_preserve_attributions_and_dedup() {
        use bp_catalog::connectors::byok::ByokItem;
        use bp_catalog::Origin;

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&s.items);
        let update = ExtraSourceUpdate {
            generation: 1,
            source: ExtraSourceKind::PolyHaven,
            query_text: String::new(),
            items: vec![ByokItem {
                rating: bp_catalog::ContentRating::Sfw,
                id: "polyhaven:alps_field:01".into(),
                title: "Alps Field Backplate".into(),
                width: 6000,
                height: 4000,
                master_url: "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/alps_field/jpg_pretty/01.jpg".into(),
                thumb_url: "https://cdn.polyhaven.org/asset_img/thumbs/alps_field.png".into(),
                page_url: "https://polyhaven.com/a/alps_field".into(),
                source: "Poly Haven".into(),
                license: "CC0-1.0".into(),
                attribution: "Powered by Poly Haven".into(),
                origin: Origin::Builtin,
            }],
            attribution: ExtraSourceKind::PolyHaven.required_attribution_banner(),
            page: 1,
            has_more: false,
            error: None,
        };
        assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, update.clone()), 1);
        // Re-merging identical page deduplicates cleanly.
        assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, update), 0);
        let added = s.items.last().unwrap();
        assert_eq!(added.source, ItemSource::PolyHaven);
        assert!(added.tags.iter().any(|t| t == "Powered by Poly Haven"));
        assert!(sources.get(&added.id).and_then(|src| src.extra_source_item.as_ref()).is_some());
    }

    #[test]
    fn v22_daemon_telemetry_never_overwrites_user_fps_limit() {
        let mut s = GuiState::new(GuiView::Displays, ThemeId::TwilightSlate, true);
        s.fps_limit = 30;
        apply_daemon_telemetry(
            &mut s,
            DaemonTelemetry {
                daemon_running: true,
                daemon_paused: Some(true),
                daemon_auto_paused: Some(false),
                daemon_fps: Some(60),
                daemon_rss_mb: Some(24.5),
                daemon_gpu_ms: Some(1.2),
            },
        );
        assert_eq!(s.fps_limit, 30, "telemetry must never clobber user fps_limit");
        assert_eq!(s.daemon_fps, Some(60));
        assert!(s.daemon_paused);
        assert!((s.daemon_rss_mb - 24.5).abs() < 0.01);
    }

    #[test]
    fn v22_wallhaven_sig_preserves_pages_across_filter_tab_switches() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.set_filter(FilterTab::All);
        let sig_all = wallhaven_query_signature(&s);
        s.set_filter(FilterTab::Wallhaven);
        let sig_wh = wallhaven_query_signature(&s);
        s.set_filter(FilterTab::Shaders);
        let sig_sh = wallhaven_query_signature(&s);
        assert_eq!(sig_all, sig_wh, "ALL <-> WALLHAVEN must keep Wallhaven signature intact");
        assert_eq!(sig_wh, sig_sh, "FilterTab must not invalidate Wallhaven query signature");
    }

    #[test]
    fn v22_text_input_ignores_cmd_ctrl_shortcuts_but_allows_altgr() {
        assert_eq!(should_accept_text_input(0, 'a' as u32), Some('a'));
        assert_eq!(should_accept_text_input(BP_MOD_SHIFT, 'A' as u32), Some('A'));
        assert_eq!(should_accept_text_input(BP_MOD_SUPER, 'v' as u32), None);
        assert_eq!(should_accept_text_input(BP_MOD_CTRL, 'c' as u32), None);
        assert_eq!(should_accept_text_input(BP_MOD_SUPER | BP_MOD_ALT, 'v' as u32), None);
        // Windows AltGr (CTRL | ALT without SUPER) passes through for international characters.
        assert_eq!(should_accept_text_input(BP_MOD_CTRL | BP_MOD_ALT, '@' as u32), Some('@'));
    }

    #[test]
    fn v22_live_ui_scale_allows_windows_400_pct_dpi() {
        assert_eq!(sanitize_live_ui_scale(3.5), 3.5);
        assert_eq!(sanitize_live_ui_scale(4.0), 4.0);
        assert_eq!(sanitize_live_ui_scale(0.5), 0.5);
        assert_eq!(sanitize_live_ui_scale(10.0), 8.0);
        assert_eq!(sanitize_live_ui_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_live_ui_scale(0.0), 1.0);
    }

    #[test]
    fn v22_persist_gui_config_never_copies_env_or_keyfile_secret_into_config_json() {
        let dir = std::env::temp_dir().join(format!("rastra_wh_origin_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let initial = WallpaperConfig::default();
        save_config_checked(&env.config_path(), &initial, None).unwrap();

        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.wh_api_key_input = "env-secret-should-not-leak".to_string();
        s.ac_api_key_input = "ac-env-secret-should-not-leak".to_string();

        // Saving with Env or KeyFile provenance must NOT write secrets into config.json.
        persist_gui_config(
            &s,
            &initial.fx,
            false,
            None,
            GuiSecretOrigins {
                wallhaven: WallhavenKeyOrigin::Env,
                alphacoders: WallhavenKeyOrigin::Env,
                konachan_persist: false,
            },
            &env,
        )
        .expect("env save");
        let after_env = load_config_checked(&env.config_path()).unwrap();
        assert!(after_env.wallhaven_api_key.as_opt_str().is_none());
        assert!(after_env.alphacoders_api_key.as_opt_str().is_none());

        persist_gui_config(
            &s,
            &initial.fx,
            false,
            None,
            GuiSecretOrigins {
                wallhaven: WallhavenKeyOrigin::KeyFile,
                alphacoders: WallhavenKeyOrigin::KeyFile,
                konachan_persist: false,
            },
            &env,
        )
        .expect("keyfile save");
        let after_kf = load_config_checked(&env.config_path()).unwrap();
        assert!(after_kf.wallhaven_api_key.as_opt_str().is_none());
        assert!(after_kf.alphacoders_api_key.as_opt_str().is_none());

        // Saving after explicit user edit persists cleanly.
        s.wh_api_key_input = "user-entered-key-999".to_string();
        s.ac_api_key_input = "ac-user-entered-key-777".to_string();
        s.konachan_enabled = true;
        persist_gui_config(
            &s,
            &initial.fx,
            false,
            None,
            GuiSecretOrigins {
                wallhaven: WallhavenKeyOrigin::UserEdited,
                alphacoders: WallhavenKeyOrigin::UserEdited,
                konachan_persist: true,
            },
            &env,
        )
        .expect("user save");
        let after_user = load_config_checked(&env.config_path()).unwrap();
        assert_eq!(
            after_user.wallhaven_api_key.as_opt_str(),
            Some("user-entered-key-999")
        );
        assert_eq!(
            after_user.alphacoders_api_key.as_opt_str(),
            Some("ac-user-entered-key-777")
        );
        assert!(after_user.konachan_enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v22_startup_syncs_fx_category_and_snaps_split_pos_motion() {
        let dir = std::env::temp_dir().join(format!("rastra_startup_sync_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let mut cfg = WallpaperConfig::default();
        cfg.fx.mode = "living_scene".to_string();
        cfg.fx.split_enabled = true;
        cfg.fx.split_pos = 0.80;
        let ga = GuiArgs {
            view: "studio".to_string(),
            ..GuiArgs::default()
        };
        let host = bp_host::MockHost::default();
        let (state, _, _, _, _) = build_gui_state_and_sources(&ga, &cfg, &host, &env);
        assert_eq!(state.fx_state.active_category, bp_ui::FxCategory::Live);
        assert_eq!(state.fx_state.live_fx, Some(bp_ui::LiveFxId::Living));
        assert!((state.split_pos - 0.80).abs() < 0.001);
        assert!(
            (state.motion.split_pos.value - 0.80).abs() < 0.001,
            "startup split_pos motion must snap to persisted 0.80, got {}",
            state.motion.split_pos.value
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v221_debounced_config_saver_coalesces_rapid_edits_and_flushes_on_deadline_or_exit() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_debounced_cfg_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let initial = WallpaperConfig::default();
        save_config_checked(&env.config_path(), &initial, None).unwrap();

        let mut s = GuiState::new(GuiView::Displays, ThemeId::TwilightSlate, true);
        let mut saver = DebouncedConfigSaver::default();
        let t0 = Instant::now();

        // Rapid setting clicks push trailing deadline forward without immediate disk write.
        s.fps_limit = 30;
        saver.mark_dirty(t0);
        assert!(saver.is_dirty());
        let no_origins = GuiSecretOrigins {
            wallhaven: WallhavenKeyOrigin::None,
            alphacoders: WallhavenKeyOrigin::None,
            konachan_persist: false,
        };
        assert!(!saver
            .flush_if_due(
                t0 + Duration::from_millis(200),
                &s,
                &initial.fx,
                false,
                no_origins,
                &env,
            )
            .unwrap());
        assert_eq!(load_config_checked(&env.config_path()).unwrap().fps_limit, initial.fps_limit);

        // Second rapid click at +250 ms resets trailing 400 ms window.
        s.fps_limit = 60;
        saver.mark_dirty(t0 + Duration::from_millis(250));
        assert!(!saver
            .flush_if_due(
                t0 + Duration::from_millis(500),
                &s,
                &initial.fx,
                false,
                no_origins,
                &env,
            )
            .unwrap());

        // After >= 400 ms quiet period (250 + 400 = 650 ms), trailing flush writes once.
        assert!(saver
            .flush_if_due(
                t0 + Duration::from_millis(650),
                &s,
                &initial.fx,
                false,
                no_origins,
                &env,
            )
            .unwrap());
        assert!(!saver.is_dirty());
        assert_eq!(load_config_checked(&env.config_path()).unwrap().fps_limit, 60);

        // Dirty edit flushed immediately on window close/exit (`flush_if_dirty`).
        s.fps_limit = 45;
        saver.mark_dirty(t0 + Duration::from_millis(700));
        assert!(saver.flush_if_dirty(&s, &initial.fx, false, no_origins, &env).unwrap());
        assert!(!saver.is_dirty());
        assert_eq!(load_config_checked(&env.config_path()).unwrap().fps_limit, 45);
        // Clean exit is a no-op.
        assert!(!saver.flush_if_dirty(&s, &initial.fx, false, no_origins, &env).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v221_extra_sources_replaces_and_clears_stale_previous_query_items() {
        use bp_catalog::connectors::byok::ByokItem;
        use bp_catalog::license::Origin;
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.items.clear();
        let mut sources = HashMap::new();
        // Seed a built-in shader that must survive extra-source clearing/replacement.
        let shader_id: AssetId = 10;
        s.items.push(LibraryItem {
            id: shader_id,
            title: "AURORA".into(),
            kind: ItemKind::Shader,
            source: ItemSource::BuiltinShader,
            rating: ContentRating::Sfw,
            width: 0,
            height: 0,
            tags: Vec::new(),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        });
        sources.insert(
            shader_id,
            LibrarySource {
                target: "shader:aurora".into(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 0,
            },
        );
        let mut idx_map = rebuild_item_index_map(&s.items);

        let make_item = |id: &str, title: &str| ByokItem {
            rating: bp_catalog::ContentRating::Sfw,
            id: id.into(),
            title: title.into(),
            width: 3840,
            height: 2160,
            master_url: format!("https://dl.polyhaven.org/file/{id}.jpg"),
            thumb_url: format!("https://cdn.polyhaven.org/thumbs/{id}.png"),
            page_url: format!("https://polyhaven.com/a/{id}"),
            source: "Poly Haven".into(),
            license: "CC0-1.0".into(),
            attribution: "Powered by Poly Haven".into(),
            origin: Origin::Builtin,
        };

        // Query 1: "alps"
        let q1 = ExtraSourceUpdate {
            generation: 1,
            source: ExtraSourceKind::PolyHaven,
            query_text: "alps".into(),
            items: vec![make_item("alps_1", "Alps Field")],
            attribution: ExtraSourceKind::PolyHaven.required_attribution_banner(),
            page: 1,
            has_more: false,
            error: None,
        };
        assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, q1), 1);
        assert_eq!(s.items.len(), 2);

        // Query 2 page 1 ("mars") replaces stale "alps_1" cleanly without accumulating.
        let q2 = ExtraSourceUpdate {
            generation: 2,
            source: ExtraSourceKind::PolyHaven,
            query_text: "mars".into(),
            items: vec![make_item("mars_1", "Mars Ridge")],
            attribution: ExtraSourceKind::PolyHaven.required_attribution_banner(),
            page: 1,
            has_more: true,
            error: None,
        };
        assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, q2), 1);
        assert_eq!(s.items.len(), 2);
        assert!(s.items.iter().any(|it| it.title == "MARS RIDGE"));
        assert!(!s.items.iter().any(|it| it.title == "ALPS FIELD"));

        // Page 2 appends without pruning page 1.
        let q2_p2 = ExtraSourceUpdate {
            generation: 2,
            source: ExtraSourceKind::PolyHaven,
            query_text: "mars".into(),
            items: vec![make_item("mars_2", "Mars Crater")],
            attribution: ExtraSourceKind::PolyHaven.required_attribution_banner(),
            page: 2,
            has_more: false,
            error: None,
        };
        assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, q2_p2), 1);
        assert_eq!(s.items.len(), 3);

        // Clearing all extra sources on query change removes only extra-source cards.
        let removed = clear_extra_source_items(&mut s, &mut sources, &mut idx_map, None);
        assert_eq!(removed, 2);
        assert_eq!(s.items.len(), 1);
        assert_eq!(s.items[0].id, shader_id);
    }

    #[test]
    fn v221_toggle_depth_ai_off_cancels_in_flight_job_and_ignores_stale_results() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "rastra_toggle_depth_off_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut pres = Presenter::new_headless(640, 360, 1.0).expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut resolver = MasterResolver::spawn();
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let aid: AssetId = s.items[0].id;
        s.selected_idx = 0;
        s.selected_asset_id = Some(aid);
        s.depth_ai_enabled = true;
        engine.set_uploaded_depth(Some(aid));

        let rgba = vec![128u8; 64 * 36 * 4];
        assert!(resolver.schedule_depth(aid, dir.clone(), "depth-cancel-test".into(), rgba, 64, 36));
        assert!(should_apply_depth_outcome(&s, aid));

        // Toggle Depth AI OFF: cancels in-flight depth job and clears uploaded depth asset.
        handle_toggle_depth_ai(&mut s, &mut resolver, &mut engine, &mut pres);
        assert!(!s.depth_ai_enabled);
        assert_eq!(engine.uploaded_depth_asset(), None);
        assert!(
            !should_apply_depth_outcome(&s, aid),
            "stale poll_depth results must be ignored while depth_ai_enabled == false"
        );
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            resolver.poll_depth().is_none(),
            "cancelled depth job must not surface stale DepthOutcome"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v23_extra_sources_startup_hydration_and_1_to_1_item_source_mapping() {
        use bp_catalog::connectors::byok::ByokItem;
        use bp_catalog::license::Origin;

        let dir = std::env::temp_dir().join(format!(
            "rastra_v23_extra_sources_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let mut cfg = WallpaperConfig {
            konachan_enabled: true,
            ..WallpaperConfig::default()
        };
        cfg.alphacoders_api_key =
            bp_core::config::RedactedSecret("ac_cfg_secret_123".to_string());
        save_config_checked(&env.config_path(), &cfg, None).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(env.config_path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "config.json with API key must enforce 0600 permissions");
        }

        let host = bp_host::MockHost::default();
        let ga = GuiArgs::default();
        let (mut s, mut sources, _, _, _) =
            build_gui_state_and_sources(&ga, &cfg, &host, &env);
        assert!(s.konachan_enabled, "startup must hydrate konachan_enabled from config");
        // Only check config key if env var is unset in test process.
        if std::env::var("RASTRA_ALPHACODERS_API_KEY").is_err() {
            let (resolved_key, origin) = resolve_alphacoders_api_key_with_origin(&cfg, &env);
            assert_eq!(resolved_key.as_deref(), Some("ac_cfg_secret_123"));
            assert_eq!(origin, WallhavenKeyOrigin::Config);
            assert_eq!(s.ac_api_key_input, "ac_cfg_secret_123");
        }

        // Verify all 4 ExtraSourceKind variants map 1-to-1 to distinct ItemSource variants.
        let mut idx_map = rebuild_item_index_map(&s.items);
        let pairs = [
            (ExtraSourceKind::PolyHaven, ItemSource::PolyHaven, "ph:1", "Poly Haven"),
            (ExtraSourceKind::SpaceFeeds, ItemSource::Space, "sp:1", "ESA / ESO"),
            (ExtraSourceKind::Konachan, ItemSource::Konachan, "kn:1", "Konachan"),
            (ExtraSourceKind::AlphaCoders, ItemSource::AlphaCoders, "ac:1", "Alpha Coders"),
        ];
        for (kind, expected_src, id, label) in pairs {
            let upd = ExtraSourceUpdate {
                generation: 1,
                source: kind,
                query_text: String::new(),
                items: vec![ByokItem {
                    rating: bp_catalog::ContentRating::Sfw,
                    id: id.into(),
                    title: format!("Item {id}"),
                    width: 3840,
                    height: 2160,
                    master_url: format!("https://example.org/{id}.jpg"),
                    thumb_url: format!("https://example.org/{id}_t.jpg"),
                    page_url: format!("https://example.org/{id}"),
                    source: label.into(),
                    license: "CC0-1.0".into(),
                    attribution: label.into(),
                    origin: Origin::Builtin,
                }],
                attribution: kind.required_attribution_banner(),
                page: 1,
                has_more: true,
                error: None,
            };
            assert_eq!(merge_extra_source_items(&mut s, &mut sources, &mut idx_map, upd), 1);
            let last = s.items.last().expect("merged item");
            assert_eq!(last.source, expected_src, "wrong ItemSource for {kind:?}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn o21_two_stage_hydration_generation_guard_preserves_user_interactions() {
        let ga = GuiArgs::default();
        let mut cfg = WallpaperConfig {
            theme_id: "twilight_slate".to_string(),
            display_id: "mon-2".to_string(),
            ..WallpaperConfig::default()
        };
        let (mut state, mut sources) = build_minimal_startup_state(&ga, &cfg, true);
        assert!(
            !state.items.is_empty(),
            "Stage-1 startup must seed in-memory built-in shaders for immediate interaction"
        );
        let mut v2_ctx = None;
        let mut has_real_monitors = false;
        let mut secret_origins = GuiSecretOrigins {
            wallhaven: WallhavenKeyOrigin::None,
            alphacoders: WallhavenKeyOrigin::None,
            konachan_persist: false,
        };
        let mut applied_gen = 0u64;

        // Simulate user interacting BEFORE Stage-2 hydration arrives:
        // select item 2, upload a resident thumb on item 0, open Filters, type query,
        // edit WH API key, pick a display, and import a local item.
        let user_sel_id = state.items[2].id;
        state.select_asset(user_sel_id);
        state.items[0].thumb_image_id = 7;
        state.items[0].sharp_alpha = 0.85;
        let thumb_preserved_id = state.items[0].id;
        state.filters_open = true;
        state.set_query("nebula".to_string());
        state.wh_api_key_input = "user-edited-key".to_string();
        state.target_display = "mon-1".to_string();

        let imported_id: AssetId = 0xfeed_beef;
        state.items.push(LibraryItem {
            id: imported_id,
            title: "USER IMPORT".into(),
            kind: ItemKind::Image,
            source: ItemSource::Local,
            rating: ContentRating::Sfw,
            width: 1920,
            height: 1080,
            tags: Vec::new(),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        });
        sources.insert(
            imported_id,
            LibrarySource {
                target: "/tmp/user_import.png".into(),
                local_image: Some("/tmp/user_import.png".into()),
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 99,
            },
        );
        let mut item_idx = rebuild_item_index_map(&state.items);

        let edits = StartupUserEdits {
            touched_selection: true,
            touched_display: true,
            touched_theme: false,
            touched_autostart: false,
            touched_wh_key: true,
            touched_ac_key: false,
            touched_konachan: false,
            touched_depth: false,
        };

        let base_three = state.items[..3].to_vec();
        let make_snapshot = |gen_id: u64, extra_curated_id: AssetId| {
            let mut snap_items = base_three.clone();
            for it in &mut snap_items {
                it.thumb_image_id = 0;
                it.sharp_alpha = 1.0;
            }
            snap_items.push(LibraryItem {
                id: extra_curated_id,
                title: "CURATED V2".into(),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 3840,
                height: 2160,
                tags: vec!["nebula".into()],
                category: None,
                luma: Some(0.3),
                colors: vec![0x112233],
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            });
            let mut snap_sources = HashMap::new();
            for it in &snap_items {
                snap_sources.insert(
                    it.id,
                    LibrarySource {
                        target: format!("target:{}", it.id),
                        local_image: None,
                        cached_object_path: None,
                        thumb_url: None,
                        catalog_v1: None,
                        catalog_v2: None,
                        wallhaven_item: None,
                        extra_source_item: None,
                        fallback_variant: 0,
                    },
                );
            }
            HydrationSnapshot {
                generation: gen_id,
                pruned_cfg: WallpaperConfig {
                    display_id: "mon-2".to_string(),
                    ..WallpaperConfig::default()
                },
                items: snap_items,
                sources: snap_sources,
                v2_ctx: None,
                catalog_tier: "v2",
                preferred_active_asset_id: Some(extra_curated_id),
                autostart_supported: true,
                autostart_enabled: false,
                monitors: vec![
                    MonitorInfo {
                        index: 0,
                        x: 0,
                        y: 0,
                        width: 2560,
                        height: 1440,
                        scale_factor: 2.0,
                        is_primary: true,
                        name: "Main".into(),
                        display_id: "mon-1".into(),
                    },
                    MonitorInfo {
                        index: 1,
                        x: 2560,
                        y: 0,
                        width: 1920,
                        height: 1080,
                        scale_factor: 1.0,
                        is_primary: false,
                        name: "Ext".into(),
                        display_id: "mon-2".into(),
                    },
                ],
                depth_model_state: bp_ui::state::DepthModelUiState::Ready,
                wh_key: Some("hydrated-old-key".to_string()),
                wh_key_origin: WallhavenKeyOrigin::Config,
                ac_key: Some("hydrated-ac-key".to_string()),
                ac_key_origin: WallhavenKeyOrigin::Config,
            }
        };

        let test_dir = std::env::temp_dir().join(format!(
            "rastra_o21_hydrate_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();
        let test_env = AppEnv {
            os_tag: 1,
            home: test_dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };

        // Generation 2 applies cleanly and preserves all user interactions.
        assert!(apply_hydration_snapshot(
            make_snapshot(2, 0xaaaa),
            &mut applied_gen,
            &mut state,
            &mut sources,
            &mut v2_ctx,
            &mut item_idx,
            &mut cfg,
            &mut secret_origins,
            &mut has_real_monitors,
            &edits,
            &test_env,
        ));
        assert_eq!(applied_gen, 2);
        assert!(has_real_monitors);
        assert_eq!(state.selected_asset_id, Some(user_sel_id), "hydration must not overwrite user selection");
        assert!(state.filters_open, "hydration must preserve open popovers");
        assert_eq!(state.query, "nebula", "hydration must preserve user search query");
        assert_eq!(state.wh_api_key_input, "user-edited-key", "hydration must not overwrite user WH key");
        assert_eq!(state.ac_api_key_input, "hydrated-ac-key", "untouched AC key should hydrate");
        assert_eq!(state.target_display, "mon-1", "hydration must preserve user display choice");
        assert!(item_idx.contains_key(&imported_id), "hydration must preserve user-imported items");
        assert!(item_idx.contains_key(&0xaaaa), "hydration must merge curated catalog items");
        let preserved = state.items.iter().find(|it| it.id == thumb_preserved_id).unwrap();
        assert_eq!(preserved.thumb_image_id, 7, "hydration must preserve resident GPU thumb slots");

        // Stale generation 1 and duplicate generation 2 MUST be rejected.
        assert!(!apply_hydration_snapshot(
            make_snapshot(1, 0xbbbb),
            &mut applied_gen,
            &mut state,
            &mut sources,
            &mut v2_ctx,
            &mut item_idx,
            &mut cfg,
            &mut secret_origins,
            &mut has_real_monitors,
            &edits,
            &test_env,
        ));
        assert!(!apply_hydration_snapshot(
            make_snapshot(2, 0xcccc),
            &mut applied_gen,
            &mut state,
            &mut sources,
            &mut v2_ctx,
            &mut item_idx,
            &mut cfg,
            &mut secret_origins,
            &mut has_real_monitors,
            &edits,
            &test_env,
        ));
        assert!(!item_idx.contains_key(&0xbbbb));
        assert!(!item_idx.contains_key(&0xcccc));
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn o22_frame_pacer_has_zero_fixed_post_present_sleeps_and_stays_under_8ms() {
        // Dirty frame or pending bounded thumb uploads -> 0 ms wait (None).
        assert_eq!(
            compute_loop_wait(FramePacerInput {
                frame_dirty: true,
                has_pending_thumb_uploads: false,
                motion_active: false,
                fade_active: false,
                dragging: false,
                studio_preview_animated: false,
                daemon_paused: false,
                studio_next_tick_in: None,
                recent_input: false,
                workers_active: false,
                frame_elapsed: Duration::ZERO,
            }),
            None
        );
        assert_eq!(
            compute_loop_wait(FramePacerInput {
                frame_dirty: false,
                has_pending_thumb_uploads: true,
                motion_active: false,
                fade_active: false,
                dragging: false,
                studio_preview_animated: false,
                daemon_paused: false,
                studio_next_tick_in: None,
                recent_input: false,
                workers_active: false,
                frame_elapsed: Duration::ZERO,
            }),
            None
        );
        // Active animation / drag -> <= 2 ms cap.
        let anim_wait = compute_loop_wait(FramePacerInput {
            frame_dirty: false,
            has_pending_thumb_uploads: false,
            motion_active: true,
            fade_active: false,
            dragging: false,
            studio_preview_animated: false,
            daemon_paused: false,
            studio_next_tick_in: None,
            recent_input: false,
            workers_active: false,
            frame_elapsed: Duration::from_micros(500),
        })
        .expect("short pacing wait");
        assert!(anim_wait <= Duration::from_millis(2));

        // Animated Studio preview -> <= 4 ms wait (< 8 ms input-to-frame budget).
        let studio_wait = compute_loop_wait(FramePacerInput {
            frame_dirty: false,
            has_pending_thumb_uploads: false,
            motion_active: false,
            fade_active: false,
            dragging: false,
            studio_preview_animated: true,
            daemon_paused: false,
            studio_next_tick_in: Some(Duration::from_millis(30)),
            recent_input: false,
            workers_active: false,
            frame_elapsed: Duration::ZERO,
        })
        .expect("studio wait");
        assert!(studio_wait <= Duration::from_millis(4));

        // Static idle -> <= 6 ms condvar wait (no 33 ms artificial sleep, < 8 ms wake budget).
        let idle_wait = compute_loop_wait(FramePacerInput {
            frame_dirty: false,
            has_pending_thumb_uploads: false,
            motion_active: false,
            fade_active: false,
            dragging: false,
            studio_preview_animated: false,
            daemon_paused: false,
            studio_next_tick_in: None,
            recent_input: false,
            workers_active: false,
            frame_elapsed: Duration::ZERO,
        })
        .expect("idle wait");
        assert!(idle_wait <= Duration::from_millis(6));
    }

    #[test]
    fn o24_sync_visible_budgeted_caps_uploads_per_frame_and_preserves_queue() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let Ok(mut pres) = Presenter::new_headless(256, 256, 1.0) else {
            return;
        };
        let root = std::env::temp_dir().join(format!(
            "rastra_o24_budgeted_pipe_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let mut pipe = ThumbPipeline::new(root.join("cache"));
        let mut state = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        let mut sources = HashMap::new();
        state.items = (1u64..=8)
            .map(|id| {
                sources.insert(
                    id,
                    LibrarySource {
                        target: format!("shader:s{id}"),
                        local_image: None,
                        cached_object_path: None,
                        thumb_url: None,
                        catalog_v1: None,
                        catalog_v2: None,
                        wallhaven_item: None,
                        extra_source_item: None,
                        fallback_variant: id as usize,
                    },
                );
                LibraryItem {
                    id,
                    title: format!("TILE {id}"),
                    kind: ItemKind::Shader,
                    source: ItemSource::BuiltinShader,
                    rating: ContentRating::Sfw,
                    width: 0,
                    height: 0,
                    tags: Vec::new(),
                    category: None,
                    luma: None,
                    colors: Vec::new(),
                    thumb_image_id: 0,
                    lqip_image_id: 0,
                    sharp_alpha: 0.0,
                    height_ratio: 0.75,
                }
            })
            .collect();
        state.mark_library_dirty();
        state.sync_layout();
        let win = state.masonry.visible_window(0.0, 760.0, 0.0);
        let idx_map = rebuild_item_index_map(&state.items);
        let mut v2_ctx = None;

        // Kick off worker scheduling with budget of 0 uploads first so all 8 decode into queue.
        let _ = pipe.sync_visible_budgeted(
            &mut pres,
            &mut state,
            &win,
            &mut sources,
            &mut v2_ctx,
            &idx_map,
            false,
            true,
            Some((0, Duration::from_secs(1))),
        );
        let wait_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < wait_deadline {
            if pipe.worker.has_pending_ready(win.generation) {
                thread::sleep(Duration::from_millis(60));
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        // Now enforce per-frame budget of <= MAX_THUMB_UPLOADS_PER_FRAME (2):
        // every single call MUST upload <= 2 thumbnails until all 8 become resident.
        let mut total_uploaded = 0usize;
        let mut steps = 0usize;
        let pump_deadline = Instant::now() + Duration::from_secs(3);
        while total_uploaded < 8 && Instant::now() < pump_deadline {
            let out = pipe.sync_visible_budgeted(
                &mut pres,
                &mut state,
                &win,
                &mut sources,
                &mut v2_ctx,
                &idx_map,
                false,
                true,
                Some((MAX_THUMB_UPLOADS_PER_FRAME, Duration::from_secs(1))),
            );
            assert!(
                out.uploaded <= MAX_THUMB_UPLOADS_PER_FRAME,
                "single frame uploaded {} > cap {}",
                out.uploaded,
                MAX_THUMB_UPLOADS_PER_FRAME
            );
            total_uploaded += out.uploaded;
            steps += 1;
            if out.resident >= 8 {
                break;
            }
            if !out.has_pending {
                thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(total_uploaded, 8, "all 8 thumbnails must eventually upload across frames");
        assert!(steps >= 4, "8 thumbnails with cap=2 must span at least 4 frames (got {steps})");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn o24_interactive_upload_initial_hero_skips_sync_synth_and_reuses_thumb() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let Ok(mut pres) = Presenter::new_headless(256, 256, 1.0) else {
            return;
        };
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let aid = state.items[0].id;
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);
        state.items[0].thumb_image_id = 5;
        let sources = HashMap::new();
        let host = bp_host::MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: std::env::temp_dir().to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };

        // Interactive mode (`sync_local_decode == false`) reuses resident thumb immediately without CPU synth.
        engine.upload_initial_hero(
            &mut pres,
            &mut state,
            &sources,
            &PersistedFxConfig::default(),
            false,
            &host,
            &env,
        );
        assert_eq!(state.hero_image_id, 5, "must immediately bind resident thumb placeholder");
    }

    #[test]
    fn v231_auto_pause_decouples_desktop_battery_fullscreen_from_studio_preview() {
        // Desktop auto-paused (battery / F11 fullscreen): `paused: true, manual_paused: false`.
        let auto_json: serde_json::Value =
            serde_json::from_str(r#"{"paused":true,"manual_paused":false,"fps":60}"#).unwrap();
        let (manual_p, auto_p) = parse_daemon_pause_flags(&auto_json);
        assert_eq!(manual_p, Some(false), "Studio Preview must NOT freeze on desktop auto-pause");
        assert_eq!(auto_p, Some(true), "DISPLAYS telemetry must surface AUTO-PAUSED");

        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        apply_daemon_telemetry(
            &mut state,
            DaemonTelemetry {
                daemon_running: true,
                daemon_paused: manual_p,
                daemon_auto_paused: auto_p,
                daemon_fps: Some(60),
                daemon_rss_mb: Some(22.0),
                daemon_gpu_ms: Some(0.9),
            },
        );
        assert!(!state.daemon_paused, "state.daemon_paused must stay false on auto-pause");
        assert!(state.daemon_auto_paused, "state.daemon_auto_paused must be true");

        // User manual pause: `paused: true, manual_paused: true`.
        let manual_json: serde_json::Value =
            serde_json::from_str(r#"{"paused":true,"manual_paused":true,"fps":60}"#).unwrap();
        let (mp2, ap2) = parse_daemon_pause_flags(&manual_json);
        assert_eq!(mp2, Some(true));
        assert_eq!(ap2, Some(false));
    }

    #[test]
    fn v231_wallhaven_nsfw_without_api_key_caps_to_sketchy_110_not_sfw() {
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        state.wh_api_key_input.clear();
        state.set_content_purity(ContentPurity::Nsfw);
        assert_eq!(
            state.content_purity,
            ContentPurity::Nsfw,
            "missing Wallhaven API key must never block global NSFW selection"
        );
        let keyless_spec = build_wallhaven_search_spec(&state);
        assert_eq!(
            keyless_spec.purity,
            WhPurity::IncludeSketchy,
            "keyless Wallhaven must cap gracefully to Sketchy (110)"
        );

        state.wh_api_key_input = "wh_test_key_123".to_string();
        let keyed_spec = build_wallhaven_search_spec(&state);
        assert_eq!(keyed_spec.purity, WhPurity::IncludeNsfw);
        let sig_all = wallhaven_query_signature(&state);
        state.set_nsfw_only(true);
        let only_spec = build_wallhaven_search_spec(&state);
        assert_eq!(only_spec.purity, WhPurity::OnlyNsfw);
        assert_ne!(
            wallhaven_query_signature(&state),
            sig_all,
            "toggling ONLY NSFW must change Wallhaven query signature"
        );
        state.set_content_purity(ContentPurity::Sfw);
        assert!(!state.nsfw_only);
        assert_eq!(build_wallhaven_search_spec(&state).purity, WhPurity::Safe);
    }

    #[test]
    fn v241_nsfw_only_blocks_keyless_wh_and_space_infinite_scroll_and_filters_saved_drawer_thumbs() {
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        state.viewport_w = 1280.0;
        state.viewport_h = 800.0;
        state.wallhaven_enabled = true;
        state.wh_api_key_input.clear();
        state.wallhaven_page = 1;
        state.wallhaven_last_page = 10;
        state.space_page = 1;
        state.space_has_more = true;
        state.set_content_purity(ContentPurity::Nsfw);
        state.set_nsfw_only(true);
        assert!(wallhaven_blocked_by_nsfw_only(&state));

        // 1. Keyless Wallhaven infinite-scroll must NOT schedule page 2 under ONLY NSFW.
        let mut wh_worker = WallhavenWorker::spawn_with_wake(None, None);
        let now = Instant::now();
        maybe_trigger_wallhaven_infinite_scroll(&mut state, &mut wh_worker, &None, now, now);
        assert!(!state.wallhaven_loading_more);
        assert!(!wh_worker.is_busy());

        // 2. Space infinite-scroll must NOT schedule page 2 under ONLY NSFW (Space is SFW-only).
        state.set_filter(FilterTab::Space);
        let mut extra_worker = ExtraSourcesWorker::spawn_with_wake(ExtraSourceConfig::default(), None);
        let backoff = [now; 4];
        maybe_trigger_extra_infinite_scroll(&mut state, &mut extra_worker, now, &backoff);
        assert!(!state.extra_loading_space);

        // 3. Defense-in-depth admission gates reject non-NSFW cards under ONLY NSFW.
        let mut sources: HashMap<AssetId, LibrarySource> = HashMap::new();
        let mut idx_map: HashMap<AssetId, usize> = HashMap::new();
        state.wh_api_key_input = "valid_personal_key_12345".into();
        assert!(!wallhaven_blocked_by_nsfw_only(&state));
        let sfw_card = VerifiedWallhavenCard {
            item: bp_catalog::connectors::byok::ByokItem {
                rating: bp_catalog::ContentRating::Sfw,
                id: "wallhaven-sfw1".into(),
                title: "SFW".into(),
                master_url: "https://w.wallhaven.cc/full/sf/wallhaven-sfw1.jpg".into(),
                thumb_url: "https://th.wallhaven.cc/lg/sf/sfw1.jpg".into(),
                width: 1920,
                height: 1080,
                source: "Wallhaven".into(),
                page_url: "https://wallhaven.cc/w/sfw1".into(),
                license: "Wallhaven".into(),
                attribution: String::new(),
                origin: bp_catalog::Origin::OptInWallhaven,
            },
            category: "general".into(),
            tags: Vec::new(),
            colors: Vec::new(),
        };
        let added_wh = append_wallhaven_items(&mut state, &mut sources, &mut idx_map, vec![sfw_card], None);
        assert_eq!(added_wh, 0, "append_wallhaven_items must reject SFW card under ONLY NSFW");

        let sfw_extra = crate::gui::extra_sources_worker::ExtraSourceUpdate {
            generation: 1,
            source: ExtraSourceKind::Konachan,
            query_text: String::new(),
            items: vec![bp_catalog::connectors::byok::ByokItem {
                rating: bp_catalog::ContentRating::Sketchy,
                id: "konachan-101".into(),
                title: "SKETCHY".into(),
                master_url: "https://konachan.com/image/101.jpg".into(),
                thumb_url: "https://konachan.com/sample/101.jpg".into(),
                width: 1920,
                height: 1080,
                source: "Konachan".into(),
                page_url: "https://konachan.com/post/show/101".into(),
                license: "Konachan".into(),
                attribution: String::new(),
                origin: bp_catalog::Origin::OptInKonachan,
            }],
            attribution: None,
            page: 1,
            has_more: false,
            error: None,
        };
        let added_ex = merge_extra_source_items(&mut state, &mut sources, &mut idx_map, sfw_extra);
        assert_eq!(added_ex, 0, "merge_extra_source_items must reject Sketchy item under ONLY NSFW");

        // 4. Studio SAVED drawer thumbnail pipeline indexes visible_saved_items() under ONLY NSFW.
        if bp_ui::has_native_presenter() {
            let dir = std::env::temp_dir().join(format!("rastra_v241_saved_nsfw_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let nsfw_png = dir.join("nsfw_visible.png");
            image::RgbaImage::from_pixel(32, 20, image::Rgba([220, 40, 80, 255]))
                .save(&nsfw_png)
                .unwrap();

            state.view = GuiView::Studio;
            state.studio_drawer_open = true;
            state.saved_items.clear();
            // Prepend 25 SFW items (> vis_rows + 2) before the single visible NSFW item!
            for i in 0..25u64 {
                state.saved_items.push(bp_ui::state::SavedWallpaperItem {
                    id: 10_000 + i,
                    title: format!("SFW {i}"),
                    source_label: "LOCAL".into(),
                    source: ItemSource::Local,
                    rating: ContentRating::Sfw,
                    kind: ItemKind::Image,
                    path: dir.join("missing.png").to_string_lossy().into_owned(),
                    thumb_image_id: 0,
                    mtime_sec: 100 + i,
                });
            }
            let nsfw_sv_id: AssetId = 99_999;
            state.saved_items.push(bp_ui::state::SavedWallpaperItem {
                id: nsfw_sv_id,
                title: "NSFW VISIBLE".into(),
                source_label: "WALLHAVEN".into(),
                source: ItemSource::Wallhaven,
                rating: ContentRating::Nsfw,
                kind: ItemKind::Image,
                path: nsfw_png.to_string_lossy().into_owned(),
                thumb_image_id: 0,
                mtime_sec: 999,
            });
            sources.insert(
                nsfw_sv_id,
                LibrarySource {
                    target: nsfw_png.to_string_lossy().into_owned(),
                    local_image: Some(nsfw_png.to_string_lossy().into_owned()),
                    cached_object_path: None,
                    thumb_url: None,
                    catalog_v1: None,
                    catalog_v2: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    fallback_variant: 0,
                },
            );

            let mut pres = Presenter::new_headless(640, 360, 1.0).expect("headless presenter");
            let mut pipe = ThumbPipeline::new(dir.clone());
            let mut v2_ctx = None;
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut loaded = false;
            while Instant::now() < deadline {
                let _ = pipe.sync_saved_drawer_budgeted(
                    &mut pres,
                    &mut state,
                    &mut sources,
                    &mut v2_ctx,
                    &idx_map,
                    1,
                    None,
                );
                if state
                    .saved_items
                    .iter()
                    .find(|sv| sv.id == nsfw_sv_id)
                    .is_some_and(|sv| sv.thumb_image_id >= 2)
                {
                    loaded = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                loaded,
                "sync_saved_drawer_budgeted must load visible NSFW saved thumbnail even after 25 hidden SFW items"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn v231_shard_cache_lru_caps_strictly_at_4_entries() {
        let mut cache: HashMap<String, Arc<V2Details>> = HashMap::new();
        let mut order: VecDeque<String> = VecDeque::new();
        for sid in 0u16..7 {
            let key = format!("details-{sid:02}.lz4");
            cache.insert(
                key,
                Arc::new(V2Details {
                    shard_id: sid,
                    entries: Vec::new(),
                }),
            );
            cap_shard_cache_lru(&mut cache, &mut order, sid);
            assert!(
                cache.len() <= SHARD_CACHE_CAP,
                "shard_cache exceeded LRU cap {}: {}",
                SHARD_CACHE_CAP,
                cache.len()
            );
        }
        assert_eq!(cache.len(), 4);
        assert!(!cache.contains_key("details-00.lz4"));
        assert!(!cache.contains_key("details-01.lz4"));
        assert!(!cache.contains_key("details-02.lz4"));
        assert!(cache.contains_key("details-03.lz4"));
        assert!(cache.contains_key("details-06.lz4"));

        // Touching shard 3 promotes it ahead of shard 4, so inserting shard 7 evicts shard 4.
        cap_shard_cache_lru(&mut cache, &mut order, 3);
        cache.insert(
            "details-07.lz4".to_string(),
            Arc::new(V2Details {
                shard_id: 7,
                entries: Vec::new(),
            }),
        );
        cap_shard_cache_lru(&mut cache, &mut order, 7);
        assert_eq!(cache.len(), 4);
        assert!(cache.contains_key("details-03.lz4"), "touched shard 3 must survive");
        assert!(!cache.contains_key("details-04.lz4"), "LRU shard 4 must be evicted");

        // Also verify real `{shard_id}:{sha256}` keys used by `catalog_runtime::resolve_v2_detail`.
        let mut real_cache: HashMap<String, Arc<V2Details>> = HashMap::new();
        let mut real_order: VecDeque<String> = VecDeque::new();
        for sid in 0u16..7 {
            let key = format!("{sid}:sha{sid:061x}");
            real_cache.insert(
                key,
                Arc::new(V2Details {
                    shard_id: sid,
                    entries: Vec::new(),
                }),
            );
            cap_shard_cache_lru(&mut real_cache, &mut real_order, sid);
            assert!(real_cache.len() <= SHARD_CACHE_CAP);
        }
        assert_eq!(real_cache.len(), 4);
        cap_shard_cache_lru(&mut real_cache, &mut real_order, 3);
        let key7 = format!("7:sha{:061x}", 7);
        real_cache.insert(
            key7,
            Arc::new(V2Details {
                shard_id: 7,
                entries: Vec::new(),
            }),
        );
        cap_shard_cache_lru(&mut real_cache, &mut real_order, 7);
        assert_eq!(real_cache.len(), 4);
        assert!(
            real_cache.contains_key(&format!("3:sha{:061x}", 3)),
            "touched real shard 3 key must survive LRU eviction"
        );
        assert!(
            !real_cache.contains_key(&format!("4:sha{:061x}", 4)),
            "untouched real shard 4 key must be evicted"
        );
    }

    #[test]
    fn v231_purity_step_down_purges_items_disk_files_gpu_slots_and_resets_studio_hero() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let Ok(mut pres) = Presenter::new_headless(256, 256, 1.0) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("rastra_v231_purge_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache_root = dir.join("cache");
        fs::create_dir_all(cache_root.join("thumbs")).unwrap();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };

        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.set_content_purity(ContentPurity::Nsfw);
        state.items.clear();
        let mut sources = HashMap::new();

        // Built-in theme default shader ("shader:monolith_light_shaft").
        let shader_id: AssetId = 101;
        state.items.push(LibraryItem {
            id: shader_id,
            title: "MONOLITH SHAFT".into(),
            kind: ItemKind::Shader,
            source: ItemSource::BuiltinShader,
            rating: ContentRating::Sfw,
            width: 0,
            height: 0,
            tags: Vec::new(),
            category: None,
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.75,
        });
        sources.insert(
            shader_id,
            LibrarySource {
                target: "shader:monolith_light_shaft".into(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 0,
            },
        );

        // NSFW Konachan item currently open in Studio with cached thumb & master files on disk.
        let nsfw_id: AssetId = 202;
        let thumb_url = "https://konachan.com/data/preview/aa/bb/nsfw_test.jpg";
        let master_url = "https://konachan.com/image/aabbcc/Konachan.com_nsfw_test.jpg";
        let thumb_disk = PathBuf::from(env.catalog_cache_dir())
            .join("thumbs")
            .join(format!("{:016x}.bin", asset_id_from_key(thumb_url)));
        fs::create_dir_all(thumb_disk.parent().unwrap()).unwrap();
        fs::write(&thumb_disk, b"fake-nsfw-thumb").unwrap();
        let master_disk = extra_source_master_cache_path("konachan:999", master_url, &env);
        fs::create_dir_all(master_disk.parent().unwrap()).unwrap();
        fs::write(&master_disk, b"fake-nsfw-master").unwrap();

        state.items.push(LibraryItem {
            id: nsfw_id,
            title: "KONACHAN NSFW".into(),
            kind: ItemKind::Image,
            source: ItemSource::Konachan,
            rating: ContentRating::Nsfw,
            width: 3840,
            height: 2160,
            tags: Vec::new(),
            category: Some("anime".into()),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 2,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        });
        sources.insert(
            nsfw_id,
            LibrarySource {
                target: master_url.into(),
                local_image: None,
                cached_object_path: Some(master_disk.clone()),
                thumb_url: Some(thumb_url.into()),
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: Some(("konachan:999".into(), master_url.into())),
                fallback_variant: 1,
            },
        );

        let mut item_idx = rebuild_item_index_map(&state.items);
        state.select_asset(nsfw_id);
        let mut thumb_pipe = ThumbPipeline::new(PathBuf::from(env.catalog_cache_dir()));
        let plan = thumb_pipe
            .lru
            .prepare_insert(nsfw_id, 64 * 64 * 4, &HashSet::new())
            .unwrap();
        let rgba_thumb = vec![180u8; 64 * 64 * 4];
        pres.upload_image(plan.slot, &rgba_thumb, 64, 64).unwrap();
        thumb_pipe.lru.commit_insert(nsfw_id, plan.slot, 64, 64, 1);

        let mut preview_engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        assert!(preview_engine.install_resolved_master(&mut pres, nsfw_id, &rgba_thumb, 64, 64));
        state.hero_image_id = thumb_cache::HERO_IMAGE_SLOT;
        assert_eq!(preview_engine.uploaded_hero_id(), Some(nsfw_id));

        let mut wh_worker = WallhavenWorker::spawn_with_wake(None, None);
        let mut wh_loaded_sig = Some(wallhaven_query_signature(&state));
        let mut extra_worker = ExtraSourcesWorker::spawn_with_wake(ExtraSourceConfig::default(), None);
        let apply_worker = ApplyWorker::spawn_with_wake(None);
        let mut ipc_busy_since = Some(Instant::now());
        let mut in_flight_apply_asset = Some(nsfw_id);
        let mut in_flight_apply_sig = Some(current_in_flight_apply(
            &state,
            nsfw_id,
            &PersistedFxConfig::default(),
            false,
        ));
        state.ipc_busy = true;
        state.applied_asset_id = Some(nsfw_id);
        let mut master_resolver = MasterResolver::spawn();
        let mut non_sfw_ledger = NonSfwLedger::default();
        non_sfw_ledger.record_items(&state.items, &sources, &env);
        let mut preview_dirty = false;

        // Step down NSFW -> SFW: must purge item, source, GPU LRU slot, disk files, cancel in-flight apply, and reset Studio hero!
        let purged = state.set_content_purity(ContentPurity::Sfw);
        assert_eq!(purged, vec![nsfw_id]);
        let total_purged = apply_purity_step_down_purge(
            &purged,
            true,
            ContentPurity::Sfw,
            &mut state,
            &mut sources,
            &mut item_idx,
            &mut pres,
            &mut thumb_pipe,
            &mut wh_worker,
            &mut wh_loaded_sig,
            &mut extra_worker,
            &apply_worker,
            &mut ipc_busy_since,
            &mut in_flight_apply_asset,
            &mut in_flight_apply_sig,
            &mut master_resolver,
            &mut preview_engine,
            &mut non_sfw_ledger,
            Path::new(&env.catalog_cache_dir()),
            &env,
            &mut preview_dirty,
        );
        assert!(total_purged >= 1);
        assert!(in_flight_apply_sig.is_none());

        assert!(!state.items.iter().any(|it| it.id == nsfw_id));
        assert!(!sources.contains_key(&nsfw_id));
        assert!(!thumb_pipe.lru.contains(nsfw_id), "GPU thumb LRU slot must be freed");
        assert!(!thumb_disk.exists(), "cached NSFW thumb file on disk must be deleted");
        assert!(!master_disk.exists(), "cached NSFW master file on disk must be deleted");
        assert!(!state.ipc_busy, "in-flight apply for purged asset must be cancelled");
        assert_eq!(in_flight_apply_asset, None);
        assert_eq!(ipc_busy_since, None);
        assert_eq!(state.applied_asset_id, None, "purged applied_asset_id must be cleared");
        assert_eq!(
            state.effective_selected_id(),
            Some(shader_id),
            "Studio hero must reset to theme default shader"
        );
        assert_eq!(preview_engine.uploaded_hero_id(), None, "HERO_IMAGE_SLOT must be released");
        assert!(preview_dirty);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v231_mt13_import_canonicalize_64mib_limit_and_fetch_status_classification() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_mt13_import_limits_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 0,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let mut idx_map = rebuild_item_index_map(&state.items);

        // 1. Folder path rejected cleanly.
        assert!(!import_dropped_or_picked_path(
            dir.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert!(state.status_is_error() && state.status.contains("FOLDER"));

        // 2. Empty file rejected cleanly.
        let empty_png = dir.join("empty.png");
        fs::write(&empty_png, b"").unwrap();
        assert!(!import_dropped_or_picked_path(
            empty_png.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert!(state.status_is_error() && state.status.contains("EMPTY"));

        // 3. Unsupported extension rejected cleanly.
        let notes_txt = dir.join("notes.txt");
        fs::write(&notes_txt, b"hello").unwrap();
        assert!(!import_dropped_or_picked_path(
            notes_txt.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert!(state.status_is_error() && state.status.contains("UNSUPPORTED"));

        // 4. Image exceeding 64 MiB limit rejected cleanly.
        let huge_png = dir.join("huge.png");
        let f = fs::File::create(&huge_png).unwrap();
        f.set_len(IMAGE_MAX_BYTES + 1).unwrap();
        drop(f);
        assert!(!import_dropped_or_picked_path(
            huge_png.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert!(state.status_is_error() && state.status.contains("64 MB"));

        // 5. Quoted & tilde-prefixed valid PNG canonicalizes and deduplicates cleanly.
        let valid_png = dir.join("alpine.png");
        fs::write(&valid_png, b"\x89PNG\r\n\x1a\nfake").unwrap();
        let before_len = state.items.len();
        assert!(import_dropped_or_picked_path(
            "  \"~/alpine.png\"  ",
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert!(!state.status_is_error());
        assert_eq!(state.items.len(), before_len + 1);
        let canon = fs::canonicalize(&valid_png).unwrap();
        let expected_target = strip_windows_verbatim_prefix(&canon.to_string_lossy());
        let added_id = state.selected_asset_id.unwrap();
        assert_eq!(sources.get(&added_id).unwrap().target, expected_target);
        assert!(!sources.get(&added_id).unwrap().target.starts_with(r"\\?\"));
        // Re-importing the exact same file via raw path deduplicates instead of duplicating.
        assert!(import_dropped_or_picked_path(
            valid_png.to_str().unwrap(),
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        ));
        assert_eq!(state.items.len(), before_len + 1);

        // 6. Structured fetch status classification covers 429, 401/403, offline, and generic errors.
        assert_eq!(
            classify_fetch_status("WALLHAVEN: HTTP 429 cooldown", true),
            SourceFetchStatus::RateLimited
        );
        assert_eq!(
            classify_fetch_status("HTTP 401 Unauthorized", false),
            SourceFetchStatus::AuthError
        );
        assert_eq!(
            classify_fetch_status("transport timeout DNS failure", false),
            SourceFetchStatus::Offline
        );
        assert!(matches!(
            classify_fetch_status("HTTP 502 bad gateway", false),
            SourceFetchStatus::Error(_)
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v231_view_switch_releases_studio_hero_and_trims_library_lru_to_4mib() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let Ok(mut pres) = Presenter::new_headless(256, 256, 1.0) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("rastra_v231_ram_trim_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut state = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        state.items = (1u64..=10)
            .map(|id| LibraryItem {
                id,
                title: format!("CARD {id}"),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 1920,
                height: 1080,
                tags: Vec::new(),
                category: None,
                luma: None,
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            })
            .collect();
        let item_idx = rebuild_item_index_map(&state.items);
        let mut thumb_pipe = ThumbPipeline::new(dir.join("cache"));
        let mut preview_engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut master_resolver = MasterResolver::spawn();

        // Upload 10 x 640x360 RGBA8 thumbs (~8.79 MiB > 4 MiB).
        let frame_bytes = (thumb_cache::THUMB_DECODE_W as usize)
            * (thumb_cache::THUMB_DECODE_H as usize)
            * 4;
        let rgba = vec![96u8; frame_bytes];
        for id in 1u64..=10 {
            let plan = thumb_pipe
                .lru
                .prepare_insert(id, frame_bytes as u64, &HashSet::new())
                .unwrap();
            pres.upload_image(
                plan.slot,
                &rgba,
                thumb_cache::THUMB_DECODE_W,
                thumb_cache::THUMB_DECODE_H,
            )
            .unwrap();
            thumb_pipe.lru.commit_insert(
                id,
                plan.slot,
                thumb_cache::THUMB_DECODE_W,
                thumb_cache::THUMB_DECODE_H,
                1,
            );
            state.items[(id - 1) as usize].thumb_image_id = plan.slot;
        }
        assert!(thumb_pipe.gpu_used_bytes() > INACTIVE_GPU_THUMB_BUDGET_BYTES);
        state.select_asset(1); // oldest in LRU, must still be preserved by `keep`!

        // Switch Library -> Studio: trims GpuThumbLru <= 4 MiB while keeping selected item 1.
        switch_gui_view(
            GuiView::Studio,
            &mut state,
            &mut pres,
            &mut preview_engine,
            &mut master_resolver,
            &mut thumb_pipe,
            &item_idx,
            1,
        );
        assert_eq!(state.view, GuiView::Studio);
        assert!(
            thumb_pipe.gpu_used_bytes() <= INACTIVE_GPU_THUMB_BUDGET_BYTES,
            "Library LRU must trim <= 4 MiB when leaving Library, got {} B",
            thumb_pipe.gpu_used_bytes()
        );
        assert!(
            thumb_pipe.lru.contains(1),
            "selected asset 1 must be retained across Library -> Studio switch"
        );

        // Install a hero master in Studio, then switch Studio -> Displays: must release HERO_IMAGE_SLOT.
        assert!(preview_engine.install_resolved_master(&mut pres, 1, &rgba[..64 * 64 * 4], 64, 64));
        state.hero_image_id = thumb_cache::HERO_IMAGE_SLOT;
        assert_eq!(preview_engine.uploaded_hero_id(), Some(1));

        switch_gui_view(
            GuiView::Displays,
            &mut state,
            &mut pres,
            &mut preview_engine,
            &mut master_resolver,
            &mut thumb_pipe,
            &item_idx,
            1,
        );
        assert_eq!(state.view, GuiView::Displays);
        assert_eq!(
            preview_engine.uploaded_hero_id(),
            None,
            "HERO_IMAGE_SLOT and preview_engine hero state must be freed when leaving Studio"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v231_mt11_humanize_status_errors_shortcuts_and_import_feedback() {
        for raw in [
            "APPLY ERR: BP_ERR_NOT_FOUND",
            "APPLY ERR: BP_ERR_IPC_DISCONNECT",
            "APPLY ERR: BP_ERR_IPC_BUSY",
            "PREPARE ERR: BP_ERR_INVALID_ARG",
            "CATALOG ERR: BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable",
            "IMPORT ERR: No such file or directory (os error 2)",
            "SHADER ERR: naga parse failed at line 42",
            "DEPTH AI ERR: INSTALLER PANICKED",
            "WALLHAVEN: HTTP 429 cooldown",
            "WALLHAVEN: WORKER UNAVAILABLE",
            "CATALOG V2 CONTEXT UNAVAILABLE",
            "HD ERR: GPU UPLOAD FAILED",
        ] {
            let clean = humanize_status_error(raw);
            assert!(!clean.is_empty(), "empty message for {raw}");
            assert!(!clean.contains("BP_ERR_"), "raw error code leaked in {clean:?}");
            assert!(!clean.contains("os error"), "OS error leaked in {clean:?}");
            assert!(!clean.contains("ERR:"), "raw ERR: prefix leaked in {clean:?}");
            assert!(!clean.contains("PANICKED"), "panic jargon leaked in {clean:?}");
            assert!(!clean.contains("WORKER"), "worker jargon leaked in {clean:?}");
        }

        // Global shortcuts Cmd/Ctrl + 1/2/3/F must work and never fire on Windows AltGr.
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_SUPER, '1' as u32),
            Some(GlobalShortcut::ViewLibrary)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_CTRL, '2' as u32),
            Some(GlobalShortcut::ViewStudio)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_SUPER, '3' as u32),
            Some(GlobalShortcut::ViewDisplays)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_CTRL, 'f' as u32),
            Some(GlobalShortcut::ToggleSearch)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_CTRL, 'F' as u32),
            Some(GlobalShortcut::ToggleSearch)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_CTRL, 0x06),
            Some(GlobalShortcut::ToggleSearch)
        );
        assert_eq!(
            shortcut_action_from_text_event(BP_MOD_CTRL | BP_MOD_ALT, '1' as u32),
            None
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Users\Азим\wall.png"),
            r"C:\Users\Азим\wall.png"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\wall.png"),
            r"\\server\share\wall.png"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/Users/demo/wall.png"),
            "/Users/demo/wall.png"
        );

        // Invalid import path must fail with clear feedback instead of silently succeeding.
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let mut idx_map = HashMap::new();
        let env = AppEnv::from_system();
        let ok = import_dropped_or_picked_path(
            "/nonexistent/rastra/missing-file-12345.png",
            &mut state,
            &mut sources,
            &mut idx_map,
            &env,
        );
        assert!(!ok);
        assert!(state.status_is_error());
        assert!(state.status.contains("FILE NOT FOUND"));
    }

    #[test]
    fn v231_mt12_studio_speed_parity_grain_detents_split_lock_and_selection_cancel() {
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let mut detents = DetentTracker::default();
        let host = bp_host::MockHost::default();

        // 1. SPEED slider stays strictly within [0.25, 2.0] matching clamp_shader_speed 1:1.
        s.active_drag = ActiveDrag::Speed;
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 200.0, false, &host);
        assert!((s.fx_speed - 2.0).abs() < 1e-4, "max speed must match APPLY clamp 2.0");
        assert_eq!(s.fx_speed, clamp_shader_speed(s.fx_speed));
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 0.0, false, &host);
        assert!((s.fx_speed - 0.25).abs() < 1e-4, "min speed must be 0.25");

        // 2. GRAIN drag snaps cleanly to OFF (< 1.5%) and auto-disables split on CLEAN.
        s.select_studio_fx(StudioFxId::Clean);
        s.active_drag = ActiveDrag::Grain;
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 100.0, false, &host);
        assert!(s.post_grain && s.fx_grain > 15.0);
        assert!(s.toggle_split_shortcut() && s.split_enabled);
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 1.0, false, &host);
        assert!(!s.post_grain && s.fx_grain == 0.0);
        assert!(!s.split_enabled, "turning off grain on CLEAN must auto-disable A/B split");

        // 3. Modular FX param sliders snap magnetically to 0.50 detent (unless Shift held).
        s.fx_state.param_a = 0.2;
        s.active_drag = ActiveDrag::FxParam(0);
        let before_haptics = s.haptic_count;
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 103.0, false, &host);
        assert_eq!(s.fx_state.param_a, 0.5, "within 2.5% of 0.5 must snap to 0.50 detent");
        assert!(s.haptic_count > before_haptics, "entering 0.50 detent must trigger haptic tick");
        handle_slider_drag(&mut s, &mut detents, 0.0, 200.0, 103.0, true, &host);
        assert!((s.fx_state.param_a - 0.515).abs() < 1e-4, "Shift must bypass 0.50 detent");

        // 4. SplitWipe drag locks motion.split_pos.value 1:1 with state.split_pos (zero double line).
        s.viewport_w = 1000.0;
        s.active_drag = ActiveDrag::SplitWipe;
        handle_slider_drag(&mut s, &mut detents, 0.0, 1000.0, 320.0, false, &host);
        assert!((s.split_pos - 0.32).abs() < 1e-4);
        assert!(
            (s.motion.split_pos.value - s.split_pos).abs() < 1e-4,
            "UI split hairline must lock 1:1 with shader split_pos during drag"
        );

        // 5. Selection change cancels master/shader/depth and releases uploaded depth texture.
        let mut resolver = MasterResolver::spawn();
        let mut engine = StudioPreviewEngine::new(false);
        let mut pres = Presenter::new_headless(640, 360, 1.0).expect("headless presenter");
        engine.set_uploaded_depth(Some(101));
        cancel_studio_selection_jobs(&mut resolver, &mut engine, &mut pres, Some(202));
        assert_eq!(engine.uploaded_depth_asset(), None);
    }

    #[test]
    fn v231_mt14_displays_persistence_hotplug_and_autostart_error_handling() {
        let dir = std::env::temp_dir().join(format!("rastra_mt14_disp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let initial = WallpaperConfig {
            display_id: "display-99".to_string(),
            theme_id: "celadon_sage".to_string(),
            ..WallpaperConfig::default()
        };
        save_config_checked(&env.config_path(), &initial, None).unwrap();

        // 1. Pre-hydration / CLI --theme scoped saver must NOT clobber persisted display_id or theme_id.
        let mut s = GuiState::new(GuiView::Displays, ThemeId::BlueprintFog, true);
        s.target_display = "all".to_string();
        s.fps_limit = 30;
        let mut saver = DebouncedConfigSaver::for_live_session(false);
        let no_origins = GuiSecretOrigins {
            wallhaven: WallhavenKeyOrigin::None,
            alphacoders: WallhavenKeyOrigin::None,
            konachan_persist: false,
        };
        assert!(flush_config_or_toast(
            &mut saver,
            &mut s,
            &initial.fx,
            false,
            None,
            no_origins,
            &env,
        ));
        let persisted = load_config_checked(&env.config_path()).unwrap();
        assert_eq!(persisted.fps_limit, 30);
        assert_eq!(persisted.display_id, "display-99", "pre-hydration save must keep display_id");
        assert_eq!(persisted.theme_id, "celadon_sage", "CLI --theme override must not overwrite config");

        // 2. Unwritable config path surfaces error toast instead of swallowing failure.
        let bad_env = AppEnv {
            os_tag: 1,
            home: dir.join("not-a-dir-file").to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        fs::write(&bad_env.home, b"blocker").unwrap();
        assert!(!flush_config_or_toast(
            &mut saver,
            &mut s,
            &initial.fx,
            false,
            None,
            no_origins,
            &bad_env,
        ));
        assert!(s.status_is_error());
        assert!(s.status.contains("SETTINGS SAVE FAILED"));

        // 3. Hotplug snapshot clears stale monitors on empty probe & clamps removed target_display.
        let mut has_real = true;
        let mons_2 = vec![
            MonitorInfo {
                index: 0,
                display_id: "d-main".into(),
                name: "Main".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                scale_factor: 2.0,
                is_primary: true,
            },
            MonitorInfo {
                index: 1,
                display_id: "d-ext".into(),
                name: "Ext".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1080,
                scale_factor: 1.0,
                is_primary: false,
            },
        ];
        let (changed, _) = apply_monitor_snapshot(&mut s, &mut has_real, &mons_2, "d-ext", false);
        assert!(changed && has_real && s.monitors.len() == 2 && s.target_display == "d-ext");
        // Unplug external monitor: target_display must clamp to "all" and report target_changed.
        let (changed2, target_reset) = apply_monitor_snapshot(&mut s, &mut has_real, &mons_2[..1], "d-ext", true);
        assert!(changed2 && target_reset && s.monitors.len() == 1 && s.target_display == "all");
        // Empty probe must clear state.monitors cleanly (never leave stale demo monitors).
        let (changed3, _) = apply_monitor_snapshot(&mut s, &mut has_real, &[], "all", true);
        assert!(changed3 && !has_real && s.monitors.is_empty());

        // 4. Autostart roundtrip (POSIX LaunchAgent on Unix) + invalid HOME/Windows error handling.
        let host = bp_host::MockHost {
            exe_path: "/Applications/Rastra.app/Contents/MacOS/rastra".to_string(),
            ..bp_host::MockHost::default()
        };
        #[cfg(unix)]
        {
            let (sup, en0) = query_os_autostart(&env);
            assert!(sup && !en0);
            assert!(apply_os_autostart(true, &env, &host).expect("enable"));
            assert_eq!(query_os_autostart(&env), (true, true));
            assert!(!apply_os_autostart(false, &env, &host).expect("disable"));
            assert_eq!(query_os_autostart(&env), (true, false));
        }
        let bad_auto_env = AppEnv { os_tag: 1, home: "relative/home".into(), ..env.clone() };
        assert!(apply_os_autostart(true, &bad_auto_env, &host).is_err());
        let bad_win_env = AppEnv {
            os_tag: 2,
            system_root: "relative\\windows".into(),
            ..env.clone()
        };
        let win_host = bp_host::MockHost {
            exe_path: r"C:\Users\Азим\AppData\Local\Rastra\rastra.exe".to_string(),
            ..bp_host::MockHost::default()
        };
        assert!(apply_os_autostart(true, &bad_win_env, &win_host).is_err());
        let bad_win_exe_host = bp_host::MockHost {
            exe_path: r"relative\rastra.exe".to_string(),
            ..bp_host::MockHost::default()
        };
        assert!(apply_os_autostart(true, &bad_win_env, &bad_win_exe_host).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v240_mt12_displays_toggles_config_persistence_and_inspect_payload() {
        let dir = std::env::temp_dir().join(format!("rastra_mt12_disp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 2,
            home: dir.to_string_lossy().into_owned(),
            appdata: dir.join("appdata").to_string_lossy().into_owned(),
            local_appdata: dir.join("localappdata").to_string_lossy().into_owned(),
            system_root: String::new(),
        };
        let initial = WallpaperConfig::default();
        save_config_checked(&env.config_path(), &initial, None).unwrap();

        let mut s = GuiState::new(GuiView::Displays, ThemeId::TwilightSlate, true);
        let mut saver = DebouncedConfigSaver::for_live_session(true);
        saver.persist_display_id = true;
        let no_origins = GuiSecretOrigins {
            wallhaven: WallhavenKeyOrigin::None,
            alphacoders: WallhavenKeyOrigin::None,
            konachan_persist: false,
        };

        // Roundtrip every Displays setting (fit_mode, render_scale, fps_limit, pause_fs/bat, theme, auto_adapt, target_display).
        for &(fit, expected_sm, rs, fps, pfs, pbat, tid, auto_ad, disp) in &[
            (FitMode::Fit, ScaleMode::Fit, 0.50f32, 30u32, false, true, ThemeId::MorningMist, true, r"\\.\DISPLAY1"),
            (FitMode::Stretch, ScaleMode::Stretch, 0.75, 60, true, false, ThemeId::LimestoneBraun, false, "all"),
            (FitMode::Fill, ScaleMode::Fill, 1.00, 60, false, false, ThemeId::BlueprintFog, true, r"\\.\DISPLAY2"),
            (FitMode::Fill, ScaleMode::Fill, 1.00, 30, true, true, ThemeId::CeladonSage, false, "all"),
        ] {
            s.fit_mode = fit;
            s.render_scale = rs;
            s.fps_limit = fps;
            s.pause_fullscreen = pfs;
            s.pause_battery = pbat;
            s.set_theme(tid);
            s.set_auto_adapt(auto_ad);
            s.target_display = disp.to_string();
            assert!(flush_config_or_toast(
                &mut saver,
                &mut s,
                &initial.fx,
                false,
                None,
                no_origins,
                &env,
            ));
            let loaded = load_config_checked(&env.config_path()).unwrap();
            assert_eq!(loaded.scale_mode, expected_sm);
            assert!((loaded.render_scale - rs).abs() < 1e-3);
            assert_eq!(loaded.fps_limit, fps as i32);
            assert_eq!(loaded.pause_on_fullscreen, pfs);
            assert_eq!(loaded.pause_on_battery, pbat);
            assert_eq!(loaded.theme_id, tid.as_id());
            assert_eq!(loaded.theme_auto_adapt, auto_ad);
            assert_eq!(loaded.display_id, disp);
        }

        // Verify UiTestInspector JSON serializes every Displays field cleanly.
        s.autostart_supported = true;
        s.autostart_enabled = true;
        s.daemon_fps = Some(30);
        let json = build_ui_inspect_json(1, 1, &s, false, &[]);
        let val: serde_json::Value = serde_json::from_str(&json).expect("valid inspect json");
        assert_eq!(val["view"], "displays");
        assert_eq!(val["target_display"], "all");
        assert_eq!(val["fit_mode"], "fill");
        assert_eq!(val["render_scale"], 1.0);
        assert_eq!(val["fps_limit"], 30);
        assert_eq!(val["pause_fullscreen"], true);
        assert_eq!(val["pause_battery"], true);
        assert_eq!(val["autostart_supported"], true);
        assert_eq!(val["autostart_enabled"], true);
        assert_eq!(val["auto_adapt"], false);
        assert_eq!(val["daemon_fps"], 30);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v232_refresh_saved_items_discovers_sources_purges_stale_space_and_bubbles_recency() {
        let dir = std::env::temp_dir().join(format!(
            "rastra_v232_saved_drawer_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let env = AppEnv {
            os_tag: 1,
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let cache_root = PathBuf::from(env.catalog_cache_dir());
        let wh_dir = cache_root.join("wallhaven");
        let ex_dir = cache_root.join("extra_sources");
        let res_dir = cache_root.join("resolved");
        let local_dir = dir.join("user_wallpapers");
        for d in [&wh_dir, &ex_dir, &res_dir, &local_dir] {
            fs::create_dir_all(d).unwrap();
        }

        // Valid files across all 4 scan roots + stale legacy space_feeds + rejected sci ID + 0-byte/.tmp
        let wh_file = wh_dir.join("wh_9x2k1l.jpg");
        let obs_v2_ok = ex_dir.join("space_feeds_v2_esawebb-weic2623a.jpg");
        let obs_v1_stale = ex_dir.join("space_feeds_eso-potw2652a.jpg");
        let obs_v2_rej = ex_dir.join("space_feeds_v2_esahubble-sci26008a.jpg");
        let anime_ok = ex_dir.join("konachan_konachan-384920.jpg");
        let alpha_ok = ex_dir.join("alphacoders_alphacoders-2001.jpg");
        let gal_ok = res_dir.join("wikimedia-alps-dawn-0123456789abcdef.jpg");
        let local_ok = local_dir.join("evening_monolith.png");
        let zero_file = wh_dir.join("empty.jpg");
        let tmp_file = res_dir.join(".staging.jpg.tmp");

        for f in [
            &wh_file,
            &obs_v2_ok,
            &obs_v1_stale,
            &obs_v2_rej,
            &anime_ok,
            &alpha_ok,
            &gal_ok,
            &local_ok,
            &tmp_file,
        ] {
            fs::write(f, b"\x89PNG\r\n\x1a\nfake-image-payload").unwrap();
        }
        fs::write(&zero_file, b"").unwrap();

        let cfg = WallpaperConfig {
            active_id: local_ok.to_string_lossy().into_owned(),
            ..WallpaperConfig::default()
        };
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let mut sources: HashMap<AssetId, LibrarySource> = HashMap::new();

        refresh_saved_items(&mut state, &mut sources, &cfg, &env, None);

        // Stale v1 `space_feeds_*` and rejected `sci26008a` files must be purged from disk immediately!
        assert!(
            !obs_v1_stale.exists(),
            "legacy v1 space_feeds file must be purged on first load"
        );
        assert!(
            !obs_v2_rej.exists(),
            "rejected sci26008a space_feeds_v2 file must be purged on first load"
        );
        assert!(obs_v2_ok.exists(), "valid weic2623a file must remain on disk");

        // Exactly 6 valid saved wallpapers discovered (zero-byte & .tmp excluded).
        assert_eq!(state.saved_items.len(), 6);
        let labels: HashSet<&str> = state
            .saved_items
            .iter()
            .map(|s| s.source_label.as_str())
            .collect();
        for expected in ["WALLHAVEN", "OBSERVATORY", "ANIME", "ALPHA", "GALLERY", "LOCAL"] {
            assert!(
                labels.contains(expected),
                "missing expected saved source_label {expected}: {labels:?}"
            );
        }
        let gal_item = state
            .saved_items
            .iter()
            .find(|s| s.source_label == "GALLERY")
            .unwrap();
        assert_eq!(
            gal_item.title, "WIKIMEDIA ALPS DAWN",
            "resolved SHA suffix must be stripped cleanly from GALLERY title"
        );
        // Every discovered saved item must be registered in `sources_by_id` for 1-click preview & apply.
        for sv in &state.saved_items {
            assert!(
                sources.contains_key(&sv.id),
                "saved item {} missing from sources_by_id",
                sv.title
            );
        }

        // Touching `local_ok` on apply/import must bubble it immediately to index 0!
        let local_str = local_ok.to_string_lossy().into_owned();
        refresh_saved_items(&mut state, &mut sources, &cfg, &env, Some(&local_str));
        assert_eq!(state.saved_items[0].source_label, "LOCAL");
        assert_eq!(state.saved_items[0].title, "EVENING MONOLITH");

        // Selecting a standalone saved asset updates `effective_selected_id` and survives `sync_layout`.
        let standalone_id = state.saved_items[0].id;
        state.selected_asset_id = Some(standalone_id);
        state.sync_layout();
        assert_eq!(state.effective_selected_id(), Some(standalone_id));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v232_headless_visual_qa_renders() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let external_qa_dir = std::env::var_os("RASTRA_V232_QA_DIR").map(PathBuf::from);
        let root = std::env::temp_dir().join(format!(
            "rastra_v232_headless_qa_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let out_dir = external_qa_dir.clone().unwrap_or_else(|| root.join("renders"));
        let env = AppEnv {
            os_tag: 1,
            home: root.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let cache_dir = PathBuf::from(env.catalog_cache_dir());
        let wh_dir = cache_dir.join("wallhaven");
        let ex_dir = cache_dir.join("extra_sources");
        let res_dir = cache_dir.join("resolved");
        let local_dir = root.join("local");
        for d in [&out_dir, &wh_dir, &ex_dir, &res_dir, &local_dir] {
            fs::create_dir_all(d).unwrap();
        }

        let write_gradient_png = |path: &Path, c0: [u8; 3], c1: [u8; 3]| {
            let mut img = image::RgbaImage::new(320, 180);
            for (x, y, px) in img.enumerate_pixels_mut() {
                let tx = x as f32 / 319.0;
                let ty = y as f32 / 179.0;
                let r = (c0[0] as f32 * (1.0 - tx) + c1[0] as f32 * tx).round() as u8;
                let g = (c0[1] as f32 * (1.0 - ty) + c1[1] as f32 * ty).round() as u8;
                let b = (c0[2] as f32 * (1.0 - 0.5 * (tx + ty))
                    + c1[2] as f32 * 0.5 * (tx + ty))
                    .round() as u8;
                *px = image::Rgba([r, g, b, 255]);
            }
            img.save_with_format(path, image::ImageFormat::Png).unwrap();
        };

        let sample_specs: [(&Path, &str, [u8; 3], [u8; 3]); 12] = [
            (&ex_dir, "space_feeds_v2_esawebb-weic2623a.png", [22, 46, 98], [218, 122, 54]),
            (&wh_dir, "wh_aurora_ridge.png", [18, 64, 78], [94, 210, 178]),
            (&res_dir, "carina-cliffs-nircam-0123456789abcdef.png", [48, 30, 74], [228, 152, 76]),
            (&local_dir, "tokyo_night_monolith.png", [24, 28, 46], [198, 72, 108]),
            (&ex_dir, "konachan_konachan-384920.png", [52, 44, 88], [164, 138, 224]),
            (&ex_dir, "alphacoders_alphacoders-2001.png", [20, 56, 48], [116, 196, 146]),
            (&wh_dir, "wh_basalt_coast.png", [30, 38, 48], [142, 168, 194]),
            (&res_dir, "pillars-of-creation-fedcba9876543210.png", [42, 26, 52], [210, 128, 86]),
            (&wh_dir, "wh_alpine_mist.png", [44, 66, 82], [186, 212, 224]),
            (&ex_dir, "space_feeds_v2_eso-eso2615a.png", [16, 24, 58], [134, 162, 236]),
            (&wh_dir, "wh_desert_dune.png", [88, 54, 34], [232, 182, 118]),
            (&res_dir, "tarantula-nebula-1122334455667788.png", [36, 22, 62], [214, 96, 138]),
        ];
        let mut active_local = String::new();
        for (idx, (dir_ref, fname, c0, c1)) in sample_specs.iter().enumerate() {
            let p = dir_ref.join(fname);
            write_gradient_png(&p, *c0, *c1);
            if idx == 3 {
                active_local = p.to_string_lossy().into_owned();
            }
        }

        let render_scene = |w_pt: u32,
                            h_pt: u32,
                            scale: f32,
                            state: &mut GuiState,
                            pres: &mut Presenter,
                            out_png: &Path| {
            let w_px = (w_pt as f32 * scale).round() as u32;
            let h_px = (h_pt as f32 * scale).round() as u32;
            state.viewport_w = w_pt as f32;
            state.viewport_h = h_pt as f32;
            state.mark_library_dirty();
            state.sync_layout();
            let _clay_guard = crate::tests::APP_CLAY_TEST_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut ui_ctx = UiContext::init(w_pt as f32, h_pt as f32).expect("clay init failed");
            for _ in 0..8 {
                state.motion.step(1.0 / 60.0, state.ipc_busy);
                let (_f, _h, _w) = ui_ctx.build_frame_with_window(state, 1.0 / 60.0);
            }
            let (frame, _hits, _win) = ui_ctx.build_frame_with_window(state, 1.0 / 60.0);
            pres.render_headless_png(&frame, w_px, h_px, scale, out_png)
                .expect("headless png render");
            let bytes = fs::metadata(out_png).expect("png exists").len();
            assert!(bytes > 10_000, "rendered PNG too small ({bytes} B): {}", out_png.display());
        };

        // 1) Studio expanded SAVED drawer (12 overflowing rows -> real thumbs + scrollbar + SAVING blade)
        {
            let scale = 2.0f32;
            let mut pres = Presenter::new_headless(2560, 1520, scale).expect("headless presenter");
            let mut hero_rgba = vec![0u8; 640 * 360 * 4];
            for y in 0..360usize {
                for x in 0..640usize {
                    let i = (y * 640 + x) * 4;
                    hero_rgba[i] = (24 + (x * 110 / 640)) as u8;
                    hero_rgba[i + 1] = (34 + (y * 90 / 360)) as u8;
                    hero_rgba[i + 2] = (68 + ((x + y) * 110 / 1000)) as u8;
                    hero_rgba[i + 3] = 255;
                }
            }
            pres.upload_image(1, &hero_rgba, 640, 360)
                .expect("upload hero backdrop");

            let cfg = WallpaperConfig {
                active_id: active_local.clone(),
                ..WallpaperConfig::default()
            };
            let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
            state.hero_image_id = 1;
            state.daemon_running = true;
            state.studio_drawer_open = true;
            state.ipc_busy = true;
            let mut sources: HashMap<AssetId, LibrarySource> = HashMap::new();
            refresh_saved_items(&mut state, &mut sources, &cfg, &env, Some(&active_local));
            assert_eq!(state.saved_items.len(), 12);
            state.selected_asset_id = Some(state.saved_items[0].id);

            let idx_map = rebuild_item_index_map(&state.items);
            let mut v2_ctx = None;
            let mut pipe = ThumbPipeline::new(cache_dir.clone());
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                let out = pipe.sync_saved_drawer_budgeted(
                    &mut pres,
                    &mut state,
                    &mut sources,
                    &mut v2_ctx,
                    &idx_map,
                    1,
                    None,
                );
                if out.resident >= 10 && !out.has_pending {
                    break;
                }
                thread::sleep(Duration::from_millis(8));
            }
            assert!(
                state.saved_items.iter().filter(|s| s.thumb_image_id >= 2).count() >= 8,
                "expected decoded drawer thumbnails"
            );

            render_scene(
                1280,
                760,
                scale,
                &mut state,
                &mut pres,
                &out_dir.join("01_studio_drawer_open_saving.png"),
            );

            // 2) Studio expanded SAVED drawer empty state (Limestone Braun light theme)
            state.saved_items.clear();
            state.ipc_busy = false;
            state.auto_adapt = false;
            state.theme_id = ThemeId::LimestoneBraun;
            render_scene(
                1280,
                760,
                scale,
                &mut state,
                &mut pres,
                &out_dir.join("02_studio_drawer_empty_light.png"),
            );
        }

        // 3) Library WEBB/ESO active tab at 1280x760 & compact 960x640 tab bar check
        {
            let scale = 2.0f32;
            let mut pres_1280 =
                Presenter::new_headless(2560, 1520, scale).expect("headless presenter 1280");
            let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
            state.daemon_running = true;
            state.filter = FilterTab::Space;
            state.extra_loading_space = true;
            render_scene(
                1280,
                760,
                scale,
                &mut state,
                &mut pres_1280,
                &out_dir.join("03_library_webb_eso_1280.png"),
            );

            let mut pres_960 =
                Presenter::new_headless(1920, 1280, scale).expect("headless presenter 960");
            state.extra_loading_space = false;
            state.filter = FilterTab::Curated;
            state.theme_id = ThemeId::CeladonSage;
            render_scene(
                960,
                640,
                scale,
                &mut state,
                &mut pres_960,
                &out_dir.join("04_library_compact_960.png"),
            );
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn v240_mt07_ui_test_inspector_schema_no_secrets_debounce_and_atomic_write() {
        let root = std::env::temp_dir().join(format!(
            "rastra_mt07_ui_inspect_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let inspect_path = root.join("nested").join("inspect.json");

        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        state.viewport_w = 1280.0;
        state.viewport_h = 760.0;
        state.ui_scale = 2.0;
        state.filter = FilterTab::Wallhaven;
        state.content_purity = ContentPurity::Sfw;
        state.wh_api_key_input = "SECRET_WH_KEY_1234567890".to_string();
        state.ac_api_key_input = "SECRET_AC_KEY_0987654321".to_string();
        state.set_status_info("THEME: TWILIGHT SLATE".to_string());

        let hits = vec![
            HitRegion {
                action: HitAction::BLOCK,
                x: 230.0,
                y: 24.0,
                w: 820.0,
                h: 40.0,
            },
            HitRegion {
                action: HitAction::TabLibrary,
                x: 366.0,
                y: 24.0,
                w: 58.0,
                h: 40.0,
            },
            HitRegion {
                action: HitAction::ThemeSwatch(2),
                x: 970.0,
                y: 32.5,
                w: 15.0,
                h: 24.0,
            },
            HitRegion {
                action: HitAction::set_content_purity(1),
                x: 500.0,
                y: 700.0,
                w: 44.0,
                h: 22.0,
            },
        ];

        let mut insp = UiTestInspector::new(inspect_path.clone());
        let t0 = Instant::now();
        assert!(insp.on_present(1, 1, &state, false, &hits, t0));
        let raw = fs::read_to_string(&inspect_path).expect("read inspect json");
        assert!(
            !raw.contains("SECRET_WH_KEY") && !raw.contains("SECRET_AC_KEY"),
            "inspect json must never leak API keys: {raw}"
        );
        let v: serde_json::Value = serde_json::from_str(&raw).expect("valid compact json");
        assert_eq!(v["frame_id"], 1);
        assert_eq!(v["present_id"], 1);
        assert_eq!(v["viewport_w"], 1280.0);
        assert_eq!(v["viewport_h"], 760.0);
        assert_eq!(v["ui_scale"], 2.0);
        assert_eq!(v["view"], "library");
        assert_eq!(v["theme_id"], "twilight_slate");
        assert_eq!(v["filter"], "wallhaven");
        assert_eq!(v["purity"], "sfw");
        assert_eq!(v["ipc_busy"], false);
        assert_eq!(v["preview_pending"], false);
        assert_eq!(v["studio_drawer_open"], false);
        assert_eq!(v["filters_open"], false);
        assert_eq!(v["status"], "THEME: TWILIGHT SLATE");
        assert_eq!(v["status_visible"], true);
        let arr = v["hits"].as_array().expect("hits array");
        assert_eq!(arr.len(), 4);
        assert_eq!(arr[0]["action"], "Block");
        assert_eq!(arr[1]["action"], "TabLibrary");
        assert_eq!(arr[2]["action"], "ThemeSwatch:2");
        assert_eq!(arr[3]["action"], "SetContentPurity:1");

        // Same state within debounce window -> skipped.
        assert!(!insp.on_present(2, 2, &state, false, &hits, t0 + Duration::from_millis(10)));

        // Semantic state change within debounce window -> flushed immediately.
        state.ipc_busy = true;
        state.set_view(GuiView::Studio);
        state.studio_drawer_open = true;
        assert!(insp.on_present(3, 3, &state, true, &hits, t0 + Duration::from_millis(15)));
        let v2: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&inspect_path).expect("read v2"))
                .expect("valid v2 json");
        assert_eq!(v2["frame_id"], 3);
        assert_eq!(v2["present_id"], 3);
        assert_eq!(v2["view"], "studio");
        assert_eq!(v2["ipc_busy"], true);
        assert_eq!(v2["preview_pending"], true);
        assert_eq!(v2["studio_drawer_open"], true);

        // Same state after debounce window -> flushed.
        assert!(insp.on_present(4, 4, &state, true, &hits, t0 + Duration::from_millis(80)));

        // Pre-existing sibling tmp collision must advance seq without deleting foreign file.
        let colliding_tmp = inspect_path.with_file_name(format!(
            "inspect.json.{}.{}.tmp",
            std::process::id(),
            insp.seq.wrapping_add(1)
        ));
        fs::write(&colliding_tmp, b"foreign").expect("seed colliding tmp");
        assert!(insp.on_present(5, 5, &state, true, &hits, t0 + Duration::from_millis(150)));
        assert_eq!(
            fs::read(&colliding_tmp).expect("foreign file must survive"),
            b"foreign"
        );
        fs::remove_file(&colliding_tmp).expect("clean foreign tmp");

        // Directory destination must be refused cleanly without panic and throttle immediate retries.
        let dir_target = root.join("dir_target");
        fs::create_dir_all(&dir_target).expect("mkdir dir_target");
        let mut dir_insp = UiTestInspector::new(dir_target.clone());
        assert!(!dir_insp.on_present(1, 1, &state, false, &hits, t0));
        assert!(dir_insp.last_error_msg.is_some());
        assert!(!dir_insp.on_present(2, 2, &state, false, &hits, t0 + Duration::from_millis(5)));

        // Zero leftover .tmp files in directory.
        let leftover_tmp = fs::read_dir(inspect_path.parent().unwrap())
            .expect("readdir")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!leftover_tmp, "no leftover .tmp files after atomic replace");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn v240_mt07_hover_chrome_hit_includes_displays_and_command_blade_controls() {
        let actions = [
            HitAction::TabLibrary,
            HitAction::TabStudio,
            HitAction::TabDisplays,
            HitAction::TogglePause,
            HitAction::Apply,
            HitAction::ThemeSwatch(2),
            HitAction::DismissStatus,
            HitAction::ToggleStudioDrawer,
            HitAction::SelectMonitor(0),
            HitAction::TargetAll,
            HitAction::SetFit(1),
            HitAction::SetRenderScale(2),
            HitAction::SetFps(60),
            HitAction::TogglePauseFs,
            HitAction::TogglePauseBat,
            HitAction::SetAutoAdapt(true),
        ];
        for act in actions {
            let hits = [HitRegion {
                action: act,
                x: 10.0,
                y: 20.0,
                w: 40.0,
                h: 24.0,
            }];
            assert_eq!(
                hover_chrome_hit(&hits, 25.0, 30.0),
                Some(act),
                "hover_chrome_hit must preserve {act:?}"
            );
        }
    }

    #[test]
    fn v240_mt08_library_title_normalization_hover_clear_search_and_import_flow() {
        // 1. normalize_library_title preserves full words (never mid-word 20/24-char chop) and is UTF-8 safe.
        assert_eq!(
            normalize_library_title("Westerlund 2 Star Cluster"),
            "WESTERLUND 2 STAR CLUSTER"
        );
        assert_eq!(
            normalize_library_title("  Galaxies   in a Cosmic   Hourglass  "),
            "GALAXIES IN A COSMIC HOURGLASS"
        );
        assert_eq!(
            normalize_library_title("Архитектура утренней росы"),
            "АРХИТЕКТУРА УТРЕННЕЙ РОСЫ"
        );
        let very_long = "word ".repeat(30);
        let capped = normalize_library_title(&very_long);
        assert!(capped.chars().count() <= 96);
        assert!(!capped.ends_with(' '));
        assert!(capped.ends_with("WORD"));

        // 2. Search clear [X] button keeps search focused (is_text_input_hit == true).
        let clear_act = HitAction::SetFilter(bp_ui::views::LIB_CLEAR_SEARCH_SENTINEL);
        assert!(is_text_input_hit(clear_act));

        // 3. Library hover controls (APPLY/FX sub-buttons, tabs, topics, purity, + IMPORT) are tracked.
        let lib_hover_actions = [
            HitAction::ApplyAsset(42),
            HitAction::OpenAssetStudio(42),
            HitAction::SetFilter(0),
            clear_act,
            HitAction::ToggleFilters,
            HitAction::ToggleSearch,
            HitAction::ToggleImport,
            HitAction::ResetFilters,
            HitAction::set_wallhaven_topic(2),
            HitAction::set_content_purity(1),
            HitAction::FocusAlphaCodersKey,
        ];
        for act in lib_hover_actions {
            let hits = [HitRegion {
                action: act,
                x: 10.0,
                y: 20.0,
                w: 40.0,
                h: 24.0,
            }];
            assert_eq!(
                hover_chrome_hit(&hits, 25.0, 30.0),
                Some(act),
                "hover_chrome_hit must include Library control {act:?}"
            );
        }

        // 4. Local import flow: valid PNG adds to Library & selects it; missing path fails with clear status.
        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt08_import_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir tmp");
        let img_path = tmp.join("sunset_test.png");
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 120, 60, 255]));
        img.save(&img_path).expect("save test png");

        let env = AppEnv {
            os_tag: if cfg!(windows) { 2 } else { 1 },
            home: tmp.to_string_lossy().into_owned(),
            appdata: tmp.join("appdata").to_string_lossy().into_owned(),
            local_appdata: tmp.join("localappdata").to_string_lossy().into_owned(),
            system_root: String::new(),
        };
        let mut state = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources_by_id: HashMap<AssetId, LibrarySource> = HashMap::new();
        let mut item_idx_by_id = rebuild_item_index_map(&state.items);
        let before_len = state.items.len();

        assert!(import_dropped_or_picked_path(
            &img_path.to_string_lossy(),
            &mut state,
            &mut sources_by_id,
            &mut item_idx_by_id,
            &env,
        ));
        assert_eq!(state.items.len(), before_len + 1);
        let imported = state.items.last().expect("imported item");
        assert_eq!(imported.source, ItemSource::Local);
        assert_eq!(imported.kind, ItemKind::Image);
        assert_eq!(state.effective_selected_id(), Some(imported.id));
        assert!(!state.status_is_error(), "valid import must not show error status: {}", state.status);

        // Missing file must return false and surface a non-empty error status cleanly.
        let missing = tmp.join("does_not_exist_999.png");
        assert!(!import_dropped_or_picked_path(
            &missing.to_string_lossy(),
            &mut state,
            &mut sources_by_id,
            &mut item_idx_by_id,
            &env,
        ));
        assert!(state.status_is_error());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn v240_mt09_filters_outside_click_api_key_draft_redaction_and_keyless_nsfw_purge() {
        // 1. Popover outside-click dismissal vs inside-popover click blocking.
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.viewport_w = 1280.0;
        s.viewport_h = 800.0;
        s.filters_open = true;
        s.sync_layout();
        let (px, py, pw, ph) =
            bp_ui::views::filters_popover_rect(&s).expect("popover rect");

        // Inside popover blocker -> absorbed (true), popover stays open!
        let inside_block = Some(HitRegion {
            action: HitAction::BLOCK,
            x: px,
            y: py,
            w: pw,
            h: ph,
        });
        assert!(handle_filters_outside_click(
            &mut s,
            inside_block,
            px + 20.0,
            py + 20.0
        ));
        assert!(s.filters_open, "click inside popover blocker must keep popover open");

        // Inside popover interactive control -> NOT consumed (false), popover stays open!
        let inside_ctrl = Some(HitRegion {
            action: HitAction::SetResolutionFilter(3),
            x: px + 80.0,
            y: py + 60.0,
            w: 60.0,
            h: 20.0,
        });
        assert!(!handle_filters_outside_click(
            &mut s,
            inside_ctrl,
            px + 90.0,
            py + 70.0
        ));
        assert!(s.filters_open);

        // Outside click on empty canvas (`None`) -> closes popover & consumes click!
        assert!(handle_filters_outside_click(&mut s, None, 12.0, 120.0));
        assert!(!s.filters_open, "click on empty canvas must dismiss popover");

        // Outside click on Library card (`ApplyAsset` / `SelectAsset`) -> closes popover & consumes click!
        s.filters_open = true;
        let card_hit = Some(HitRegion {
            action: HitAction::ApplyAsset(999),
            x: 10.0,
            y: 120.0,
            w: 200.0,
            h: 200.0,
        });
        assert!(handle_filters_outside_click(&mut s, card_hit, 40.0, 160.0));
        assert!(!s.filters_open, "outside click on card must dismiss popover without triggering card");

        // Explicit chrome control outside popover (`ThemeSwatch`) -> passes through!
        s.filters_open = true;
        let swatch_hit = Some(HitRegion {
            action: HitAction::ThemeSwatch(2),
            x: 960.0,
            y: 30.0,
            w: 16.0,
            h: 20.0,
        });
        assert!(!handle_filters_outside_click(&mut s, swatch_hit, 968.0, 40.0));
        assert!(s.filters_open);

        // 2. API key draft/commit clears plaintext draft buffer and inspect JSON redacts all secrets.
        s.start_wh_api_key_edit();
        for ch in "test_wh_secret_abc123".chars() {
            s.push_wh_api_key_char(ch);
        }
        s.push_wh_api_key_char(' '); // non-graphic whitespace ignored
        s.push_wh_api_key_char('Ж'); // non-ASCII UTF-8 ignored safely
        assert!(!s.has_wallhaven_api_key(), "uncommitted draft must not activate key");

        let inspect_draft = build_ui_inspect_json(1, 1, &s, false, &[]);
        assert!(
            !inspect_draft.contains("test_wh_secret"),
            "inspect JSON must never leak uncommitted WH draft"
        );
        let vd: serde_json::Value = serde_json::from_str(&inspect_draft).expect("valid json");
        assert_eq!(vd["has_wallhaven_key"], false);
        assert_eq!(vd["wh_key_draft_nonempty"], true);

        // Commit clears draft buffer in memory and activates key.
        assert!(s.commit_wh_api_key());
        assert!(s.has_wallhaven_api_key());
        assert!(
            s.wh_api_key_draft.is_empty(),
            "commit_wh_api_key must clear plaintext draft buffer"
        );

        let inspect_saved = build_ui_inspect_json(2, 2, &s, false, &[]);
        assert!(
            !inspect_saved.contains("test_wh_secret"),
            "inspect JSON must never leak committed WH key"
        );
        let vs: serde_json::Value = serde_json::from_str(&inspect_saved).expect("valid json");
        assert_eq!(vs["has_wallhaven_key"], true);
        assert_eq!(vs["wh_key_draft_nonempty"], false);

        // Same for AlphaCoders key draft/commit.
        s.start_ac_api_key_edit();
        for ch in "test_ac_secret_xyz789".chars() {
            s.push_ac_api_key_char(ch);
        }
        assert!(s.commit_ac_api_key());
        assert!(s.has_alphacoders_api_key());
        assert!(
            s.ac_api_key_draft.is_empty(),
            "commit_ac_api_key must clear plaintext draft buffer"
        );

        // 3. Clearing Wallhaven API key while on NSFW immediately purges NSFW Wallhaven items,
        //    GPU LRU slots, disk cache files, and rejects late NSFW Wallhaven responses.
        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt09_wh_key_purge_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let env = AppEnv {
            os_tag: if cfg!(windows) { 2 } else { 1 },
            home: tmp.to_string_lossy().into_owned(),
            appdata: tmp.join("appdata").to_string_lossy().into_owned(),
            local_appdata: tmp.join("localappdata").to_string_lossy().into_owned(),
            system_root: String::new(),
        };
        let cache_root = PathBuf::from(env.catalog_cache_dir());
        fs::create_dir_all(cache_root.join("thumbs")).expect("mkdir thumbs");
        let _ = s.set_content_purity(ContentPurity::Nsfw);

        let wh_nsfw_id = asset_id_from_key("wh:nsfw_test_01");
        let wh_thumb_url = "https://th.wallhaven.cc/small/ns/nsfw01.jpg".to_string();
        let wh_thumb_path = cache_root
            .join("thumbs")
            .join(format!("{:016x}.bin", asset_id_from_key(&wh_thumb_url)));
        fs::write(&wh_thumb_path, b"thumb-bytes").expect("seed thumb");

        s.items.push(LibraryItem {
            id: wh_nsfw_id,
            title: "WH NSFW ITEM".into(),
            kind: ItemKind::Image,
            source: ItemSource::Wallhaven,
            rating: ContentRating::Nsfw,
            width: 3840,
            height: 2160,
            tags: vec!["art".into()],
            category: Some("general".into()),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 2,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.56,
        });
        let mut sources_by_id: HashMap<AssetId, LibrarySource> = HashMap::new();
        sources_by_id.insert(
            wh_nsfw_id,
            LibrarySource {
                target: "https://w.wallhaven.cc/full/ns/wallhaven-nsfw01.jpg".into(),
                local_image: None,
                cached_object_path: None,
                thumb_url: Some(wh_thumb_url),
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: Some((
                    "nsfw01".into(),
                    "https://w.wallhaven.cc/full/ns/wallhaven-nsfw01.jpg".into(),
                )),
                extra_source_item: None,
                fallback_variant: 0,
            },
        );
        let mut pres = Presenter::new_headless(320, 180, 1.0).expect("headless presenter");
        let mut thumb_pipe = ThumbPipeline::new(cache_root.clone());
        let mut wh_worker = WallhavenWorker::spawn(Some("k".into()));
        let mut wh_loaded_sig = Some(wallhaven_query_signature(&s));
        let apply_worker = ApplyWorker::spawn();
        let mut ipc_busy_since = None;
        let mut in_flight_apply_asset = None;
        let mut master_resolver = MasterResolver::spawn();
        let mut non_sfw_ledger = NonSfwLedger::default();
        non_sfw_ledger.record_items(&s.items, &sources_by_id, &env);
        let mut preview_engine = StudioPreviewEngine::new(env.is_windows());
        let mut preview_dirty = false;

        // 3b. Simulate rotated-out NSFW Wallhaven master file cached on disk in `cache_root/wallhaven/`:
        //     even after leaving `state.items` and being re-discovered in `state.saved_items`,
        //     clearing the WH key MUST delete it from disk and purge it from `state.saved_items`!
        let wh_rotated_id = asset_id_from_key("wh:rotated_nsfw_02");
        let wh_rotated_url = "https://w.wallhaven.cc/full/ro/wallhaven-rot02.jpg".to_string();
        let wh_rotated_master = wallhaven_master_cache_path("rot02", &wh_rotated_url, &env);
        fs::create_dir_all(wh_rotated_master.parent().unwrap()).expect("mkdir wallhaven cache");
        fs::write(&wh_rotated_master, b"rotated-nsfw-master").expect("seed rotated master");
        s.items.push(LibraryItem {
            id: wh_rotated_id,
            title: "WH ROTATED NSFW".into(),
            kind: ItemKind::Image,
            source: ItemSource::Wallhaven,
            rating: ContentRating::Nsfw,
            width: 3840,
            height: 2160,
            tags: vec![],
            category: Some("general".into()),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.56,
        });
        sources_by_id.insert(
            wh_rotated_id,
            LibrarySource {
                target: wh_rotated_url.clone(),
                local_image: None,
                cached_object_path: Some(wh_rotated_master.clone()),
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: Some(("rot02".into(), wh_rotated_url)),
                extra_source_item: None,
                fallback_variant: 1,
            },
        );
        non_sfw_ledger.record_items(&s.items, &sources_by_id, &env);
        // Now rotate `wh_rotated_id` completely out of `state.items` & `sources_by_id` (like a new search)
        // and let `refresh_saved_items_with_ledger` discover it from disk into `state.saved_items`.
        s.items.retain(|it| it.id != wh_rotated_id);
        sources_by_id.remove(&wh_rotated_id);
        let mut item_idx_by_id = rebuild_item_index_map(&s.items);
        let dummy_cfg = WallpaperConfig::default();
        refresh_saved_items_with_ledger(
            &mut s,
            &mut sources_by_id,
            &dummy_cfg,
            &env,
            None,
            Some(&non_sfw_ledger),
        );
        assert!(
            s.saved_items.iter().any(|sv| sv.rating == ContentRating::Nsfw),
            "rotated NSFW master on disk should appear in saved_items while keyed NSFW is active"
        );

        let mut in_flight_apply_sig: Option<InFlightApply> = None;
        s.clear_wallhaven_key();
        purge_wallhaven_nsfw_on_key_cleared(
            &mut s,
            &mut sources_by_id,
            &mut item_idx_by_id,
            &mut pres,
            &mut thumb_pipe,
            &mut wh_worker,
            &mut wh_loaded_sig,
            &apply_worker,
            &mut ipc_busy_since,
            &mut in_flight_apply_asset,
            &mut in_flight_apply_sig,
            &mut master_resolver,
            &mut preview_engine,
            &mut non_sfw_ledger,
            &cache_root,
            &env,
            &mut preview_dirty,
        );
        assert!(
            !s.items.iter().any(|it| it.id == wh_nsfw_id),
            "clearing WH key must purge NSFW Wallhaven cards"
        );
        assert!(
            !wh_thumb_path.exists(),
            "clearing WH key must delete purged NSFW Wallhaven thumb on disk"
        );
        assert!(
            !wh_rotated_master.exists(),
            "clearing WH key must delete rotated-out NSFW Wallhaven master on disk"
        );
        assert!(
            !s.saved_items
                .iter()
                .any(|sv| sv.source == ItemSource::Wallhaven && sv.rating == ContentRating::Nsfw),
            "clearing WH key must purge rotated-out NSFW Wallhaven entries from saved_items"
        );

        // Late keyless NSFW Wallhaven batch must be rejected by append_wallhaven_items.
        let added = append_wallhaven_items(
            &mut s,
            &mut sources_by_id,
            &mut item_idx_by_id,
            vec![VerifiedWallhavenCard {
                item: bp_catalog::connectors::byok::ByokItem {
                    id: "late99".into(),
                    title: "LATE NSFW".into(),
                    master_url: "https://w.wallhaven.cc/full/la/wallhaven-late99.jpg".into(),
                    thumb_url: "https://th.wallhaven.cc/small/la/late99.jpg".into(),
                    width: 3840,
                    height: 2160,
                    source: "Wallhaven".into(),
                    page_url: "https://wallhaven.cc/w/late99".into(),
                    license: "Wallhaven Unverified".into(),
                    attribution: String::new(),
                    rating: bp_catalog::ContentRating::Nsfw,
                    origin: bp_catalog::license::Origin::OptInWallhaven,
                },
                category: "general".into(),
                tags: vec![],
                colors: vec![],
            }],
            None,
        );
        assert_eq!(added, 0, "keyless Wallhaven must reject late NSFW cards");

        // 4. Rotated-out Konachan NSFW disk master re-discovered into `saved_items` must also be
        //    purged from disk & `saved_items` when stepping down `NSFW -> SFW` via `apply_purity_step_down_purge`.
        let ex_rot_id = asset_id_from_key("extra:konachan:rot_nsfw_77");
        let ex_rot_url = "https://konachan.com/image/rot77.jpg".to_string();
        let ex_rot_master = extra_source_master_cache_path("konachan:rot_nsfw_77", &ex_rot_url, &env);
        fs::create_dir_all(ex_rot_master.parent().unwrap()).expect("mkdir extra_sources cache");
        fs::write(&ex_rot_master, b"rotated-konachan-nsfw").expect("seed konachan nsfw master");
        s.items.push(LibraryItem {
            id: ex_rot_id,
            title: "KONACHAN ROTATED NSFW".into(),
            kind: ItemKind::Image,
            source: ItemSource::Konachan,
            rating: ContentRating::Nsfw,
            width: 3840,
            height: 2160,
            tags: vec![],
            category: Some("anime".into()),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.56,
        });
        sources_by_id.insert(
            ex_rot_id,
            LibrarySource {
                target: ex_rot_url.clone(),
                local_image: None,
                cached_object_path: Some(ex_rot_master.clone()),
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: Some(("konachan:rot_nsfw_77".into(), ex_rot_url)),
                fallback_variant: 2,
            },
        );
        non_sfw_ledger.record_items(&s.items, &sources_by_id, &env);
        s.items.retain(|it| it.id != ex_rot_id);
        sources_by_id.remove(&ex_rot_id);
        item_idx_by_id = rebuild_item_index_map(&s.items);
        refresh_saved_items_with_ledger(
            &mut s,
            &mut sources_by_id,
            &dummy_cfg,
            &env,
            None,
            Some(&non_sfw_ledger),
        );
        assert!(
            s.saved_items.iter().any(|sv| sv.rating == ContentRating::Nsfw),
            "rotated Konachan NSFW file should appear in saved_items while NSFW purity is active"
        );
        let mut extra_worker = ExtraSourcesWorker::spawn_with_wake(ExtraSourceConfig::default(), None);
        let purged_down = s.set_content_purity(ContentPurity::Sfw);
        let _ = apply_purity_step_down_purge(
            &purged_down,
            false,
            ContentPurity::Sfw,
            &mut s,
            &mut sources_by_id,
            &mut item_idx_by_id,
            &mut pres,
            &mut thumb_pipe,
            &mut wh_worker,
            &mut wh_loaded_sig,
            &mut extra_worker,
            &apply_worker,
            &mut ipc_busy_since,
            &mut in_flight_apply_asset,
            &mut in_flight_apply_sig,
            &mut master_resolver,
            &mut preview_engine,
            &mut non_sfw_ledger,
            &cache_root,
            &env,
            &mut preview_dirty,
        );
        assert!(
            !ex_rot_master.exists(),
            "stepping down NSFW -> SFW must delete rotated-out extra-source NSFW master on disk"
        );
        assert!(
            s.saved_items.iter().all(|sv| sv.rating == ContentRating::Sfw),
            "stepping down NSFW -> SFW must leave zero non-SFW entries in saved_items"
        );

        // 5. Cold-start relaunch test (Mistral R2 P1-1):
        //    Persist an NSFW Wallhaven file to `non_sfw_ratings.json` in Session 1, then simulate
        //    a fresh cold-start Session 2 at safe-by-default `ContentPurity::Sfw` with empty
        //    `state.items` & `sources_by_id` and call `refresh_saved_items` (no warm ledger).
        //    The persisted NSFW file MUST NOT appear in `saved_items`!
        let cold_wh_id = asset_id_from_key("wh:cold_start_nsfw_99");
        let cold_wh_url = "https://w.wallhaven.cc/full/co/wallhaven-cold99.jpg".to_string();
        let cold_wh_master = wallhaven_master_cache_path("cold99", &cold_wh_url, &env);
        fs::create_dir_all(cold_wh_master.parent().unwrap()).expect("mkdir wallhaven cold");
        fs::write(&cold_wh_master, b"cold-start-nsfw-payload").expect("seed cold nsfw");
        let cold_sfw_master = cache_root.join("resolved").join("safe-dawn-0123456789abcdef.jpg");
        fs::create_dir_all(cold_sfw_master.parent().unwrap()).expect("mkdir resolved cold");
        fs::write(&cold_sfw_master, b"cold-start-sfw-payload").expect("seed cold sfw");

        let mut session1_ledger = NonSfwLedger::default();
        let cold_item = LibraryItem {
            id: cold_wh_id,
            title: "WH COLD NSFW".into(),
            kind: ItemKind::Image,
            source: ItemSource::Wallhaven,
            rating: ContentRating::Nsfw,
            width: 3840,
            height: 2160,
            tags: vec![],
            category: Some("general".into()),
            luma: None,
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.56,
        };
        let mut session1_sources = HashMap::new();
        session1_sources.insert(
            cold_wh_id,
            LibrarySource {
                target: cold_wh_url.clone(),
                local_image: None,
                cached_object_path: Some(cold_wh_master.clone()),
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: Some(("cold99".into(), cold_wh_url)),
                extra_source_item: None,
                fallback_variant: 0,
            },
        );
        session1_ledger.record_items(&[cold_item], &session1_sources, &env);
        assert!(
            NonSfwLedger::ledger_path(&cache_root).is_file(),
            "non_sfw_ratings.json must be persisted atomically on disk"
        );

        // Cold-start Session 2: fresh GuiState (SFW), empty sources, calling `refresh_saved_items`.
        let mut s2 = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        assert_eq!(s2.content_purity, ContentPurity::Sfw);
        let mut s2_sources: HashMap<AssetId, LibrarySource> = HashMap::new();
        refresh_saved_items(&mut s2, &mut s2_sources, &dummy_cfg, &env, None);
        assert!(
            !s2.saved_items.iter().any(|sv| norm_path_key(Path::new(&sv.path)) == norm_path_key(&cold_wh_master)),
            "cold-start SFW scan must never surface persisted NSFW Wallhaven cache file"
        );
        assert!(
            s2.saved_items.iter().any(|sv| norm_path_key(Path::new(&sv.path)) == norm_path_key(&cold_sfw_master)),
            "cold-start SFW scan must still surface valid SFW GALLERY files"
        );

        // 5b. Corrupt `non_sfw_ratings.json` must fail closed on community caches at SFW purity.
        fs::write(NonSfwLedger::ledger_path(&cache_root), b"{not valid json").expect("corrupt ledger");
        let mut s3 = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut s3_sources: HashMap<AssetId, LibrarySource> = HashMap::new();
        refresh_saved_items(&mut s3, &mut s3_sources, &dummy_cfg, &env, None);
        assert!(
            !s3.saved_items.iter().any(|sv| sv.source == ItemSource::Wallhaven),
            "corrupt non_sfw_ratings.json must fail closed on Wallhaven cache at SFW"
        );
        assert!(
            s3.saved_items.iter().any(|sv| sv.source == ItemSource::Curated),
            "corrupt non_sfw_ratings.json must still permit curated GALLERY files"
        );

        // 5c. Recording a new non-SFW item during a corrupt-ledger session must NEVER overwrite
        //     the corrupt file with partial JSON; a subsequent cold restart must still fail closed
        //     and keep older unrated Wallhaven files hidden at SFW purity.
        let mut corrupt_session_ledger = NonSfwLedger::load_from_cache_root(&cache_root);
        assert!(corrupt_session_ledger.corrupt_fail_closed);
        let new_wh_id: AssetId = 0xDEAD_BEEF_CAFE_0001;
        let new_wh_master = cache_root.join("wallhaven").join("wh_new_nsfw_99.jpg");
        fs::write(&new_wh_master, b"new-nsfw-wallhaven-bytes").expect("write new nsfw wallhaven file");
        corrupt_session_ledger.record_locked_saved_file(
            new_wh_id,
            ItemSource::Wallhaven,
            ContentRating::Nsfw,
            &new_wh_master,
            &cache_root,
        );
        let reloaded_after_write = NonSfwLedger::load_from_cache_root(&cache_root);
        assert!(
            reloaded_after_write.corrupt_fail_closed,
            "corrupt ledger state must survive recording a new non-SFW item and restarting"
        );
        let mut s4 = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut s4_sources: HashMap<AssetId, LibrarySource> = HashMap::new();
        refresh_saved_items(&mut s4, &mut s4_sources, &dummy_cfg, &env, None);
        assert!(
            !s4.saved_items.iter().any(|sv| sv.source == ItemSource::Wallhaven),
            "restarted SFW session after recording a new item must still fail closed on old unrated Wallhaven files"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn v240_mt28_access_error_retains_ledger_entry_fail_closed() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt28_access_err_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let cache_root = tmp.join("cache");
        let wh_dir = cache_root.join("wallhaven");
        fs::create_dir_all(&wh_dir).expect("mkdir wallhaven");
        let nsfw_file = wh_dir.join("locked_nsfw.png");
        fs::write(&nsfw_file, b"nsfw-bytes").expect("write nsfw file");

        let cache_canon = fs::canonicalize(&cache_root).expect("canon cache_root");
        // Remove search/execute permission on parent dir so `canonicalize` / `symlink_metadata`
        // fails with `PermissionDenied` (NOT `NotFound`).
        fs::set_permissions(&wh_dir, fs::Permissions::from_mode(0o000)).expect("chmod 000");

        let removed = remove_cache_bounded_file(&nsfw_file, &cache_canon);
        let confirmed_absent = is_confirmed_not_found(&nsfw_file);

        // Restore permissions before assertions so cleanup always succeeds even on failure.
        let _ = fs::set_permissions(&wh_dir, fs::Permissions::from_mode(0o700));

        assert!(
            !removed,
            "PermissionDenied during canonicalize/stat must fail closed (return false)"
        );
        assert!(
            !confirmed_absent,
            "PermissionDenied must never be treated as ErrorKind::NotFound"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn v240_mt10_delete_purged_source_disk_files_strictly_bounded_to_cache_root() {
        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt10_cache_bound_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let cache_root = tmp.join("cache");
        let outside_dir = tmp.join("outside");
        fs::create_dir_all(cache_root.join("wallhaven")).expect("mkdir cache wallhaven");
        fs::create_dir_all(cache_root.join("thumbs")).expect("mkdir cache thumbs");
        fs::create_dir_all(&outside_dir).expect("mkdir outside");

        let mut env = AppEnv::from_system();
        env.os_tag = 2;
        env.local_appdata = tmp.join("local_app").to_string_lossy().into_owned();
        env.appdata = tmp.join("roaming_app").to_string_lossy().into_owned();
        env.home = tmp.join("home").to_string_lossy().into_owned();

        let inside_obj = cache_root.join("wallhaven").join("inside_obj.png");
        let outside_victim = outside_dir.join("victim.png");
        let traversal_path = cache_root
            .join("wallhaven")
            .join("..")
            .join("..")
            .join("outside")
            .join("victim.png");
        fs::write(&inside_obj, b"inside").expect("write inside");
        fs::write(&outside_victim, b"precious").expect("write outside");

        let mk_src = |cached: PathBuf| LibrarySource {
            target: "https://w.wallhaven.cc/full/ab/wallhaven-ab1234.png".into(),
            local_image: None,
            cached_object_path: Some(cached),
            thumb_url: None,
            catalog_v1: None,
            catalog_v2: None,
            wallhaven_item: Some((
                "ab1234".into(),
                "https://w.wallhaven.cc/full/ab/wallhaven-ab1234.png".into(),
            )),
            extra_source_item: None,
            fallback_variant: 0,
        };
        let src_outside = mk_src(outside_victim.clone());
        delete_purged_source_disk_files(&src_outside, &cache_root, &env);
        assert!(
            outside_victim.is_file(),
            "delete_purged_source_disk_files must NEVER delete files outside canonical cache_root"
        );

        let src_traversal = mk_src(traversal_path);
        delete_purged_source_disk_files(&src_traversal, &cache_root, &env);
        assert!(
            outside_victim.is_file(),
            "path traversal via cached_object_path must NEVER delete outside files"
        );

        let src_inside = mk_src(inside_obj.clone());
        delete_purged_source_disk_files(&src_inside, &cache_root, &env);
        assert!(
            !inside_obj.exists(),
            "cached_object_path inside canonical cache_root must be deleted on purge"
        );
        assert!(outside_victim.is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn v240_mt10_split_cover_uv_alignment_and_studio_chrome_hover() {
        // 16:9 photo preview (1920x1080) inside 16:10 viewport (1280x800):
        // visible horizontal UV fraction = (16/10) / (16/9) = 0.90.
        let uv_left = studio_preview::map_viewport_split_to_cover_uv(0.12, 1920, 1080, 1280.0, 800.0);
        assert!((uv_left - 0.158).abs() < 0.002, "got {uv_left}");
        let uv_mid = studio_preview::map_viewport_split_to_cover_uv(0.50, 1920, 1080, 1280.0, 800.0);
        assert!((uv_mid - 0.50).abs() < 1e-4, "got {uv_mid}");
        let uv_right = studio_preview::map_viewport_split_to_cover_uv(0.88, 1920, 1080, 1280.0, 800.0);
        assert!((uv_right - 0.842).abs() < 0.002, "got {uv_right}");
        // Same-aspect or portrait image: no horizontal crop -> 1:1 passthrough.
        assert!((studio_preview::map_viewport_split_to_cover_uv(0.12, 1280, 800, 1280.0, 800.0) - 0.12).abs() < 1e-4);
        assert!((studio_preview::map_viewport_split_to_cover_uv(0.12, 1080, 1920, 1280.0, 800.0) - 0.12).abs() < 1e-4);

        // Studio FX & Depth AI controls must register chrome hover feedback.
        let studio_actions = [
            HitAction::SetFxMode(bp_ui::views::FX_RESET_SENTINEL),
            HitAction::SetFxCategory(1),
            HitAction::SelectStudioFx(16),
            HitAction::ToggleSplit,
            HitAction::DragSplitWipe,
            HitAction::select_live_fx(25),
            HitAction::ToggleDepthAi,
            HitAction::InstallDepthModel,
        ];
        for action in studio_actions {
            let hits = [HitRegion { action, x: 10.0, y: 10.0, w: 60.0, h: 24.0 }];
            assert_eq!(
                hover_chrome_hit(&hits, 30.0, 20.0),
                Some(action),
                "Studio control {action:?} must register chrome hover"
            );
        }
    }

    #[test]
    fn v240_mt10_depth_ai_toggle_honest_feedback_on_shader_vs_photo() {
        let mut pres = Presenter::new_headless(320, 180, 1.0).expect("headless presenter");
        let mut resolver = MasterResolver::spawn();
        let mut engine = StudioPreviewEngine::new(cfg!(windows));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.depth_model_state = bp_ui::state::DepthModelUiState::Ready;

        // Default item 0 ("AURORA") is a Shader -> Depth AI must refuse enabling with clear message.
        assert!(state.selected_item_is_shader());
        handle_toggle_depth_ai(&mut state, &mut resolver, &mut engine, &mut pres);
        assert!(!state.depth_ai_enabled);
        assert!(state.status_is_visible());
        assert!(state.status.contains("PHOTO"));

        // Switch to a Photo item ("MIST FIELD") -> Depth AI toggles ON then OFF cleanly with feedback.
        let photo_id = state
            .items
            .iter()
            .find(|it| it.kind == ItemKind::Image)
            .expect("photo item")
            .id;
        state.select_asset(photo_id);
        assert!(!state.selected_item_is_shader());

        handle_toggle_depth_ai(&mut state, &mut resolver, &mut engine, &mut pres);
        assert!(state.depth_ai_enabled);
        assert!(state.status.contains("ON"));

        handle_toggle_depth_ai(&mut state, &mut resolver, &mut engine, &mut pres);
        assert!(!state.depth_ai_enabled);
        assert!(state.status.contains("OFF"));
    }

    #[test]
    fn v240_mt11_purge_stale_space_feed_cache_bounded_and_fx_slider_guards() {
        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt11_space_cache_bound_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let cache_root = tmp.join("cache");
        let extra_dir = cache_root.join("extra_sources");
        fs::create_dir_all(&extra_dir).unwrap();

        let legacy_file = extra_dir.join("space_feeds_old_001.jpg");
        let rejected_v2 = extra_dir.join("space_feeds_v2_esawebb-ann2401a.jpg");
        let valid_v2 = extra_dir.join("space_feeds_v2_esawebb-potm2412a.jpg");
        let unrelated = extra_dir.join("wallhaven_keep.png");
        fs::write(&legacy_file, b"legacy").unwrap();
        fs::write(&rejected_v2, b"rejected").unwrap();
        fs::write(&valid_v2, b"valid").unwrap();
        fs::write(&unrelated, b"keep").unwrap();

        purge_stale_space_feed_cache(&cache_root);
        assert!(!legacy_file.exists(), "legacy space_feeds_* must be purged");
        assert!(!rejected_v2.exists(), "rejected v2 observatory ID must be purged");
        assert!(valid_v2.is_file(), "valid v2 space feed master must be preserved");
        assert!(unrelated.is_file(), "unrelated cache files must be preserved");

        // Non-existent cache_root must fail closed cleanly without panicking.
        purge_stale_space_feed_cache(&tmp.join("does_not_exist_root"));

        // normalize_ui_bayer constrains config/hit values strictly to {2, 4, 8} (default 4).
        assert_eq!(normalize_ui_bayer(2), 2);
        assert_eq!(normalize_ui_bayer(4), 4);
        assert_eq!(normalize_ui_bayer(8), 8);
        assert_eq!(normalize_ui_bayer(3), 4);
        assert_eq!(normalize_ui_bayer(6), 4);
        assert_eq!(normalize_ui_bayer(0), 4);

        // core_fx_to_ui_mode must not alias BrailleLed/BlueNoiseDither/PixelArt onto Ascii/Dither/Quantize.
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::Ascii), FxMode::Ascii);
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::BayerDither), FxMode::Dither);
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::RetroQuantize), FxMode::Quantize);
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::BrailleLed), FxMode::Clean);
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::BlueNoiseDither), FxMode::Clean);
        assert_eq!(core_fx_to_ui_mode(CoreFxMode::PixelArt), FxMode::Clean);

        // handle_slider_drag must ignore NaN/Inf inputs and clamp finite drags strictly within bounds.
        let mut s = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let mut det = bp_ui::DetentTracker::default();
        let host = bp_host::MockHost::default();
        for drag in [
            ActiveDrag::Scale,
            ActiveDrag::Density,
            ActiveDrag::Speed,
            ActiveDrag::Grain,
            ActiveDrag::FxMotion,
            ActiveDrag::FxParam(0),
            ActiveDrag::FxParam(1),
            ActiveDrag::FxParam(2),
            ActiveDrag::SplitWipe,
        ] {
            s.active_drag = drag;
            handle_slider_drag(&mut s, &mut det, 100.0, 200.0, f32::NAN, false, &host);
            handle_slider_drag(&mut s, &mut det, 100.0, 200.0, f32::INFINITY, false, &host);
            handle_slider_drag(&mut s, &mut det, 100.0, 0.0, f32::NEG_INFINITY, false, &host);
            assert!(s.fx_scale.is_finite() && (0.25..=2.0).contains(&s.fx_scale));
            assert!(s.fx_density.is_finite() && (16.0..=128.0).contains(&s.fx_density));
            assert!(s.fx_speed.is_finite() && (0.25..=2.0).contains(&s.fx_speed));
            assert!(s.fx_grain.is_finite() && (0.0..=40.0).contains(&s.fx_grain));
            assert!(s.fx_state.motion.is_finite() && (0.0..=1.0).contains(&s.fx_state.motion));
            assert!(s.fx_state.param_a.is_finite() && (0.0..=1.0).contains(&s.fx_state.param_a));
            assert!(s.fx_state.param_b.is_finite() && (0.0..=1.0).contains(&s.fx_state.param_b));
            assert!(s.fx_state.param_c.is_finite() && (0.0..=1.0).contains(&s.fx_state.param_c));
            assert!(s.split_pos.is_finite() && (0.05..=0.95).contains(&s.split_pos));
        }

        // Studio FX slider, chip scroll, and FX search controls must register chrome hover.
        for action in [
            HitAction::DragScale,
            HitAction::DragDensity,
            HitAction::DragSpeed,
            HitAction::DragGrain,
            HitAction::DragFxMotion,
            HitAction::DragFxParam(0),
            HitAction::DragFxParam(1),
            HitAction::DragFxParam(2),
            HitAction::DragFxChipScroll,
            HitAction::FocusFxSearch,
            HitAction::ClearFxSearch,
        ] {
            let hits = [HitRegion { action, x: 10.0, y: 10.0, w: 60.0, h: 20.0 }];
            assert_eq!(hover_chrome_hit(&hits, 30.0, 18.0), Some(action));
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn v240_mt27_final_g6_regressions() {
        let tmp = std::env::temp_dir().join(format!(
            "rastra_mt27_g6_reg_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let env = AppEnv {
            os_tag: if cfg!(windows) { 2 } else { 1 },
            home: tmp.to_string_lossy().into_owned(),
            appdata: tmp.join("appdata").to_string_lossy().into_owned(),
            local_appdata: tmp.join("localappdata").to_string_lossy().into_owned(),
            system_root: String::new(),
        };
        let cache_root = PathBuf::from(env.catalog_cache_dir());
        let wh_dir = cache_root.join("wallhaven");
        fs::create_dir_all(&wh_dir).unwrap();

        // 1. G6-02: If file deletion fails (e.g. locked on Windows), purge_matching must retain
        //    the NonSfwLedger entry so refresh_saved_items_with_ledger stays fail-closed at SFW.
        let locked_id = asset_id_from_key("wh:locked_nsfw_27");
        let locked_url = "https://w.wallhaven.cc/full/lo/wallhaven-locked27.jpg".to_string();
        let locked_master = wallhaven_master_cache_path("locked27", &locked_url, &env);
        fs::write(&locked_master, b"locked-nsfw-bytes").unwrap();
        let mut ledger = NonSfwLedger::default();
        ledger.by_id.insert(
            locked_id,
            NonSfwRecord {
                source: ItemSource::Wallhaven,
                rating: ContentRating::Nsfw,
                thumb_url: None,
                wallhaven_item: Some(("locked27".into(), locked_url)),
                extra_source_item: None,
                cached_object_paths: vec![locked_master.clone()],
                master_disk_path: Some(locked_master.clone()),
            },
        );
        ledger.persist_to_cache_root(&cache_root);

        let purged = ledger.purge_matching(|rec| rec.rating == ContentRating::Nsfw, |_| false, &cache_root);
        assert_eq!(purged.len(), 1);
        assert!(
            ledger.by_id.contains_key(&locked_id),
            "failed deletion must retain record in NonSfwLedger fail-closed"
        );
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        let mut sources = HashMap::new();
        let dummy_cfg = WallpaperConfig::default();
        refresh_saved_items_with_ledger(&mut s, &mut sources, &dummy_cfg, &env, None, Some(&ledger));
        assert!(
            !s.saved_items
                .iter()
                .any(|sv| norm_path_key(Path::new(&sv.path)) == norm_path_key(&locked_master)),
            "locked NSFW file must remain hidden at SFW purity"
        );

        // 2. G6-03: prune_to_budget bounds non-disk browsing entries while keeping disk-backed records.
        for i in 0..(MAX_NON_SFW_LEDGER_ENTRIES + 64) {
            ledger.by_id.insert(
                0xA000_0000 + i as u64,
                NonSfwRecord {
                    source: ItemSource::Wallhaven,
                    rating: ContentRating::Sketchy,
                    thumb_url: None,
                    wallhaven_item: None,
                    extra_source_item: None,
                    cached_object_paths: Vec::new(),
                    master_disk_path: None,
                },
            );
        }
        let pruned = ledger.prune_to_budget(&HashSet::new());
        assert!(pruned);
        assert!(ledger.by_id.len() <= MAX_NON_SFW_LEDGER_ENTRIES);
        assert!(
            ledger.by_id.contains_key(&locked_id),
            "disk-backed NonSfwRecord must never be evicted by budget pruning"
        );

        // 3. G6-04: ApplySignature must detect FX, speed, depth AI, render scale, and fps changes.
        let mut gs = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        let base_fx = PersistedFxConfig::default();
        let aid = asset_id_from_key("shader:aurora");
        let sig0 = current_apply_signature(&gs, aid, &base_fx, true);
        gs.fx_speed = 1.5;
        assert_ne!(sig0, current_apply_signature(&gs, aid, &base_fx, true));
        gs.fx_speed = 1.0;
        gs.depth_ai_enabled = true;
        assert_ne!(sig0, current_apply_signature(&gs, aid, &base_fx, true));
        gs.depth_ai_enabled = false;
        gs.render_scale = 0.75;
        assert_ne!(sig0, current_apply_signature(&gs, aid, &base_fx, true));
        gs.render_scale = 1.0;
        gs.fps_limit = 30;
        assert_ne!(sig0, current_apply_signature(&gs, aid, &base_fx, true));
        gs.fps_limit = 60;
        gs.fx_state.param_a = 0.9;
        assert_ne!(sig0, current_apply_signature(&gs, aid, &base_fx, true));

        let _ = fs::remove_dir_all(&tmp);
    }
}
