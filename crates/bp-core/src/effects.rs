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

    /// All 29 active legacy WGSL modes (`1..=5`, `7..=30`; code `6` tombstoned to `Halftone`).
    pub const LEGACY_MODES: [Self; 29] = [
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

impl FxConfigV2 {
    /// Effective primary mode after applying the legacy `None + matrix_rain -> MatrixRain` rule.
    pub const fn effective_mode(&self) -> FxMode {
        if self.matrix_rain && matches!(self.base.mode, FxMode::None) {
            FxMode::MatrixRain
        } else {
            self.base.mode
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
        let eff_mode = v2.effective_mode();
        let raw_motion = clamp_nan_lo(v2.motion, 0.0, 1.0);
        let is_mod = eff_mode.is_modular();
        // Legacy & LIVE naturally animated modes (`9, 21..=30`) have no Studio MOTION slider and
        // `is_animated_v2` returns `true` unconditionally; avoid freezing them at `t = 0` when UI leaves `motion = 0.0`.
        let motion = if !is_mod && eff_mode.is_naturally_animated() && raw_motion <= 0.0001 {
            eff_mode.default_motion()
        } else {
            raw_motion
        };
        let param_a = clamp_nan_def(v2.param_a, 0.5, 0.0, 1.0);
        let param_b = clamp_nan_def(v2.param_b, 0.5, 0.0, 1.0);
        let param_c = clamp_nan_def(v2.param_c, 0.5, 0.0, 1.0);
        let pack_studio_params = is_mod || (eff_mode != FxMode::None && eff_mode.code() <= 24);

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
                if pack_studio_params {
                    param_a
                } else {
                    clamp_nan_lo(v2.living_particle_kind, 0.0, 4.0)
                },
            ],
            c15: [
                if pack_studio_params {
                    param_b
                } else {
                    clamp_nan_lo(v2.living_light_sweep, 0.0, 1.0)
                },
                if pack_studio_params {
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
fn fx_res() -> vec2<f32> {
    return max(frame.resolution, vec2<f32>(1.0, 1.0));
}

fn fx_px_scale() -> f32 {
    let r = fx_res();
    return clamp(min(r.x, r.y) / 1080.0, 0.5, 4.0);
}

fn fx_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn fx_sstep(lo: f32, hi: f32, x: f32) -> f32 {
    let a = min(lo, hi);
    let b = max(lo, hi);
    let span = max(b - a, 1e-6);
    let t = clamp((x - a) / span, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn fx_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    return clamp(
        vec2<f32>(1.0) - abs(fract(uv * 0.5) * 2.0 - vec2<f32>(1.0)),
        vec2<f32>(0.0),
        vec2<f32>(1.0)
    );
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

fn fx_ign(px: vec2<f32>) -> f32 {
    let f = floor(px);
    return fract(52.9829189 * fract(dot(f, vec2<f32>(0.06711056, 0.00583715))));
}

fn fx_dither_tri(px: vec2<f32>) -> f32 {
    let n1 = fx_ign(px);
    let n2 = fx_ign(px + vec2<f32>(17.0, 31.0));
    return (n1 - n2) * (1.0 / 255.0);
}

fn fx_hash(p: vec2<f32>, t: f32) -> f32 {
    let wt = fx_wrap_time(t);
    let tick = floor(wt * 24.0);
    return fx_hash21(p + vec2<f32>(tick * 19.37, tick * 41.13));
}

fn fx_safe_atan2(y: f32, x: f32) -> f32 {
    return select(atan2(y, x), 0.0, x * x + y * y < 1e-12);
}

fn fx_dark_guard(luma: f32) -> f32 {
    return fx_sstep(0.014, 0.082, clamp(luma, 0.0, 1.0));
}

fn fx_sample(uv: vec2<f32>) -> vec3<f32> {
    let cuv = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return textureSampleLevel(source_tex, source_samp, cuv, 0.0).rgb;
}

// 5-tap Catmull-Rom bicubic sampler using hardware bilinear fetches (eliminates sub-pixel warp blur).
fn fx_sample_bicubic(uv: vec2<f32>) -> vec3<f32> {
    let res = fx_res();
    let inv_res = vec2<f32>(1.0, 1.0) / res;
    let sp = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * res;
    let tc = floor(sp - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sp - tc;
    let f2 = f * f;
    let f3 = f2 * f;

    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + vec2<f32>(1.0, 1.0);
    let w3 = 0.5 * (f3 - f2);
    let w2 = vec2<f32>(1.0, 1.0) - w0 - w1 - w3;

    let w12 = w1 + w2;
    let tc0 = (tc - vec2<f32>(1.0, 1.0)) * inv_res;
    let tc12 = (tc + w2 / max(w12, vec2<f32>(1e-5, 1e-5))) * inv_res;
    let tc3 = (tc + vec2<f32>(2.0, 2.0)) * inv_res;

    let c_t = fx_sample(vec2<f32>(tc12.x, tc0.y));
    let c_l = fx_sample(vec2<f32>(tc0.x, tc12.y));
    let c_c = fx_sample(vec2<f32>(tc12.x, tc12.y));
    let c_r = fx_sample(vec2<f32>(tc3.x, tc12.y));
    let c_b = fx_sample(vec2<f32>(tc12.x, tc3.y));

    let wt_t = w12.x * w0.y;
    let wt_l = w0.x * w12.y;
    let wt_c = w12.x * w12.y;
    let wt_r = w3.x * w12.y;
    let wt_b = w12.x * w3.y;
    let wsum = max(wt_t + wt_l + wt_c + wt_r + wt_b, 1e-5);
    let rgb = (c_t * wt_t + c_l * wt_l + c_c * wt_c + c_r * wt_r + c_b * wt_b) / wsum;
    // Mild Catmull-Rom anti-blur clarity boost using already-fetched 4 cardinal neighbors (0 extra taps!).
    let nb_avg = (c_t + c_l + c_r + c_b) * 0.25;
    let crisp = rgb + (rgb - nb_avg) * 0.22;
    return clamp(crisp, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_sample_bicubic_rgb(uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    var out = fx_sample_bicubic(uv);
    if (chroma > 0.0001) {
        let off = (uv - vec2<f32>(0.5, 0.5)) * (0.022 * chroma);
        out = vec3<f32>(
            fx_sample(uv + off).r,
            out.g,
            fx_sample(uv - off).b
        );
    }
    return out;
}

// 4-tap highlight-preserving cell sampler (prevents 1px stars/neon windows from vanishing in dark mosaic/LED cells).
fn fx_sample_peak_cell(center_uv: vec2<f32>, cell_uv: vec2<f32>) -> vec3<f32> {
    let q = cell_uv * 0.28;
    let c0 = fx_sample(center_uv + vec2<f32>(-q.x, -q.y));
    let c1 = fx_sample(center_uv + vec2<f32>(q.x, -q.y));
    let c2 = fx_sample(center_uv + vec2<f32>(-q.x, q.y));
    let c3 = fx_sample(center_uv + vec2<f32>(q.x, q.y));
    let avg = (c0 + c1 + c2 + c3) * 0.25;
    let peak = max(max(c0, c1), max(c2, c3));
    let peak_l = fx_luma(peak);
    let avg_l = fx_luma(avg);
    let dark_boost = (1.0 - fx_sstep(0.18, 0.58, avg_l)) * fx_sstep(0.06, 0.30, peak_l - avg_l);
    return clamp(mix(avg, peak, clamp(0.18 + 0.62 * dark_boost, 0.0, 0.80)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_sample_rgb(uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    var out = fx_sample(uv);
    if (chroma > 0.0001) {
        let off = (uv - vec2<f32>(0.5, 0.5)) * (0.025 * chroma);
        out = vec3<f32>(
            fx_sample(uv + off).r,
            out.g,
            fx_sample(uv - off).b
        );
    }
    return out;
}

fn fx_cbrt_safe(x: f32) -> f32 {
    return exp2(log2(max(x, 1e-6)) * 0.33333334);
}

fn fx_srgb_to_oklab(c_in: vec3<f32>) -> vec3<f32> {
    let c = clamp(c_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let l_ = fx_cbrt_safe(l);
    let m_ = fx_cbrt_safe(m);
    let s_ = fx_cbrt_safe(s);
    return vec3<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    );
}

fn fx_oklab_to_srgb(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return clamp(
        vec3<f32>(
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
}

fn fx_mix_oklab(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return fx_oklab_to_srgb(mix(fx_srgb_to_oklab(a), fx_srgb_to_oklab(b), clamp(t, 0.0, 1.0)));
}

fn fx_adaptive_exposure(rgb: vec3<f32>, local_mean_luma: f32) -> vec3<f32> {
    let c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let m = clamp(local_mean_luma, 0.0, 1.0);
    let pk = max(c.r, max(c.g, c.b));
    let dg = fx_dark_guard(max(fx_luma(c), pk * 0.78));
    let lift = 0.40 * dg * (1.0 - fx_sstep(0.06, 0.44, m));
    let reserve = 0.04 * fx_sstep(0.62, 0.94, m);
    return clamp(c * ((1.0 + lift * (1.0 - pk)) * (1.0 - reserve)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_bright_pass(c: vec3<f32>, t: f32) -> vec3<f32> {
    let k = max(fx_luma(c), 0.72 * max(c.r, max(c.g, c.b)));
    return c * fx_sstep(t - 0.09, t + 0.09, k);
}

fn fx_local_bloom(uv: vec2<f32>, radius_px: f32, threshold: f32) -> vec3<f32> {
    let d = vec2<f32>(clamp(radius_px, 0.5, 12.0) * fx_px_scale()) / fx_res();
    let a = vec2<f32>(d.x, -d.y);
    let t = clamp(threshold, 0.12, 0.91);
    let mid = fx_bright_pass(fx_sample(uv), t);
    let q = fx_bright_pass(fx_sample(uv + d), t)
          + fx_bright_pass(fx_sample(uv - d), t)
          + fx_bright_pass(fx_sample(uv + a), t)
          + fx_bright_pass(fx_sample(uv - a), t);
    return mid * 0.36 + q * 0.16;
}

fn fx_overlay_composite(
    src_rgb: vec3<f32>,
    glyph_mask: f32,
    glyph_rgb: vec3<f32>,
    glow_rgb: vec3<f32>,
    bg_keep: f32
) -> vec3<f32> {
    let b = clamp(src_rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * clamp(bg_keep, 0.0, 1.0);
    let m = clamp(glyph_mask, 0.0, 1.0);
    let ink = clamp(glyph_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let light = b + (vec3<f32>(1.0) - b) * ink;
    let neg = fx_sstep(0.48, 0.76, fx_luma(b)) *
              (1.0 - fx_sstep(0.16, 0.45, fx_luma(ink)));
    let core = mix(b, mix(light, ink, neg), m);
    let g = clamp(glow_rgb, vec3<f32>(0.0), vec3<f32>(0.65));
    return clamp(core + (vec3<f32>(1.0) - core) * g * (1.0 - 0.85 * m), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_paper_substrate(uv: vec2<f32>, paper_rgb: vec3<f32>, grain_amt: f32) -> vec3<f32> {
    let p = floor(uv * fx_res());
    let tooth = fx_ign(p) - fx_ign(p + vec2<f32>(17.0, 31.0));
    let fiber = fx_hash21(floor(p / vec2<f32>(5.0, 2.0))) - 0.5;
    let v = (0.055 * tooth + 0.032 * fiber) * clamp(grain_amt, 0.0, 1.0);
    return clamp(paper_rgb + vec3<f32>(v), vec3<f32>(0.0), vec3<f32>(1.0));
}

// 4-tap diagonal local exposure/edge probe around an already-sampled center color c0.
// Returns vec3(mean_luma, edge_mag, local_contrast).
fn fx_probe4_stats(uv: vec2<f32>, step_uv: vec2<f32>, c0: vec3<f32>) -> vec3<f32> {
    let l0 = clamp(fx_luma(c0), 0.0, 1.0);
    let ltl = clamp(fx_luma(fx_sample(uv + vec2<f32>(-step_uv.x, -step_uv.y))), 0.0, 1.0);
    let ltr = clamp(fx_luma(fx_sample(uv + vec2<f32>(step_uv.x, -step_uv.y))), 0.0, 1.0);
    let lbl = clamp(fx_luma(fx_sample(uv + vec2<f32>(-step_uv.x, step_uv.y))), 0.0, 1.0);
    let lbr = clamp(fx_luma(fx_sample(uv + vec2<f32>(step_uv.x, step_uv.y))), 0.0, 1.0);
    let mean_l = l0 * 0.36 + (ltl + ltr + lbl + lbr) * 0.16;
    let gx = (ltr + lbr) - (ltl + lbl);
    let gy = (lbl + lbr) - (ltl + ltr);
    let edge = clamp(sqrt(gx * gx + gy * gy) * 0.70710678, 0.0, 1.0);
    let l_min = min(l0, min(min(ltl, ltr), min(lbl, lbr)));
    let l_max = max(l0, max(max(ltl, ltr), max(lbl, lbr)));
    return vec3<f32>(mean_l, edge, l_max - l_min);
}

fn fx_glyph_pack(id: u32) -> vec2<u32> {
    let k = min(id, 9u);
    var lo = 0x237ade2eu;
    switch k {
        case 0u, 1u: { lo = 0u; }
        case 2u: { lo = 0x08001000u; }
        case 3u: { lo = 0x00070000u; }
        case 4u: { lo = 0x00e03800u; }
        case 5u: { lo = 0x084f9080u; }
        case 6u: { lo = 0x09575480u; }
        case 7u: { lo = 0x15f57d40u; }
        case 8u: { lo = 0x22821051u; }
        default: { lo = 0x237ade2eu; }
    }
    let hi = select(select(0u, 4u, k == 1u), 14u, k >= 9u);
    return vec2<u32>(lo, hi);
}

fn fx_unpack_row(g: vec2<u32>, row: u32) -> u32 {
    let r = min(row, 6u);
    return select((g.x >> (5u * r)) & 31u, g.y, r == 6u);
}

fn fx_glyph_row(idx: u32) -> u32 {
    let i = min(idx, 69u);
    return fx_unpack_row(fx_glyph_pack(i / 7u), i % 7u);
}

// Pixel-aligned 5x7 glyph coverage (x) and tight analytic halo (y) preserving open counters.
fn fx_ascii_glyph_aa(l: vec2<f32>, gi: i32, cell_px: f32) -> vec2<f32> {
    let bx = (l.x - 0.14) / 0.72 * 5.0;
    let by = (l.y - 0.11) / 0.78 * 7.0;
    let ix = i32(floor(bx));
    let iy = i32(floor(by));
    let fx_u = bx - floor(bx) - 0.5;
    let fy_u = by - floor(by) - 0.5;
    let bit_px = max(cell_px * 0.125, 1.0);
    let aa_b = clamp(0.45 / bit_px, 0.04, 0.28);

    var cov = 0.0;
    var min_d2 = 9.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        let ry = iy + dy;
        if (ry < 0 || ry > 6) { continue; }
        let row = fx_glyph_row(u32(gi * 7 + ry));
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let rx = ix + dx;
            if (rx < 0 || rx > 4) { continue; }
            let on = (row >> u32(4 - rx)) & 1u;
            if (on != 0u) {
                let cx = f32(dx) - fx_u;
                let cy = f32(dy) - fy_u;
                let qx = max(abs(cx) - 0.44, 0.0);
                let qy = max(abs(cy) - 0.44, 0.0);
                let d2 = qx * qx + qy * qy;
                min_d2 = min(min_d2, d2);
                if (dx == 0 && dy == 0) {
                    let sd = max(abs(fx_u) - 0.46, abs(fy_u) - 0.46);
                    cov = 1.0 - fx_sstep(-aa_b, aa_b, sd);
                }
            }
        }
    }
    let halo = (1.0 / (1.0 + 3.2 * min_d2 * bit_px * bit_px * 0.25)) * (1.0 - cov)
        * (1.0 - fx_sstep(0.6, 2.2, sqrt(min_d2)));
    return vec2<f32>(cov, halo);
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
    return 1.0 - fx_sstep(stroke - aa, stroke + aa, d);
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
    let auto_hue = mix(neutral_pearl, mix(vivid, vec3<f32>(1.0), 0.16), fx_sstep(0.05, 0.24, chroma_span));
    if (pal_id != 0) {
        return mix(fx_palette_map(auto_hue, pal_id, tint), vec3<f32>(1.0), 0.12);
    }
    if (has_explicit) {
        return explicit_c;
    }
    return auto_hue;
}

fn fx_bayer_pair(x: u32, y: u32) -> u32 {
    return (((x ^ y) & 1u) << 1u) | (y & 1u);
}

fn fx_bayer8(idx: u32) -> u32 {
    let i = min(idx, 63u);
    let x = i & 7u;
    let y = i >> 3u;
    return (fx_bayer_pair(x, y) << 4u)
        | (fx_bayer_pair(x >> 1u, y >> 1u) << 2u)
        | fx_bayer_pair(x >> 2u, y >> 2u);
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
    // Exact inverse-CDF transform from triangular sum to uniform [0, 1] PDF (zero dark-sky brightening).
    let u = clamp((ig + (1.0 - ig2)) * 0.5, 0.0, 1.0);
    return clamp(select(1.0 - 2.0 * (1.0 - u) * (1.0 - u), 2.0 * u * u, u < 0.5), 0.0, 1.0);
}

fn fx_pal_step(c: vec3<f32>, rgb24: u32, best: vec4<f32>) -> vec4<f32> {
    let cand = vec3<f32>(
        f32((rgb24 >> 16u) & 255u),
        f32((rgb24 >> 8u) & 255u),
        f32(rgb24 & 255u)
    ) * (1.0 / 255.0);
    let d = c - cand;
    let dd = dot(d, d);
    return select(best, vec4<f32>(cand, dd), dd < best.w);
}

fn fx_pal4(c: vec3<f32>, k0: u32, k1: u32, k2: u32, k3: u32, best: vec4<f32>) -> vec4<f32> {
    var b = fx_pal_step(c, k0, best);
    b = fx_pal_step(c, k1, b);
    b = fx_pal_step(c, k2, b);
    return fx_pal_step(c, k3, b);
}

fn fx_palette_map(c: vec3<f32>, pal_id: i32, tint: vec3<f32>) -> vec3<f32> {
    var out = c;
    let init = vec4<f32>(0.0, 0.0, 0.0, 1.0e9);
    if (pal_id == 1) {
        out = select(vec3<f32>(0.0), vec3<f32>(1.0), fx_luma(c) > 0.5);
    } else if (pal_id == 2) {
        out = fx_pal4(c, 0x0f380fu, 0x306230u, 0x8bac0fu, 0x9bbc0fu, init).xyz;
    } else if (pal_id == 3) {
        out = fx_pal4(c, 0x000000u, 0x55ffffu, 0xff55ffu, 0xffffffu, init).xyz;
    } else if (pal_id == 4) {
        var b = fx_pal4(c, 0x000000u, 0x1d2b53u, 0x7e2553u, 0x008751u, init);
        b = fx_pal4(c, 0xab5236u, 0x5f574fu, 0xc2c3c7u, 0xfff1e8u, b);
        b = fx_pal4(c, 0xff004du, 0xffa300u, 0xffec27u, 0x00e436u, b);
        b = fx_pal4(c, 0x29adffu, 0x83769cu, 0xff77a8u, 0xffccaau, b);
        out = b.xyz;
    } else if (pal_id == 5) {
        var b = fx_pal4(c, 0x000000u, 0xffffffu, 0x880000u, 0xaaffeeu, init);
        b = fx_pal4(c, 0xcc44ccu, 0x00cc55u, 0x0000aau, 0xeeee77u, b);
        b = fx_pal4(c, 0xdd8855u, 0x664400u, 0xff7777u, 0x333333u, b);
        b = fx_pal4(c, 0x777777u, 0xaaff66u, 0x0088ffu, 0xbbbbbbu, b);
        out = b.xyz;
    } else if (pal_id == 6) {
        let lum = clamp(fx_luma(c), 0.0, 1.0);
        let s0 = tint * 0.14;
        let s1 = tint * 0.78;
        let s2 = clamp(mix(tint, vec3<f32>(1.0), 0.72), vec3<f32>(0.0), vec3<f32>(1.0));
        out = select(mix(s1, s2, (lum - 0.5) * 2.0), mix(s0, s1, lum * 2.0), lum < 0.5);
    }
    return out;
}

// 9-tap IGN-jittered dual-ring isotropic Gaussian blur (<= 10 taps, zero ringing, optional bokeh highlight energy).
fn fx_gaussian_9(uv: vec2<f32>, res: vec2<f32>, radius_px: f32, bokeh_boost: f32) -> vec3<f32> {
    let r_uv = vec2<f32>(radius_px * fx_px_scale(), radius_px * fx_px_scale()) / res;
    let ang = fx_ign(floor(uv * res)) * 6.2831853;
    let ca = cos(ang);
    let sa = sin(ang);
    let c0 = fx_sample(uv);
    var acc = c0 * 0.20;
    var wsum = 0.20;
    let kb = clamp(bokeh_boost, 0.0, 1.0) * 1.45;

    // Inner 4-tap rotated ring (0.58 * radius)
    let r1 = r_uv * 0.58;
    let v1a = vec2<f32>(ca, sa) * r1;
    let v1b = vec2<f32>(-sa, ca) * r1;
    let s0 = fx_sample(fx_mirror_uv(uv + v1a));
    let s1 = fx_sample(fx_mirror_uv(uv - v1a));
    let s2 = fx_sample(fx_mirror_uv(uv + v1b));
    let s3 = fx_sample(fx_mirror_uv(uv - v1b));
    let w0 = 0.13 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(s0)));
    let w1 = 0.13 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(s1)));
    let w2 = 0.13 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(s2)));
    let w3 = 0.13 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(s3)));
    acc = acc + s0 * w0 + s1 * w1 + s2 * w2 + s3 * w3;
    wsum = wsum + w0 + w1 + w2 + w3;

    // Outer 4-tap 45-degree offset ring (1.28 * radius)
    let ang2 = ang + 0.78539816;
    let ca2 = cos(ang2);
    let sa2 = sin(ang2);
    let r2 = r_uv * 1.28;
    let v2a = vec2<f32>(ca2, sa2) * r2;
    let v2b = vec2<f32>(-sa2, ca2) * r2;
    let t0 = fx_sample(fx_mirror_uv(uv + v2a));
    let t1 = fx_sample(fx_mirror_uv(uv - v2a));
    let t2 = fx_sample(fx_mirror_uv(uv + v2b));
    let t3 = fx_sample(fx_mirror_uv(uv - v2b));
    let u0 = 0.07 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(t0)));
    let u1 = 0.07 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(t1)));
    let u2 = 0.07 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(t2)));
    let u3 = 0.07 * (1.0 + kb * fx_sstep(0.58, 0.95, fx_luma(t3)));
    acc = acc + t0 * u0 + t1 * u1 + t2 * u2 + t3 * u3;
    wsum = wsum + u0 + u1 + u2 + u3;

    let out = acc / max(wsum, 1e-5);
    let out_l = fx_luma(out);
    let hi_c = fx_sstep(0.45, 0.90, max(out.r, max(out.g, out.b)));
    return clamp(mix(vec3<f32>(out_l), out, 1.0 + 0.08 * hi_c), vec3<f32>(0.0), vec3<f32>(1.0));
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

// Shared 5-tap adaptive dithering for Bayer (3) and Blue-Noise (7):
// centered rank thresholds, clean deep shadows (no muddy grey floor), crisp vivid bands.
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
    let pxs = fx_px_scale();
    let probe = fx_probe4_stats(cuv, vec2<f32>(3.0 * pxs) / res, src);
    let exposed = fx_adaptive_exposure(src, probe.x);
    let lum = clamp(fx_luma(exposed), 0.0, 1.0);
    let eff_levels = max(levels, 3.0);
    var out = vec3<f32>(0.0, 0.0, 0.0);
    if (pal_id == 0) {
        let v = sqrt(lum);
        let scaled = v * eff_levels;
        let q_lo = floor(scaled) / eff_levels;
        let q_hi = min(q_lo + 1.0 / eff_levels, 1.0);
        let q_p = select(q_lo, q_hi, fract(scaled) > clamp(thr, 0.001, 0.999));
        // Preserve pure black sky while protecting dim non-black detail from black crush.
        let dg = fx_dark_guard(lum);
        let qv = clamp(max(q_p * q_p, min(lum * 0.55, 0.022) * dg), 0.0, 0.985);
        let chroma_c = mix(vec3<f32>(lum), exposed, 1.15);
        let c_lum = max(fx_luma(chroma_c), 0.024);
        let tinted = clamp(chroma_c * clamp(qv / c_lum, 0.30, 2.35), vec3<f32>(0.0), vec3<f32>(1.0));
        let mono_lo = vec3<f32>(0.018, 0.014, 0.032) * dg;
        let mono_hi = mix(tint, vec3<f32>(0.92, 0.97, 1.0), 0.42);
        let mono_ramp = fx_mix_oklab(mono_lo, mono_hi, q_p);
        out = fx_soft_shoulder(mix(mono_ramp, tinted, mixv));
    } else {
        let dith = clamp(exposed + vec3<f32>((thr - 0.5) / max(levels, 2.0)), vec3<f32>(0.0), vec3<f32>(1.0));
        out = fx_palette_map(dith, pal_id, tint);
    }
    return out;
}

// Saliency-gated 9-tap dual-ring bloom (<= 10 taps): blooms isolated peaks on DARK & BRIGHT without fogging uniform skies.
fn fx_bloom_tap(uv: vec2<f32>, res: vec2<f32>, bloom: f32, thr_lo: f32, radius_scale: f32) -> vec3<f32> {
    let pxs = fx_px_scale();
    let rsc = clamp(radius_scale, 0.45, 2.0);
    let d1 = vec2<f32>(3.4 * pxs * rsc) / res;
    let d2 = vec2<f32>(9.2 * pxs * rsc) / res;
    let c0 = fx_sample(uv);
    let s0 = fx_sample(fx_mirror_uv(uv + vec2<f32>(d1.x, d1.y)));
    let s1 = fx_sample(fx_mirror_uv(uv + vec2<f32>(-d1.x, d1.y)));
    let s2 = fx_sample(fx_mirror_uv(uv + vec2<f32>(d1.x, -d1.y)));
    let s3 = fx_sample(fx_mirror_uv(uv + vec2<f32>(-d1.x, -d1.y)));

    let o0 = fx_sample(fx_mirror_uv(uv + vec2<f32>(d2.x, 0.0)));
    let o1 = fx_sample(fx_mirror_uv(uv - vec2<f32>(d2.x, 0.0)));
    let o2 = fx_sample(fx_mirror_uv(uv + vec2<f32>(0.0, d2.y)));
    let o3 = fx_sample(fx_mirror_uv(uv - vec2<f32>(0.0, d2.y)));

    let l0 = fx_luma(c0);
    let l_in = (fx_luma(s0) + fx_luma(s1) + fx_luma(s2) + fx_luma(s3)) * 0.25;
    let l_out = (fx_luma(o0) + fx_luma(o1) + fx_luma(o2) + fx_luma(o3)) * 0.25;
    let l_max = max(l0, max(max(fx_luma(s2), fx_luma(s3)), max(fx_luma(o1), fx_luma(o3))));
    let local_mean = l0 * 0.24 + l_in * 0.38 + l_out * 0.38;

    // Use max(l_in, l_out) for high-key detection so dark bridge cables against bright daytime sky never lower threshold!
    let sky_env = max(l_in, l_out);
    let highkey = fx_sstep(0.70, 0.88, sky_env);
    let adaptive_thr = clamp(mix(min(thr_lo, 0.34), 0.965, highkey), 0.18, 0.975);
    let knee = mix(0.085, 0.028, highkey);
    let lo_e = adaptive_thr - knee;
    let hi_e = adaptive_thr + knee;

    let inner = c0 * fx_sstep(lo_e, hi_e, max(l0, 0.72 * max(c0.r, max(c0.g, c0.b)))) * 0.26
        + (s0 * fx_sstep(lo_e, hi_e, max(fx_luma(s0), 0.72 * max(s0.r, max(s0.g, s0.b))))
            + s1 * fx_sstep(lo_e, hi_e, max(fx_luma(s1), 0.72 * max(s1.r, max(s1.g, s1.b))))
            + s2 * fx_sstep(lo_e, hi_e, max(fx_luma(s2), 0.72 * max(s2.r, max(s2.g, s2.b))))
            + s3 * fx_sstep(lo_e, hi_e, max(fx_luma(s3), 0.72 * max(s3.r, max(s3.g, s3.b))))) * 0.135;
    let outer = (o0 * fx_sstep(lo_e, hi_e, max(fx_luma(o0), 0.72 * max(o0.r, max(o0.g, o0.b))))
        + o1 * fx_sstep(lo_e, hi_e, max(fx_luma(o1), 0.72 * max(o1.r, max(o1.g, o1.b))))
        + o2 * fx_sstep(lo_e, hi_e, max(fx_luma(o2), 0.72 * max(o2.r, max(o2.g, o2.b))))
        + o3 * fx_sstep(lo_e, hi_e, max(fx_luma(o3), 0.72 * max(o3.r, max(o3.g, o3.b))))) * 0.08;

    let saliency_gate = mix(1.0, fx_sstep(0.025, 0.18, l_max - local_mean) * fx_sstep(0.94, 0.99, l_max), highkey);
    let dark_boost = mix(2.35, 0.85, highkey);
    return (inner + outer) * (bloom * dark_boost * saliency_gate);
}

fn fx_thermal_ramp(v: f32) -> vec3<f32> {
    let t = clamp(v, 0.0, 1.0);
    let c0 = vec3<f32>(0.024, 0.016, 0.062);
    let c1 = vec3<f32>(0.260, 0.042, 0.440);
    let c2 = vec3<f32>(0.810, 0.120, 0.295);
    let c3 = vec3<f32>(0.995, 0.565, 0.080);
    let c4 = vec3<f32>(0.995, 0.985, 0.925);
    if (t < 0.22) { return fx_mix_oklab(c0, c1, t / 0.22); }
    if (t < 0.48) { return fx_mix_oklab(c1, c2, (t - 0.22) / 0.26); }
    if (t < 0.76) { return fx_mix_oklab(c2, c3, (t - 0.48) / 0.28); }
    return fx_mix_oklab(c3, c4, (t - 0.76) / 0.24);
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

// Smooth 3-tap equilateral low-pass semantic mask (zero checkerboard moire blobs!).
// Returns vec4(R_rigid_smooth, M_sky_smooth, M_water_smooth, Z_pseudo_depth).
fn fx_semantic_masks(uv: vec2<f32>, res: vec2<f32>, horizon_in: f32, c0: vec3<f32>) -> vec4<f32> {
    let rad = vec2<f32>(7.5 * fx_px_scale()) / res;
    let c1 = fx_sample(fx_mirror_uv(uv + vec2<f32>(0.0, -rad.y)));
    let c2 = fx_sample(fx_mirror_uv(uv + vec2<f32>(rad.x * 0.866, rad.y * 0.5)));
    let c3 = fx_sample(fx_mirror_uv(uv + vec2<f32>(-rad.x * 0.866, rad.y * 0.5)));

    let avg_c = (c1 + c2 + c3) * 0.3333333;
    let l0 = fx_luma(c0);
    let l_avg = fx_luma(avg_c);
    let macro_diff = abs(fx_luma(c2) - fx_luma(c3)) + abs(fx_luma(c1) - (fx_luma(c2) + fx_luma(c3)) * 0.5);
    let hf_var = abs(l0 - l_avg);

    // Smooth low-frequency structure & texture guard (protects charts/text/buildings without patchy moire).
    let rigid = clamp(fx_sstep(0.06, 0.28, macro_diff * 0.75 + hf_var * 0.55), 0.0, 1.0);

    let horizon = select(0.58, clamp(horizon_in, 0.18, 0.85), horizon_in > 0.05);
    let sky_y = 1.0 - fx_sstep(horizon - 0.18, horizon + 0.06, uv.y);
    let m_sky = clamp(sky_y * (1.0 - rigid * 0.70), 0.0, 1.0);

    let water_y = fx_sstep(horizon - 0.02, horizon + 0.10, uv.y);
    let m_water = clamp(water_y * (1.0 - rigid * 0.45), 0.0, 1.0);

    // Smooth perspective pseudo-depth Z (0 = far upper sky, 1 = near lower foreground).
    let ground_z = fx_sstep(0.10, 0.96, uv.y) * 0.82;
    let pseudo_z = clamp(ground_z + rigid * 0.14 * fx_sstep(0.18, 0.82, uv.y) - m_sky * 0.26, 0.0, 1.0);

    return vec4<f32>(rigid, m_sky, m_water, pseudo_z);
}

// Fine photographic perspective capillary water ripples (xy) + crisp horizontal Fresnel glints (z).
fn fx_living_water_eval(uv: vec2<f32>, wt: f32, speed: f32, amp: f32, horizon: f32, w_mask: f32) -> vec3<f32> {
    let pd = clamp((uv.y - (horizon - 0.03)) / max(1.0 - horizon + 0.03, 0.12), 0.025, 1.0);
    let persp_y = (1.0 / (pd + 0.12)) * 8.5;
    let ph = wt * 2.15 * speed;
    let w1 = sin(persp_y * 2.4 - ph + sin(uv.x * 22.0 + ph * 0.42) * 0.70);
    let w2 = cos(persp_y * 5.2 - ph * 1.48 - uv.x * 38.0);
    let w3 = sin(uv.x * 54.0 + persp_y * 3.8 + ph * 1.05);
    let bank_fade = fx_sstep(0.02, 0.20, w_mask);
    let wave_x = (w1 * 0.54 + w2 * 0.30 + w3 * 0.16) * (0.0058 * amp * bank_fade) * (0.40 + 0.60 * pd);
    let wave_y = (w2 * 0.62 - w1 * 0.38) * (0.0018 * amp * bank_fade) * (0.35 + 0.65 * pd);
    // Narrow fine horizontal capillary sparkle ridges (no wide synthetic rings!)
    let raw_crest = 0.5 + 0.34 * w1 + 0.28 * w2 + 0.20 * w3;
    let c_edge = fx_sstep(0.72, 0.98, raw_crest);
    let caustic = c_edge * c_edge * bank_fade * amp;
    return vec3<f32>(wave_x, wave_y, caustic);
}

// Volumetric crepuscular light shafts locked onto brightest upper-frame anchor (works on DARK moon & BRIGHT sun, 9 taps).
fn fx_living_sunbeams_eval(uv: vec2<f32>, res: vec2<f32>, wt: f32, speed: f32, amp: f32) -> vec3<f32> {
    // 4 upper-frame probes locate the brightest anchor (moon on DARK, sun on BRIGHT, bright peak on DETAIL).
    let p0 = fx_sample(vec2<f32>(0.20, 0.16));
    let p1 = fx_sample(vec2<f32>(0.42, 0.15));
    let p2 = fx_sample(vec2<f32>(0.64, 0.15));
    let p3 = fx_sample(vec2<f32>(0.80, 0.16));
    let l0 = fx_luma(p0);
    let l1 = fx_luma(p1);
    let l2 = fx_luma(p2);
    let l3 = fx_luma(p3);
    let w0 = l0 * l0 + 0.008;
    let w1 = l1 * l1 + 0.008;
    let w2 = l2 * l2 + 0.008;
    let w3 = l3 * l3 + 0.008;
    let wsum = w0 + w1 + w2 + w3;
    let sun_x = (0.20 * w0 + 0.42 * w1 + 0.64 * w2 + 0.80 * w3) / wsum;
    let sun_pos = vec2<f32>(clamp(sun_x + 0.09 * sin(wt * 0.55 * speed), 0.12, 0.88), 0.03);

    let sky_avg = (l0 + l1 + l2 + l3) * 0.25;
    let max_sky = max(max(l0, l1), max(l2, l3));
    let dark_scene = 1.0 - fx_sstep(0.14, 0.48, sky_avg);
    let anchor_col = (p0 * w0 + p1 * w1 + p2 * w2 + p3 * w3) / wsum;
    let max_ch = max(anchor_col.r, max(anchor_col.g, max(anchor_col.b, 0.12)));
    let norm_anchor = clamp(anchor_col / max_ch, vec3<f32>(0.0), vec3<f32>(1.0));
    let ray_col = mix(
        mix(vec3<f32>(1.0, 0.92, 0.74), norm_anchor, 0.42),
        mix(vec3<f32>(0.64, 0.83, 1.0), norm_anchor, 0.30),
        dark_scene
    );

    let aspect = res.x / max(res.y, 1.0);
    let delta = vec2<f32>((uv.x - sun_pos.x) * aspect, uv.y - sun_pos.y);
    let dist_s = length(delta);
    let ang = fx_safe_atan2(delta.y, delta.x);
    let down_cone = fx_sstep(-0.18, 0.22, delta.y);

    // Crisp multi-harmonic volumetric shafts with lively angular drift (clean dark gaps between rays!).
    let r_a = 0.5 + 0.5 * sin(ang * 11.0 + wt * 0.72 * speed);
    let r_b = 0.5 + 0.5 * sin(ang * 19.0 - wt * 0.54 * speed + 1.3);
    let r_c = fx_fbm3(vec2<f32>(ang * 5.5 + wt * 0.32 * speed, dist_s * 1.1 - wt * 0.18 * speed));
    let shaft_raw = r_a * 0.48 + r_b * 0.30 + r_c * 0.22;
    let shaft_sharp = fx_sstep(0.42, 0.84, shaft_raw) * fx_sstep(0.36, 0.82, shaft_raw);
    let radial_falloff = exp(-dist_s * 0.95) * down_cone;

    // 5-tap occlusion march toward source anchor
    let to_sun = sun_pos - uv;
    let ray_lo = mix(0.030, clamp(sky_avg * 0.50, 0.08, 0.52), 1.0 - dark_scene);
    let ray_hi = clamp(ray_lo + 0.36, ray_lo + 0.14, 0.94);
    var scatter = 0.0;
    var occ = 1.0;
    for (var i = 1; i <= 5; i = i + 1) {
        let frac = f32(i) / 6.0;
        let tap_l = fx_luma(fx_sample(fx_mirror_uv(uv + to_sun * (frac * 0.56))));
        let tl = fx_sstep(ray_lo, ray_hi, tap_l);
        occ = occ * mix(0.76, 1.0, fx_sstep(0.06, 0.36, tap_l));
        scatter = scatter + (0.42 * dark_scene + tl * (0.72 + 0.28 * max_sky)) * occ * (1.0 - frac * 0.42);
    }
    let scatter_n = scatter * 0.26;
    let sky_spread = max_sky - min(min(l0, l1), min(l2, l3));
    let bright_guard = 1.0 - fx_sstep(0.76, 0.96, sky_avg) * (1.0 - fx_sstep(0.04, 0.22, sky_spread)) * 0.36;

    let beams = shaft_sharp * radial_falloff * (0.50 + 0.95 * scatter_n) * bright_guard;

    // Crisp floating sunlit/moonlit dust motes strictly inside the beam shafts
    let p_dust = vec2<f32>(uv.x * aspect, uv.y) * 16.0 + vec2<f32>(wt * 0.34 * speed, -wt * 0.22 * speed);
    let d_cell = floor(p_dust);
    let d_f = p_dust - d_cell - vec2<f32>(0.5, 0.5);
    let dh1 = fx_hash21(d_cell + vec2<f32>(19.3, 43.7));
    let dh2 = fx_hash21(d_cell + vec2<f32>(71.9, 13.1));
    let d_vis = step(0.66, dh1);
    let d_len = length(d_f - (vec2<f32>(dh1, dh2) - vec2<f32>(0.5)) * 0.54);
    let d_pulse = 0.45 + 0.55 * sin(wt * (2.2 + dh2 * 2.4) * speed + dh1 * 6.2831853);
    let dust = exp(-d_len * d_len * 150.0) * d_vis * d_pulse * shaft_sharp * radial_falloff;

    let intensity = mix(0.78, 0.88, dark_scene) * amp;
    return ray_col * clamp((beams * 0.86 + dust * 0.65) * intensity, 0.0, 0.76);
}

// 3 depth-layered luminous bokeh/dust/weather motes with smooth parallax drift (visible on DARK & BRIGHT, 3 extra taps).
fn fx_living_particles_eval(
    uv: vec2<f32>,
    res: vec2<f32>,
    wt: f32,
    speed: f32,
    amp: f32,
    kind_in: f32,
    pal_id: i32,
    c_here: vec3<f32>,
) -> vec3<f32> {
    let s0 = fx_sample(vec2<f32>(0.25, 0.35));
    let s1 = fx_sample(vec2<f32>(0.50, 0.50));
    let s2 = fx_sample(vec2<f32>(0.75, 0.65));
    let mean_c = (s0 + s1 + s2) * 0.3333333;
    let mean_lum = fx_luma(mean_c);
    let warmth = mean_c.r - mean_c.b;
    let l_here = fx_luma(c_here);

    // Weather mode: 1=Sunlit/Snow Dust, 2=Fireflies/Bokeh, 3=Rain Streaks, 4=Warm Embers.
    var pkind = i32(floor(kind_in + 0.5));
    if (pkind <= 0 && pal_id >= 1 && pal_id <= 4) {
        pkind = pal_id;
    }
    if (pkind <= 0) {
        if (warmth > 0.06 && mean_lum < 0.45) {
            pkind = 4; // Warm embers on warm dark scenes
        } else if (mean_lum < 0.42) {
            pkind = 2; // Luminous bokeh/fireflies on dark scenes (crisp & visible!)
        } else {
            pkind = 1; // Golden/pearl sunlit bokeh dust motes on bright scenes
        }
    }

    let aspect = res.x / max(res.y, 1.0);
    var acc = vec3<f32>(0.0);

    for (var layer = 0; layer < 3; layer = layer + 1) {
        let fl = f32(layer);
        let depth_w = 0.62 + fl * 0.32; // far fine dust -> mid orbs -> near luminous hero bokeh
        let scale_g = select(select(16.0, 9.8, layer == 1), 5.4, layer == 2);
        let drift_v = (0.68 + fl * 0.48) * speed;

        var p = vec2<f32>(uv.x * aspect, uv.y) * scale_g;
        if (pkind == 1) {
            p = p + vec2<f32>(-wt * 0.42 * drift_v, -wt * 0.68 * drift_v);
        } else if (pkind == 2) {
            p = p + vec2<f32>(wt * 0.36 * drift_v, -wt * 0.42 * drift_v);
        } else if (pkind == 3) {
            p = vec2<f32>(p.x * 1.65 + p.y * 0.26, p.y * 0.40 - wt * 4.4 * drift_v);
        } else {
            p = p + vec2<f32>(wt * 0.18 * drift_v, wt * 1.25 * drift_v);
        }

        let cell = floor(p);
        let f = p - cell - vec2<f32>(0.5, 0.5);
        let h1 = fx_hash21(cell + vec2<f32>(13.7 + fl * 31.3, 47.1));
        let h2 = fx_hash21(cell + vec2<f32>(89.3, 21.7 + fl * 17.9));
        let h3 = fx_hash21(cell + vec2<f32>(37.9 + fl * 11.1, 63.3));
        let thr = select(select(0.50, 0.54, layer == 1), 0.60, layer == 2);
        let vis = step(thr, h1);
        // Apply per-cell sinusoidal float inside cell space (keeps bokeh orbs 100% circular, zero shear!).
        let float_off = vec2<f32>(
            sin(wt * (0.85 + h2 * 0.9) * drift_v + h1 * 6.2831853),
            cos(wt * (0.65 + h3 * 0.8) * drift_v + h2 * 6.2831853)
        ) * 0.11;
        let off = (vec2<f32>(h2, h3) - vec2<f32>(0.5)) * 0.30 + float_off;
        let q = f - off;

        if (pkind == 3) {
            let d_streak = fx_seg_dist(q, vec2<f32>(0.0, -0.34), vec2<f32>(0.0, 0.34));
            let streak = (1.0 - fx_sstep(0.018, 0.056, d_streak)) * vis;
            let rain_c = mix(vec3<f32>(0.76, 0.90, 1.0), clamp(mean_c * 1.35 + vec3<f32>(0.28), vec3<f32>(0.0), vec3<f32>(1.0)), 0.35);
            acc = acc + rain_c * (streak * depth_w * 0.74);
        } else {
            let d = length(q);
            let rad = (0.072 + 0.085 * h3) * (0.76 + 0.46 * fl);
            let aa = clamp(0.028 + 0.036 * fl, 0.02, 0.12);
            let cell_fade = 1.0 - fx_sstep(0.18, 0.27, d);
            // Crisp optical bokeh disc + subtle lens edge ring + luminous pinpoint core
            let disc = (1.0 - fx_sstep(rad - aa, rad + aa * 1.35, d)) * vis * cell_fade;
            let ring = exp(-abs(d - rad * 0.84) * (22.0 - fl * 4.5)) * 0.42 * vis * cell_fade;
            let core = exp(-d * d * (135.0 - fl * 38.0)) * vis * cell_fade;
            let pulse = 0.58 + 0.42 * sin(wt * (2.1 + h2 * 2.8) * speed + h1 * 6.2831853);

            var pcol = vec3<f32>(1.0, 0.94, 0.76);
            if (pkind == 2) {
                pcol = mix(vec3<f32>(0.42, 0.94, 1.0), vec3<f32>(1.0, 0.86, 0.40), h2);
            } else if (pkind == 4) {
                pcol = mix(vec3<f32>(1.0, 0.42, 0.12), vec3<f32>(1.0, 0.88, 0.40), h3);
            } else {
                pcol = mix(vec3<f32>(1.0, 0.90, 0.62), vec3<f32>(0.84, 0.95, 1.0), h2);
            }
            let hi_guard = 1.0 - fx_sstep(0.86, 0.98, l_here) * 0.30;
            let glow = (disc * 0.68 + ring + core * 0.92) * pulse;
            acc = acc + pcol * (glow * depth_w * 0.84 * hi_guard);
        }
    }

    return clamp(acc * amp, vec3<f32>(0.0), vec3<f32>(0.94));
}

// Crisp 4-point optical diffraction star glints on highlights + dynamic pinpoint stardust (8 extra taps, zero square blocks!).
fn fx_living_twinkle_eval(uv: vec2<f32>, res: vec2<f32>, wt: f32, speed: f32, amp: f32, c: vec3<f32>) -> vec3<f32> {
    let pxs = fx_px_scale();
    let px = vec2<f32>(pxs, pxs) / res;
    let clum = fx_luma(c);

    // 8-tap optical 4-point diffraction star-glint gather (4 inner + 4 outer arms, continuous smooth scintillation)
    let st1 = px * 2.6;
    let st2 = px * 6.4;
    let sxp1 = fx_sample(fx_mirror_uv(uv + vec2<f32>(st1.x, 0.0)));
    let sxn1 = fx_sample(fx_mirror_uv(uv - vec2<f32>(st1.x, 0.0)));
    let syp1 = fx_sample(fx_mirror_uv(uv + vec2<f32>(0.0, st1.y)));
    let syn1 = fx_sample(fx_mirror_uv(uv - vec2<f32>(0.0, st1.y)));
    let sxp2 = fx_sample(fx_mirror_uv(uv + vec2<f32>(st2.x, 0.0)));
    let sxn2 = fx_sample(fx_mirror_uv(uv - vec2<f32>(st2.x, 0.0)));
    let syp2 = fx_sample(fx_mirror_uv(uv + vec2<f32>(0.0, st2.y)));
    let syn2 = fx_sample(fx_mirror_uv(uv - vec2<f32>(0.0, st2.y)));

    let avg_nb = (fx_luma(sxp2) + fx_luma(sxn2) + fx_luma(syp2) + fx_luma(syn2)) * 0.25;
    let hi_gate = 0.50 + 0.26 * fx_sstep(0.54, 0.86, avg_nb);
    let sp1 = 0.5 + 0.5 * sin(wt * 3.4 * speed + uv.x * 27.0 + uv.y * 19.0);
    let sp2 = 0.5 + 0.5 * cos(wt * 2.9 * speed - uv.x * 21.0 + uv.y * 29.0);
    let smooth_ph = 0.12 + 0.88 * (sp1 * sp1);
    let smooth_ph2 = 0.12 + 0.88 * (sp2 * sp2);

    let g_xp1 = fx_sstep(hi_gate, 0.92, fx_luma(sxp1)) * fx_sstep(0.05, 0.22, fx_luma(sxp1) - avg_nb);
    let g_xn1 = fx_sstep(hi_gate, 0.92, fx_luma(sxn1)) * fx_sstep(0.05, 0.22, fx_luma(sxn1) - avg_nb);
    let g_yp1 = fx_sstep(hi_gate, 0.92, fx_luma(syp1)) * fx_sstep(0.05, 0.22, fx_luma(syp1) - avg_nb);
    let g_yn1 = fx_sstep(hi_gate, 0.92, fx_luma(syn1)) * fx_sstep(0.05, 0.22, fx_luma(syn1) - avg_nb);
    let g_xp2 = fx_sstep(hi_gate, 0.92, fx_luma(sxp2)) * fx_sstep(0.05, 0.22, fx_luma(sxp2) - avg_nb);
    let g_xn2 = fx_sstep(hi_gate, 0.92, fx_luma(sxn2)) * fx_sstep(0.05, 0.22, fx_luma(sxn2) - avg_nb);
    let g_yp2 = fx_sstep(hi_gate, 0.92, fx_luma(syp2)) * fx_sstep(0.05, 0.22, fx_luma(syp2) - avg_nb);
    let g_yn2 = fx_sstep(hi_gate, 0.92, fx_luma(syn2)) * fx_sstep(0.05, 0.22, fx_luma(syn2) - avg_nb);

    let arm1 = (sxp1 * g_xp1 + sxn1 * g_xn1) * smooth_ph + (syp1 * g_yp1 + syn1 * g_yn1) * smooth_ph2;
    let arm2 = (sxp2 * g_xp2 + sxn2 * g_xn2) * smooth_ph + (syp2 * g_yp2 + syn2 * g_yn2) * smooth_ph2;
    let peak_core = c * (fx_sstep(hi_gate - 0.04, 0.92, clum) * fx_sstep(0.05, 0.22, clum - avg_nb) * smooth_ph);
    let star_acc = arm1 * 0.56 + arm2 * 0.34 + peak_core * 0.95;

    // 2 crisp procedural 4-point diffraction star-glint layers with optical star halo & lively twinkle (visible on DARK & BRIGHT)
    let asp = vec2<f32>(res.x / max(res.y, 1.0), 1.0);
    let dark_sky = (1.0 - fx_sstep(0.16, 0.48, clum)) * (1.0 - fx_sstep(0.58, 0.90, uv.y));
    let bright_suppress = 1.0 - fx_sstep(0.88, 0.99, avg_nb) * 0.30;
    var stardust = vec3<f32>(0.0);
    for (var l = 0; l < 2; l = l + 1) {
        let fl = f32(l);
        let grid_n = select(7.5, 13.5, l == 1);
        let sg = uv * asp * grid_n + vec2<f32>(fl * 3.7, fl * 7.1);
        let scell = floor(sg);
        let sf = (sg - scell) - vec2<f32>(0.5, 0.5);
        let h1 = fx_hash21(scell + vec2<f32>(17.3 + fl * 23.0, 41.9));
        let h2 = fx_hash21(scell + vec2<f32>(73.1, 11.7 + fl * 31.0));
        let h3 = fx_hash21(scell + vec2<f32>(5.7 + fl * 19.0, 89.3));
        let star_off = vec2<f32>(h1 - 0.5, h2 - 0.5) * 0.30;
        let dstar = sf - star_off;
        let present = step(select(0.40, 0.48, l == 1), h3);
        let pulse = 0.5 + 0.5 * sin(wt * (2.8 + h1 * 4.2) * speed + h2 * 6.2831853);
        let sparkle = pulse * pulse * pulse;
        // Smooth radial envelope guarantees zero clipping at cell boundary (radius <= 0.34)
        let r2s = dot(dstar, dstar);
        let cell_fade = 1.0 - fx_sstep(0.22, 0.34, sqrt(max(r2s, 0.0)));
        let halo = exp(-r2s * select(30.0, 48.0, l == 1)) * 0.55;
        let core = exp(-r2s * select(85.0, 130.0, l == 1)) * 1.10;
        let cross = (exp(-abs(dstar.x) * 24.0) * exp(-abs(dstar.y) * 4.6)
            + exp(-abs(dstar.y) * 24.0) * exp(-abs(dstar.x) * 4.6)) * 1.05;
        let tint_s = mix(
            mix(vec3<f32>(1.0, 0.94, 0.78), vec3<f32>(0.68, 0.90, 1.0), h1),
            vec3<f32>(1.0, 0.99, 0.96),
            0.35
        );
        let lw = select(1.38, 0.92, l == 1) * (0.68 + 0.52 * dark_sky) * bright_suppress;
        stardust = stardust + tint_s * ((halo + core + cross) * cell_fade * present * sparkle * lw);
    }

    return clamp((star_acc + stardust) * amp, vec3<f32>(0.0), vec3<f32>(0.98));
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
    let motion = select(0.65, clamp(fx.c10.w, 0.0, 1.0), has_v2);
    let wt_anim = wt * select(0.0, 1.0, motion > 0.0001);
    let param_a = select(0.5, clamp(fx.c14.w, 0.0, 1.0), has_v2);
    let param_b = select(0.5, clamp(fx.c15.x, 0.0, 1.0), has_v2);
    let param_c = select(0.5, clamp(fx.c15.y, 0.0, 1.0), has_v2);

    if (mode == 18) {
        bloom = max(bloom, clamp(scale * (0.45 + 0.90 * param_a), 0.35, 1.0));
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

    if (glitch > 0.0001 && mode != 24) {
        let slice_y = floor(suv.y * 28.0);
        let sh = fx_hash(vec2<f32>(slice_y, 3.7), wt * 0.7 * speed);
        if (sh > 0.68) {
            let g_shift = (sh - 0.84) * 0.22 * glitch;
            suv.x = fx_mirror_uv(vec2<f32>(suv.x + g_shift, suv.y)).x;
        }
    }

    let pxs = fx_px_scale();
    var col = fx_sample_rgb(suv, chroma + select(glitch * 0.55, 0.0, mode == 24));
    let cuv = clamp(suv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    if (mode == 1) {
        // Razor-Sharp Photo-Preserving ASCII Matrix (peak-cell sampling + dual polarity, 7 taps total)
        let eff_scale = scale * (0.65 + 0.70 * param_a);
        let eff_dens = max(density * (0.65 + 0.70 * param_b), 16.0);
        let cell = max(4.0, res.x * eff_scale / eff_dens);
        let g = cuv * res / cell;
        let cid = floor(g);
        let l = g - cid;
        let center = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let cell_uv = vec2<f32>(cell, cell) / res;
        let src = fx_sample_peak_cell(center, cell_uv);
        let edge_px = vec2<f32>(1.5 * pxs) / res;
        let l_dx = abs(fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(edge_px.x, 0.0)))) - fx_luma(col));
        let l_dy = abs(fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(0.0, edge_px.y)))) - fx_luma(col));
        let edge_e = fx_sstep(0.02, 0.15, l_dx + l_dy);

        let mean_luma = fx_luma(src);
        let cell_exp = fx_adaptive_exposure(src, mean_luma);
        let src_exp = fx_adaptive_exposure(col, mix(fx_luma(col), mean_luma, 0.35));
        let c_l = fx_luma(cell_exp);
        let c_p = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
        let k_drive = clamp(max(c_l, 0.68 * c_p) + 0.16 * edge_e, 0.0, 1.0);
        let vis = fx_sstep(0.03, 0.20, k_drive + 0.08 * edge_e);

        let hi_bg = fx_sstep(0.54, 0.82, fx_luma(src_exp));
        let glyph_tone = mix(k_drive, clamp((1.0 - c_l) * 1.20 + edge_e * 0.45 + 0.14, 0.12, 0.96), hi_bg);
        let gi = clamp(i32(floor(glyph_tone * 9.999)), 1, 9);
        let gcov = fx_ascii_glyph_aa(l, gi, cell);

        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        let pos_ink = fx_soft_shoulder(mix(
            tint * (0.58 + 0.65 * k_drive),
            clamp(cell_exp * 1.32 + vec3<f32>(0.04) * fx_dark_guard(c_p), vec3<f32>(0.0), vec3<f32>(1.0)),
            eff_mix
        ));
        let sparse_neg = fx_sstep(0.30, 0.68, fx_hash21(cid + vec2<f32>(11.3, 29.7)));
        let neg_ink = clamp(mix(tint * 0.14, src_exp * 0.12, eff_mix), vec3<f32>(0.02), vec3<f32>(0.32));
        let glyph_ink = mix(pos_ink, neg_ink, hi_bg * (0.72 + 0.28 * sparse_neg));
        let halo_rgb = pos_ink * (gcov.y * 0.36 * fx_sstep(0.38, 0.84, k_drive) * (1.0 - hi_bg * 0.88));
        col = fx_soft_shoulder(fx_overlay_composite(src_exp, gcov.x * vis, glyph_ink, halo_rgb, 0.88));
    } else if (mode == 2 || mode == 6) {
        // Crisp Archival 45-deg Halftone (tight legible pitch, 1px analytical AA, zero white-dot static on DARK sky, 6 taps)
        let eff_dot = 0.65 + 0.70 * param_a;
        let eff_dens = max(density * (0.95 + 1.10 * param_b), 26.0);
        let cell = clamp(res.x * scale * eff_dot / eff_dens, 3.0 * pxs, 14.0 * pxs);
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
        let src = fx_sample_peak_cell(center, vec2<f32>(cell, cell) / res);
        let l_src = clamp(fx_luma(src), 0.0, 1.0);
        let dg = fx_dark_guard(l_src);
        let exposed = fx_adaptive_exposure(src, l_src);
        let lum = clamp(fx_luma(exposed), 0.0, 1.0);
        // Suppress white knockout holes inside true black skies (lum < 0.04) so DARK stays crisp!
        let cov = clamp(1.0 - lum * dg, 0.02, 1.0);
        let aa = clamp(0.65 / cell, 0.02, 0.16);

        var ink_mask = 1.0;
        if (cov <= 0.5) {
            let rad = sqrt(cov / 3.14159265) * 1.12838;
            ink_mask = 1.0 - fx_sstep(rad - aa, rad + aa, length(l));
        } else if (cov < 0.992) {
            let l_inv = fract(rq + vec2<f32>(0.5, 0.5)) - vec2<f32>(0.5, 0.5);
            let r_hole = sqrt(max(1.0 - cov, 0.0) / 3.14159265) * 1.12838;
            ink_mask = fx_sstep(r_hole - aa, r_hole + aa, length(l_inv));
        }

        let paper = fx_paper_substrate(cuv, vec3<f32>(0.955, 0.945, 0.922), 0.28);
        let ink_mono = vec3<f32>(0.020, 0.022, 0.028);
        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        let ink_color = clamp(exposed * 0.78 + vec3<f32>(0.018, 0.020, 0.026) * dg, vec3<f32>(0.012), vec3<f32>(0.88));
        let ink_col = mix(ink_mono, ink_color, eff_mix * 0.80);
        let hi_pop = exposed * fx_sstep(0.62, 0.95, max(exposed.r, max(exposed.g, exposed.b))) * (1.0 - ink_mask) * 0.35;
        col = fx_soft_shoulder(mix(paper, ink_col, ink_mask) + hi_pop * eff_mix);
    } else if (mode == 3) {
        // Ordered 2x2 / 4x4 / 8x8 Bayer Dither (SOTA crispness + slider-wired SCALE/LEVELS/MIX, 5 taps)
        let px_step = max(1.0, floor(scale * (0.55 + 0.90 * param_a) * 2.0 * pxs));
        let px = max(cuv * res / px_step, vec2<f32>(0.0, 0.0));
        let ubsize = u32(bsize);
        let bx = u32(floor(px.x)) % ubsize;
        let by = u32(floor(px.y)) % ubsize;
        let bstep = 8u / ubsize;
        let thr = (f32(fx_bayer8((by * bstep) * 8u + bx * bstep)) + 0.5) / f32(bsize * bsize);
        let levels = clamp(floor(density / 16.0) * (0.55 + 0.90 * param_b), 2.0, 8.0);
        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        col = fx_smart_dither(cuv, res, col, thr, levels, pal_id, tint, eff_mix);
    } else if (mode == 4) {
        // Retro Quantize (crisp archival banding + optional 1-LSB ordered dither + deep blacks, 5 taps)
        let probe = fx_probe4_stats(cuv, vec2<f32>(2.0 * pxs) / res, col);
        let exposed = fx_adaptive_exposure(col, probe.x);
        let steps = clamp(2.0 + 3.6 * param_a, 2.0, 8.0);
        let px_q = floor(cuv * res / max(pxs, 1.0));
        let b_thr = ((f32(fx_bayer8((u32(px_q.y) & 3u) * 16u + (u32(px_q.x) & 3u) * 2u)) + 0.5) / 64.0 - 0.5) * (0.42 * param_b);
        var q_out = exposed;
        if (pal_id == 0) {
            let lum = clamp(fx_luma(exposed), 0.0, 1.0);
            let dg = fx_dark_guard(lum);
            let v = clamp(sqrt(lum) + b_thr / steps, 0.0, 1.0);
            let qp = clamp(floor(v * steps + 0.5) / steps, 0.0, 1.0);
            let q_lum = clamp(max(qp * qp, min(lum * 0.50, 0.020) * dg), 0.0, 0.985);
            let vivid = clamp(mix(vec3<f32>(lum), exposed, 1.16), vec3<f32>(0.0), vec3<f32>(1.0));
            let lum_anchored = vivid * clamp(q_lum / max(lum, 0.022), 0.35, 2.35);
            let rgb_v = clamp(vec3<f32>(sqrt(vivid.r), sqrt(vivid.g), sqrt(vivid.b)) + vec3<f32>(b_thr / steps), vec3<f32>(0.0), vec3<f32>(1.0));
            let rgb_qp = clamp(floor(rgb_v * steps + 0.5) / steps, vec3<f32>(0.0), vec3<f32>(1.0));
            q_out = mix(lum_anchored, rgb_qp * rgb_qp, 0.48);
        } else {
            let dith_c = clamp(exposed + vec3<f32>(b_thr / steps), vec3<f32>(0.0), vec3<f32>(1.0));
            q_out = fx_palette_map(dith_c, pal_id, tint);
        }
        col = fx_soft_shoulder(mix(col, q_out, clamp(0.68 + 0.32 * param_c, 0.0, 1.0)));
    } else if (mode == 5) {
        // Crisp 2x4 Braille / Micro-LED Matrix (per-sub-dot peak sampling, legible typography, deep PCB blacks, 5 taps)
        let eff_scale = scale * (0.65 + 0.70 * param_a);
        let eff_dens = max(density * (1.10 + 1.10 * param_b), 28.0);
        let cell_w = clamp(res.x * eff_scale / eff_dens, 3.0 * pxs, 10.0 * pxs);
        let cell_sz = vec2<f32>(cell_w, cell_w * 2.0);
        let g = cuv * res / cell_sz;
        let cid = floor(g);
        let l = g - cid;
        let sub = vec2<f32>(floor(l.x * 2.0), floor(l.y * 4.0));
        let sf = vec2<f32>(fract(l.x * 2.0) - 0.5, fract(l.y * 4.0) - 0.5);
        let sub_sz = vec2<f32>(cell_w * 0.5, cell_w * 0.5);
        let sub_uv = clamp((cid * cell_sz + (sub + vec2<f32>(0.5)) * sub_sz) / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let src = fx_sample_peak_cell(sub_uv, sub_sz / res);
        let lum = clamp(fx_luma(src), 0.0, 1.0);
        let peak = max(src.r, max(src.g, src.b));
        let act = clamp(max(lum, 0.78 * peak), 0.0, 1.0);

        // Smooth luminance-driven dot activation (eliminates dashed horizontal bar breakup while keeping dark scenes legible)
        let dot_on = fx_sstep(0.03, 0.20, act);
        let d_sf = length(sf);
        let lens_r = mix(0.28, 0.42, fx_sstep(0.06, 0.80, act));
        let aa_s = clamp(0.85 / max(sub_sz.x, 1.5), 0.04, 0.18);
        let dot_core = (1.0 - fx_sstep(lens_r - aa_s, lens_r + aa_s, d_sf)) * dot_on;
        let core_hot = exp(-d_sf * d_sf * 14.0) * dot_on;
        let dot_halo = exp(-d_sf * d_sf * 5.2) * (0.14 + 0.42 * dot_on) * fx_sstep(0.03, 0.36, act);

        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        let amber = vec3<f32>(1.0, 0.66, 0.22) * tint;
        let vivid_src = clamp(mix(vec3<f32>(lum), src, 1.18) * 1.22, vec3<f32>(0.0), vec3<f32>(1.0));
        let diode_base = mix(amber * (0.48 + 0.72 * act), vivid_src, eff_mix);
        let diode_hot = mix(diode_base, vec3<f32>(1.0, 0.97, 0.88), fx_sstep(0.50, 0.95, peak) * core_hot * 0.45);
        let pcb_gutter = vec3<f32>(0.022, 0.024, 0.030) + src * (0.08 * fx_sstep(0.32, 0.88, lum));
        let lit_col = pcb_gutter + diode_hot * dot_halo;
        col = fx_soft_shoulder(mix(lit_col, diode_hot, dot_core));
    } else if (mode == 7) {
        // 64x64 Blue-Noise Dither (crisp perceptual grain, full DARK DR, 5 taps)
        let px_step = max(1.0, floor(scale * (0.55 + 0.90 * param_a) * 2.0 * pxs));
        let bn = fx_blue_noise64(cuv * res / px_step);
        let levels = clamp(floor(density / 16.0) * (0.42 + 0.76 * param_b), 2.0, 8.0);
        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        col = fx_smart_dither(cuv, res, col, bn, levels, pal_id, tint, eff_mix);
    } else if (mode == 8) {
        // Razor-Sharp Pixel Art / Mosaic (hard nearest edges + peak-biased dark sampling preserving 1px lights, 5 taps)
        let mosaic_in = select(0.0, fx.c8.y, has_v2);
        let px_sz = select(
            max(3.0, floor(res.x * scale * (0.55 + 0.90 * param_a) / max(density * 2.35, 24.0))),
            max(2.0, floor(mosaic_in * scale * (0.55 + 0.90 * param_a))),
            mosaic_in >= 2.0
        );
        let grid_p = cuv * res / px_sz;
        let cell_id = floor(grid_p);
        let cell_uv = clamp((cell_id + vec2<f32>(0.5, 0.5)) * px_sz / res, vec2<f32>(0.0), vec2<f32>(1.0));
        let cell_span = vec2<f32>(px_sz, px_sz) / res;
        let sampled = fx_sample_peak_cell(cell_uv, cell_span);
        let local_mean = fx_luma(sampled);
        let exposed = fx_adaptive_exposure(sampled, local_mean);

        let steps = clamp(4.0 + 8.0 * param_b, 3.0, 12.0);
        var pix_col = exposed;
        if (pal_id == 0) {
            let lum = clamp(fx_luma(exposed), 0.0, 1.0);
            let dg = fx_dark_guard(lum);
            let v = sqrt(lum);
            let qp = clamp(floor(v * steps + 0.5) / steps, 0.0, 1.0);
            let q_lum = clamp(max(qp * qp, min(lum * 0.50, 0.018) * dg), 0.0, 0.985);
            let vivid = clamp(mix(vec3<f32>(lum), exposed, 1.15), vec3<f32>(0.0), vec3<f32>(1.0));
            let lum_anchored = vivid * clamp(q_lum / max(lum, 0.022), 0.35, 2.25);
            let rgb_v = vec3<f32>(sqrt(vivid.r), sqrt(vivid.g), sqrt(vivid.b));
            let rgb_qp = clamp(floor(rgb_v * steps + 0.5) / steps, vec3<f32>(0.0), vec3<f32>(1.0));
            pix_col = mix(lum_anchored, rgb_qp * rgb_qp, 0.34);
        } else {
            pix_col = fx_palette_map(exposed, pal_id, tint);
        }

        // Crisp 0.75px luminance-adaptive grout + subtle opposed bevels when mosaic mode/size active (pitch >= 7px)
        let mosaic_fade = select(0.0, fx_sstep(6.0 * pxs, 8.0 * pxs, px_sz), mosaic_in >= 2.0);
        if (mosaic_fade > 0.001) {
            let lp = fract(grid_p) * px_sz;
            let edge_px = min(min(lp.x, px_sz - lp.x), min(lp.y, px_sz - lp.y));
            let grout_w = 0.75 * pxs;
            let grout_mask = (1.0 - fx_sstep(grout_w - 0.40, grout_w + 0.40, edge_px)) * mosaic_fade;
            let tl_bevel = (1.0 - fx_sstep(grout_w, grout_w + 1.15 * pxs, min(lp.x, lp.y))) * (1.0 - grout_mask);
            let br_bevel = (1.0 - fx_sstep(grout_w, grout_w + 1.15 * pxs, min(px_sz - lp.x, px_sz - lp.y))) * (1.0 - grout_mask);
            let tile_lum = fx_luma(pix_col);
            let beveled = clamp(pix_col + vec3<f32>(0.08 * tl_bevel - 0.08 * br_bevel) * mosaic_fade, vec3<f32>(0.0), vec3<f32>(0.98));
            let grout_col = mix(beveled * 0.25, beveled * 0.55, fx_sstep(0.55, 0.90, tile_lum));
            pix_col = mix(beveled, grout_col, grout_mask);
        }
        col = fx_soft_shoulder(mix(sampled, pix_col, clamp(0.45 + 0.55 * param_c, 0.0, 1.0)));
    } else if (mode == 9) {
        // Palette-Adaptive Matrix Rain (wt_anim static-invariant, bright leading glyph heads on DARK, 7 taps)
        let orig = col;
        let probe = fx_probe4_stats(cuv, vec2<f32>(1.5 * pxs) / res, orig);
        let local_mean = probe.x;
        let orig_exp = fx_adaptive_exposure(orig, local_mean);
        let orig_lum = clamp(fx_luma(orig_exp), 0.0, 1.0);
        let highkey = fx_sstep(0.58, 0.84, local_mean);
        let edge_mag = clamp(probe.y / max(orig_lum * 0.65 + 0.14, 0.14) * 0.95, 0.0, 1.0);

        let has_explicit = has_v2 && dot(fx.c11.xyz, fx.c11.xyz) > 0.001;
        let bg_keep = mix(mix(0.80, 0.74, clamp(scale * 0.45, 0.0, 1.0)), 0.88, highkey);
        var base_col = orig_exp * bg_keep;
        if (pal_id == 2) {
            base_col = mix(base_col, base_col * vec3<f32>(0.78, 1.04, 0.84), 0.35);
        }

        let base_cell = clamp(res.y * (0.015 + 0.012 * scale * (0.60 + 0.80 * param_a)) * (64.0 / max(density, 20.0)), 10.0, 44.0);
        let dens_boost = 0.70 + 0.60 * param_b;
        let glow_boost = 0.65 + 0.75 * param_c;
        var rain_light = vec3<f32>(0.0);
        var rain_ink = 0.0;
        var rain_ink_col = vec3<f32>(0.0);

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
            let active_prob = clamp(select(0.60, 0.50, layer == 1) * dens_boost, 0.20, 0.90);
            let col_active = step(1.0 - active_prob, fx_hash21(vec2<f32>(cid.x + fl * 17.3, 41.9)));

            let col_spd = (1.9 + col_seed * 4.2) * speed * select(0.58, 1.0, layer == 1);
            let drop_len = select(9.0, 12.0, layer == 1) + floor(fx_hash21(vec2<f32>(cid.x, 7.13 + fl * 19.0)) * 12.0);
            let rows_vis = res.y / cell + drop_len * 1.65;
            let head_y = fract(wt_anim * col_spd * 0.052 + col_seed * 11.7) * rows_vis - drop_len * 0.2;
            let dist_behind = head_y - cid.y;
            let in_trail = step(0.0, dist_behind) * step(dist_behind, drop_len) * col_active;

            let t_lin = clamp(1.0 - dist_behind / drop_len, 0.0, 1.0);
            let trail = t_lin * sqrt(t_lin) * in_trail;
            let head = exp(-max(dist_behind, 0.0) * 2.45) * in_trail;

            let glyph_tick = floor(wt_anim * (3.8 + fl * 2.4) * speed + cid.y * 0.41 + col_seed * 29.0);
            let glyph_id = u32(floor(fx_hash21(vec2<f32>(cid.x + glyph_tick * 0.17, cid.y * 1.93 + fl * 11.0)) * 12.0));
            let g_aa = fx_matrix_glyph_aa(l, glyph_id, cell);

            let m_hue = fx_matrix_adaptive_color(local_src, pal_id, tint, fx.c11.xyz, has_explicit);
            let layer_w = select(0.46, 0.92, layer == 1);
            let scene_mod = 0.68 + 0.28 * sqrt(max(local_lum, 0.0)) + 0.34 * edge_mag;
            let head_spec = mix(m_hue, vec3<f32>(1.0, 0.99, 0.96), 0.84) * (head * 1.48 * glow_boost);
            let stroke_col = m_hue * (trail * scene_mod * 1.02 * glow_boost) + head_spec;

            rain_light = rain_light + stroke_col * (g_aa * layer_w) + m_hue * (trail * 0.042 * glow_boost * layer_w);
            let bright_w = fx_sstep(0.56, 0.86, orig_lum) * g_aa * trail * layer_w;
            rain_ink = clamp(rain_ink + bright_w * 0.58, 0.0, 0.72);
            rain_ink_col = mix(rain_ink_col, m_hue * 0.32, clamp(bright_w, 0.0, 1.0));
        }

        let lit = vec3<f32>(1.0) - (vec3<f32>(1.0) - clamp(base_col, vec3<f32>(0.0), vec3<f32>(1.0)))
            * (vec3<f32>(1.0) - clamp(rain_light * mix(0.88, 0.44, highkey), vec3<f32>(0.0), vec3<f32>(0.94)));
        col = mix(lit, rain_ink_col, rain_ink * 0.68);
        col = fx_soft_shoulder(col + rain_light * mix(0.18, 0.06, highkey));
    } else if (mode == 10) {
        // High-DR Oklab Duotone (deep black anchor + luminous light endpoint, zero milky compression, 5 taps)
        let probe = fx_probe4_stats(cuv, vec2<f32>(2.0 * pxs) / res, col);
        let raw_l = clamp(fx_luma(col), 0.0, 1.0);
        let micro_clarity = (raw_l - probe.x) * 0.52;
        let lum = clamp(raw_l + micro_clarity, 0.0, 1.0);
        let dg = fx_dark_guard(raw_l);
        let raw_dark = select(vec3<f32>(0.045, 0.065, 0.16), fx.c9.xyz, has_v2);
        let raw_light = select(vec3<f32>(0.96, 0.66, 0.34), fx.c10.xyz, has_v2);
        // Anchor deep shadows near true black so DR stays >= 0.82 across DETAIL, DARK, and BRIGHT!
        let dark_c = raw_dark * (0.20 + 0.65 * param_b) * (0.35 + 0.65 * dg);
        let light_c = mix(raw_light, vec3<f32>(0.99, 0.96, 0.90), clamp(0.18 + 0.45 * param_c + 0.30 * fx_sstep(0.74, 0.98, lum), 0.0, 0.88));
        let base_dmix = select(max(mixv, 0.72), clamp(fx.c7.y, 0.0, 1.0), has_v2 && fx.c7.y > 0.01);
        let dmix = clamp(base_dmix * (0.45 + 1.10 * param_a), 0.0, 1.0);
        let ramp_col = fx_mix_oklab(dark_c, light_c, fx_sstep(0.015, 0.96, lum)) + vec3<f32>(fx_dither_tri(cuv * res));
        col = fx_soft_shoulder(mix(col, clamp(ramp_col, vec3<f32>(0.0), vec3<f32>(1.0)), dmix));
    } else if (mode == 11) {
        // Hue-Preserving Crisp Posterize (deep black preservation + slider-wired LEVELS/SMOOTH/MIX, 5 taps)
        let probe = fx_probe4_stats(cuv, vec2<f32>(2.0 * pxs) / res, col);
        let exposed = fx_adaptive_exposure(col, probe.x);
        let base_lvls = select(5.0, clamp(fx.c7.z, 2.0, 12.0), has_v2 && fx.c7.z >= 2.0);
        let lvls = clamp(base_lvls * (0.40 + 1.20 * param_a), 2.0, 12.0);
        let lum = clamp(fx_luma(exposed), 0.0, 1.0);
        let dg = fx_dark_guard(lum);
        let v = sqrt(lum);
        let scaled = v * lvls;
        let f_band = fract(scaled);
        let sw = clamp(0.02 + 0.16 * param_b, 0.02, 0.20);
        let q_soft = (floor(scaled) + fx_sstep(0.5 - sw, 0.5 + sw, f_band)) / lvls;
        let q_lum = clamp(max(q_soft * q_soft, min(lum * 0.48, 0.020) * dg), 0.0, 0.985);
        let vivid = clamp(mix(vec3<f32>(lum), exposed, 1.15), vec3<f32>(0.0), vec3<f32>(1.0));
        let lum_anchored = vivid * clamp(q_lum / max(lum, 0.022), 0.35, 2.30);
        let q = clamp(lum_anchored, vec3<f32>(0.0), vec3<f32>(1.0));
        col = fx_soft_shoulder(mix(col, q, clamp(max(mixv, 0.75) * (0.45 + 1.10 * param_c), 0.0, 1.0)));
    } else if (mode == 12) {
        // Sharp Editorial Ink / Sobel (noise-floored NMS edges + dark-aware archival paper, 9 taps)
        let step_uv = vec2<f32>(max(1.0, scale * 1.15) * pxs) / res;
        let mc = fx_luma(col);
        let tl = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(-step_uv.x, -step_uv.y))));
        let tc = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(0.0, -step_uv.y))));
        let tr = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(step_uv.x, -step_uv.y))));
        let ml = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(-step_uv.x, 0.0))));
        let mr = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(step_uv.x, 0.0))));
        let bl = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(-step_uv.x, step_uv.y))));
        let bc = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(0.0, step_uv.y))));
        let br = fx_luma(fx_sample(fx_mirror_uv(cuv + vec2<f32>(step_uv.x, step_uv.y))));
        let gx = -tl - 2.0 * ml - bl + tr + 2.0 * mr + br;
        let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
        let local_mean = (tl + tc + tr + ml + mr + bl + bc + br) * 0.125;
        let base_es = select(clamp(scale * 0.85, 0.4, 1.0), clamp(fx.c7.w, 0.0, 1.0), has_v2 && fx.c7.w > 0.01);
        let edge_s = clamp(base_es * (0.55 + 0.90 * param_a), 0.15, 1.45);
        // Denoised edge magnitude with shadow noise floor (eliminates dark water ripple striping!)
        let raw_mag = sqrt(gx * gx + gy * gy);
        let adapt_mag = raw_mag / max(local_mean * 0.80 + 0.16, 0.16);
        let mag = clamp(mix(raw_mag * 1.9, adapt_mag * 0.88, 0.60) * (0.95 + edge_s * 1.05), 0.0, 1.0);

        let agx = abs(gx);
        let agy = abs(gy);
        let dom_axis = select(
            select(max(abs(br - tl), abs(bl - tr)), abs(bc - tc), agy > agx * 1.5),
            abs(mr - ml),
            agx > agy * 1.5
        );
        let lap_ridge = abs(mc - local_mean) * 2.8;
        let nms_peak = fx_sstep(0.045, 0.24, dom_axis * 0.65 + lap_ridge * 0.55);

        let fine_line = fx_sstep(0.16, 0.40, mag) * 0.46;
        let bold_line = fx_sstep(0.24, 0.56, mag * (0.45 + 0.68 * nms_peak)) * 0.98;
        let ink_mask = clamp(max(fine_line, bold_line), 0.0, 0.98);

        // Adaptive editorial paper: crisp warm ivory on lit regions + dark-tinted slate on midnight skies (no noisy beige!)
        let paper_w = clamp(0.45 + 0.55 * param_b, 0.0, 1.0);
        let eff_mix = clamp(mixv * (0.45 + 1.10 * param_c), 0.0, 1.0);
        let lit_paper = fx_paper_substrate(cuv, mix(vec3<f32>(0.955, 0.938, 0.895), clamp(col * 0.90 + vec3<f32>(0.12), vec3<f32>(0.0), vec3<f32>(0.96)), eff_mix * 0.35), 0.30 * paper_w);
        let dark_paper = fx_paper_substrate(cuv, mix(vec3<f32>(0.055, 0.068, 0.095), col * 1.35 + vec3<f32>(0.045, 0.052, 0.070), 0.60), 0.22 * paper_w);
        let lit_gate = fx_sstep(0.10, 0.42, local_mean);
        let ground = mix(dark_paper, lit_paper, lit_gate);
        let ink_on_light = vec3<f32>(0.030, 0.034, 0.044);
        let ink_on_dark = mix(vec3<f32>(0.88, 0.93, 0.98), clamp(col * 1.55 + vec3<f32>(0.25), vec3<f32>(0.0), vec3<f32>(1.0)), eff_mix * 0.65);
        let ink_col = mix(ink_on_dark, ink_on_light, lit_gate);
        col = fx_soft_shoulder(mix(ground, ink_col, ink_mask));
    } else if (mode == 13) {
        // Crisp FLIR Ironbow Thermal in Oklab (deep cold floor, vivid hot-white peak, MIX/GAIN/SHIFT sliders, 5 taps)
        let probe = fx_probe4_stats(cuv, vec2<f32>(1.5 * pxs) / res, col);
        let raw_l = clamp(fx_luma(col), 0.0, 1.0);
        let gain = 0.65 + 0.70 * param_b;
        let shift = (param_c - 0.5) * 0.35;
        let micro_detail = (raw_l - probe.x) * 0.42;
        let therm_t = clamp((raw_l * 0.88 + probe.y * 0.14 + micro_detail) * gain + shift, 0.0, 1.0);
        let base_tmix = select(max(mixv, 0.85), clamp(fx.c8.x, 0.0, 1.0), has_v2 && fx.c8.x > 0.01);
        let tmix = clamp(base_tmix * (0.45 + 1.10 * param_a), 0.0, 1.0);
        let therm_rgb = fx_thermal_ramp(therm_t) + vec3<f32>(fx_dither_tri(cuv * res));
        col = fx_soft_shoulder(mix(col, clamp(therm_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), tmix));
    } else if (mode == 14) {
        // Clean 9-Tap Isotropic Gaussian Blur (<= 10 taps, zero ringing, bokeh highlight energy on DARK)
        let base_rad = select(clamp(scale * 11.0, 4.0, 22.0), clamp(fx.c5.x, 1.0, 24.0), has_v2 && fx.c5.x > 0.1);
        let rad = clamp(base_rad * (0.40 + 1.20 * param_a), 0.8, 24.0);
        let blurred = fx_gaussian_9(cuv, res, rad, param_b);
        col = fx_soft_shoulder(mix(col, blurred, clamp(0.35 + 0.65 * param_c, 0.0, 1.0)));
    } else if (mode == 15) {
        // Silky Satin Micro-Crystal Frosted Glass (9-tap IGN-jittered Poisson ring, <= 10 taps, zero sandy artifacts)
        let base_jit = select(clamp(scale * 0.62, 0.25, 1.0), clamp(fx.c5.y, 0.0, 1.0), has_v2 && fx.c5.y > 0.01);
        let jit = clamp(base_jit * (0.45 + 1.10 * param_a), 0.08, 1.25);
        let blur_r = (3.8 + 7.2 * jit) * (0.55 + 0.90 * param_b) * pxs;
        let ang0 = fx_ign(floor(cuv * res)) * 6.2831853;
        let micro_n = fx_vnoise2((cuv * res) / (3.5 * pxs)) - 0.5;
        let fuv = fx_mirror_uv(cuv + vec2<f32>(cos(ang0), sin(ang0)) * (micro_n * 2.2 * jit * pxs) / res);
        let frosted = fx_gaussian_9(fuv, res, blur_r / max(pxs, 1.0), 0.35);
        let f_lum = fx_luma(frosted);
        let dg = fx_dark_guard(f_lum);
        let crystal_sparkle = (fx_ign(floor(cuv * res) + vec2<f32>(11.0, 23.0)) - 0.5) * (0.022 * jit * dg);
        let satin_sheen = fx_sstep(0.28, 0.92, f_lum) * (0.12 * jit * (0.45 + 1.10 * param_c));
        col = fx_soft_shoulder(mix(frosted, vec3<f32>(0.90, 0.96, 1.0), satin_sheen) + vec3<f32>(crystal_sparkle));
    } else if (mode == 16) {
        // Razor-Sharp Focal Band Tilt-Shift (100% crisp focus zone + strong bokeh outer CoC, 9 taps)
        let base_focus = select(0.5, clamp(fx.c5.z, 0.0, 1.0), has_v2);
        let focus = clamp(base_focus + (param_a - 0.5), 0.08, 0.92);
        let band = select(0.18, clamp(fx.c9.w, 0.04, 0.45), has_v2 && fx.c9.w > 0.01);
        let eff_band = clamp(band * (0.45 + 0.70 * param_b), 0.04, 0.42);
        let dist_f = abs(cuv.y - focus);
        let blur_w = fx_sstep(eff_band, eff_band + 0.16, dist_f);
        if (blur_w > 0.001) {
            let max_rad = (20.0 + 18.0 * param_c) * scale;
            let safe_rad = min(blur_w * max_rad, max((dist_f - eff_band) * res.y * 0.60, 1.5));
            let blurred = fx_gaussian_9(cuv, res, max(safe_rad, 1.5), 0.65);
            let l = fx_luma(blurred);
            let sat = clamp(mix(vec3<f32>(l), blurred, 1.28), vec3<f32>(0.0), vec3<f32>(1.0));
            col = fx_soft_shoulder(mix(col, sat, blur_w));
        } else {
            // Subtle miniature clarity & vibrancy inside the razor-sharp focal band (zero blur!)
            let fl = fx_luma(col);
            col = fx_soft_shoulder(clamp(mix(vec3<f32>(fl), col, 1.16), vec3<f32>(0.0), vec3<f32>(1.0)));
        }
    } else if (mode == 17) {
        // Artifact-Free IGN-Jittered Radial / Zoom Blur (zero discrete moon/text ghosting, 9 taps)
        let base_rstr = select(clamp(scale * 0.50, 0.24, 0.92), clamp(fx.c5.w, 0.0, 1.0), has_v2 && fx.c5.w > 0.01);
        let rstr = clamp(base_rstr * (0.45 + 1.10 * param_a), 0.05, 1.15);
        let dir = cuv - vec2<f32>(0.5, 0.5);
        let clear_r = clamp(0.04 + 0.16 * param_b, 0.02, 0.28);
        let rad_mask = fx_sstep(clear_r, clear_r + 0.24, length(dir));
        if (rad_mask > 0.001) {
            let jit = fx_ign(floor(cuv * res));
            var acc = col * 1.15;
            var wsum = 1.15;
            for (var i = 1; i <= 8; i = i + 1) {
                let k = (f32(i) - 0.5 + (jit - 0.5) * 0.85) / 8.0;
                let w = 1.0 - k * 0.55;
                let ruv = fx_mirror_uv(cuv - dir * (k * rstr * 0.24 * rad_mask));
                acc = acc + fx_sample(ruv) * w;
                wsum = wsum + w;
            }
            let r_out = acc / max(wsum, 1e-4);
            col = fx_soft_shoulder(mix(col, r_out, rad_mask * clamp(0.40 + 0.60 * param_c, 0.0, 1.0)));
        }
    } else if (mode == 19) {
        // Cinema Kodak Vision3 Halation (8-tap IGN dual-ring red-orange edge scatter, 9 taps total, zero muddy wash)
        let base_hal = select(clamp(scale * 0.85, 0.45, 1.0), clamp(fx.c6.x, 0.0, 1.0), has_v2 && fx.c6.x > 0.01);
        let hal_s = clamp(base_hal * (0.45 + 1.10 * param_a), 0.08, 1.40);
        let r_scale = (0.55 + 0.90 * param_b) * scale * pxs;
        let ang = fx_ign(floor(cuv * res)) * 6.2831853;
        let ca = cos(ang);
        let sa = sin(ang);
        let ang2 = ang + 0.78539816;
        let ca2 = cos(ang2);
        let sa2 = sin(ang2);

        let r1 = vec2<f32>(5.5 * r_scale) / res;
        let r2 = vec2<f32>(14.5 * r_scale) / res;
        let v1a = vec2<f32>(ca, sa) * r1;
        let v1b = vec2<f32>(-sa, ca) * r1;
        let v2a = vec2<f32>(ca2, sa2) * r2;
        let v2b = vec2<f32>(-sa2, ca2) * r2;

        let s0 = fx_sample(fx_mirror_uv(cuv + v1a));
        let s1 = fx_sample(fx_mirror_uv(cuv - v1a));
        let s2 = fx_sample(fx_mirror_uv(cuv + v1b));
        let s3 = fx_sample(fx_mirror_uv(cuv - v1b));
        let t0 = fx_sample(fx_mirror_uv(cuv + v2a));
        let t1 = fx_sample(fx_mirror_uv(cuv - v2a));
        let t2 = fx_sample(fx_mirror_uv(cuv + v2b));
        let t3 = fx_sample(fx_mirror_uv(cuv - v2b));

        let l_c = fx_luma(col);
        let l_mean = (fx_luma(s0) + fx_luma(s1) + fx_luma(s2) + fx_luma(s3)
            + fx_luma(t0) + fx_luma(t1) + fx_luma(t2) + fx_luma(t3)) * 0.125;
        let hi_thr = clamp(0.38 + 0.44 * fx_sstep(0.38, 0.86, l_mean), 0.38, 0.82);

        let inner_hi = (fx_bright_pass(s0, hi_thr) + fx_bright_pass(s1, hi_thr)
            + fx_bright_pass(s2, hi_thr) + fx_bright_pass(s3, hi_thr)) * 0.25;
        let outer_hi = (fx_bright_pass(t0, hi_thr) + fx_bright_pass(t1, hi_thr)
            + fx_bright_pass(t2, hi_thr) + fx_bright_pass(t3, hi_thr)) * 0.25;
        let wide_hi = inner_hi * 0.58 + outer_hi * 0.42;
        let center_hi = fx_bright_pass(col, hi_thr);

        // Positive-difference edge scatter: spills rich Kodak Vision3 red-orange strictly onto the dark side of bright edges!
        let edge_spill = max(wide_hi - center_hi * 0.76, vec3<f32>(0.0));
        let edge_energy = max(edge_spill.r, max(edge_spill.g, edge_spill.b));
        let highkey = fx_sstep(0.58, 0.88, l_mean);
        let contrast_gate = mix(1.0, fx_sstep(0.08, 0.30, abs(fx_luma(wide_hi) - l_c)), highkey);
        let base_tint = select(vec3<f32>(1.0, 0.24, 0.05), fx.c12.xyz, has_v2 && dot(fx.c12.xyz, fx.c12.xyz) > 0.01);
        let warm_tint = mix(vec3<f32>(1.0, 0.36, 0.10), vec3<f32>(1.0, 0.14, 0.02), param_c);
        let h_tint = mix(base_tint, warm_tint, 0.50);
        let aura = (edge_spill * 0.60 + vec3<f32>(edge_energy) * 0.40) * h_tint * (hal_s * mix(3.45, 1.15, highkey) * contrast_gate);
        col = fx_soft_shoulder(col + aura);
    } else if (mode == 20) {
        // Filmic Orton Glow (9-tap IGN Gaussian + sharp HF detail restoration, <= 10 taps)
        let base_ort = select(clamp(scale * 0.72, 0.38, 1.0), clamp(fx.c6.y, 0.0, 1.0), has_v2 && fx.c6.y > 0.01);
        let ort = clamp(base_ort * (0.45 + 1.10 * param_a), 0.05, 1.0);
        let rad = clamp(7.2 * scale * (0.45 + 1.10 * param_b), 1.5, 18.0);
        let soft = fx_gaussian_9(cuv, res, rad, 0.25 + 0.55 * param_c);
        let soft_l = fx_luma(soft);
        let highkey = fx_sstep(0.58, 0.88, soft_l);
        let warm_hi = clamp(soft * vec3<f32>(1.05, 1.00, 0.94) * mix(1.18, 0.74, highkey), vec3<f32>(0.0), vec3<f32>(1.0));
        let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - warm_hi);
        let hf_detail = col - soft;
        let edge_keep = fx_sstep(0.025, 0.18, length(hf_detail));
        let blended = mix(col, screened, ort * mix(0.76, 0.38, highkey)) + hf_detail * (0.46 * edge_keep * ort);
        col = fx_soft_shoulder(clamp(blended, vec3<f32>(0.0), vec3<f32>(1.0)));
    } else if (mode == 21) {
        // Liquid Refraction (5-tap Catmull-Rom anti-blur + optical crest-only Fresnel prism, 7 taps total)
        let base_amp = select(clamp(scale * 0.62, 0.28, 1.0), clamp(fx.c6.z, 0.0, 1.0), has_v2 && fx.c6.z > 0.01);
        let amp = clamp(base_amp * (0.45 + 1.10 * param_a), 0.05, 1.25);
        let freq = 0.65 + 0.70 * param_c;
        let ph = wt_anim * 1.4 * speed;
        let wx = sin(cuv.y * 13.0 * freq + ph) * cos(cuv.x * 8.5 * freq - ph * 0.7);
        let wy = cos(cuv.x * 12.0 * freq - ph * 0.9) * sin(cuv.y * 9.5 * freq + ph * 0.6);
        let wave_v = vec2<f32>(wx, wy);
        let off_px = clamp(wave_v * (14.5 * amp * pxs), vec2<f32>(-20.0 * pxs), vec2<f32>(20.0 * pxs));
        let off = off_px / res;
        let crest = fx_sstep(0.45, 0.95, length(wave_v));
        let refr_uv = fx_mirror_uv(cuv + off);
        var refr = fx_sample_bicubic(refr_uv);
        let disp_amt = (0.10 * param_b * crest + 0.06 * chroma);
        if (disp_amt > 0.002) {
            let disp = off * disp_amt;
            let r_ch = fx_sample(fx_mirror_uv(refr_uv + disp)).r;
            let b_ch = fx_sample(fx_mirror_uv(refr_uv - disp)).b;
            refr = vec3<f32>(mix(refr.r, r_ch, crest), refr.g, mix(refr.b, b_ch, crest));
        }
        let r_lum = fx_luma(refr);
        let fresnel_spec = crest * crest * fx_dark_guard(r_lum) * (0.14 * amp);
        col = fx_soft_shoulder(mix(refr, vec3<f32>(0.95, 0.985, 1.0), fresnel_spec));
    } else if (mode == 22) {
        // Kaleidoscope (5-tap Catmull-Rom anti-blur + guarded atan2(0,0) + true deep blacks + optical seams, 6 taps max)
        let base_segs = select(6.0, clamp(fx.c6.w, 3.0, 16.0), has_v2 && fx.c6.w >= 3.0);
        let segs = clamp(floor(base_segs + (param_a - 0.5) * 10.0 + 0.5), 3.0, 16.0);
        let aspect = res.x / res.y;
        let zoom = 0.65 + 0.70 * param_c;
        let p = (cuv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0) / zoom;
        let rad = length(p);
        let sector = 6.2831853 / segs;
        let spin_phase = (param_b - 0.5) * 3.14159265 + wt_anim * 0.24 * speed * (0.45 + 1.10 * param_b);
        var ang = fx_safe_atan2(p.y, p.x) + spin_phase;
        ang = ang - floor(ang / sector) * sector;
        let folded = abs(ang - sector * 0.5);
        let kuv = fx_mirror_uv(vec2<f32>(0.5, 0.5) + vec2<f32>(cos(folded) * rad / aspect, sin(folded) * rad));
        var kcol = fx_sample_bicubic_rgb(kuv, chroma);

        // Tight 1.1px seam stabilization & subtle optical mirror bevel (zero milky black lift!)
        let seam_dist_px = min(folded, sector * 0.5 - folded) * rad * res.y;
        let hub_px = rad * res.y;
        let aa_w = max(1.0 - fx_sstep(0.0, 1.6 * pxs, hub_px), (1.0 - fx_sstep(0.0, 1.1 * pxs, seam_dist_px)) * 0.45);
        if (aa_w > 0.001) {
            let ang2 = clamp(folded + (0.85 * pxs) / max(rad * res.y, 1.5), 0.0, sector * 0.5);
            let kuv2 = fx_mirror_uv(vec2<f32>(0.5, 0.5) + vec2<f32>(cos(ang2) * rad / aspect, sin(ang2) * rad));
            kcol = mix(kcol, fx_sample(kuv2), aa_w * 0.40);
        }
        let k_l = fx_luma(kcol);
        let seam_glint = (1.0 - fx_sstep(0.0, 1.3 * pxs, seam_dist_px)) * fx_sstep(3.0 * pxs, 14.0 * pxs, hub_px) * 0.08 * fx_dark_guard(k_l);
        col = fx_soft_shoulder(clamp(mix(vec3<f32>(k_l), kcol, 1.08) + vec3<f32>(seam_glint), vec3<f32>(0.0), vec3<f32>(1.0)));
    } else if (mode == 23) {
        // VHS Tracking (razor-sharp Y luma + horizontal YIQ chroma lag + wt_anim static invariance, 4 taps)
        let base_vhs = select(clamp(scale * 0.78, 0.40, 1.0), clamp(fx.c7.x, 0.0, 1.0), has_v2 && fx.c7.x > 0.01);
        let vhs = clamp(base_vhs * (0.45 + 1.10 * param_a), 0.08, 1.25);
        let track_y = fract(wt_anim * 0.18 * speed + 0.32);
        let band = exp(-abs(cuv.y - track_y) * 26.0);
        let line_id = floor(cuv.y * res.y / max(3.0 * pxs, 2.0));
        let line_n = fx_hash(vec2<f32>(line_id, 11.1), wt_anim * speed) - 0.5;
        let jitter = (band * 0.026 + step(0.94, cuv.y) * 0.020 + line_n * 0.005) * vhs;
        let vuv = fx_mirror_uv(vec2<f32>(cuv.x + jitter, cuv.y));

        // Sharp Y luminance + 3-tap lagged horizontal YIQ chroma smear
        let c0 = fx_sample(vuv);
        let lag_step = (1.8 + 3.6 * vhs * (0.45 + 1.10 * param_b)) * pxs / res.x;
        let c1 = fx_sample(fx_mirror_uv(vuv + vec2<f32>(lag_step * 0.6, 0.0)));
        let c2 = fx_sample(fx_mirror_uv(vuv + vec2<f32>(lag_step * 1.4, 0.0)));
        let c3 = fx_sample(fx_mirror_uv(vuv - vec2<f32>(lag_step * 0.5, 0.0)));
        let y_sharp = dot(c0, vec3<f32>(0.299, 0.587, 0.114));
        let c_lag = c0 * 0.25 + c1 * 0.35 + c2 * 0.25 + c3 * 0.15;
        let i_lag = dot(c_lag, vec3<f32>(0.595716, -0.274453, -0.321263));
        let q_lag = dot(c_lag, vec3<f32>(0.211456, -0.522591, 0.311135));
        let yiq_rgb = clamp(vec3<f32>(
            y_sharp + 0.9563 * i_lag + 0.6210 * q_lag,
            y_sharp - 0.2721 * i_lag - 0.6474 * q_lag,
            y_sharp - 1.1070 * i_lag + 1.7046 * q_lag
        ), vec3<f32>(0.0), vec3<f32>(1.0));

        let scan_pitch = max(2.0 * pxs, 2.0);
        let scan_row = fract(cuv.y * res.y / scan_pitch);
        let scan = 1.0 - 0.16 * vhs * fx_sstep(0.35, 0.85, abs(scan_row - 0.5) * 2.0);
        let drop_cell = floor(cuv * res / vec2<f32>(6.0 * pxs, 1.5 * pxs));
        let drop_n = fx_hash(drop_cell, wt_anim * speed);
        let noise_amt = 0.45 + 1.10 * param_c;
        let static_band = band * vhs * noise_amt * 0.24 * fx_sstep(0.58, 0.92, drop_n);
        col = fx_soft_shoulder(yiq_rgb * scan + vec3<f32>(static_band));
    } else if (mode == 24) {
        // Digital Glitch (100% razor-sharp unglitched regions; crisp integer tear slices & RGB split STRICTLY inside active bands, 3 taps)
        let base_g = max(glitch, clamp(scale * 0.78, 0.42, 1.0));
        let g_amt = clamp(base_g * (0.45 + 1.10 * param_a), 0.10, 1.25);
        let rate_thr = clamp(0.84 - 0.24 * param_c, 0.56, 0.90);
        let coarse_band = floor(cuv.y * 14.0);
        let fine_slice = floor(cuv.y * 48.0);
        let bh = fx_hash(vec2<f32>(coarse_band, 5.3), wt_anim * 0.55 * speed + 1.7);
        let sh = fx_hash(vec2<f32>(fine_slice, 13.7), wt_anim * 0.85 * speed + 3.1);
        let in_band = step(rate_thr, bh);
        let in_slice = step(rate_thr + 0.04, sh) * (0.40 + 0.60 * in_band);
        let active_tear = clamp(max(in_band * 0.70, in_slice), 0.0, 1.0);
        if (active_tear > 0.001) {
            // Integer-snapped pixel tear so glitched bands stay crisp rather than bilinearly mushy!
            let raw_tear_px = ((sh - 0.5) * 32.0 * in_slice + (bh - 0.5) * 14.0 * in_band) * g_amt * pxs;
            let tear_px = floor(raw_tear_px + 0.5);
            let guv = fx_mirror_uv(vec2<f32>(cuv.x + tear_px / res.x, cuv.y));
            let g_col = fx_sample(guv);
            let split_px = floor((3.0 + 11.0 * g_amt * (0.45 + 1.10 * param_b)) * pxs * active_tear + 0.5);
            let dx = split_px / res.x;
            let r_ch = fx_sample(fx_mirror_uv(guv + vec2<f32>(dx, 0.0))).r;
            let b_ch = fx_sample(fx_mirror_uv(guv - vec2<f32>(dx, 0.0))).b;
            let split_rgb = vec3<f32>(r_ch, g_col.g, b_ch);
            // Subtle digital block luminance punch strictly inside active tear slices
            let blk = step(0.86, fx_hash(vec2<f32>(floor(cuv.x * 24.0), fine_slice), wt_anim * speed + 7.3)) * in_slice;
            let glitched = mix(split_rgb, vec3<f32>(split_rgb.b, split_rgb.r, split_rgb.g), blk * 0.55);
            col = fx_soft_shoulder(glitched);
        }
    } else if (mode == 25) {
        // Living Scene (Tier 1 smooth depth stratification + Tier 2 depth_tex hook, <= 10 taps):
        // Crisp 5-tap Catmull-Rom 3D depth-guided camera sway, gentle focal breathing zoom,
        // organic drifting volumetric mist, cinematic diagonal light wash, and ambient highlight shimmer (ZERO water ripples!).
        let amp = select(clamp(scale * 0.88, 0.40, 1.0), clamp(fx.c13.x, 0.0, 1.0), has_v2 && fx.c13.x > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let sweep_amp = select(0.62, clamp(fx.c15.x, 0.0, 1.0), has_v2 && fx.c15.x > 0.01);
        let depth_str = select(0.82, clamp(fx.c15.y, 0.0, 1.0), has_v2 && fx.c15.y > 0.01);
        let focus_plane = select(0.48, clamp(fx.c15.z, 0.0, 1.0), has_v2 && fx.c15.z > 0.01);
        let depth_mode = select(0.0, clamp(fx.c15.w, 0.0, 1.0), has_v2);

        let sem = fx_semantic_masks(cuv, res, horizon_in, col);
        let rigid = sem.x;
        let m_sky = sem.y;
        let horizon = select(0.56, clamp(horizon_in, 0.18, 0.85), horizon_in > 0.05);
        // Smooth spatially continuous depth for UV parallax (zero high-frequency pixel tearing on thin lines/cables).
        let smooth_pseudo_z = clamp(fx_sstep(0.08, 0.96, cuv.y), 0.0, 1.0);
        let z_depth = fx_sample_depth_map(cuv, smooth_pseudo_z, depth_mode);
        let rel_depth = z_depth - focus_plane;

        let phase = wt_anim * speed;
        let has_mouse = dot(frame.mouse, frame.mouse) > 0.0001;
        let mouse_off = select(vec2<f32>(0.0, 0.0), (frame.mouse - vec2<f32>(0.5, 0.5)) * 1.15, has_mouse);
        let orbit = vec2<f32>(sin(phase * 0.58) * 0.78 + sin(phase * 0.27 + 1.1) * 0.22, cos(phase * 0.44) * 0.48);
        let cam_pan = mouse_off + orbit * 0.82;
        let parallax = cam_pan * (rel_depth * 0.0092 * depth_str * amp);
        let breath = sin(phase * 0.48 + 0.4) * 0.0072 * amp;
        let dolly = (cuv - vec2<f32>(0.5, 0.5)) * (-breath * (0.45 + 0.55 * z_depth));
        let uv_off = clamp(parallax + dolly, vec2<f32>(-0.014, -0.014), vec2<f32>(0.014, 0.014));

        let luv = fx_mirror_uv(cuv + uv_off);
        var lcol = fx_sample_bicubic_rgb(luv, chroma);

        // Organic drifting volumetric mist + horizon atmospheric glow + cinematic diagonal light sweep + highlight shimmer
        let l_lum = fx_luma(lcol);
        let hi_damp = 1.0 - fx_sstep(0.76, 0.95, l_lum) * 0.76;
        let dark_lift = fx_sstep(0.03, 0.34, l_lum);

        let mist_a = fx_fbm3(cuv * vec2<f32>(2.3, 1.6) + vec2<f32>(phase * 0.092, -phase * 0.022));
        let mist_b = fx_fbm3(cuv * vec2<f32>(4.0, 2.6) + vec2<f32>(-phase * 0.062, phase * 0.016));
        let mist_density = fx_sstep(0.34, 0.82, mist_a * 0.65 + mist_b * 0.35);
        let horizon_band = exp(-abs(cuv.y - horizon) * 3.8) * (1.0 - z_depth * 0.42);
        let atmo_mask = clamp(max(m_sky * 0.72, horizon_band * 0.94) * (1.0 - rigid * 0.32), 0.0, 1.0);
        let atmo_col = mix(vec3<f32>(0.52, 0.74, 1.0), vec3<f32>(1.0, 0.91, 0.74), fx_sstep(0.16, 0.56, l_lum));
        lcol = lcol + atmo_col * (0.105 * amp * atmo_mask * mist_density * hi_damp);

        let diag_coord = cuv.x * 0.74 + cuv.y * 0.46;
        let sweep_c = 0.50 + 0.44 * sin(phase * 0.42 - 0.5);
        let sweep_band = exp(-abs(diag_coord - sweep_c) * 4.2);
        let sweep_k = sweep_band * (0.68 + 0.32 * mist_a) * sweep_amp * amp * hi_damp;
        lcol = lcol + lcol * (sweep_k * (0.15 + 0.12 * dark_lift)) + atmo_col * (sweep_k * (0.055 + 0.045 * dark_lift));

        let hi_mask = fx_sstep(0.56, 0.90, l_lum) * (1.0 - fx_sstep(0.92, 0.99, l_lum) * 0.65);
        let shimmer = (0.5 + 0.5 * sin(phase * 1.45 + cuv.x * 5.0 - cuv.y * 3.5 + mist_b * 3.8)) * hi_mask;
        lcol = lcol + (lcol * 0.65 + atmo_col * 0.35) * (0.095 * amp * shimmer * hi_damp);
        col = fx_soft_shoulder(lcol);
    } else if (mode == 26) {
        // Water Flow (7 taps): horizon-gated Catmull-Rom directional advection + Fresnel caustic shimmer on DARK & BRIGHT.
        let amp = select(clamp(scale * 0.90, 0.42, 1.0), clamp(fx.c13.y, 0.0, 1.0), has_v2 && fx.c13.y > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let horizon = select(0.58, clamp(horizon_in, 0.18, 0.85), horizon_in > 0.05);
        let w_mask = fx_sstep(horizon - 0.03, horizon + 0.09, cuv.y);
        if (w_mask > 0.001) {
            let w_eval = fx_living_water_eval(cuv, wt_anim, speed, amp, horizon, w_mask);
            let wuv = fx_mirror_uv(cuv + w_eval.xy);
            let wcol = fx_sample_bicubic_rgb(wuv, chroma);
            let w_lum = fx_luma(wcol);
            // Sample upper horizon sky/city light to drive physical Fresnel caustic shimmer even on dark water.
            let refl_src = fx_sample(fx_mirror_uv(vec2<f32>(cuv.x + w_eval.x * 2.5, max(horizon - 0.14, 0.05))));
            let refl_tint = mix(vec3<f32>(0.48, 0.76, 1.0), clamp(refl_src * 1.45 + vec3<f32>(0.18), vec3<f32>(0.0), vec3<f32>(1.0)), 0.55);
            let hi_damp = 1.0 - fx_sstep(0.78, 0.96, w_lum) * 0.65;
            let fresnel = (0.38 + 0.62 * fx_sstep(horizon, 1.0, cuv.y)) * w_eval.z * hi_damp;
            col = fx_soft_shoulder(wcol + refl_tint * (fresnel * 0.68));
        }
    } else if (mode == 27) {
        // Sunbeams (10 taps): crisp volumetric crepuscular light shafts visible on DARK & BRIGHT without washing blacks.
        let amp = select(clamp(scale * 0.90, 0.42, 1.0), clamp(fx.c13.z, 0.0, 1.0), has_v2 && fx.c13.z > 0.01);
        let rays = fx_living_sunbeams_eval(cuv, res, wt_anim, speed, amp);
        col = fx_soft_shoulder(vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - rays));
    } else if (mode == 28) {
        // Breeze (7 taps): crisp Catmull-Rom multi-harmonic foliage/cloth sway, zero moire mask blobs, Tier-2 depth hook.
        let amp = select(clamp(scale * 0.90, 0.42, 1.0), clamp(fx.c13.w, 0.0, 1.0), has_v2 && fx.c13.w > 0.01);
        let horizon_in = select(0.0, fx.c14.z, has_v2);
        let depth_mode = select(0.0, clamp(fx.c15.w, 0.0, 1.0), has_v2);
        let horizon = select(0.58, clamp(horizon_in, 0.18, 0.85), horizon_in > 0.05);
        let pseudo_z = clamp(fx_sstep(0.10, 0.95, cuv.y) * 0.80, 0.0, 1.0);
        let z_depth = fx_sample_depth_map(cuv, pseudo_z, depth_mode);

        // Smooth spatial wind envelope (anchored smoothly at ground/bottom, zero per-pixel noisy mask tearing!)
        let root_anchor = 1.0 - fx_sstep(0.76, 1.0, cuv.y) * 0.78;
        let foliage_boost = 1.0 + 0.35 * fx_sstep(0.01, 0.15, col.g - max(col.r * 0.88, col.b * 0.96));
        let canopy_env = clamp((0.55 + 0.45 * (1.0 - fx_sstep(horizon - 0.12, horizon + 0.30, cuv.y))) * root_anchor * foliage_boost, 0.0, 1.0);
        let depth_mod = select(1.0, 1.0 - fx_sstep(0.68, 0.96, z_depth) * 0.50, depth_mode >= 0.5);

        let gust_ph = cuv.x * 2.6 - wt_anim * 0.85 * speed + fx_vnoise2(cuv * 2.2 + vec2<f32>(-wt_anim * 0.28 * speed, 0.0)) * 2.0;
        let gust_env = 0.52 + 0.48 * sin(gust_ph);
        let sway_x = (sin(gust_ph * 1.45 + cuv.y * 3.6) * 0.68 + sin(cuv.y * 10.5 - wt_anim * 2.2 * speed + cuv.x * 5.2) * 0.32) * gust_env;
        let sway_y = cos(gust_ph * 1.15 - cuv.x * 3.8) * 0.30 * gust_env;
        let off = clamp(vec2<f32>(sway_x, sway_y) * (0.0062 * amp * canopy_env * depth_mod), vec2<f32>(-0.007), vec2<f32>(0.007));
        let buv = fx_mirror_uv(cuv + off);
        let bcol = fx_sample_bicubic_rgb(buv, chroma);
        let dapple = 1.0 + (gust_env - 0.5) * (0.055 * amp * canopy_env * fx_dark_guard(fx_luma(bcol)));
        col = fx_soft_shoulder(bcol * dapple);
    } else if (mode == 29) {
        // Particles (4 taps): crisp multi-depth luminous bokeh & dust motes visible on DARK & BRIGHT.
        let amp = select(clamp(scale * 0.90, 0.42, 1.0), clamp(fx.c14.x, 0.0, 1.0), has_v2 && fx.c14.x > 0.01);
        let kind_in = select(0.0, fx.c14.w, has_v2);
        let parts = fx_living_particles_eval(cuv, res, wt_anim, speed, amp, kind_in, pal_id, col);
        col = fx_soft_shoulder(vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - parts));
    } else if (mode == 30) {
        // Twinkle (9 taps): crisp 4-point diffraction star glints on highlights + pinpoint stardust on DARK & BRIGHT.
        let amp = select(clamp(scale * 0.90, 0.42, 1.0), clamp(fx.c14.y, 0.0, 1.0), has_v2 && fx.c14.y > 0.01);
        let tw = fx_living_twinkle_eval(cuv, res, wt_anim, speed, amp, col);
        col = fx_soft_shoulder(col + tw);
    }

    if (mode != 3 && mode != 4 && mode != 7 && mode != 8 && mode != 9 && mode != 29 && pal_id != 0) {
        col = fx_palette_map(col, pal_id, tint);
    }

    if (bloom > 0.0001) {
        let base_thr = select(0.42, fx.c12.w, has_v2 && fx.c12.w > 0.05);
        let thr = select(base_thr, clamp(0.18 + 0.58 * param_b, 0.18, 0.82), mode == 18);
        let b_rad = select(1.0, 0.65 + 0.90 * param_c, mode == 18);
        let b_add = fx_bloom_tap(suv, res, bloom, thr, b_rad);
        col = fx_soft_shoulder(col + b_add);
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
    let eff_tint = select(tint, vec3<f32>(1.0), dot(tint, tint) < 1e-6);
    col = col * eff_tint;
    col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));

    if (split_on >= 0.5) {
        if (uv.x < split_pos) {
            col = fx_sample(uv);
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

/// True if legacy `mode` consumes `fx_sample_depth_map` (Tier-2 AI depth map at `@binding(4)`).
pub const fn legacy_mode_uses_depth(mode: FxMode) -> bool {
    matches!(mode, FxMode::LivingScene | FxMode::Breeze)
}

fn legacy_helpers_wgsl() -> &'static str {
    let pos = FX_WGSL_BODY
        .find("\nfn fx_fs_main(")
        .expect("canonical FX_WGSL_BODY must define fx_fs_main");
    &FX_WGSL_BODY[..pos]
}

fn legacy_entry_points_wgsl() -> &'static str {
    let pos = FX_WGSL_BODY
        .find("\n@vertex\nfn fx_vs(")
        .expect("canonical FX_WGSL_BODY must define fx_vs");
    &FX_WGSL_BODY[pos..]
}

fn extract_legacy_mode_branch(mode: FxMode) -> Option<&'static str> {
    if mode.is_modular() || matches!(mode, FxMode::None | FxMode::Bloom) {
        return None;
    }
    let marker = match mode {
        FxMode::Ascii => "    if (mode == 1) {\n".to_owned(),
        FxMode::Halftone => "    } else if (mode == 2 || mode == 6) {\n".to_owned(),
        other => format!("    }} else if (mode == {}) {{\n", other.code()),
    };
    let start_hdr = FX_WGSL_BODY
        .find(&marker)
        .unwrap_or_else(|| panic!("missing legacy WGSL branch for {}", mode.slug()));
    let body_start = start_hdr + marker.len();
    let tail = &FX_WGSL_BODY[body_start..];
    let body_len = tail
        .find("\n    } else if (mode == ")
        .or_else(|| tail.find("\n    }\n\n    if (mode != 3"))
        .unwrap_or_else(|| panic!("unterminated legacy WGSL branch for {}", mode.slug()));
    Some(&tail[..body_len])
}

fn emit_single_legacy_fs_main(mode: FxMode) -> String {
    let branch = extract_legacy_mode_branch(mode);
    let uses = |ident: &str| branch.is_some_and(|b| fx_pack::wgsl_contains_ident(b, ident));
    let need_density = uses("density");
    let need_scale = mode == FxMode::Bloom || uses("scale");
    let need_bsize = mode == FxMode::BayerDither || uses("bsize");
    let need_mixv = uses("mixv");
    let need_pxs = uses("pxs");
    let need_cuv = uses("cuv");
    let need_motion = uses("motion") || uses("wt_anim");
    let need_wt_anim = uses("wt_anim");
    let need_param_a = mode == FxMode::Bloom || uses("param_a");
    let need_param_b = mode == FxMode::Bloom || uses("param_b");
    let need_param_c = mode == FxMode::Bloom || uses("param_c");

    let mut s = String::with_capacity(4096);
    s.push_str(
        "fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> {\n\
         \x20   let res = max(frame.resolution, vec2<f32>(1.0, 1.0));\n\
         \x20   let wt = fx_wrap_time(frame.time);\n",
    );
    if need_density {
        s.push_str("    let density = max(fx.c0.y, 1.0);\n");
    }
    if need_scale {
        s.push_str("    let scale = max(fx.c0.z, 0.01);\n");
    }
    if need_bsize {
        s.push_str(
            "    var bsize = i32(floor(fx.c0.w + 0.5));\n\
             \x20   if (bsize <= 2) { bsize = 2; } else if (bsize <= 4) { bsize = 4; } else { bsize = 8; }\n",
        );
    }
    s.push_str(
        "    let pal_id = i32(floor(fx.c1.x + 0.5));\n\
         \x20   let crt = clamp(fx.c1.y, 0.0, 1.0);\n\
         \x20   let chroma = clamp(fx.c1.z, 0.0, 1.0);\n\
         \x20   let grain = clamp(fx.c1.w, 0.0, 1.0);\n\
         \x20   let split_on = fx.c2.x;\n\
         \x20   let split_pos = clamp(fx.c2.y, 0.0, 1.0);\n",
    );
    if need_mixv {
        s.push_str("    let mixv = clamp(fx.c2.z, 0.0, 1.0);\n");
    }
    s.push_str(
        "    let contrast = clamp(fx.c2.w, 0.5, 2.0);\n\
         \x20   let tint = clamp(fx.c3.xyz, vec3<f32>(0.0), vec3<f32>(1.0));\n\n\
         \x20   let has_v2 = fx.c8.w >= 0.5;\n\
         \x20   let packed_low16 = max(fx.c3.w, 0.0) - floor(max(fx.c3.w, 0.0) / 65536.0) * 65536.0;\n\
         \x20   let legacy_bloom = clamp((packed_low16 - floor(packed_low16 / 256.0) * 256.0) / 255.0, 0.0, 1.0);\n\
         \x20   let legacy_glitch = clamp(floor(packed_low16 / 256.0) / 255.0, 0.0, 1.0);\n\n",
    );
    if mode == FxMode::Bloom {
        s.push_str(
            "    let param_a = select(0.5, clamp(fx.c14.w, 0.0, 1.0), has_v2);\n\
             \x20   let param_b = select(0.5, clamp(fx.c15.x, 0.0, 1.0), has_v2);\n\
             \x20   let param_c = select(0.5, clamp(fx.c15.y, 0.0, 1.0), has_v2);\n\
             \x20   var bloom = select(legacy_bloom, clamp(fx.c4.x, 0.0, 1.0), has_v2);\n\
             \x20   bloom = max(bloom, clamp(scale * (0.45 + 0.90 * param_a), 0.35, 1.0));\n",
        );
    } else {
        s.push_str("    let bloom = select(legacy_bloom, clamp(fx.c4.x, 0.0, 1.0), has_v2);\n");
        if need_param_a {
            s.push_str("    let param_a = select(0.5, clamp(fx.c14.w, 0.0, 1.0), has_v2);\n");
        }
        if need_param_b {
            s.push_str("    let param_b = select(0.5, clamp(fx.c15.x, 0.0, 1.0), has_v2);\n");
        }
        if need_param_c {
            s.push_str("    let param_c = select(0.5, clamp(fx.c15.y, 0.0, 1.0), has_v2);\n");
        }
    }
    s.push_str(
        "    let glitch = select(legacy_glitch, clamp(fx.c4.y, 0.0, 1.0), has_v2);\n\
         \x20   let vignette = select(0.0, clamp(fx.c4.z, 0.0, 1.0), has_v2);\n\
         \x20   let speed = select(1.0, max(fx.c8.z, 0.1), has_v2);\n",
    );
    if need_motion {
        s.push_str("    let motion = select(0.65, clamp(fx.c10.w, 0.0, 1.0), has_v2);\n");
    }
    if need_wt_anim {
        s.push_str("    let wt_anim = wt * select(0.0, 1.0, motion > 0.0001);\n");
    }
    s.push_str(
        "\n\
         \x20   var suv = uv;\n\
         \x20   var inb = 1.0;\n\
         \x20   var r2 = 0.0;\n\
         \x20   if (crt > 0.0001) {\n\
         \x20       let cc0 = uv - vec2<f32>(0.5, 0.5);\n\
         \x20       r2 = dot(cc0, cc0);\n\
         \x20       suv = vec2<f32>(0.5, 0.5) + cc0 * (1.0 + 0.12 * crt * r2);\n\
         \x20       inb = step(0.0, suv.x) * step(suv.x, 1.0) * step(0.0, suv.y) * step(suv.y, 1.0);\n\
         \x20   }\n\n",
    );
    if mode != FxMode::Glitch {
        s.push_str(
            "    if (glitch > 0.0001) {\n\
             \x20       let slice_y = floor(suv.y * 28.0);\n\
             \x20       let sh = fx_hash(vec2<f32>(slice_y, 3.7), wt * 0.7 * speed);\n\
             \x20       if (sh > 0.68) {\n\
             \x20           let g_shift = (sh - 0.84) * 0.22 * glitch;\n\
             \x20           suv.x = fx_mirror_uv(vec2<f32>(suv.x + g_shift, suv.y)).x;\n\
             \x20       }\n\
             \x20   }\n\n",
        );
    }
    if need_pxs {
        s.push_str("    let pxs = fx_px_scale();\n");
    }
    if mode != FxMode::Glitch {
        s.push_str("    var col = fx_sample_rgb(suv, chroma + glitch * 0.55);\n");
    } else {
        s.push_str("    var col = fx_sample_rgb(suv, chroma);\n");
    }
    if need_cuv {
        s.push_str("    let cuv = clamp(suv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));\n");
    }
    s.push('\n');

    if let Some(body) = branch {
        s.push_str("    {\n");
        s.push_str(body);
        s.push_str("\n    }\n\n");
    }

    match mode {
        FxMode::BayerDither
        | FxMode::RetroQuantize
        | FxMode::BlueNoiseDither
        | FxMode::PixelArt
        | FxMode::MatrixRain
        | FxMode::Particles => {}
        _ => {
            s.push_str(
                "    if (pal_id != 0) {\n\
                 \x20       col = fx_palette_map(col, pal_id, tint);\n\
                 \x20   }\n\n",
            );
        }
    }

    let thr_line = if mode == FxMode::Bloom {
        "        let thr = clamp(0.18 + 0.58 * param_b, 0.18, 0.82);\n        let b_rad = 0.65 + 0.90 * param_c;\n"
    } else {
        "        let thr = select(0.42, fx.c12.w, has_v2 && fx.c12.w > 0.05);\n        let b_rad = 1.0;\n"
    };
    s.push_str("    if (bloom > 0.0001) {\n");
    s.push_str(thr_line);
    s.push_str(
        "        let b_add = fx_bloom_tap(suv, res, bloom, thr, b_rad);\n\
         \x20       col = fx_soft_shoulder(col + b_add);\n\
         \x20   }\n\n\
         \x20   if (crt > 0.0001) {\n\
         \x20       let scan = 0.5 + 0.5 * sin(suv.y * res.y * 2.0943951);\n\
         \x20       col = col * (1.0 - crt * 0.28 * (1.0 - scan));\n\
         \x20       let pxi = u32(floor(clamp(suv.x, 0.0, 1.0) * res.x));\n\
         \x20       let pm = pxi - (pxi / 3u) * 3u;\n\
         \x20       let pmask = vec3<f32>(\n\
         \x20           select(0.96, 1.06, pm == 0u),\n\
         \x20           select(0.96, 1.06, pm == 1u),\n\
         \x20           select(0.96, 1.06, pm == 2u)\n\
         \x20       );\n\
         \x20       col = col * mix(vec3<f32>(1.0), pmask, crt * 0.6);\n\
         \x20       col = col * clamp(1.0 - crt * 0.5 * r2, 0.0, 1.0);\n\
         \x20       col = col * inb;\n\
         \x20   }\n\n\
         \x20   if (grain > 0.0001) {\n\
         \x20       let gp = floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res);\n\
         \x20       let gr = fx_hash(gp, wt) - 0.5;\n\
         \x20       col = col + vec3<f32>(gr) * (grain * 0.35);\n\
         \x20   }\n\n\
         \x20   if (vignette > 0.0001) {\n\
         \x20       let vc = uv - vec2<f32>(0.5, 0.5);\n\
         \x20       let vmask = clamp(1.0 - dot(vc, vc) * (1.85 * vignette), 0.15, 1.0);\n\
         \x20       col = col * vmask;\n\
         \x20   }\n\n\
         \x20   col = (col - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5);\n\
         \x20   let eff_tint = select(tint, vec3<f32>(1.0), dot(tint, tint) < 1e-6);\n\
         \x20   col = col * eff_tint;\n\
         \x20   col = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));\n\n\
         \x20   if (split_on >= 0.5) {\n\
         \x20       if (uv.x < split_pos) {\n\
         \x20           col = fx_sample(uv);\n\
         \x20       }\n\
         \x20       if (u32(floor(uv.x * res.x)) == u32(floor(clamp(split_pos, 0.0, 0.9999) * res.x))) {\n\
         \x20           col = vec3<f32>(1.0, 1.0, 1.0);\n\
         \x20       }\n\
         \x20   }\n\
         \x20   return col;\n\
         }\n",
    );
    s
}

fn assemble_legacy_fx_mode_wgsl(mode: FxMode, with_depth: bool) -> String {
    let eff_depth = with_depth && legacy_mode_uses_depth(mode);
    let depth_hdr = if eff_depth {
        FX_DEPTH_HEADER_TIER2
    } else {
        FX_DEPTH_HEADER_TIER1
    };
    let mut helpers_all = String::with_capacity(depth_hdr.len() + legacy_helpers_wgsl().len() + 4);
    helpers_all.push_str(depth_hdr);
    helpers_all.push('\n');
    helpers_all.push_str(legacy_helpers_wgsl());

    let fs_main = emit_single_legacy_fs_main(mode);
    let entry_pts = legacy_entry_points_wgsl();
    let pruned_helpers = fx_pack::prune_wgsl_helpers(&helpers_all, &[&fs_main, entry_pts]);

    let mut out = String::with_capacity(
        FX_WGSL_BINDINGS_BASE.len() + pruned_helpers.len() + fs_main.len() + entry_pts.len() + 640,
    );
    out.push_str("// MIT — Rastra v2.4 Single-Mode Pruned Legacy GPU FX Post-Pass\n");
    out.push_str(
        "struct Frame {\n    resolution: vec2<f32>,\n    time: f32,\n    dt: f32,\n    mouse: vec2<f32>,\n    speed: f32,\n    pad: f32,\n};\n\n",
    );
    out.push_str(&emit_fx_params_wgsl_struct());
    out.push_str(FX_WGSL_BINDINGS_BASE);
    out.push_str(&pruned_helpers);
    out.push('\n');
    out.push_str(&fs_main);
    out.push_str(entry_pts);
    out
}

/// Compile any legacy FX WGSL source via `naga` to Metal Shading Language 2.4 (`fx_vs`/`fx_fs`).
pub fn compile_legacy_fx_msl(wgsl: &str, with_depth: bool) -> Result<String, ShaderError> {
    if with_depth {
        compile_modular_fx_msl(wgsl)
    } else {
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
        compile_wgsl_to_msl_with_map(wgsl, &["fx_vs", "fx_fs"], &resources)
    }
}

/// Compile any legacy FX WGSL source via `naga` to D3D11 HLSL SM 5.0 (`fx_vs`/`fx_fs`).
pub fn compile_legacy_fx_hlsl(wgsl: &str, with_depth: bool) -> Result<String, ShaderError> {
    if with_depth {
        compile_modular_fx_hlsl(wgsl)
    } else {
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
        compile_wgsl_to_hlsl_with_map(wgsl, &bindings, false)
    }
}

/// Return lean, single-mode pruned WGSL source for `mode` and depth tier:
/// modular (`fx_std + modes/<slug> + fx_post`) for `mode >= 31`, or pruned single-mode
/// legacy FX WGSL for `mode <= 30`.
pub fn generate_fx_wgsl_for_mode_with_depth(mode: FxMode, with_depth: bool) -> String {
    if mode.is_modular() {
        fx_pack::assemble_modular_fx_wgsl(mode.slug())
            .unwrap_or_else(|| panic!("missing modular FX WGSL for {}", mode.slug()))
    } else {
        assemble_legacy_fx_mode_wgsl(mode, with_depth)
    }
}

/// Return lean, single-mode pruned WGSL source for `mode` (Tier-1 1-texture ABI for legacy modes).
pub fn generate_fx_wgsl_for_mode(mode: FxMode) -> String {
    generate_fx_wgsl_for_mode_with_depth(mode, false)
}

static CACHED_MODE_MSL: OnceLock<Mutex<HashMap<(FxMode, bool), String>>> = OnceLock::new();
static CACHED_MODE_HLSL: OnceLock<Mutex<HashMap<(FxMode, bool), String>>> = OnceLock::new();

/// Generate (cached per-mode) Metal Shading Language 2.4 source for `mode` and depth tier.
pub fn generate_fx_msl_for_mode_with_depth(mode: FxMode, with_depth: bool) -> String {
    let eff_depth = !mode.is_modular() && with_depth && legacy_mode_uses_depth(mode);
    let key = (mode, eff_depth);
    let cache = CACHED_MODE_MSL.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }
    let wgsl = generate_fx_wgsl_for_mode_with_depth(mode, eff_depth);
    let msl = if mode.is_modular() {
        compile_modular_fx_msl(&wgsl)
    } else {
        compile_legacy_fx_msl(&wgsl, eff_depth)
    }
    .unwrap_or_else(|e| panic!("FX WGSL for {} failed MSL compile: {e}", mode.slug()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(key, msl.clone());
    msl
}

/// Generate (cached per-mode) D3D11 HLSL SM 5.0 source for `mode` and depth tier.
pub fn generate_fx_hlsl_for_mode_with_depth(mode: FxMode, with_depth: bool) -> String {
    let eff_depth = !mode.is_modular() && with_depth && legacy_mode_uses_depth(mode);
    let key = (mode, eff_depth);
    let cache = CACHED_MODE_HLSL.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }
    let wgsl = generate_fx_wgsl_for_mode_with_depth(mode, eff_depth);
    let hlsl = if mode.is_modular() {
        compile_modular_fx_hlsl(&wgsl)
    } else {
        compile_legacy_fx_hlsl(&wgsl, eff_depth)
    }
    .unwrap_or_else(|e| panic!("FX WGSL for {} failed HLSL compile: {e}", mode.slug()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(key, hlsl.clone());
    hlsl
}

/// Generate (cached per-mode) Metal Shading Language 2.4 source for `mode`.
pub fn generate_fx_msl_for_mode(mode: FxMode) -> String {
    generate_fx_msl_for_mode_with_depth(mode, false)
}

/// Generate (cached per-mode) D3D11 HLSL SM 5.0 source for `mode`.
pub fn generate_fx_hlsl_for_mode(mode: FxMode) -> String {
    generate_fx_hlsl_for_mode_with_depth(mode, false)
}

/// Generate the FX post-pass shader for `mode`, target OS, and depth tier.
pub fn generate_fx_shader_for_mode(mode: FxMode, is_windows: bool, with_depth: bool) -> String {
    if is_windows {
        generate_fx_hlsl_for_mode_with_depth(mode, with_depth)
    } else {
        generate_fx_msl_for_mode_with_depth(mode, with_depth)
    }
}

/// Generate the FX post-pass shader for a full `FxConfigV2`, honoring `None + matrix_rain -> MatrixRain`.
pub fn generate_fx_shader_for_v2(v2: &FxConfigV2, is_windows: bool, with_depth: bool) -> String {
    generate_fx_shader_for_mode(v2.effective_mode(), is_windows, with_depth)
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
    fn legacy_wgsl_wave_e_helpers_mode24_and_hygiene() {
        for wgsl in [generate_fx_wgsl(), generate_fx_wgsl_with_depth()] {
            for needle in [
                "fn fx_sstep(",
                "fn fx_adaptive_exposure(",
                "fn fx_bright_pass(",
                "fn fx_local_bloom(",
                "fn fx_overlay_composite(",
                "fn fx_paper_substrate(",
                "fn fx_mirror_uv(",
                "fn fx_mix_oklab(",
                "else if (mode == 24)",
            ] {
                assert!(wgsl.contains(needle), "legacy WGSL missing {needle}");
            }
            assert!(!wgsl.contains("smoothstep("), "legacy WGSL must use fx_sstep instead of raw smoothstep");
            assert!(!wgsl.contains("pow("), "legacy WGSL must not contain raw pow");
            assert!(!wgsl.contains("textureSample("), "legacy WGSL must not contain raw textureSample");
        }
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

    #[test]
    fn glyph_pack_and_bayer8_match_legacy_tables_100_percent() {
        const LEGACY_GLYPHS: [u32; 70] = [
            0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 4,
            0, 0, 4, 0, 0, 4, 0,
            0, 0, 0, 14, 0, 0, 0,
            0, 0, 14, 0, 14, 0, 0,
            0, 4, 4, 31, 4, 4, 0,
            0, 4, 21, 14, 21, 4, 0,
            0, 10, 31, 10, 31, 10, 0,
            17, 2, 4, 4, 8, 17, 0,
            14, 17, 23, 21, 23, 17, 14,
        ];
        const LEGACY_BAYER8: [u32; 64] = [
            0, 32, 8, 40, 2, 34, 10, 42,
            48, 16, 56, 24, 50, 18, 58, 26,
            12, 44, 4, 36, 14, 46, 6, 38,
            60, 28, 52, 20, 62, 30, 54, 22,
            3, 35, 11, 43, 1, 33, 9, 41,
            51, 19, 59, 27, 49, 17, 57, 25,
            15, 47, 7, 39, 13, 45, 5, 37,
            63, 31, 55, 23, 61, 29, 53, 21,
        ];
        fn glyph_pack(id: u32) -> (u32, u32) {
            match id.min(9) {
                0 => (0, 0),
                1 => (0, 4),
                2 => (0x08001000, 0),
                3 => (0x00070000, 0),
                4 => (0x00e03800, 0),
                5 => (0x084f9080, 0),
                6 => (0x09575480, 0),
                7 => (0x15f57d40, 0),
                8 => (0x22821051, 0),
                _ => (0x237ade2e, 14),
            }
        }
        fn unpack_row(g: (u32, u32), row: u32) -> u32 {
            let r = row.min(6);
            if r == 6 { g.1 } else { (g.0 >> (5 * r)) & 31 }
        }
        fn bayer_pair(x: u32, y: u32) -> u32 {
            (((x ^ y) & 1) << 1) | (y & 1)
        }
        fn bayer8(idx: u32) -> u32 {
            let i = idx.min(63);
            let x = i & 7;
            let y = i >> 3;
            (bayer_pair(x, y) << 4)
                | (bayer_pair(x >> 1, y >> 1) << 2)
                | bayer_pair(x >> 2, y >> 2)
        }

        for (idx, &expected) in LEGACY_GLYPHS.iter().enumerate() {
            let i = idx as u32;
            assert_eq!(
                unpack_row(glyph_pack(i / 7), i % 7),
                expected,
                "glyph mismatch at idx={idx}"
            );
        }
        for (idx, &expected) in LEGACY_BAYER8.iter().enumerate() {
            assert_eq!(
                bayer8(idx as u32),
                expected,
                "bayer8 mismatch at idx={idx}"
            );
        }
        for wgsl in [generate_fx_wgsl(), generate_fx_wgsl_with_depth()] {
            assert!(wgsl.contains("fn fx_glyph_pack("));
            assert!(wgsl.contains("fn fx_unpack_row("));
            assert!(wgsl.contains("fn fx_bayer_pair("));
            assert!(wgsl.contains("fn fx_pal_step("));
            assert!(!wgsl.contains("array<"), "legacy WGSL must have zero local arrays");
        }
    }

    #[test]
    fn single_mode_legacy_30_fx_prune_helpers_and_compile_tier1_and_tier2() {
        assert_eq!(FxMode::LEGACY_MODES.len(), 29);
        let mono_hlsl_len = generate_fx_hlsl().len();

        let all_legacy: Vec<FxMode> = std::iter::once(FxMode::None)
            .chain(FxMode::LEGACY_MODES.iter().copied())
            .collect();
        assert_eq!(all_legacy.len(), 30);

        for mode in all_legacy {
            assert!(!mode.is_modular(), "{} must keep is_modular() == false", mode.slug());
            let wgsl = generate_fx_wgsl_for_mode(mode);
            let msl = generate_fx_msl_for_mode(mode);
            let hlsl = generate_fx_hlsl_for_mode(mode);

            assert!(
                hlsl.len() < 48_000 && hlsl.len() * 2 < mono_hlsl_len,
                "{}: single-mode HLSL too large ({} B vs mono {} B)",
                mode.slug(),
                hlsl.len(),
                mono_hlsl_len
            );
            assert!(
                msl.len() < 48_000,
                "{}: single-mode MSL too large ({} B)",
                mode.slug(),
                msl.len()
            );
            assert!(msl.contains("fx_vs") && msl.contains("fx_fs") && msl.contains("fx_fs_main"));
            assert!(hlsl.contains("fx_vs") && hlsl.contains("fx_fs"));
            assert!(!msl.contains("texture(1)"), "{}: Tier-1 MSL must not bind texture(1)", mode.slug());
            assert!(!hlsl.contains("register(t1)"), "{}: Tier-1 HLSL must not bind t1", mode.slug());

            // Unused heavy helpers must be pruned away from simple modes like None / Halftone / Bloom.
            if matches!(mode, FxMode::None | FxMode::Halftone | FxMode::Bloom) {
                assert!(!wgsl.contains("fn fx_living_twinkle_eval("));
                assert!(!wgsl.contains("fn fx_living_particles_eval("));
                assert!(!wgsl.contains("fn fx_matrix_glyph_aa("));
            }
            if mode == FxMode::Particles {
                assert!(!wgsl.contains("fn fx_palette_map("));
            }
            // Verify zero unused prologue bindings in `fx_fs_main` (prevents `-Werror,-Wunused-variable`
            // on macOS `xcrun metal -Wall -Werror` because naga emits named WGSL `let`s in MSL).
            let fs_main_src = &wgsl[wgsl.find("fn fx_fs_main(").expect("fx_fs_main")..];
            for var_name in [
                "res",
                "wt",
                "density",
                "scale",
                "bsize",
                "pal_id",
                "crt",
                "chroma",
                "grain",
                "split_on",
                "split_pos",
                "mixv",
                "contrast",
                "tint",
                "has_v2",
                "packed_low16",
                "legacy_bloom",
                "legacy_glitch",
                "bloom",
                "glitch",
                "vignette",
                "speed",
                "suv",
                "inb",
                "r2",
                "pxs",
                "col",
                "cuv",
                "motion",
                "wt_anim",
                "param_a",
                "param_b",
                "param_c",
            ] {
                let decl_let = format!("let {var_name} =");
                let decl_var = format!("var {var_name} =");
                if let Some(pos) = fs_main_src.find(&decl_let).or_else(|| fs_main_src.find(&decl_var)) {
                    let after_semi = pos + fs_main_src[pos..].find(';').expect("stmt semi") + 1;
                    assert!(
                        fx_pack::wgsl_contains_ident(&fs_main_src[after_semi..], var_name),
                        "{}: prologue binding `{var_name}` declared but never read (macOS -Wall -Werror hazard)",
                        mode.slug()
                    );
                }
            }
        }

        // Tier-2 depth variants for LivingScene & Breeze must bind depth_tex (texture(1) / t1).
        for mode in [FxMode::LivingScene, FxMode::Breeze] {
            let msl_d = generate_fx_shader_for_mode(mode, false, true);
            let hlsl_d = generate_fx_shader_for_mode(mode, true, true);
            assert!(msl_d.contains("texture(1)"), "{}: Tier-2 MSL missing texture(1)", mode.slug());
            assert!(hlsl_d.contains("register(t1)"), "{}: Tier-2 HLSL missing t1", mode.slug());
        }

        // None + matrix_rain resolves effective_mode() -> MatrixRain.
        let rain_v2 = FxConfigV2 {
            base: FxConfig {
                mode: FxMode::None,
                ..FxConfig::default()
            },
            matrix_rain: true,
            ..FxConfigV2::default()
        };
        assert_eq!(rain_v2.effective_mode(), FxMode::MatrixRain);
    }
}
