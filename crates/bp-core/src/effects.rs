//! Real-Time GPU Effects Studio post-pass (`ADR-0004`, `ADR-0006`, `ADR-0010`, `ADR-0011`).
//!
//! Single canonical `FxParams` v2 (`256 B`, `16 x [f32; 4]`, `#[repr(C)]`) Rust schema
//! emitting `vec4<f32>`-only WGSL compiled via `naga` to Metal Shading Language 2.4
//! and D3D11 HLSL SM 5.0 with zero `float3`/scalar padding drift.
//!
//! Supports all active Studio & Desktop effects (including Palette-Adaptive Matrix Rain
//! and 6 Living-Photo FX `mode 25..=30` with Tier 1 pure WGSL + Tier 2 `depth_tex` hook)
//! plus composable post-FX modifiers (`CRT`, `Chroma`, `Grain`, `Bloom`, `Glitch`,
//! `Vignette`, `Split`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use naga::back::{hlsl, msl};
use serde::{Deserialize, Serialize};

use crate::fx_pack;
use crate::shader::{
    ShaderError, compile_wgsl_to_hlsl_with_map, compile_wgsl_to_msl_with_map,
    validate_shader_entry_points,
};

/// Canonical `FxParams` v2 uniform byte size (`16 x float4` = 256 bytes).
pub const FX_PARAMS_BYTES: usize = 256;

/// Legacy v1 `FxParams` compatibility prefix byte size (`4 x float4` = 64 bytes).
pub const FX_PARAMS_V1_BYTES: usize = 64;

/// Locked `Frame` uniform byte size (`resolution.xy, time, dt, mouse.xy, speed, pad`).
pub const FX_FRAME_BYTES: usize = 32;

/// Bit 16 packed into `c3.w` when an animated v2 FX is active so native hosts
/// (`bp_mac_util.h` / `bp_win_util.h` / `bp_win_fx.c`) detect animation unconditionally.
pub const FX_C3W_ANIMATED_BIT: f32 = 65536.0;

/// Canonical 16-slot `vec4<f32>` layout schema for `FxParams` (`256 B`).
pub const FX_PARAMS_SCHEMA: [(&str, usize); 16] = [
    ("c0", 0),
    ("c1", 16),
    ("c2", 32),
    ("c3", 48),
    ("c4", 64),
    ("c5", 80),
    ("c6", 96),
    ("c7", 112),
    ("c8", 128),
    ("c9", 144),
    ("c10", 160),
    ("c11", 176),
    ("c12", 192),
    ("c13", 208),
    ("c14", 224),
    ("c15", 240),
];

/// Primary GPU stylization / blur / optics / analog mode codes packed into `FxParams.c0[0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::manual_non_exhaustive)]
pub enum FxMode {
    #[default]
    None = 0,
    Ascii = 1,
    #[serde(alias = "halftone_cmyk", alias = "cmyk", alias = "cmyk_halftone")]
    Halftone = 2,
    BayerDither = 3,
    RetroQuantize = 4,
    BrailleLed = 5,
    // Code 6 permanently tombstoned -> Halftone for legacy config compatibility.
    BlueNoiseDither = 7,
    PixelArt = 8,
    MatrixRain = 9,
    Duotone = 10,
    Posterize = 11,
    InkSobel = 12,
    Thermal = 13,
    GaussianBlur = 14,
    FrostedGlass = 15,
    TiltShift = 16,
    RadialBlur = 17,
    Bloom = 18,
    Halation = 19,
    OrtonGlow = 20,
    LiquidRefraction = 21,
    Kaleidoscope = 22,
    Vhs = 23,
    Glitch = 24,
    LivingScene = 25,
    WaterFlow = 26,
    Sunbeams = 27,
    Breeze = 28,
    Particles = 29,
    Twinkle = 30,
    // v2.3.0 Modular 100-FX Platform (`31..=99`, 69 modular WGSL modes)
    Lego = 31,
    Disco = 32,
    AnimatedAscii = 33,
    ShapeDots = 34,
    ShapeCross = 35,
    ShapeDiagonal = 36,
    ShapeDiamond = 37,
    ShapeLines = 38,
    ShapeMixed = 39,
    HexMosaic = 40,
    LedMatrix = 41,
    CmykDrops = 42,
    Comic = 43,
    Crosshatch = 44,
    Cyanotype = 45,
    Engraving = 46,
    Mezzotint = 47,
    Pointillize = 48,
    Risograph = 49,
    Sketch = 50,
    Stippling = 51,
    Warhol = 52,
    Woodblock = 53,
    Droste = 54,
    FlowField = 55,
    Forms = 56,
    IsoExtrude = 57,
    Lattice = 58,
    LowPoly = 59,
    NeonGrid = 60,
    Schematic = 61,
    Specimen = 62,
    Topography = 63,
    Truchet = 64,
    FlutedGlass = 65,
    GlassOrb = 66,
    Vitrine = 67,
    #[serde(rename = "anaglyph_3d", alias = "anaglyph3d")]
    Anaglyph3d = 68,
    Dreamdust = 69,
    EdgeGlow = 70,
    GradientMap = 71,
    LightWind = 72,
    Prism = 73,
    Warpbloom = 74,
    Chrome = 75,
    Crystallize = 76,
    Emboss = 77,
    Marble = 78,
    MoltenMetal = 79,
    OilPaint = 80,
    ThinFilm = 81,
    Watercolor = 82,
    Waves = 83,
    Beacon = 84,
    Datamosh = 85,
    DigitalDistortion = 86,
    Forensics = 87,
    Lofi = 88,
    PixelSort = 89,
    Scanline = 90,
    MotionBlur = 91,
    Pinch = 92,
    Polar = 93,
    Ripple = 94,
    Shear = 95,
    Smudge = 96,
    Spherize = 97,
    Twirl = 98,
    #[serde(rename = "zigzag", alias = "zig_zag")]
    ZigZag = 99,
}

impl FxMode {
    /// All 99 primary modes (`0..=5`, `7..=99`; code `6` tombstoned to `Halftone`).
    pub const ALL: [Self; 99] = [
        Self::None,
        Self::Ascii,
        Self::Halftone,
        Self::BayerDither,
        Self::RetroQuantize,
        Self::BrailleLed,
        Self::BlueNoiseDither,
        Self::PixelArt,
        Self::MatrixRain,
        Self::Duotone,
        Self::Posterize,
        Self::InkSobel,
        Self::Thermal,
        Self::GaussianBlur,
        Self::FrostedGlass,
        Self::TiltShift,
        Self::RadialBlur,
        Self::Bloom,
        Self::Halation,
        Self::OrtonGlow,
        Self::LiquidRefraction,
        Self::Kaleidoscope,
        Self::Vhs,
        Self::Glitch,
        Self::LivingScene,
        Self::WaterFlow,
        Self::Sunbeams,
        Self::Breeze,
        Self::Particles,
        Self::Twinkle,
        Self::Lego,
        Self::Disco,
        Self::AnimatedAscii,
        Self::ShapeDots,
        Self::ShapeCross,
        Self::ShapeDiagonal,
        Self::ShapeDiamond,
        Self::ShapeLines,
        Self::ShapeMixed,
        Self::HexMosaic,
        Self::LedMatrix,
        Self::CmykDrops,
        Self::Comic,
        Self::Crosshatch,
        Self::Cyanotype,
        Self::Engraving,
        Self::Mezzotint,
        Self::Pointillize,
        Self::Risograph,
        Self::Sketch,
        Self::Stippling,
        Self::Warhol,
        Self::Woodblock,
        Self::Droste,
        Self::FlowField,
        Self::Forms,
        Self::IsoExtrude,
        Self::Lattice,
        Self::LowPoly,
        Self::NeonGrid,
        Self::Schematic,
        Self::Specimen,
        Self::Topography,
        Self::Truchet,
        Self::FlutedGlass,
        Self::GlassOrb,
        Self::Vitrine,
        Self::Anaglyph3d,
        Self::Dreamdust,
        Self::EdgeGlow,
        Self::GradientMap,
        Self::LightWind,
        Self::Prism,
        Self::Warpbloom,
        Self::Chrome,
        Self::Crystallize,
        Self::Emboss,
        Self::Marble,
        Self::MoltenMetal,
        Self::OilPaint,
        Self::ThinFilm,
        Self::Watercolor,
        Self::Waves,
        Self::Beacon,
        Self::Datamosh,
        Self::DigitalDistortion,
        Self::Forensics,
        Self::Lofi,
        Self::PixelSort,
        Self::Scanline,
        Self::MotionBlur,
        Self::Pinch,
        Self::Polar,
        Self::Ripple,
        Self::Shear,
        Self::Smudge,
        Self::Spherize,
        Self::Twirl,
        Self::ZigZag,
    ];

    /// All 69 modular WGSL modes (`31..=99`).
    pub const MODULAR_MODES: [Self; 69] = [
        Self::Lego,
        Self::Disco,
        Self::AnimatedAscii,
        Self::ShapeDots,
        Self::ShapeCross,
        Self::ShapeDiagonal,
        Self::ShapeDiamond,
        Self::ShapeLines,
        Self::ShapeMixed,
        Self::HexMosaic,
        Self::LedMatrix,
        Self::CmykDrops,
        Self::Comic,
        Self::Crosshatch,
        Self::Cyanotype,
        Self::Engraving,
        Self::Mezzotint,
        Self::Pointillize,
        Self::Risograph,
        Self::Sketch,
        Self::Stippling,
        Self::Warhol,
        Self::Woodblock,
        Self::Droste,
        Self::FlowField,
        Self::Forms,
        Self::IsoExtrude,
        Self::Lattice,
        Self::LowPoly,
        Self::NeonGrid,
        Self::Schematic,
        Self::Specimen,
        Self::Topography,
        Self::Truchet,
        Self::FlutedGlass,
        Self::GlassOrb,
        Self::Vitrine,
        Self::Anaglyph3d,
        Self::Dreamdust,
        Self::EdgeGlow,
        Self::GradientMap,
        Self::LightWind,
        Self::Prism,
        Self::Warpbloom,
        Self::Chrome,
        Self::Crystallize,
        Self::Emboss,
        Self::Marble,
        Self::MoltenMetal,
        Self::OilPaint,
        Self::ThinFilm,
        Self::Watercolor,
        Self::Waves,
        Self::Beacon,
        Self::Datamosh,
        Self::DigitalDistortion,
        Self::Forensics,
        Self::Lofi,
        Self::PixelSort,
        Self::Scanline,
        Self::MotionBlur,
        Self::Pinch,
        Self::Polar,
        Self::Ripple,
        Self::Shear,
        Self::Smudge,
        Self::Spherize,
        Self::Twirl,
        Self::ZigZag,
    ];

    pub const fn code(self) -> i32 {
        self as i32
    }

    /// True if this mode compiles from an individual modular WGSL file (`shaders/fx/modes/<slug>.wgsl`).
    pub const fn is_modular(self) -> bool {
        self.code() >= 31
    }

    /// True if this mode is naturally animated by default (`frame.time`-driven).
    pub const fn is_naturally_animated(self) -> bool {
        matches!(
            self,
            Self::MatrixRain
                | Self::LiquidRefraction
                | Self::Kaleidoscope
                | Self::Vhs
                | Self::Glitch
                | Self::LivingScene
                | Self::WaterFlow
                | Self::Sunbeams
                | Self::Breeze
                | Self::Particles
                | Self::Twinkle
                | Self::Disco
                | Self::AnimatedAscii
                | Self::Droste
                | Self::FlowField
                | Self::NeonGrid
                | Self::Dreamdust
                | Self::LightWind
                | Self::Warpbloom
                | Self::MoltenMetal
                | Self::ThinFilm
                | Self::Waves
                | Self::Beacon
                | Self::Datamosh
                | Self::DigitalDistortion
                | Self::Ripple
        )
    }

    /// True if this mode consumes `frame.time` by default and requires continuous desktop redraws.
    pub const fn is_animated(self) -> bool {
        self.is_naturally_animated()
    }

    /// Default Smart Motion intensity (`0.65` for naturally animated modes, `0.0` for static modes).
    pub const fn default_motion(self) -> f32 {
        if self.is_naturally_animated() {
            0.65
        } else {
            0.0
        }
    }

    pub const fn slug(self) -> &'static str {
        self.as_str()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Ascii => "ascii",
            Self::Halftone => "halftone",
            Self::BayerDither => "bayer_dither",
            Self::RetroQuantize => "retro_quantize",
            Self::BrailleLed => "braille_led",
            Self::BlueNoiseDither => "blue_noise_dither",
            Self::PixelArt => "pixel_art",
            Self::MatrixRain => "matrix_rain",
            Self::Duotone => "duotone",
            Self::Posterize => "posterize",
            Self::InkSobel => "ink_sobel",
            Self::Thermal => "thermal",
            Self::GaussianBlur => "gaussian_blur",
            Self::FrostedGlass => "frosted_glass",
            Self::TiltShift => "tilt_shift",
            Self::RadialBlur => "radial_blur",
            Self::Bloom => "bloom",
            Self::Halation => "halation",
            Self::OrtonGlow => "orton_glow",
            Self::LiquidRefraction => "liquid_refraction",
            Self::Kaleidoscope => "kaleidoscope",
            Self::Vhs => "vhs",
            Self::Glitch => "glitch",
            Self::LivingScene => "living_scene",
            Self::WaterFlow => "water_flow",
            Self::Sunbeams => "sunbeams",
            Self::Breeze => "breeze",
            Self::Particles => "particles",
            Self::Twinkle => "twinkle",
            Self::Lego => "lego",
            Self::Disco => "disco",
            Self::AnimatedAscii => "animated_ascii",
            Self::ShapeDots => "shape_dots",
            Self::ShapeCross => "shape_cross",
            Self::ShapeDiagonal => "shape_diagonal",
            Self::ShapeDiamond => "shape_diamond",
            Self::ShapeLines => "shape_lines",
            Self::ShapeMixed => "shape_mixed",
            Self::HexMosaic => "hex_mosaic",
            Self::LedMatrix => "led_matrix",
            Self::CmykDrops => "cmyk_drops",
            Self::Comic => "comic",
            Self::Crosshatch => "crosshatch",
            Self::Cyanotype => "cyanotype",
            Self::Engraving => "engraving",
            Self::Mezzotint => "mezzotint",
            Self::Pointillize => "pointillize",
            Self::Risograph => "risograph",
            Self::Sketch => "sketch",
            Self::Stippling => "stippling",
            Self::Warhol => "warhol",
            Self::Woodblock => "woodblock",
            Self::Droste => "droste",
            Self::FlowField => "flow_field",
            Self::Forms => "forms",
            Self::IsoExtrude => "iso_extrude",
            Self::Lattice => "lattice",
            Self::LowPoly => "low_poly",
            Self::NeonGrid => "neon_grid",
            Self::Schematic => "schematic",
            Self::Specimen => "specimen",
            Self::Topography => "topography",
            Self::Truchet => "truchet",
            Self::FlutedGlass => "fluted_glass",
            Self::GlassOrb => "glass_orb",
            Self::Vitrine => "vitrine",
            Self::Anaglyph3d => "anaglyph_3d",
            Self::Dreamdust => "dreamdust",
            Self::EdgeGlow => "edge_glow",
            Self::GradientMap => "gradient_map",
            Self::LightWind => "light_wind",
            Self::Prism => "prism",
            Self::Warpbloom => "warpbloom",
            Self::Chrome => "chrome",
            Self::Crystallize => "crystallize",
            Self::Emboss => "emboss",
            Self::Marble => "marble",
            Self::MoltenMetal => "molten_metal",
            Self::OilPaint => "oil_paint",
            Self::ThinFilm => "thin_film",
            Self::Watercolor => "watercolor",
            Self::Waves => "waves",
            Self::Beacon => "beacon",
            Self::Datamosh => "datamosh",
            Self::DigitalDistortion => "digital_distortion",
            Self::Forensics => "forensics",
            Self::Lofi => "lofi",
            Self::PixelSort => "pixel_sort",
            Self::Scanline => "scanline",
            Self::MotionBlur => "motion_blur",
            Self::Pinch => "pinch",
            Self::Polar => "polar",
            Self::Ripple => "ripple",
            Self::Shear => "shear",
            Self::Smudge => "smudge",
            Self::Spherize => "spherize",
            Self::Twirl => "twirl",
            Self::ZigZag => "zigzag",
        }
    }

    pub fn from_code(code: i32) -> Self {
        if code == 6 {
            return Self::Halftone;
        }
        Self::ALL
            .iter()
            .copied()
            .find(|m| m.code() == code)
            .unwrap_or(Self::None)
    }

    pub fn from_name(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase().replace('-', "_");
        match norm.as_str() {
            "none" | "clean" => Some(Self::None),
            "ascii" | "ascii_matrix" => Some(Self::Ascii),
            "halftone" | "half_tone" | "cmyk" | "halftone_cmyk" | "halftonecmyk"
            | "cmyk_halftone" => Some(Self::Halftone),
            "bayer" | "bayerdither" | "bayer_dither" | "dither" => Some(Self::BayerDither),
            "retro" | "retroquantize" | "retro_quantize" | "quantize" => Some(Self::RetroQuantize),
            "braille" | "braille_led" | "led" => Some(Self::BrailleLed),
            "blue_noise" | "bluenoise" | "blue_noise_dither" | "bluenoisedither" => {
                Some(Self::BlueNoiseDither)
            }
            "pixel" | "pixel_art" | "pixelart" | "mosaic" | "pixel_mosaic" => Some(Self::PixelArt),
            "matrix" | "matrix_rain" | "matrixrain" => Some(Self::MatrixRain),
            "duotone" => Some(Self::Duotone),
            "posterize" | "poster" => Some(Self::Posterize),
            "ink" | "sobel" | "ink_sobel" | "inksobel" => Some(Self::InkSobel),
            "thermal" | "flir" | "heatmap" => Some(Self::Thermal),
            "blur" | "gauss" | "gaussian" | "gaussian_blur" => Some(Self::GaussianBlur),
            "frost" | "frosted" | "frosted_glass" => Some(Self::FrostedGlass),
            "tilt" | "tilt_shift" | "tiltshift" => Some(Self::TiltShift),
            "radial" | "radial_blur" | "zoom_blur" => Some(Self::RadialBlur),
            "bloom" => Some(Self::Bloom),
            "halation" => Some(Self::Halation),
            "orton" | "orton_glow" => Some(Self::OrtonGlow),
            "liquid" | "liquid_refraction" | "refract" => Some(Self::LiquidRefraction),
            "kaleido" | "kaleidoscope" => Some(Self::Kaleidoscope),
            "vhs" | "vhs_tracking" => Some(Self::Vhs),
            "glitch" | "digital_glitch" => Some(Self::Glitch),
            "living" | "living_scene" | "livingscene" | "live" | "living_photo" => {
                Some(Self::LivingScene)
            }
            "water" | "water_flow" | "waterflow" | "ripples" => Some(Self::WaterFlow),
            "sunbeams" | "sun_beams" | "godrays" | "god_rays" | "rays" => Some(Self::Sunbeams),
            "breeze" | "wind" | "sway" | "foliage_breeze" => Some(Self::Breeze),
            "particles" | "bokeh" | "embers" | "snow" | "fireflies" | "weather" => {
                Some(Self::Particles)
            }
            "twinkle" | "stars" | "sparkle" | "scintillation" | "lights" => Some(Self::Twinkle),
            "lego" => Some(Self::Lego),
            "disco" => Some(Self::Disco),
            "animated_ascii" | "anim_ascii" => Some(Self::AnimatedAscii),
            "shape_dots" | "dots" => Some(Self::ShapeDots),
            "shape_cross" | "cross" => Some(Self::ShapeCross),
            "shape_diagonal" | "diagonal" => Some(Self::ShapeDiagonal),
            "shape_diamond" | "diamond" => Some(Self::ShapeDiamond),
            "shape_lines" | "lines" => Some(Self::ShapeLines),
            "shape_mixed" | "mixed" => Some(Self::ShapeMixed),
            "hex_mosaic" | "hex" => Some(Self::HexMosaic),
            "led_matrix" => Some(Self::LedMatrix),
            "cmyk_drops" => Some(Self::CmykDrops),
            "comic" => Some(Self::Comic),
            "crosshatch" | "cross_hatch" => Some(Self::Crosshatch),
            "cyanotype" => Some(Self::Cyanotype),
            "engraving" | "engrave" => Some(Self::Engraving),
            "mezzotint" => Some(Self::Mezzotint),
            "pointillize" | "pointillism" => Some(Self::Pointillize),
            "risograph" | "riso" => Some(Self::Risograph),
            "sketch" => Some(Self::Sketch),
            "stippling" | "stipple" => Some(Self::Stippling),
            "warhol" => Some(Self::Warhol),
            "woodblock" | "woodcut" => Some(Self::Woodblock),
            "droste" => Some(Self::Droste),
            "flow_field" | "flowfield" => Some(Self::FlowField),
            "forms" => Some(Self::Forms),
            "iso_extrude" | "isometric" => Some(Self::IsoExtrude),
            "lattice" => Some(Self::Lattice),
            "low_poly" | "lowpoly" => Some(Self::LowPoly),
            "neon_grid" | "neongrid" => Some(Self::NeonGrid),
            "schematic" | "blueprint" => Some(Self::Schematic),
            "specimen" => Some(Self::Specimen),
            "topography" | "topo" => Some(Self::Topography),
            "truchet" => Some(Self::Truchet),
            "fluted_glass" | "fluted" => Some(Self::FlutedGlass),
            "glass_orb" | "orb" => Some(Self::GlassOrb),
            "vitrine" => Some(Self::Vitrine),
            "anaglyph_3d" | "anaglyph3d" | "anaglyph" => Some(Self::Anaglyph3d),
            "dreamdust" | "dream_dust" => Some(Self::Dreamdust),
            "edge_glow" | "edgeglow" => Some(Self::EdgeGlow),
            "gradient_map" | "gradientmap" => Some(Self::GradientMap),
            "light_wind" | "lightwind" => Some(Self::LightWind),
            "prism" => Some(Self::Prism),
            "warpbloom" | "warp_bloom" => Some(Self::Warpbloom),
            "chrome" => Some(Self::Chrome),
            "crystallize" | "crystal" => Some(Self::Crystallize),
            "emboss" => Some(Self::Emboss),
            "marble" => Some(Self::Marble),
            "molten_metal" | "molten" => Some(Self::MoltenMetal),
            "oil_paint" | "oilpaint" | "oil" | "kuwahara" => Some(Self::OilPaint),
            "thin_film" | "thinfilm" => Some(Self::ThinFilm),
            "watercolor" | "water_color" => Some(Self::Watercolor),
            "waves" => Some(Self::Waves),
            "beacon" => Some(Self::Beacon),
            "datamosh" | "data_mosh" => Some(Self::Datamosh),
            "digital_distortion" | "digital_distort" => Some(Self::DigitalDistortion),
            "forensics" => Some(Self::Forensics),
            "lofi" | "lo_fi" => Some(Self::Lofi),
            "pixel_sort" | "pixelsort" => Some(Self::PixelSort),
            "scanline" | "scanlines" => Some(Self::Scanline),
            "motion_blur" | "motionblur" => Some(Self::MotionBlur),
            "pinch" => Some(Self::Pinch),
            "polar" => Some(Self::Polar),
            "ripple" => Some(Self::Ripple),
            "shear" => Some(Self::Shear),
            "smudge" => Some(Self::Smudge),
            "spherize" | "sphere" => Some(Self::Spherize),
            "twirl" | "swirl" => Some(Self::Twirl),
            "zigzag" | "zig_zag" => Some(Self::ZigZag),
            _ => None,
        }
    }

    pub fn from_label(s: &str) -> Self {
        Self::from_name(s).unwrap_or(Self::None)
    }
}

/// Color palette codes packed into `FxParams.c1[0]`.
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

/// Host-side effects configuration (100% serde/JSON & struct-literal compatible with v1).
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

/// Extended v2 Studio FX configuration carrying fine-grained per-effect parameters
/// alongside the v1-compatible [`FxConfig`] base.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FxConfigV2 {
    pub base: FxConfig,
    pub vignette: f32,
    pub matrix_rain: bool,
    pub blur_radius: f32,
    pub frost_jitter: f32,
    pub tilt_focus: f32,
    pub tilt_band: f32,
    pub radial_strength: f32,
    pub halation: f32,
    pub orton_mix: f32,
    pub liquid_amp: f32,
    pub kaleido_segments: f32,
    pub vhs_amount: f32,
    pub duotone_mix: f32,
    pub posterize_levels: f32,
    pub ink_edge: f32,
    pub thermal_mix: f32,
    pub mosaic_size: f32,
    pub speed: f32,
    pub duotone_dark: [f32; 3],
    pub duotone_light: [f32; 3],
    pub matrix_color: [f32; 3],
    pub halation_tint: [f32; 3],
    // Living-Photo FX (`c13..c15`, ADR-0011)
    pub living_parallax: f32,
    pub living_water: f32,
    pub living_sunbeams: f32,
    pub living_breeze: f32,
    pub living_particles: f32,
    pub living_twinkle: f32,
    pub living_horizon: f32,
    pub living_particle_kind: f32,
    pub living_light_sweep: f32,
    pub living_depth_strength: f32,
    pub living_focus_plane: f32,
    /// `0.0` = Tier 1 pure WGSL pseudo-depth; `1.0` = Tier 2 AI R8 depth map at `binding(4)`.
    pub depth_mode: f32,
    // Universal Smart Motion & contextual per-effect normalized sliders (`c14.z/w`, `c15.x/y` for mode >= 31)
    pub motion: f32,
    pub param_a: f32,
    pub param_b: f32,
    pub param_c: f32,
}

impl Default for FxConfigV2 {
    fn default() -> Self {
        Self {
            base: FxConfig::default(),
            vignette: 0.0,
            matrix_rain: false,
            blur_radius: 0.0,
            frost_jitter: 0.0,
            tilt_focus: 0.5,
            tilt_band: 0.18,
            radial_strength: 0.0,
            halation: 0.0,
            orton_mix: 0.0,
            liquid_amp: 0.0,
            kaleido_segments: 6.0,
            vhs_amount: 0.0,
            duotone_mix: 0.0,
            posterize_levels: 5.0,
            ink_edge: 0.0,
            thermal_mix: 0.0,
            mosaic_size: 0.0,
            speed: 1.0,
            duotone_dark: [0.055, 0.09, 0.18],
            duotone_light: [0.95, 0.64, 0.34],
            // `[0.0, 0.0, 0.0]` signals palette-adaptive mode (auto-tinted from wallpaper hue).
            matrix_color: [0.0, 0.0, 0.0],
            halation_tint: [1.0, 0.28, 0.08],
            living_parallax: 0.0,
            living_water: 0.0,
            living_sunbeams: 0.0,
            living_breeze: 0.0,
            living_particles: 0.0,
            living_twinkle: 0.0,
            living_horizon: 0.0,
            living_particle_kind: 0.0,
            living_light_sweep: 0.0,
            living_depth_strength: 0.0,
            living_focus_plane: 0.5,
            depth_mode: 0.0,
            motion: 0.0,
            param_a: 0.5,
            param_b: 0.5,
            param_c: 0.5,
        }
    }
}

impl From<&FxConfig> for FxConfigV2 {
    fn from(cfg: &FxConfig) -> Self {
        Self {
            base: *cfg,
            matrix_rain: cfg.mode == FxMode::MatrixRain,
            motion: cfg.mode.default_motion(),
            ..Self::default()
        }
    }
}

/// Canonical GPU `FxParams` v2 uniform buffer (`256 B`, `16 x [f32; 4]`, `#[repr(C)]`).
///
/// Bytes `0..64` (`c0..c3`) stay bit-for-bit aligned with legacy v1 64-byte `FxParams`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxParams {
    /// `mode, density, scale, bayer_size`
    pub c0: [f32; 4],
    /// `palette, crt, chromatic, grain`
    pub c1: [f32; 4],
    /// `split_on, split_pos, color_mix, contrast`
    pub c2: [f32; 4],
    /// `tint_r, tint_g, tint_b, packed_bloom_glitch_anim`
    pub c3: [f32; 4],
    /// `bloom, glitch, vignette, matrix_rain`
    pub c4: [f32; 4],
    /// `blur_radius, frost_jitter, tilt_focus, radial_strength`
    pub c5: [f32; 4],
    /// `halation, orton_mix, liquid_amp, kaleido_segments`
    pub c6: [f32; 4],
    /// `vhs_amount, duotone_mix, posterize_levels, ink_edge`
    pub c7: [f32; 4],
    /// `thermal_mix, mosaic_size, speed, flags (bit 0 = has_v2_ext)`
    pub c8: [f32; 4],
    /// `duotone_dark.rgb, tilt_band`
    pub c9: [f32; 4],
    /// `duotone_light.rgb, pad`
    pub c10: [f32; 4],
    /// `matrix_color.rgb, matrix_speed`
    pub c11: [f32; 4],
    /// `halation_tint.rgb, bloom_threshold`
    pub c12: [f32; 4],
    /// `living_parallax, living_water, living_sunbeams, living_breeze`
    pub c13: [f32; 4],
    /// `living_particles, living_twinkle, living_horizon, living_particle_kind`
    pub c14: [f32; 4],
    /// `living_light_sweep, living_depth_strength, living_focus_plane, depth_mode`
    pub c15: [f32; 4],
}

const _: () = assert!(core::mem::size_of::<FxParams>() == FX_PARAMS_BYTES);
const _: () = assert!(core::mem::align_of::<FxParams>() == 4);
const _: () = assert!(core::mem::offset_of!(FxParams, c0) == 0);
const _: () = assert!(core::mem::offset_of!(FxParams, c1) == 16);
const _: () = assert!(core::mem::offset_of!(FxParams, c2) == 32);
const _: () = assert!(core::mem::offset_of!(FxParams, c3) == 48);
const _: () = assert!(core::mem::offset_of!(FxParams, c4) == 64);
const _: () = assert!(core::mem::offset_of!(FxParams, c5) == 80);
const _: () = assert!(core::mem::offset_of!(FxParams, c6) == 96);
const _: () = assert!(core::mem::offset_of!(FxParams, c7) == 112);
const _: () = assert!(core::mem::offset_of!(FxParams, c8) == 128);
const _: () = assert!(core::mem::offset_of!(FxParams, c9) == 144);
const _: () = assert!(core::mem::offset_of!(FxParams, c10) == 160);
const _: () = assert!(core::mem::offset_of!(FxParams, c11) == 176);
const _: () = assert!(core::mem::offset_of!(FxParams, c12) == 192);
const _: () = assert!(core::mem::offset_of!(FxParams, c13) == 208);
const _: () = assert!(core::mem::offset_of!(FxParams, c14) == 224);
const _: () = assert!(core::mem::offset_of!(FxParams, c15) == 240);

impl Default for FxParams {
    fn default() -> Self {
        Self::from_config(&FxConfig::default())
    }
}

#[inline]
fn clamp_nan_lo(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() { lo } else { v.clamp(lo, hi) }
}

#[inline]
fn clamp_nan_def(v: f32, def: f32, lo: f32, hi: f32) -> f32 {
    if !v.is_finite() { def } else { v.clamp(lo, hi) }
}

#[inline]
fn clamp_mosaic_size(v: f32) -> f32 {
    if v.is_finite() && v >= 2.0 {
        v.clamp(2.0, 64.0)
    } else {
        0.0
    }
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

/// Unpack `(bloom, glitch)` from `c3.w` (ignoring high animated flag bit `65536.0`).
#[inline]
pub fn unpack_bloom_glitch(packed: f32) -> (f32, f32) {
    if !packed.is_finite() || packed <= 0.0 {
        return (0.0, 0.0);
    }
    let low16 = packed % FX_C3W_ANIMATED_BIT;
    let b = (low16 % 256.0).clamp(0.0, 255.0) / 255.0;
    let g = (low16 / 256.0).floor().clamp(0.0, 255.0) / 255.0;
    (b, g)
}

/// True when the FX config depends on time and requires continuous GPU redraws.
/// Static source + static FX returns `false` so desktop daemons stay at `0.00%` CPU.
pub fn is_animated(cfg: &FxConfig) -> bool {
    cfg.mode.is_animated()
        || clamp_nan_lo(cfg.grain, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.glitch, 0.0, 1.0) > 0.0001
}

/// Extended animated predicate for [`FxConfigV2`].
///
/// For modular modes (`mode >= 31`), animation is governed by `cfg.motion > 0.001` (plus active
/// animated post-FX like `grain` or `glitch`), so setting `motion = 0.0` guarantees `0.00%`
/// static desktop mode even on naturally animated modular effects.
pub fn is_animated_v2(cfg: &FxConfigV2) -> bool {
    let motion_on = clamp_nan_lo(cfg.motion, 0.0, 1.0) > 0.001;
    let mode_anim = if cfg.base.mode.is_modular() {
        motion_on
    } else {
        cfg.base.mode.is_animated() || motion_on
    };
    mode_anim
        || clamp_nan_lo(cfg.base.grain, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.base.glitch, 0.0, 1.0) > 0.0001
        || cfg.matrix_rain
        || clamp_nan_lo(cfg.liquid_amp, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.vhs_amount, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_parallax, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_water, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_sunbeams, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_breeze, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_particles, 0.0, 1.0) > 0.0001
        || clamp_nan_lo(cfg.living_twinkle, 0.0, 1.0) > 0.0001
}

/// Alias for [`is_animated_v2`] matching v2.3.0 naming.
#[inline]
pub fn fx_v2_is_animated(cfg: &FxConfigV2) -> bool {
    is_animated_v2(cfg)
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

/// Extended active predicate for [`FxConfigV2`].
pub fn fx_v2_is_active(cfg: &FxConfigV2) -> bool {
    fx_is_active(&cfg.base)
        || cfg.matrix_rain
        || cfg.vignette.abs() > 0.0001
        || cfg.blur_radius.abs() > 0.0001
        || cfg.frost_jitter.abs() > 0.0001
        || cfg.radial_strength.abs() > 0.0001
        || cfg.halation.abs() > 0.0001
        || cfg.orton_mix.abs() > 0.0001
        || cfg.liquid_amp.abs() > 0.0001
        || cfg.vhs_amount.abs() > 0.0001
        || cfg.duotone_mix.abs() > 0.0001
        || cfg.ink_edge.abs() > 0.0001
        || cfg.thermal_mix.abs() > 0.0001
        || cfg.living_parallax.abs() > 0.0001
        || cfg.living_water.abs() > 0.0001
        || cfg.living_sunbeams.abs() > 0.0001
        || cfg.living_breeze.abs() > 0.0001
        || cfg.living_particles.abs() > 0.0001
        || cfg.living_twinkle.abs() > 0.0001
}

impl FxParams {
    /// Build a canonical 256-byte [`FxParams`] from a v1 [`FxConfig`].
    pub fn from_config(cfg: &FxConfig) -> Self {
        Self::from_v2(&FxConfigV2::from(cfg))
    }

    /// Build a canonical 256-byte [`FxParams`] from an extended [`FxConfigV2`].
    pub fn from_v2(v2: &FxConfigV2) -> Self {
        let cfg = &v2.base;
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
        let bloom = clamp_nan_lo(cfg.bloom, 0.0, 1.0);
        let glitch = clamp_nan_lo(cfg.glitch, 0.0, 1.0);
        let bg_base = pack_bloom_glitch(bloom, glitch);
        let anim_bit = if is_animated_v2(v2) {
            FX_C3W_ANIMATED_BIT
        } else {
            0.0
        };
        let bg_packed = bg_base + anim_bit;
        let eff_mode = if v2.matrix_rain && cfg.mode == FxMode::None {
            FxMode::MatrixRain
        } else {
            cfg.mode
        };
        let motion = clamp_nan_lo(v2.motion, 0.0, 1.0);
        let param_a = clamp_nan_def(v2.param_a, 0.5, 0.0, 1.0);
        let param_b = clamp_nan_def(v2.param_b, 0.5, 0.0, 1.0);
        let param_c = clamp_nan_def(v2.param_c, 0.5, 0.0, 1.0);
        let is_mod = eff_mode.is_modular();

        Self {
            c0: [eff_mode.code() as f32, density, scale, bayer as f32],
            c1: [cfg.palette.code() as f32, crt, chromatic, grain],
            c2: [split_on, split_pos, color_mix, contrast],
            c3: [tint_r, tint_g, tint_b, bg_packed],
            c4: [
                bloom,
                glitch,
                clamp_nan_lo(v2.vignette, 0.0, 1.0),
                if v2.matrix_rain || eff_mode == FxMode::MatrixRain {
                    1.0
                } else {
                    0.0
                },
            ],
            c5: [
                clamp_nan_lo(v2.blur_radius, 0.0, 24.0),
                clamp_nan_lo(v2.frost_jitter, 0.0, 1.0),
                clamp_nan_def(v2.tilt_focus, 0.5, 0.0, 1.0),
                clamp_nan_lo(v2.radial_strength, 0.0, 1.0),
            ],
            c6: [
                clamp_nan_lo(v2.halation, 0.0, 1.0),
                clamp_nan_lo(v2.orton_mix, 0.0, 1.0),
                clamp_nan_lo(v2.liquid_amp, 0.0, 1.0),
                clamp_nan_def(v2.kaleido_segments, 6.0, 3.0, 16.0),
            ],
            c7: [
                clamp_nan_lo(v2.vhs_amount, 0.0, 1.0),
                clamp_nan_lo(v2.duotone_mix, 0.0, 1.0),
                clamp_nan_def(v2.posterize_levels, 5.0, 2.0, 12.0),
                clamp_nan_lo(v2.ink_edge, 0.0, 1.0),
            ],
            c8: [
                clamp_nan_lo(v2.thermal_mix, 0.0, 1.0),
                clamp_mosaic_size(v2.mosaic_size),
                clamp_nan_def(v2.speed, 1.0, 0.1, 4.0),
                1.0, // flags bit 0: has_v2_ext
            ],
            c9: [
                clamp_nan_def(v2.duotone_dark[0], 0.055, 0.0, 1.0),
                clamp_nan_def(v2.duotone_dark[1], 0.09, 0.0, 1.0),
                clamp_nan_def(v2.duotone_dark[2], 0.18, 0.0, 1.0),
                clamp_nan_def(v2.tilt_band, 0.18, 0.04, 0.5),
            ],
            c10: [
                clamp_nan_def(v2.duotone_light[0], 0.95, 0.0, 1.0),
                clamp_nan_def(v2.duotone_light[1], 0.64, 0.0, 1.0),
                clamp_nan_def(v2.duotone_light[2], 0.34, 0.0, 1.0),
                motion,
            ],
            c11: [
                clamp_nan_def(v2.matrix_color[0], 0.0, 0.0, 1.0),
                clamp_nan_def(v2.matrix_color[1], 0.0, 0.0, 1.0),
                clamp_nan_def(v2.matrix_color[2], 0.0, 0.0, 1.0),
                clamp_nan_def(v2.speed, 1.0, 0.1, 4.0),
            ],
            c12: [
                clamp_nan_def(v2.halation_tint[0], 1.0, 0.0, 1.0),
                clamp_nan_def(v2.halation_tint[1], 0.28, 0.0, 1.0),
                clamp_nan_def(v2.halation_tint[2], 0.08, 0.0, 1.0),
                0.42,
            ],
            c13: [
                clamp_nan_lo(v2.living_parallax, 0.0, 1.0),
                clamp_nan_lo(v2.living_water, 0.0, 1.0),
                clamp_nan_lo(v2.living_sunbeams, 0.0, 1.0),
                clamp_nan_lo(v2.living_breeze, 0.0, 1.0),
            ],
            c14: [
                clamp_nan_lo(v2.living_particles, 0.0, 1.0),
                clamp_nan_lo(v2.living_twinkle, 0.0, 1.0),
                if is_mod {
                    motion
                } else {
                    clamp_nan_lo(v2.living_horizon, 0.0, 1.0)
                },
                if is_mod {
                    param_a
                } else {
                    clamp_nan_lo(v2.living_particle_kind, 0.0, 4.0)
                },
            ],
            c15: [
                if is_mod {
                    param_b
                } else {
                    clamp_nan_lo(v2.living_light_sweep, 0.0, 1.0)
                },
                if is_mod {
                    param_c
                } else {
                    clamp_nan_lo(v2.living_depth_strength, 0.0, 1.0)
                },
                clamp_nan_def(v2.living_focus_plane, 0.5, 0.0, 1.0),
                clamp_nan_lo(v2.depth_mode, 0.0, 1.0),
            ],
        }
    }

    /// Serialize into exact 256 little-endian bytes matching the `vec4<f32>` WGSL layout.
    pub fn to_bytes(&self) -> [u8; FX_PARAMS_BYTES] {
        let mut out = [0u8; FX_PARAMS_BYTES];
        let rows = [
            self.c0, self.c1, self.c2, self.c3, self.c4, self.c5, self.c6, self.c7, self.c8,
            self.c9, self.c10, self.c11, self.c12, self.c13, self.c14, self.c15,
        ];
        for (ri, row) in rows.iter().enumerate() {
            for (ci, &val) in row.iter().enumerate() {
                let off = ri * 16 + ci * 4;
                out[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
        }
        out
    }

    /// Deserialize from 256 bytes (or 64 legacy bytes zero-extended into `c4..c15`).
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != FX_PARAMS_BYTES && bytes.len() != FX_PARAMS_V1_BYTES {
            return None;
        }
        let mut rows = [[0.0f32; 4]; 16];
        let row_count = bytes.len() / 16;
        for (ri, row) in rows.iter_mut().take(row_count).enumerate() {
            for (ci, slot) in row.iter_mut().enumerate() {
                let off = ri * 16 + ci * 4;
                *slot = f32::from_le_bytes(bytes[off..off + 4].try_into().ok()?);
                if !slot.is_finite() {
                    return None;
                }
            }
        }
        Some(Self {
            c0: rows[0],
            c1: rows[1],
            c2: rows[2],
            c3: rows[3],
            c4: rows[4],
            c5: rows[5],
            c6: rows[6],
            c7: rows[7],
            c8: rows[8],
            c9: rows[9],
            c10: rows[10],
            c11: rows[11],
            c12: rows[12],
            c13: rows[13],
            c14: rows[14],
            c15: rows[15],
        })
    }
}

/// Pack `cfg` into the canonical 256-byte little-endian `FxParams` (`c0..c15`) v2 ABI.
pub fn pack_fx_params(cfg: &FxConfig) -> Vec<u8> {
    FxParams::from_config(cfg).to_bytes().to_vec()
}

/// Pack `FxConfigV2` into the canonical 256-byte little-endian `FxParams` (`c0..c15`) v2 ABI.
pub fn pack_fx_params_v2(cfg: &FxConfigV2) -> Vec<u8> {
    FxParams::from_v2(cfg).to_bytes().to_vec()
}

/// Pack `cfg` into the 64-byte ABI v2 prefix (`c0..c3`) for legacy scene/daemon paths
/// that still slice `params[0..64]`. Native v2 hosts zero-extend `64 -> 256` bytes
/// before binding `FxParams`, and the shader derives v2 defaults when `c8.w == 0.0`.
pub fn pack_fx_params_compat_v2(cfg: &FxConfig) -> Vec<u8> {
    let full = FxParams::from_config(cfg).to_bytes();
    let mut packed = full[..FX_PARAMS_V1_BYTES].to_vec();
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

fn emit_fx_params_wgsl_struct() -> String {
    let mut s = String::from("struct FxParams {\n");
    for (name, _) in FX_PARAMS_SCHEMA {
        s.push_str("    ");
        s.push_str(name);
        s.push_str(": vec4<f32>,\n");
    }
    s.push_str("};\n");
    s
}

const FX_WGSL_BINDINGS_BASE: &str = r#"
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> fx: FxParams;
@group(0) @binding(2) var source_tex: texture_2d<f32>;
@group(0) @binding(3) var source_samp: sampler;
"#;

const FX_DEPTH_HEADER_TIER1: &str = r#"
fn fx_sample_depth_map(uv: vec2<f32>, pseudo_z: f32, depth_mode: f32) -> f32 {
    return clamp(pseudo_z + (uv.x - uv.x) + depth_mode * 0.0, 0.0, 1.0);
}
"#;

const FX_DEPTH_HEADER_TIER2: &str = r#"
@group(0) @binding(4) var depth_tex: texture_2d<f32>;

fn fx_sample_depth_map(uv: vec2<f32>, pseudo_z: f32, depth_mode: f32) -> f32 {
    let cuv = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let d_ai = textureSampleLevel(depth_tex, source_samp, cuv, 0.0).r;
    return clamp(mix(pseudo_z, d_ai, clamp(depth_mode, 0.0, 1.0)), 0.0, 1.0);
}
"#;

const FX_WGSL_BODY: &str = r#"
fn fx_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn fx_wrap_time(t: f32) -> f32 {
    return t - floor(t / 1024.0) * 1024.0;
}

fn fx_hash21(p: vec2<f32>) -> f32 {
    let pm = p - floor(p / 289.0) * 289.0;
    let q = fract(pm * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + vec2<f32>(45.32, 45.32));
    return fract(r.x * r.y);
}

fn fx_hash(p: vec2<f32>, t: f32) -> f32 {
    let wt = fx_wrap_time(t);
    let n = p.x * 12.9898 + p.y * 78.233 + floor(wt * 24.0) * 37.719;
    return fract(sin(n) * 43758.5453);
}

fn fx_safe_atan2(y: f32, x: f32) -> f32 {
    return select(atan2(y, x), 0.0, x * x + y * y < 1e-12);
}

fn fx_sample(uv: vec2<f32>) -> vec3<f32> {
    let cuv = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return textureSampleLevel(source_tex, source_samp, cuv, 0.0).rgb;
}

fn fx_sample_rgb(uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    let base = fx_sample(uv);
    if (chroma > 0.0001) {
        let off = (uv - vec2<f32>(0.5, 0.5)) * (0.025 * chroma);
        return vec3<f32>(
            fx_sample(uv + off).r,
            base.g,
            fx_sample(uv - off).b
        );
    }
    return base;
}

fn fx_glyph_row(idx: u32) -> u32 {
    var g = array<u32, 70>(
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
    );
    return g[min(idx, 69u)];
}

fn fx_seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

// Anti-aliased procedural katakana/digital-rain glyph SDF in local cell space [0, 1]^2.
fn fx_matrix_glyph_aa(l: vec2<f32>, glyph_id: u32, cell_px: f32) -> f32 {
    let p = vec2<f32>((l.x - 0.5) * 1.15, l.y - 0.5);
    var d = 10.0;
    let id = glyph_id % 12u;
    if (id == 0u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.34), vec2<f32>(0.24, -0.34)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.24, -0.34), vec2<f32>(-0.18, 0.34)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.14, 0.02), vec2<f32>(0.24, 0.02)));
    } else if (id == 1u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.26, -0.32), vec2<f32>(0.26, -0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.0, -0.32), vec2<f32>(0.0, 0.34)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, 0.0), vec2<f32>(0.22, 0.0)));
    } else if (id == 2u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, -0.34), vec2<f32>(-0.22, 0.04)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.22, -0.34), vec2<f32>(0.22, 0.06)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, 0.02), vec2<f32>(0.22, 0.02)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.04, 0.02), vec2<f32>(-0.14, 0.35)));
    } else if (id == 3u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.32), vec2<f32>(0.24, -0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.32), vec2<f32>(-0.24, 0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, 0.0), vec2<f32>(0.18, 0.0)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.18, 0.0), vec2<f32>(0.18, 0.32)));
    } else if (id == 4u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.26), vec2<f32>(0.24, -0.26)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.18, 0.04), vec2<f32>(0.24, 0.04)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.22, -0.26), vec2<f32>(0.06, 0.35)));
    } else if (id == 5u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(0.0, -0.36), vec2<f32>(0.0, 0.36)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, -0.14), vec2<f32>(0.0, -0.36)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.0, -0.36), vec2<f32>(0.22, -0.14)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, 0.34), vec2<f32>(0.24, 0.34)));
    } else if (id == 6u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, -0.32), vec2<f32>(0.22, 0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.22, -0.32), vec2<f32>(-0.22, 0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.26, 0.0), vec2<f32>(0.26, 0.0)));
    } else if (id == 7u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.32), vec2<f32>(0.24, -0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.24, -0.32), vec2<f32>(0.24, 0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.18, 0.0), vec2<f32>(0.24, 0.0)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, 0.32), vec2<f32>(0.24, 0.32)));
    } else if (id == 8u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.18, -0.34), vec2<f32>(-0.18, 0.34)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.18, -0.34), vec2<f32>(0.18, 0.24)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.18, 0.24), vec2<f32>(0.02, 0.36)));
    } else if (id == 9u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, -0.30), vec2<f32>(0.24, -0.30)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.24, 0.30), vec2<f32>(0.24, 0.30)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.0, -0.30), vec2<f32>(0.0, 0.30)));
    } else if (id == 10u) {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, -0.32), vec2<f32>(0.22, -0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.08, -0.32), vec2<f32>(-0.22, 0.32)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.12, -0.32), vec2<f32>(0.24, 0.32)));
    } else {
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.22, -0.32), vec2<f32>(0.22, -0.14)));
        d = min(d, fx_seg_dist(p, vec2<f32>(0.22, -0.14), vec2<f32>(-0.20, 0.14)));
        d = min(d, fx_seg_dist(p, vec2<f32>(-0.20, 0.14), vec2<f32>(0.22, 0.34)));
    }
    let stroke = 0.068;
    let aa = clamp(1.35 / max(cell_px, 6.0), 0.018, 0.11);
    return 1.0 - smoothstep(stroke - aa, stroke + aa, d);
}

// Compute adaptive luminous glyph hue from local wallpaper color (or explicit palette/override).
fn fx_matrix_adaptive_color(
    local_c: vec3<f32>,
    pal_id: i32,
    tint: vec3<f32>,
    explicit_c: vec3<f32>,
    has_explicit: bool,
) -> vec3<f32> {
    if (pal_id == 2) {
        // Explicit GameBoy / GB palette -> classic phosphor Matrix emerald green
        return vec3<f32>(0.12, 0.96, 0.44);
    }
    if (pal_id == 1) {
        return vec3<f32>(0.92, 0.96, 1.0);
    }
    if (pal_id == 6) {
        return clamp(mix(tint, vec3<f32>(1.0), 0.15), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let lum = fx_luma(local_c);
    let sat = clamp(mix(vec3<f32>(lum), local_c, 1.52), vec3<f32>(0.0), vec3<f32>(1.0));
    let max_c = max(sat.r, max(sat.g, sat.b));
    let min_c = min(sat.r, min(sat.g, sat.b));
    let chroma_span = max_c - min_c;
    let vivid = clamp(sat / max(max_c, 0.08), vec3<f32>(0.0), vec3<f32>(1.0));
    let neutral_pearl = vec3<f32>(0.84, 0.91, 0.98);
    let auto_hue = mix(neutral_pearl, mix(vivid, vec3<f32>(1.0), 0.16), smoothstep(0.05, 0.24, chroma_span));
    if (pal_id != 0) {
        return mix(fx_palette_map(auto_hue, pal_id, tint), vec3<f32>(1.0), 0.12);
    }
    if (has_explicit) {
        return explicit_c;
    }
    return auto_hue;
}

fn fx_bayer8(idx: u32) -> u32 {
    var b = array<u32, 64>(
        0u, 32u, 8u, 40u, 2u, 34u, 10u, 42u,
        48u, 16u, 56u, 24u, 50u, 18u, 58u, 26u,
        12u, 44u, 4u, 36u, 14u, 46u, 6u, 38u,
        60u, 28u, 52u, 20u, 62u, 30u, 54u, 22u,
        3u, 35u, 11u, 43u, 1u, 33u, 9u, 41u,
        51u, 19u, 59u, 27u, 49u, 17u, 57u, 25u,
        15u, 47u, 7u, 39u, 13u, 45u, 5u, 37u,
        63u, 31u, 55u, 23u, 61u, 29u, 53u, 21u
    );
    return b[min(idx, 63u)];
}

fn fx_blue_noise64(px: vec2<f32>) -> f32 {
    let p = vec2<f32>(
        f32(u32(floor(max(px.x, 0.0))) % 64u),
        f32(u32(floor(max(px.y, 0.0))) % 64u)
    );
    let ig = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    let ig2 = fract(
        52.9829189 * fract(dot(p + vec2<f32>(17.0, 31.0), vec2<f32>(0.06711056, 0.00583715)))
    );
    return clamp((ig + (1.0 - ig2)) * 0.5, 0.0, 1.0);
}

fn fx_palette_map(c: vec3<f32>, pal_id: i32, tint: vec3<f32>) -> vec3<f32> {
    if (pal_id == 1) {
        return select(vec3<f32>(0.0), vec3<f32>(1.0), fx_luma(c) > 0.5);
    }
    if (pal_id == 2) {
        var gb = array<vec3<f32>, 4>(
            vec3<f32>(0.058823529, 0.219607843, 0.058823529),
            vec3<f32>(0.188235294, 0.384313725, 0.188235294),
            vec3<f32>(0.545098039, 0.674509804, 0.058823529),
            vec3<f32>(0.607843137, 0.737254902, 0.058823529)
        );
        var best = gb[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - gb[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = gb[i]; }
        }
        return best;
    }
    if (pal_id == 3) {
        var cga = array<vec3<f32>, 4>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.333333333, 1.0, 1.0),
            vec3<f32>(1.0, 0.333333333, 1.0),
            vec3<f32>(1.0, 1.0, 1.0)
        );
        var best = cga[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - cga[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = cga[i]; }
        }
        return best;
    }
    if (pal_id == 4) {
        var p8 = array<vec3<f32>, 16>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.11372549, 0.168627451, 0.325490196),
            vec3<f32>(0.494117647, 0.145098039, 0.325490196),
            vec3<f32>(0.0, 0.529411765, 0.317647059),
            vec3<f32>(0.670588235, 0.321568627, 0.211764706),
            vec3<f32>(0.37254902, 0.341176471, 0.309803922),
            vec3<f32>(0.760784314, 0.764705882, 0.780392157),
            vec3<f32>(1.0, 0.945098039, 0.909803922),
            vec3<f32>(1.0, 0.0, 0.301960784),
            vec3<f32>(1.0, 0.639215686, 0.0),
            vec3<f32>(1.0, 0.925490196, 0.152941176),
            vec3<f32>(0.0, 0.894117647, 0.211764706),
            vec3<f32>(0.160784314, 0.678431373, 1.0),
            vec3<f32>(0.51372549, 0.462745098, 0.611764706),
            vec3<f32>(1.0, 0.466666667, 0.658823529),
            vec3<f32>(1.0, 0.8, 0.666666667)
        );
        var best = p8[0];
        var bd = 1.0e9;
        for (var i = 0; i < 16; i = i + 1) {
            let d = c - p8[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = p8[i]; }
        }
        return best;
    }
    if (pal_id == 5) {
        var c64 = array<vec3<f32>, 16>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(1.0, 1.0, 1.0),
            vec3<f32>(0.533333333, 0.0, 0.0),
            vec3<f32>(0.666666667, 1.0, 0.933333333),
            vec3<f32>(0.8, 0.266666667, 0.8),
            vec3<f32>(0.0, 0.8, 0.333333333),
            vec3<f32>(0.0, 0.0, 0.666666667),
            vec3<f32>(0.933333333, 0.933333333, 0.466666667),
            vec3<f32>(0.866666667, 0.533333333, 0.333333333),
            vec3<f32>(0.4, 0.266666667, 0.0),
            vec3<f32>(1.0, 0.466666667, 0.466666667),
            vec3<f32>(0.2, 0.2, 0.2),
            vec3<f32>(0.466666667, 0.466666667, 0.466666667),
            vec3<f32>(0.666666667, 1.0, 0.4),
            vec3<f32>(0.0, 0.533333333, 1.0),
            vec3<f32>(0.733333333, 0.733333333, 0.733333333)
        );
        var best = c64[0];
        var bd = 1.0e9;
        for (var i = 0; i < 16; i = i + 1) {
            let d = c - c64[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = c64[i]; }
        }
        return best;
    }
    if (pal_id == 6) {
        let lum = clamp(fx_luma(c), 0.0, 1.0);
        let s0 = tint * 0.14;
        let s1 = tint * 0.78;
        let s2 = clamp(mix(tint, vec3<f32>(1.0), 0.72), vec3<f32>(0.0), vec3<f32>(1.0));
        return select(mix(s1, s2, (lum - 0.5) * 2.0), mix(s0, s1, lum * 2.0), lum < 0.5);
    }
    return c;
}

fn fx_gaussian_13(uv: vec2<f32>, res: vec2<f32>, radius_px: f32) -> vec3<f32> {
    let step_uv = vec2<f32>(radius_px, radius_px) / res;
    var acc = fx_sample(uv) * 0.18;
    let r1 = step_uv * 0.55;
    let r2 = step_uv * 1.15;
    let r3 = step_uv * 1.75;
    acc = acc + (fx_sample(uv + vec2<f32>(r1.x, 0.0)) + fx_sample(uv - vec2<f32>(r1.x, 0.0))
        + fx_sample(uv + vec2<f32>(0.0, r1.y)) + fx_sample(uv - vec2<f32>(0.0, r1.y))) * 0.105;
    acc = acc + (fx_sample(uv + vec2<f32>(r2.x, r2.y)) + fx_sample(uv + vec2<f32>(-r2.x, r2.y))
        + fx_sample(uv + vec2<f32>(r2.x, -r2.y)) + fx_sample(uv + vec2<f32>(-r2.x, -r2.y))) * 0.065;
    acc = acc + (fx_sample(uv + vec2<f32>(r3.x, 0.0)) + fx_sample(uv - vec2<f32>(r3.x, 0.0))
        + fx_sample(uv + vec2<f32>(0.0, r3.y)) + fx_sample(uv - vec2<f32>(0.0, r3.y))) * 0.035;
    return acc;
}

fn fx_soft_shoulder(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    if (peak <= 0.86) {
        return c;
    }
    let excess = peak - 0.86;
    let rolled = 0.86 + (0.14 * excess) / (excess + 0.14);
    return clamp(c * (rolled / max(peak, 1e-5)), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Fast 9-tap global scene exposure probe (constant UVs -> L1 texture-cache resident).
// Returns vec4(scene_mean, scene_lo, scene_hi, scene_std).
fn fx_scene_stats() -> vec4<f32> {
    let l0 = clamp(fx_luma(fx_sample(vec2<f32>(0.18, 0.18))), 0.0, 1.0);
    let l1 = clamp(fx_luma(fx_sample(vec2<f32>(0.50, 0.18))), 0.0, 1.0);
    let l2 = clamp(fx_luma(fx_sample(vec2<f32>(0.82, 0.18))), 0.0, 1.0);
    let l3 = clamp(fx_luma(fx_sample(vec2<f32>(0.18, 0.50))), 0.0, 1.0);
    let l4 = clamp(fx_luma(fx_sample(vec2<f32>(0.50, 0.50))), 0.0, 1.0);
    let l5 = clamp(fx_luma(fx_sample(vec2<f32>(0.82, 0.50))), 0.0, 1.0);
    let l6 = clamp(fx_luma(fx_sample(vec2<f32>(0.18, 0.82))), 0.0, 1.0);
    let l7 = clamp(fx_luma(fx_sample(vec2<f32>(0.50, 0.82))), 0.0, 1.0);
    let l8 = clamp(fx_luma(fx_sample(vec2<f32>(0.82, 0.82))), 0.0, 1.0);
    let mean = (l0 + l1 + l2 + l3 + l4 + l5 + l6 + l7 + l8) * (1.0 / 9.0);
    let mean_sq = (l0 * l0 + l1 * l1 + l2 * l2 + l3 * l3 + l4 * l4 + l5 * l5 + l6 * l6 + l7 * l7 + l8 * l8) * (1.0 / 9.0);
    let std_est = sqrt(max(mean_sq - mean * mean, 0.0));
    let spread = max(std_est * 1.55, 0.16);
    let lo = clamp(mean - spread, 0.0, 0.72);
    let hi = clamp(mean + spread, lo + 0.24, 1.0);
    return vec4<f32>(mean, lo, hi, std_est);
}

// Fast single-pass 5-tap local adaptive tone & structure helper.
// Returns vec4(luma, local_mean, edge_mag, adapt_luma).
fn fx_local_adapt(uv: vec2<f32>, res: vec2<f32>) -> vec4<f32> {
    let st = vec2<f32>(1.5, 1.5) / max(res, vec2<f32>(1.0, 1.0));
    let lc = clamp(fx_luma(fx_sample(uv)), 0.0, 1.0);
    let ll = clamp(fx_luma(fx_sample(uv - vec2<f32>(st.x, 0.0))), 0.0, 1.0);
    let lr = clamp(fx_luma(fx_sample(uv + vec2<f32>(st.x, 0.0))), 0.0, 1.0);
    let lu = clamp(fx_luma(fx_sample(uv - vec2<f32>(0.0, st.y))), 0.0, 1.0);
    let ld = clamp(fx_luma(fx_sample(uv + vec2<f32>(0.0, st.y))), 0.0, 1.0);
    let local_mean = (lc * 2.0 + ll + lr + lu + ld) * (1.0 / 6.0);
    let gx = lr - ll;
    let gy = ld - lu;
    let edge = clamp(sqrt(gx * gx + gy * gy) * 1.4, 0.0, 1.0);
    let adapt_luma = clamp(
        sqrt(max(lc, 0.0)) * 0.72 + (lc - local_mean) * 1.15 + edge * 0.45,
        0.0,
        1.0
    );
    return vec4<f32>(lc, local_mean, edge, adapt_luma);
}

// Perceptually lift dim shadow colors on dark scenes while preserving original hue & saturation.
fn fx_lift_color(c: vec3<f32>, darkness: f32) -> vec3<f32> {
    let lum = clamp(fx_luma(c), 0.0, 1.0);
    let lifted_lum = mix(lum, sqrt(max(lum, 0.0025)) * 0.84 + 0.055, clamp(darkness, 0.0, 1.0));
    let ratio = clamp(lifted_lum / max(lum, 0.032), 1.0, 3.8);
    let scaled = c * ratio;
    let floor_tint = mix(vec3<f32>(0.055, 0.065, 0.095), c * 2.1 + vec3<f32>(0.035), 0.75);
    return fx_soft_shoulder(mix(scaled, max(scaled, floor_tint), clamp(darkness, 0.0, 1.0) * 0.55));
}

// Scene-adaptive perceptual tone curve pair (FXC/Metal safe, sqrt/square only):
// dark/midtone scenes expand shadow precision (sqrt); high-key scenes expand highlight precision (x^2).
fn fx_tone_fwd(x: f32, highkey: f32) -> f32 {
    let cx = clamp(x, 0.0, 1.0);
    return mix(sqrt(cx), cx * cx, clamp(highkey, 0.0, 1.0));
}

fn fx_tone_inv(p: f32, highkey: f32) -> f32 {
    let cp = clamp(p, 0.0, 1.0);
    return mix(cp * cp, sqrt(cp), clamp(highkey, 0.0, 1.0));
}

// Shared perceptual adaptive dithering for Bayer (3) and Blue-Noise (7).
fn fx_smart_dither(
    cuv: vec2<f32>,
    res: vec2<f32>,
    src: vec3<f32>,
    thr: f32,
    levels: f32,
    pal_id: i32,
    tint: vec3<f32>,
    mixv: f32,
) -> vec3<f32> {
    let sc = fx_scene_stats();
    let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
    let highkey = smoothstep(0.58, 0.82, sc.x);
    let ad = fx_local_adapt(cuv, res);
    let lum = ad.x;
    if (pal_id == 0) {
        let p_base = fx_tone_fwd(lum, highkey);
        let p_in = clamp(mix(p_base, ad.w, (0.30 + 0.25 * darkness) * (1.0 - highkey * 0.85)), 0.0, 0.995);
        let p_adj = clamp(mix(p_in, p_in * 0.88 + 0.11, darkness), 0.0, 0.995);
        let eff_levels = max(levels, 4.0);
        let q_p = clamp(floor(p_adj * eff_levels + thr) / eff_levels, 0.0, 0.975);
        let q_lin = fx_tone_inv(q_p, highkey);
        let shadow_floor = clamp(lum * 0.48 + 0.028 * (0.4 + 0.6 * darkness), 0.024, 0.10);
        let qv = clamp(max(q_lin, shadow_floor), 0.024, 0.965);
        let chroma_c = fx_lift_color(src, darkness * 0.52);
        let c_lum = max(fx_luma(chroma_c), 0.045);
        let tinted = chroma_c * clamp(qv / c_lum, 0.45, 2.15);
        return fx_soft_shoulder(mix(tint * qv, tinted, mixv));
    }
    let lifted = fx_lift_color(src, darkness * 0.70);
    let dith = clamp(lifted + vec3<f32>(thr - 0.5) / max(levels, 2.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return fx_palette_map(dith, pal_id, tint);
}

fn fx_bloom_tap(uv: vec2<f32>, res: vec2<f32>, bloom: f32, thr_lo: f32, scene_mean: f32) -> vec3<f32> {
    let px = vec2<f32>(3.5, 3.5) / res;
    let px2 = px * 2.8;
    let s0 = fx_sample(uv + vec2<f32>(px.x, px.y));
    let s1 = fx_sample(uv + vec2<f32>(-px.x, px.y));
    let s2 = fx_sample(uv + vec2<f32>(px.x, -px.y));
    let s3 = fx_sample(uv + vec2<f32>(-px.x, -px.y));
    let s4 = fx_sample(uv + vec2<f32>(px2.x, 0.0));
    let s5 = fx_sample(uv + vec2<f32>(-px2.x, 0.0));
    let s6 = fx_sample(uv + vec2<f32>(0.0, px2.y));
    let s7 = fx_sample(uv + vec2<f32>(0.0, -px2.y));
    let acc = (s0 + s1 + s2 + s3) * 0.16 + (s4 + s5 + s6 + s7) * 0.09;
    let lum = fx_luma(acc);
    let darkness = 1.0 - smoothstep(0.14, 0.42, scene_mean);
    let highkey = smoothstep(0.70, 0.88, scene_mean);
    let base_lo = clamp(thr_lo * mix(1.0, 0.72, darkness), 0.10, 0.85);
    let lo = mix(base_lo, clamp(scene_mean - 0.04, 0.45, 0.80), highkey);
    let hi = min(lo + mix(0.40, 0.30, highkey), 0.99);
    let peak = smoothstep(0.01, 0.18, lum - scene_mean * 0.90);
    let thr = smoothstep(lo, hi, lum) * mix(1.0, 0.25 + 0.75 * peak, highkey);
    let gain = bloom * mix(1.75, 0.85, highkey);
    return acc * thr * gain;
}

fn fx_thermal_ramp(v: f32) -> vec3<f32> {
    let t = clamp(v, 0.0, 1.0);
    let c0 = vec3<f32>(0.06, 0.02, 0.18);
    let c1 = vec3<f32>(0.55, 0.06, 0.42);
    let c2 = vec3<f32>(0.92, 0.28, 0.08);
    let c3 = vec3<f32>(1.00, 0.78, 0.12);
    let c4 = vec3<f32>(1.00, 0.99, 0.92);
    if (t < 0.25) { return mix(c0, c1, t * 4.0); }
    if (t < 0.50) { return mix(c1, c2, (t - 0.25) * 4.0); }
    if (t < 0.75) { return mix(c2, c3, (t - 0.50) * 4.0); }
    return mix(c3, c4, (t - 0.75) * 4.0);
}

// --- Living-Photo Engine Helpers (Tier 1 Pure WGSL + Tier 2 Depth Hook, ADR-0011) ---

fn fx_vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = fx_hash21(i);
    let b = fx_hash21(i + vec2<f32>(1.0, 0.0));
    let c = fx_hash21(i + vec2<f32>(0.0, 1.0));
    let d = fx_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fx_fbm3(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.54;
    for (var i = 0; i < 3; i = i + 1) {
        acc = acc + amp * fx_vnoise2(p);
        p = vec2<f32>(p.x * 1.84 - p.y * 0.76, p.x * 0.76 + p.y * 1.84) + vec2<f32>(5.3, 2.7);
        amp = amp * 0.48;
    }
    return clamp(acc, 0.0, 1.0);
}

fn fx_curl2(p: vec2<f32>) -> vec2<f32> {
    let e = 0.04;
    let dx = (fx_vnoise2(p + vec2<f32>(e, 0.0)) - fx_vnoise2(p - vec2<f32>(e, 0.0))) / (2.0 * e);
    let dy = (fx_vnoise2(p + vec2<f32>(0.0, e)) - fx_vnoise2(p - vec2<f32>(0.0, e))) / (2.0 * e);
    return vec2<f32>(dy, -dx);
}

// 1-pass 5-tap semantic mask analyzer returning vec4(R_rigid, M_sky, M_water, Z_pseudo_depth).
fn fx_semantic_masks(uv: vec2<f32>, res: vec2<f32>, horizon_in: f32) -> vec4<f32> {
    let step_uv = vec2<f32>(2.2, 2.2) / res;
    let c = fx_sample(uv);
    let l = fx_sample(uv - vec2<f32>(step_uv.x, 0.0));
    let r = fx_sample(uv + vec2<f32>(step_uv.x, 0.0));
    let u = fx_sample(uv - vec2<f32>(0.0, step_uv.y));
    let d = fx_sample(uv + vec2<f32>(0.0, step_uv.y));

    let lum = fx_luma(c);
    let gx = fx_luma(r) - fx_luma(l);
    let gy = fx_luma(d) - fx_luma(u);
    let grad = sqrt(gx * gx + gy * gy);

    // Rigid structure mask R: protects crisp architecture, peaks, faces & text from jelly warp.
    let edge_rigid = smoothstep(0.052, 0.22, grad);
    let vert_arch = smoothstep(0.045, 0.16, abs(gx)) * smoothstep(0.6, 1.5, abs(gx) / max(abs(gy), 0.015));
    let warm_portrait = smoothstep(0.05, 0.20, c.r - c.b) * smoothstep(0.01, 0.12, c.r - c.g)
        * smoothstep(0.18, 0.72, lum) * (1.0 - smoothstep(0.28, 0.56, length(uv - vec2<f32>(0.5, 0.44))));
    let rigid = clamp(max(edge_rigid, max(vert_arch * 0.85, warm_portrait * 0.75)), 0.0, 1.0);

    let horizon = select(0.54, clamp(horizon_in, 0.15, 0.85), horizon_in > 0.05);
    let sky_y = 1.0 - smoothstep(horizon - 0.18, horizon + 0.10, uv.y);
    let sky_cue = 0.35 + 0.65 * smoothstep(0.18, 0.72, lum + max(c.b - c.r, 0.0) * 0.42);
    let m_sky = clamp(sky_y * (1.0 - rigid * 0.86) * sky_cue, 0.0, 1.0);

    let water_y = smoothstep(horizon - 0.04, horizon + 0.16, uv.y);
    let horiz_calm = 1.0 - smoothstep(0.06, 0.24, abs(gx));
    let water_cue = 0.46 + 0.54 * smoothstep(0.06, 0.62, max(c.b, lum) - max(c.g - c.b, 0.0) * 0.22);
    let m_water = clamp(water_y * (1.0 - rigid * 0.80) * (0.45 + 0.55 * horiz_calm) * water_cue, 0.0, 1.0);

    // Smooth perspective pseudo-depth Z (0 = far sky/horizon, 1 = near foreground subject).
    let ground_z = smoothstep(0.14, 0.95, uv.y) * 0.74;
    let fg_struct = rigid * 0.28 * smoothstep(0.10, 0.78, uv.y);
    let pseudo_z = clamp(ground_z + fg_struct - m_sky * 0.34, 0.0, 1.0);

    return vec4<f32>(rigid, m_sky, m_water, pseudo_z);
}

// Perspective capillary water wave offset (xy) + specular crest shimmer (z).
fn fx_living_water_eval(uv: vec2<f32>, wt: f32, speed: f32, amp: f32, horizon: f32, w_mask: f32) -> vec3<f32> {
    let pd = clamp((uv.y - (horizon - 0.05)) / max(1.0 - horizon + 0.05, 0.12), 0.03, 1.0);
    let persp_y = (1.0 / (pd + 0.16)) * 3.8;
    let ph = wt * 1.45 * speed;
    let w1 = sin(persp_y * 2.1 - ph + sin(uv.x * 11.0 + ph * 0.35) * 0.85);
    let w2 = cos(persp_y * 4.6 - ph * 1.32 - uv.x * 18.0);
    let w3 = sin(uv.x * 26.0 + persp_y * 3.2 + ph * 0.85);
    let wave_x = (w1 * 0.55 + w2 * 0.30 + w3 * 0.15) * (0.0052 * amp * w_mask) * (0.45 + 0.55 * pd);
    let wave_y = (w2 * 0.62 - w1 * 0.38) * (0.0022 * amp * w_mask) * (0.35 + 0.65 * pd);
    let crest = smoothstep(0.58, 0.98, 0.5 + 0.32 * w1 + 0.24 * w2 + 0.14 * w3) * w_mask * amp;
    return vec3<f32>(wave_x, wave_y, crest);
}

// Volumetric diagonal sunbeams + softly drifting lit dust motes tinted by scene sky light.
fn fx_living_sunbeams_eval(uv: vec2<f32>, res: vec2<f32>, wt: f32, speed: f32, amp: f32) -> vec3<f32> {
    let sky_l = fx_sample(vec2<f32>(0.22, 0.12));
    let sky_c = fx_sample(vec2<f32>(0.50, 0.10));
    let sky_r = fx_sample(vec2<f32>(0.78, 0.12));
    let ll = fx_luma(sky_l);
    let lc = fx_luma(sky_c);
    let lr = fx_luma(sky_r);
    let sun_bias = clamp((lr - ll) * 0.45, -0.32, 0.32);
    let sun_pos = vec2<f32>(0.50 + sun_bias + 0.08 * sin(wt * 0.10 * speed), -0.10);
    let sky_tint = mix(
        mix(sky_l, sky_r, smoothstep(-0.25, 0.25, sun_bias)),
        sky_c,
        0.35 * smoothstep(0.2, 0.8, lc)
    );
    let max_ch = max(sky_tint.r, max(sky_tint.g, max(sky_tint.b, 0.15)));
    let ray_col = mix(vec3<f32>(1.0, 0.94, 0.82), clamp(sky_tint / max_ch, vec3<f32>(0.0), vec3<f32>(1.0)), 0.58);

    let to_sun = sun_pos - uv;
    let ang = fx_safe_atan2(uv.y - sun_pos.y, uv.x - sun_pos.x);
    let dist_s = length(to_sun);
    let ray_shaft = fx_fbm3(vec2<f32>(ang * 7.5 + wt * 0.06 * speed, dist_s * 1.4 - wt * 0.04 * speed));
    let shaft_mask = smoothstep(0.32, 0.86, ray_shaft) * exp(-dist_s * 1.15);

    let sky_avg = (ll + lc + lr) * 0.3333333;
    let ray_lo = clamp(sky_avg * 0.65, 0.08, 0.58);
    let ray_hi = clamp(ray_lo + 0.42, ray_lo + 0.12, 0.96);
    var scatter = 0.0;
    for (var i = 1; i <= 6; i = i + 1) {
        let frac = f32(i) / 7.0;
        let tap = fx_sample(uv + to_sun * (frac * 0.52));
        let tl = smoothstep(ray_lo, ray_hi, fx_luma(tap));
        scatter = scatter + tl * (1.0 - frac * 0.55);
    }
    let rays = (scatter / 4.2) * (0.45 + 0.85 * shaft_mask) * (1.0 - smoothstep(0.55, 1.0, uv.y) * 0.45);

    // Subtle floating sunlit dust motes inside the beam cones
    let aspect = res.x / res.y;
    var dust = 0.0;
    for (var l = 0; l < 2; l = l + 1) {
        let fl = f32(l);
        let grid_s = 12.0 + fl * 9.0;
        let p = vec2<f32>(uv.x * aspect, uv.y) * grid_s + vec2<f32>(wt * (0.14 + fl * 0.08) * speed, -wt * (0.09 + fl * 0.05) * speed);
        let cell = floor(p);
        let f = p - cell - vec2<f32>(0.5, 0.5);
        let h = fx_hash21(cell + vec2<f32>(17.3 + fl * 29.0, 41.7));
        let h2 = fx_hash21(cell + vec2<f32>(71.1, 13.9 + fl * 19.0));
        let vis = step(0.76, h);
        let off = (vec2<f32>(h, h2) - vec2<f32>(0.5)) * 0.52;
        let d = length(f - off);
        let pulse = max(0.45 + 0.55 * sin(wt * (1.6 + h2 * 1.8) * speed + h * 6.2831853), 0.0);
        dust = dust + exp(-d * (14.0 + fl * 5.0)) * vis * pulse * (0.35 + 0.65 * shaft_mask);
    }

    return ray_col * clamp((rays * 0.52 + dust * 0.24) * amp, 0.0, 0.72);
}

// 3 depth-layered O(1) procedural bokeh/weather particles (Auto / Snow / Fireflies / Rain / Embers).
fn fx_living_particles_eval(
    uv: vec2<f32>,
    res: vec2<f32>,
    wt: f32,
    speed: f32,
    amp: f32,
    kind_in: f32,
    pal_id: i32,
) -> vec3<f32> {
    let s0 = fx_sample(vec2<f32>(0.25, 0.35));
    let s1 = fx_sample(vec2<f32>(0.50, 0.50));
    let s2 = fx_sample(vec2<f32>(0.75, 0.65));
    let mean_c = (s0 + s1 + s2) * 0.3333333;
    let mean_lum = fx_luma(mean_c);
    let warmth = mean_c.r - mean_c.b;
    let greenness = mean_c.g - max(mean_c.r, mean_c.b);

    // Resolve weather mode: 1=Snow, 2=Fireflies, 3=Rain, 4=Embers.
    var pkind = i32(floor(kind_in + 0.5));
    if (pkind <= 0 && pal_id >= 1 && pal_id <= 4) {
        pkind = pal_id;
    }
    if (pkind <= 0) {
        if (warmth > 0.055 && mean_lum < 0.50) {
            pkind = 4; // Embers on warm/dark scenes
        } else if (mean_lum >= 0.48) {
            pkind = 1; // Snow on cool/bright scenes
        } else if (greenness > 0.04) {
            pkind = 2; // Fireflies on lush dark forest scenes
        } else {
            pkind = 3; // Rain on cool/dark scenes
        }
    }

    let aspect = res.x / res.y;
    var acc = vec3<f32>(0.0);

    for (var layer = 0; layer < 3; layer = layer + 1) {
        let fl = f32(layer);
        let depth_w = 0.42 + fl * 0.30; // far -> mid -> near bokeh
        let scale_g = select(select(19.0, 12.5, layer == 1), 7.5, layer == 2);
        let drift_v = (0.55 + fl * 0.42) * speed;

        var p = vec2<f32>(uv.x * aspect, uv.y) * scale_g;
        if (pkind == 1) {
            // Snow: drifting diagonally downward with sinusoidal wind sway
            p = p + vec2<f32>(-wt * 0.35 * drift_v + sin(uv.y * 4.5 + wt * 0.7 * drift_v + fl) * 0.45, -wt * 0.78 * drift_v);
        } else if (pkind == 2) {
            // Fireflies: lazy organic floating drift
            p = p + vec2<f32>(sin(wt * 0.35 * drift_v + fl * 2.1) * 0.85, cos(wt * 0.28 * drift_v + fl * 1.3) * 0.85);
        } else if (pkind == 3) {
            // Rain: crisp fast slanted fall
            p = vec2<f32>(p.x * 1.75 + p.y * 0.28, p.y * 0.42 - wt * 4.2 * drift_v);
        } else {
            // Embers: rising warm sparks with buoyant horizontal curl
            p = p + vec2<f32>(sin(uv.y * 5.2 + wt * 0.9 * drift_v + fl * 1.7) * 0.55, wt * 1.15 * drift_v);
        }

        let cell = floor(p);
        let f = p - cell - vec2<f32>(0.5, 0.5);
        let h1 = fx_hash21(cell + vec2<f32>(13.7 + fl * 31.3, 47.1));
        let h2 = fx_hash21(cell + vec2<f32>(89.3, 21.7 + fl * 17.9));
        let h3 = fx_hash21(cell + vec2<f32>(37.9 + fl * 11.1, 63.3));
        let active_thr = select(0.76, 0.68, pkind == 3);
        let vis = step(active_thr, h1);
        let off = (vec2<f32>(h2, h3) - vec2<f32>(0.5)) * 0.54;
        let q = f - off;

        if (pkind == 3) {
            // Rain streak SDF (elongated vertical sliver)
            let d_streak = fx_seg_dist(q, vec2<f32>(0.0, -0.32), vec2<f32>(0.0, 0.32));
            let streak = (1.0 - smoothstep(0.015, 0.055, d_streak)) * vis;
            let rain_c = mix(vec3<f32>(0.76, 0.88, 1.0), clamp(mean_c * 1.45 + vec3<f32>(0.25), vec3<f32>(0.0), vec3<f32>(1.0)), 0.45);
            acc = acc + rain_c * (streak * depth_w * 0.44);
        } else {
            let d = length(q);
            let rad = (0.045 + 0.055 * h3) * (0.75 + 0.45 * fl);
            let soft = rad * select(0.95, 1.55, layer == 2);
            let bokeh = (1.0 - smoothstep(rad * 0.25, rad + soft, d)) * vis;
            let core = exp(-d * (16.0 - fl * 3.5)) * vis;
            let pulse = 0.50 + 0.50 * sin(wt * (1.8 + h2 * 2.6) * speed + h1 * 6.2831853);
            var pcol = vec3<f32>(0.95, 0.97, 1.0);
            if (pkind == 2) {
                pcol = mix(vec3<f32>(0.78, 0.98, 0.42), vec3<f32>(1.0, 0.88, 0.48), h2);
            } else if (pkind == 4) {
                pcol = mix(vec3<f32>(1.0, 0.42, 0.10), vec3<f32>(1.0, 0.86, 0.36), h3);
            } else {
                pcol = mix(vec3<f32>(0.94, 0.97, 1.0), clamp(mean_c * 0.4 + vec3<f32>(0.72), vec3<f32>(0.0), vec3<f32>(1.0)), 0.35);
            }
            let glow = select(bokeh * 0.62 + core * 0.55, (bokeh * 0.72 + core * 0.85) * pulse, pkind == 2 || pkind == 4);
            acc = acc + pcol * (glow * depth_w * 0.52);
        }
    }

    return clamp(acc * amp, vec3<f32>(0.0), vec3<f32>(0.95));
}

// Thresholded high-contrast point-light scintillation + 4-point diffraction star cross in pixel's own color.
fn fx_living_twinkle_eval(uv: vec2<f32>, res: vec2<f32>, wt: f32, speed: f32, amp: f32) -> vec3<f32> {
    let px = vec2<f32>(1.0, 1.0) / res;
    let c = fx_sample(uv);
    let clum = fx_luma(c);
    var star_acc = vec3<f32>(0.0);

    // Gather crisp 4-point diffraction arms strictly from nearby local bright peaks (never flat sky/fog)
    for (var s = 1; s <= 5; s = s + 1) {
        let fs = f32(s);
        let arm_w = exp(-fs * 0.56);
        let off_x = vec2<f32>(fs * 2.0 * px.x, 0.0);
        let off_y = vec2<f32>(0.0, fs * 2.0 * px.y);

        let sxp = fx_sample(uv + off_x);
        let sxn = fx_sample(uv - off_x);
        let syp = fx_sample(uv + off_y);
        let syn = fx_sample(uv - off_y);

        let cell_p = floor((uv + off_x) * res * 0.14);
        let cell_n = floor((uv - off_x) * res * 0.14);
        let cell_u = floor((uv + off_y) * res * 0.14);
        let cell_d = floor((uv - off_y) * res * 0.14);

        let sp = 0.5 + 0.5 * sin(wt * (2.4 + fx_hash21(cell_p) * 3.0) * speed + fx_hash21(cell_p + vec2<f32>(9.1, 3.7)) * 6.2831853);
        let sn = 0.5 + 0.5 * sin(wt * (2.4 + fx_hash21(cell_n) * 3.0) * speed + fx_hash21(cell_n + vec2<f32>(9.1, 3.7)) * 6.2831853);
        let su = 0.5 + 0.5 * sin(wt * (2.4 + fx_hash21(cell_u) * 3.0) * speed + fx_hash21(cell_u + vec2<f32>(9.1, 3.7)) * 6.2831853);
        let sd = 0.5 + 0.5 * sin(wt * (2.4 + fx_hash21(cell_d) * 3.0) * speed + fx_hash21(cell_d + vec2<f32>(9.1, 3.7)) * 6.2831853);
        let tp = 0.25 + 0.75 * (sp * sp);
        let tn = 0.25 + 0.75 * (sn * sn);
        let tu = 0.25 + 0.75 * (su * su);
        let td = 0.25 + 0.75 * (sd * sd);

        let hp = smoothstep(0.72, 0.96, fx_luma(sxp)) * smoothstep(0.08, 0.28, fx_luma(sxp) - clum);
        let hn = smoothstep(0.72, 0.96, fx_luma(sxn)) * smoothstep(0.08, 0.28, fx_luma(sxn) - clum);
        let hu = smoothstep(0.72, 0.96, fx_luma(syp)) * smoothstep(0.08, 0.28, fx_luma(syp) - clum);
        let hd = smoothstep(0.72, 0.96, fx_luma(syn)) * smoothstep(0.08, 0.28, fx_luma(syn) - clum);

        star_acc = star_acc + (sxp * (hp * tp) + sxn * (hn * tn) + syp * (hu * tu) + syn * (hd * td)) * (arm_w * 0.28);
    }

    // Center point-light pulse strictly on isolated specular/star/streetlight cores (zero flat-sky noise)
    let avg_nb = (
        fx_luma(fx_sample(uv + vec2<f32>(px.x * 3.5, 0.0)))
        + fx_luma(fx_sample(uv - vec2<f32>(px.x * 3.5, 0.0)))
        + fx_luma(fx_sample(uv + vec2<f32>(0.0, px.y * 3.5)))
        + fx_luma(fx_sample(uv - vec2<f32>(0.0, px.y * 3.5)))
    ) * 0.25;
    let peak_contrast = smoothstep(0.08, 0.26, clum - avg_nb);
    let peak_bright = smoothstep(0.62, 0.94, clum);
    let cid = floor(uv * res * 0.14);
    let ph_c = fx_hash21(cid + vec2<f32>(3.3, 19.7));
    let scin = 0.5 + 0.5 * sin(wt * (2.6 + ph_c * 3.2) * speed + ph_c * 6.2831853);
    let core_boost = c * (peak_bright * peak_contrast * (scin * scin) * 0.95);

    // Sparse delicate 4-point star/bokeh glints (strongest in dark sky, subtle rare sparkles elsewhere; zero flat-fog grain)
    let dark_sky = (1.0 - smoothstep(0.12, 0.38, clum)) * (1.0 - smoothstep(0.45, 0.72, uv.y));
    let glint_weight = 0.36 + 0.58 * dark_sky;
    let asp = vec2<f32>(res.x / max(res.y, 1.0), 1.0);
    let sg = uv * asp * 14.0;
    let scell = floor(sg);
    let sf = (sg - scell) - vec2<f32>(0.5);
    let h1 = fx_hash21(scell + vec2<f32>(17.3, 41.9));
    let h2 = fx_hash21(scell + vec2<f32>(73.1, 11.7));
    let star_off = vec2<f32>(h1 - 0.5, h2 - 0.5) * 0.54;
    let dstar = sf - star_off;
    let star_present = smoothstep(0.80, 0.96, fx_hash21(scell + vec2<f32>(5.7, 89.3)));
    let star_pulse = 0.5 + 0.5 * sin(wt * (1.8 + h1 * 2.8) * speed + h2 * 6.2831853);
    let star_core = exp(-dot(dstar, dstar) * 260.0);
    let star_cross = (exp(-abs(dstar.x) * 38.0) * exp(-abs(dstar.y) * 7.5)
        + exp(-abs(dstar.y) * 38.0) * exp(-abs(dstar.x) * 7.5)) * 0.56;
    let glint_col = mix(vec3<f32>(1.0, 0.98, 0.94), vec3<f32>(0.90, 0.96, 1.0), dark_sky);
    let night_glint = glint_col
        * ((star_core + star_cross) * star_present * (star_pulse * star_pulse) * glint_weight);

    return clamp((star_acc + core_boost + night_glint) * amp, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let wt = fx_wrap_time(frame.time);

    let mode = i32(floor(fx.c0.x + 0.5));
    let density = max(fx.c0.y, 1.0);
    let scale = max(fx.c0.z, 0.01);
    var bsize = i32(floor(fx.c0.w + 0.5));
    if (bsize <= 2) { bsize = 2; } else if (bsize <= 4) { bsize = 4; } else { bsize = 8; }
    let pal_id = i32(floor(fx.c1.x + 0.5));
    let crt = clamp(fx.c1.y, 0.0, 1.0);
    let chroma = clamp(fx.c1.z, 0.0, 1.0);
    let grain = clamp(fx.c1.w, 0.0, 1.0);
    let split_on = fx.c2.x;
    let split_pos = clamp(fx.c2.y, 0.0, 1.0);
    let mixv = clamp(fx.c2.z, 0.0, 1.0);
    let contrast = clamp(fx.c2.w, 0.5, 2.0);
    let tint = clamp(fx.c3.xyz, vec3<f32>(0.0), vec3<f32>(1.0));

    let has_v2 = fx.c8.w >= 0.5;
    let packed_low16 = max(fx.c3.w, 0.0) - floor(max(fx.c3.w, 0.0) / 65536.0) * 65536.0;
    let legacy_bloom = clamp((packed_low16 - floor(packed_low16 / 256.0) * 256.0) / 255.0, 0.0, 1.0);
    let legacy_glitch = clamp(floor(packed_low16 / 256.0) / 255.0, 0.0, 1.0);

    var bloom = select(legacy_bloom, clamp(fx.c4.x, 0.0, 1.0), has_v2);
    var glitch = select(legacy_glitch, clamp(fx.c4.y, 0.0, 1.0), has_v2);
    let vignette = select(0.0, clamp(fx.c4.z, 0.0, 1.0), has_v2);
    let speed = select(1.0, max(fx.c8.z, 0.1), has_v2);

    if (mode == 18) {
        bloom = max(bloom, clamp(scale * 0.85, 0.50, 1.0));
    }
    if (mode == 24) {
        glitch = max(glitch, clamp(scale * 0.78, 0.42, 1.0));
    }

    var suv = uv;
    var inb = 1.0;
    var r2 = 0.0;
    if (crt > 0.0001) {
        let cc0 = uv - vec2<f32>(0.5, 0.5);
        r2 = dot(cc0, cc0);
        suv = vec2<f32>(0.5, 0.5) + cc0 * (1.0 + 0.12 * crt * r2);
        inb = step(0.0, suv.x) * step(suv.x, 1.0) * step(0.0, suv.y) * step(suv.y, 1.0);
    }

    if (glitch > 0.0001) {
        let slice_y = floor(suv.y * 28.0);
        let sh = fx_hash(vec2<f32>(slice_y, 3.7), wt * 0.7 * speed);
        if (sh > 0.68) {
            let g_shift = (sh - 0.84) * 0.22 * glitch;
            suv.x = clamp(suv.x + g_shift, 0.0, 1.0);
        }
    }

    let raw_col = fx_sample(uv);
    var col = fx_sample_rgb(suv, chroma + glitch * 0.55);
    let cuv = clamp(suv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    if (mode == 1) {
        // Smart Content-Adaptive ASCII matrix (5x7 procedural luminance-sorted glyph atlas)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.60, 0.84, sc.x);
        let cell = max(4.0, res.x * scale / density);
        let g = cuv * res / cell;
        let cid = floor(g);
        let l = g - cid;
        let center = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let src = fx_sample_rgb(center, chroma);
        let ad = fx_local_adapt(center, res);
        let lum = ad.x;
        let min_glyph = select(0.0, 0.14, lum > 0.008 || ad.z > 0.015);
        let dark_tone = clamp(ad.w * 0.88 + darkness * 0.16 + ad.z * 0.24, min_glyph, 1.0);
        let light_tone = clamp((1.0 - lum) * 1.48 + ad.z * 0.85 + 0.14, 0.14, 0.96);
        let glyph_tone = mix(dark_tone, light_tone, highkey);
        let gi = clamp(i32(floor(glyph_tone * 9.999)), 0, 9);
        let gx = i32(floor(l.x * 8.0));
        let gy = i32(floor(l.y * 8.0));
        var bit = 0u;
        if (gx >= 1 && gx <= 5 && gy >= 0 && gy <= 6) {
            let row = fx_glyph_row(u32(gi * 7 + gy));
            bit = (row >> u32(5 - gx)) & 1u;
        }
        let lifted = fx_lift_color(src, max(darkness, 0.38));
        let fg_dark = fx_soft_shoulder(mix(tint * (0.50 + 0.74 * dark_tone), lifted * 1.28 + vec3<f32>(0.042), mixv));
        let bg_dark = mix(
            vec3<f32>(0.032, 0.036, 0.046),
            max(src * 0.28, lifted * 0.20) + vec3<f32>(0.020, 0.022, 0.028),
            mixv
        );
        let fg_light = clamp(mix(tint * 0.34, src * 0.46 - vec3<f32>(0.05), mixv), vec3<f32>(0.08), vec3<f32>(0.76));
        let bg_light = clamp(mix(vec3<f32>(0.93, 0.92, 0.89), src * 0.96, mixv), vec3<f32>(0.68), vec3<f32>(0.95));
        let fg = mix(fg_dark, fg_light, highkey);
        let bg = mix(bg_dark, bg_light, highkey);
        col = select(bg, fg, bit != 0u);
    } else if (mode == 2 || mode == 6) {
        // Smart 45-degree rotated Halftone dots (legacy code 6 tombstoned to Halftone)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.60, 0.84, sc.x);
        let cell = max(3.0, res.x * scale / density * 0.75);
        let q = cuv * res / cell;
        let s45 = 0.70710678;
        let rq = vec2<f32>(q.x * s45 - q.y * s45, q.x * s45 + q.y * s45);
        let cid = floor(rq);
        let l = rq - cid - vec2<f32>(0.5, 0.5);
        let rc = cid + vec2<f32>(0.5, 0.5);
        let center = clamp(
            vec2<f32>(rc.x * s45 + rc.y * s45, -rc.x * s45 + rc.y * s45) * cell / res,
            vec2<f32>(0.0),
            vec2<f32>(1.0)
        );
        let src = fx_sample_rgb(center, chroma);
        let ad = fx_local_adapt(center, res);
        let lum = ad.x;
        let tone_dark = clamp(mix(lum, ad.w, 0.62 + 0.25 * darkness) + ad.z * 0.20 + darkness * 0.08, 0.10, 0.94);
        let tone_light = clamp((1.0 - lum) * 1.55 + ad.z * 0.72 + 0.08, 0.08, 0.86);
        let rad = 0.64 * sqrt(mix(tone_dark, tone_light, highkey));
        let aa = max(0.75 / cell, 0.005);
        let mask = 1.0 - smoothstep(rad - aa, rad + aa, length(l));
        let lifted = fx_lift_color(src, max(darkness, 0.28));
        let ink_dark = fx_soft_shoulder(mix(tint * (0.48 + 0.72 * tone_dark), lifted * 1.16, mixv));
        let paper_dark = mix(
            vec3<f32>(0.030, 0.034, 0.042),
            max(src * 0.26, lifted * 0.16) + vec3<f32>(0.018),
            mixv
        );
        let ink_light = clamp(mix(tint * 0.36, src * 0.52, mixv), vec3<f32>(0.10), vec3<f32>(0.78));
        let paper_light = clamp(mix(vec3<f32>(0.94, 0.93, 0.90), src * 0.96, mixv), vec3<f32>(0.70), vec3<f32>(0.95));
        col = mix(mix(paper_dark, paper_light, highkey), mix(ink_dark, ink_light, highkey), mask);
    } else if (mode == 3) {
        // Smart Ordered 2x2 / 4x4 / 8x8 Bayer Dither (perceptual gamma-space, zero black-crush)
        let px_scale = max(1.0, floor(scale * 2.0));
        let px = max(cuv * res / px_scale, vec2<f32>(0.0, 0.0));
        let ubsize = u32(bsize);
        let bx = u32(floor(px.x)) % ubsize;
        let by = u32(floor(px.y)) % ubsize;
        let bstep = 8u / ubsize;
        let thr = (f32(fx_bayer8((by * bstep) * 8u + bx * bstep)) + 0.5) / f32(bsize * bsize);
        let levels = clamp(floor(density / 16.0), 2.0, 8.0);
        let src = fx_sample_rgb(suv, chroma);
        col = fx_smart_dither(cuv, res, src, thr, levels, pal_id, tint, mixv);
    } else if (mode == 4) {
        // Smart Retro Quantize (scene-adaptive perceptual curve, zero black-crush / bright gray-down)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.58, 0.82, sc.x);
        let src = fx_sample_rgb(suv, chroma);
        let lifted = fx_lift_color(src, darkness * 0.62);
        if (pal_id == 0) {
            let lum = clamp(fx_luma(lifted), 0.0, 1.0);
            let steps = 5.0;
            let p_lum = fx_tone_fwd(lum, highkey);
            let qp_lum = clamp((floor(p_lum * steps + 0.5)) / steps, 0.06, 0.96);
            let q_lum = clamp(fx_tone_inv(qp_lum, highkey), 0.032, 0.96);
            let lum_anchored = lifted * clamp(q_lum / max(lum, 0.035), 0.42, 2.2);
            let p_rgb = vec3<f32>(
                fx_tone_fwd(lifted.r, highkey),
                fx_tone_fwd(lifted.g, highkey),
                fx_tone_fwd(lifted.b, highkey)
            );
            let qp_rgb = clamp(floor(p_rgb * steps + 0.5) / steps, vec3<f32>(0.06), vec3<f32>(0.96));
            let rgb_q = vec3<f32>(
                fx_tone_inv(qp_rgb.r, highkey),
                fx_tone_inv(qp_rgb.g, highkey),
                fx_tone_inv(qp_rgb.b, highkey)
            );
            col = fx_soft_shoulder(mix(lum_anchored, rgb_q, 0.30));
        } else {
            col = fx_palette_map(lifted, pal_id, tint);
        }
    } else if (mode == 5) {
        // Smart 2x4 Braille / LED dot matrix (adaptive dot activation + edge contours + LED glow)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.60, 0.84, sc.x);
        let cell_w = max(4.0, res.x * scale / density);
        let cell_sz = vec2<f32>(cell_w, cell_w * 2.0);
        let g = cuv * res / cell_sz;
        let cid = floor(g);
        let l = g - cid;
        let sub = vec2<f32>(floor(l.x * 2.0), floor(l.y * 4.0));
        let sf = vec2<f32>(fract(l.x * 2.0) - 0.5, fract(l.y * 4.0) - 0.5);
        let sub_uv = clamp(
            (cid * cell_sz + (sub + vec2<f32>(0.5)) * vec2<f32>(cell_w * 0.5, cell_w * 0.5)) / res,
            vec2<f32>(0.0),
            vec2<f32>(1.0)
        );
        let src = fx_sample_rgb(sub_uv, chroma);
        let ad = fx_local_adapt(sub_uv, res);
        let lum = ad.x;
        let act_dark = clamp(ad.w * 0.90 + ad.z * 0.50 + darkness * 0.15, 0.0, 1.0);
        let act_light = clamp((1.0 - lum) * 1.48 + ad.z * 0.85 + 0.14, 0.0, 1.0);
        let act = mix(act_dark, act_light, highkey);
        let thr = f32(fx_bayer8((u32(sub.y) & 3u) * 8u + (u32(sub.x) & 1u) * 4u)) / 64.0;
        let dot_on = select(0.0, 1.0, act > thr * 0.78 || ad.z > 0.11);
        let d_sf = length(sf);
        let dot_core = (1.0 - smoothstep(0.24, 0.42, d_sf)) * dot_on;
        let dot_halo = exp(-d_sf * d_sf * 5.5) * (0.26 + 0.44 * dot_on);
        let lifted = fx_lift_color(src, max(darkness, 0.35));
        let led_fg = fx_soft_shoulder(mix(tint * (0.58 + 0.65 * act_dark), lifted * 1.24 + vec3<f32>(0.04, 0.035, 0.025), mixv));
        let led_bg = mix(
            vec3<f32>(0.034, 0.038, 0.048),
            max(src * 0.24, lifted * 0.14) + vec3<f32>(0.020),
            mixv
        );
        let col_dark = fx_soft_shoulder(mix(led_bg + led_fg * (dot_halo * 0.28), led_fg, dot_core));
        let br_fg = clamp(mix(tint * 0.35, src * 0.46, mixv), vec3<f32>(0.10), vec3<f32>(0.72));
        let br_bg = clamp(mix(vec3<f32>(0.93, 0.92, 0.89), src * 0.96, mixv), vec3<f32>(0.72), vec3<f32>(0.95));
        let col_light = mix(br_bg, br_fg, dot_core * 0.92);
        col = mix(col_dark, col_light, highkey);
    } else if (mode == 7) {
        // Smart 64x64 Blue-Noise Dither (perceptual gamma-space, zero black-crush)
        let px_scale = max(1.0, floor(scale * 2.0));
        let bn = fx_blue_noise64(cuv * res / px_scale);
        let levels = clamp(floor(density / 16.0), 2.0, 8.0);
        let src = fx_sample_rgb(suv, chroma);
        col = fx_smart_dither(cuv, res, src, bn, levels, pal_id, tint, mixv);
    } else if (mode == 8) {
        // Smart Pixel Mosaic / Pixel Art (perceptual gamma-space quantization)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.60, 0.84, sc.x);
        let mosaic_in = select(0.0, fx.c8.y, has_v2);
        let px_sz = select(
            max(3.0, floor(res.x * scale / max(density * 1.4, 16.0))),
            max(2.0, floor(mosaic_in * scale)),
            mosaic_in >= 2.0
        );
        let cell_uv = clamp((floor(cuv * res / px_sz) + vec2<f32>(0.5, 0.5)) * px_sz / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let src = fx_sample_rgb(cell_uv, chroma);
        let lifted = fx_lift_color(src, darkness * 0.50);
        if (pal_id == 0) {
            let lum = clamp(fx_luma(lifted), 0.0, 1.0);
            let p_lum = fx_tone_fwd(lum, highkey);
            let qp_lum = clamp(floor(p_lum * 8.0 + 0.5) / 8.0, 0.04, 0.96);
            let q_lum = clamp(fx_tone_inv(qp_lum, highkey), 0.030, 0.96);
            let lum_anchored = lifted * clamp(q_lum / max(lum, 0.032), 0.45, 2.1);
            let p_rgb = vec3<f32>(
                fx_tone_fwd(lifted.r, highkey),
                fx_tone_fwd(lifted.g, highkey),
                fx_tone_fwd(lifted.b, highkey)
            );
            let qp_rgb = clamp(floor(p_rgb * 8.0 + 0.5) / 8.0, vec3<f32>(0.04), vec3<f32>(0.96));
            let rgb_q = vec3<f32>(
                fx_tone_inv(qp_rgb.r, highkey),
                fx_tone_inv(qp_rgb.g, highkey),
                fx_tone_inv(qp_rgb.b, highkey)
            );
            col = fx_soft_shoulder(mix(lum_anchored, rgb_q, 0.35));
        } else {
            col = fx_palette_map(lifted, pal_id, tint);
        }
    } else if (mode == 9) {
        // Cinematic Palette-Adaptive Matrix Rain (ADR-0011):
        // Keeps crisp full-res wallpaper clarity across dark & bright scenes, adapts glyph hue
        // to local scene color by default (ORIG), and renders 2-layer parallax anti-aliased SDF glyphs.
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.60, 0.84, sc.x);
        let orig = fx_sample_rgb(suv, chroma);
        let orig_lum = clamp(fx_luma(orig), 0.0, 1.0);

        // Local 4-tap adaptive edge strength so rain frames silhouettes even on dark scenes
        let epx = vec2<f32>(1.5, 1.5) / res;
        let ex = abs(fx_luma(fx_sample(cuv + vec2<f32>(epx.x, 0.0))) - fx_luma(fx_sample(cuv - vec2<f32>(epx.x, 0.0))));
        let ey = abs(fx_luma(fx_sample(cuv + vec2<f32>(0.0, epx.y))) - fx_luma(fx_sample(cuv - vec2<f32>(0.0, epx.y))));
        let edge_mag = clamp((ex + ey) / max(orig_lum * 0.65 + 0.14, 0.14) * 0.95, 0.0, 1.0);

        // Preserve wallpaper clarity without muddying bright scenes while keeping crisp rain contrast
        let has_explicit = has_v2 && dot(fx.c11.xyz, fx.c11.xyz) > 0.001;
        let bg_keep = mix(mix(0.76, 0.70, clamp(scale * 0.45, 0.0, 1.0)), 0.86, highkey);
        var base_col = orig * mix(bg_keep, min(bg_keep + 0.08, 0.94), orig_lum);
        if (darkness > 0.05) {
            base_col = max(base_col, orig * 0.68 + vec3<f32>(0.014, 0.016, 0.024) * darkness);
        }
        if (pal_id == 2) {
            base_col = mix(base_col, base_col * vec3<f32>(0.78, 1.04, 0.84), 0.35);
        }

        let base_cell = clamp(res.y * (0.017 + 0.011 * scale) * (64.0 / max(density, 20.0)), 11.0, 44.0);
        var rain_light = vec3<f32>(0.0);
        var rain_ink = 0.0;
        var rain_ink_col = vec3<f32>(0.0);

        // Layer 0: distant fine parallax stream; Layer 1: foreground crisp hero stream
        for (var layer = 0; layer < 2; layer = layer + 1) {
            let fl = f32(layer);
            let cell = base_cell * select(0.72, 1.08, layer == 1);
            let g = cuv * res / vec2<f32>(cell * 0.82, cell);
            let cid = floor(g);
            let l = g - cid;
            let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * vec2<f32>(cell * 0.82, cell) / res, vec2<f32>(0.0), vec2<f32>(1.0));
            let local_src = mix(fx_sample(cell_uv), orig, 0.45);
            let local_lum = clamp(fx_luma(local_src), 0.0, 1.0);

            let col_seed = fx_hash21(vec2<f32>(cid.x + fl * 53.7, 19.73 + fl * 31.1));
            let active_prob = select(0.64, 0.54, layer == 1);
            let col_active = step(1.0 - active_prob, fx_hash21(vec2<f32>(cid.x + fl * 17.3, 41.9)));

            let col_spd = (1.9 + col_seed * 4.2) * speed * select(0.58, 1.0, layer == 1);
            let drop_len = select(9.0, 12.0, layer == 1) + floor(fx_hash21(vec2<f32>(cid.x, 7.13 + fl * 19.0)) * 13.0);
            let rows_vis = res.y / cell + drop_len * 1.45;
            let head_y = fract(wt * col_spd * 0.052 + col_seed * 11.7) * rows_vis - drop_len * 0.2;
            let dist_behind = head_y - cid.y;
            let in_trail = step(0.0, dist_behind) * step(dist_behind, drop_len) * col_active;

            let t_lin = clamp(1.0 - dist_behind / drop_len, 0.0, 1.0);
            let trail = t_lin * sqrt(t_lin) * in_trail;
            let head = exp(-max(dist_behind, 0.0) * 2.15) * in_trail;

            let glyph_tick = floor(wt * (3.8 + fl * 2.4) * speed + cid.y * 0.41 + col_seed * 29.0);
            let glyph_id = u32(floor(fx_hash21(vec2<f32>(cid.x + glyph_tick * 0.17, cid.y * 1.93 + fl * 11.0)) * 12.0));
            let g_aa = fx_matrix_glyph_aa(l, glyph_id, cell);

            let m_hue = fx_matrix_adaptive_color(local_src, pal_id, tint, fx.c11.xyz, has_explicit);
            let layer_w = select(0.42, 0.88, layer == 1);
            let scene_mod = 0.62 + 0.30 * sqrt(max(local_lum, 0.0)) + 0.34 * edge_mag;
            let head_spec = mix(m_hue, vec3<f32>(1.0, 0.99, 0.96), 0.72) * (head * 1.15);
            let stroke_col = m_hue * (trail * scene_mod * 0.95) + head_spec;

            rain_light = rain_light + stroke_col * (g_aa * layer_w) + m_hue * (trail * 0.045 * layer_w);
            // On very bright scenes, add crisp architectural darkened tint so glyphs stay legible
            let bright_w = smoothstep(0.58, 0.88, orig_lum) * g_aa * trail * layer_w;
            rain_ink = clamp(rain_ink + bright_w * 0.56, 0.0, 0.72);
            rain_ink_col = mix(rain_ink_col, m_hue * 0.36, clamp(bright_w, 0.0, 1.0));
        }

        // Screen-like highlight rolloff prevents clipping while preserving crisp wallpaper detail
        let lit = vec3<f32>(1.0) - (vec3<f32>(1.0) - clamp(base_col, vec3<f32>(0.0), vec3<f32>(1.0)))
            * (vec3<f32>(1.0) - clamp(rain_light * mix(0.82, 0.45, highkey), vec3<f32>(0.0), vec3<f32>(0.92)));
        col = mix(lit, rain_ink_col, rain_ink * 0.68);
        col = fx_soft_shoulder(col + rain_light * mix(0.18, 0.06, highkey));
    } else if (mode == 10) {
        // Smart Duotone architectural luma ramp (scene-adaptive tonal stretch)
        let sc = fx_scene_stats();
        let ad = fx_local_adapt(cuv, res);
        let span = max(sc.z - sc.y, 0.24);
        let norm_l = clamp((ad.x - sc.y) / span, 0.0, 1.0);
        let smart_l = clamp(norm_l * 0.65 + ad.w * 0.35 + (ad.x - ad.y) * 0.55, 0.0, 1.0);
        let lum = smoothstep(0.04, 0.96, smart_l);
        let dark_c = select(vec3<f32>(0.055, 0.09, 0.18), fx.c9.xyz, has_v2);
        let light_c = select(vec3<f32>(0.95, 0.64, 0.34), fx.c10.xyz, has_v2);
        let dmix = select(max(mixv, 0.65), clamp(fx.c7.y, 0.0, 1.0), has_v2 && fx.c7.y > 0.01);
        col = fx_soft_shoulder(mix(col, mix(dark_c, light_c, lum), dmix));
    } else if (mode == 11) {
        // Smart Posterize (scene-adaptive perceptual luminance-anchored banding, zero dark-crush / bright collapse)
        let sc = fx_scene_stats();
        let darkness = 1.0 - smoothstep(0.14, 0.42, sc.x);
        let highkey = smoothstep(0.58, 0.82, sc.x);
        let lvls = select(5.0, clamp(fx.c7.z, 2.0, 12.0), has_v2 && fx.c7.z >= 2.0);
        let lifted = fx_lift_color(col, darkness * 0.52);
        let lum = clamp(fx_luma(lifted), 0.0, 1.0);
        let p_lum = fx_tone_fwd(lum, highkey);
        let qp_lum = clamp(floor(p_lum * lvls + 0.5) / lvls, 0.06, 0.96);
        let q_lum = clamp(fx_tone_inv(qp_lum, highkey), 0.032, 0.96);
        let lum_anchored = lifted * clamp(q_lum / max(lum, 0.035), 0.45, 2.15);
        let p_rgb = vec3<f32>(
            fx_tone_fwd(lifted.r, highkey),
            fx_tone_fwd(lifted.g, highkey),
            fx_tone_fwd(lifted.b, highkey)
        );
        let qp_rgb = clamp(floor(p_rgb * lvls + 0.5) / lvls, vec3<f32>(0.06), vec3<f32>(0.96));
        let rgb_q = vec3<f32>(
            fx_tone_inv(qp_rgb.r, highkey),
            fx_tone_inv(qp_rgb.g, highkey),
            fx_tone_inv(qp_rgb.b, highkey)
        );
        let q = mix(lum_anchored, rgb_q, 0.22);
        col = fx_soft_shoulder(mix(lifted, clamp(q, vec3<f32>(0.0), vec3<f32>(1.0)), max(mixv, 0.8)));
    } else if (mode == 12) {
        // Smart Ink / Sobel architectural edge illustration (local-luma adaptive edge gain)
        let step_uv = vec2<f32>(max(1.0, scale * 1.5)) / res;
        let tl = fx_luma(fx_sample(cuv + vec2<f32>(-step_uv.x, -step_uv.y)));
        let tc = fx_luma(fx_sample(cuv + vec2<f32>(0.0, -step_uv.y)));
        let tr = fx_luma(fx_sample(cuv + vec2<f32>(step_uv.x, -step_uv.y)));
        let ml = fx_luma(fx_sample(cuv + vec2<f32>(-step_uv.x, 0.0)));
        let mr = fx_luma(fx_sample(cuv + vec2<f32>(step_uv.x, 0.0)));
        let bl = fx_luma(fx_sample(cuv + vec2<f32>(-step_uv.x, step_uv.y)));
        let bc = fx_luma(fx_sample(cuv + vec2<f32>(0.0, step_uv.y)));
        let br = fx_luma(fx_sample(cuv + vec2<f32>(step_uv.x, step_uv.y)));
        let gx = -tl - 2.0 * ml - bl + tr + 2.0 * mr + br;
        let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
        let local_mean = (tl + tc + tr + ml + mr + bl + bc + br) * 0.125;
        let edge_s = select(clamp(scale * 0.85, 0.4, 1.0), clamp(fx.c7.w, 0.0, 1.0), has_v2 && fx.c7.w > 0.01);
        let raw_mag = sqrt(gx * gx + gy * gy);
        let adapt_mag = raw_mag / max(local_mean * 0.72 + 0.11, 0.11);
        let mag = clamp(mix(raw_mag * 2.0, adapt_mag * 0.92, 0.72) * (1.0 + edge_s * 1.15), 0.0, 1.0);
        let wash = (1.0 - smoothstep(0.0, 0.42, local_mean)) * 0.13;
        let paper = mix(vec3<f32>(0.93, 0.91, 0.86), col * 0.90 + vec3<f32>(0.14), mixv * 0.35) * (1.0 - wash);
        col = mix(paper, vec3<f32>(0.06, 0.07, 0.09), smoothstep(0.12, 0.56, mag));
    } else if (mode == 13) {
        // Smart Thermal ironbow false color (scene-adaptive dynamic-range stretch)
        let sc = fx_scene_stats();
        let ad = fx_local_adapt(cuv, res);
        let span = max(sc.z - sc.y, 0.24);
        let norm_l = clamp((ad.x - sc.y) / span, 0.0, 1.0);
        let therm_t = clamp(norm_l * 0.62 + ad.w * 0.38 + ad.z * 0.18, 0.04, 0.96);
        let tmix = select(max(mixv, 0.85), clamp(fx.c8.x, 0.0, 1.0), has_v2 && fx.c8.x > 0.01);
        col = fx_soft_shoulder(mix(col, fx_thermal_ramp(therm_t), tmix));
    } else if (mode == 14) {
        // Gaussian Blur
        let rad = select(clamp(scale * 12.0, 4.0, 24.0), clamp(fx.c5.x, 1.0, 24.0), has_v2 && fx.c5.x > 0.1);
        col = fx_gaussian_13(cuv, res, rad);
    } else if (mode == 15) {
        // Frosted Glass (blur + micro-jitter refraction + frost grain with highlight protection)
        let jit = select(clamp(scale * 0.60, 0.25, 1.0), clamp(fx.c5.y, 0.0, 1.0), has_v2 && fx.c5.y > 0.01);
        let px = floor(cuv * res);
        let jx = (fx_hash21(px + vec2<f32>(11.3, 5.7)) - 0.5) * 2.0;
        let jy = (fx_hash21(px + vec2<f32>(37.1, 23.9)) - 0.5) * 2.0;
        let fuv = clamp(cuv + vec2<f32>(jx, jy) * (jit * 10.0) / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let blurred = fx_gaussian_13(fuv, res, 4.5 + jit * 6.0);
        let sheen = 0.045 * jit * (0.5 + 0.5 * fx_blue_noise64(px));
        col = fx_soft_shoulder(mix(blurred, vec3<f32>(0.92, 0.95, 0.98), 0.08 * jit) + vec3<f32>(sheen));
    } else if (mode == 16) {
        // Tilt-Shift miniature depth-of-field blur
        let focus = select(0.5, clamp(fx.c5.z, 0.0, 1.0), has_v2);
        let band = select(0.18, clamp(fx.c9.w, 0.04, 0.45), has_v2 && fx.c9.w > 0.01);
        let blur_w = smoothstep(band, band + 0.30, abs(cuv.y - focus));
        let blurred = fx_gaussian_13(cuv, res, 2.0 + blur_w * (11.0 * scale));
        let l = fx_luma(blurred);
        let sat = clamp(mix(vec3<f32>(l), blurred, 1.18), vec3<f32>(0.0), vec3<f32>(1.0));
        col = mix(col, sat, blur_w);
    } else if (mode == 17) {
        // Radial / Zoom Blur
        let rstr = select(clamp(scale * 0.48, 0.22, 0.9), clamp(fx.c5.w, 0.0, 1.0), has_v2 && fx.c5.w > 0.01);
        let dir = cuv - vec2<f32>(0.5, 0.5);
        var acc = vec3<f32>(0.0);
        for (var i = 0; i < 10; i = i + 1) {
            let k = f32(i) / 9.0;
            acc = acc + fx_sample(cuv - dir * (k * rstr * 0.28));
        }
        col = acc * 0.1;
    } else if (mode == 19) {
        // Smart Halation: saliency-gated warm film aura around genuine specular highlights
        let sc = fx_scene_stats();
        let highkey = smoothstep(0.55, 0.84, sc.x);
        let hal_s = select(clamp(scale * 0.85, 0.45, 1.0), clamp(fx.c6.x, 0.0, 1.0), has_v2 && fx.c6.x > 0.01);
        let wide = fx_gaussian_13(cuv, res, 9.0 * scale);
        let wide_l = fx_luma(wide);
        let hal_lo = mix(0.32, clamp(max(0.32, sc.x + 0.08), 0.32, 0.85), highkey);
        let hal_hi = min(hal_lo + mix(0.46, 0.36, highkey), 0.99);
        let peak = smoothstep(0.015, 0.20, wide_l - sc.x * 0.86);
        let hi = smoothstep(hal_lo, hal_hi, wide_l) * mix(1.0, 0.22 + 0.78 * peak, highkey);
        let h_tint = select(vec3<f32>(1.0, 0.28, 0.08), fx.c12.xyz, has_v2 && dot(fx.c12.xyz, fx.c12.xyz) > 0.01);
        col = fx_soft_shoulder(col + wide * hi * h_tint * (hal_s * mix(1.35, 0.55, highkey)));
    } else if (mode == 20) {
        // Smart Orton Glow: adaptive high-key rolloff prevents washing out bright scenes
        let sc = fx_scene_stats();
        let highkey = smoothstep(0.58, 0.84, sc.x);
        let ort = select(clamp(scale * 0.72, 0.38, 1.0), clamp(fx.c6.y, 0.0, 1.0), has_v2 && fx.c6.y > 0.01);
        let soft = fx_gaussian_13(cuv, res, 8.0 * scale);
        let over = clamp(soft * mix(1.32, 0.84, highkey), vec3<f32>(0.0), vec3<f32>(1.0));
        let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - over);
        col = fx_soft_shoulder(mix(col, screened, ort * mix(0.85, 0.42, highkey)));
    } else if (mode == 21) {
        // Liquid Refraction: animated smooth wave refraction + caustic dispersion
        let amp = select(clamp(scale * 0.65, 0.30, 1.0), clamp(fx.c6.z, 0.0, 1.0), has_v2 && fx.c6.z > 0.01);
        let ph = wt * 1.4 * speed;
        let wx = sin(cuv.y * 14.0 + ph) * cos(cuv.x * 9.0 - ph * 0.7);
        let wy = cos(cuv.x * 13.0 - ph * 0.9) * sin(cuv.y * 10.0 + ph * 0.6);
        let off = vec2<f32>(wx, wy) * (0.028 * amp);
        let r = fx_sample(cuv + off * 1.18).r;
        let g = fx_sample(cuv + off).g;
        let b = fx_sample(cuv + off * 0.82).b;
        col = vec3<f32>(r, g, b);
    } else if (mode == 22) {
        // Kaleidoscope: animated N-fold polar mirror fold
        let segs = select(6.0, clamp(fx.c6.w, 3.0, 16.0), has_v2 && fx.c6.w >= 3.0);
        let aspect = res.x / res.y;
        let p = (cuv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
        let rad = length(p);
        let sector = 6.2831853 / segs;
        var ang = fx_safe_atan2(p.y, p.x) + wt * 0.22 * speed;
        ang = ang - floor(ang / sector) * sector;
        ang = abs(ang - sector * 0.5);
        let kuv = vec2<f32>(0.5, 0.5) + vec2<f32>(cos(ang) * rad / aspect, sin(ang) * rad);
        col = fx_sample_rgb(kuv, chroma);
    } else if (mode == 23) {
        // VHS Tracking: horizontal chroma bleed + animated tracking band + head-switch jitter
        let vhs = select(clamp(scale * 0.78, 0.40, 1.0), clamp(fx.c7.x, 0.0, 1.0), has_v2 && fx.c7.x > 0.01);
        let track_y = fract(wt * 0.18 * speed);
        let band = exp(-abs(cuv.y - track_y) * 26.0);
        let line_n = fx_hash(vec2<f32>(floor(cuv.y * 180.0), 11.1), wt * speed) - 0.5;
        let jitter = (band * 0.032 + step(0.94, cuv.y) * 0.025 + line_n * 0.008) * vhs;
        let vuv = vec2<f32>(clamp(cuv.x + jitter, 0.0, 1.0), cuv.y);
        let bleed = 0.014 * vhs;
        let r = fx_sample(vuv + vec2<f32>(bleed, 0.0)).r;
        let g = fx_sample(vuv).g;
        let b = fx_sample(vuv - vec2<f32>(bleed * 1.2, 0.0)).b;
        let scan = 1.0 - 0.18 * vhs * (0.5 + 0.5 * sin(cuv.y * res.y * 1.5707963));
        let static_band = band * vhs * 0.22 * fx_hash(floor(cuv * res), wt * speed);
        col = fx_soft_shoulder(vec3<f32>(r, g, b) * scan + vec3<f32>(static_band));
    } else if (mode == 25) {
        // Living Scene (Tier 1 5-tap semantic mask + Tier 2 depth_tex hook):
        // 2.5D breathing/parallax (1.012x overscan), laminar cloud/mist curl drift,
        // perspective water ripple, subtle light sweep, and rigid structure protection.
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c13.x, 0.0, 1.0), has_v2 && fx.c13.x > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let sweep_amp = select(0.35, clamp(fx.c15.x, 0.0, 1.0), has_v2 && fx.c15.x > 0.01);
        let depth_str = select(0.65, clamp(fx.c15.y, 0.0, 1.0), has_v2 && fx.c15.y > 0.01);
        let focus_plane = select(0.50, clamp(fx.c15.z, 0.0, 1.0), has_v2 && fx.c15.z > 0.01);
        let depth_mode = select(0.0, clamp(fx.c15.w, 0.0, 1.0), has_v2);

        let sem = fx_semantic_masks(cuv, res, horizon_in);
        let rigid = sem.x;
        let m_sky = sem.y;
        let m_water = sem.z;
        let z_depth = fx_sample_depth_map(cuv, sem.w, depth_mode);
        let horizon = select(0.54, clamp(horizon_in, 0.15, 0.85), horizon_in > 0.05);

        // 1.012x overscan + subtle 2.5D breathing & cursor parallax
        let overscan = 1.012 + 0.0045 * amp * sin(wt * 0.55 * speed);
        let has_mouse = dot(frame.mouse, frame.mouse) > 0.0001;
        let mouse_off = select(vec2<f32>(0.0, 0.0), (frame.mouse - vec2<f32>(0.5, 0.5)) * 1.25, has_mouse);
        let auto_sway = vec2<f32>(sin(wt * 0.36 * speed), cos(wt * 0.27 * speed) * 0.65) * 0.28;
        let parallax = (mouse_off + auto_sway) * ((z_depth - focus_plane) * 0.0105 * depth_str * amp);

        // Laminar cloud/mist curl drift in upper atmospheric zones (rigid structures protected)
        let curl_v = fx_curl2(cuv * vec2<f32>(3.2, 2.2) + vec2<f32>(wt * 0.045 * speed, 0.0));
        let sky_warp = curl_v * (0.0045 * amp * m_sky * (1.0 - rigid * 0.88));

        // Perspective capillary water ripple in lower reflective zones
        let w_eval = fx_living_water_eval(cuv, wt, speed, amp * 0.72, horizon, m_water);
        let fluid_warp = clamp(sky_warp + w_eval.xy, vec2<f32>(-0.008), vec2<f32>(0.008));

        let luv = clamp((cuv - vec2<f32>(0.5)) / overscan + vec2<f32>(0.5) + parallax + fluid_warp, vec2<f32>(0.0), vec2<f32>(1.0));
        var lcol = fx_sample_rgb(luv, chroma);

        // Airy drifting mist veil in sky + subtle water crest glint + slow diagonal light sweep
        let mist_wisp = fx_fbm3(cuv * vec2<f32>(3.6, 2.4) + vec2<f32>(wt * 0.06 * speed, -wt * 0.015 * speed));
        lcol = lcol + vec3<f32>(0.045 * amp * m_sky * smoothstep(0.45, 0.88, mist_wisp));
        lcol = lcol + lcol * (w_eval.z * 0.22);

        let sweep_pos = fract(wt * 0.045 * speed) * 1.9 - 0.45;
        let sweep = exp(-abs((cuv.x * 0.72 + cuv.y * 0.45) - sweep_pos) * 5.2);
        let sweep_lift = sweep * sweep_amp * amp * (0.05 + 0.08 * fx_luma(lcol));
        col = fx_soft_shoulder(lcol + lcol * sweep_lift + vec3<f32>(sweep_lift * 0.25));
    } else if (mode == 26) {
        // Water Flow: perspective capillary water ripple + specular crest shimmer
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c13.y, 0.0, 1.0), has_v2 && fx.c13.y > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let horizon = select(0.54, clamp(horizon_in, 0.15, 0.85), horizon_in > 0.05);
        let sem = fx_semantic_masks(cuv, res, horizon_in);
        let w_mask = clamp(sem.z * 1.20, 0.0, 1.0) * (1.0 - sem.x * 0.84);
        let w_eval = fx_living_water_eval(cuv, wt, speed, amp, horizon, w_mask);
        let wuv = clamp(cuv + w_eval.xy, vec2<f32>(0.0), vec2<f32>(1.0));
        let wcol = fx_sample_rgb(wuv, chroma);
        let crest_col = mix(wcol * 1.25, vec3<f32>(0.96, 0.98, 1.0), 0.38);
        col = fx_soft_shoulder(wcol + crest_col * (w_eval.z * (0.14 + 0.26 * fx_luma(wcol))));
    } else if (mode == 27) {
        // Sunbeams: volumetric diagonal god-rays from bright upper sky + drifting dust motes
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c13.z, 0.0, 1.0), has_v2 && fx.c13.z > 0.01);
        let rays = fx_living_sunbeams_eval(cuv, res, wt, speed, amp);
        col = fx_soft_shoulder(vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - rays));
    } else if (mode == 28) {
        // Breeze: coherent multi-octave organic wind sway protecting rigid architecture (<= 0.006 UV amp)
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c13.w, 0.0, 1.0), has_v2 && fx.c13.w > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let depth_mode = select(0.0, clamp(fx.c15.w, 0.0, 1.0), has_v2);
        let sem = fx_semantic_masks(cuv, res, horizon_in);
        let z_depth = fx_sample_depth_map(cuv, sem.w, depth_mode);
        let c0 = fx_sample(cuv);
        let foliage_cue = smoothstep(-0.04, 0.14, c0.g - max(c0.r * 0.85, c0.b * 0.95));
        let canopy_mask = clamp((0.38 + 0.62 * max(foliage_cue, sem.y)) * (1.0 - sem.x * 0.90), 0.0, 1.0);
        let depth_mod = select(1.0, 1.0 - smoothstep(0.68, 0.96, z_depth) * 0.55, depth_mode >= 0.5);

        let gust_ph = cuv.x * 2.8 - wt * 0.72 * speed + fx_vnoise2(cuv * 2.6 + vec2<f32>(-wt * 0.25 * speed, 0.0)) * 2.2;
        let gust_env = 0.55 + 0.45 * sin(gust_ph);
        let sway_x = (sin(gust_ph * 1.45 + cuv.y * 3.8) * 0.68 + sin(cuv.y * 11.5 - wt * 2.1 * speed + cuv.x * 6.0) * 0.32) * gust_env;
        let sway_y = cos(gust_ph * 1.15 - cuv.x * 4.2) * 0.35 * gust_env;
        let off = clamp(vec2<f32>(sway_x, sway_y) * (0.0055 * amp * canopy_mask * depth_mod), vec2<f32>(-0.006), vec2<f32>(0.006));
        let buv = clamp(cuv + off, vec2<f32>(0.0), vec2<f32>(1.0));
        let bcol = fx_sample_rgb(buv, chroma);
        let dapple = 1.0 + (gust_env - 0.5) * (0.045 * amp * canopy_mask);
        col = fx_soft_shoulder(bcol * dapple);
    } else if (mode == 29) {
        // Particles: 3 depth-layered procedural bokeh/weather particles (auto-adapting to scene palette)
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c14.x, 0.0, 1.0), has_v2 && fx.c14.x > 0.01);
        let kind_in = select(0.0, fx.c14.w, has_v2);
        let parts = fx_living_particles_eval(cuv, res, wt, speed, amp, kind_in, pal_id);
        col = fx_soft_shoulder(vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - parts));
    } else if (mode == 30) {
        // Twinkle: thresholded high-contrast point-light scintillation + 4-point star cross
        let amp = select(clamp(scale * 0.85, 0.35, 1.0), clamp(fx.c14.y, 0.0, 1.0), has_v2 && fx.c14.y > 0.01);
        let tw = fx_living_twinkle_eval(cuv, res, wt, speed, amp);
        col = fx_soft_shoulder(col + tw);
    }

    if (mode != 3 && mode != 4 && mode != 7 && mode != 8 && mode != 9 && mode != 29 && pal_id != 0) {
        col = fx_palette_map(col, pal_id, tint);
    }

    if (bloom > 0.0001) {
        let sc_b = fx_scene_stats();
        let highkey_b = smoothstep(0.62, 0.84, sc_b.x);
        let base_thr = select(0.42, fx.c12.w, has_v2 && fx.c12.w > 0.05);
        let thr = select(base_thr, min(base_thr, 0.24), mode == 18);
        let raw_bloom = col + fx_bloom_tap(suv, res, bloom, thr, sc_b.x);
        col = mix(clamp(raw_bloom, vec3<f32>(0.0), vec3<f32>(1.0)), fx_soft_shoulder(raw_bloom), highkey_b);
    }

    if (crt > 0.0001) {
        let scan = 0.5 + 0.5 * sin(suv.y * res.y * 2.0943951);
        col = col * (1.0 - crt * 0.28 * (1.0 - scan));
        let pxi = u32(floor(clamp(suv.x, 0.0, 1.0) * res.x));
        let pm = pxi - (pxi / 3u) * 3u;
        let pmask = vec3<f32>(
            select(0.96, 1.06, pm == 0u),
            select(0.96, 1.06, pm == 1u),
            select(0.96, 1.06, pm == 2u)
        );
        col = col * mix(vec3<f32>(1.0), pmask, crt * 0.6);
        col = col * clamp(1.0 - crt * 0.5 * r2, 0.0, 1.0);
        col = col * inb;
    }

    if (grain > 0.0001) {
        let gp = floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res);
        let gr = fx_hash(gp, wt) - 0.5;
        col = col + vec3<f32>(gr) * (grain * 0.35);
    }

    if (vignette > 0.0001) {
        let vc = uv - vec2<f32>(0.5, 0.5);
        let vmask = clamp(1.0 - dot(vc, vc) * (1.85 * vignette), 0.15, 1.0);
        col = col * vmask;
    }

    col = (col - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5);
    col = col * tint;
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));

    if (split_on >= 0.5) {
        if (uv.x < split_pos) {
            col = raw_col;
        }
        if (u32(floor(uv.x * res.x)) == u32(floor(clamp(split_pos, 0.0, 0.9999) * res.x))) {
            col = vec3<f32>(1.0, 1.0, 1.0);
        }
    }
    return col;
}

@vertex
fn fx_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fx_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let uv = clamp(pos.xy / res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return vec4<f32>(fx_fs_main(uv), 1.0);
}
"#;

fn assemble_fx_wgsl(with_depth: bool) -> String {
    let depth_hdr = if with_depth {
        FX_DEPTH_HEADER_TIER2
    } else {
        FX_DEPTH_HEADER_TIER1
    };
    let mut out = String::with_capacity(
        FX_WGSL_BINDINGS_BASE.len() + depth_hdr.len() + FX_WGSL_BODY.len() + 640,
    );
    out.push_str("// MIT — Rastra v2.1 Canonical GPU FX Post-Pass (ADR-0010 D4, ADR-0011)\n");
    out.push_str(
        "struct Frame {\n    resolution: vec2<f32>,\n    time: f32,\n    dt: f32,\n    mouse: vec2<f32>,\n    speed: f32,\n    pad: f32,\n};\n\n",
    );
    out.push_str(&emit_fx_params_wgsl_struct());
    out.push_str(FX_WGSL_BINDINGS_BASE);
    out.push_str(depth_hdr);
    out.push_str(FX_WGSL_BODY);
    out
}

/// Return the single canonical Tier-1 WGSL post-pass source covering all active Studio FX (`mode 0..=30`, 1-texture ABI).
pub fn generate_fx_wgsl() -> String {
    assemble_fx_wgsl(false)
}

/// Return the Tier-2 Depth-Enabled WGSL post-pass source binding optional AI R8 depth map at `@binding(4)` (`texture(1)` MSL / `t1` HLSL).
pub fn generate_fx_wgsl_with_depth() -> String {
    assemble_fx_wgsl(true)
}

/// Compile the canonical Tier-1 WGSL FX post-pass via `naga` to Metal Shading Language 2.4 (`fx_vs`/`fx_fs`).
pub fn compile_fx_msl() -> Result<String, ShaderError> {
    let wgsl = generate_fx_wgsl();
    let resources = [
        (
            0,
            0,
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            1,
            msl::BindTarget {
                buffer: Some(1),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            2,
            msl::BindTarget {
                texture: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            3,
            msl::BindTarget {
                sampler: Some(msl::BindSamplerTarget::Resource(0)),
                ..msl::BindTarget::default()
            },
        ),
    ];
    compile_wgsl_to_msl_with_map(&wgsl, &["fx_vs", "fx_fs"], &resources)
}

/// Compile the Tier-2 Depth-Enabled WGSL FX post-pass via `naga` to Metal Shading Language 2.4 (`texture(1)` = `depth_tex`).
pub fn compile_fx_msl_with_depth() -> Result<String, ShaderError> {
    let wgsl = generate_fx_wgsl_with_depth();
    let resources = [
        (
            0,
            0,
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            1,
            msl::BindTarget {
                buffer: Some(1),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            2,
            msl::BindTarget {
                texture: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            3,
            msl::BindTarget {
                sampler: Some(msl::BindSamplerTarget::Resource(0)),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            4,
            msl::BindTarget {
                texture: Some(1),
                ..msl::BindTarget::default()
            },
        ),
    ];
    compile_wgsl_to_msl_with_map(&wgsl, &["fx_vs", "fx_fs"], &resources)
}

/// Compile the canonical Tier-1 WGSL FX post-pass via `naga` to D3D11 HLSL SM 5.0 (`fx_vs`/`fx_fs`).
pub fn compile_fx_hlsl() -> Result<String, ShaderError> {
    let wgsl = generate_fx_wgsl();
    let bindings = [
        (
            0,
            0,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            1,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
        (
            0,
            2,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            3,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
    ];
    compile_wgsl_to_hlsl_with_map(&wgsl, &bindings, false)
}

/// Compile the Tier-2 Depth-Enabled WGSL FX post-pass via `naga` to D3D11 HLSL SM 5.0 (`register(t1)` = `depth_tex`).
pub fn compile_fx_hlsl_with_depth() -> Result<String, ShaderError> {
    let wgsl = generate_fx_wgsl_with_depth();
    let bindings = [
        (
            0,
            0,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            1,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
        (
            0,
            2,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            3,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            4,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
    ];
    compile_wgsl_to_hlsl_with_map(&wgsl, &bindings, false)
}

static CACHED_FX_MSL: OnceLock<String> = OnceLock::new();
static CACHED_FX_HLSL: OnceLock<String> = OnceLock::new();
static CACHED_FX_MSL_DEPTH: OnceLock<String> = OnceLock::new();
static CACHED_FX_HLSL_DEPTH: OnceLock<String> = OnceLock::new();

/// Generate (cached) Metal Shading Language 2.4 post-pass source (`fx_vs`, `fx_fs`) via `naga`.
pub fn generate_fx_msl() -> String {
    CACHED_FX_MSL
        .get_or_init(|| compile_fx_msl().expect("canonical FX WGSL must compile to MSL"))
        .clone()
}

/// Generate (cached) D3D11 HLSL SM 5.0 post-pass source (`fx_vs`, `fx_fs`) via `naga`.
pub fn generate_fx_hlsl() -> String {
    CACHED_FX_HLSL
        .get_or_init(|| compile_fx_hlsl().expect("canonical FX WGSL must compile to HLSL"))
        .clone()
}

/// Generate (cached) Tier-2 Depth-Enabled Metal Shading Language 2.4 post-pass (`texture(1)` = `depth_tex`).
pub fn generate_fx_msl_with_depth() -> String {
    CACHED_FX_MSL_DEPTH
        .get_or_init(|| {
            compile_fx_msl_with_depth().expect("depth-enabled FX WGSL must compile to MSL")
        })
        .clone()
}

/// Generate (cached) Tier-2 Depth-Enabled D3D11 HLSL SM 5.0 post-pass (`register(t1)` = `depth_tex`).
pub fn generate_fx_hlsl_with_depth() -> String {
    CACHED_FX_HLSL_DEPTH
        .get_or_init(|| {
            compile_fx_hlsl_with_depth().expect("depth-enabled FX WGSL must compile to HLSL")
        })
        .clone()
}

/// Generate the FX post-pass shader for the target OS (`true` = Windows HLSL, `false` = macOS MSL).
pub fn generate_fx_shader_for_os(is_windows: bool) -> String {
    if is_windows {
        generate_fx_hlsl()
    } else {
        generate_fx_msl()
    }
}

/// Generate the Tier-2 Depth-Enabled FX post-pass shader for the target OS (`true` = HLSL, `false` = MSL).
pub fn generate_fx_shader_for_os_with_depth(is_windows: bool) -> String {
    if is_windows {
        generate_fx_hlsl_with_depth()
    } else {
        generate_fx_msl_with_depth()
    }
}

/// Compile any standalone modular FX WGSL source (`fx_std + mode + fx_post`) via `naga` to MSL 2.4.
pub fn compile_modular_fx_msl(wgsl: &str) -> Result<String, ShaderError> {
    let resources = [
        (
            0,
            0,
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            1,
            msl::BindTarget {
                buffer: Some(1),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            2,
            msl::BindTarget {
                texture: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            3,
            msl::BindTarget {
                sampler: Some(msl::BindSamplerTarget::Resource(0)),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            4,
            msl::BindTarget {
                texture: Some(1),
                ..msl::BindTarget::default()
            },
        ),
    ];
    compile_wgsl_to_msl_with_map(wgsl, &["fx_vs", "fx_fs"], &resources)
}

/// Compile any standalone modular FX WGSL source (`fx_std + mode + fx_post`) via `naga` to HLSL SM 5.0.
pub fn compile_modular_fx_hlsl(wgsl: &str) -> Result<String, ShaderError> {
    let bindings = [
        (
            0,
            0,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            1,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
        (
            0,
            2,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            3,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            4,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
    ];
    compile_wgsl_to_hlsl_with_map(wgsl, &bindings, false)
}

/// Return WGSL source for `mode`: modular (`fx_std + modes/<slug> + fx_post`) for `mode >= 31`,
/// or the legacy canonical FX post-pass for `mode <= 30`.
pub fn generate_fx_wgsl_for_mode(mode: FxMode) -> String {
    if mode.is_modular() {
        fx_pack::assemble_modular_fx_wgsl(mode.slug())
            .unwrap_or_else(|| panic!("missing modular FX WGSL for {}", mode.slug()))
    } else {
        generate_fx_wgsl()
    }
}

static CACHED_MODULAR_MSL: OnceLock<Mutex<HashMap<FxMode, String>>> = OnceLock::new();
static CACHED_MODULAR_HLSL: OnceLock<Mutex<HashMap<FxMode, String>>> = OnceLock::new();

/// Generate (cached per-mode) Metal Shading Language 2.4 source for `mode`.
pub fn generate_fx_msl_for_mode(mode: FxMode) -> String {
    if !mode.is_modular() {
        return generate_fx_msl();
    }
    let cache = CACHED_MODULAR_MSL.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&mode) {
        return hit.clone();
    }
    let wgsl = generate_fx_wgsl_for_mode(mode);
    let msl = compile_modular_fx_msl(&wgsl)
        .unwrap_or_else(|e| panic!("modular FX WGSL for {} failed MSL compile: {e}", mode.slug()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(mode, msl.clone());
    msl
}

/// Generate (cached per-mode) D3D11 HLSL SM 5.0 source for `mode`.
pub fn generate_fx_hlsl_for_mode(mode: FxMode) -> String {
    if !mode.is_modular() {
        return generate_fx_hlsl();
    }
    let cache = CACHED_MODULAR_HLSL.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&mode) {
        return hit.clone();
    }
    let wgsl = generate_fx_wgsl_for_mode(mode);
    let hlsl = compile_modular_fx_hlsl(&wgsl).unwrap_or_else(|e| {
        panic!("modular FX WGSL for {} failed HLSL compile: {e}", mode.slug())
    });
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(mode, hlsl.clone());
    hlsl
}

/// Generate the FX post-pass shader for `mode`, target OS, and depth tier.
pub fn generate_fx_shader_for_mode(mode: FxMode, is_windows: bool, with_depth: bool) -> String {
    if mode.is_modular() {
        if is_windows {
            generate_fx_hlsl_for_mode(mode)
        } else {
            generate_fx_msl_for_mode(mode)
        }
    } else if with_depth {
        generate_fx_shader_for_os_with_depth(is_windows)
    } else {
        generate_fx_shader_for_os(is_windows)
    }
}

/// Compatibility binding-slot verifier kept solely for existing gallery QA tests.
/// All production FX execution uses the universal two-pass `generate_fx_wgsl` pipeline.
pub fn compile_fused_shader_fx(source_wgsl: &str) -> Result<(String, String), ShaderError> {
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
    let mut wgsl = String::with_capacity(prefix.len() + 512);
    wgsl.push_str(prefix);
    wgsl.push('\n');
    wgsl.push_str(&emit_fx_params_wgsl_struct());
    wgsl.push_str(
        "@group(0) @binding(2) var<uniform> fx_params: FxParams;\n\
         @fragment fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {\n\
         let uv = pos.xy / max(frame.resolution, vec2<f32>(1.0, 1.0));\n\
         let t = frame.time * max(params.speed, 0.0) + frame.seed;\n\
         return vec4<f32>(shade(uv, t) + vec3<f32>(fx_params.c0.x * 0.0), 1.0);\n\
         }\n",
    );
    let msl_bindings = [
        (
            0,
            0,
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            1,
            msl::BindTarget {
                buffer: Some(1),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            2,
            msl::BindTarget {
                buffer: Some(2),
                ..msl::BindTarget::default()
            },
        ),
    ];
    let hlsl_bindings = [
        (
            0,
            0,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            1,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
        (
            0,
            2,
            hlsl::BindTarget {
                space: 0,
                register: 2,
                binding_array_size: None,
            },
        ),
    ];
    let msl = compile_wgsl_to_msl_with_map(&wgsl, &["shader_vs", "shader_fs"], &msl_bindings)?;
    let hlsl = compile_wgsl_to_hlsl_with_map(&wgsl, &hlsl_bindings, true)?;
    Ok((msl, hlsl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fx_params_default_matches_256_byte_layout_and_v1_prefix() {
        let b = pack_fx_params(&FxConfig::default());
        assert_eq!(b.len(), FX_PARAMS_BYTES);
        assert_eq!(FX_PARAMS_BYTES, 256);
        assert_eq!(FX_FRAME_BYTES, 32);
        let expected_v1_prefix: [u8; 64] = [
            0, 0, 0, 0, 0, 0, 128, 66, 0, 0, 64, 63, 0, 0, 128, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 63, 154, 153, 89, 63, 0, 0, 128, 63, 0, 0, 128,
            63, 0, 0, 128, 63, 0, 0, 128, 63, 0, 0, 0, 0,
        ];
        assert_eq!(&b[..64], expected_v1_prefix.as_slice());
        assert_eq!(
            pack_fx_params_compat_v2(&FxConfig::default()),
            expected_v1_prefix.to_vec()
        );
    }

    #[test]
    fn fx_params_bloom_and_glitch_pack_losslessly() {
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
        // Full float precision also stored in c4.x / c4.y.
        assert_eq!(f32::from_le_bytes(b[64..68].try_into().unwrap()), 0.5);
        assert_eq!(f32::from_le_bytes(b[68..72].try_into().unwrap()), 0.25);
    }

    #[test]
    fn fx_modes_and_palettes_roundtrip_all_variants() {
        assert_eq!(FxMode::ALL.len(), 99);
        assert_eq!(FxMode::MODULAR_MODES.len(), 69);
        assert_eq!(
            FxMode::ALL.iter().filter(|m| **m != FxMode::None).count(),
            98
        );
        assert_eq!(FxPalette::ALL.len(), 7);
        for m in FxMode::ALL {
            assert_eq!(FxMode::from_code(m.code()), m);
            assert_eq!(FxMode::from_label(m.as_str()), m);
            assert_eq!(FxMode::from_name(m.slug()), Some(m));
        }
        // Tombstoned CMYK routes cleanly to Halftone across code, label, and JSON.
        assert_eq!(FxMode::from_code(6), FxMode::Halftone);
        assert_eq!(FxMode::from_label("cmyk"), FxMode::Halftone);
        assert_eq!(FxMode::from_label("halftone_cmyk"), FxMode::Halftone);
        let cmyk_json = fx_config_from_json("{\"mode\":\"halftone_cmyk\"}").unwrap();
        assert_eq!(cmyk_json.mode, FxMode::Halftone);
        assert_eq!(FxConfigV2::default().matrix_color, [0.0, 0.0, 0.0]);
        for (i, p) in FxPalette::ALL.iter().enumerate() {
            assert_eq!(p.code(), i as i32);
            assert_eq!(FxPalette::from_label(p.as_str()), *p);
        }
    }

    #[test]
    fn fx_is_active_and_animated_cover_all_stages() {
        assert!(!fx_is_active(&FxConfig::default()));
        assert!(!is_animated(&FxConfig::default()));
        assert!(!is_animated(&FxConfig {
            mode: FxMode::Ascii,
            ..FxConfig::default()
        }));
        assert!(!is_animated(&FxConfig {
            mode: FxMode::GaussianBlur,
            ..FxConfig::default()
        }));
        assert!(!is_animated(&FxConfig {
            mode: FxMode::Bloom,
            ..FxConfig::default()
        }));
        for m in [
            FxMode::MatrixRain,
            FxMode::LiquidRefraction,
            FxMode::Kaleidoscope,
            FxMode::Vhs,
            FxMode::Glitch,
            FxMode::LivingScene,
            FxMode::WaterFlow,
            FxMode::Sunbeams,
            FxMode::Breeze,
            FxMode::Particles,
            FxMode::Twinkle,
        ] {
            let cfg = FxConfig {
                mode: m,
                ..FxConfig::default()
            };
            assert!(is_animated(&cfg), "expected is_animated true for {m:?}");
            assert!(
                is_animated_v2(&FxConfigV2::from(&cfg)),
                "expected is_animated_v2 true for {m:?}"
            );
            assert!(
                fx_v2_is_active(&FxConfigV2::from(&cfg)),
                "expected fx_v2_is_active true for {m:?}"
            );
        }
        assert!(is_animated(&FxConfig {
            grain: 0.2,
            ..FxConfig::default()
        }));
        assert!(is_animated(&FxConfig {
            glitch: 0.2,
            ..FxConfig::default()
        }));
    }

    #[test]
    fn fx_config_json_backwards_compatible_with_v1() {
        assert!(fx_config_from_json("{\"split_enabled\":\"true\"}").is_err());
        let legacy = fx_config_from_json("{\"mode\":\"ascii\",\"split_enabled\":false}").unwrap();
        assert_eq!(legacy.mode, FxMode::Ascii);
        assert_eq!(legacy.bloom, 0.0);
        assert!(!legacy.split_enabled);

        let v2 = fx_config_from_json("{\"mode\":\"matrix_rain\",\"palette\":\"pico-8\"}").unwrap();
        assert_eq!(v2.mode, FxMode::MatrixRain);
        assert_eq!(v2.palette, FxPalette::Pico8);
    }

    #[test]
    fn fx_params_from_bytes_rejects_non_finite_values() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for offset in [0, 60, 64, 128, 252] {
                let mut bytes = [0u8; FX_PARAMS_BYTES];
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
                assert!(FxParams::from_bytes(&bytes).is_none());
            }
        }
        assert!(FxParams::from_bytes(&[0u8; FX_PARAMS_V1_BYTES]).is_some());
    }

    #[test]
    fn pixel_art_and_tilt_shift_64b_256b_parity() {
        for mode in [FxMode::PixelArt, FxMode::TiltShift] {
            let cfg = FxConfig {
                mode,
                ..FxConfig::default()
            };
            let full = FxParams::from_bytes(&pack_fx_params(&cfg)).expect("256B");
            let compat = FxParams::from_bytes(&pack_fx_params_compat_v2(&cfg)).expect("64B");
            assert_eq!(full.c0, compat.c0);
            assert_eq!(full.c1, compat.c1);
            assert_eq!(full.c2, compat.c2);
            assert_eq!(full.c3, compat.c3);
        }
        let pixel = FxParams::from_config(&FxConfig {
            mode: FxMode::PixelArt,
            ..FxConfig::default()
        });
        assert_eq!(pixel.c8[1], 0.0);
        let tilt = FxParams::from_config(&FxConfig {
            mode: FxMode::TiltShift,
            ..FxConfig::default()
        });
        assert_eq!(tilt.c9[3], 0.18);
        assert!(generate_fx_wgsl().contains("select(0.18, clamp(fx.c9.w"));
    }

    #[test]
    fn fx_hash21_stays_non_degenerate_at_large_coordinates() {
        fn hash21(px: f32, py: f32) -> f32 {
            let x = px - (px / 289.0).floor() * 289.0;
            let y = py - (py / 289.0).floor() * 289.0;
            let qx = (x * 123.34).fract();
            let qy = (y * 456.21).fract();
            let dot = qx * (qx + 45.32) + qy * (qy + 45.32);
            ((qx + dot) * (qy + dot)).fract()
        }
        for wt in [100_000.0, 800.0, 1023.0] {
            let values: std::collections::BTreeSet<u32> = (0..20)
                .map(|i| (hash21(i as f32 * 0.73, -wt * 4.0 - i as f32) * 1000.0) as u32)
                .collect();
            assert!(values.len() >= 18, "hash collapsed at wt={wt}: {values:?}");
        }
        assert!(generate_fx_wgsl().contains("let pm = p - floor(p / 289.0) * 289.0;"));
    }

    #[test]
    fn naga_compiles_canonical_fx_wgsl_to_msl_and_hlsl() {
        let msl = generate_fx_msl();
        let hlsl = generate_fx_hlsl();
        assert!(msl.contains("fx_vs") && msl.contains("fx_fs") && msl.contains("fx_fs_main"));
        assert!(msl.contains("buffer(0)") && msl.contains("buffer(1)"));
        assert!(msl.contains("texture(0)") && msl.contains("sampler(0)"));
        assert!(hlsl.contains("fx_vs") && hlsl.contains("fx_fs"));
        assert!(hlsl.contains("register(b0)") && hlsl.contains("register(b1)"));
        assert!(hlsl.contains("register(t0)") && hlsl.contains("register(s0)"));
        assert_eq!(generate_fx_shader_for_os(false), msl);
        assert_eq!(generate_fx_shader_for_os(true), hlsl);
    }

    #[test]
    fn pack_fx_params_compat_v2_nudges_only_standalone_bloom_glitch_split() {
        let base = FxConfig::default();
        assert_eq!(pack_fx_params_compat_v2(&base).len(), 64);
        assert_eq!(pack_fx_params_compat_v2(&base), pack_fx_params(&base)[..64]);
        let bloom_only = FxConfig {
            bloom: 0.5,
            ..FxConfig::default()
        };
        let p = pack_fx_params_compat_v2(&bloom_only);
        let contrast = f32::from_le_bytes(p[44..48].try_into().unwrap());
        assert!((contrast - 1.0002).abs() < 1e-6);
    }
}
