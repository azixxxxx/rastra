//! Live & headless `clay.h` (`bp-ui`) Studio Control Center wired to `bp-core`, `bp-catalog`,
//! `bp-importers`, and `bp-host` ABI v3.1 (`ADR-0006`, `ADR-0008`, `ADR-0009`, `docs/DESIGN.md`).

mod apply_worker;
mod master_resolver;
mod studio_preview;
mod thumb_cache;
mod thumb_worker;
mod wallhaven_worker;

pub use crate::catalog_runtime::HostHttpFetcher;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bp_catalog::Entry;
use bp_catalog::connectors::wallhaven::Category as WhCategory;
use bp_catalog::index::index_v2::{CatalogTier, V2Details, V2Manifest};
use bp_core::binary::{MAX_JSON_FILE_BYTES, ascii_lower, read_file_capped};
use bp_core::config::{
    PersistedFxConfig, ScaleMode, WallpaperConfig, load_config_checked, save_config_checked,
};
use bp_core::effects::{FxConfig, FxMode as CoreFxMode, FxPalette as CoreFxPalette};
use bp_core::ipc::IpcRequest;
use bp_core::project::{WallpaperType, scan_directory};
use bp_core::shader::builtin_shader_metas;
use bp_host::{BP_CAP_IPC_NATIVE, WallpaperHost, has_cap};
use bp_ui::clay::{ExtendedHitAction, HitAction, HitRegion};
use bp_ui::ffi::*;
use bp_ui::motion::OPTICAL_FADE_LQIP_SEC;
use bp_ui::state::{
    ALL_FX_PALETTES, ActiveDrag, AspectFilter, FilterTab, FitMode, FxMode, FxPalette, GuiState,
    GuiView, ItemKind, ItemSource, KindFilter, LibraryItem, MonitorSpec, ResolutionFilter,
    StudioFxId, WallhavenCategory,
};
use bp_ui::theme::{ALL_THEMES, ThemeId};
use bp_ui::virtual_grid::{AssetId, VisibleWindow, asset_id_from_key};
use bp_ui::{DetentTracker, Presenter, UiContext};

use apply_worker::{ApplyJob, ApplyTargetSource, ApplyWorker};
use master_resolver::{MasterResolver, MasterSource, core_depth_status_to_ui};
use studio_preview::{
    ShaderThumbBaker, StudioPreviewEngine, bake_shader_thumb_file, build_studio_fx_v2,
    core_mode_to_live_fx_id, core_mode_to_studio_fx_id, legacy_ui_mode_to_studio_fx_id,
    live_fx_id_to_core_mode, shader_thumb_path, studio_fx_id_to_core_mode,
};
use thumb_cache::GpuThumbLru;
use thumb_worker::{ThumbJob, ThumbV2DetailRef, ThumbWorker};
use wallhaven_worker::{VerifiedWallhavenCard, WallhavenWorker};

use crate::catalog_runtime::{
    builtin_shader_tags, load_catalog, resolve_v2_detail, resolve_wallhaven_api_key,
    v2_entry_color_u32,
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

fn core_fx_to_ui_mode(m: CoreFxMode) -> FxMode {
    match m {
        CoreFxMode::None => FxMode::Clean,
        CoreFxMode::Ascii | CoreFxMode::BrailleLed => FxMode::Ascii,
        CoreFxMode::Halftone => FxMode::Halftone,
        CoreFxMode::BayerDither | CoreFxMode::BlueNoiseDither => FxMode::Dither,
        CoreFxMode::RetroQuantize | CoreFxMode::PixelArt => FxMode::Quantize,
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
    shard_cache: HashMap<u16, Arc<V2Details>>,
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
    src: &mut LibrarySource,
    v2_ctx: &mut Option<CatalogV2Context>,
    allow_network: bool,
) -> ThumbJob {
    let mut v2_detail = None;
    if src.thumb_url.is_none()
        && let Some(v2_ref) = &src.catalog_v2
        && let Some(ctx) = v2_ctx.as_mut()
    {
        match resolve_v2_detail(
            &ctx.bucket_root,
            ctx.local_v2_dir.as_deref(),
            &ctx.manifest,
            v2_ref.shard_id,
            v2_ref.detail_index,
            &mut ctx.shard_cache,
            None,
        ) {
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
        local_image: src.local_image.clone(),
        cached_object_path: src.cached_object_path.clone(),
        thumb_url: src.thumb_url.clone(),
        v2_detail,
        fallback_variant: src.fallback_variant,
        allow_network,
    }
}

struct ThumbPipeline {
    lru: GpuThumbLru,
    worker: ThumbWorker,
}

impl ThumbPipeline {
    fn new(cache_root: PathBuf) -> Self {
        Self {
            lru: GpuThumbLru::with_default_budget(),
            worker: ThumbWorker::spawn(cache_root),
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
        if window.is_empty() {
            return 0;
        }
        let prio_ids = window.thumbnail_priority_ids();
        let pinned: HashSet<AssetId> = prio_ids.iter().copied().collect();
        self.lru.touch_visible(&prio_ids);

        // 1. Non-blocking drain of bounded 2-frame ready RGBA channel; drop stale frames.
        for ready in self.worker.drain_ready(window.generation) {
            if !pinned.contains(&ready.asset_id) {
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
            }
            match pres.upload_image(plan.slot, &ready.rgba, ready.width, ready.height) {
                Ok(()) => {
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
                continue;
            }
            if let Some(src) = sources_by_id.get_mut(&aid) {
                jobs.push(prepare_visible_thumb_job(
                    aid,
                    window.generation,
                    src,
                    v2_ctx,
                    allow_network,
                ));
            }
        }
        if !jobs.is_empty() {
            self.worker.schedule(window.generation, jobs);
        }
        resident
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
    state.fx_palette = match core_fx.palette {
        CoreFxPalette::OneBit => FxPalette::OneBit,
        CoreFxPalette::GameBoy => FxPalette::GameBoy,
        CoreFxPalette::Cga => FxPalette::Cga,
        CoreFxPalette::Pico8 => FxPalette::Pico8,
        _ => FxPalette::Orig,
    };
    state.fx_bayer = core_fx.bayer_size.clamp(2, 8) as u8;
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
        16.0
    };
    state.split_enabled = core_fx.split_enabled;
    state.split_pos = core_fx.split_pos.clamp(0.05, 0.95);
    state.fit_mode = scale_mode_to_ui_fit(cfg.scale_mode);
    state.render_scale = clamp_render_scale(cfg.render_scale);
    state.fps_limit = clamp_fps(cfg.fps_limit) as u32;
    state.pause_fullscreen = cfg.pause_on_fullscreen;
    state.pause_battery = cfg.pause_on_battery;

    // Populate real detected monitors from ABI v3 host.
    let detected = host.list_monitors();
    if !detected.is_empty() {
        state.monitors = detected
            .iter()
            .enumerate()
            .map(|(i, m)| MonitorSpec {
                id: if m.display_id.is_empty() {
                    format!("d{}", i + 1)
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
            .collect();
    }
    state.target_display = if cfg.display_id.is_empty() || cfg.display_id == "all" {
        state
            .monitors
            .first()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| "all".to_string())
    } else {
        cfg.display_id.clone()
    };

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
                let title = entry
                    .title
                    .chars()
                    .take(20)
                    .collect::<String>()
                    .to_ascii_uppercase();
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
            })
        }
        CatalogTier::V1(index) => {
            for entry in &index.entries {
                let kind = if entry.kind == "video" {
                    ItemKind::Video
                } else {
                    ItemKind::Image
                };
                let title = entry
                    .title
                    .chars()
                    .take(20)
                    .collect::<String>()
                    .to_ascii_uppercase();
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

    (state, sources, v2_ctx, tier_name)
}

fn sync_daemon_telemetry(socket_path: &str, host: &dyn WallpaperHost, state: &mut GuiState) {
    if !has_cap(host.host_caps(), BP_CAP_IPC_NATIVE) {
        state.daemon_running = false;
        return;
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
    state.daemon_running = st.ok;
    if st.ok
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&st.data_json)
    {
        if let Some(p) = v.get("paused").and_then(|b| b.as_bool()) {
            state.daemon_paused = p;
        }
        if let Some(f) = v.get("fps").and_then(|n| n.as_u64()) {
            state.fps_limit = clamp_fps(f as i32) as u32;
        }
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
            state.daemon_rss_mb = (rss as f32) / (1024.0 * 1024.0);
        }
        if let Some(us) = v
            .get("gpu_frame_us")
            .or_else(|| v.get("render_us"))
            .and_then(|n| n.as_u64())
        {
            state.daemon_gpu_ms = (us as f32) / 1000.0;
        }
    }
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

fn persist_gui_config(
    state: &GuiState,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
    target: Option<&str>,
    env: &AppEnv,
) {
    let cfg_path = env.config_path();
    let original = match load_config_checked(&cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rastra: GUI config read failed before save: {e}");
            return;
        }
    };
    let mut cfg = original.clone();
    if let Some(t) = target {
        cfg.active_id = t.to_string();
    }
    cfg.display_id = state.target_display.clone();
    cfg.scale_mode = ui_fit_to_scale_mode(state.fit_mode);
    cfg.fps_limit = clamp_fps(state.fps_limit as i32);
    cfg.render_scale = clamp_render_scale(state.render_scale);
    cfg.shader_speed = clamp_shader_speed(state.fx_speed);
    cfg.pause_on_fullscreen = state.pause_fullscreen;
    cfg.pause_on_battery = state.pause_battery;
    cfg.theme_id = state.theme_id.as_id().to_string();
    cfg.theme_auto_adapt = state.auto_adapt;
    let fx_cfg = build_effective_fx_config(state, base_fx, fx_touched);
    cfg.fx = PersistedFxConfig::from(&fx_cfg);
    if let Err(e) = save_config_checked(&cfg_path, &cfg, Some(&original)) {
        eprintln!("rastra: GUI config save failed: {e}");
    }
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
) {
    let Some(src) = sources_by_id.get(&asset_id) else {
        return;
    };
    let Some(&idx) = item_idx_by_id.get(&asset_id) else {
        return;
    };
    let title = state.items[idx].title.clone();
    let source = if let Some(entry) = &src.catalog_v1 {
        state.status = format!("DOWNLOADING {title}...");
        ApplyTargetSource::CatalogV1(entry.clone())
    } else if let Some(v2_ref) = &src.catalog_v2 {
        let Some(ctx) = v2_ctx else {
            state.status = "CATALOG V2 CONTEXT UNAVAILABLE".to_string();
            return;
        };
        state.status = format!("DOWNLOADING {title}...");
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
        state.set_status(format!("DOWNLOADING {title}..."));
        ApplyTargetSource::Wallhaven {
            id: id.clone(),
            master_url: master_url.clone(),
        }
    } else if let Some((id, master_url)) = &src.extra_source_item {
        state.set_status(format!("DOWNLOADING {title}..."));
        ApplyTargetSource::ExtraSource {
            id: id.clone(),
            master_url: master_url.clone(),
        }
    } else {
        state.set_status(format!("APPLYING {title}..."));
        ApplyTargetSource::Local(src.target.clone())
    };

    state.ipc_busy = true;
    let fx = build_studio_fx_v2(state, &base_cfg.fx, fx_touched);
    apply_worker.submit(ApplyJob {
        generation: 0,
        asset_id,
        title,
        source,
        display_id: state.target_display.clone(),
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
        .filter(|it| it.source == ItemSource::Wallhaven)
        .map(|it| it.id)
        .collect();
    for old_id in old_ids {
        sources_by_id.remove(&old_id);
    }
    state
        .items
        .retain(|it| it.source != ItemSource::Wallhaven);
    state.wallhaven_results_query = results_query;

    let mut used_ids: HashSet<AssetId> = state.items.iter().map(|it| it.id).collect();
    for card in cards {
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
    }
    *item_idx_by_id = rebuild_item_index_map(&state.items);
    if state.selected_idx >= state.items.len() {
        state.selected_idx = 0;
        state.selected_asset_id = state.items.first().map(|it| it.id);
    }
    state.mark_library_dirty();
    state.sync_layout();
}

fn wallhaven_query_signature(state: &GuiState) -> (bool, FilterTab, String, ResolutionFilter, AspectFilter, WallhavenCategory) {
    (
        state.wallhaven_enabled,
        state.filter,
        state.query.trim().to_string(),
        state.res_filter,
        state.aspect_filter,
        state.wallhaven_category,
    )
}

fn build_wallhaven_query_text(state: &GuiState) -> String {
    let mut parts = Vec::new();
    let trimmed = state.query.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    match state.res_filter {
        ResolutionFilter::Fhd1080p => parts.push("1080p".to_string()),
        ResolutionFilter::Qhd2k => parts.push("2k".to_string()),
        ResolutionFilter::Uhd4k => parts.push("4k".to_string()),
        ResolutionFilter::Any => {}
    }
    match state.aspect_filter {
        AspectFilter::Ratio16x9 => parts.push("16:9".to_string()),
        AspectFilter::Ratio16x10 => parts.push("16:10".to_string()),
        AspectFilter::Ratio21x9 => parts.push("21:9".to_string()),
        AspectFilter::Any => {}
    }
    parts.join(" ")
}

fn map_wh_category(cat: WallhavenCategory) -> WhCategory {
    match cat {
        WallhavenCategory::All => WhCategory::All,
        WallhavenCategory::General => WhCategory::General,
        WallhavenCategory::Anime => WhCategory::Anime,
        WallhavenCategory::People => WhCategory::People,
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
    let ratio = ((px - hit_x) / hit_w.max(1.0)).clamp(0.0, 1.0);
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
            state.fx_speed = detents.snap_speed(0.25 + ratio * 2.25, shift, &mut haptic);
        }
        ActiveDrag::Grain => {
            state.fx_grain = (ratio * 40.0).clamp(0.0, 40.0);
        }
        ActiveDrag::Crt => {
            state.fx_crt = ratio;
        }
        ActiveDrag::Chroma => {
            state.fx_chroma = ratio;
        }
        ActiveDrag::SplitWipe => {
            let v = detents.snap_split(
                (px / state.viewport_w.max(1.0)).clamp(0.05, 0.95),
                shift,
                &mut haptic,
            );
            state.split_pos = v;
            state.motion.split_pos.set_target(v, state.motion.reduced_motion);
        }
        ActiveDrag::None => {}
    }
}

fn import_dropped_or_picked_path(
    path_str: &str,
    state: &mut GuiState,
    sources_by_id: &mut HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &mut HashMap<AssetId, usize>,
    env: &AppEnv,
) {
    let p = Path::new(path_str);
    if !p.exists() {
        return;
    }
    let low = ascii_lower(path_str);
    let final_target = if low.ends_with(".fs")
        || low.ends_with(".glsl")
        || low.ends_with(".frag")
        || low.ends_with(".hex")
        || low.ends_with(".gpl")
    {
        let mut sink_out = Vec::new();
        let mut sink_err = Vec::new();
        let rc = import_single_file(path_str, None, env, &mut sink_out, &mut sink_err);
        if rc != 0 {
            state.status = format!("IMPORT ERR: {}", String::from_utf8_lossy(&sink_err).trim());
            return;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported");
        let wgsl_dest = PathBuf::from(env.imported_shaders_dir()).join(format!("{stem}.wgsl"));
        if wgsl_dest.exists() {
            wgsl_dest.to_string_lossy().into_owned()
        } else {
            state.status = String::from_utf8_lossy(&sink_out).trim().to_string();
            return;
        }
    } else {
        path_str.to_string()
    };

    let is_video = low.ends_with(".mp4")
        || low.ends_with(".mov")
        || low.ends_with(".webm")
        || low.ends_with(".mkv")
        || low.ends_with(".m4v");
    let kind = if is_video {
        ItemKind::Video
    } else if low.ends_with(".wgsl") || low.ends_with(".fs") || low.ends_with(".glsl") {
        ItemKind::Shader
    } else if low.ends_with(".pkg") || low.ends_with(".bp-scene.json") {
        ItemKind::Scene
    } else {
        ItemKind::Image
    };

    let (final_target, title, item_w, item_h, local_image, item_tags, ratio) = if is_video {
        let cfg_path = env.config_path();
        let original = match load_config_checked(&cfg_path) {
            Ok(c) => c,
            Err(e) => {
                state.set_status(format!("IMPORT ERR: {e}"));
                return;
            }
        };
        let mut next_cfg = original.clone();
        let video = match next_cfg.register_local_video_fast(p, None) {
            Ok(v) => v,
            Err(e) => {
                state.set_status(format!("IMPORT ERR: {e}"));
                return;
            }
        };
        if let Err(e) = save_config_checked(&cfg_path, &next_cfg, Some(&original)) {
            state.set_status(format!("IMPORT SAVE ERR: {e}"));
            return;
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
                Some(path_str.to_string())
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
        state.set_status(format!("IMPORTED {title}"));
        return;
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
    state.set_status(format!("IMPORTED {title}"));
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

    let cfg = load_and_prune_gui_config(env);
    let (mut state, mut sources_by_id, mut v2_ctx, catalog_tier) =
        build_gui_state_and_sources(ga, &cfg, host, env);
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    state.depth_model_state =
        core_depth_status_to_ui(&bp_core::depth_engine::model_status(&cache_root));
    let mut item_idx_by_id = rebuild_item_index_map(&state.items);
    let mut thumb_pipe = ThumbPipeline::new(cache_root.clone());
    let mut preview_engine = StudioPreviewEngine::new(env.is_windows());
    let mut fx_touched = false;

    if let Some(out_png) = &ga.headless_out {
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
            let target_count = win.cards.len();
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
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

    // Live interactive window mode (`rastra` / `rastra gui`).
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
    state.ui_scale = ws.clamp(1.0, 3.0);
    state.sync_layout();

    preview_engine.upload_initial_hero(
        &mut pres,
        &mut state,
        &sources_by_id,
        &cfg.fx,
        fx_touched,
        host,
        env,
    );
    sync_daemon_telemetry(&ga.socket_path, host, &mut state);

    let apply_worker = ApplyWorker::spawn();
    let mut master_resolver = MasterResolver::spawn();
    let mut wh_worker = WallhavenWorker::spawn(resolve_wallhaven_api_key(&cfg, env));
    let mut shader_baker = ShaderThumbBaker::spawn(cache_root.clone(), env.os_shader_tag());
    let mut last_wh_sig = wallhaven_query_signature(&state);
    let mut active_pinned_catalog_id: Option<String> = None;

    let mut detents = DetentTracker::default();
    let mut events = [BpUiEvent::default(); 64];
    let mut last_hits: Vec<HitRegion> = Vec::new();
    let mut last_window = VisibleWindow::default();
    let mut last_cursor: Option<(f32, f32)> = None;
    let mut scroll_hover_dirty = false;
    let mut active_slider_rect: (f32, f32) = (0.0, 1.0);
    let mut preview_dirty = true;
    let mut preview_animated = true;
    let start_t = Instant::now();
    let mut last_tick = start_t;
    let mut last_preview_tick = start_t - Duration::from_secs(1);
    let mut last_ipc_poll = start_t;
    let mut exit_code: u8 = 0;

    while !state.quit_requested {
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().clamp(0.001, 0.1);
        last_tick = now;

        // Per-frame live window size & DPI sync (`A01`/`A05`): maximize/restore never lags a frame.
        let (live_w, live_h, live_s) = pres.window_size();
        let next_w = live_w.max(640) as f32;
        let next_h = live_h.max(420) as f32;
        let next_s = live_s.clamp(1.0, 3.0);
        if (next_w - state.viewport_w).abs() > 0.5
            || (next_h - state.viewport_h).abs() > 0.5
            || (next_s - state.ui_scale).abs() > 0.01
        {
            state.viewport_w = next_w;
            state.viewport_h = next_h;
            state.ui_scale = next_s;
            state.sync_layout();
        }

        let n = pres.poll_events(&mut events);
        for ev in &events[..n] {
            let shift = (ev.mods & BP_MOD_SHIFT) != 0;
            let (px, py) = scale_event_point(ev.x, ev.y, state.ui_scale);
            match ev.ev_type {
                BP_EV_CLOSE => state.quit_requested = true,
                BP_EV_RESIZE => {
                    let (rw, rh, rs) = pres.window_size();
                    state.viewport_w = rw.max(640) as f32;
                    state.viewport_h = rh.max(420) as f32;
                    state.ui_scale = rs.clamp(1.0, 3.0);
                    state.sync_layout();
                }
                BP_EV_DROP_ENTER => state.set_drag_over(true),
                BP_EV_DROP_LEAVE => state.set_drag_over(false),
                BP_EV_DROP_FILES => {
                    state.set_drag_over(false);
                    while let Some(dropped) = pres.take_dropped_path() {
                        import_dropped_or_picked_path(
                            &dropped,
                            &mut state,
                            &mut sources_by_id,
                            &mut item_idx_by_id,
                            env,
                        );
                        preview_dirty = true;
                    }
                }
                BP_EV_SCROLL => {
                    let raw = (state.scroll_y - ev.dy * 24.0).max(0.0);
                    state.scroll_y = match state.view {
                        GuiView::Library => raw.min(state.masonry.max_scroll_y()),
                        GuiView::Studio => {
                            let max_studio = state.items.len().saturating_sub(5) as f32 * 30.0;
                            raw.min(max_studio)
                        }
                        GuiView::Displays => 0.0,
                    };
                    if last_cursor.is_some() {
                        scroll_hover_dirty = true;
                    }
                }
                BP_EV_KEY_DOWN => match ev.key_code {
                    BP_KEY_ESCAPE => state.handle_escape(),
                    BP_KEY_UP => {
                        state.selected_idx = state.selected_idx.saturating_sub(1);
                        state.selected_asset_id = state.items.get(state.selected_idx).map(|i| i.id);
                        preview_dirty = true;
                    }
                    BP_KEY_DOWN if state.selected_idx + 1 < state.items.len() => {
                        state.selected_idx += 1;
                        state.selected_asset_id = state.items.get(state.selected_idx).map(|i| i.id);
                        preview_dirty = true;
                    }
                    BP_KEY_BACKSP if state.view == GuiView::Library => {
                        if state.search_open {
                            state.pop_query_char();
                        } else if state.import_open {
                            state.import_path.pop();
                        }
                    }
                    BP_KEY_ENTER => {
                        // A05-10: Search Enter submits the search query and NEVER applies a wallpaper.
                        if state.view == GuiView::Library && state.search_open {
                            state.reset_scroll_and_hover();
                            state.mark_library_dirty();
                            state.sync_layout();
                            let q_trim = state.query.trim().to_string();
                            if state.wallhaven_enabled
                                && (!q_trim.is_empty() || state.filter == FilterTab::Wallhaven)
                            {
                                if state.wallhaven_results_query.as_deref() != Some(q_trim.as_str())
                                {
                                    replace_wallhaven_items(
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        Vec::new(),
                                        None,
                                    );
                                }
                                let q_text = build_wallhaven_query_text(&state);
                                let cat = map_wh_category(state.wallhaven_category);
                                wh_worker.schedule_with_raw(&q_text, &q_trim, cat, 1);
                                state.wallhaven_searching = true;
                            }
                        } else if state.view == GuiView::Library
                            && state.import_open
                            && !state.import_path.trim().is_empty()
                        {
                            let path_in = state.import_path.trim().to_string();
                            import_dropped_or_picked_path(
                                &path_in,
                                &mut state,
                                &mut sources_by_id,
                                &mut item_idx_by_id,
                                env,
                            );
                            state.import_open = false;
                            state.import_path.clear();
                            preview_dirty = true;
                        } else if let Some(aid) = state
                            .selected_asset_id
                            .or_else(|| state.items.get(state.selected_idx).map(|i| i.id))
                        {
                            submit_apply_async(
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
                            );
                        }
                    }
                    _ => {}
                },
                BP_EV_TEXT_INPUT => {
                    // A05-10: hidden Library inputs never capture keystrokes in Studio/Displays.
                    if state.view == GuiView::Library
                        && let Some(ch) = char::from_u32(ev.utf8_char)
                        && !ch.is_control()
                        && !(0xF700..=0xF8FF).contains(&ev.utf8_char)
                    {
                        if state.search_open {
                            state.push_query_char(ch);
                        } else if state.import_open {
                            state.import_path.push(ch);
                        }
                    }
                }
                BP_EV_MOUSE_MOVE => {
                    last_cursor = Some((px, py));
                    ui_ctx.set_pointer(px, py, state.active_drag != ActiveDrag::None);
                    if state.active_drag != ActiveDrag::None {
                        if state.active_drag != ActiveDrag::Speed {
                            fx_touched = true;
                        }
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
                        let hovered = hover_asset_from_hits(&last_hits, px, py, &state.items);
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
                    if let Some(h) = hit {
                        match h.action {
                            HitAction::TabLibrary => {
                                state.set_view(GuiView::Library);
                                state.sync_layout();
                            }
                            HitAction::TabStudio => {
                                state.set_view(GuiView::Studio);
                                preview_engine.invalidate();
                                preview_dirty = true;
                            }
                            HitAction::TabDisplays => state.set_view(GuiView::Displays),
                            HitAction::ThemeSwatch(i) => {
                                if let Some(&tid) = ALL_THEMES.get(i) {
                                    state.set_theme(tid);
                                    persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                                }
                            }
                            HitAction::SetAutoAdapt(on) => {
                                state.set_auto_adapt(on);
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::TogglePause => {
                                let next_p = !state.daemon_paused;
                                let resp = ipc_send_raw(
                                    &ga.socket_path,
                                    &IpcRequest {
                                        v: 1,
                                        id: 1,
                                        cmd: "pause".to_string(),
                                        paused: next_p,
                                        ..IpcRequest::default()
                                    },
                                    host,
                                );
                                if resp.ok {
                                    state.daemon_paused = next_p;
                                }
                            }
                            HitAction::Apply => {
                                if let Some(aid) = state
                                    .selected_asset_id
                                    .or_else(|| state.items.get(state.selected_idx).map(|i| i.id))
                                {
                                    submit_apply_async(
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
                                    );
                                }
                            }
                            HitAction::SelectAsset(aid) => {
                                state.select_asset(aid);
                                preview_dirty = true;
                            }
                            HitAction::ApplyAsset(aid) => {
                                if state.select_asset(aid).is_some() {
                                    preview_dirty = true;
                                    submit_apply_async(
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
                                    );
                                }
                            }
                            HitAction::OpenAssetStudio(aid) => {
                                if state.select_asset(aid).is_some() {
                                    state.set_view(GuiView::Studio);
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SelectItem(i) => {
                                if let Some(ext) = h.action.extended() {
                                    match ext {
                                        ExtendedHitAction::ToggleDepthAi => {
                                            state.toggle_depth_ai();
                                            if !state.depth_ai_enabled {
                                                if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
                                                    eprintln!("rastra: clear depth texture failed (code {rc})");
                                                }
                                                preview_engine.set_uploaded_depth(None);
                                            }
                                            preview_dirty = true;
                                        }
                                        ExtendedHitAction::InstallDepthModel => {
                                            if master_resolver.schedule_model_install(cache_root.clone()) {
                                                state.depth_model_state =
                                                    bp_ui::state::DepthModelUiState::Downloading(10);
                                                state.set_status("DOWNLOADING DEPTH AI MODEL...".to_string());
                                            }
                                        }
                                        _ => {
                                            state.apply_extended_action(ext);
                                            preview_dirty = true;
                                        }
                                    }
                                } else if let Some(it) = state.items.get(i) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(it.id);
                                    preview_dirty = true;
                                }
                            }
                            HitAction::ApplyItem(i) => {
                                if let Some(aid) = state.items.get(i).map(|it| it.id) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(aid);
                                    preview_dirty = true;
                                    submit_apply_async(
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
                                    );
                                }
                            }
                            HitAction::OpenItemStudio(i) => {
                                if let Some(it) = state.items.get(i) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(it.id);
                                    state.set_view(GuiView::Studio);
                                    preview_engine.invalidate();
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SetFxMode(code) => {
                                fx_touched = true;
                                state.fx_mode = match code {
                                    1 => FxMode::Ascii,
                                    2 => FxMode::Halftone,
                                    3 => FxMode::Dither,
                                    4 => FxMode::Quantize,
                                    _ => FxMode::Clean,
                                };
                                state.fx_state.selected_fx =
                                    legacy_ui_mode_to_studio_fx_id(state.fx_mode);
                                state.fx_state.matrix_rain = false;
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
                                    state.fx_palette = p;
                                    preview_dirty = true;
                                }
                            }
                            HitAction::SetFxBayer(sz) => {
                                fx_touched = true;
                                state.fx_bayer = sz;
                                preview_dirty = true;
                            }
                            HitAction::TogglePostCrt => {
                                fx_touched = true;
                                state.post_crt = !state.post_crt;
                                preview_dirty = true;
                            }
                            HitAction::TogglePostChroma => {
                                fx_touched = true;
                                state.post_chroma = !state.post_chroma;
                                preview_dirty = true;
                            }
                            HitAction::TogglePostGrain => {
                                fx_touched = true;
                                state.post_grain = !state.post_grain;
                                preview_dirty = true;
                            }
                            HitAction::ToggleSplit => {
                                fx_touched = true;
                                state.split_enabled = !state.split_enabled;
                                preview_dirty = true;
                            }
                            HitAction::DragScale => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Scale;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragDensity => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Density;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragSpeed => {
                                state.active_drag = ActiveDrag::Speed;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragGrain => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Grain;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragCrt => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Crt;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragChroma => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Chroma;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(
                                    &mut state, &mut detents, h.x, h.w, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::DragSplitWipe => {
                                fx_touched = true;
                                let vw = state.viewport_w;
                                state.active_drag = ActiveDrag::SplitWipe;
                                active_slider_rect = (0.0, vw);
                                handle_slider_drag(
                                    &mut state, &mut detents, 0.0, vw, px, shift, host,
                                );
                                preview_dirty = true;
                            }
                            HitAction::SetFilter(fi) => {
                                state.set_filter(match fi {
                                    1 => FilterTab::Curated,
                                    2 => FilterTab::Wallhaven,
                                    3 => FilterTab::Shaders,
                                    _ => FilterTab::All,
                                });
                            }
                            HitAction::ToggleFilters => {
                                state.filters_open = !state.filters_open;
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
                                state.reset_filters();
                            }
                            HitAction::ToggleSearch => {
                                state.search_open = !state.search_open;
                                if state.search_open {
                                    state.import_open = false;
                                }
                            }
                            HitAction::FocusSearch => {
                                // A05-10: clicking an open Search input keeps it focused (never closes).
                                state.search_open = true;
                                state.import_open = false;
                            }
                            HitAction::FocusImport => {
                                state.import_open = true;
                                state.search_open = false;
                            }
                            HitAction::ToggleImport => {
                                if let Ok(picked) = host.open_file_dialog(
                                    Some("Import Wallpaper or Shader"),
                                    Some("png,jpg,jpeg,mp4,mov,webm,mkv,m4v,wgsl,fs,glsl,hex,gpl,pkg"),
                                ) {
                                    import_dropped_or_picked_path(
                                        &picked,
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        env,
                                    );
                                    preview_dirty = true;
                                } else {
                                    state.import_open = !state.import_open;
                                    if state.import_open {
                                        state.search_open = false;
                                    }
                                }
                            }
                            HitAction::SelectMonitor(idx) => {
                                if let Some(m) = state.monitors.get(idx) {
                                    state.target_display = m.id.clone();
                                    persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                                }
                            }
                            HitAction::TargetAll => {
                                state.target_display = "all".to_string();
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::SetFit(fi) => {
                                state.fit_mode = match fi {
                                    1 => FitMode::Fit,
                                    2 => FitMode::Stretch,
                                    _ => FitMode::Fill,
                                };
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::SetRenderScale(ri) => {
                                state.render_scale = match ri {
                                    0 => 0.50,
                                    2 => 1.00,
                                    _ => 0.75,
                                };
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::SetFps(fps) => {
                                state.fps_limit = clamp_fps(fps as i32) as u32;
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::TogglePauseFs => {
                                state.pause_fullscreen = !state.pause_fullscreen;
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                            HitAction::TogglePauseBat => {
                                state.pause_battery = !state.pause_battery;
                                persist_gui_config(&state, &cfg.fx, fx_touched, None, env);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Poll non-blocking background apply/download worker (`P1-08`).
        if let Some(outcome) = apply_worker.poll_latest() {
            state.ipc_busy = false;
            state.set_status(outcome.status);
            active_pinned_catalog_id = outcome.pinned_catalog_id;
            if outcome.ok {
                state.daemon_running = true;
                if let Some(applied_path) = outcome.applied_target.as_deref()
                    && Path::new(applied_path).is_file()
                    && let Some(src) = sources_by_id.get_mut(&outcome.asset_id)
                {
                    // Link downloaded 4K master back into Studio so switching to Studio is instant.
                    src.cached_object_path = Some(PathBuf::from(applied_path));
                    if state.view == GuiView::Studio
                        && state.selected_asset_id == Some(outcome.asset_id)
                    {
                        preview_engine.invalidate();
                        preview_dirty = true;
                    }
                }
                persist_gui_config(
                    &state,
                    &cfg.fx,
                    fx_touched,
                    outcome.applied_target.as_deref(),
                    env,
                );
            }
        }

        // Poll non-blocking 4K Studio MasterResolver, Tier-2 Depth Worker, and Depth Model installer.
        if let Some(master_out) = master_resolver.poll_master() {
            match master_out.result {
                Ok(decoded) => {
                    if let Some(src) = sources_by_id.get_mut(&master_out.asset_id) {
                        src.cached_object_path = Some(decoded.local_path);
                    }
                    if state.selected_asset_id == Some(master_out.asset_id) {
                        if preview_engine.install_resolved_master(
                            &mut pres,
                            master_out.asset_id,
                            &decoded.rgba,
                            decoded.width,
                            decoded.height,
                        ) {
                            preview_dirty = true;
                        }
                        if state.status == "LOADING HD..." {
                            state.dismiss_status();
                        }
                    }
                }
                Err(msg) if msg != "cancelled" => {
                    if state.status == "LOADING HD..." {
                        state.set_status(format!("HD ERR: {msg}"));
                    }
                }
                Err(_) => {}
            }
        }
        if let Some(depth_out) = master_resolver.poll_depth() {
            match depth_out.result {
                Ok((r8, dw, dh)) => {
                    if state.selected_asset_id == Some(depth_out.asset_id) {
                        if let Err(rc) = pres.upload_depth_r8(Some(&r8), dw, dh) {
                            eprintln!("rastra: upload_depth_r8 failed (code {rc})");
                        } else {
                            preview_engine.set_uploaded_depth(Some(depth_out.asset_id));
                            preview_dirty = true;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("rastra: depth map generation failed: {e}");
                }
            }
        }
        if let Some(install_out) = master_resolver.poll_model_install() {
            state.depth_model_state = install_out.ui_state;
            state.set_status(install_out.status_msg);
            if state.depth_model_state == bp_ui::state::DepthModelUiState::Ready {
                state.depth_ai_enabled = true;
                preview_dirty = true;
            }
        }

        // Schedule / cancel debounced live Wallhaven search on query, filter, or tab change.
        let cur_wh_sig = wallhaven_query_signature(&state);
        if cur_wh_sig != last_wh_sig {
            last_wh_sig = cur_wh_sig;
            let want_wallhaven = state.wallhaven_enabled
                && matches!(state.filter, FilterTab::Wallhaven | FilterTab::All)
                && (state.filter == FilterTab::Wallhaven || !state.query.trim().is_empty());
            if want_wallhaven {
                let raw_q = state.query.trim().to_string();
                if state.wallhaven_results_query.as_deref() != Some(raw_q.as_str()) {
                    replace_wallhaven_items(
                        &mut state,
                        &mut sources_by_id,
                        &mut item_idx_by_id,
                        Vec::new(),
                        None,
                    );
                }
                let q_text = build_wallhaven_query_text(&state);
                let cat = map_wh_category(state.wallhaven_category);
                wh_worker.schedule_with_raw(&q_text, &raw_q, cat, 1);
                state.wallhaven_searching = true;
            } else {
                wh_worker.cancel();
                state.wallhaven_searching = false;
                if !state.wallhaven_enabled {
                    replace_wallhaven_items(
                        &mut state,
                        &mut sources_by_id,
                        &mut item_idx_by_id,
                        Vec::new(),
                        None,
                    );
                }
            }
        }

        // Non-blocking drain of verified Wallhaven results.
        if let Some(update) = wh_worker.drain_latest() {
            state.wallhaven_searching = !update.done;
            state.set_status(update.status);
            replace_wallhaven_items(
                &mut state,
                &mut sources_by_id,
                &mut item_idx_by_id,
                update.items,
                Some(update.raw_query),
            );
        }

        // Live WYSIWYG Studio Preview: Shader/Image/Video -> 33-FX full-res GPU pass + MasterResolver + Depth AI.
        if state.view == GuiView::Studio {
            let sel_id = state
                .selected_asset_id
                .or_else(|| state.items.get(state.selected_idx).map(|i| i.id));
            if let Some(aid) = sel_id
                && let Some(src) = sources_by_id.get(&aid)
                && preview_engine.needs_remote_master(aid, src, env)
            {
                let master_src = if let Some(entry) = &src.catalog_v1 {
                    Some(MasterSource::CatalogV1(entry.clone()))
                } else if let Some(v2_ref) = &src.catalog_v2 {
                    v2_ctx.as_ref().map(|ctx| MasterSource::CatalogV2 {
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
                    })
                } else if let Some((id, url)) = &src.wallhaven_item {
                    Some(MasterSource::Wallhaven {
                        id: id.clone(),
                        master_url: url.clone(),
                    })
                } else if let Some((id, url)) = &src.extra_source_item {
                    Some(MasterSource::ExtraSource {
                        id: id.clone(),
                        master_url: url.clone(),
                    })
                } else {
                    None
                };
                if let Some(ms) = master_src
                    && master_resolver.schedule_master(aid, ms, env.clone())
                {
                    state.set_status("LOADING HD...".to_string());
                }
            } else {
                master_resolver.cancel_master();
                if state.status == "LOADING HD..." {
                    state.dismiss_status();
                }
            }

            if preview_dirty
                || (preview_animated
                    && !state.daemon_paused
                    && now.duration_since(last_preview_tick) >= Duration::from_millis(33))
            {
                let force_now = preview_dirty;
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
            }
        }

        // Non-blocking async LRU thumbnail worker sync & 160ms optical fade-in in Library view.
        let mut fade_active = false;
        if state.view == GuiView::Library {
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
            let _ = thumb_pipe.sync_visible(
                &mut pres,
                &mut state,
                &last_window,
                &mut sources_by_id,
                &mut v2_ctx,
                &item_idx_by_id,
                true,
                false,
            );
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
        }

        if now.duration_since(last_ipc_poll) >= Duration::from_secs(2) {
            last_ipc_poll = now;
            sync_daemon_telemetry(&ga.socket_path, host, &mut state);
        }

        if state.view == GuiView::Library {
            let _ = state.motion.tick_hover_asset(state.hovered_asset_id, dt);
        }
        let motion_active = state.motion.step(dt, state.ipc_busy);
        let present_res = {
            let (frame, hits, window) = ui_ctx.build_frame_with_window(&state, dt);
            last_hits = hits;
            last_window = window;
            pres.present(&frame, state.ui_scale)
        };
        if scroll_hover_dirty {
            scroll_hover_dirty = false;
            if let Some((cx, cy)) = last_cursor {
                let hovered = hover_asset_from_hits(&last_hits, cx, cy, &state.items);
                state.set_hovered_asset(hovered);
            }
        }
        if let Err(rc) = present_res {
            let _ = writeln!(err, "GUI present failed (code {rc})");
            exit_code = 1;
            break;
        }
        let sleep_ms = if motion_active || fade_active || state.active_drag != ActiveDrag::None {
            8
        } else if state.view == GuiView::Studio && !state.daemon_paused {
            16
        } else {
            33
        };
        std::thread::sleep(Duration::from_millis(sleep_ms));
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
        let job = prepare_visible_thumb_job(aid, 7, &mut src, &mut v2_ctx, true);
        assert!(src.thumb_url.is_none(), "UI thread must not block to fetch remote details");
        assert!(v2_ctx.as_ref().unwrap().shard_cache.is_empty());
        let delegated = job.v2_detail.expect("missing shard must be handed off to ThumbWorker");
        assert_eq!(delegated.shard_id, 0);
        assert_eq!(delegated.detail_index, 0);
        assert!(job.allow_network);

        // 2. When allow_network=false, no network handoff is attached either.
        let offline_job = prepare_visible_thumb_job(aid, 8, &mut src, &mut v2_ctx, false);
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
            let core_animated = match desc.id {
                StudioFxId::Crt => bp_core::effects::is_animated(&FxConfig {
                    crt: 0.5,
                    ..FxConfig::default()
                }),
                StudioFxId::Chroma => bp_core::effects::is_animated(&FxConfig {
                    chromatic: 0.5,
                    ..FxConfig::default()
                }),
                StudioFxId::Grain => bp_core::effects::is_animated(&FxConfig {
                    grain: 0.5,
                    ..FxConfig::default()
                }),
                StudioFxId::Split => bp_core::effects::is_animated(&FxConfig {
                    split_enabled: true,
                    ..FxConfig::default()
                }),
                other => {
                    let mode = studio_fx_id_to_core_mode(other).expect("primary studio mode");
                    bp_core::effects::is_animated(&FxConfig {
                        mode,
                        ..FxConfig::default()
                    })
                }
            };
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

            // Also verify full Studio -> PersistedFxConfig -> daemon restore round-trip parity.
            let mut persisted_cfg = WallpaperConfig {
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
                fx: PersistedFxConfig::from(&build_effective_fx_config(&s, &base, true)),
                ..WallpaperConfig::default()
            };
            persisted_cfg.shader_speed = s.fx_speed;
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
        let (startup_state, startup_sources, _, _) =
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
}
