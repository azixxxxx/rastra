//! Real-Time GPU Effects Studio post-pass (`ADR-0004`, `ADR-0006`).
//!
//! Preserves 100% compatibility with the locked 64-byte `FxParams` uniform
//! (`4 x float4`, `c0..c3`) in `bp_mac_fx.m` and `bp_win_fx.c`, while extending
//! modes (`0..8`), palettes (`0..6`), Bloom + Glitch packed losslessly in `c3.w`,
//! dual MSL 3.x / HLSL SM 5.0 emitters, and single-pass fused `Source + FX` WGSL.

use serde::{Deserialize, Serialize};

use crate::shader::{
    ShaderError, compile_wgsl_to_hlsl_with_map, compile_wgsl_to_msl_with_map,
    validate_shader_entry_points,
};

/// Locked `FxParams` uniform byte size (`4 x float4`).
pub const FX_PARAMS_BYTES: usize = 64;

/// Locked `Frame` uniform byte size (`resolution.xy, time, dt, mouse.xy, speed, pad`).
pub const FX_FRAME_BYTES: usize = 32;

/// Primary GPU stylization mode codes packed into `FxParams.c0.x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxMode {
    #[default]
    None = 0,
    Ascii = 1,
    Halftone = 2,
    BayerDither = 3,
    RetroQuantize = 4,
    BrailleLed = 5,
    HalftoneCmyk = 6,
    BlueNoiseDither = 7,
    PixelArt = 8,
}

impl FxMode {
    pub const ALL: [Self; 9] = [
        Self::None,
        Self::Ascii,
        Self::Halftone,
        Self::BayerDither,
        Self::RetroQuantize,
        Self::BrailleLed,
        Self::HalftoneCmyk,
        Self::BlueNoiseDither,
        Self::PixelArt,
    ];

    pub const fn code(self) -> i32 {
        self as i32
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Ascii => "ascii",
            Self::Halftone => "halftone",
            Self::BayerDither => "bayer_dither",
            Self::RetroQuantize => "retro_quantize",
            Self::BrailleLed => "braille_led",
            Self::HalftoneCmyk => "halftone_cmyk",
            Self::BlueNoiseDither => "blue_noise_dither",
            Self::PixelArt => "pixel_art",
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "ascii" => Self::Ascii,
            "halftone" | "half_tone" => Self::Halftone,
            "bayer" | "bayerdither" | "bayer_dither" | "dither" => Self::BayerDither,
            "retro" | "retroquantize" | "retro_quantize" | "quantize" => Self::RetroQuantize,
            "braille" | "braille_led" | "led" => Self::BrailleLed,
            "cmyk" | "halftone_cmyk" | "halftonecmyk" => Self::HalftoneCmyk,
            "blue_noise" | "bluenoise" | "blue_noise_dither" | "bluenoisedither" => {
                Self::BlueNoiseDither
            }
            "pixel" | "pixel_art" | "pixelart" => Self::PixelArt,
            _ => Self::None,
        }
    }
}

/// Color palette codes packed into `FxParams.c1.x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxPalette {
    #[default]
    Original = 0,
    #[serde(rename = "1bit", alias = "one_bit", alias = "onebit", alias = "mono")]
    OneBit = 1,
    #[serde(rename = "gameboy", alias = "game_boy", alias = "gb")]
    GameBoy = 2,
    Cga = 3,
    #[serde(rename = "pico8", alias = "pico-8", alias = "pico_8")]
    Pico8 = 4,
    #[serde(rename = "c64", alias = "commodore64")]
    C64 = 5,
    Custom = 6,
}

impl FxPalette {
    pub const ALL: [Self; 7] = [
        Self::Original,
        Self::OneBit,
        Self::GameBoy,
        Self::Cga,
        Self::Pico8,
        Self::C64,
        Self::Custom,
    ];

    pub const fn code(self) -> i32 {
        self as i32
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::OneBit => "1bit",
            Self::GameBoy => "gameboy",
            Self::Cga => "cga",
            Self::Pico8 => "pico8",
            Self::C64 => "c64",
            Self::Custom => "custom",
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "1bit" | "1-bit" | "onebit" | "one_bit" | "mono" => Self::OneBit,
            "gameboy" | "game_boy" | "gb" => Self::GameBoy,
            "cga" => Self::Cga,
            "pico8" | "pico-8" | "pico_8" => Self::Pico8,
            "c64" | "commodore64" | "commodore_64" => Self::C64,
            "custom" => Self::Custom,
            _ => Self::Original,
        }
    }
}

fn default_density() -> f32 {
    64.0
}
fn default_scale() -> f32 {
    0.75
}
fn default_bayer_size() -> i32 {
    4
}
fn default_split_pos() -> f32 {
    0.5
}
fn default_color_mix() -> f32 {
    0.85
}
fn default_contrast() -> f32 {
    1.0
}
fn default_one() -> f32 {
    1.0
}

/// Host-side effects configuration mapped 1:1 onto the locked 64-byte `FxParams` uniform.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FxConfig {
    #[serde(default)]
    pub mode: FxMode,
    #[serde(default = "default_density")]
    pub density: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default = "default_bayer_size")]
    pub bayer_size: i32,
    #[serde(default)]
    pub palette: FxPalette,
    #[serde(default)]
    pub crt: f32,
    #[serde(default)]
    pub chromatic: f32,
    #[serde(default)]
    pub grain: f32,
    #[serde(default)]
    pub bloom: f32,
    #[serde(default)]
    pub glitch: f32,
    #[serde(default)]
    pub split_enabled: bool,
    #[serde(default = "default_split_pos")]
    pub split_pos: f32,
    #[serde(default = "default_color_mix")]
    pub color_mix: f32,
    #[serde(default = "default_contrast")]
    pub contrast: f32,
    #[serde(default = "default_one")]
    pub tint_r: f32,
    #[serde(default = "default_one")]
    pub tint_g: f32,
    #[serde(default = "default_one")]
    pub tint_b: f32,
}

impl Default for FxConfig {
    fn default() -> Self {
        Self {
            mode: FxMode::None,
            density: 64.0,
            scale: 0.75,
            bayer_size: 4,
            palette: FxPalette::Original,
            crt: 0.0,
            chromatic: 0.0,
            grain: 0.0,
            bloom: 0.0,
            glitch: 0.0,
            split_enabled: false,
            split_pos: 0.5,
            color_mix: 0.85,
            contrast: 1.0,
            tint_r: 1.0,
            tint_g: 1.0,
            tint_b: 1.0,
        }
    }
}

#[inline]
fn clamp_nan_lo(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() { lo } else { v.clamp(lo, hi) }
}

#[inline]
fn normalize_bayer(v: i32) -> i32 {
    if v <= 2 {
        2
    } else if v <= 4 {
        4
    } else {
        8
    }
}

/// Losslessly pack `bloom` (`0..1`) and `glitch` (`0..1`) into `c3.w`.
/// Returns exact `0.0` when both are `0.0` so ABI v2 layout stays bit-identical.
#[inline]
pub fn pack_bloom_glitch(bloom: f32, glitch: f32) -> f32 {
    let b = (clamp_nan_lo(bloom, 0.0, 1.0) * 255.0).floor();
    let g = (clamp_nan_lo(glitch, 0.0, 1.0) * 255.0).floor();
    b + g * 256.0
}

/// Unpack `(bloom, glitch)` from `c3.w`.
#[inline]
pub fn unpack_bloom_glitch(packed: f32) -> (f32, f32) {
    if !packed.is_finite() || packed <= 0.0 {
        return (0.0, 0.0);
    }
    let b = (packed % 256.0).clamp(0.0, 255.0) / 255.0;
    let g = (packed / 256.0).floor().clamp(0.0, 255.0) / 255.0;
    (b, g)
}

/// True when any effect stage modifies the image.
/// A/B split alone does not activate the pass because both halves equal the raw source.
pub fn fx_is_active(cfg: &FxConfig) -> bool {
    cfg.mode != FxMode::None
        || cfg.palette != FxPalette::Original
        || cfg.crt.abs() > 0.0001
        || cfg.chromatic.abs() > 0.0001
        || cfg.grain.abs() > 0.0001
        || cfg.bloom.abs() > 0.0001
        || cfg.glitch.abs() > 0.0001
        || (cfg.contrast - 1.0).abs() > 0.0001
        || (cfg.tint_r - 1.0).abs() > 0.0001
        || (cfg.tint_g - 1.0).abs() > 0.0001
        || (cfg.tint_b - 1.0).abs() > 0.0001
}

/// Pack `cfg` into the locked 64-byte little-endian `FxParams` (`c0..c3`) ABI.
pub fn pack_fx_params(cfg: &FxConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(FX_PARAMS_BYTES);
    let push = |buf: &mut Vec<u8>, v: f32| buf.extend_from_slice(&v.to_le_bytes());

    let density = clamp_nan_lo(cfg.density, 16.0, 128.0);
    let scale = clamp_nan_lo(cfg.scale, 0.25, 2.0);
    let bayer = normalize_bayer(cfg.bayer_size);
    let crt = clamp_nan_lo(cfg.crt, 0.0, 1.0);
    let chromatic = clamp_nan_lo(cfg.chromatic, 0.0, 1.0);
    let grain = clamp_nan_lo(cfg.grain, 0.0, 1.0);
    let split_on = if cfg.split_enabled { 1.0 } else { 0.0 };
    let split_pos = clamp_nan_lo(cfg.split_pos, 0.0, 1.0);
    let color_mix = clamp_nan_lo(cfg.color_mix, 0.0, 1.0);
    let contrast = clamp_nan_lo(cfg.contrast, 0.5, 2.0);
    let tint_r = clamp_nan_lo(cfg.tint_r, 0.0, 1.0);
    let tint_g = clamp_nan_lo(cfg.tint_g, 0.0, 1.0);
    let tint_b = clamp_nan_lo(cfg.tint_b, 0.0, 1.0);
    let bg_packed = pack_bloom_glitch(cfg.bloom, cfg.glitch);

    // c0
    push(&mut out, cfg.mode.code() as f32);
    push(&mut out, density);
    push(&mut out, scale);
    push(&mut out, bayer as f32);
    // c1
    push(&mut out, cfg.palette.code() as f32);
    push(&mut out, crt);
    push(&mut out, chromatic);
    push(&mut out, grain);
    // c2
    push(&mut out, split_on);
    push(&mut out, split_pos);
    push(&mut out, color_mix);
    push(&mut out, contrast);
    // c3
    push(&mut out, tint_r);
    push(&mut out, tint_g);
    push(&mut out, tint_b);
    push(&mut out, bg_packed);
    out
}

/// Pack `cfg` into 64-byte `FxParams` with ABI v2 native activation compatibility.
///
/// Legacy ABI v2 native hosts (`bp_mac_fx.m` / `bp_win_fx.c`) activate the FX pass only
/// when `mode`, `palette`, `crt`, `chromatic`, `grain`, `contrast != 1.0`, or `tint != 1.0`
/// is set, and do not yet inspect `c2.x` (`split_enabled`) or `c3.w` (`bloom`/`glitch`).
/// When standalone `bloom`, `glitch`, or `split_enabled` is requested with no ABI v2
/// predicate active, this helper nudges `c2.w` (`contrast`) from `1.0` to `1.0002`
/// (`< 0.03 LSB` in 8-bit sRGB, visually identical) so ABI v2 hosts execute the FX pass.
pub fn pack_fx_params_compat_v2(cfg: &FxConfig) -> Vec<u8> {
    let mut packed = pack_fx_params(cfg);
    let needs_v2_nudge = (cfg.split_enabled
        || clamp_nan_lo(cfg.bloom, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.glitch, 0.0, 1.0) > 0.0001)
        && cfg.mode == FxMode::None
        && cfg.palette == FxPalette::Original
        && clamp_nan_lo(cfg.crt, 0.0, 1.0) <= 0.0001
        && clamp_nan_lo(cfg.chromatic, 0.0, 1.0) <= 0.0001
        && clamp_nan_lo(cfg.grain, 0.0, 1.0) <= 0.0001
        && (clamp_nan_lo(cfg.contrast, 0.5, 2.0) - 1.0).abs() <= 0.0001
        && (clamp_nan_lo(cfg.tint_r, 0.0, 1.0) - 1.0).abs() <= 0.0001
        && (clamp_nan_lo(cfg.tint_g, 0.0, 1.0) - 1.0).abs() <= 0.0001
        && (clamp_nan_lo(cfg.tint_b, 0.0, 1.0) - 1.0).abs() <= 0.0001;
    if needs_v2_nudge {
        let nudged: f32 = 1.0002;
        packed[44..48].copy_from_slice(&nudged.to_le_bytes());
    }
    packed
}

/// Serialize `FxConfig` to JSON with real JSON booleans.
pub fn fx_config_to_json(cfg: &FxConfig) -> Result<String, serde_json::Error> {
    serde_json::to_string(cfg)
}

/// Deserialize `FxConfig` from JSON with tolerant defaults for missing fields.
pub fn fx_config_from_json(json: &str) -> Result<FxConfig, serde_json::Error> {
    serde_json::from_str(json)
}

fn fx_msl_prologue() -> &'static str {
    r#"#include <metal_stdlib>
using namespace metal;

// Bloodpaper GPU Effects post-pass (MSL 3.x, ADR-0004 / ADR-0006).
struct Frame {
    float2 resolution;
    float time;
    float dt;
    float2 mouse;
    float speed;
    float pad;
};

struct FxParams {
    float4 c0;
    float4 c1;
    float4 c2;
    float4 c3;
};

#define FX_CONST constant
#define FX_F_VIEW constant Frame &
#define FX_P_VIEW constant FxParams &
#define FX_TEX texture2d<float> tex, sampler smp
#define FX_SAMPLE(tex, smp, uv) tex.sample(smp, clamp(uv, float2(0.0, 0.0), float2(1.0, 1.0)))
"#
}

fn fx_hlsl_prologue() -> &'static str {
    r#"// Bloodpaper GPU Effects post-pass (HLSL SM 5.0, ADR-0004 / ADR-0006).
cbuffer Frame : register(b0) {
    float fx_res_x : packoffset(c0.x);
    float fx_res_y : packoffset(c0.y);
    float fx_time : packoffset(c0.z);
    float fx_dt : packoffset(c0.w);
    float fx_mouse_x : packoffset(c1.x);
    float fx_mouse_y : packoffset(c1.y);
    float fx_speed : packoffset(c1.z);
    float fx_pad : packoffset(c1.w);
};

cbuffer FxParams : register(b1) {
    float4 c0 : packoffset(c0);
    float4 c1 : packoffset(c1);
    float4 c2 : packoffset(c2);
    float4 c3 : packoffset(c3);
};

Texture2D source_tex : register(t0);
SamplerState source_samp : register(s0);

struct FxFrameView {
    float2 resolution;
    float time;
    float dt;
    float2 mouse;
    float speed;
    float pad;
};

struct FxParamsView {
    float4 c0;
    float4 c1;
    float4 c2;
    float4 c3;
};

#define FX_CONST static const
#define FX_F_VIEW FxFrameView
#define FX_P_VIEW FxParamsView
#define FX_TEX Texture2D tex, SamplerState smp
#define FX_SAMPLE(tex, smp, uv) tex.Sample(smp, clamp(uv, float2(0.0, 0.0), float2(1.0, 1.0)))
"#
}

/// Byte-identical shared body emitted into both MSL 3.x and HLSL SM 5.0 post-pass shaders.
pub fn fx_shader_body() -> &'static str {
    r#"// 5x7 procedural ASCII glyph atlas (10 luminance-sorted glyphs: space . : - = + * # % @).
FX_CONST uint FX_GLYPH[70] = {
    0u, 0u, 0u, 0u, 0u, 0u, 0u,
    0u, 0u, 0u, 0u, 0u, 0u, 4u,
    0u, 0u, 4u, 0u, 0u, 4u, 0u,
    0u, 0u, 0u, 14u, 0u, 0u, 0u,
    0u, 0u, 14u, 0u, 14u, 0u, 0u,
    0u, 4u, 4u, 31u, 4u, 4u, 0u,
    0u, 4u, 21u, 14u, 21u, 4u, 0u,
    0u, 10u, 31u, 10u, 31u, 10u, 0u,
    17u, 2u, 4u, 4u, 8u, 17u, 0u,
    14u, 17u, 23u, 21u, 23u, 17u, 14u
};

// Exact 8x8 ordered Bayer matrix (0..63); stride by 8/bsize for 2x2, 4x4, 8x8.
FX_CONST uint FX_BAYER8[64] = {
    0u, 32u, 8u, 40u, 2u, 34u, 10u, 42u,
    48u, 16u, 56u, 24u, 50u, 18u, 58u, 26u,
    12u, 44u, 4u, 36u, 14u, 46u, 6u, 38u,
    60u, 28u, 52u, 20u, 62u, 30u, 54u, 22u,
    3u, 35u, 11u, 43u, 1u, 33u, 9u, 41u,
    51u, 19u, 59u, 27u, 49u, 17u, 57u, 25u,
    15u, 47u, 7u, 39u, 13u, 45u, 5u, 37u,
    63u, 31u, 55u, 23u, 61u, 29u, 53u, 21u
};

// GameBoy 4-tone olive palette (#0f380f, #306230, #8bac0f, #9bbc0f).
FX_CONST float3 FX_GB[4] = {
    float3(0.058823529, 0.219607843, 0.058823529),
    float3(0.188235294, 0.384313725, 0.188235294),
    float3(0.545098039, 0.674509804, 0.058823529),
    float3(0.607843137, 0.737254902, 0.058823529)
};

// CGA high-intensity 4-color palette (black, cyan, magenta, white).
FX_CONST float3 FX_CGA[4] = {
    float3(0.0, 0.0, 0.0),
    float3(0.333333333, 1.0, 1.0),
    float3(1.0, 0.333333333, 1.0),
    float3(1.0, 1.0, 1.0)
};

// Authentic 16-color PICO-8 palette.
FX_CONST float3 FX_PICO8[16] = {
    float3(0.0, 0.0, 0.0),
    float3(0.11372549, 0.168627451, 0.325490196),
    float3(0.494117647, 0.145098039, 0.325490196),
    float3(0.0, 0.529411765, 0.317647059),
    float3(0.670588235, 0.321568627, 0.211764706),
    float3(0.37254902, 0.341176471, 0.309803922),
    float3(0.760784314, 0.764705882, 0.780392157),
    float3(1.0, 0.945098039, 0.909803922),
    float3(1.0, 0.0, 0.301960784),
    float3(1.0, 0.639215686, 0.0),
    float3(1.0, 0.925490196, 0.152941176),
    float3(0.0, 0.894117647, 0.211764706),
    float3(0.160784314, 0.678431373, 1.0),
    float3(0.51372549, 0.462745098, 0.611764706),
    float3(1.0, 0.466666667, 0.658823529),
    float3(1.0, 0.8, 0.666666667)
};

// Authentic 16-color Commodore 64 (Pepto) palette.
FX_CONST float3 FX_C64[16] = {
    float3(0.0, 0.0, 0.0),
    float3(1.0, 1.0, 1.0),
    float3(0.533333333, 0.0, 0.0),
    float3(0.666666667, 1.0, 0.933333333),
    float3(0.8, 0.266666667, 0.8),
    float3(0.0, 0.8, 0.333333333),
    float3(0.0, 0.0, 0.666666667),
    float3(0.933333333, 0.933333333, 0.466666667),
    float3(0.866666667, 0.533333333, 0.333333333),
    float3(0.4, 0.266666667, 0.0),
    float3(1.0, 0.466666667, 0.466666667),
    float3(0.2, 0.2, 0.2),
    float3(0.466666667, 0.466666667, 0.466666667),
    float3(0.666666667, 1.0, 0.4),
    float3(0.0, 0.533333333, 1.0),
    float3(0.733333333, 0.733333333, 0.733333333)
};

static float3 fx_mix3(float3 a, float3 b, float t) {
    return a + (b - a) * t;
}

static float fx_luma(float3 c) {
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

static float fx_frac(float x) {
    return x - floor(x);
}

// Deterministic animated film grain hash (24 fps steps from Frame.time).
static float fx_hash(float2 p, float t) {
    float n = p.x * 12.9898 + p.y * 78.233 + floor(t * 24.0) * 37.719;
    return fx_frac(sin(n) * 43758.5453);
}

// 64x64 Blue-Noise interleaved gradient/triangle threshold approximation.
static float fx_blue_noise64(float2 px) {
    float2 p = float2((float)(((uint)floor(max(px.x, 0.0))) % 64u),
                      (float)(((uint)floor(max(px.y, 0.0))) % 64u));
    float ig = fx_frac(52.9829189 * fx_frac(dot(p, float2(0.06711056, 0.00583715))));
    float ig2 = fx_frac(52.9829189 * fx_frac(dot(p + float2(17.0, 31.0), float2(0.06711056, 0.00583715))));
    return clamp((ig + (1.0 - ig2)) * 0.5, 0.0, 1.0);
}

static float3 fx_palette_map(float3 c, int pal_id, float3 tint) {
    if (pal_id == 1) {
        return fx_luma(c) > 0.5 ? float3(1.0, 1.0, 1.0) : float3(0.0, 0.0, 0.0);
    }
    if (pal_id == 2) {
        float3 best = FX_GB[0];
        float bd = 1.0e9;
        for (int i = 0; i < 4; i++) {
            float3 d = c - FX_GB[i];
            float dd = dot(d, d);
            if (dd < bd) { bd = dd; best = FX_GB[i]; }
        }
        return best;
    }
    if (pal_id == 3) {
        float3 best = FX_CGA[0];
        float bd = 1.0e9;
        for (int i = 0; i < 4; i++) {
            float3 d = c - FX_CGA[i];
            float dd = dot(d, d);
            if (dd < bd) { bd = dd; best = FX_CGA[i]; }
        }
        return best;
    }
    if (pal_id == 4) {
        float3 best = FX_PICO8[0];
        float bd = 1.0e9;
        for (int i = 0; i < 16; i++) {
            float3 d = c - FX_PICO8[i];
            float dd = dot(d, d);
            if (dd < bd) { bd = dd; best = FX_PICO8[i]; }
        }
        return best;
    }
    if (pal_id == 5) {
        float3 best = FX_C64[0];
        float bd = 1.0e9;
        for (int i = 0; i < 16; i++) {
            float3 d = c - FX_C64[i];
            float dd = dot(d, d);
            if (dd < bd) { bd = dd; best = FX_C64[i]; }
        }
        return best;
    }
    if (pal_id == 6) {
        // Custom 3-stop architectural ramp derived from tint.
        float lum = clamp(fx_luma(c), 0.0, 1.0);
        float3 s0 = tint * 0.14;
        float3 s1 = tint * 0.78;
        float3 s2 = clamp(fx_mix3(tint, float3(1.0, 1.0, 1.0), 0.72), float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
        return lum < 0.5 ? fx_mix3(s0, s1, lum * 2.0) : fx_mix3(s1, s2, (lum - 0.5) * 2.0);
    }
    return c;
}

static float3 fx_sample_rgb(FX_TEX, float2 uv, float chroma) {
    float3 out_c = FX_SAMPLE(tex, smp, uv).rgb;
    if (chroma > 0.0001) {
        float2 cc = uv - float2(0.5, 0.5);
        float2 off = cc * (0.025 * chroma);
        float r = FX_SAMPLE(tex, smp, uv + off).r;
        float g = out_c.g;
        float b = FX_SAMPLE(tex, smp, uv - off).b;
        out_c = float3(r, g, b);
    }
    return out_c;
}

static float3 fx_cmyk_dot(float2 rq_base, float2 res, float cell, float angle, float lum_val, float ink_mask) {
    float ca = cos(angle);
    float sa = sin(angle);
    float2 q = float2(rq_base.x * ca - rq_base.y * sa, rq_base.x * sa + rq_base.y * ca) / cell;
    float2 l = (q - floor(q)) - float2(0.5, 0.5);
    float rad = 0.56 * sqrt(clamp(lum_val, 0.0, 1.0));
    float aa = 0.75 / max(cell, 1.0);
    float dot_m = 1.0 - smoothstep(rad - aa, rad + aa, length(l));
    return float3(dot_m * ink_mask, dot_m * ink_mask, dot_m * ink_mask);
}

static float3 fx_bloom_tap(FX_TEX, float2 uv, float2 res, float bloom) {
    float2 px = float2(2.5, 2.5) / max(res, float2(1.0, 1.0));
    float3 acc = float3(0.0, 0.0, 0.0);
    float3 s0 = FX_SAMPLE(tex, smp, uv + float2(px.x, px.y)).rgb;
    float3 s1 = FX_SAMPLE(tex, smp, uv + float2(-px.x, px.y)).rgb;
    float3 s2 = FX_SAMPLE(tex, smp, uv + float2(px.x, -px.y)).rgb;
    float3 s3 = FX_SAMPLE(tex, smp, uv + float2(-px.x, -px.y)).rgb;
    float2 px2 = px * 2.5;
    float3 s4 = FX_SAMPLE(tex, smp, uv + float2(px2.x, 0.0)).rgb;
    float3 s5 = FX_SAMPLE(tex, smp, uv + float2(-px2.x, 0.0)).rgb;
    float3 s6 = FX_SAMPLE(tex, smp, uv + float2(0.0, px2.y)).rgb;
    float3 s7 = FX_SAMPLE(tex, smp, uv + float2(0.0, -px2.y)).rgb;
    acc = (s0 + s1 + s2 + s3) * 0.16 + (s4 + s5 + s6 + s7) * 0.09;
    float lum = fx_luma(acc);
    float thr = smoothstep(0.42, 0.95, lum);
    return acc * thr * (bloom * 1.15);
}

static float3 fx_fs_main(FX_F_VIEW f, FX_P_VIEW p, FX_TEX, float2 uv) {
    int mode = (int)floor(p.c0.x + 0.5);
    float density = max(p.c0.y, 1.0);
    float scale = max(p.c0.z, 0.01);
    int bsize = (int)floor(p.c0.w + 0.5);
    if (bsize <= 2) { bsize = 2; } else if (bsize <= 4) { bsize = 4; } else { bsize = 8; }
    int pal_id = (int)floor(p.c1.x + 0.5);
    float crt = clamp(p.c1.y, 0.0, 1.0);
    float chroma = clamp(p.c1.z, 0.0, 1.0);
    float grain = clamp(p.c1.w, 0.0, 1.0);
    float split_on = p.c2.x;
    float split_pos = clamp(p.c2.y, 0.0, 1.0);
    float mixv = clamp(p.c2.z, 0.0, 1.0);
    float contrast = clamp(p.c2.w, 0.5, 2.0);
    float3 tint = clamp(float3(p.c3.x, p.c3.y, p.c3.z), float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
    float packed_bg = max(p.c3.w, 0.0);
    float bloom = clamp((packed_bg - floor(packed_bg / 256.0) * 256.0) / 255.0, 0.0, 1.0);
    float glitch = clamp(floor(packed_bg / 256.0) / 255.0, 0.0, 1.0);

    // CRT barrel curvature warps sampling coordinates for the whole FX stack.
    float2 suv = uv;
    float inb = 1.0;
    float r2 = 0.0;
    if (crt > 0.0001) {
        float2 cc0 = uv - float2(0.5, 0.5);
        r2 = dot(cc0, cc0);
        suv = float2(0.5, 0.5) + cc0 * (1.0 + 0.12 * crt * r2);
        inb = step(0.0, suv.x) * step(suv.x, 1.0) * step(0.0, suv.y) * step(suv.y, 1.0);
    }

    // Glitch horizontal scan-slice RGB displacement.
    float g_shift = 0.0;
    if (glitch > 0.0001) {
        float slice_y = floor(suv.y * 28.0);
        float sh = fx_hash(float2(slice_y, 3.7), f.time * 0.5);
        if (sh > 0.72) {
            g_shift = (sh - 0.86) * 0.16 * glitch;
            suv.x = clamp(suv.x + g_shift, 0.0, 1.0);
        }
    }

    float3 raw_col = FX_SAMPLE(tex, smp, uv).rgb;
    float3 col = fx_sample_rgb(tex, smp, suv, chroma + glitch * 0.45);
    float2 cuv = clamp(suv, float2(0.0, 0.0), float2(1.0, 1.0));

    if (mode == 1) {
        float cell = max(4.0, f.resolution.x * scale / density);
        float2 g = cuv * f.resolution / cell;
        float2 cid = floor(g);
        float2 l = g - cid;
        float2 center = (cid + float2(0.5, 0.5)) * cell / f.resolution;
        float3 src = fx_sample_rgb(tex, smp, center, chroma);
        float lum = clamp(fx_luma(src), 0.0, 1.0);
        int gi = (int)floor(lum * 9.999);
        if (gi < 0) { gi = 0; }
        if (gi > 9) { gi = 9; }
        int gx = (int)floor(l.x * 8.0);
        int gy = (int)floor(l.y * 8.0);
        uint bit = 0u;
        if (gx >= 1 && gx <= 5 && gy >= 0 && gy <= 6) {
            bit = (FX_GLYPH[gi * 7 + gy] >> (uint)(5 - gx)) & 1u;
        }
        float3 fg = fx_mix3(tint * (0.45 + 0.85 * lum), src * 1.25, mixv);
        float3 bg = fx_mix3(float3(0.02, 0.02, 0.02), src * 0.14, mixv);
        col = bit != 0u ? fg : bg;
    } else if (mode == 2) {
        float cell = max(3.0, f.resolution.x * scale / density * 0.75);
        float2 q = cuv * f.resolution / cell;
        float s45 = 0.70710678;
        float2 rq = float2(q.x * s45 - q.y * s45, q.x * s45 + q.y * s45);
        float2 cid = floor(rq);
        float2 l = rq - cid - float2(0.5, 0.5);
        float2 rc = cid + float2(0.5, 0.5);
        float2 center = float2(rc.x * s45 + rc.y * s45, -rc.x * s45 + rc.y * s45) * cell / f.resolution;
        float3 src = fx_sample_rgb(tex, smp, center, chroma);
        float lum = clamp((fx_luma(src) - 0.5) * 1.08 + 0.5, 0.0, 1.0);
        float rad = 0.72 * sqrt(lum);
        float aa = 0.75 / cell;
        float mask = 1.0 - smoothstep(rad - aa, rad + aa, length(l));
        float3 ink = fx_mix3(tint * (0.45 + 0.75 * lum), src * 1.25, mixv);
        float3 paper = fx_mix3(float3(0.02, 0.02, 0.02), src * 0.10, mixv);
        col = fx_mix3(paper, ink, mask);
    } else if (mode == 3) {
        float px_scale = max(1.0, floor(scale * 2.0));
        float2 px = max(cuv * f.resolution / px_scale, float2(0.0, 0.0));
        uint ubsize = (uint)bsize;
        uint bx = ((uint)floor(px.x)) % ubsize;
        uint by = ((uint)floor(px.y)) % ubsize;
        uint bstep = 8u / ubsize;
        float thr = ((float)FX_BAYER8[(by * bstep) * 8u + bx * bstep] + 0.5) / (float)(bsize * bsize);
        float levels = clamp(floor(density / 16.0), 2.0, 8.0);
        float3 src = fx_sample_rgb(tex, smp, suv, chroma);
        if (pal_id == 0) {
            float lum = clamp(fx_luma(src), 0.0, 1.0);
            float qv = clamp(floor(lum * levels + thr) / levels, 0.0, 1.0);
            col = clamp(fx_mix3(tint * qv, src * (qv / max(lum, 0.001)), mixv), float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
        } else {
            float3 dith = clamp(src + float3(thr - 0.5, thr - 0.5, thr - 0.5) / levels, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
            col = fx_palette_map(dith, pal_id, tint);
        }
    } else if (mode == 4) {
        float3 src = fx_sample_rgb(tex, smp, suv, chroma);
        if (pal_id == 0) {
            col = floor(clamp(src, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)) * 3.999) / 3.0;
        } else {
            col = fx_palette_map(src, pal_id, tint);
        }
    } else if (mode == 5) {
        // 2x4 Braille / LED dot matrix.
        float cell_w = max(4.0, f.resolution.x * scale / density);
        float cell_h = cell_w * 2.0;
        float2 cell_sz = float2(cell_w, cell_h);
        float2 g = cuv * f.resolution / cell_sz;
        float2 cid = floor(g);
        float2 l = g - cid;
        float2 sub = float2(floor(l.x * 2.0), floor(l.y * 4.0));
        float2 sf = float2(fx_frac(l.x * 2.0) - 0.5, fx_frac(l.y * 4.0) - 0.5);
        float2 sub_uv = (cid * cell_sz + (sub + float2(0.5, 0.5)) * float2(cell_w * 0.5, cell_h * 0.25)) / f.resolution;
        float3 src = fx_sample_rgb(tex, smp, sub_uv, chroma);
        float lum = clamp(fx_luma(src), 0.0, 1.0);
        float thr = (float)FX_BAYER8[(((uint)sub.y) & 3u) * 8u + (((uint)sub.x) & 1u) * 4u] / 64.0;
        float dot_on = lum > thr * 0.85 ? 1.0 : 0.0;
        float dot_m = (1.0 - smoothstep(0.26, 0.42, length(sf))) * dot_on;
        float3 fg = fx_mix3(tint * (0.55 + 0.75 * lum), src * 1.35, mixv);
        float3 bg = float3(0.03, 0.035, 0.04);
        col = fx_mix3(bg, fg, dot_m);
    } else if (mode == 6) {
        // 4-angle CMYK halftone (15 / 75 / 0 / 45 deg).
        float cell = max(3.5, f.resolution.x * scale / density * 0.72);
        float2 px = cuv * f.resolution;
        float3 src = fx_sample_rgb(tex, smp, suv, chroma);
        float k_val = 1.0 - max(src.r, max(src.g, src.b));
        float inv_k = 1.0 / max(1.0 - k_val, 0.001);
        float c_val = clamp((1.0 - src.r - k_val) * inv_k, 0.0, 1.0);
        float m_val = clamp((1.0 - src.g - k_val) * inv_k, 0.0, 1.0);
        float y_val = clamp((1.0 - src.b - k_val) * inv_k, 0.0, 1.0);
        float dc = fx_cmyk_dot(px, f.resolution, cell, 0.26179939, c_val, 1.0).x;
        float dm = fx_cmyk_dot(px, f.resolution, cell, 1.30899694, m_val, 1.0).x;
        float dy = fx_cmyk_dot(px, f.resolution, cell, 0.0, y_val, 1.0).x;
        float dk = fx_cmyk_dot(px, f.resolution, cell, 0.78539816, k_val, 1.0).x;
        float3 paper = float3(0.95, 0.94, 0.90);
        float3 print_c = paper;
        print_c = print_c * (float3(1.0, 1.0, 1.0) - float3(0.88, 0.14, 0.04) * dc);
        print_c = print_c * (float3(1.0, 1.0, 1.0) - float3(0.06, 0.86, 0.16) * dm);
        print_c = print_c * (float3(1.0, 1.0, 1.0) - float3(0.02, 0.08, 0.92) * dy);
        print_c = print_c * (float3(1.0, 1.0, 1.0) - float3(0.92, 0.92, 0.92) * dk);
        col = fx_mix3(fx_mix3(print_c, tint * fx_luma(print_c), 0.25), print_c, mixv);
    } else if (mode == 7) {
        // 64x64 Blue-Noise threshold dither.
        float px_scale = max(1.0, floor(scale * 2.0));
        float2 px = cuv * f.resolution / px_scale;
        float bn = fx_blue_noise64(px);
        float levels = clamp(floor(density / 16.0), 2.0, 8.0);
        float3 src = fx_sample_rgb(tex, smp, suv, chroma);
        if (pal_id == 0) {
            float lum = clamp(fx_luma(src), 0.0, 1.0);
            float qv = clamp(floor(lum * levels + bn) / levels, 0.0, 1.0);
            col = clamp(fx_mix3(tint * qv, src * (qv / max(lum, 0.001)), mixv), float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
        } else {
            float3 dith = clamp(src + float3(bn - 0.5, bn - 0.5, bn - 0.5) / levels, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));
            col = fx_palette_map(dith, pal_id, tint);
        }
    } else if (mode == 8) {
        // Crisp Pixel Art nearest-block quantization with subtle pixel grid edge.
        float px_sz = max(2.0, floor(f.resolution.x * scale / max(density * 1.5, 16.0)));
        float2 cell_uv = (floor(cuv * f.resolution / px_sz) + float2(0.5, 0.5)) * px_sz / f.resolution;
        float3 src = fx_sample_rgb(tex, smp, cell_uv, chroma);
        if (pal_id == 0) {
            col = floor(clamp(src, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)) * 7.999) / 7.0;
        } else {
            col = fx_palette_map(src, pal_id, tint);
        }
    }

    if (mode != 3 && mode != 4 && mode != 7 && mode != 8 && pal_id != 0) {
        col = fx_palette_map(col, pal_id, tint);
    }

    if (bloom > 0.0001) {
        col = col + fx_bloom_tap(tex, smp, suv, f.resolution, bloom);
    }

    if (crt > 0.0001) {
        float scan = 0.5 + 0.5 * sin(suv.y * f.resolution.y * 2.0943951);
        col = col * (1.0 - crt * 0.28 * (1.0 - scan));
        uint pxi = (uint)floor(clamp(suv.x, 0.0, 1.0) * f.resolution.x);
        uint pm = pxi - (pxi / 3u) * 3u;
        float3 pmask = float3(pm == 0u ? 1.06 : 0.96, pm == 1u ? 1.06 : 0.96, pm == 2u ? 1.06 : 0.96);
        col = col * fx_mix3(float3(1.0, 1.0, 1.0), pmask, crt * 0.6);
        col = col * clamp(1.0 - crt * 0.5 * r2, 0.0, 1.0);
        col = col * inb;
    }

    if (grain > 0.0001) {
        float2 gp = floor(clamp(uv, float2(0.0, 0.0), float2(1.0, 1.0)) * f.resolution);
        float gr = fx_hash(gp, f.time) - 0.5;
        col = col + float3(gr, gr, gr) * (grain * 0.35);
    }

    col = (col - float3(0.5, 0.5, 0.5)) * contrast + float3(0.5, 0.5, 0.5);
    col = col * tint;
    col = clamp(col, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0));

    if (split_on >= 0.5) {
        if (uv.x < split_pos) {
            col = raw_col;
        }
        if ((uint)floor(uv.x * f.resolution.x) == (uint)floor(clamp(split_pos, 0.0, 0.9999) * f.resolution.x)) {
            col = float3(1.0, 1.0, 1.0);
        }
    }
    return col;
}
"#
}

fn fx_msl_epilogue() -> &'static str {
    r#"vertex float4 fx_vs(uint i [[vertex_id]]) {
    float2 p = float2(float((i << 1u) & 2u), float(i & 2u));
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

fragment float4 fx_fs(
    float4 pos [[position]],
    constant Frame &f [[buffer(0)]],
    constant FxParams &p [[buffer(1)]],
    texture2d<float> source_tex [[texture(0)]],
    sampler source_samp [[sampler(0)]]) {
    float2 uv = pos.xy / max(f.resolution, float2(1.0, 1.0));
    float3 col = fx_fs_main(f, p, source_tex, source_samp, uv);
    return float4(col, 1.0);
}
"#
}

fn fx_hlsl_epilogue() -> &'static str {
    r#"float4 fx_vs(uint i : SV_VertexID) : SV_Position {
    float2 p = float2(float((i << 1u) & 2u), float(i & 2u));
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

float4 fx_fs(float4 pos : SV_Position) : SV_Target {
    FxFrameView f;
    f.resolution = float2(fx_res_x, fx_res_y);
    f.time = fx_time;
    f.dt = fx_dt;
    f.mouse = float2(fx_mouse_x, fx_mouse_y);
    f.speed = fx_speed;
    f.pad = fx_pad;
    FxParamsView p;
    p.c0 = c0;
    p.c1 = c1;
    p.c2 = c2;
    p.c3 = c3;
    float2 uv = pos.xy / max(f.resolution, float2(1.0, 1.0));
    float3 col = fx_fs_main(f, p, source_tex, source_samp, uv);
    return float4(col, 1.0);
}
"#
}

/// Generate the Metal Shading Language 3.x post-pass source (`fx_vs`, `fx_fs`).
pub fn generate_fx_msl() -> String {
    format!("{}\n{}\n{}", fx_msl_prologue(), fx_shader_body(), fx_msl_epilogue())
}

/// Generate the D3D11 HLSL SM 5.0 post-pass source (`fx_vs`, `fx_fs`).
pub fn generate_fx_hlsl() -> String {
    format!("{}\n{}\n{}", fx_hlsl_prologue(), fx_shader_body(), fx_hlsl_epilogue())
}

/// Generate the FX post-pass shader for the target OS (`true` = Windows HLSL, `false` = macOS MSL).
pub fn generate_fx_shader_for_os(is_windows: bool) -> String {
    if is_windows {
        generate_fx_hlsl()
    } else {
        generate_fx_msl()
    }
}

const FUSED_FX_WGSL_BLOCK: &str = r#"
struct FxParams {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
};

@group(0) @binding(2) var<uniform> fx_params: FxParams;

fn fx_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn fx_hash(p: vec2<f32>, t: f32) -> f32 {
    let n = p.x * 12.9898 + p.y * 78.233 + floor(t * 24.0) * 37.719;
    return fract(sin(n) * 43758.5453);
}

fn fx_bayer4(bx: u32, by: u32) -> f32 {
    let m = array<u32, 16>(
        0u, 8u, 2u, 10u,
        12u, 4u, 14u, 6u,
        3u, 11u, 1u, 9u,
        15u, 7u, 13u, 5u
    );
    let idx = (by & 3u) * 4u + (bx & 3u);
    return (f32(m[idx]) + 0.5) / 16.0;
}

fn fx_blue_noise(px: vec2<f32>) -> f32 {
    let p = vec2<f32>(f32(u32(floor(max(px.x, 0.0))) % 64u), f32(u32(floor(max(px.y, 0.0))) % 64u));
    let a = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    let b = fract(52.9829189 * fract(dot(p + vec2<f32>(17.0, 31.0), vec2<f32>(0.06711056, 0.00583715))));
    return clamp((a + (1.0 - b)) * 0.5, 0.0, 1.0);
}

fn fx_palette_apply(c: vec3<f32>, pal_id: i32, tint: vec3<f32>) -> vec3<f32> {
    if (pal_id == 1) {
        if (fx_luma(c) > 0.5) { return vec3<f32>(1.0); }
        return vec3<f32>(0.0);
    }
    if (pal_id == 2) {
        let pal = array<vec3<f32>, 4>(
            vec3<f32>(0.0588, 0.2196, 0.0588),
            vec3<f32>(0.1882, 0.3843, 0.1882),
            vec3<f32>(0.5451, 0.6745, 0.0588),
            vec3<f32>(0.6078, 0.7373, 0.0588)
        );
        var best = pal[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - pal[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = pal[i]; }
        }
        return best;
    }
    if (pal_id == 3) {
        let pal = array<vec3<f32>, 4>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.3333, 1.0, 1.0),
            vec3<f32>(1.0, 0.3333, 1.0),
            vec3<f32>(1.0, 1.0, 1.0)
        );
        var best = pal[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - pal[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = pal[i]; }
        }
        return best;
    }
    if (pal_id == 4) {
        let pal = array<vec3<f32>, 8>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.1137, 0.1686, 0.3255),
            vec3<f32>(0.4941, 0.1451, 0.3255),
            vec3<f32>(0.0, 0.5294, 0.3176),
            vec3<f32>(0.7608, 0.7647, 0.7804),
            vec3<f32>(1.0, 0.0, 0.3020),
            vec3<f32>(1.0, 0.6392, 0.0),
            vec3<f32>(1.0, 0.9451, 0.9098)
        );
        var best = pal[0];
        var bd = 1.0e9;
        for (var i = 0; i < 8; i = i + 1) {
            let d = c - pal[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = pal[i]; }
        }
        return best;
    }
    if (pal_id == 5) {
        let pal = array<vec3<f32>, 8>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(1.0, 1.0, 1.0),
            vec3<f32>(0.5333, 0.0, 0.0),
            vec3<f32>(0.6667, 1.0, 0.9333),
            vec3<f32>(0.8, 0.2667, 0.8),
            vec3<f32>(0.0, 0.8, 0.3333),
            vec3<f32>(0.0, 0.0, 0.6667),
            vec3<f32>(0.9333, 0.9333, 0.4667)
        );
        var best = pal[0];
        var bd = 1.0e9;
        for (var i = 0; i < 8; i = i + 1) {
            let d = c - pal[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = pal[i]; }
        }
        return best;
    }
    if (pal_id == 6) {
        let lum = clamp(fx_luma(c), 0.0, 1.0);
        if (lum < 0.5) {
            return mix(tint * 0.14, tint * 0.78, lum * 2.0);
        }
        return mix(tint * 0.78, clamp(mix(tint, vec3<f32>(1.0), 0.72), vec3<f32>(0.0), vec3<f32>(1.0)), (lum - 0.5) * 2.0);
    }
    return c;
}

fn fx_shade_rgb(uv: vec2<f32>, t: f32, chroma: f32) -> vec3<f32> {
    let cuv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    var col = shade(cuv, t);
    if (chroma > 0.0001) {
        let off = (cuv - vec2<f32>(0.5)) * (0.025 * chroma);
        col = vec3<f32>(
            shade(clamp(cuv + off, vec2<f32>(0.0), vec2<f32>(1.0)), t).r,
            col.g,
            shade(clamp(cuv - off, vec2<f32>(0.0), vec2<f32>(1.0)), t).b
        );
    }
    return col;
}

@fragment
fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let uv = pos.xy / res;
    let t = frame.time * max(params.speed, 0.0) + frame.seed;

    let mode = i32(floor(fx_params.c0.x + 0.5));
    let density = max(fx_params.c0.y, 1.0);
    let scale = max(fx_params.c0.z, 0.01);
    let pal_id = i32(floor(fx_params.c1.x + 0.5));
    let crt = clamp(fx_params.c1.y, 0.0, 1.0);
    let chroma = clamp(fx_params.c1.z, 0.0, 1.0);
    let grain = clamp(fx_params.c1.w, 0.0, 1.0);
    let split_on = fx_params.c2.x;
    let split_pos = clamp(fx_params.c2.y, 0.0, 1.0);
    let mixv = clamp(fx_params.c2.z, 0.0, 1.0);
    let contrast = clamp(fx_params.c2.w, 0.5, 2.0);
    let tint = clamp(fx_params.c3.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    let packed_bg = max(fx_params.c3.w, 0.0);
    let bloom = clamp((packed_bg - floor(packed_bg / 256.0) * 256.0) / 255.0, 0.0, 1.0);
    let glitch = clamp(floor(packed_bg / 256.0) / 255.0, 0.0, 1.0);

    var suv = uv;
    var inb = 1.0;
    var r2 = 0.0;
    if (crt > 0.0001) {
        let cc0 = uv - vec2<f32>(0.5);
        r2 = dot(cc0, cc0);
        suv = vec2<f32>(0.5) + cc0 * (1.0 + 0.12 * crt * r2);
        inb = step(0.0, suv.x) * step(suv.x, 1.0) * step(0.0, suv.y) * step(suv.y, 1.0);
    }

    if (glitch > 0.0001) {
        let slice_y = floor(suv.y * 28.0);
        let sh = fx_hash(vec2<f32>(slice_y, 3.7), t * 0.5);
        if (sh > 0.72) {
            suv.x = clamp(suv.x + (sh - 0.86) * 0.16 * glitch, 0.0, 1.0);
        }
    }

    let raw_col = shade(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), t);
    var col = fx_shade_rgb(suv, t, chroma + glitch * 0.45);
    let cuv = clamp(suv, vec2<f32>(0.0), vec2<f32>(1.0));

    if (mode == 1) {
        let cell = max(4.0, res.x * scale / density);
        let g = cuv * res / cell;
        let cid = floor(g);
        let l = g - cid - vec2<f32>(0.5);
        let src = fx_shade_rgb((cid + vec2<f32>(0.5)) * cell / res, t, chroma);
        let lum = clamp(fx_luma(src), 0.0, 1.0);
        let stroke = 1.0 - smoothstep(0.18 + lum * 0.25, 0.26 + lum * 0.25, max(abs(l.x), abs(l.y)));
        col = mix(src * 0.12, mix(tint * (0.45 + 0.85 * lum), src * 1.25, mixv), stroke);
    } else if (mode == 2 || mode == 6) {
        let cell = max(3.0, res.x * scale / density * 0.75);
        let q = cuv * res / cell;
        let l = (q - floor(q)) - vec2<f32>(0.5);
        let src = fx_shade_rgb((floor(q) + vec2<f32>(0.5)) * cell / res, t, chroma);
        let lum = clamp(fx_luma(src), 0.0, 1.0);
        let rad = 0.65 * sqrt(lum);
        let mask = 1.0 - smoothstep(rad - 0.08, rad + 0.08, length(l));
        col = mix(src * 0.10, mix(tint, src * 1.2, mixv), mask);
    } else if (mode == 3) {
        let px = floor(cuv * res / max(1.0, floor(scale * 2.0)));
        let thr = fx_bayer4(u32(max(px.x, 0.0)), u32(max(px.y, 0.0)));
        let levels = clamp(floor(density / 16.0), 2.0, 8.0);
        let lum = clamp(fx_luma(col), 0.0, 1.0);
        let qv = clamp(floor(lum * levels + thr) / levels, 0.0, 1.0);
        col = mix(tint * qv, col * (qv / max(lum, 0.001)), mixv);
    } else if (mode == 4 || mode == 8) {
        let px_sz = max(2.0, floor(res.x * scale / max(density * 1.5, 16.0)));
        let src = fx_shade_rgb((floor(cuv * res / px_sz) + vec2<f32>(0.5)) * px_sz / res, t, chroma);
        col = floor(clamp(src, vec3<f32>(0.0), vec3<f32>(1.0)) * 5.999) / 5.0;
    } else if (mode == 5) {
        let cell_sz = vec2<f32>(max(4.0, res.x * scale / density), max(8.0, res.x * scale / density * 2.0));
        let g = cuv * res / cell_sz;
        let l = g - floor(g);
        let sf = fract(vec2<f32>(l.x * 2.0, l.y * 4.0)) - vec2<f32>(0.5);
        let dot_m = 1.0 - smoothstep(0.24, 0.42, length(sf));
        col = mix(vec3<f32>(0.03, 0.035, 0.04), mix(tint, col * 1.35, mixv), dot_m * step(0.18, fx_luma(col)));
    } else if (mode == 7) {
        let bn = fx_blue_noise(cuv * res / max(1.0, floor(scale * 2.0)));
        let levels = clamp(floor(density / 16.0), 2.0, 8.0);
        let lum = clamp(fx_luma(col), 0.0, 1.0);
        let qv = clamp(floor(lum * levels + bn) / levels, 0.0, 1.0);
        col = mix(tint * qv, col * (qv / max(lum, 0.001)), mixv);
    }

    if (pal_id != 0) {
        col = fx_palette_apply(col, pal_id, tint);
    }

    if (bloom > 0.0001) {
        let off = vec2<f32>(3.0, 3.0) / res;
        let b0 = shade(clamp(cuv + vec2<f32>(off.x, off.y), vec2<f32>(0.0), vec2<f32>(1.0)), t);
        let b1 = shade(clamp(cuv + vec2<f32>(-off.x, off.y), vec2<f32>(0.0), vec2<f32>(1.0)), t);
        let b2 = shade(clamp(cuv + vec2<f32>(off.x, -off.y), vec2<f32>(0.0), vec2<f32>(1.0)), t);
        let b3 = shade(clamp(cuv + vec2<f32>(-off.x, -off.y), vec2<f32>(0.0), vec2<f32>(1.0)), t);
        let glow = (b0 + b1 + b2 + b3) * 0.25;
        col = col + glow * smoothstep(0.42, 0.95, fx_luma(glow)) * (bloom * 1.15);
    }

    if (crt > 0.0001) {
        let scan = 0.5 + 0.5 * sin(suv.y * res.y * 2.0943951);
        col = col * (1.0 - crt * 0.28 * (1.0 - scan));
        col = col * clamp(1.0 - crt * 0.5 * r2, 0.0, 1.0) * inb;
    }

    if (grain > 0.0001) {
        let gp = floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res);
        let gr = fx_hash(gp, t) - 0.5;
        col = col + vec3<f32>(gr) * (grain * 0.35);
    }

    col = clamp((col - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0)) * tint;
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));

    if (split_on >= 0.5) {
        if (uv.x < split_pos) {
            col = raw_col;
        }
        if (u32(floor(uv.x * res.x)) == u32(floor(clamp(split_pos, 0.0, 0.9999) * res.x))) {
            col = vec3<f32>(1.0);
        }
    }
    return vec4<f32>(col, 1.0);
}
"#;

/// Fuse any curated or custom WGSL shader containing `fn shade(uv: vec2<f32>, t: f32) -> vec3<f32>`
/// with the GPU FX stack into ONE single-pass WGSL module (zero intermediate render target).
///
/// Note: The single-pass fused WGSL path uses a compact fast-path approximation (4x4 Bayer,
/// 8-color compact retro palettes, 4-tap bloom, procedural ASCII stroke blocks) to stay
/// lightweight without extra textures; full 5x7 glyph atlas, 8x8 Bayer, 4-angle CMYK, and
/// 16-color palettes live in the standalone `generate_fx_msl`/`generate_fx_hlsl` post-pass.
pub fn generate_fused_shader_fx_wgsl(source_wgsl: &str) -> Result<String, ShaderError> {
    validate_shader_entry_points(source_wgsl)?;
    if !source_wgsl.contains("fn shade(") {
        return Err(ShaderError::Fuse(
            "source WGSL must define `fn shade(uv: vec2<f32>, t: f32) -> vec3<f32>`".to_owned(),
        ));
    }
    let frag_idx = source_wgsl
        .find("@fragment")
        .ok_or_else(|| ShaderError::Fuse("source WGSL missing @fragment entry point".to_owned()))?;

    let prefix = &source_wgsl[..frag_idx];
    let binding_line = "@group(0) @binding(1) var<uniform> params: Params;";
    if !prefix.contains(binding_line) {
        return Err(ShaderError::Fuse(
            "source WGSL missing `@group(0) @binding(1) var<uniform> params: Params;`".to_owned(),
        ));
    }

    // Preserve live `@group(0) @binding(1) var<uniform> params: Params;` so `params.speed`
    // and all source shader uniforms remain live while `fx_params` binds at `@binding(2)`.
    let mut fused = String::with_capacity(prefix.len() + FUSED_FX_WGSL_BLOCK.len() + 16);
    fused.push_str(prefix);
    fused.push('\n');
    fused.push_str(FUSED_FX_WGSL_BLOCK);
    Ok(fused)
}

/// Fuse a WGSL source shader with the GPU FX stack and compile it through `naga`
/// to both MSL (`(0)`) and HLSL SM 5.0 (`(1)`), preserving live `Frame` (`b0`),
/// live source `Params` (`b1`), and `FxParams` (`b2`).
///
/// Note: ABI v3 native wallpaper/preview runners currently execute FX via the universal
/// two-pass post-FX pipeline (covering shaders, images, videos, and scenes uniformly);
/// callers using fused single-pass output must bind `FxParams` at buffer slot 2 (`b2`).
pub fn compile_fused_shader_fx(source_wgsl: &str) -> Result<(String, String), ShaderError> {
    use naga::back::{hlsl, msl};
    let fused_wgsl = generate_fused_shader_fx_wgsl(source_wgsl)?;
    let msl_bindings = [
        (0, 0, msl::BindTarget { buffer: Some(0), ..msl::BindTarget::default() }),
        (0, 1, msl::BindTarget { buffer: Some(1), ..msl::BindTarget::default() }),
        (0, 2, msl::BindTarget { buffer: Some(2), ..msl::BindTarget::default() }),
    ];
    let hlsl_bindings = [
        (0, 0, hlsl::BindTarget { space: 0, register: 0, binding_array_size: None }),
        (0, 1, hlsl::BindTarget { space: 0, register: 1, binding_array_size: None }),
        (0, 2, hlsl::BindTarget { space: 0, register: 2, binding_array_size: None }),
    ];
    let msl = compile_wgsl_to_msl_with_map(&fused_wgsl, &["shader_vs", "shader_fs"], &msl_bindings)?;
    let hlsl = compile_wgsl_to_hlsl_with_map(&fused_wgsl, &hlsl_bindings, true)?;
    Ok((msl, hlsl))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::builtin_wgsl_source;

    #[test]
    fn fx_params_default_matches_locked_64_byte_golden() {
        let b = pack_fx_params(&FxConfig::default());
        assert_eq!(b.len(), FX_PARAMS_BYTES);
        assert_eq!(FX_FRAME_BYTES, 32);
        let expected: [u8; 64] = [
            0, 0, 0, 0, 0, 0, 128, 66, 0, 0, 64, 63, 0, 0, 128, 64,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 63, 154, 153, 89, 63, 0, 0, 128, 63,
            0, 0, 128, 63, 0, 0, 128, 63, 0, 0, 128, 63, 0, 0, 0, 0,
        ];
        assert_eq!(b.as_slice(), expected.as_slice());
    }

    #[test]
    fn fx_params_bloom_and_glitch_pack_losslessly_into_c3_w() {
        let cfg = FxConfig {
            bloom: 0.5,
            glitch: 0.25,
            ..FxConfig::default()
        };
        let b = pack_fx_params(&cfg);
        let packed = f32::from_le_bytes(b[60..64].try_into().unwrap());
        let (bloom, glitch) = unpack_bloom_glitch(packed);
        assert!((bloom - (127.0 / 255.0)).abs() < 1e-5);
        assert!((glitch - (63.0 / 255.0)).abs() < 1e-5);

        let zero = pack_fx_params(&FxConfig::default());
        assert_eq!(f32::from_le_bytes(zero[60..64].try_into().unwrap()), 0.0);
        assert_eq!(unpack_bloom_glitch(0.0), (0.0, 0.0));
    }

    #[test]
    fn fx_modes_and_palettes_cover_all_9_and_7_variants() {
        assert_eq!(FxMode::ALL.len(), 9);
        assert_eq!(FxPalette::ALL.len(), 7);
        for (i, m) in FxMode::ALL.iter().enumerate() {
            assert_eq!(m.code(), i as i32);
            assert_eq!(FxMode::from_label(m.as_str()), *m);
        }
        for (i, p) in FxPalette::ALL.iter().enumerate() {
            assert_eq!(p.code(), i as i32);
            assert_eq!(FxPalette::from_label(p.as_str()), *p);
        }
    }

    #[test]
    fn fx_params_custom_golden_matches_abi_v2_layout() {
        let cfg = FxConfig {
            mode: FxMode::Halftone,
            density: 100.0,
            scale: 1.5,
            bayer_size: 8,
            palette: FxPalette::Pico8,
            crt: 0.25,
            chromatic: 0.5,
            grain: 0.75,
            bloom: 0.0,
            glitch: 0.0,
            split_enabled: true,
            split_pos: 0.4,
            color_mix: 0.6,
            contrast: 1.25,
            tint_r: 0.9,
            tint_g: 0.8,
            tint_b: 0.7,
        };
        let b = pack_fx_params(&cfg);
        let expected: [u8; 64] = [
            0, 0, 0, 64, 0, 0, 200, 66, 0, 0, 192, 63, 0, 0, 0, 65,
            0, 0, 128, 64, 0, 0, 128, 62, 0, 0, 0, 63, 0, 0, 64, 63,
            0, 0, 128, 63, 205, 204, 204, 62, 154, 153, 25, 63, 0, 0, 160, 63,
            102, 102, 102, 63, 205, 204, 76, 63, 51, 51, 51, 63, 0, 0, 0, 0,
        ];
        assert_eq!(b.as_slice(), expected.as_slice());
    }

    #[test]
    fn fx_params_clamp_and_bayer_normalize() {
        let cfg = FxConfig {
            mode: FxMode::Ascii,
            density: 5.0,
            scale: 99.0,
            bayer_size: 1,
            palette: FxPalette::Cga,
            crt: 5.0,
            chromatic: -2.0,
            grain: 2.0,
            bloom: 0.0,
            glitch: 0.0,
            split_enabled: false,
            split_pos: -1.0,
            color_mix: 2.0,
            contrast: 0.1,
            tint_r: -1.0,
            tint_g: 2.0,
            tint_b: 0.0,
        };
        let b = pack_fx_params(&cfg);
        let read_f = |off: usize| f32::from_le_bytes(b[off..off + 4].try_into().unwrap());
        assert_eq!(read_f(4), 16.0);
        assert_eq!(read_f(8), 2.0);
        assert_eq!(read_f(12), 2.0);
        assert_eq!(read_f(20), 1.0);
        assert_eq!(read_f(24), 0.0);
        assert_eq!(read_f(28), 1.0);
        assert_eq!(read_f(36), 0.0);
        assert_eq!(read_f(40), 1.0);
        assert_eq!(read_f(44), 0.5);
        assert_eq!(read_f(48), 0.0);
        assert_eq!(read_f(52), 1.0);
        assert_eq!(read_f(56), 0.0);

        let b3 = pack_fx_params(&FxConfig { bayer_size: 3, ..FxConfig::default() });
        assert_eq!(f32::from_le_bytes(b3[12..16].try_into().unwrap()), 4.0);
        let b7 = pack_fx_params(&FxConfig { bayer_size: 7, ..FxConfig::default() });
        assert_eq!(f32::from_le_bytes(b7[12..16].try_into().unwrap()), 8.0);
    }

    #[test]
    fn fx_params_nan_clamps_to_safe_lower_bounds() {
        let cfg = FxConfig {
            density: f32::NAN,
            contrast: f32::NAN,
            crt: f32::NAN,
            bloom: f32::NAN,
            glitch: f32::NAN,
            ..FxConfig::default()
        };
        let b = pack_fx_params(&cfg);
        let read_f = |off: usize| f32::from_le_bytes(b[off..off + 4].try_into().unwrap());
        assert_eq!(read_f(4), 16.0);
        assert_eq!(read_f(20), 0.0);
        assert_eq!(read_f(44), 0.5);
        assert_eq!(read_f(60), 0.0);
    }

    #[test]
    fn bloom_glitch_boundaries_and_invalid_unpack() {
        assert_eq!(pack_bloom_glitch(0.0, 0.0), 0.0);
        assert_eq!(pack_bloom_glitch(1.0, 0.0), 255.0);
        assert_eq!(pack_bloom_glitch(0.0, 1.0), 255.0 * 256.0);
        assert_eq!(pack_bloom_glitch(1.0, 1.0), 65535.0);
        assert_eq!(pack_bloom_glitch(-2.0, 3.0), 255.0 * 256.0);
        assert_eq!(unpack_bloom_glitch(-5.0), (0.0, 0.0));
        assert_eq!(unpack_bloom_glitch(f32::NAN), (0.0, 0.0));
        assert_eq!(unpack_bloom_glitch(f32::INFINITY), (0.0, 0.0));
        let (b, g) = unpack_bloom_glitch(65535.0);
        assert!((b - 1.0).abs() < 1e-5);
        assert!((g - 1.0).abs() < 1e-5);
    }

    #[test]
    fn fx_mode_aliases_resolve_cleanly() {
        assert_eq!(FxMode::from_label("ASCII"), FxMode::Ascii);
        assert_eq!(FxMode::from_label("half_tone"), FxMode::Halftone);
        assert_eq!(FxMode::from_label("bayer"), FxMode::BayerDither);
        assert_eq!(FxMode::from_label("dither"), FxMode::BayerDither);
        assert_eq!(FxMode::from_label("retro"), FxMode::RetroQuantize);
        assert_eq!(FxMode::from_label("quantize"), FxMode::RetroQuantize);
        assert_eq!(FxMode::from_label("led"), FxMode::BrailleLed);
        assert_eq!(FxMode::from_label("cmyk"), FxMode::HalftoneCmyk);
        assert_eq!(FxMode::from_label("blue_noise"), FxMode::BlueNoiseDither);
        assert_eq!(FxMode::from_label("pixel"), FxMode::PixelArt);
        assert_eq!(FxMode::from_label("unknown"), FxMode::None);
    }

    #[test]
    fn fx_palette_aliases_resolve_cleanly() {
        assert_eq!(FxPalette::from_label("1-bit"), FxPalette::OneBit);
        assert_eq!(FxPalette::from_label("mono"), FxPalette::OneBit);
        assert_eq!(FxPalette::from_label("gb"), FxPalette::GameBoy);
        assert_eq!(FxPalette::from_label("CGA"), FxPalette::Cga);
        assert_eq!(FxPalette::from_label("pico-8"), FxPalette::Pico8);
        assert_eq!(FxPalette::from_label("commodore64"), FxPalette::C64);
        assert_eq!(FxPalette::from_label("custom"), FxPalette::Custom);
        assert_eq!(FxPalette::from_label("unknown"), FxPalette::Original);
    }

    #[test]
    fn fx_is_active_detects_all_stages() {
        assert!(!fx_is_active(&FxConfig::default()));
        assert!(!fx_is_active(&FxConfig {
            split_enabled: true,
            split_pos: 0.2,
            color_mix: 0.1,
            ..FxConfig::default()
        }));
        for mode in &FxMode::ALL[1..] {
            assert!(fx_is_active(&FxConfig { mode: *mode, ..FxConfig::default() }));
        }
        for pal in &FxPalette::ALL[1..] {
            assert!(fx_is_active(&FxConfig { palette: *pal, ..FxConfig::default() }));
        }
        assert!(fx_is_active(&FxConfig { crt: 0.1, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { chromatic: 0.1, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { grain: 0.1, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { bloom: 0.4, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { glitch: 0.2, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { contrast: 1.2, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { tint_r: 0.8, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { tint_g: 0.8, ..FxConfig::default() }));
        assert!(fx_is_active(&FxConfig { tint_b: 0.8, ..FxConfig::default() }));
    }

    #[test]
    fn fx_config_json_rejects_string_boolean_and_accepts_aliases() {
        assert!(fx_config_from_json("{\"split_enabled\":\"true\"}").is_err());
        let aliased = fx_config_from_json("{\"mode\":\"braille_led\",\"palette\":\"pico-8\"}").unwrap();
        assert_eq!(aliased.mode, FxMode::BrailleLed);
        assert_eq!(aliased.palette, FxPalette::Pico8);
    }

    #[test]
    fn fx_dual_emitters_contain_all_palettes_and_post_fx_stages() {
        let body = fx_shader_body();
        for needle in [
            "FX_GLYPH",
            "FX_BAYER8",
            "FX_GB",
            "FX_CGA",
            "FX_PICO8",
            "FX_C64",
            "fx_blue_noise64",
            "fx_cmyk_dot",
            "fx_bloom_tap",
            "g_shift",
            "split_pos",
        ] {
            assert!(body.contains(needle), "FX body missing {needle}");
        }
    }

    #[test]
    fn fx_msl_and_hlsl_have_balanced_braces() {
        for (name, src) in [("msl", generate_fx_msl()), ("hlsl", generate_fx_hlsl())] {
            let open = src.bytes().filter(|&b| b == b'{').count();
            let close = src.bytes().filter(|&b| b == b'}').count();
            assert_eq!(open, close, "{name} has unbalanced braces");
        }
    }

    #[test]
    fn fused_wgsl_rejects_missing_shade_or_params() {
        let no_shade = r#"
struct Frame { resolution: vec2<f32>, time: f32, dpr: f32, pointer: vec2<f32>, seed: f32, pad: f32 };
struct Params { speed: f32, intensity: f32, scale: f32, hue_shift: f32 };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> params: Params;
@vertex fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }
@fragment fn shader_fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
"#;
        assert!(matches!(
            generate_fused_shader_fx_wgsl(no_shade),
            Err(ShaderError::Fuse(_))
        ));

        let no_params = r#"
struct Frame { resolution: vec2<f32>, time: f32, dpr: f32, pointer: vec2<f32>, seed: f32, pad: f32 };
@group(0) @binding(0) var<uniform> frame: Frame;
fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> { return vec3<f32>(uv, t); }
@vertex fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }
@fragment fn shader_fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
"#;
        assert!(matches!(
            generate_fused_shader_fx_wgsl(no_params),
            Err(ShaderError::Fuse(_))
        ));
    }

    #[test]
    fn fx_config_json_roundtrip_and_legacy_defaults() {
        let cfg = FxConfig {
            mode: FxMode::HalftoneCmyk,
            palette: FxPalette::C64,
            density: 96.0,
            scale: 1.25,
            bayer_size: 8,
            crt: 0.3,
            chromatic: 0.2,
            grain: 0.4,
            bloom: 0.5,
            glitch: 0.15,
            split_enabled: true,
            split_pos: 0.45,
            color_mix: 0.7,
            contrast: 1.15,
            tint_r: 0.9,
            tint_g: 0.85,
            tint_b: 0.8,
        };
        let js = fx_config_to_json(&cfg).unwrap();
        assert!(js.contains("\"split_enabled\":true"));
        assert!(js.contains("\"mode\":\"halftone_cmyk\""));
        assert!(js.contains("\"palette\":\"c64\""));
        let decoded = fx_config_from_json(&js).unwrap();
        assert_eq!(decoded, cfg);

        let legacy = fx_config_from_json("{\"mode\":\"ascii\",\"split_enabled\":false}").unwrap();
        assert_eq!(legacy.mode, FxMode::Ascii);
        assert_eq!(legacy.bloom, 0.0);
        assert_eq!(legacy.glitch, 0.0);
        assert!(!legacy.split_enabled);
    }

    #[test]
    fn fx_dual_emitters_share_byte_identical_body() {
        let msl = generate_fx_msl();
        let hlsl = generate_fx_hlsl();
        let body = fx_shader_body();
        assert!(msl.contains(body));
        assert!(hlsl.contains(body));
        assert!(msl.contains("fx_vs") && msl.contains("fx_fs"));
        assert!(hlsl.contains("fx_vs") && hlsl.contains("fx_fs"));
        assert!(hlsl.contains("cbuffer Frame : register(b0)"));
        assert!(hlsl.contains("cbuffer FxParams : register(b1)"));
        assert_eq!(generate_fx_shader_for_os(false), msl);
        assert_eq!(generate_fx_shader_for_os(true), hlsl);
    }

    #[test]
    fn fused_source_plus_fx_compiles_for_all_shaders() {
        for id in crate::shader::library_ids() {
            let src = builtin_wgsl_source(id).unwrap();
            let fused_wgsl = generate_fused_shader_fx_wgsl(src).expect("fuse");
            assert!(
                !fused_wgsl.contains("FxDefaultSourceParams"),
                "{id}: fused shader must not freeze params as constants"
            );
            assert!(
                fused_wgsl.contains("@group(0) @binding(1) var<uniform> params: Params;"),
                "{id}: fused shader must preserve live source Params at binding(1)"
            );
            assert!(
                fused_wgsl.contains("@group(0) @binding(2) var<uniform> fx_params: FxParams;"),
                "{id}: fused shader must bind FxParams at binding(2)"
            );
            assert!(
                fused_wgsl.contains("params.speed"),
                "{id}: fused shader must read live params.speed"
            );
            let (msl, hlsl) = compile_fused_shader_fx(src)
                .unwrap_or_else(|e| panic!("fused FX compile failed for {id}: {e}"));
            assert!(msl.contains("shader_vs") && msl.contains("shader_fs"));
            assert!(msl.contains("buffer(0)") && msl.contains("buffer(1)") && msl.contains("buffer(2)"));
            assert!(hlsl.contains("register(b0)") && hlsl.contains("register(b1)") && hlsl.contains("register(b2)"));
            assert!(hlsl.contains("cbuffer Frame"));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn metal_compiler_accepts_standalone_and_fused_fx_msl() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let check_msl = |label: &str, src: &str| {
            let mut child = Command::new("xcrun")
                .args(["-sdk", "macosx", "metal", "-x", "metal", "-c", "-", "-o", "/dev/null"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn xcrun metal");
            child.stdin.as_mut().unwrap().write_all(src.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{label} MSL failed metal compile:\n{}\n",
                String::from_utf8_lossy(&out.stderr)
            );
        };

        check_msl("fx_standalone", &generate_fx_msl());
        let (fused_msl, _) = compile_fused_shader_fx(builtin_wgsl_source("aurora").unwrap()).unwrap();
        check_msl("fx_fused_aurora", &fused_msl);
    }

    #[test]
    fn pack_fx_params_compat_v2_nudges_only_standalone_bloom_glitch_split() {
        let base = FxConfig::default();
        assert_eq!(pack_fx_params_compat_v2(&base), pack_fx_params(&base));

        let bloom_only = FxConfig {
            bloom: 0.75,
            ..FxConfig::default()
        };
        let p = pack_fx_params_compat_v2(&bloom_only);
        let contrast = f32::from_le_bytes(p[44..48].try_into().unwrap());
        assert!((contrast - 1.0002).abs() < 1e-6);

        let ascii_bloom = FxConfig {
            mode: FxMode::Ascii,
            bloom: 0.75,
            ..FxConfig::default()
        };
        assert_eq!(pack_fx_params_compat_v2(&ascii_bloom), pack_fx_params(&ascii_bloom));
    }
}
