//! Live & headless `clay.h` (`bp-ui`) Studio Control Center wired to `bp-core`, `bp-catalog`,
//! `bp-importers`, and `bp-host` ABI v3 (`ADR-0006`, `ADR-0008`, `ADR-0009`, `docs/DESIGN.md`).

mod thumb_cache;
mod thumb_worker;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bp_catalog::cache::{CachePut, unix_now};
use bp_catalog::{
    CacheConfig, CatalogError, DiskCache, Entry, FetchRequest, FetchResponse, HttpFetcher,
    builtin_index,
};
use bp_core::binary::{MAX_JSON_FILE_BYTES, ascii_lower, read_file_capped};
use bp_core::config::{PersistedFxConfig, ScaleMode, WallpaperConfig, load_config, save_config};
use bp_core::effects::{FxConfig, FxMode as CoreFxMode, FxPalette as CoreFxPalette};
use bp_core::ipc::IpcRequest;
use bp_core::project::{WallpaperType, scan_directory};
use bp_core::shader::{
    ShaderPayload, builtin_shader_metas, compile_library_shader_for_os, pack_shader_params,
    shader_source_for_os,
};
use bp_host::{
    BP_CAP_HTTP_STREAM, BP_CAP_IPC_NATIVE, BP_CAP_PREVIEW_RGBA, BP_ERR_INTEGRITY, BP_ERR_TIMEOUT,
    BP_ERR_TOO_LARGE, WallpaperHost, has_cap,
};
use bp_ui::clay::{HitAction, HitRegion};
use bp_ui::ffi::*;
use bp_ui::motion::OPTICAL_FADE_LQIP_SEC;
use bp_ui::state::{
    ActiveDrag, ALL_FX_PALETTES, AspectFilter, FilterTab, FitMode, FxMode, FxPalette, GuiState,
    GuiView, ItemKind, ItemSource, KindFilter, LibraryItem, MonitorSpec, ResolutionFilter,
    WallhavenCategory,
};
use bp_ui::theme::{ALL_THEMES, ThemeId, sample_bottom_left_luma, sample_luma_8x8};
use bp_ui::virtual_grid::{AssetId, VisibleWindow, asset_id_from_key};
use bp_ui::{DetentTracker, Presenter, artwork, init_clay, views};

use thumb_cache::{GpuThumbLru, HERO_IMAGE_SLOT};
use thumb_worker::{ThumbJob, ThumbWorker};

use crate::cli::{GuiArgs, clamp_fps, clamp_render_scale, clamp_shader_speed};
use crate::commands::{
    AppEnv, import_single_file, ipc_send_raw, ipc_send_with_autospawn, match_builtin_shader_id,
    prepare_apply_request,
};

/// `bp_catalog::HttpFetcher` backed by inbox OS TLS 1.3 (`NSURLSession` / `WinHTTP`) via ABI v3.
pub struct HostHttpFetcher<'a> {
    host: &'a dyn WallpaperHost,
    timeout_ms: u32,
}

impl<'a> HostHttpFetcher<'a> {
    pub fn new(host: &'a dyn WallpaperHost) -> Self {
        Self::with_timeout(host, 30_000)
    }

    pub fn with_timeout(host: &'a dyn WallpaperHost, timeout_ms: u32) -> Self {
        Self {
            host,
            timeout_ms: timeout_ms.max(1_000),
        }
    }
}

impl HttpFetcher for HostHttpFetcher<'_> {
    fn fetch(&mut self, req: &FetchRequest) -> Result<FetchResponse, CatalogError> {
        static DL_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = DL_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!(
            "bp_http_fetch_{}_{seq}.bin",
            std::process::id()
        ));
        let tmp_str = tmp.to_string_lossy().into_owned();
        let res = self
            .host
            .http_download(&req.url, &tmp_str, req.max_bytes, self.timeout_ms, None);
        match res {
            Ok((_sha, _bytes)) => {
                let body = read_file_capped(&tmp, req.max_bytes).map_err(CatalogError::Io);
                let _ = fs::remove_file(&tmp);
                Ok(FetchResponse {
                    status: 200,
                    body: body?,
                    final_url: req.url.clone(),
                })
            }
            Err(code) => {
                let _ = fs::remove_file(&tmp);
                match code {
                    BP_ERR_TOO_LARGE => Err(CatalogError::SizeCap {
                        cap: req.max_bytes,
                        got: req.max_bytes.saturating_add(1),
                    }),
                    BP_ERR_TIMEOUT => Err(CatalogError::Fetch(format!("timeout: {}", req.url))),
                    BP_ERR_INTEGRITY => Err(CatalogError::Fetch(format!(
                        "integrity check failed: {}",
                        req.url
                    ))),
                    other => Err(CatalogError::Fetch(format!(
                        "host HTTP error ({other}): {}",
                        req.url
                    ))),
                }
            }
        }
    }
}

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
        CoreFxMode::Halftone | CoreFxMode::HalftoneCmyk => FxMode::Halftone,
        CoreFxMode::BayerDither | CoreFxMode::BlueNoiseDither => FxMode::Dither,
        CoreFxMode::RetroQuantize | CoreFxMode::PixelArt => FxMode::Quantize,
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
    if core_fx_to_ui_mode(cfg.mode) != s.fx_mode {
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

struct LibrarySource {
    target: String,
    local_image: Option<String>,
    cached_object_path: Option<PathBuf>,
    thumb_url: Option<String>,
    catalog_entry: Option<Entry>,
    fallback_variant: usize,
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
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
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
        sources_by_id: &HashMap<AssetId, LibrarySource>,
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
            if pres
                .upload_image(plan.slot, &ready.rgba, ready.width, ready.height)
                .is_ok()
            {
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
            } else {
                self.lru.abort_plan(&plan);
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
            if let Some(src) = sources_by_id.get(&aid) {
                jobs.push(ThumbJob {
                    asset_id: aid,
                    generation: window.generation,
                    local_image: src.local_image.clone(),
                    cached_object_path: src.cached_object_path.clone(),
                    thumb_url: src.thumb_url.clone(),
                    fallback_variant: src.fallback_variant,
                    allow_network,
                });
            }
        }
        if !jobs.is_empty() {
            self.worker.schedule(window.generation, jobs);
        }
        resident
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
) -> (GuiState, HashMap<AssetId, LibrarySource>) {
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

    // Sync FX & playback parameters from persisted WallpaperConfig.
    let core_fx = FxConfig::from(&cfg.fx);
    state.fx_mode = core_fx_to_ui_mode(core_fx.mode);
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

    // Populate real Library items: 28 built-in WGSL shaders + imported shaders + local dirs + full curated catalog.
    let mut items = Vec::new();
    let mut sources: HashMap<AssetId, LibrarySource> = HashMap::new();
    let mut used_ids: HashSet<AssetId> = HashSet::new();
    let ratios = [0.76f32, 1.04, 0.68, 1.12, 0.88, 0.96, 0.82, 1.08];

    for (idx, meta) in builtin_shader_metas().iter().enumerate() {
        let target = format!("shader:{}", meta.id);
        let id = unique_asset_id(&target, &mut used_ids);
        items.push(LibraryItem {
            id,
            title: meta.name.to_ascii_uppercase(),
            kind: ItemKind::Shader,
            source: ItemSource::BuiltinShader,
            width: 0,
            height: 0,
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
                catalog_entry: None,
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
                    catalog_entry: None,
                    fallback_variant: variant,
                },
            );
        }
    }

    for dir in &cfg.custom_dirs {
        for local in scan_directory(dir) {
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
                    catalog_entry: None,
                    fallback_variant: variant,
                },
            );
        }
    }

    let cached_objects = read_cached_object_paths(Path::new(&env.catalog_cache_dir()));
    if let Ok(index) = builtin_index() {
        for entry in &index.entries {
            let kind = if entry.kind == "video" {
                ItemKind::Video
            } else {
                ItemKind::Image
            };
            let title = entry.title.chars().take(20).collect::<String>().to_ascii_uppercase();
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
                    catalog_entry: Some(entry.clone()),
                    fallback_variant: variant,
                },
            );
        }
    }

    if !items.is_empty() {
        let active_low = ascii_lower(&cfg.active_id);
        let sel = items
            .iter()
            .position(|it| {
                sources
                    .get(&it.id)
                    .is_some_and(|s| ascii_lower(&s.target) == active_low)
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

#[allow(clippy::too_many_arguments)]
fn render_gpu_shader_hero_cached(
    shader_id: &str,
    speed: f32,
    w: u32,
    h: u32,
    time_sec: f32,
    slot: u32,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    shader_cache: &mut HashMap<String, ShaderPayload>,
    buf: &mut Vec<u8>,
) -> bool {
    if !has_cap(host.host_caps(), BP_CAP_PREVIEW_RGBA) {
        return false;
    }
    if !shader_cache.contains_key(shader_id) {
        let Ok(payload) = compile_library_shader_for_os(shader_id, env.os_shader_tag(), 1.0) else {
            return false;
        };
        shader_cache.insert(shader_id.to_string(), payload);
    }
    let Some(payload) = shader_cache.get(shader_id) else {
        return false;
    };
    let src = shader_source_for_os(env.os_shader_tag(), payload);
    let params = pack_shader_params(speed, 1.0, 1.0, 0.0);
    let needed = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if buf.len() != needed {
        buf.resize(needed, 0);
    }
    host.render_preview_rgba(src, &params, w as i32, h as i32, time_sec, slot, buf)
        .is_ok()
}

fn upload_initial_textures(
    pres: &mut Presenter,
    state: &mut GuiState,
    sources_by_id: &HashMap<AssetId, LibrarySource>,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    shader_cache: &mut HashMap<String, ShaderPayload>,
) {
    let w = state.viewport_w as u32;
    let h = state.viewport_h as u32;

    // Studio / Displays backdrop: render live GPU shader preview via ABI v3 zero-disk ring when available,
    // with G7-calibrated architectural fallback matching `docs/DESIGN.md`.
    let sel_id = state
        .selected_asset_id
        .or_else(|| state.items.get(state.selected_idx).map(|i| i.id));
    let hero_shader = match state.view {
        GuiView::Displays => "blueprint_flow",
        GuiView::Studio => match state.theme_id {
            ThemeId::LimestoneBraun => "limestone_silk_wave",
            ThemeId::BlueprintFog => "blueprint_flow",
            ThemeId::CeladonSage => "celadon_dew",
            ThemeId::MorningMist => "alpine_mist",
            ThemeId::TwilightSlate => sel_id
                .and_then(|id| sources_by_id.get(&id))
                .and_then(|s| match_builtin_shader_id(&s.target))
                .unwrap_or("monolith_shaft"),
        },
        GuiView::Library => "celadon_dew",
    };

    // Slot 1 is permanently reserved for the Studio hero canvas (never part of LRU thumbnail pool).
    let mut preview_buf = Vec::new();
    let hero_rgba = if state.view == GuiView::Studio
        && render_gpu_shader_hero_cached(
            hero_shader,
            state.fx_speed,
            w,
            h,
            2.0,
            0,
            host,
            env,
            shader_cache,
            &mut preview_buf,
        ) {
        preview_buf
    } else if state.view == GuiView::Studio {
        match state.theme_id {
            ThemeId::LimestoneBraun => artwork::synth_limestone_silk(w, h),
            ThemeId::BlueprintFog => artwork::synth_blueprint_wave(w, h),
            _ => artwork::synth_twilight_concrete(w, h),
        }
    } else if state.view == GuiView::Displays {
        artwork::synth_blueprint_wave(w, h)
    } else {
        artwork::synth_twilight_concrete(w, h)
    };

    if pres.upload_image(HERO_IMAGE_SLOT, &hero_rgba, w, h).is_ok() {
        state.hero_image_id = HERO_IMAGE_SLOT;
        state.wallpaper_luma = sample_luma_8x8(&hero_rgba, w, h);
        state.bottom_left_luma = sample_bottom_left_luma(&hero_rgba, w, h);
    }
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

fn catalog_media_ext(entry: &Entry) -> &'static str {
    let base = entry
        .master_url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    for ext in ["png", "jpg", "jpeg", "webp", "mp4", "mov", "webm", "mkv"] {
        if base.ends_with(&format!(".{ext}")) {
            return ext;
        }
    }
    if entry.kind == "video" { "mp4" } else { "jpg" }
}

fn resolve_catalog_entry_to_local_path(
    entry: &Entry,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Result<String, String> {
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let mut cache = DiskCache::open(CacheConfig::default_at(&cache_root))
        .map_err(|e| format!("cache open failed: {e}"))?;
    let now = unix_now();
    let obj_path = if let Some(existing) = cache.path_for(&entry.id) {
        let _ = cache.touch(&entry.id, now);
        existing
    } else {
        if !has_cap(host.host_caps(), BP_CAP_HTTP_STREAM) {
            return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
        }
        let cap = cache
            .config()
            .cap_for_kind(&entry.kind)
            .map_err(|e| format!("invalid catalog kind: {e}"))?;
        let expected = decode_sha256_hex(&entry.sha256)
            .ok_or_else(|| "invalid catalog entry sha256".to_string())?;
        let dest = cache_root.join("objects").join(&entry.sha256);
        let dest_str = dest.to_string_lossy().into_owned();
        // Stream directly to disk with OS TLS 1.3 + SHA-256 verification (0 MiB media buffered in RAM).
        host.http_download(&entry.master_url, &dest_str, cap, 120_000, Some(&expected))
            .map_err(|code| format!("download failed ({code})"))?;
        let mut fetcher = HostHttpFetcher::new(host);
        let outcome = cache
            .put(&mut fetcher, &CachePut::from_entry(entry), now)
            .map_err(|e| format!("cache index commit failed: {e}"))?;
        outcome.path
    };
    let _ = cache.set_pinned(&entry.id, true);

    let resolved_dir = cache_root.join("resolved");
    fs::create_dir_all(&resolved_dir).map_err(|e| format!("cache resolved dir failed: {e}"))?;
    let safe_id: String = entry
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let resolved_path = resolved_dir.join(format!("{safe_id}.{}", catalog_media_ext(entry)));
    if !resolved_path.is_file() && fs::hard_link(&obj_path, &resolved_path).is_err() {
        fs::copy(&obj_path, &resolved_path)
            .map_err(|e| format!("cache link/copy failed: {e}"))?;
    }
    Ok(resolved_path.to_string_lossy().into_owned())
}

fn persist_gui_config(
    state: &GuiState,
    base_fx: &PersistedFxConfig,
    fx_touched: bool,
    target: Option<&str>,
    env: &AppEnv,
) {
    let cfg_path = env.config_path();
    let mut cfg = load_config(&cfg_path);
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
    if let Err(e) = save_config(&cfg_path, &cfg) {
        eprintln!("rastra: GUI config save failed: {e}");
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_selected_over_ipc(
    state: &mut GuiState,
    sources_by_id: &HashMap<AssetId, LibrarySource>,
    item_idx_by_id: &HashMap<AssetId, usize>,
    asset_id: AssetId,
    base_cfg: &WallpaperConfig,
    fx_touched: bool,
    socket_path: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) {
    let Some(src) = sources_by_id.get(&asset_id) else {
        return;
    };
    let Some(&idx) = item_idx_by_id.get(&asset_id) else {
        return;
    };
    state.ipc_busy = true;
    let effective_target = if let Some(entry) = &src.catalog_entry {
        state.status = format!("DOWNLOADING {}", state.items[idx].title);
        match resolve_catalog_entry_to_local_path(entry, host, env) {
            Ok(local) => local,
            Err(e) => {
                state.status = format!("CATALOG ERR: {e}");
                state.ipc_busy = false;
                return;
            }
        }
    } else {
        src.target.clone()
    };
    let fx_cfg = build_effective_fx_config(state, &base_cfg.fx, fx_touched);
    match prepare_apply_request(
        1,
        &effective_target,
        &state.target_display,
        ui_fit_to_scale_mode(state.fit_mode),
        clamp_fps(state.fps_limit as i32),
        state.render_scale,
        state.fx_speed,
        base_cfg.volume,
        base_cfg.muted,
        state.pause_fullscreen,
        state.pause_battery,
        Some(&fx_cfg),
        env,
    ) {
        Ok(req) => {
            let exe = host.current_exe_path();
            let resp = ipc_send_with_autospawn(socket_path, &exe, &req, host);
            if resp.ok {
                state.daemon_running = true;
                state.status = format!("APPLIED {}", state.items[idx].title);
                persist_gui_config(
                    state,
                    &base_cfg.fx,
                    fx_touched,
                    Some(&effective_target),
                    env,
                );
            } else {
                state.status = format!("APPLY ERR: {}", resp.error_code);
            }
        }
        Err(e) => {
            state.status = format!("PREPARE ERR: {}", e.code);
        }
    }
    state.ipc_busy = false;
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
            let v = detents.snap_split((px / state.viewport_w.max(1.0)).clamp(0.05, 0.95), shift, &mut haptic);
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

    let title = Path::new(&final_target)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("IMPORTED")
        .to_ascii_uppercase();
    let kind = if low.ends_with(".mp4") || low.ends_with(".mov") || low.ends_with(".webm") {
        ItemKind::Video
    } else if low.ends_with(".wgsl") || low.ends_with(".fs") || low.ends_with(".glsl") {
        ItemKind::Shader
    } else if low.ends_with(".pkg") || low.ends_with(".bp-scene.json") {
        ItemKind::Scene
    } else {
        ItemKind::Image
    };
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
        width: 0,
        height: 0,
        thumb_image_id: 0,
        lqip_image_id: 0,
        sharp_alpha: 1.0,
        height_ratio: 0.86,
    });
    sources_by_id.insert(
        id,
        LibrarySource {
            target: final_target,
            local_image: if kind == ItemKind::Image {
                Some(path_str.to_string())
            } else {
                None
            },
            cached_object_path: None,
            thumb_url: None,
            catalog_entry: None,
            fallback_variant: idx,
        },
    );
    item_idx_by_id.insert(id, idx);
    state.selected_idx = idx;
    state.selected_asset_id = Some(id);
    state.mark_library_dirty();
    state.sync_layout();
    state.status = format!("IMPORTED {title}");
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
        let _ = writeln!(err, "BP_ERR_UNSUPPORTED: native GPU presenter not available on this target");
        return 1;
    }

    let cfg = load_config(&env.config_path());
    let (mut state, mut sources_by_id) = build_gui_state_and_sources(ga, &cfg, host, env);
    let mut item_idx_by_id = rebuild_item_index_map(&state.items);
    let mut thumb_pipe = ThumbPipeline::new(PathBuf::from(env.catalog_cache_dir()));
    let mut shader_cache: HashMap<String, ShaderPayload> = HashMap::new();
    let mut preview_buf: Vec<u8> = Vec::new();
    let mut fx_touched = false;

    if let Some(out_png) = &ga.headless_out {
        let w_pt = ga.width.max(640);
        let h_pt = ga.height.max(420);
        let scale = ga.scale.clamp(1.0, 3.0);
        let w_px = (w_pt as f32 * scale).round() as u32;
        let h_px = (h_pt as f32 * scale).round() as u32;

        let (arena_used, arena_cap) = match init_clay(w_pt as f32, h_pt as f32) {
            Ok(a) => a,
            Err(rc) => {
                let _ = writeln!(err, "clay init failed (code {rc})");
                return 1;
            }
        };
        let mut pres = match Presenter::new_headless(w_px, h_px, scale) {
            Ok(p) => p,
            Err(msg) => {
                let _ = writeln!(err, "headless presenter init failed: {msg}");
                return 1;
            }
        };

        upload_initial_textures(&mut pres, &mut state, &sources_by_id, host, env, &mut shader_cache);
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
            let target_count = win.cards.len();
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                let resident = thumb_pipe.sync_visible(
                    &mut pres,
                    &mut state,
                    &win,
                    &sources_by_id,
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

        // Step motion springs cleanly for `ga.frames` frames.
        let mut last_frame = BpUiFrameOutput::default();
        for _ in 0..ga.frames.max(1) {
            state.motion.step(1.0 / 60.0, state.ipc_busy);
            let (frame, _hits, _win) = views::build_frame_with_window(&state, 1.0 / 60.0);
            last_frame = frame;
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

        if let Err(rc) = pres.render_headless_png(&last_frame, w_px, h_px, scale, out_path) {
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
            "Rendered GUI ({:?}, {:?}, {}x{}@{}x, {} frames) -> {} ({file_bytes} bytes, clay={arena_used}/{arena_cap} B, gpu={gpu_bytes} B, thumb_lru={thumb_used}/{thumb_budget} B)",
            state.view, state.theme_id, w_pt, h_pt, scale, ga.frames, out_png
        );
        return 0;
    }

    // Live interactive window mode (`rastra` / `rastra gui`).
    let w_pt = ga.width.max(1120);
    let h_pt = ga.height.max(680);
    if let Err(rc) = init_clay(w_pt as f32, h_pt as f32) {
        let _ = writeln!(err, "clay init failed (code {rc})");
        return 1;
    }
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

    upload_initial_textures(&mut pres, &mut state, &sources_by_id, host, env, &mut shader_cache);
    sync_daemon_telemetry(&ga.socket_path, host, &mut state);

    let mut detents = DetentTracker::default();
    let mut events = [BpUiEvent::default(); 64];
    let mut last_hits: Vec<HitRegion> = Vec::new();
    let mut last_window = VisibleWindow::default();
    let mut last_cursor: Option<(f32, f32)> = None;
    let mut scroll_hover_dirty = false;
    let mut active_slider_rect: (f32, f32) = (0.0, 1.0);
    let mut preview_slot = 0u32;
    let start_t = Instant::now();
    let mut last_tick = start_t;
    let mut last_preview_tick = start_t - Duration::from_secs(1);
    let mut last_ipc_poll = start_t;

    while !state.quit_requested {
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().clamp(0.001, 0.1);
        last_tick = now;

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
                    }
                }
                BP_EV_SCROLL => {
                    let raw = (state.scroll_y - ev.dy * 24.0).max(0.0);
                    state.scroll_y = if state.view == GuiView::Library {
                        raw.min(state.masonry.max_scroll_y())
                    } else {
                        raw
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
                    }
                    BP_KEY_DOWN if state.selected_idx + 1 < state.items.len() => {
                        state.selected_idx += 1;
                        state.selected_asset_id = state.items.get(state.selected_idx).map(|i| i.id);
                    }
                    BP_KEY_BACKSP => {
                        if state.search_open {
                            state.pop_query_char();
                        } else if state.import_open {
                            state.import_path.pop();
                        }
                    }
                    BP_KEY_ENTER => {
                        if state.import_open && !state.import_path.trim().is_empty() {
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
                        } else if let Some(aid) = state
                            .selected_asset_id
                            .or_else(|| state.items.get(state.selected_idx).map(|i| i.id))
                        {
                            apply_selected_over_ipc(
                                &mut state,
                                &sources_by_id,
                                &item_idx_by_id,
                                aid,
                                &cfg,
                                fx_touched,
                                &ga.socket_path,
                                host,
                                env,
                            );
                        }
                    }
                    _ => {}
                },
                BP_EV_TEXT_INPUT => {
                    if let Some(ch) = char::from_u32(ev.utf8_char)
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
                    unsafe { bp_ui_clay_set_pointer(px, py, state.active_drag != ActiveDrag::None) };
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
                    } else {
                        let hovered = hover_asset_from_hits(&last_hits, px, py, &state.items);
                        state.set_hovered_asset(hovered);
                    }
                }
                BP_EV_MOUSE_UP => {
                    unsafe { bp_ui_clay_set_pointer(px, py, false) };
                    state.active_drag = ActiveDrag::None;
                }
                BP_EV_MOUSE_DOWN => {
                    unsafe { bp_ui_clay_set_pointer(px, py, true) };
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
                            HitAction::TabStudio => state.set_view(GuiView::Studio),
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
                                    apply_selected_over_ipc(
                                        &mut state,
                                        &sources_by_id,
                                        &item_idx_by_id,
                                        aid,
                                        &cfg,
                                        fx_touched,
                                        &ga.socket_path,
                                        host,
                                        env,
                                    );
                                }
                            }
                            HitAction::SelectAsset(aid) => {
                                state.select_asset(aid);
                            }
                            HitAction::ApplyAsset(aid) => {
                                if state.select_asset(aid).is_some() {
                                    apply_selected_over_ipc(
                                        &mut state,
                                        &sources_by_id,
                                        &item_idx_by_id,
                                        aid,
                                        &cfg,
                                        fx_touched,
                                        &ga.socket_path,
                                        host,
                                        env,
                                    );
                                }
                            }
                            HitAction::OpenAssetStudio(aid) => {
                                if state.select_asset(aid).is_some() {
                                    state.set_view(GuiView::Studio);
                                }
                            }
                            HitAction::SelectItem(i) => {
                                if let Some(it) = state.items.get(i) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(it.id);
                                }
                            }
                            HitAction::ApplyItem(i) => {
                                if let Some(aid) = state.items.get(i).map(|it| it.id) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(aid);
                                    apply_selected_over_ipc(
                                        &mut state,
                                        &sources_by_id,
                                        &item_idx_by_id,
                                        aid,
                                        &cfg,
                                        fx_touched,
                                        &ga.socket_path,
                                        host,
                                        env,
                                    );
                                }
                            }
                            HitAction::OpenItemStudio(i) => {
                                if let Some(it) = state.items.get(i) {
                                    state.selected_idx = i;
                                    state.selected_asset_id = Some(it.id);
                                    state.set_view(GuiView::Studio);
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
                            }
                            HitAction::SetFxPalette(pi) => {
                                if let Some(&p) = ALL_FX_PALETTES.get(pi as usize) {
                                    fx_touched = true;
                                    state.fx_palette = p;
                                }
                            }
                            HitAction::SetFxBayer(sz) => {
                                fx_touched = true;
                                state.fx_bayer = sz;
                            }
                            HitAction::TogglePostCrt => {
                                fx_touched = true;
                                state.post_crt = !state.post_crt;
                            }
                            HitAction::TogglePostChroma => {
                                fx_touched = true;
                                state.post_chroma = !state.post_chroma;
                            }
                            HitAction::TogglePostGrain => {
                                fx_touched = true;
                                state.post_grain = !state.post_grain;
                            }
                            HitAction::ToggleSplit => {
                                fx_touched = true;
                                state.split_enabled = !state.split_enabled;
                            }
                            HitAction::DragScale => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Scale;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragDensity => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Density;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragSpeed => {
                                state.active_drag = ActiveDrag::Speed;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragGrain => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Grain;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragCrt => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Crt;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragChroma => {
                                fx_touched = true;
                                state.active_drag = ActiveDrag::Chroma;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, px, shift, host);
                            }
                            HitAction::DragSplitWipe => {
                                fx_touched = true;
                                let vw = state.viewport_w;
                                state.active_drag = ActiveDrag::SplitWipe;
                                active_slider_rect = (0.0, vw);
                                handle_slider_drag(&mut state, &mut detents, 0.0, vw, px, shift, host);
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
                            HitAction::ToggleSearch | HitAction::FocusSearch => {
                                state.search_open = !state.search_open;
                                if state.search_open {
                                    state.import_open = false;
                                }
                            }
                            HitAction::ToggleImport | HitAction::FocusImport => {
                                if let Ok(picked) = host.open_file_dialog(
                                    Some("Import Wallpaper or Shader"),
                                    Some("png,jpg,jpeg,mp4,mov,webm,wgsl,fs,glsl,hex,gpl,pkg"),
                                ) {
                                    import_dropped_or_picked_path(
                                        &picked,
                                        &mut state,
                                        &mut sources_by_id,
                                        &mut item_idx_by_id,
                                        env,
                                    );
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

        // Zero-disk-I/O GPU shader preview update (60 fps target, 0 B/s SSD writes) when in Studio view.
        if state.view == GuiView::Studio
            && !state.daemon_paused
            && now.duration_since(last_preview_tick) >= Duration::from_millis(33)
        {
            last_preview_tick = now;
            if let Some(aid) = state
                .selected_asset_id
                .or_else(|| state.items.get(state.selected_idx).map(|i| i.id))
                && let Some(sid) = sources_by_id
                    .get(&aid)
                    .and_then(|s| match_builtin_shader_id(&s.target))
            {
                let pw = 640u32;
                let ph = 360u32;
                let t = start_t.elapsed().as_secs_f32();
                if render_gpu_shader_hero_cached(
                    sid,
                    state.fx_speed,
                    pw,
                    ph,
                    t,
                    preview_slot,
                    host,
                    env,
                    &mut shader_cache,
                    &mut preview_buf,
                ) {
                    let _ = pres.upload_image(HERO_IMAGE_SLOT, &preview_buf, pw, ph);
                    state.hero_image_id = HERO_IMAGE_SLOT;
                    state.wallpaper_luma = sample_luma_8x8(&preview_buf, pw, ph);
                    state.bottom_left_luma = sample_bottom_left_luma(&preview_buf, pw, ph);
                    preview_slot = (preview_slot + 1) % bp_host::BP_PREVIEW_SLOTS;
                }
            }
        }

        // Non-blocking async LRU thumbnail worker sync & 160ms optical fade-in in Library view.
        let mut fade_active = false;
        if state.view == GuiView::Library {
            let _ = thumb_pipe.sync_visible(
                &mut pres,
                &mut state,
                &last_window,
                &sources_by_id,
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
        let (frame, hits, window) = views::build_frame_with_window(&state, dt);
        last_hits = hits;
        last_window = window;
        if scroll_hover_dirty {
            scroll_hover_dirty = false;
            if let Some((cx, cy)) = last_cursor {
                let hovered = hover_asset_from_hits(&last_hits, cx, cy, &state.items);
                state.set_hovered_asset(hovered);
            }
        }
        if let Err(rc) = pres.present(&frame, state.ui_scale) {
            let _ = writeln!(err, "GUI present failed (code {rc})");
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
    0
}

#[allow(dead_code)]
fn _keep_json_cap_used() -> u64 {
    MAX_JSON_FILE_BYTES
}
