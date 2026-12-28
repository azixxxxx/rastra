//! Zero-readback Live WYSIWYG Studio Preview Engine & Background GPU Shader Thumbnail Baker
//! (`ADR-0010 D4/D5`).
//!
//! Renders Shader -> FX, Uploaded Image -> FX, and Local Video Frame -> FX directly on the
//! UI presenter GPU (`Presenter::render_preview_ex`) using the canonical 256-byte `FxParams v2`
//! buffer, updating `GuiState::set_wallpaper_luma` for live `AUTO ADAPT TO WALLPAPER`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

use bp_core::binary::{ascii_lower, read_file_capped};
use bp_core::config::PersistedFxConfig;
use bp_core::depth_engine::{DEPTH_MAP_H, DEPTH_MAP_W};
use bp_core::effects::{
    FX_PARAMS_BYTES, FxConfigV2, FxMode as CoreFxMode, fx_v2_is_active,
    generate_fx_shader_for_mode, is_animated_v2, pack_fx_params_v2,
};
use bp_core::shader::{
    ShaderPayload, compile_custom_shader_for_os, compile_library_shader_for_os,
    pack_shader_params, shader_source_for_os,
};
use bp_host::{
    BP_CAP_OFFSCREEN_GPU, BP_CAP_PREVIEW_RGBA, BP_CAP_SCALED_DECODE, BP_OK, LiveHost,
    WallpaperHost, has_cap,
};
use bp_ui::state::{ActiveDrag, FxMode, GuiState, GuiView, ItemKind, LiveFxId, StudioFxId};
use bp_ui::theme::{ThemeId, sample_bottom_left_luma, sample_luma_8x8};
use bp_ui::virtual_grid::{AssetId, asset_id_from_key};
use bp_ui::{Presenter, PreviewRequest, artwork};

use crate::commands::{AppEnv, match_builtin_shader_id};
use crate::gui::apply_worker::{
    existing_cached_master, extra_source_master_cache_path, wallhaven_master_cache_path,
};
use crate::gui::thumb_cache::{HERO_IMAGE_SLOT, THUMB_DECODE_H, THUMB_DECODE_W};
use crate::gui::wake_signal::WakeSignal;
use crate::gui::{LibrarySource, build_effective_fx_config};

pub(crate) const STUDIO_PREVIEW_MIN_W: u32 = 640;
pub(crate) const STUDIO_PREVIEW_MIN_H: u32 = 360;
pub(crate) const STUDIO_PREVIEW_MAX_W: u32 = 1920;
pub(crate) const STUDIO_PREVIEW_MAX_H: u32 = 1200;
/// Bounded LRU capacity for compiled WGSL/MSL/HLSL shaders inside `StudioPreviewEngine`.
pub(crate) const SHADER_CACHE_CAP: usize = 10;
/// 4K Studio master decode ceiling (`ADR-0011`: eliminates "144p" upscaling forever).
pub(crate) const STUDIO_IMAGE_MAX_W: u32 = 3840;
pub(crate) const STUDIO_IMAGE_MAX_H: u32 = 2160;
pub(crate) const MAX_CUSTOM_WGSL_BYTES: u64 = 512 * 1024;
const BAKER_DROP_GRACE: Duration = Duration::from_millis(400);

/// Compute physical pixel render dimensions for the Studio preview canvas (`ADR-0011`).
///
/// Computes a single uniform fit scale into `STUDIO_PREVIEW_MAX_W x STUDIO_PREVIEW_MAX_H`
/// BEFORE applying the transient `0.75x` drag multiplier, preserving viewport aspect ratio
/// and restoring `0.75x` drag downscaling on 5K/ultrawide displays (`D04-P1-2`).
pub(crate) fn studio_preview_dims(
    viewport_w: f32,
    viewport_h: f32,
    ui_scale: f32,
    dragging: bool,
) -> (u32, u32) {
    let scale = if ui_scale.is_finite() {
        ui_scale.clamp(0.5, 8.0)
    } else {
        1.0
    };
    let vw = if viewport_w.is_finite() && viewport_w > 1.0 {
        viewport_w
    } else {
        1280.0
    };
    let vh = if viewport_h.is_finite() && viewport_h > 1.0 {
        viewport_h
    } else {
        760.0
    };
    let phys_w = vw * scale;
    let phys_h = vh * scale;
    let fit = (STUDIO_PREVIEW_MAX_W as f32 / phys_w)
        .min(STUDIO_PREVIEW_MAX_H as f32 / phys_h)
        .min(1.0);
    let drag_mul = if dragging { 0.75 } else { 1.0 };
    let total = fit * drag_mul;
    let w = ((phys_w * total).round() as u32)
        .clamp(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MAX_W)
        & !1;
    let h = ((phys_h * total).round() as u32)
        .clamp(STUDIO_PREVIEW_MIN_H, STUDIO_PREVIEW_MAX_H)
        & !1;
    (w.max(STUDIO_PREVIEW_MIN_W), h.max(STUDIO_PREVIEW_MIN_H))
}

/// Map a viewport-normalized A/B split position (`0..1`) into source-texture UV space when
/// `BP_UI_FLAG_IMAGE_COVER` crops a wider preview texture horizontally into the viewport
/// (e.g. a `16:9` photo on a `16:10` display). Guarantees 0.0px alignment between the GPU
/// split shader boundary and the floating UI hairline across the full `0.05..0.95` range.
pub(crate) fn map_viewport_split_to_cover_uv(
    split_vp: f32,
    target_w: u32,
    target_h: u32,
    viewport_w: f32,
    viewport_h: f32,
) -> f32 {
    let s = if split_vp.is_finite() {
        split_vp.clamp(0.0, 1.0)
    } else {
        0.5
    };
    if target_w == 0
        || target_h == 0
        || !viewport_w.is_finite()
        || !viewport_h.is_finite()
        || viewport_w <= 1.0
        || viewport_h <= 1.0
    {
        return s;
    }
    let src_aspect = target_w as f32 / target_h as f32;
    let vp_aspect = viewport_w / viewport_h;
    if src_aspect > vp_aspect + 1e-4 {
        let visible_frac = (vp_aspect / src_aspect).clamp(0.05, 1.0);
        (0.5 + (s - 0.5) * visible_frac).clamp(0.0, 1.0)
    } else {
        s
    }
}

/// Compute aspect-preserving Studio FX target dimensions for an image source `(src_w, src_h)`.
///
/// Matches the source photo's exact aspect ratio within `STUDIO_PREVIEW_MAX_W x STUDIO_PREVIEW_MAX_H`
/// so Pass 2 FX (`fx_fs`) never stretches portrait, square, or 21:9 photos before UI `COVER`
/// crops cleanly to the viewport (`D04-P1-1`).
pub(crate) fn studio_image_fx_dims(
    viewport_w: f32,
    viewport_h: f32,
    ui_scale: f32,
    dragging: bool,
    src_w: u32,
    src_h: u32,
) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return studio_preview_dims(viewport_w, viewport_h, ui_scale, dragging);
    }
    let (vp_w, vp_h) = studio_preview_dims(viewport_w, viewport_h, ui_scale, false);
    let sw = src_w as f32;
    let sh = src_h as f32;
    let cover_s = (vp_w as f32 / sw).max(vp_h as f32 / sh);
    let cap_s = (STUDIO_PREVIEW_MAX_W as f32 / sw).min(STUDIO_PREVIEW_MAX_H as f32 / sh);
    let drag_mul = if dragging { 0.75 } else { 1.0 };
    let mut s = cover_s.min(cap_s) * drag_mul;
    let min_dim = (sw * s).max(sh * s);
    if min_dim < STUDIO_PREVIEW_MIN_H as f32 {
        let boost = (STUDIO_PREVIEW_MIN_H as f32 / min_dim).min(cap_s / s.max(1e-6));
        s *= boost;
    }
    let w = ((sw * s).round() as u32).clamp(64, STUDIO_PREVIEW_MAX_W) & !1;
    let h = ((sh * s).round() as u32).clamp(64, STUDIO_PREVIEW_MAX_H) & !1;
    (w.max(64), h.max(64))
}

/// Compact `<= 512x288` RGBA copy of a decoded Studio hero for Tier-2 depth-map generation
/// (`~576 KiB` instead of holding a 33 MiB 4K CPU buffer in RAM).
pub(crate) fn downsample_rgba_for_depth(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    if w == 0 || h == 0 || rgba.len() < (w as usize).saturating_mul(h as usize).saturating_mul(4) {
        return (Vec::new(), 0, 0);
    }
    if w <= DEPTH_MAP_W && h <= DEPTH_MAP_H {
        return (rgba[..(w as usize * h as usize * 4)].to_vec(), w, h);
    }
    let tw = DEPTH_MAP_W;
    let th = DEPTH_MAP_H;
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
    for y in 0..th {
        let sy = ((y as u64) * (h as u64) / (th as u64)).min((h - 1) as u64) as usize;
        for x in 0..tw {
            let sx = ((x as u64) * (w as u64) / (tw as u64)).min((w - 1) as u64) as usize;
            let si = (sy * (w as usize) + sx) * 4;
            let di = ((y as usize) * (tw as usize) + (x as usize)) * 4;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    (out, tw, th)
}

/// Map any 97-FX [`StudioFxId`] directly to its core [`CoreFxMode`], if it is a primary mode.
pub(crate) fn studio_fx_id_to_core_mode(id: StudioFxId) -> Option<CoreFxMode> {
    bp_ui::studio_fx_desc(id)
        .core_mode_code
        .map(|code| CoreFxMode::from_code(i32::from(code)))
}

/// Map a Living-Photo [`LiveFxId`] to its core [`CoreFxMode`].
pub(crate) fn live_fx_id_to_core_mode(id: LiveFxId) -> CoreFxMode {
    match id {
        LiveFxId::Living => CoreFxMode::LivingScene,
        LiveFxId::Water => CoreFxMode::WaterFlow,
        LiveFxId::Sunbeams => CoreFxMode::Sunbeams,
        LiveFxId::Breeze => CoreFxMode::Breeze,
        LiveFxId::Particles => CoreFxMode::Particles,
        LiveFxId::Twinkle => CoreFxMode::Twinkle,
    }
}

/// Map a core [`CoreFxMode`] to its [`LiveFxId`], if it is one of the 6 Living-Photo modes.
pub(crate) fn core_mode_to_live_fx_id(m: CoreFxMode) -> Option<LiveFxId> {
    match m {
        CoreFxMode::LivingScene => Some(LiveFxId::Living),
        CoreFxMode::WaterFlow => Some(LiveFxId::Water),
        CoreFxMode::Sunbeams => Some(LiveFxId::Sunbeams),
        CoreFxMode::Breeze => Some(LiveFxId::Breeze),
        CoreFxMode::Particles => Some(LiveFxId::Particles),
        CoreFxMode::Twinkle => Some(LiveFxId::Twinkle),
        _ => None,
    }
}

/// Map a core [`CoreFxMode`] back onto the corresponding [`StudioFxId`] for Studio UI sync.
pub(crate) fn core_mode_to_studio_fx_id(m: CoreFxMode) -> StudioFxId {
    if let Ok(code) = u8::try_from(m.code()) {
        bp_ui::studio_fx_from_core_code(code).unwrap_or(StudioFxId::Clean)
    } else {
        StudioFxId::Clean
    }
}

/// Map legacy 5-mode UI enum onto [`StudioFxId`].
pub(crate) fn legacy_ui_mode_to_studio_fx_id(m: FxMode) -> StudioFxId {
    match m {
        FxMode::Clean => StudioFxId::Clean,
        FxMode::Ascii => StudioFxId::Ascii,
        FxMode::Halftone => StudioFxId::Halftone,
        FxMode::Dither => StudioFxId::BayerDither,
        FxMode::Quantize => StudioFxId::Quantize,
    }
}

/// Build the full 256-byte [`FxConfigV2`] driven by Studio UI controls + persisted base config.
pub(crate) fn build_studio_fx_v2(
    state: &GuiState,
    base: &PersistedFxConfig,
    fx_touched: bool,
) -> FxConfigV2 {
    if !fx_touched {
        let mut v2 = FxConfigV2::from(base);
        v2.speed = state.fx_speed.clamp(0.1, 4.0);
        return v2;
    }
    let base_cfg = build_effective_fx_config(state, base, fx_touched);
    let mut v2 = FxConfigV2::from(&base_cfg);
    let fs = &state.fx_state;
    v2.matrix_rain = fs.matrix_rain || base_cfg.mode == CoreFxMode::MatrixRain;
    v2.blur_radius = fs.blur_radius;
    v2.frost_jitter = fs.frost_jitter;
    v2.tilt_focus = fs.tilt_focus;
    v2.radial_strength = fs.radial_strength;
    if fs.bloom_strength > 0.0001 {
        v2.base.bloom = v2.base.bloom.max(fs.bloom_strength);
    }
    v2.halation = fs.halation_strength;
    v2.orton_mix = fs.orton_mix;
    v2.liquid_amp = fs.liquid_amp;
    v2.kaleido_segments = fs.kaleido_segments;
    v2.vhs_amount = fs.vhs_amount;
    if fs.glitch_amount > 0.0001 {
        v2.base.glitch = v2.base.glitch.max(fs.glitch_amount);
    }
    v2.duotone_mix = fs.duotone_mix;
    v2.posterize_levels = fs.posterize_levels;
    v2.ink_edge = fs.ink_edge;
    v2.thermal_mix = fs.thermal_mix;
    v2.mosaic_size = fs.mosaic_size;
    v2.motion = fs.motion.clamp(0.0, 1.0);
    v2.param_a = fs.param_a.clamp(0.0, 1.0);
    v2.param_b = fs.param_b.clamp(0.0, 1.0);
    v2.param_c = fs.param_c.clamp(0.0, 1.0);
    v2.speed = state.fx_speed.clamp(0.1, 4.0);
    v2
}

/// Cache file path for a GPU-rendered built-in shader thumbnail (`640x360`, v2.1.0 sharpened).
pub(crate) fn shader_thumb_path(cache_root: &Path, shader_id: &str) -> PathBuf {
    let safe: String = shader_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    cache_root.join("shader_thumbs_v3").join(format!("{safe}.png"))
}

fn finish_preview_render(
    last_sig: &mut Option<PreviewSignature>,
    sig: PreviewSignature,
    needs_animation: &mut bool,
    pending: bool,
) {
    if pending {
        *needs_animation = true;
    } else {
        *last_sig = Some(sig);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreviewSignature {
    asset_id: AssetId,
    fx_bytes: [u8; FX_PARAMS_BYTES],
    fx_active: bool,
    speed_bits: u32,
    source_slot: u32,
    width: u32,
    height: u32,
    depth_active: bool,
}

enum ResolvedPreviewSource {
    BuiltinShader(String),
    CustomShader(String),
    UploadedSlot(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FileMetaStamp {
    len: u64,
    modified_ns: u128,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct CustomShaderError {
    stamp: Option<FileMetaStamp>,
    content_hash: u64,
    message: String,
}

pub(crate) fn file_meta_stamp(path: &str) -> Option<FileMetaStamp> {
    let meta = fs::metadata(path).ok()?;
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some(FileMetaStamp {
        len: meta.len(),
        modified_ns,
    })
}

pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub(crate) fn compact_shader_err(msg: &str) -> String {
    let first = msg.lines().next().unwrap_or("compile failed").trim();
    first.chars().take(72).collect()
}

/// Stateful live Studio WYSIWYG preview engine managing GPU Pass 1 + Pass 2 caching,
/// crisp full-resolution physical canvas rendering, and Tier-2 AI 2.5D depth binding.
pub(crate) struct StudioPreviewEngine {
    shader_cache: HashMap<String, ShaderPayload>,
    shader_lru_order: VecDeque<String>,
    custom_shader_stamps: HashMap<String, (FileMetaStamp, u64)>,
    custom_shader_errors: HashMap<String, (Option<FileMetaStamp>, u64, String)>,
    custom_shader_error_order: VecDeque<String>,
    builtin_shader_errors: HashMap<String, String>,
    reported_shader_error: Option<(String, Option<FileMetaStamp>, u64)>,
    #[cfg(test)]
    pub(crate) custom_compile_attempts: usize,
    is_windows: bool,
    sync_local_decode: bool,
    async_shader_compile: bool,
    uploaded_hero: Option<(AssetId, u32, u32)>,
    hero_is_master: bool,
    hero_luma: Option<(AssetId, f32, f32)>,
    preview_target_active: bool,
    hero_depth_sample: Option<(AssetId, Vec<u8>, u32, u32)>,
    uploaded_depth_asset: Option<AssetId>,
    last_sig: Option<PreviewSignature>,
    fallback_buf: Vec<u8>,
}

impl StudioPreviewEngine {
    pub(crate) fn new(is_windows: bool) -> Self {
        Self {
            shader_cache: HashMap::new(),
            shader_lru_order: VecDeque::new(),
            custom_shader_stamps: HashMap::new(),
            custom_shader_errors: HashMap::new(),
            custom_shader_error_order: VecDeque::new(),
            builtin_shader_errors: HashMap::new(),
            reported_shader_error: None,
            #[cfg(test)]
            custom_compile_attempts: 0,
            is_windows,
            sync_local_decode: false,
            async_shader_compile: false,
            uploaded_hero: None,
            hero_is_master: false,
            hero_luma: None,
            preview_target_active: false,
            hero_depth_sample: None,
            uploaded_depth_asset: None,
            last_sig: None,
            fallback_buf: Vec::new(),
        }
    }

    /// Enable synchronous local image / video poster decode ONLY for one-shot headless renders
    /// that have no interactive event loop. Interactive mode keeps this `false` (`D04-P1-8`) so
    /// 4K local decode & `ffmpeg` poster extraction always run off-thread in `MasterResolver`.
    pub(crate) fn set_sync_local_decode(&mut self, allow: bool) {
        self.sync_local_decode = allow;
    }

    /// Enable non-blocking off-thread shader compilation for live interactive Studio (`O2.4`).
    /// When enabled, `render_studio` never blocks the UI thread on custom `.wgsl` file I/O,
    /// Naga compilation, or transient CPU readback fallbacks.
    pub(crate) fn set_async_shader_compile(&mut self, allow: bool) {
        self.async_shader_compile = allow;
    }

    /// Return `(asset_id, key, is_custom_path)` when the current Studio selection is a shader
    /// that can be compiled off-thread by `MasterResolver`.
    pub(crate) fn shader_compile_target(
        &self,
        sel_id: Option<AssetId>,
        state: &GuiState,
        sources_by_id: &HashMap<AssetId, LibrarySource>,
    ) -> Option<(AssetId, String, bool)> {
        let Some(aid) = sel_id else {
            return Some((0, default_theme_shader(state.theme_id).into(), false));
        };
        let Some(src) = sources_by_id.get(&aid) else {
            return Some((aid, default_theme_shader(state.theme_id).into(), false));
        };
        if let Some(sid) = match_builtin_shader_id(&src.target) {
            return Some((aid, sid.to_string(), false));
        }
        if ascii_lower(&src.target).ends_with(".wgsl") && Path::new(&src.target).is_file() {
            return Some((aid, src.target.clone(), true));
        }
        None
    }

    fn touch_shader_lru(&mut self, key: &str) {
        if let Some(pos) = self.shader_lru_order.iter().position(|k| k == key) {
            if pos + 1 < self.shader_lru_order.len()
                && let Some(existing) = self.shader_lru_order.remove(pos)
            {
                self.shader_lru_order.push_back(existing);
            }
        } else if self.shader_cache.contains_key(key) {
            self.shader_lru_order.push_back(key.to_string());
        }
    }

    fn insert_shader_lru(&mut self, key: String, payload: ShaderPayload) {
        if let Some(pos) = self.shader_lru_order.iter().position(|k| k == &key) {
            self.shader_lru_order.remove(pos);
        }
        self.shader_lru_order.push_back(key.clone());
        self.shader_cache.insert(key, payload);
        while self.shader_cache.len() > SHADER_CACHE_CAP {
            if let Some(oldest) = self.shader_lru_order.pop_front() {
                self.shader_cache.remove(&oldest);
                self.custom_shader_stamps.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn remove_shader_lru(&mut self, key: &str) {
        self.shader_cache.remove(key);
        if let Some(pos) = self.shader_lru_order.iter().position(|k| k == key) {
            self.shader_lru_order.remove(pos);
        }
    }

    fn insert_custom_shader_error(
        &mut self,
        key: String,
        stamp: Option<FileMetaStamp>,
        content_hash: u64,
        msg: String,
    ) {
        if let Some(pos) = self.custom_shader_error_order.iter().position(|k| k == &key) {
            self.custom_shader_error_order.remove(pos);
        }
        self.custom_shader_error_order.push_back(key.clone());
        self.custom_shader_errors
            .insert(key, (stamp, content_hash, msg));
        while self.custom_shader_errors.len() > SHADER_CACHE_CAP {
            if let Some(oldest) = self.custom_shader_error_order.pop_front() {
                self.custom_shader_errors.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn remove_custom_shader_error(&mut self, key: &str) {
        self.custom_shader_errors.remove(key);
        if let Some(pos) = self.custom_shader_error_order.iter().position(|k| k == key) {
            self.custom_shader_error_order.remove(pos);
        }
    }

    /// Returns `true` when `key` is already compiled (or has a current cached compile error) so
    /// the UI thread does not need to schedule another background compile job.
    pub(crate) fn has_compiled_shader(&mut self, key: &str, is_custom_path: bool) -> bool {
        if !is_custom_path {
            if self.builtin_shader_errors.contains_key(key) {
                return true;
            }
            let hit = self.shader_cache.contains_key(key);
            if hit {
                self.touch_shader_lru(key);
            }
            return hit;
        }
        let cur_stamp = file_meta_stamp(key);
        if let Some((cached_stamp, _, _)) = self.custom_shader_errors.get(key)
            && *cached_stamp == cur_stamp
        {
            return true;
        }
        if let Some((prev_stamp, _)) = self.custom_shader_stamps.get(key)
            && Some(*prev_stamp) != cur_stamp
        {
            self.remove_shader_lru(key);
            return false;
        }
        let hit = self.shader_cache.contains_key(key);
        if hit {
            self.touch_shader_lru(key);
        }
        hit
    }

    /// Install an off-thread compiled shader payload or cached compile error (`O2.4`).
    /// Returns `Some(status_msg)` if a new compile error should be surfaced in the toast.
    /// Pass `report_error = false` for stale results so future toasts are never suppressed.
    pub(crate) fn install_compiled_shader(
        &mut self,
        key: String,
        is_custom_path: bool,
        stamp: Option<FileMetaStamp>,
        content_hash: u64,
        result: Result<ShaderPayload, String>,
        report_error: bool,
    ) -> Option<String> {
        match result {
            Ok(payload) => {
                if is_custom_path {
                    self.remove_custom_shader_error(&key);
                    if let Some(st) = stamp {
                        self.custom_shader_stamps.insert(key.clone(), (st, content_hash));
                    }
                } else {
                    self.builtin_shader_errors.remove(&key);
                }
                if self
                    .reported_shader_error
                    .as_ref()
                    .is_some_and(|(p, _, _)| p == &key)
                {
                    self.reported_shader_error = None;
                }
                self.insert_shader_lru(key, payload);
                self.last_sig = None;
                None
            }
            Err(msg) => {
                if is_custom_path {
                    self.insert_custom_shader_error(key.clone(), stamp, content_hash, msg.clone());
                } else {
                    if self.builtin_shader_errors.len() >= SHADER_CACHE_CAP
                        && !self.builtin_shader_errors.contains_key(&key)
                        && let Some(first) = self.builtin_shader_errors.keys().next().cloned()
                    {
                        self.builtin_shader_errors.remove(&first);
                    }
                    self.builtin_shader_errors.insert(key.clone(), msg.clone());
                }
                if report_error {
                    let err_key = (key, stamp, content_hash);
                    if self.reported_shader_error.as_ref() != Some(&err_key) {
                        self.reported_shader_error = Some(err_key);
                        return Some(format!("SHADER ERR: {msg}"));
                    }
                }
                None
            }
        }
    }

    /// Returns `true` when `aid` is already uploaded at full master resolution in `HERO_IMAGE_SLOT`.
    pub(crate) fn has_master_hero(&self, aid: AssetId) -> bool {
        self.hero_is_master && self.uploaded_hero.is_some_and(|(id, _, _)| id == aid)
    }

    /// Resolve an already-on-disk local image or cached master file path without performing any
    /// image decode or `ffmpeg` work on the UI thread (`D04-P1-8`).
    pub(crate) fn resolve_local_master_path(
        src: &LibrarySource,
        is_video: bool,
        env: &AppEnv,
    ) -> Option<PathBuf> {
        src.local_image
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| src.cached_object_path.clone().filter(|p| p.is_file()))
            .or_else(|| {
                src.wallhaven_item.as_ref().and_then(|(id, url)| {
                    existing_cached_master(&wallhaven_master_cache_path(id, url, env))
                })
            })
            .or_else(|| {
                src.extra_source_item.as_ref().and_then(|(id, url)| {
                    existing_cached_master(&extra_source_master_cache_path(id, url, env))
                })
            })
            .or_else(|| {
                if !is_video && !src.target.is_empty() && Path::new(&src.target).is_file() {
                    Some(PathBuf::from(&src.target))
                } else {
                    None
                }
            })
    }

    pub(crate) fn invalidate(&mut self) {
        self.last_sig = None;
    }

    /// Returns the `AssetId` currently occupying `HERO_IMAGE_SLOT`, if any.
    pub(crate) fn uploaded_hero_id(&self) -> Option<AssetId> {
        self.uploaded_hero.map(|(id, _, _)| id)
    }

    /// Release `HERO_IMAGE_SLOT`, Tier-2 depth texture, and CPU fallback buffer when navigating
    /// away from `GuiView::Studio` (or purging a Studio hero) so native presenters reclaim
    /// full-res preview render targets (`base_tex` / `out_tex`).
    pub(crate) fn release_hero(&mut self, pres: &mut Presenter, state: &mut GuiState) {
        pres.free_image(HERO_IMAGE_SLOT);
        if let Err(rc) = pres.upload_depth_r8(None, 0, 0) {
            eprintln!("rastra: clear depth texture failed (code {rc})");
        }
        self.uploaded_hero = None;
        self.hero_is_master = false;
        self.hero_luma = None;
        self.preview_target_active = false;
        self.hero_depth_sample = None;
        self.uploaded_depth_asset = None;
        self.last_sig = None;
        self.fallback_buf = Vec::new();
        if state.hero_image_id == HERO_IMAGE_SLOT {
            state.hero_image_id = state
                .effective_selected_id()
                .and_then(|aid| state.items.iter().find(|it| it.id == aid))
                .map(|it| it.thumb_image_id)
                .filter(|&slot| slot >= 2)
                .unwrap_or(0);
        }
    }

    /// Forget a cached hero image for `aid` (e.g. after `APPLY` caches a 4K master on disk so
    /// Studio upgrades out of a synthetic placeholder on the next frame).
    pub(crate) fn forget_hero(&mut self, aid: AssetId) {
        if self.uploaded_hero.is_some_and(|(id, _, _)| id == aid) {
            self.uploaded_hero = None;
            self.hero_is_master = false;
            self.hero_luma = None;
            self.hero_depth_sample = None;
            self.last_sig = None;
        }
    }

    pub(crate) fn set_uploaded_depth(&mut self, aid: Option<AssetId>) {
        if self.uploaded_depth_asset != aid {
            self.uploaded_depth_asset = aid;
            self.last_sig = None;
        }
    }

    pub(crate) fn uploaded_depth_asset(&self) -> Option<AssetId> {
        self.uploaded_depth_asset
    }

    /// Return the compact `<= 512x288` RGBA sample of the active uploaded hero for depth computation.
    pub(crate) fn hero_depth_sample(&self, aid: AssetId) -> Option<(&[u8], u32, u32)> {
        if !self.hero_is_master {
            return None;
        }
        self.hero_depth_sample
            .as_ref()
            .filter(|(id, rgba, _, _)| *id == aid && !rgba.is_empty())
            .map(|(_, rgba, w, h)| (rgba.as_slice(), *w, *h))
    }

    /// Upload a freshly resolved 4K master directly into `HERO_IMAGE_SLOT` and refresh the
    /// compact depth sample so Studio switches seamlessly from thumb placeholder to 4K master.
    pub(crate) fn install_resolved_master(
        &mut self,
        pres: &mut Presenter,
        aid: AssetId,
        rgba: &[u8],
        w: u32,
        h: u32,
    ) -> bool {
        if pres.upload_image(HERO_IMAGE_SLOT, rgba, w, h).is_err() {
            return false;
        }
        self.uploaded_hero = Some((aid, w, h));
        self.hero_is_master = true;
        self.preview_target_active = false;
        let luma = sample_luma_8x8(rgba, w, h);
        let bl = sample_bottom_left_luma(rgba, w, h);
        self.hero_luma = Some((aid, luma, bl));
        let (sample, sw, sh) = downsample_rgba_for_depth(rgba, w, h);
        self.hero_depth_sample = if !sample.is_empty() {
            Some((aid, sample, sw, sh))
        } else {
            None
        };
        if self.uploaded_depth_asset == Some(aid) {
            // Recompute depth on crisp 4K master rather than keeping any thumb-derived map.
            self.uploaded_depth_asset = None;
        }
        self.last_sig = None;
        true
    }

    /// Render the initial hero backdrop for headless mode (`sync_local_decode == true`) or
    /// bind an instant zero-cost placeholder / resident thumbnail in interactive mode (`O2.4`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upload_initial_hero(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        sources_by_id: &HashMap<AssetId, LibrarySource>,
        base_fx: &PersistedFxConfig,
        fx_touched: bool,
        host: &dyn WallpaperHost,
        env: &AppEnv,
    ) {
        if !self.sync_local_decode {
            // Interactive startup (`O2.4`): NEVER run synchronous `render_studio()` or full-res
            // `synth_*` CPU generation before first Present. Immediately reuse a resident
            // thumbnail slot if present, or leave `hero_image_id = 0` for the instant GPU gradient.
            if let Some(aid) = state.effective_selected_id()
                && let Some(item) = state.items.iter().find(|it| it.id == aid)
                && item.thumb_image_id >= 2
            {
                state.hero_image_id = item.thumb_image_id;
            }
            return;
        }

        let w = (state.viewport_w as u32).clamp(320, 1280);
        let h = (state.viewport_h as u32).clamp(180, 720);

        if state.view == GuiView::Studio {
            let _ = self.render_studio(
                pres,
                state,
                sources_by_id,
                base_fx,
                fx_touched,
                2.0,
                true,
                host,
                env,
            );
            if state.hero_image_id != 0 {
                return;
            }
        }

        let hero_rgba = if state.view == GuiView::Studio {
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

        match pres.upload_image(HERO_IMAGE_SLOT, &hero_rgba, w, h) {
            Ok(()) => {
                self.uploaded_hero = None;
                self.hero_is_master = false;
                self.hero_luma = None;
                self.preview_target_active = false;
                self.hero_depth_sample = None;
                self.uploaded_depth_asset = None;
                self.last_sig = None;
                state.hero_image_id = HERO_IMAGE_SLOT;
                let luma = sample_luma_8x8(&hero_rgba, w, h);
                let bl = sample_bottom_left_luma(&hero_rgba, w, h);
                state.set_wallpaper_luma(luma, bl);
            }
            Err(rc) => {
                eprintln!("rastra: initial hero upload_image failed (code {rc})");
            }
        }
    }

    /// Render the live Studio WYSIWYG canvas for ANY selected Shader, Image, or Local Video
    /// with live 28-FX post-processing BEFORE pressing `APPLY`.
    ///
    /// Returns `true` when the active source or FX is animated and requires periodic ticks.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_studio(
        &mut self,
        pres: &mut Presenter,
        state: &mut GuiState,
        sources_by_id: &HashMap<AssetId, LibrarySource>,
        base_fx: &PersistedFxConfig,
        fx_touched: bool,
        time_sec: f32,
        force: bool,
        host: &dyn WallpaperHost,
        env: &AppEnv,
    ) -> bool {
        let sel_id = state.effective_selected_id();
        let dragging = state.active_drag != ActiveDrag::None;
        let (render_w, render_h) = studio_preview_dims(
            state.viewport_w,
            state.viewport_h,
            state.ui_scale,
            dragging,
        );
        let depth_active =
            state.depth_ai_enabled && sel_id.is_some() && self.uploaded_depth_asset == sel_id;

        let mut fx_v2 = build_studio_fx_v2(state, base_fx, fx_touched);
        if depth_active {
            fx_v2.depth_mode = 1.0;
            if fx_v2.living_depth_strength <= 0.001 {
                fx_v2.living_depth_strength = 0.85;
            }
        } else {
            fx_v2.depth_mode = 0.0;
        }
        let fx_active = fx_v2_is_active(&fx_v2) || fx_v2.base.split_enabled || depth_active;
        let fx_animated = fx_active && is_animated_v2(&fx_v2);

        // If transitioning from FX-active (preview target populated) back to Clean image, clear the
        // cached hero slot once so `resolve_source` re-uploads `HERO_IMAGE_SLOT` and clears the
        // native preview target (allowing UI `BP_UI_FLAG_IMAGE_COVER` to sample slot 1 directly).
        if !fx_active
            && self.preview_target_active
            && let Some(aid) = sel_id
        {
            self.forget_hero(aid);
        }

        let resolved = self.resolve_source(sel_id, state, sources_by_id, pres, host, env);
        let (is_shader, src_slot) = match &resolved {
            ResolvedPreviewSource::BuiltinShader(_) | ResolvedPreviewSource::CustomShader(_) => (true, 0),
            ResolvedPreviewSource::UploadedSlot(slot) => (false, *slot),
        };
        let mut needs_animation = is_shader || fx_animated;
        let (target_w, target_h) = match &resolved {
            ResolvedPreviewSource::UploadedSlot(slot) if fx_active => {
                let (sw, sh) = if *slot == HERO_IMAGE_SLOT {
                    self.uploaded_hero.map(|(_, w, h)| (w, h)).unwrap_or((render_w, render_h))
                } else {
                    sel_id
                        .and_then(|aid| state.items.iter().find(|it| it.id == aid))
                        .map(|it| {
                            if it.width > 0 && it.height > 0 {
                                (it.width, it.height)
                            } else {
                                let hr = if it.height_ratio.is_finite() && it.height_ratio > 0.1 {
                                    it.height_ratio
                                } else {
                                    0.5625
                                };
                                (THUMB_DECODE_W, ((THUMB_DECODE_W as f32) * hr).round().max(64.0) as u32)
                            }
                        })
                        .unwrap_or((render_w, render_h))
                };
                studio_image_fx_dims(
                    state.viewport_w,
                    state.viewport_h,
                    state.ui_scale,
                    dragging,
                    sw,
                    sh,
                )
            }
            _ => (render_w, render_h),
        };
        if fx_v2.base.split_enabled {
            fx_v2.base.split_pos = map_viewport_split_to_cover_uv(
                fx_v2.base.split_pos,
                target_w,
                target_h,
                state.viewport_w,
                state.viewport_h,
            );
        }
        let fx_bytes_vec = pack_fx_params_v2(&fx_v2);
        let mut fx_bytes = [0u8; FX_PARAMS_BYTES];
        fx_bytes.copy_from_slice(&fx_bytes_vec[..FX_PARAMS_BYTES]);
        let sig = PreviewSignature {
            asset_id: sel_id.unwrap_or(0),
            fx_bytes,
            fx_active,
            speed_bits: state.fx_speed.to_bits(),
            source_slot: src_slot,
            width: target_w,
            height: target_h,
            depth_active,
        };
        if !force && !needs_animation && self.last_sig.as_ref() == Some(&sig) {
            return false;
        }

        let fx_slice: &[u8] = if fx_active { &fx_bytes } else { &[] };

        match resolved {
            ResolvedPreviewSource::BuiltinShader(sid) => {
                if self.async_shader_compile && !self.shader_cache.contains_key(&sid) {
                    // Show resident thumbnail placeholder instantly while MasterResolver compiles off-thread.
                    if let Some(aid) = sel_id
                        && let Some(it) = state.items.iter().find(|it| it.id == aid)
                        && it.thumb_image_id >= 2
                    {
                        state.hero_image_id = it.thumb_image_id;
                    }
                    return false;
                }
                self.uploaded_hero = None;
                self.hero_is_master = false;
                self.hero_luma = None;
                if let Ok((luma, bl_luma)) = self.render_shader_with_fx(
                    pres,
                    &sid,
                    false,
                    state.fx_speed,
                    fx_v2.effective_mode(),
                    fx_active,
                    depth_active,
                    fx_slice,
                    target_w,
                    target_h,
                    time_sec,
                    host,
                    env,
                ) {
                    let pending = pres.preview_pending();
                    state.hero_image_id = HERO_IMAGE_SLOT;
                    state.set_wallpaper_luma(luma, bl_luma);
                    finish_preview_render(&mut self.last_sig, sig, &mut needs_animation, pending);
                }
            }
            ResolvedPreviewSource::CustomShader(path) => {
                if self.async_shader_compile && !self.has_compiled_shader(&path, true) {
                    if let Some(aid) = sel_id
                        && let Some(it) = state.items.iter().find(|it| it.id == aid)
                        && it.thumb_image_id >= 2
                    {
                        state.hero_image_id = it.thumb_image_id;
                    }
                    return false;
                }
                self.uploaded_hero = None;
                self.hero_is_master = false;
                self.hero_luma = None;
                match self.render_shader_with_fx(
                    pres,
                    &path,
                    true,
                    state.fx_speed,
                    fx_v2.effective_mode(),
                    fx_active,
                    depth_active,
                    fx_slice,
                    target_w,
                    target_h,
                    time_sec,
                    host,
                    env,
                ) {
                    Ok((luma, bl_luma)) => {
                        let pending = pres.preview_pending();
                        if self
                            .reported_shader_error
                            .as_ref()
                            .is_some_and(|(p, _, _)| p == &path)
                        {
                            self.reported_shader_error = None;
                        }
                        state.hero_image_id = HERO_IMAGE_SLOT;
                        state.set_wallpaper_luma(luma, bl_luma);
                        finish_preview_render(
                            &mut self.last_sig,
                            sig,
                            &mut needs_animation,
                            pending,
                        );
                    }
                    Err(Some(err)) => {
                        // D04-P2-8: cache compile failure & halt 30 FPS recompile loop until
                        // the custom `.wgsl` file changes on disk.
                        if state.hero_image_id == HERO_IMAGE_SLOT
                            && self.uploaded_hero_id() != sel_id
                        {
                            state.hero_image_id = 0;
                        }
                        let err_key = (path.clone(), err.stamp, err.content_hash);
                        if self.reported_shader_error.as_ref() != Some(&err_key) {
                            self.reported_shader_error = Some(err_key);
                            state.set_status_error(format!(
                                "SHADER FAILED TO COMPILE — {}",
                                err.message
                            ));
                        }
                        self.last_sig = Some(sig);
                        return false;
                    }
                    Err(None) => {
                        if state.hero_image_id == HERO_IMAGE_SLOT
                            && self.uploaded_hero_id() != sel_id
                        {
                            state.hero_image_id = 0;
                        }
                        self.last_sig = Some(sig);
                        return false;
                    }
                }
            }
            ResolvedPreviewSource::UploadedSlot(slot) => {
                if slot != HERO_IMAGE_SLOT {
                    self.uploaded_hero = None;
                    self.hero_is_master = false;
                    self.hero_luma = None;
                }
                if !fx_active {
                    // Bypass `render_preview_ex` copy pass (`D04-P1-1`): UI `BP_UI_FLAG_IMAGE_COVER`
                    // samples `slot` directly with true source aspect ratio and zero distortion.
                    state.hero_image_id = slot;
                    if let Some((_, luma, bl)) =
                        self.hero_luma.filter(|(id, _, _)| Some(*id) == sel_id)
                    {
                        state.set_wallpaper_luma(luma, bl);
                    } else if let Some(luma) = sel_id
                        .and_then(|aid| state.items.iter().find(|it| it.id == aid))
                        .and_then(|it| it.luma)
                    {
                        state.set_wallpaper_luma(luma, luma);
                    }
                    self.last_sig = Some(sig);
                } else {
                    let fx_src_owned = generate_fx_shader_for_mode(
                        fx_v2.effective_mode(),
                        self.is_windows,
                        depth_active,
                    );
                    let fx_src_opt = Some(fx_src_owned.as_str());
                    if let Ok(luma) = pres.render_preview_ex(&PreviewRequest {
                        shader_src: None,
                        shader_params: &[],
                        source_image_id: slot,
                        fx_src: fx_src_opt,
                        fx_params: fx_slice,
                        width: target_w,
                        height: target_h,
                        time_sec,
                    }) {
                        let pending = pres.preview_pending();
                        self.preview_target_active = true;
                        state.hero_image_id = HERO_IMAGE_SLOT;
                        let est_bl = self
                            .hero_luma
                            .filter(|(id, _, _)| Some(*id) == sel_id)
                            .map(|(_, _, bl)| (bl * 0.65 + luma * 0.35).clamp(0.0, 1.0))
                            .unwrap_or(luma);
                        state.set_wallpaper_luma(luma, est_bl);
                        finish_preview_render(
                            &mut self.last_sig,
                            sig,
                            &mut needs_animation,
                            pending,
                        );
                    }
                }
            }
        }
        needs_animation
    }

    fn resolve_source(
        &mut self,
        sel_id: Option<AssetId>,
        state: &GuiState,
        sources_by_id: &HashMap<AssetId, LibrarySource>,
        pres: &mut Presenter,
        host: &dyn WallpaperHost,
        env: &AppEnv,
    ) -> ResolvedPreviewSource {
        let Some(aid) = sel_id else {
            return ResolvedPreviewSource::BuiltinShader(default_theme_shader(state.theme_id).into());
        };
        let Some(src) = sources_by_id.get(&aid) else {
            return ResolvedPreviewSource::BuiltinShader(default_theme_shader(state.theme_id).into());
        };

        if let Some(sid) = match_builtin_shader_id(&src.target) {
            return ResolvedPreviewSource::BuiltinShader(sid.to_string());
        }
        if ascii_lower(&src.target).ends_with(".wgsl") && Path::new(&src.target).is_file() {
            return ResolvedPreviewSource::CustomShader(src.target.clone());
        }

        // Reuse already-uploaded master hero image/video frame in slot 1 if asset did not change.
        // Only fast-path when `self.hero_is_master` is true (`D04-P1-7`), so a newly cached
        // master or resident thumbnail immediately upgrades out of a synthetic fallback tile.
        if self.hero_is_master
            && let Some((loaded_id, _, _)) = self.uploaded_hero
            && loaded_id == aid
        {
            return ResolvedPreviewSource::UploadedSlot(HERO_IMAGE_SLOT);
        }

        // Resolve local image, cached master, video poster frame, or resident Library thumbnail.
        let item = state.items.iter().find(|it| it.id == aid);
        let is_video = item.is_some_and(|it| it.kind == ItemKind::Video);

        // D04-P1-8: in interactive mode (`sync_local_decode == false`), NEVER run synchronous 4K
        // image decode or `ffmpeg` video poster extraction on the UI thread; immediately preview
        // the resident GPU thumbnail or fallback while `MasterResolver` decodes off-thread.
        if self.sync_local_decode {
            let local_path: Option<PathBuf> = Self::resolve_local_master_path(src, is_video, env)
                .or_else(|| {
                    if is_video && Path::new(&src.target).is_file() {
                        extract_video_poster_frame(
                            Path::new(&src.target),
                            Path::new(&env.catalog_cache_dir()),
                        )
                    } else {
                        None
                    }
                });

            if let Some(path) = local_path
                && let Some((rgba, iw, ih)) = decode_studio_image(&path, host)
                && pres.upload_image(HERO_IMAGE_SLOT, &rgba, iw, ih).is_ok()
            {
                self.uploaded_hero = Some((aid, iw, ih));
                self.hero_is_master = true;
                self.preview_target_active = false;
                self.hero_luma = Some((
                    aid,
                    sample_luma_8x8(&rgba, iw, ih),
                    sample_bottom_left_luma(&rgba, iw, ih),
                ));
                let (sample, sw, sh) = downsample_rgba_for_depth(&rgba, iw, ih);
                self.hero_depth_sample = (!sample.is_empty()).then_some((aid, sample, sw, sh));
                return ResolvedPreviewSource::UploadedSlot(HERO_IMAGE_SLOT);
            }
        }

        // If the card (or standalone saved wallpaper) already has a resident GPU thumbnail slot
        // (2..=128), sample it directly while `MasterResolver` upgrades it to the crisp 4K master.
        let resident_thumb = item
            .map(|it| it.thumb_image_id)
            .filter(|&slot| slot >= 2)
            .or_else(|| {
                state
                    .saved_items
                    .iter()
                    .find(|sv| sv.id == aid)
                    .map(|sv| sv.thumb_image_id)
                    .filter(|&slot| slot >= 2)
            });
        if let Some(slot) = resident_thumb {
            self.uploaded_hero = None;
            self.hero_is_master = false;
            self.hero_luma = None;
            self.hero_depth_sample = None;
            return ResolvedPreviewSource::UploadedSlot(slot);
        }

        // Reuse existing synthetic fallback in slot 1 if still awaiting master/thumb.
        if !self.hero_is_master
            && let Some((loaded_id, _, _)) = self.uploaded_hero
            && loaded_id == aid
        {
            return ResolvedPreviewSource::UploadedSlot(HERO_IMAGE_SLOT);
        }

        // Clean fallback for uncached remote items or undecodable video files: upload deterministic
        // artwork to slot 1 so all 33 FX chips still preview live without showing a blank canvas.
        // Never populate `hero_depth_sample` for synthetic fallback tiles (`D04-P1-4`).
        let synth = artwork::synth_library_tile(
            src.fallback_variant,
            STUDIO_PREVIEW_MIN_W,
            STUDIO_PREVIEW_MIN_H,
        );
        if pres
            .upload_image(HERO_IMAGE_SLOT, &synth, STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H)
            .is_ok()
        {
            self.uploaded_hero = Some((aid, STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H));
            self.hero_is_master = false;
            self.preview_target_active = false;
            self.hero_luma = Some((
                aid,
                sample_luma_8x8(&synth, STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H),
                sample_bottom_left_luma(&synth, STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H),
            ));
            self.hero_depth_sample = None;
            return ResolvedPreviewSource::UploadedSlot(HERO_IMAGE_SLOT);
        }

        ResolvedPreviewSource::BuiltinShader(default_theme_shader(state.theme_id).into())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shader_with_fx(
        &mut self,
        pres: &mut Presenter,
        key: &str,
        is_custom_path: bool,
        speed: f32,
        fx_mode: CoreFxMode,
        fx_active: bool,
        depth_active: bool,
        fx_params: &[u8],
        w: u32,
        h: u32,
        time_sec: f32,
        host: &dyn WallpaperHost,
        env: &AppEnv,
    ) -> Result<(f32, f32), Option<CustomShaderError>> {
        if is_custom_path {
            let cur_stamp = file_meta_stamp(key);
            if let Some((cached_stamp, cached_hash, cached_err)) =
                self.custom_shader_errors.get(key)
                && *cached_stamp == cur_stamp
            {
                return Err(Some(CustomShaderError {
                    stamp: *cached_stamp,
                    content_hash: *cached_hash,
                    message: cached_err.clone(),
                }));
            }
            if let Some((prev_stamp, _)) = self.custom_shader_stamps.get(key)
                && Some(*prev_stamp) != cur_stamp
            {
                self.remove_shader_lru(key);
            }
            if !self.shader_cache.contains_key(key) {
                #[cfg(test)]
                {
                    self.custom_compile_attempts += 1;
                }
                let bytes = match read_file_capped(key, MAX_CUSTOM_WGSL_BYTES) {
                    Ok(b) => b,
                    Err(e) => {
                        let msg = compact_shader_err(&e.to_string());
                        self.insert_custom_shader_error(
                            key.to_string(),
                            cur_stamp,
                            0,
                            msg.clone(),
                        );
                        return Err(Some(CustomShaderError {
                            stamp: cur_stamp,
                            content_hash: 0,
                            message: msg,
                        }));
                    }
                };
                let content_hash = fnv1a_64(&bytes);
                if let Some((cached_stamp, cached_hash, cached_err)) =
                    self.custom_shader_errors.get(key)
                    && *cached_hash == content_hash
                {
                    let err_copy = cached_err.clone();
                    let updated_stamp = cur_stamp.or(*cached_stamp);
                    self.insert_custom_shader_error(
                        key.to_string(),
                        updated_stamp,
                        content_hash,
                        err_copy.clone(),
                    );
                    return Err(Some(CustomShaderError {
                        stamp: updated_stamp,
                        content_hash,
                        message: err_copy,
                    }));
                }
                let wgsl = match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = compact_shader_err(&format!("invalid UTF-8: {e}"));
                        self.insert_custom_shader_error(
                            key.to_string(),
                            cur_stamp,
                            content_hash,
                            msg.clone(),
                        );
                        return Err(Some(CustomShaderError {
                            stamp: cur_stamp,
                            content_hash,
                            message: msg,
                        }));
                    }
                };
                match compile_custom_shader_for_os(key, &wgsl, env.os_shader_tag(), 1.0) {
                    Ok(compiled) => {
                        self.remove_custom_shader_error(key);
                        if let Some(st) = cur_stamp {
                            self.custom_shader_stamps
                                .insert(key.to_string(), (st, content_hash));
                        }
                        self.insert_shader_lru(key.to_string(), compiled);
                    }
                    Err(e) => {
                        let msg = compact_shader_err(&e.to_string());
                        self.insert_custom_shader_error(
                            key.to_string(),
                            cur_stamp,
                            content_hash,
                            msg.clone(),
                        );
                        return Err(Some(CustomShaderError {
                            stamp: cur_stamp,
                            content_hash,
                            message: msg,
                        }));
                    }
                }
            }
        } else if !self.shader_cache.contains_key(key) {
            let compiled = compile_library_shader_for_os(key, env.os_shader_tag(), 1.0)
                .map_err(|_| None)?;
            self.insert_shader_lru(key.to_string(), compiled);
        }

        self.touch_shader_lru(key);
        let payload = self.shader_cache.get(key).ok_or(None)?;
        let src = shader_source_for_os(env.os_shader_tag(), payload);
        let params = pack_shader_params(speed, 1.0, 1.0, 0.0);
        let fx_src_owned = fx_active.then(|| {
            generate_fx_shader_for_mode(fx_mode, self.is_windows, depth_active)
        });
        let fx_src = fx_src_owned.as_deref();

        match pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(src),
            shader_params: &params,
            source_image_id: 0,
            fx_src,
            fx_params,
            width: w,
            height: h,
            time_sec,
        }) {
            Ok(luma) => {
                self.preview_target_active = true;
                return Ok((luma, luma));
            }
            Err(rc) if self.async_shader_compile && !self.sync_local_decode && rc != -2 => {
                // O2.4: never trigger synchronous CPU readback fallback on a transient GPU
                // pipeline miss during interactive preview; keep the last valid frame instead.
                return Err(None);
            }
            Err(_) => {}
        }

        // Legacy fallback when presenter lacks zero-readback preview.
        if !has_cap(host.host_caps(), BP_CAP_PREVIEW_RGBA) {
            return Err(None);
        }
        let needed = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if self.fallback_buf.len() != needed {
            self.fallback_buf.resize(needed, 0);
        }
        if host
            .render_preview_rgba(src, &params, w as i32, h as i32, time_sec, 0, &mut self.fallback_buf)
            .is_err()
        {
            return Err(None);
        }
        pres.upload_image(HERO_IMAGE_SLOT, &self.fallback_buf, w, h)
            .map(|()| {
                self.preview_target_active = false;
                (
                    sample_luma_8x8(&self.fallback_buf, w, h),
                    sample_bottom_left_luma(&self.fallback_buf, w, h),
                )
            })
            .map_err(|_| None)
    }
}

pub(crate) fn default_theme_shader(theme: ThemeId) -> &'static str {
    match theme {
        ThemeId::LimestoneBraun => "limestone_silk_wave",
        ThemeId::BlueprintFog => "blueprint_flow",
        ThemeId::CeladonSage => "celadon_dew",
        ThemeId::MorningMist => "alpine_mist",
        ThemeId::TwilightSlate => "monolith_shaft",
    }
}

pub(crate) fn decode_studio_image(path: &Path, host: &dyn WallpaperHost) -> Option<(Vec<u8>, u32, u32)> {
    let path_str = path.to_string_lossy();
    if has_cap(host.host_caps(), BP_CAP_SCALED_DECODE)
        && let Ok((rgba, w, h)) =
            host.decode_scaled_rgba(&path_str, STUDIO_IMAGE_MAX_W, STUDIO_IMAGE_MAX_H)
        && w > 0
        && h > 0
        && rgba.len() >= (w as usize).saturating_mul(h as usize).saturating_mul(4)
    {
        return Some((rgba, w as u32, h as u32));
    }
    let bytes = read_file_capped(path, 64 * 1024 * 1024).ok()?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let resized = if img.width() > STUDIO_IMAGE_MAX_W || img.height() > STUDIO_IMAGE_MAX_H {
        img.thumbnail(STUDIO_IMAGE_MAX_W, STUDIO_IMAGE_MAX_H)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some((rgba.into_raw(), w, h))
}

/// Extract a cached preview frame from a local video using bounded `ffmpeg` (if installed).
///
/// Always invoked off the UI thread via [`crate::gui::master_resolver::MasterResolver`] in
/// interactive mode (`D04-P1-8`). Falls back from `-ss 0.5` to `-ss 0` for clips shorter than 0.5s.
pub(crate) fn extract_video_poster_frame(video_path: &Path, cache_root: &Path) -> Option<PathBuf> {
    let stamp = fs::metadata(video_path)
        .ok()
        .map(|m| {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format!("{}:{}:{}", video_path.to_string_lossy(), m.len(), mt)
        })
        .unwrap_or_else(|| video_path.to_string_lossy().into_owned());
    let key = asset_id_from_key(&stamp);
    let dir = cache_root.join("video_thumbs_v2");
    let dest = dir.join(format!("{key:016x}.png"));
    if dest.is_file() && fs::metadata(&dest).is_ok_and(|m| m.len() > 64) {
        return Some(dest);
    }
    let _ = fs::create_dir_all(&dir);
    for seek in ["0.5", "0"] {
        let tmp = dir.join(format!("{key:016x}.{}.tmp.png", std::process::id()));
        let mut child = match Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-ss", seek, "-i"])
            .arg(video_path)
            .args(["-frames:v", "1", "-vf", "scale=960:-2"])
            .arg(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return None,
        };

        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success()
                        && tmp.is_file()
                        && fs::metadata(&tmp).is_ok_and(|m| m.len() > 64)
                        && fs::rename(&tmp, &dest).is_ok()
                    {
                        return Some(dest);
                    }
                    if let Err(e) = fs::remove_file(&tmp)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        eprintln!("rastra: failed to remove temp video poster: {e}");
                    }
                    break;
                }
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    if let Err(e) = child.kill() {
                        eprintln!("rastra: failed to kill timed-out ffmpeg poster process: {e}");
                    }
                    if let Err(e) = child.wait() {
                        eprintln!("rastra: failed to reap ffmpeg poster process: {e}");
                    }
                    if let Err(e) = fs::remove_file(&tmp)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        eprintln!("rastra: failed to remove timed-out video poster: {e}");
                    }
                    return None;
                }
            }
        }
    }
    None
}

/// Render a single built-in shader thumbnail (`384x216`) onto disk via GPU `render_shader_png`
/// (with CPU fallback if offscreen GPU capability is absent).
pub(crate) fn bake_shader_thumb_file(
    cache_root: &Path,
    shader_id: &str,
    host: &dyn WallpaperHost,
    os_shader_tag: &str,
) -> Option<PathBuf> {
    let dest = shader_thumb_path(cache_root, shader_id);
    if dest.is_file() && fs::metadata(&dest).is_ok_and(|m| m.len() > 128) {
        return Some(dest);
    }
    let parent = dest.parent()?;
    fs::create_dir_all(parent).ok()?;
    let safe_stem = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("shader");
    let tmp = parent.join(format!("{safe_stem}.{}.tmp.png", std::process::id()));
    let tmp_str = tmp.to_string_lossy();
    let ok = if has_cap(host.host_caps(), BP_CAP_OFFSCREEN_GPU) {
        if let Ok(payload) = compile_library_shader_for_os(shader_id, os_shader_tag, 1.0) {
            let src = shader_source_for_os(os_shader_tag, &payload);
            let params = pack_shader_params(1.0, 1.0, 1.0, 0.0);
            host.render_shader_png(
                src,
                &params,
                THUMB_DECODE_W as i32,
                THUMB_DECODE_H as i32,
                2.2,
                &tmp_str,
            ) == BP_OK
        } else {
            false
        }
    } else {
        false
    };
    if ok
        && tmp.is_file()
        && fs::metadata(&tmp).is_ok_and(|m| m.len() > 128)
        && fs::rename(&tmp, &dest).is_ok()
    {
        return Some(dest);
    }
    let _ = fs::remove_file(&tmp);
    None
}

struct BakerShared {
    queue: VecDeque<(AssetId, String)>,
    queued: HashSet<AssetId>,
    shutdown: bool,
}

struct BakerDoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for BakerDoneGuard {
    fn drop(&mut self) {
        if let Ok(mut d) = self.0.0.lock() {
            *d = true;
            self.0.1.notify_all();
        }
    }
}

/// Non-blocking background GPU thumbnail baker for built-in gallery shaders (`384x216`).
pub(crate) struct ShaderThumbBaker {
    cache_root: PathBuf,
    shared: Arc<(Mutex<BakerShared>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    rx: Receiver<(AssetId, PathBuf)>,
    handle: Option<JoinHandle<()>>,
}

impl ShaderThumbBaker {
    #[allow(dead_code)]
    pub(crate) fn spawn(cache_root: PathBuf, os_shader_tag: &'static str) -> Self {
        Self::spawn_with_wake(cache_root, os_shader_tag, None)
    }

    pub(crate) fn spawn_with_wake(
        cache_root: PathBuf,
        os_shader_tag: &'static str,
        wake: Option<Arc<WakeSignal>>,
    ) -> Self {
        let shared = Arc::new((
            Mutex::new(BakerShared {
                queue: VecDeque::new(),
                queued: HashSet::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<(AssetId, PathBuf)>();
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let root_bg = cache_root.clone();
        let handle = match thread::Builder::new()
            .name("rastra-shader-thumb-baker".to_string())
            .spawn(move || {
                let _guard = BakerDoneGuard(done_bg);
                baker_loop(shared_bg, tx, root_bg, os_shader_tag, wake);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn shader thumb baker: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };
        Self {
            cache_root,
            shared,
            done,
            rx,
            handle,
        }
    }

    pub(crate) fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Queue missing visible built-in shaders for lazy background GPU thumbnail rendering.
    pub(crate) fn enqueue(&mut self, items: &[(AssetId, String)]) {
        if items.is_empty() {
            return;
        }
        if let Ok(mut st) = self.shared.0.lock() {
            let mut pushed = false;
            for (aid, sid) in items {
                if st.queued.insert(*aid) {
                    st.queue.push_back((*aid, sid.clone()));
                    pushed = true;
                }
            }
            if pushed {
                self.shared.1.notify_all();
            }
        }
    }

    /// Drain newly completed `(AssetId, png_path)` pairs without blocking.
    pub(crate) fn drain_ready(&mut self) -> Vec<(AssetId, PathBuf)> {
        let mut out = Vec::new();
        while let Ok(pair) = self.rx.try_recv() {
            out.push(pair);
        }
        out
    }
}

impl Drop for ShaderThumbBaker {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.0.lock() {
            st.shutdown = true;
            st.queue.clear();
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut fin) = self.done.0.lock() {
            let mut left = BAKER_DROP_GRACE;
            let mut ok = *fin;
            while !ok && !left.is_zero() {
                let t0 = Instant::now();
                match self.done.1.wait_timeout(fin, left) {
                    Ok((next, _)) => {
                        fin = next;
                        ok = *fin;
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
            let _ = handle.join();
        } else {
            drop(handle);
        }
    }
}

fn baker_loop(
    shared: Arc<(Mutex<BakerShared>, Condvar)>,
    tx: Sender<(AssetId, PathBuf)>,
    cache_root: PathBuf,
    os_shader_tag: &'static str,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    baker_loop_with_host(&host, shared, tx, cache_root, os_shader_tag, wake);
}

fn baker_loop_with_host(
    host: &dyn WallpaperHost,
    shared: Arc<(Mutex<BakerShared>, Condvar)>,
    tx: Sender<(AssetId, PathBuf)>,
    cache_root: PathBuf,
    os_shader_tag: &'static str,
    wake: Option<Arc<WakeSignal>>,
) {
    struct PreviewReleaseGuard<'a> {
        host: &'a dyn WallpaperHost,
        dirty: bool,
    }
    impl Drop for PreviewReleaseGuard<'_> {
        fn drop(&mut self) {
            if self.dirty {
                self.host.preview_release();
            }
        }
    }

    let mut release_guard = PreviewReleaseGuard { host, dirty: false };
    loop {
        let should_release_now = {
            let Ok(st) = shared.0.lock() else {
                return;
            };
            st.queue.is_empty() && release_guard.dirty
        };
        if should_release_now {
            // Release offscreen D3D11/Metal preview device immediately once the bake queue drains
            // instead of holding the second GPU device until process exit.
            host.preview_release();
            release_guard.dirty = false;
        }

        let next_job = {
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
            st.queue.pop_front()
        };
        let Some((aid, shader_id)) = next_job else {
            continue;
        };
        let already_on_disk = shader_thumb_path(&cache_root, &shader_id)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 128);
        if !already_on_disk {
            release_guard.dirty = true;
        }
        if let Some(png_path) = bake_shader_thumb_file(&cache_root, &shader_id, host, os_shader_tag) {
            if tx.send((aid, png_path)).is_err() {
                return;
            }
            if let Some(w) = &wake {
                w.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bp_host::MockHost;
    use bp_ui::state::{ContentRating, ItemSource, LibraryItem};

    #[test]
    fn studio_preview_clears_uploaded_hero_on_non_slot1_sources_and_recovers() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: std::env::temp_dir().to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();

        let img_a_id: AssetId = 101;
        let thumb_b_id: AssetId = 102;
        let shader_c_id: AssetId = 103;

        // Upload a resident thumbnail into slot 2 for thumb_b_id.
        let tile = artwork::synth_library_tile(3, 128, 72);
        pres.upload_image(2, &tile, 128, 72).expect("upload slot 2");

        state.items = vec![
            LibraryItem {
                id: img_a_id,
                title: "IMG A".into(),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 640,
                height: 360,
                tags: Vec::new(),
                category: None,
                luma: Some(0.5),
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
            LibraryItem {
                id: thumb_b_id,
                title: "THUMB B".into(),
                kind: ItemKind::Image,
                source: ItemSource::Curated,
                rating: ContentRating::Sfw,
                width: 640,
                height: 360,
                tags: Vec::new(),
                category: None,
                luma: Some(0.5),
                colors: Vec::new(),
                thumb_image_id: 2,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: 0.5625,
            },
            LibraryItem {
                id: shader_c_id,
                title: "SHADER C".into(),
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
            },
        ];

        let mut sources = HashMap::new();
        sources.insert(
            img_a_id,
            LibrarySource {
                target: String::new(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 1,
            },
        );
        sources.insert(
            thumb_b_id,
            LibrarySource {
                target: String::new(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 2,
            },
        );
        sources.insert(
            shader_c_id,
            LibrarySource {
                target: "shader:blueprint_iso_grid".into(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 3,
            },
        );

        // 1. Render img_a -> populates slot 1 & uploaded_hero.
        state.selected_idx = 0;
        state.selected_asset_id = Some(img_a_id);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.0, true, &host, &env);
        assert_eq!(engine.uploaded_hero.map(|(id, _, _)| id), Some(img_a_id));

        // 2. Render thumb_b via slot 2 -> MUST clear uploaded_hero.
        state.selected_idx = 1;
        state.selected_asset_id = Some(thumb_b_id);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.1, true, &host, &env);
        assert!(engine.uploaded_hero.is_none(), "thumb slot >= 2 must reset uploaded_hero");

        // 3. Return to img_a -> re-uploads slot 1 cleanly without stale slot failure.
        state.selected_idx = 0;
        state.selected_asset_id = Some(img_a_id);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.2, true, &host, &env);
        assert_eq!(engine.uploaded_hero.map(|(id, _, _)| id), Some(img_a_id));

        // 4. Render shader_c -> MUST clear uploaded_hero, then return to img_a cleanly.
        state.selected_idx = 2;
        state.selected_asset_id = Some(shader_c_id);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.3, true, &host, &env);
        assert!(engine.uploaded_hero.is_none(), "shader source must reset uploaded_hero");

        state.selected_idx = 0;
        state.selected_asset_id = Some(img_a_id);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.4, true, &host, &env);
        assert_eq!(engine.uploaded_hero.map(|(id, _, _)| id), Some(img_a_id));
    }

    #[test]
    fn studio_preview_dims_enforces_1920x1200_cap_and_drag_downscale() {
        // Retina MacBook 1280x760 @ 2.0x -> capped to 1920x1140 idle, 1440x854 dragging.
        assert_eq!(studio_preview_dims(1280.0, 760.0, 2.0, false), (1920, 1140));
        assert_eq!(studio_preview_dims(1280.0, 760.0, 2.0, true), (1440, 854));
        // 5K 16:9 preserves exact 16:9 aspect within 1920x1200 (1920x1080) AND 0.75x drag (1440x810).
        let (w5, h5) = studio_preview_dims(2560.0, 1440.0, 2.0, false);
        assert_eq!((w5, h5), (1920, 1080));
        let (w5d, h5d) = studio_preview_dims(2560.0, 1440.0, 2.0, true);
        assert_eq!((w5d, h5d), (1440, 810));
        assert!(w5d < w5 && h5d < h5);
        // 400% Windows DPI preserves 1280:760 aspect inside 1920x1200.
        assert_eq!(studio_preview_dims(1280.0, 760.0, 4.0, false), (1920, 1140));
        // Tiny window clamps cleanly to 640x360 min.
        assert_eq!(studio_preview_dims(400.0, 200.0, 1.0, true), (640, 360));
    }

    #[test]
    fn studio_image_fx_dims_preserves_portrait_square_and_ultrawide_aspect() {
        // Portrait 1080x1920 (9:16 = 0.5625)
        let (pw, ph) = studio_image_fx_dims(1280.0, 760.0, 2.0, false, 1080, 1920);
        assert!(((pw as f32 / ph as f32) - (1080.0 / 1920.0)).abs() < 0.01);
        assert!(pw <= STUDIO_PREVIEW_MAX_W && ph <= STUDIO_PREVIEW_MAX_H);
        // Square 2048x2048 (1:1)
        let (sw, sh) = studio_image_fx_dims(1280.0, 760.0, 2.0, false, 2048, 2048);
        assert_eq!(sw, sh);
        // Ultrawide 3440x1440 (21:9)
        let (uw, uh) = studio_image_fx_dims(1280.0, 760.0, 2.0, false, 3440, 1440);
        assert!(((uw as f32 / uh as f32) - (3440.0 / 1440.0)).abs() < 0.01);
    }

    #[test]
    fn synthetic_fallback_never_populates_depth_sample_and_forget_hero_resets() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: std::env::temp_dir().to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();
        let aid: AssetId = 555;
        state.items = vec![LibraryItem {
            id: aid,
            title: "REMOTE".into(),
            kind: ItemKind::Image,
            source: ItemSource::Curated,
            rating: ContentRating::Sfw,
            width: 3840,
            height: 2160,
            tags: Vec::new(),
            category: None,
            luma: Some(0.5),
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        }];
        let mut sources = HashMap::new();
        sources.insert(
            aid,
            LibrarySource {
                target: String::new(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 7,
            },
        );
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.0, true, &host, &env);
        assert!(!engine.hero_is_master);
        assert!(
            engine.hero_depth_sample(aid).is_none(),
            "synthetic fallback must NOT populate hero_depth_sample"
        );
        engine.forget_hero(aid);
        assert!(engine.uploaded_hero.is_none());
    }

    #[test]
    fn broken_custom_wgsl_caches_compile_error_and_stops_30fps_loop() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "rastra_broken_wgsl_cache_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let shader_path = dir.join("broken_test.wgsl");
        fs::write(&shader_path, "fn shade(uv: vec2<f32>, t: f32) -> @@@BROKEN").unwrap();

        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();
        let aid: AssetId = 777;
        state.items = vec![LibraryItem {
            id: aid,
            title: "BROKEN WGSL".into(),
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
            height_ratio: 0.5625,
        }];
        let mut sources = HashMap::new();
        sources.insert(
            aid,
            LibrarySource {
                target: shader_path.to_string_lossy().into_owned(),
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
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);

        // Repeated render calls must compile ONLY ONCE, stop animation (`false`), and surface error.
        for i in 0..5 {
            let anim = engine.render_studio(
                &mut pres,
                &mut state,
                &sources,
                &base_fx,
                false,
                1.0 + i as f32 * 0.033,
                true,
                &host,
                &env,
            );
            assert!(
                !anim,
                "broken custom WGSL must NOT request 30 FPS animation ticks"
            );
        }
        assert_eq!(
            engine.custom_compile_attempts, 1,
            "broken custom WGSL compile failure must be cached by stamp/hash"
        );
        assert!(
            state.status_is_error() && state.status.starts_with("SHADER FAILED TO COMPILE"),
            "expected humanized shader compile error status, got '{}'",
            state.status
        );

        // Fixing the file on disk invalidates the cached error and compiles cleanly.
        let valid_wgsl = bp_core::shader::builtin_wgsl_source("aurora").expect("builtin aurora wgsl");
        fs::write(&shader_path, valid_wgsl).unwrap();
        let anim_fixed = engine.render_studio(
            &mut pres,
            &mut state,
            &sources,
            &base_fx,
            false,
            2.0,
            true,
            &host,
            &env,
        );
        assert!(anim_fixed, "fixed custom WGSL should resume live animation");
        assert_eq!(engine.custom_compile_attempts, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn interactive_studio_defers_local_image_decode_off_thread() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "rastra_studio_offthread_local_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let img_path = dir.join("local_4k_stub.png");
        let img = image::RgbaImage::from_pixel(64, 36, image::Rgba([80, 120, 200, 255]));
        img.save(&img_path).unwrap();

        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: dir.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();
        let aid: AssetId = 888;
        state.items = vec![LibraryItem {
            id: aid,
            title: "LOCAL 4K".into(),
            kind: ItemKind::Image,
            source: ItemSource::Local,
            rating: ContentRating::Sfw,
            width: 3840,
            height: 2160,
            tags: Vec::new(),
            category: None,
            luma: Some(0.5),
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        }];
        let mut sources = HashMap::new();
        sources.insert(
            aid,
            LibrarySource {
                target: img_path.to_string_lossy().into_owned(),
                local_image: Some(img_path.to_string_lossy().into_owned()),
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 2,
            },
        );
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);

        // Default interactive mode (`sync_local_decode == false`) must NOT decode synchronously.
        engine.render_studio(&mut pres, &mut state, &sources, &base_fx, false, 1.0, true, &host, &env);
        assert!(
            !engine.has_master_hero(aid),
            "interactive render_studio must defer local 4K decode to MasterResolver"
        );
        assert_eq!(
            StudioPreviewEngine::resolve_local_master_path(sources.get(&aid).unwrap(), false, &env),
            Some(img_path)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shader_cache_caps_at_lru_10_and_baker_releases_preview_device_when_queue_drains() {
        let mut engine = StudioPreviewEngine::new(false);
        let dummy = compile_library_shader_for_os("aurora", "macos", 1.0).expect("compile aurora");
        for i in 0..14usize {
            let _ = engine.install_compiled_shader(
                format!("shader_{i}"),
                false,
                None,
                0,
                Ok(dummy.clone()),
                true,
            );
            assert!(
                engine.shader_cache.len() <= SHADER_CACHE_CAP,
                "shader_cache exceeded LRU 10 cap: {}",
                engine.shader_cache.len()
            );
        }
        assert_eq!(engine.shader_cache.len(), SHADER_CACHE_CAP);
        assert!(!engine.has_compiled_shader("shader_0", false));
        assert!(!engine.has_compiled_shader("shader_3", false));
        // Touching shader_4 promotes it to MRU so adding shader_14 evicts shader_5 instead!
        assert!(engine.has_compiled_shader("shader_4", false));
        let _ = engine.install_compiled_shader("shader_14".into(), false, None, 0, Ok(dummy), true);
        assert!(engine.has_compiled_shader("shader_4", false));
        assert!(!engine.has_compiled_shader("shader_5", false));

        // Verify custom_shader_errors is bounded to SHADER_CACHE_CAP and stale results do not suppress future toasts.
        for i in 0..16usize {
            let toast = engine.install_compiled_shader(
                format!("/tmp/broken_{i}.wgsl"),
                true,
                None,
                i as u64,
                Err("syntax error".to_string()),
                false,
            );
            assert!(toast.is_none(), "stale compile result must not emit or suppress toast");
            assert!(engine.custom_shader_errors.len() <= SHADER_CACHE_CAP);
        }
        let active_toast = engine.install_compiled_shader(
            "/tmp/broken_15.wgsl".to_string(),
            true,
            None,
            15,
            Err("syntax error".to_string()),
            true,
        );
        assert!(
            active_toast.is_some(),
            "current compile error must still emit toast after prior stale result"
        );

        // Verify baker_loop_with_host calls preview_release() immediately when queue empties.
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct SpyBakerHost {
            releases: AtomicUsize,
        }
        impl WallpaperHost for SpyBakerHost {
            fn host_caps(&self) -> u64 { BP_CAP_OFFSCREEN_GPU }
            fn platform_os(&self) -> i32 { 1 }
            fn list_monitors(&self) -> Vec<bp_host::MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, out_path: &str) -> bp_host::BpErr {
                let _ = fs::write(out_path, vec![0x89u8; 256]);
                BP_OK
            }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &bp_host::RenderImageFxOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, bp_host::BpErr> { Err(bp_host::BP_ERR_UNSUPPORTED) }
            fn spawn_daemon(&self, _: &str, _: &str) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, bp_host::BpErr> { Err(bp_host::BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &bp_host::RunVideoOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &bp_host::RunShaderOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &bp_host::RunWebOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
            fn preview_release(&self) {
                self.releases.fetch_add(1, Ordering::SeqCst);
            }
        }

        let dir = std::env::temp_dir().join(format!("rastra_baker_release_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let shared = Arc::new((
            Mutex::new(BakerShared {
                queue: VecDeque::from([(1u64, "aurora".to_string())]),
                queued: HashSet::from([1u64]),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let spy = Arc::new(SpyBakerHost { releases: AtomicUsize::new(0) });
        let spy_bg = Arc::clone(&spy);
        let shared_bg = Arc::clone(&shared);
        let dir_bg = dir.clone();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            baker_loop_with_host(&*spy_bg, shared_bg, tx, dir_bg, "macos", None);
        });
        let (aid, path) = rx.recv_timeout(Duration::from_secs(3)).expect("baked thumb");
        assert_eq!(aid, 1);
        assert!(path.is_file());
        // Wait briefly for baker_loop to observe the empty queue BEFORE shutdown!
        let deadline = Instant::now() + Duration::from_secs(1);
        while spy.releases.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            spy.releases.load(Ordering::SeqCst) >= 1,
            "ShaderThumbBaker must call preview_release() immediately when its queue drains"
        );
        if let Ok(mut st) = shared.0.lock() {
            st.shutdown = true;
            shared.1.notify_all();
        }
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_pending_defers_last_sig_and_settles_on_completion() {
        let sig_a = PreviewSignature {
            asset_id: 42,
            fx_bytes: [1u8; FX_PARAMS_BYTES],
            fx_active: true,
            speed_bits: 1.0f32.to_bits(),
            source_slot: HERO_IMAGE_SLOT,
            width: 640,
            height: 360,
            depth_active: false,
        };
        let sig_b = PreviewSignature {
            fx_bytes: [2u8; FX_PARAMS_BYTES],
            ..sig_a.clone()
        };

        let mut last_sig = Some(sig_a);
        let mut needs_animation = false;
        finish_preview_render(&mut last_sig, sig_b.clone(), &mut needs_animation, true);
        assert!(
            needs_animation,
            "pending FX compile must keep render_studio retrying on next tick"
        );
        assert_ne!(
            last_sig.as_ref(),
            Some(&sig_b),
            "pending FX compile must NOT cache new signature"
        );

        let mut settled_anim = false;
        finish_preview_render(&mut last_sig, sig_b.clone(), &mut settled_anim, false);
        assert!(
            !settled_anim,
            "static FX must settle back to 0% idle once compile finishes"
        );
        assert_eq!(last_sig.as_ref(), Some(&sig_b));
    }

    #[test]
    fn rapid_static_fx_switching_settles_without_pending_stickiness() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        assert!(!pres.preview_pending());
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: std::env::temp_dir().to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();
        let aid: AssetId = 909;
        state.items = vec![LibraryItem {
            id: aid,
            title: "STATIC PHOTO".into(),
            kind: ItemKind::Image,
            source: ItemSource::Curated,
            rating: ContentRating::Sfw,
            width: 640,
            height: 360,
            tags: Vec::new(),
            category: None,
            luma: Some(0.5),
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        }];
        let mut sources = HashMap::new();
        sources.insert(
            aid,
            LibrarySource {
                target: String::new(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 4,
            },
        );
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);

        for fx in [
            StudioFxId::Ascii,
            StudioFxId::Halftone,
            StudioFxId::BayerDither,
            StudioFxId::Quantize,
            StudioFxId::Clean,
        ] {
            state.select_studio_fx(fx);
            let anim = engine.render_studio(
                &mut pres,
                &mut state,
                &sources,
                &base_fx,
                true,
                1.0,
                true,
                &host,
                &env,
            );
            assert!(!pres.preview_pending(), "sync headless render must not stay pending");
            assert!(!anim, "static FX {fx:?} must settle to 0% idle after render");
            assert!(engine.last_sig.is_some());
            assert_eq!(state.hero_image_id, HERO_IMAGE_SLOT);
        }
    }

    #[test]
    fn clean_image_to_ascii_first_selection_renders_without_second_click() {
        if !bp_ui::has_native_presenter() {
            return;
        }
        let mut pres = Presenter::new_headless(STUDIO_PREVIEW_MIN_W, STUDIO_PREVIEW_MIN_H, 1.0)
            .expect("headless presenter");
        let mut engine = StudioPreviewEngine::new(cfg!(target_os = "windows"));
        let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
        state.viewport_w = 640.0;
        state.viewport_h = 360.0;
        state.ui_scale = 1.0;
        let host = MockHost::default();
        let env = AppEnv {
            os_tag: if cfg!(target_os = "windows") { 2 } else { 1 },
            home: std::env::temp_dir().to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let base_fx = PersistedFxConfig::default();
        let aid: AssetId = 919;
        state.items = vec![LibraryItem {
            id: aid,
            title: "CLEAN IMAGE".into(),
            kind: ItemKind::Image,
            source: ItemSource::Curated,
            rating: ContentRating::Sfw,
            width: 640,
            height: 360,
            tags: Vec::new(),
            category: None,
            luma: Some(0.5),
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio: 0.5625,
        }];
        let mut sources = HashMap::new();
        sources.insert(
            aid,
            LibrarySource {
                target: String::new(),
                local_image: None,
                cached_object_path: None,
                thumb_url: None,
                catalog_v1: None,
                catalog_v2: None,
                wallhaven_item: None,
                extra_source_item: None,
                fallback_variant: 3,
            },
        );
        state.selected_idx = 0;
        state.selected_asset_id = Some(aid);

        // Start on Clean image wallpaper (preview target untouched).
        state.select_studio_fx(StudioFxId::Clean);
        let anim_clean = engine.render_studio(
            &mut pres,
            &mut state,
            &sources,
            &base_fx,
            true,
            0.5,
            true,
            &host,
            &env,
        );
        assert!(!anim_clean);
        assert!(!engine.preview_target_active);

        // First cold selection of ASCII must render preview target immediately on the 1st click.
        state.select_studio_fx(StudioFxId::Ascii);
        let anim_ascii = engine.render_studio(
            &mut pres,
            &mut state,
            &sources,
            &base_fx,
            true,
            1.0,
            true,
            &host,
            &env,
        );
        assert!(engine.preview_target_active);
        assert_eq!(state.hero_image_id, HERO_IMAGE_SLOT);
        assert!(!pres.preview_pending());
        assert!(!anim_ascii);
        assert!(engine.last_sig.is_some());
    }
}
