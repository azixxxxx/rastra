//! Live & headless `clay.h` (`bp-ui`) Studio Control Center wired to `bp-core`, `bp-catalog`,
//! `bp-importers`, and `bp-host` ABI v3 (`ADR-0006`, `ADR-0008`, `docs/DESIGN.md`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bp_catalog::{CatalogError, FetchRequest, FetchResponse, HttpFetcher, builtin_index};
use bp_core::binary::{MAX_JSON_FILE_BYTES, ascii_lower, read_file_capped};
use bp_core::config::{PersistedFxConfig, ScaleMode, WallpaperConfig, load_config, save_config};
use bp_core::effects::{FxConfig, FxMode as CoreFxMode, FxPalette as CoreFxPalette};
use bp_core::ipc::IpcRequest;
use bp_core::project::{WallpaperType, scan_directory};
use bp_core::shader::{
    builtin_shader_metas, compile_library_shader_for_os, shader_source_for_os,
};
use bp_host::{
    BP_CAP_IPC_NATIVE, BP_CAP_PREVIEW_RGBA, BP_CAP_SCALED_DECODE, BP_ERR_INTEGRITY,
    BP_ERR_TIMEOUT, BP_ERR_TOO_LARGE, WallpaperHost, has_cap,
};
use bp_ui::clay::{HitAction, HitRegion};
use bp_ui::ffi::*;
use bp_ui::state::{
    ActiveDrag, ALL_FX_PALETTES, FilterTab, FitMode, FxMode, FxPalette, GuiState, GuiView,
    ItemKind, LibraryItem, MonitorSpec,
};
use bp_ui::theme::{ALL_THEMES, ThemeId, sample_bottom_left_luma, sample_luma_8x8};
use bp_ui::{DetentTracker, Presenter, artwork, init_clay, views};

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
        Self {
            host,
            timeout_ms: 30_000,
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

fn ui_fx_to_core_config(s: &GuiState) -> FxConfig {
    let mode = match s.fx_mode {
        FxMode::Clean => CoreFxMode::None,
        FxMode::Ascii => CoreFxMode::Ascii,
        FxMode::Halftone => CoreFxMode::Halftone,
        FxMode::Dither => CoreFxMode::BayerDither,
        FxMode::Quantize => CoreFxMode::RetroQuantize,
    };
    let palette = match s.fx_palette {
        FxPalette::Orig => CoreFxPalette::Original,
        FxPalette::OneBit => CoreFxPalette::OneBit,
        FxPalette::GameBoy => CoreFxPalette::GameBoy,
        FxPalette::Cga => CoreFxPalette::Cga,
        FxPalette::Pico8 => CoreFxPalette::Pico8,
    };
    FxConfig {
        mode,
        density: s.fx_density.clamp(16.0, 128.0),
        scale: s.fx_scale.clamp(0.25, 2.0),
        bayer_size: i32::from(s.fx_bayer),
        palette,
        crt: if s.post_crt { s.fx_crt.clamp(0.0, 1.0) } else { 0.0 },
        chromatic: if s.post_chroma {
            s.fx_chroma.clamp(0.0, 1.0)
        } else {
            0.0
        },
        grain: if s.post_grain {
            (s.fx_grain / 40.0).clamp(0.0, 1.0)
        } else {
            0.0
        },
        bloom: 0.0,
        glitch: 0.0,
        split_enabled: s.split_enabled,
        split_pos: s.split_pos.clamp(0.0, 1.0),
        color_mix: 0.85,
        contrast: 1.0,
        tint_r: 1.0,
        tint_g: 1.0,
        tint_b: 1.0,
    }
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
}

fn build_gui_state_and_sources(
    ga: &GuiArgs,
    cfg: &WallpaperConfig,
    host: &dyn WallpaperHost,
) -> (GuiState, Vec<LibrarySource>) {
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

    // Populate real Library items: 28 built-in WGSL shaders + local imported folders + curated 4K/8K catalog.
    let mut items = Vec::new();
    let mut sources = Vec::new();
    let ratios = [0.76f32, 1.04, 0.68, 1.12, 0.88, 0.96, 0.82, 1.08];

    for (idx, meta) in builtin_shader_metas().iter().enumerate() {
        items.push(LibraryItem {
            title: meta.name.to_ascii_uppercase(),
            kind: ItemKind::Shader,
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: ratios[idx % ratios.len()],
        });
        sources.push(LibrarySource {
            target: format!("shader:{}", meta.id),
            local_image: None,
        });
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
            let r = ratios[items.len() % ratios.len()];
            items.push(LibraryItem {
                title: local.title.to_ascii_uppercase(),
                kind,
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: r,
            });
            sources.push(LibrarySource {
                target: local.entry_path,
                local_image: img_opt,
            });
        }
    }

    if let Ok(index) = builtin_index() {
        for entry in index.entries.iter().take(24) {
            let kind = if entry.kind == "video" {
                ItemKind::Video
            } else {
                ItemKind::Image
            };
            let title = entry.title.chars().take(20).collect::<String>().to_ascii_uppercase();
            let ratio = if entry.width > 0 && entry.height > 0 {
                (entry.height as f32 / entry.width as f32).clamp(0.58, 1.28)
            } else {
                ratios[items.len() % ratios.len()]
            };
            items.push(LibraryItem {
                title,
                kind,
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: ratio,
            });
            sources.push(LibrarySource {
                target: entry.master_url.clone(),
                local_image: None,
            });
        }
    }

    if !items.is_empty() {
        let active_low = ascii_lower(&cfg.active_id);
        let sel = sources
            .iter()
            .position(|s| ascii_lower(&s.target) == active_low)
            .unwrap_or(0);
        state.items = items;
        state.selected_idx = sel;
    }

    (state, sources)
}

#[allow(clippy::too_many_arguments)]
fn render_gpu_shader_hero(
    shader_id: &str,
    speed: f32,
    w: u32,
    h: u32,
    time_sec: f32,
    slot: u32,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) -> Option<Vec<u8>> {
    if !has_cap(host.host_caps(), BP_CAP_PREVIEW_RGBA) {
        return None;
    }
    let payload = compile_library_shader_for_os(shader_id, env.os_shader_tag(), speed).ok()?;
    let src = shader_source_for_os(env.os_shader_tag(), &payload);
    let mut buf = vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)];
    host.render_preview_rgba(
        src,
        &payload.params_bytes,
        w as i32,
        h as i32,
        time_sec,
        slot,
        &mut buf,
    )
    .ok()?;
    Some(buf)
}

fn upload_initial_textures(
    pres: &mut Presenter,
    state: &mut GuiState,
    sources: &[LibrarySource],
    host: &dyn WallpaperHost,
    env: &AppEnv,
) {
    let w = state.viewport_w as u32;
    let h = state.viewport_h as u32;

    // Studio / Displays backdrop: render live GPU shader preview via ABI v3 zero-disk ring when available,
    // with G7-calibrated architectural fallback matching `docs/DESIGN.md`.
    let hero_shader = match state.view {
        GuiView::Displays => "blueprint_flow",
        GuiView::Studio => match state.theme_id {
            ThemeId::LimestoneBraun => "limestone_silk_wave",
            ThemeId::BlueprintFog => "blueprint_flow",
            ThemeId::CeladonSage => "celadon_dew",
            ThemeId::MorningMist => "alpine_mist",
            ThemeId::TwilightSlate => sources
                .get(state.selected_idx)
                .and_then(|s| match_builtin_shader_id(&s.target))
                .unwrap_or("monolith_shaft"),
        },
        GuiView::Library => "celadon_dew",
    };

    let hero_rgba = if state.view == GuiView::Studio {
        render_gpu_shader_hero(hero_shader, state.fx_speed, w, h, 2.0, 0, host, env).unwrap_or_else(
            || match state.theme_id {
                ThemeId::LimestoneBraun => artwork::synth_limestone_silk(w, h),
                ThemeId::BlueprintFog => artwork::synth_blueprint_wave(w, h),
                _ => artwork::synth_twilight_concrete(w, h),
            },
        )
    } else if state.view == GuiView::Displays {
        artwork::synth_blueprint_wave(w, h)
    } else {
        artwork::synth_twilight_concrete(w, h)
    };

    if pres.upload_image(1, &hero_rgba, w, h).is_ok() {
        state.hero_image_id = 1;
        state.wallpaper_luma = sample_luma_8x8(&hero_rgba, w, h);
        state.bottom_left_luma = sample_bottom_left_luma(&hero_rgba, w, h);
    }

    // Upload 480x270 Library tiles lazily when Library view is active to keep Studio/Displays RAM minimal.
    if state.view == GuiView::Library {
        ensure_library_tiles_uploaded(pres, state, sources, host);
    }
}

fn ensure_library_tiles_uploaded(
    pres: &mut Presenter,
    state: &mut GuiState,
    sources: &[LibrarySource],
    host: &dyn WallpaperHost,
) {
    if state.items.first().is_some_and(|it| it.thumb_image_id != 0) {
        return;
    }
    let mut tile_ids = Vec::with_capacity(8);
    for t in 0..8usize {
        let tile = artwork::synth_library_tile(t, 480, 270);
        let id = 10 + t as u32;
        if pres.upload_image(id, &tile, 480, 270).is_ok() {
            tile_ids.push(id);
        }
    }

    let mut next_custom_id = 24u32;
    let can_decode = has_cap(host.host_caps(), BP_CAP_SCALED_DECODE);
    for (idx, it) in state.items.iter_mut().enumerate() {
        if can_decode
            && next_custom_id < 96
            && let Some(img_path) = sources.get(idx).and_then(|s| s.local_image.as_deref())
            && let Ok((rgba, dw, dh)) = host.decode_scaled_rgba(img_path, 480, 270)
            && dw > 0
            && dh > 0
            && pres.upload_image(next_custom_id, &rgba, dw as u32, dh as u32).is_ok()
        {
            it.thumb_image_id = next_custom_id;
            it.sharp_alpha = 1.0;
            next_custom_id += 1;
            continue;
        }
        if !tile_ids.is_empty() {
            it.thumb_image_id = tile_ids[idx % tile_ids.len()];
            it.sharp_alpha = 1.0;
        }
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

fn persist_gui_config(state: &GuiState, target: Option<&str>, env: &AppEnv) {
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
    let fx_cfg = ui_fx_to_core_config(state);
    cfg.fx = PersistedFxConfig::from(&fx_cfg);
    if let Err(e) = save_config(&cfg_path, &cfg) {
        eprintln!("bloodpaper: GUI config save failed: {e}");
    }
}

fn apply_selected_over_ipc(
    state: &mut GuiState,
    sources: &[LibrarySource],
    idx: usize,
    socket_path: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
) {
    let Some(src) = sources.get(idx) else {
        return;
    };
    let fx_cfg = ui_fx_to_core_config(state);
    state.ipc_busy = true;
    match prepare_apply_request(
        1,
        &src.target,
        &state.target_display,
        ui_fit_to_scale_mode(state.fit_mode),
        clamp_fps(state.fps_limit as i32),
        state.render_scale,
        state.fx_speed,
        50,
        true,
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
                persist_gui_config(state, Some(&req.target), env);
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
    sources: &mut Vec<LibrarySource>,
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
    state.items.push(LibraryItem {
        title: title.clone(),
        kind,
        thumb_image_id: 10,
        lqip_image_id: 0,
        sharp_alpha: 1.0,
        height_ratio: 0.86,
    });
    sources.push(LibrarySource {
        target: final_target,
        local_image: if kind == ItemKind::Image {
            Some(path_str.to_string())
        } else {
            None
        },
    });
    state.selected_idx = state.items.len() - 1;
    state.status = format!("IMPORTED {title}");
}

/// Entry point for `bloodpaper [gui] [--headless-render <out.png> --frames N --view ... --theme ...]`.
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

    // Ensure `HostHttpFetcher` stays linked & exercised with catalog metadata cleanly.
    let _fetcher = HostHttpFetcher::new(host);

    let cfg = load_config(&env.config_path());
    let (mut state, mut sources) = build_gui_state_and_sources(ga, &cfg, host);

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

        upload_initial_textures(&mut pres, &mut state, &sources, host, env);
        if state.view == GuiView::Library && state.items.len() > 5 {
            state.selected_idx = 5;
        }
        // Step motion springs cleanly for `ga.frames` frames.
        let mut last_frame = BpUiFrameOutput::default();
        for _ in 0..ga.frames.max(1) {
            state.motion.step(1.0 / 60.0, state.ipc_busy);
            let (frame, _hits) = views::build_frame(&state, 1.0 / 60.0);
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
        host.preview_release();
        let file_bytes = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
        let _ = writeln!(
            out,
            "Rendered GUI ({:?}, {:?}, {}x{}@{}x, {} frames) -> {} ({file_bytes} bytes, clay={arena_used}/{arena_cap} B, gpu={gpu_bytes} B)",
            state.view, state.theme_id, w_pt, h_pt, scale, ga.frames, out_png
        );
        return 0;
    }

    // Live interactive window mode (`bloodpaper` / `bloodpaper gui`).
    let w_pt = ga.width.max(1120);
    let h_pt = ga.height.max(680);
    if let Err(rc) = init_clay(w_pt as f32, h_pt as f32) {
        let _ = writeln!(err, "clay init failed (code {rc})");
        return 1;
    }
    let mut pres = match Presenter::new_window(w_pt, h_pt, "Bloodpaper") {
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

    upload_initial_textures(&mut pres, &mut state, &sources, host, env);
    sync_daemon_telemetry(&ga.socket_path, host, &mut state);

    let mut detents = DetentTracker::default();
    let mut events = [BpUiEvent::default(); 64];
    let mut last_hits: Vec<HitRegion> = Vec::new();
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
            match ev.ev_type {
                BP_EV_CLOSE => state.quit_requested = true,
                BP_EV_RESIZE => {
                    let (rw, rh, rs) = pres.window_size();
                    state.viewport_w = rw.max(640) as f32;
                    state.viewport_h = rh.max(420) as f32;
                    state.ui_scale = rs.clamp(1.0, 3.0);
                }
                BP_EV_DROP_ENTER => state.set_drag_over(true),
                BP_EV_DROP_LEAVE => state.set_drag_over(false),
                BP_EV_DROP_FILES => {
                    state.set_drag_over(false);
                    while let Some(dropped) = pres.take_dropped_path() {
                        import_dropped_or_picked_path(&dropped, &mut state, &mut sources, env);
                    }
                }
                BP_EV_SCROLL => {
                    state.scroll_y = (state.scroll_y - ev.dy * 24.0).max(0.0);
                }
                BP_EV_KEY_DOWN => match ev.key_code {
                    BP_KEY_ESCAPE => state.handle_escape(),
                    BP_KEY_UP => {
                        state.selected_idx = state.selected_idx.saturating_sub(1);
                    }
                    BP_KEY_DOWN if state.selected_idx + 1 < state.items.len() => {
                        state.selected_idx += 1;
                    }
                    BP_KEY_BACKSP => {
                        if state.search_open {
                            state.query.pop();
                        } else if state.import_open {
                            state.import_path.pop();
                        }
                    }
                    BP_KEY_ENTER => {
                        if state.import_open && !state.import_path.trim().is_empty() {
                            let path_in = state.import_path.trim().to_string();
                            import_dropped_or_picked_path(&path_in, &mut state, &mut sources, env);
                            state.import_open = false;
                            state.import_path.clear();
                        } else {
                            let sel = state.selected_idx;
                            apply_selected_over_ipc(
                                &mut state,
                                &sources,
                                sel,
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
                    {
                        if state.search_open {
                            state.query.push(ch);
                        } else if state.import_open {
                            state.import_path.push(ch);
                        }
                    }
                }
                BP_EV_MOUSE_MOVE => {
                    unsafe { bp_ui_clay_set_pointer(ev.x, ev.y, state.active_drag != ActiveDrag::None) };
                    if state.active_drag != ActiveDrag::None {
                        handle_slider_drag(
                            &mut state,
                            &mut detents,
                            active_slider_rect.0,
                            active_slider_rect.1,
                            ev.x,
                            shift,
                            host,
                        );
                    } else {
                        state.hovered_idx = last_hits
                            .iter()
                            .rev()
                            .find(|h| ev.x >= h.x && ev.x <= h.x + h.w && ev.y >= h.y && ev.y <= h.y + h.h)
                            .and_then(|h| match h.action {
                                HitAction::SelectItem(i) | HitAction::ApplyItem(i) | HitAction::OpenItemStudio(i) => Some(i),
                                _ => None,
                            });
                    }
                }
                BP_EV_MOUSE_UP => {
                    unsafe { bp_ui_clay_set_pointer(ev.x, ev.y, false) };
                    state.active_drag = ActiveDrag::None;
                }
                BP_EV_MOUSE_DOWN => {
                    unsafe { bp_ui_clay_set_pointer(ev.x, ev.y, true) };
                    let hit = last_hits
                        .iter()
                        .rev()
                        .copied()
                        .find(|h| ev.x >= h.x && ev.x <= h.x + h.w && ev.y >= h.y && ev.y <= h.y + h.h);
                    if let Some(h) = hit {
                        match h.action {
                            HitAction::TabLibrary => {
                                state.set_view(GuiView::Library);
                                ensure_library_tiles_uploaded(&mut pres, &mut state, &sources, host);
                            }
                            HitAction::TabStudio => state.set_view(GuiView::Studio),
                            HitAction::TabDisplays => state.set_view(GuiView::Displays),
                            HitAction::ThemeSwatch(i) => {
                                if let Some(&tid) = ALL_THEMES.get(i) {
                                    state.set_theme(tid);
                                    persist_gui_config(&state, None, env);
                                }
                            }
                            HitAction::SetAutoAdapt(on) => {
                                state.set_auto_adapt(on);
                                persist_gui_config(&state, None, env);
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
                                let sel = state.selected_idx;
                                apply_selected_over_ipc(
                                    &mut state,
                                    &sources,
                                    sel,
                                    &ga.socket_path,
                                    host,
                                    env,
                                );
                            }
                            HitAction::SelectItem(i) => {
                                if i < state.items.len() {
                                    state.selected_idx = i;
                                }
                            }
                            HitAction::ApplyItem(i) => {
                                if i < state.items.len() {
                                    state.selected_idx = i;
                                    apply_selected_over_ipc(
                                        &mut state,
                                        &sources,
                                        i,
                                        &ga.socket_path,
                                        host,
                                        env,
                                    );
                                }
                            }
                            HitAction::OpenItemStudio(i) => {
                                if i < state.items.len() {
                                    state.selected_idx = i;
                                    state.set_view(GuiView::Studio);
                                }
                            }
                            HitAction::SetFxMode(code) => {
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
                                    state.fx_palette = p;
                                }
                            }
                            HitAction::SetFxBayer(sz) => state.fx_bayer = sz,
                            HitAction::TogglePostCrt => state.post_crt = !state.post_crt,
                            HitAction::TogglePostChroma => state.post_chroma = !state.post_chroma,
                            HitAction::TogglePostGrain => state.post_grain = !state.post_grain,
                            HitAction::ToggleSplit => state.split_enabled = !state.split_enabled,
                            HitAction::DragScale => {
                                state.active_drag = ActiveDrag::Scale;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragDensity => {
                                state.active_drag = ActiveDrag::Density;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragSpeed => {
                                state.active_drag = ActiveDrag::Speed;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragGrain => {
                                state.active_drag = ActiveDrag::Grain;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragCrt => {
                                state.active_drag = ActiveDrag::Crt;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragChroma => {
                                state.active_drag = ActiveDrag::Chroma;
                                active_slider_rect = (h.x, h.w);
                                handle_slider_drag(&mut state, &mut detents, h.x, h.w, ev.x, shift, host);
                            }
                            HitAction::DragSplitWipe => {
                                let vw = state.viewport_w;
                                state.active_drag = ActiveDrag::SplitWipe;
                                active_slider_rect = (0.0, vw);
                                handle_slider_drag(&mut state, &mut detents, 0.0, vw, ev.x, shift, host);
                            }
                            HitAction::SetFilter(fi) => {
                                state.filter = match fi {
                                    1 => FilterTab::Shaders,
                                    2 => FilterTab::Video,
                                    3 => FilterTab::Images,
                                    4 => FilterTab::Scenes,
                                    _ => FilterTab::All,
                                };
                            }
                            HitAction::ToggleSearch | HitAction::FocusSearch => {
                                state.search_open = !state.search_open;
                            }
                            HitAction::ToggleImport | HitAction::FocusImport => {
                                if let Ok(picked) = host.open_file_dialog(
                                    Some("Import Wallpaper or Shader"),
                                    Some("png,jpg,jpeg,mp4,mov,webm,wgsl,fs,glsl,hex,gpl,pkg"),
                                ) {
                                    import_dropped_or_picked_path(&picked, &mut state, &mut sources, env);
                                } else {
                                    state.import_open = !state.import_open;
                                }
                            }
                            HitAction::SelectMonitor(idx) => {
                                if let Some(m) = state.monitors.get(idx) {
                                    state.target_display = m.id.clone();
                                    persist_gui_config(&state, None, env);
                                }
                            }
                            HitAction::TargetAll => {
                                state.target_display = "all".to_string();
                                persist_gui_config(&state, None, env);
                            }
                            HitAction::SetFit(fi) => {
                                state.fit_mode = match fi {
                                    1 => FitMode::Fit,
                                    2 => FitMode::Stretch,
                                    _ => FitMode::Fill,
                                };
                                persist_gui_config(&state, None, env);
                            }
                            HitAction::SetRenderScale(ri) => {
                                state.render_scale = match ri {
                                    0 => 0.50,
                                    2 => 1.00,
                                    _ => 0.75,
                                };
                                persist_gui_config(&state, None, env);
                            }
                            HitAction::SetFps(fps) => {
                                state.fps_limit = clamp_fps(fps as i32) as u32;
                                persist_gui_config(&state, None, env);
                            }
                            HitAction::TogglePauseFs => {
                                state.pause_fullscreen = !state.pause_fullscreen;
                                persist_gui_config(&state, None, env);
                            }
                            HitAction::TogglePauseBat => {
                                state.pause_battery = !state.pause_battery;
                                persist_gui_config(&state, None, env);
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
            && now.duration_since(last_preview_tick) >= Duration::from_millis(16)
        {
            last_preview_tick = now;
            if let Some(sid) = sources
                .get(state.selected_idx)
                .and_then(|s| match_builtin_shader_id(&s.target))
            {
                let pw = 640u32;
                let ph = 360u32;
                let t = start_t.elapsed().as_secs_f32();
                if let Some(rgba) =
                    render_gpu_shader_hero(sid, state.fx_speed, pw, ph, t, preview_slot, host, env)
                {
                    let _ = pres.upload_image(1, &rgba, pw, ph);
                    state.hero_image_id = 1;
                    state.wallpaper_luma = sample_luma_8x8(&rgba, pw, ph);
                    state.bottom_left_luma = sample_bottom_left_luma(&rgba, pw, ph);
                    preview_slot = (preview_slot + 1) % bp_host::BP_PREVIEW_SLOTS;
                }
            }
        }

        if now.duration_since(last_ipc_poll) >= Duration::from_secs(2) {
            last_ipc_poll = now;
            sync_daemon_telemetry(&ga.socket_path, host, &mut state);
        }

        state.motion.step(dt, state.ipc_busy);
        let (frame, hits) = views::build_frame(&state, dt);
        last_hits = hits;
        if let Err(rc) = pres.present(&frame, state.ui_scale) {
            let _ = writeln!(err, "GUI present failed (code {rc})");
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }

    host.preview_release();
    0
}

#[allow(dead_code)]
fn _keep_json_cap_used() -> u64 {
    MAX_JSON_FILE_BYTES
}
