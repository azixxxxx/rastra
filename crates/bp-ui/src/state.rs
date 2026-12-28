use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::clay::ExtendedHitAction;
use crate::motion::GuiMotion;
use crate::theme::{resolve_theme_palette, ThemeId};
use crate::virtual_grid::{asset_id_from_key, AssetId, MasonryLayout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiView {
    Library,
    Studio,
    Displays,
}

/// Maximum length of Library search query (`A04-16`: avoids saturating 32 KiB UI text buffer).
pub const MAX_QUERY_CHARS: usize = 256;
/// Maximum byte length of manual import path input (`A04-16`).
pub const MAX_IMPORT_PATH_BYTES: usize = 4096;
/// Maximum length of personal Wallhaven API key input (`ADR-0011`).
pub const MAX_WH_API_KEY_CHARS: usize = 64;
/// Maximum length of personal Alpha Coders API key input (`ADR-0011`).
pub const MAX_AC_API_KEY_CHARS: usize = 64;
/// Visible Swiss Index rows and row pitch in Effects Studio (`views.rs`).
pub const STUDIO_INDEX_VISIBLE_ROWS: usize = 5;
pub const STUDIO_INDEX_ROW_H: f32 = 30.0;

/// Default toast TTL durations (`ADR-0011`).
pub const STATUS_TTL_INFO_SEC: f32 = 3.5;
pub const STATUS_TTL_ERROR_SEC: f32 = 8.0;

/// Explicit toast severity so normal titles (e.g. `"TERRACE"`) never false-positive as errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Busy,
    Error,
}

/// Structured tag for replaceable background progress toasts (replaces brittle string comparisons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTag {
    LoadingHd,
    Applying,
    DepthInstall,
}

/// Returns `true` when a status toast string represents an error condition.
///
/// Uses token/phrase matching rather than raw `.contains("ERR")` so normal wallpaper titles
/// such as `"APPLIED TERRACE"` or `"APPLYING BLOCKBUSTER..."` are never misclassified as errors.
pub fn is_error_status(msg: &str) -> bool {
    let up = msg.to_ascii_uppercase();
    up.starts_with("ERR:")
        || up.contains(" ERR:")
        || up.contains(" ERR ")
        || up.ends_with(" ERR")
        || up.contains("ERROR")
        || up.contains("FAILED")
        || up.contains("FAIL:")
        || up.contains("COULD NOT")
        || up.contains("COULDN'T")
        || up.contains("CANNOT")
        || up.contains("INVALID")
        || up.contains("HTTP 4")
        || up.contains("HTTP 5")
        || up.contains("BLOCKED")
        || up.contains("DENIED")
        || up.contains("TIMEOUT")
        || up.contains("TIMED OUT")
        || up.contains("UNAVAILABLE")
        || up.contains("REJECTED")
        || up.contains("OFFLINE")
        || up.contains("NOT FOUND")
        || up.contains("CORRUPTED")
        || up.contains("RATE LIMIT")
}

/// Studio FX 5x2 Bauhaus category matrix (`GRID|PRINT|GEO|GLASS|LIGHT` / `PAINT|GLITCH|WARP|LIVE|ALL`, v2.3.0).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FxCategory {
    Grid = 0,
    Print = 1,
    Geo = 2,
    Glass = 3,
    Light = 4,
    Paint = 5,
    Glitch = 6,
    Warp = 7,
    Live = 8,
    All = 9,
}

pub const ALL_FX_CATEGORIES: [FxCategory; 10] = [
    FxCategory::Grid,
    FxCategory::Print,
    FxCategory::Geo,
    FxCategory::Glass,
    FxCategory::Light,
    FxCategory::Paint,
    FxCategory::Glitch,
    FxCategory::Warp,
    FxCategory::Live,
    FxCategory::All,
];

impl FxCategory {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_FX_CATEGORIES.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "GRID",
            Self::Print => "PRINT",
            Self::Geo => "GEO",
            Self::Glass => "GLASS",
            Self::Light => "LIGHT",
            Self::Paint => "PAINT",
            Self::Glitch => "GLITCH",
            Self::Warp => "WARP",
            Self::Live => "LIVE",
            Self::All => "ALL",
        }
    }
}

/// Complete catalog of 93 primary Studio & Desktop effects (+ 6 `LiveFxId` = 99 total, v2.3.1).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StudioFxId {
    // GRID (16)
    Clean = 0,
    Ascii = 1,
    MatrixRain = 2,
    Braille = 3,
    Mosaic = 4,
    Lego = 5,
    Disco = 6,
    AnimatedAscii = 7,
    ShapeDots = 8,
    ShapeCross = 9,
    ShapeDiagonal = 10,
    ShapeDiamond = 11,
    ShapeLines = 12,
    ShapeMixed = 13,
    HexMosaic = 14,
    LedMatrix = 15,
    // PRINT (16)
    Halftone = 16,
    BayerDither = 17,
    BlueNoiseDither = 18,
    Quantize = 19,
    CmykDrops = 20,
    Comic = 21,
    Crosshatch = 22,
    Cyanotype = 23,
    Engraving = 24,
    Mezzotint = 25,
    Pointillize = 26,
    Risograph = 27,
    Sketch = 28,
    Stippling = 29,
    Warhol = 30,
    Woodblock = 31,
    // GEO (12)
    Kaleidoscope = 32,
    Droste = 33,
    FlowField = 34,
    Forms = 35,
    IsoExtrude = 36,
    Lattice = 37,
    LowPoly = 38,
    NeonGrid = 39,
    Schematic = 40,
    Specimen = 41,
    Topography = 42,
    Truchet = 43,
    // GLASS (8)
    GaussianBlur = 44,
    FrostedGlass = 45,
    TiltShift = 46,
    RadialBlur = 47,
    FlutedGlass = 48,
    GlassOrb = 49,
    Vitrine = 50,
    MotionBlur = 51,
    // LIGHT (13)
    Bloom = 52,
    Halation = 53,
    Orton = 54,
    Duotone = 55,
    Posterize = 56,
    Thermal = 57,
    Anaglyph3d = 58,
    Dreamdust = 59,
    EdgeGlow = 60,
    GradientMap = 61,
    LightWind = 62,
    Prism = 63,
    Warpbloom = 64,
    // PAINT (10)
    InkSobel = 65,
    Chrome = 66,
    Crystallize = 67,
    Emboss = 68,
    Marble = 69,
    MoltenMetal = 70,
    OilPaint = 71,
    ThinFilm = 72,
    Watercolor = 73,
    Waves = 74,
    // GLITCH (9)
    Vhs = 75,
    Glitch = 76,
    Beacon = 77,
    Datamosh = 78,
    DigitalDistortion = 79,
    Forensics = 80,
    Lofi = 81,
    PixelSort = 82,
    Scanline = 83,
    // WARP (9)
    Liquid = 84,
    Pinch = 85,
    Polar = 86,
    Ripple = 87,
    Shear = 88,
    Smudge = 89,
    Spherize = 90,
    Twirl = 91,
    ZigZag = 92,
}

/// Descriptor for one effect entry inside [`ALL_STUDIO_FX`].
#[derive(Clone, Copy, Debug)]
pub struct StudioFxDesc {
    pub id: StudioFxId,
    pub label: &'static str,
    pub short_label: &'static str,
    pub category: FxCategory,
    pub animated: bool,
    pub legacy_mode: Option<FxMode>,
    /// Matching `bp_core::effects::FxMode` numeric code (`None` for post-FX toggles CRT/CHROMA/GRAIN/SPLIT).
    pub core_mode_code: Option<u8>,
    pub default_motion: f32,
    pub param_labels: [&'static str; 3],
}

#[allow(clippy::too_many_arguments)]
const fn fx_desc(
    id: StudioFxId,
    label: &'static str,
    short_label: &'static str,
    category: FxCategory,
    animated: bool,
    legacy_mode: Option<FxMode>,
    core_mode_code: Option<u8>,
    param_labels: [&'static str; 3],
) -> StudioFxDesc {
    StudioFxDesc {
        id,
        label,
        short_label,
        category,
        animated,
        legacy_mode,
        core_mode_code,
        default_motion: if animated { 0.65 } else { 0.0 },
        param_labels,
    }
}

pub const ALL_STUDIO_FX: [StudioFxDesc; 93] = [
    // GRID (16)
    fx_desc(StudioFxId::Clean, "ORIGINAL", "CLEAR", FxCategory::Grid, false, Some(FxMode::Clean), Some(0), ["SCALE", "DENSITY", "MIX"]),
    fx_desc(StudioFxId::Ascii, "ASCII MATRIX", "ASCII", FxCategory::Grid, false, Some(FxMode::Ascii), Some(1), ["SCALE", "DENSITY", "MIX"]),
    fx_desc(StudioFxId::MatrixRain, "MATRIX RAIN", "MATRIX", FxCategory::Grid, true, None, Some(9), ["SCALE", "DENSITY", "GLOW"]),
    fx_desc(StudioFxId::Braille, "BRAILLE LED", "BRAILLE", FxCategory::Grid, false, None, Some(5), ["SCALE", "DENSITY", "MIX"]),
    fx_desc(StudioFxId::Mosaic, "PIXEL MOSAIC", "MOSAIC", FxCategory::Grid, false, None, Some(8), ["CELL", "LEVELS", "MIX"]),
    fx_desc(StudioFxId::Lego, "LEGO BRICKS", "LEGO", FxCategory::Grid, false, None, Some(31), ["STUD", "BEVEL", "SHINE"]),
    fx_desc(StudioFxId::Disco, "DISCO TILES", "DISCO", FxCategory::Grid, true, None, Some(32), ["GLINT", "SHIFT", "CELL"]),
    fx_desc(StudioFxId::AnimatedAscii, "ASCII WAVE", "ASC WAVE", FxCategory::Grid, true, None, Some(33), ["WAVE", "GLOW", "CELL"]),
    fx_desc(StudioFxId::ShapeDots, "SHAPE DOTS", "DOTS", FxCategory::Grid, false, None, Some(34), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::ShapeCross, "SHAPE CROSS", "CROSS", FxCategory::Grid, false, None, Some(35), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::ShapeDiagonal, "DIAGONAL", "DIAGONAL", FxCategory::Grid, false, None, Some(36), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::ShapeDiamond, "DIAMOND", "DIAMOND", FxCategory::Grid, false, None, Some(37), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::ShapeLines, "SHAPE LINES", "LINES", FxCategory::Grid, false, None, Some(38), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::ShapeMixed, "SHAPE MIXED", "MIXED", FxCategory::Grid, false, None, Some(39), ["SIZE", "BOOST", "SOFT"]),
    fx_desc(StudioFxId::HexMosaic, "HEX MOSAIC", "HEX", FxCategory::Grid, false, None, Some(40), ["CELL", "GROUT", "MIX"]),
    fx_desc(StudioFxId::LedMatrix, "LED MATRIX", "LED GRID", FxCategory::Grid, false, None, Some(41), ["PITCH", "BLOOM", "MASK"]),
    // PRINT (16)
    fx_desc(StudioFxId::Halftone, "HALFTONE", "HALFTONE", FxCategory::Print, false, Some(FxMode::Halftone), Some(2), ["DOT", "DENSITY", "MIX"]),
    fx_desc(StudioFxId::BayerDither, "BAYER DITHER", "DITHER", FxCategory::Print, false, Some(FxMode::Dither), Some(3), ["SCALE", "LEVELS", "MIX"]),
    fx_desc(StudioFxId::BlueNoiseDither, "BLUE NOISE", "BLUE NSE", FxCategory::Print, false, None, Some(7), ["SCALE", "LEVELS", "MIX"]),
    fx_desc(StudioFxId::Quantize, "RETRO QUANTIZE", "QUANT", FxCategory::Print, false, Some(FxMode::Quantize), Some(4), ["LEVELS", "DITHER", "MIX"]),
    fx_desc(StudioFxId::CmykDrops, "CMYK DROPS", "CMYK DOT", FxCategory::Print, false, None, Some(42), ["SCREEN", "INK", "PAPER"]),
    fx_desc(StudioFxId::Comic, "COMIC BOOK", "COMIC", FxCategory::Print, false, None, Some(43), ["INK", "BANDS", "DOTS"]),
    fx_desc(StudioFxId::Crosshatch, "CROSSHATCH", "HATCHING", FxCategory::Print, false, None, Some(44), ["STROKE", "LAYERS", "PAPER"]),
    fx_desc(StudioFxId::Cyanotype, "CYANOTYPE", "CYANO", FxCategory::Print, false, None, Some(45), ["EXPOS", "PAPER", "DEEP"]),
    fx_desc(StudioFxId::Engraving, "ENGRAVING", "ENGRAVE", FxCategory::Print, false, None, Some(46), ["LINES", "WARP", "INK"]),
    fx_desc(StudioFxId::Mezzotint, "MEZZOTINT", "MEZZO", FxCategory::Print, false, None, Some(47), ["GRAIN", "DEPTH", "PAPER"]),
    fx_desc(StudioFxId::Pointillize, "POINTILLIZE", "POINTS", FxCategory::Print, false, None, Some(48), ["DAB", "JITTER", "COLOR"]),
    fx_desc(StudioFxId::Risograph, "RISOGRAPH", "RISO", FxCategory::Print, false, None, Some(49), ["OFFSET", "GRAIN", "INK"]),
    fx_desc(StudioFxId::Sketch, "PENCIL SKETCH", "SKETCH", FxCategory::Print, false, None, Some(50), ["EDGE", "SHADE", "PAPER"]),
    fx_desc(StudioFxId::Stippling, "STIPPLING", "STIPPLE", FxCategory::Print, false, None, Some(51), ["DOTS", "CONTRAST", "PAPER"]),
    fx_desc(StudioFxId::Warhol, "WARHOL POP", "WARHOL", FxCategory::Print, false, None, Some(52), ["BANDS", "SAT", "EDGE"]),
    fx_desc(StudioFxId::Woodblock, "WOODBLOCK", "WOODCUT", FxCategory::Print, false, None, Some(53), ["CARVE", "GRAIN", "INK"]),
    // GEO (12)
    fx_desc(StudioFxId::Kaleidoscope, "KALEIDOSCOPE", "KALEIDO", FxCategory::Geo, true, None, Some(22), ["SEGS", "SPIN", "ZOOM"]),
    fx_desc(StudioFxId::Droste, "DROSTE SPIRAL", "DROSTE", FxCategory::Geo, true, None, Some(54), ["TWIST", "SCALE", "ZOOM"]),
    fx_desc(StudioFxId::FlowField, "FLOW FIELD", "FLOW", FxCategory::Geo, true, None, Some(55), ["CURL", "TRAIL", "MIX"]),
    fx_desc(StudioFxId::Forms, "BAUHAUS FORMS", "FORMS", FxCategory::Geo, false, None, Some(56), ["GRID", "SHARP", "MIX"]),
    fx_desc(StudioFxId::IsoExtrude, "ISO EXTRUDE", "ISO 3D", FxCategory::Geo, false, None, Some(57), ["HEIGHT", "GRID", "LIGHT"]),
    fx_desc(StudioFxId::Lattice, "LATTICE MESH", "LATTICE", FxCategory::Geo, false, None, Some(58), ["WEAVE", "WIDTH", "DEPTH"]),
    fx_desc(StudioFxId::LowPoly, "LOW POLY", "LOWPOLY", FxCategory::Geo, false, None, Some(59), ["CELLS", "FACET", "EDGE"]),
    fx_desc(StudioFxId::NeonGrid, "NEON GRID", "NEON", FxCategory::Geo, true, None, Some(60), ["GRID", "GLOW", "HORIZ"]),
    fx_desc(StudioFxId::Schematic, "SCHEMATIC", "SCHEMA", FxCategory::Geo, false, None, Some(61), ["EDGE", "GRID", "BLUE"]),
    fx_desc(StudioFxId::Specimen, "SPECIMEN LAB", "SPECIMEN", FxCategory::Geo, false, None, Some(62), ["GRID", "MARKS", "TONE"]),
    fx_desc(StudioFxId::Topography, "TOPOGRAPHY", "TOPO", FxCategory::Geo, false, None, Some(63), ["BANDS", "WIDTH", "TINT"]),
    fx_desc(StudioFxId::Truchet, "TRUCHET TILES", "TRUCHET", FxCategory::Geo, false, None, Some(64), ["TILES", "WIDTH", "GLOW"]),
    // GLASS (8)
    fx_desc(StudioFxId::GaussianBlur, "GAUSSIAN BLUR", "GAUSS", FxCategory::Glass, false, None, Some(14), ["RADIUS", "SOFT", "MIX"]),
    fx_desc(StudioFxId::FrostedGlass, "FROSTED GLASS", "FROST", FxCategory::Glass, false, None, Some(15), ["JITTER", "BLUR", "SHEEN"]),
    fx_desc(StudioFxId::TiltShift, "TILT-SHIFT", "TILT", FxCategory::Glass, false, None, Some(16), ["FOCUS", "BAND", "BLUR"]),
    fx_desc(StudioFxId::RadialBlur, "RADIAL BLUR", "RADIAL", FxCategory::Glass, false, None, Some(17), ["AMOUNT", "CENTER", "MIX"]),
    fx_desc(StudioFxId::FlutedGlass, "FLUTED GLASS", "FLUTED", FxCategory::Glass, false, None, Some(65), ["RIBS", "REFRACT", "SPEC"]),
    fx_desc(StudioFxId::GlassOrb, "GLASS ORB", "ORB", FxCategory::Glass, false, None, Some(66), ["RADIUS", "IOR", "FRESNEL"]),
    fx_desc(StudioFxId::Vitrine, "VITRINE GLASS", "VITRINE", FxCategory::Glass, false, None, Some(67), ["PANES", "BEVEL", "GLARE"]),
    fx_desc(StudioFxId::MotionBlur, "MOTION BLUR", "MOT BLUR", FxCategory::Glass, false, None, Some(91), ["LENGTH", "ANGLE", "STREAK"]),
    // LIGHT (13)
    fx_desc(StudioFxId::Bloom, "BLOOM", "BLOOM", FxCategory::Light, false, None, Some(18), ["GLOW", "THRESH", "SOFT"]),
    fx_desc(StudioFxId::Halation, "HALATION", "HALATION", FxCategory::Light, false, None, Some(19), ["AURA", "RADIUS", "WARM"]),
    fx_desc(StudioFxId::Orton, "ORTON GLOW", "ORTON", FxCategory::Light, false, None, Some(20), ["MIX", "RADIUS", "SOFT"]),
    fx_desc(StudioFxId::Duotone, "DUOTONE", "DUOTONE", FxCategory::Light, false, None, Some(10), ["MIX", "SHADOW", "LIGHT"]),
    fx_desc(StudioFxId::Posterize, "POSTERIZE", "POSTER", FxCategory::Light, false, None, Some(11), ["LEVELS", "SMOOTH", "MIX"]),
    fx_desc(StudioFxId::Thermal, "THERMAL", "THERMAL", FxCategory::Light, false, None, Some(13), ["MIX", "GAIN", "SHIFT"]),
    fx_desc(StudioFxId::Anaglyph3d, "ANAGLYPH 3D", "ANAGLYPH", FxCategory::Light, false, None, Some(68), ["SHIFT", "FOCUS", "MIX"]),
    fx_desc(StudioFxId::Dreamdust, "DREAMDUST", "DREAM", FxCategory::Light, true, None, Some(69), ["DUST", "HAZE", "SPARK"]),
    fx_desc(StudioFxId::EdgeGlow, "EDGE GLOW", "EDGEGLOW", FxCategory::Light, false, None, Some(70), ["EDGE", "AURA", "BASE"]),
    fx_desc(StudioFxId::GradientMap, "GRADIENT MAP", "GRADIENT", FxCategory::Light, false, None, Some(71), ["CURVE", "SHIFT", "MIX"]),
    fx_desc(StudioFxId::LightWind, "LIGHT WIND", "WIND", FxCategory::Light, true, None, Some(72), ["STREAK", "ANGLE", "GLOW"]),
    fx_desc(StudioFxId::Prism, "PRISM SPECTRUM", "PRISM", FxCategory::Light, false, None, Some(73), ["SPREAD", "FACET", "GLOW"]),
    fx_desc(StudioFxId::Warpbloom, "WARPBLOOM", "WARP BLM", FxCategory::Light, true, None, Some(74), ["WARP", "BLOOM", "PULSE"]),
    // PAINT (10)
    fx_desc(StudioFxId::InkSobel, "INK / SOBEL", "INK", FxCategory::Paint, false, None, Some(12), ["EDGE", "PAPER", "MIX"]),
    fx_desc(StudioFxId::Chrome, "LIQUID CHROME", "CHROME", FxCategory::Paint, false, None, Some(75), ["CYCLE", "RELIEF", "MIX"]),
    fx_desc(StudioFxId::Crystallize, "CRYSTALLIZE", "CRYSTAL", FxCategory::Paint, false, None, Some(76), ["CELLS", "BEVEL", "SHINE"]),
    fx_desc(StudioFxId::Emboss, "METAL EMBOSS", "EMBOSS", FxCategory::Paint, false, None, Some(77), ["DEPTH", "ANGLE", "COLOR"]),
    fx_desc(StudioFxId::Marble, "VEINED MARBLE", "MARBLE", FxCategory::Paint, false, None, Some(78), ["VEINS", "WARP", "GLOSS"]),
    fx_desc(StudioFxId::MoltenMetal, "MOLTEN METAL", "MOLTEN", FxCategory::Paint, true, None, Some(79), ["FLOW", "HEAT", "SHINE"]),
    fx_desc(StudioFxId::OilPaint, "OIL PAINT", "OIL", FxCategory::Paint, false, None, Some(80), ["BRUSH", "RELIEF", "SAT"]),
    fx_desc(StudioFxId::ThinFilm, "THIN-FILM", "THINFILM", FxCategory::Paint, true, None, Some(81), ["SHIFT", "SPEC", "MIX"]),
    fx_desc(StudioFxId::Watercolor, "WATERCOLOR", "WATERCLR", FxCategory::Paint, false, None, Some(82), ["WASH", "EDGE", "PAPER"]),
    fx_desc(StudioFxId::Waves, "SURFACE WAVES", "WAVES", FxCategory::Paint, true, None, Some(83), ["AMP", "FREQ", "CREST"]),
    // GLITCH (9)
    fx_desc(StudioFxId::Vhs, "VHS TRACKING", "VHS", FxCategory::Glitch, true, None, Some(23), ["TRACK", "BLEED", "NOISE"]),
    fx_desc(StudioFxId::Glitch, "DIGITAL GLITCH", "GLITCH", FxCategory::Glitch, true, None, Some(24), ["TEAR", "SHIFT", "RATE"]),
    fx_desc(StudioFxId::Beacon, "RADAR BEACON", "BEACON", FxCategory::Glitch, true, None, Some(84), ["SWEEP", "EDGE", "DECAY"]),
    fx_desc(StudioFxId::Datamosh, "DATAMOSH", "DATAMOSH", FxCategory::Glitch, true, None, Some(85), ["BLOCK", "DRIFT", "SMEAR"]),
    fx_desc(StudioFxId::DigitalDistortion, "DIGITAL DISTORT", "DISTORT", FxCategory::Glitch, true, None, Some(86), ["CORRUPT", "RGB", "BANDS"]),
    fx_desc(StudioFxId::Forensics, "FORENSICS", "FORENSIC", FxCategory::Glitch, false, None, Some(87), ["GAIN", "GRID", "MIX"]),
    fx_desc(StudioFxId::Lofi, "LOFI FILM", "LOFI", FxCategory::Glitch, false, None, Some(88), ["FADE", "WARM", "SOFT"]),
    fx_desc(StudioFxId::PixelSort, "PIXEL SORT", "PX SORT", FxCategory::Glitch, false, None, Some(89), ["THRESH", "SPAN", "ANGLE"]),
    fx_desc(StudioFxId::Scanline, "SCANLINE", "SCANLINE", FxCategory::Glitch, false, None, Some(90), ["PITCH", "DEPTH", "GLOW"]),
    // WARP (9)
    fx_desc(StudioFxId::Liquid, "LIQUID REFRACT", "LIQUID", FxCategory::Warp, true, None, Some(21), ["AMP", "DISP", "FLOW"]),
    fx_desc(StudioFxId::Pinch, "RADIAL PINCH", "PINCH", FxCategory::Warp, false, None, Some(92), ["AMOUNT", "RADIUS", "PRISM"]),
    fx_desc(StudioFxId::Polar, "POLAR COORDS", "POLAR", FxCategory::Warp, false, None, Some(93), ["ZOOM", "CURVE", "ROTATE"]),
    fx_desc(StudioFxId::Ripple, "WATER RIPPLE", "RIPPLE", FxCategory::Warp, true, None, Some(94), ["FREQ", "AMP", "PRISM"]),
    fx_desc(StudioFxId::Shear, "WAVE SHEAR", "SHEAR", FxCategory::Warp, false, None, Some(95), ["SLANT", "WAVE", "PRISM"]),
    fx_desc(StudioFxId::Smudge, "PAINT SMUDGE", "SMUDGE", FxCategory::Warp, false, None, Some(96), ["LENGTH", "SWAY", "ANGLE"]),
    fx_desc(StudioFxId::Spherize, "SPHERIZE LENS", "SPHERIZE", FxCategory::Warp, false, None, Some(97), ["POWER", "RADIUS", "PRISM"]),
    fx_desc(StudioFxId::Twirl, "VORTEX TWIRL", "TWIRL", FxCategory::Warp, false, None, Some(98), ["ANGLE", "RADIUS", "FALL"]),
    fx_desc(StudioFxId::ZigZag, "ZIGZAG WAVE", "ZIGZAG", FxCategory::Warp, false, None, Some(99), ["AMP", "FREQ", "PRISM"]),
];

pub fn studio_fx_from_u8(v: u8) -> Option<StudioFxId> {
    ALL_STUDIO_FX.get(v as usize).map(|d| d.id)
}

pub fn studio_fx_from_core_code(code: u8) -> Option<StudioFxId> {
    ALL_STUDIO_FX
        .iter()
        .find(|d| d.core_mode_code == Some(code))
        .map(|d| d.id)
}

pub fn studio_fx_in_category(cat: FxCategory) -> Vec<&'static StudioFxDesc> {
    if cat == FxCategory::All {
        return ALL_STUDIO_FX.iter().collect();
    }
    if cat == FxCategory::Live {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(18);
    out.push(&ALL_STUDIO_FX[0]);
    for d in ALL_STUDIO_FX.iter() {
        if d.id != StudioFxId::Clean && d.category == cat {
            out.push(d);
        }
    }
    out
}

pub fn studio_fx_filtered(cat: FxCategory, search: &str) -> Vec<&'static StudioFxDesc> {
    let q = search.trim().to_ascii_lowercase();
    if cat != FxCategory::All || q.is_empty() {
        return studio_fx_in_category(cat);
    }
    ALL_STUDIO_FX
        .iter()
        .filter(|d| {
            d.label.to_ascii_lowercase().contains(&q)
                || d.short_label.to_ascii_lowercase().contains(&q)
                || d.category.label().to_ascii_lowercase().contains(&q)
        })
        .collect()
}

pub fn studio_fx_desc(id: StudioFxId) -> &'static StudioFxDesc {
    ALL_STUDIO_FX
        .get(id as usize)
        .unwrap_or(&ALL_STUDIO_FX[0])
}

/// Living-Photo Tier 1 GPU FX modes (`ADR-0011`, core FX codes `25..=30`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiveFxId {
    Living = 25,
    Water = 26,
    Sunbeams = 27,
    Breeze = 28,
    Particles = 29,
    Twinkle = 30,
}

#[derive(Clone, Copy, Debug)]
pub struct LiveFxDesc {
    pub id: LiveFxId,
    pub label: &'static str,
    pub short_label: &'static str,
    pub animated: bool,
}

pub const ALL_LIVE_FX: [LiveFxDesc; 6] = [
    LiveFxDesc { id: LiveFxId::Living, label: "LIVING PHOTO", short_label: "LIVING", animated: true },
    LiveFxDesc { id: LiveFxId::Water, label: "WATER FLOW", short_label: "WATER", animated: true },
    LiveFxDesc { id: LiveFxId::Sunbeams, label: "SUNBEAMS", short_label: "SUNBEAMS", animated: true },
    LiveFxDesc { id: LiveFxId::Breeze, label: "BREEZE", short_label: "BREEZE", animated: true },
    LiveFxDesc { id: LiveFxId::Particles, label: "PARTICLES", short_label: "PARTICLES", animated: true },
    LiveFxDesc { id: LiveFxId::Twinkle, label: "TWINKLE", short_label: "TWINKLE", animated: true },
];

pub fn live_fx_from_u8(v: u8) -> Option<LiveFxId> {
    ALL_LIVE_FX.iter().find(|d| d.id as u8 == v).map(|d| d.id)
}

pub fn live_fx_desc(id: LiveFxId) -> &'static LiveFxDesc {
    ALL_LIVE_FX.iter().find(|d| d.id == id).unwrap_or(&ALL_LIVE_FX[0])
}

/// On-demand Tier 2 AI 2.5D Depth model status (`ADR-0011`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DepthModelUiState {
    NotInstalled,
    Downloading(u8),
    Ready,
    Error,
}

/// Extended FX parameter state backing the 5x2 103-effect Studio slab (v2.3.0).
#[derive(Clone, Debug)]
pub struct FxState {
    pub active_category: FxCategory,
    pub selected_fx: StudioFxId,
    pub live_fx: Option<LiveFxId>,
    pub matrix_rain: bool,
    pub blur_radius: f32,
    pub frost_jitter: f32,
    pub tilt_focus: f32,
    pub radial_strength: f32,
    pub bloom_strength: f32,
    pub halation_strength: f32,
    pub orton_mix: f32,
    pub liquid_amp: f32,
    pub kaleido_segments: f32,
    pub vhs_amount: f32,
    pub glitch_amount: f32,
    pub duotone_mix: f32,
    pub posterize_levels: f32,
    pub ink_edge: f32,
    pub thermal_mix: f32,
    pub mosaic_size: f32,
    // Universal Smart Motion & contextual per-effect controls + virtualized chip scroll/filter
    pub motion: f32,
    pub last_nonzero_motion: f32,
    pub param_a: f32,
    pub param_b: f32,
    pub param_c: f32,
    pub chip_scroll_y: f32,
    pub fx_search: String,
    pub fx_search_focused: bool,
}

impl Default for FxState {
    fn default() -> Self {
        Self {
            active_category: FxCategory::Grid,
            selected_fx: StudioFxId::Ascii,
            live_fx: None,
            matrix_rain: false,
            blur_radius: 0.0,
            frost_jitter: 0.0,
            tilt_focus: 0.5,
            radial_strength: 0.0,
            bloom_strength: 0.0,
            halation_strength: 0.0,
            orton_mix: 0.0,
            liquid_amp: 0.0,
            kaleido_segments: 6.0,
            vhs_amount: 0.0,
            glitch_amount: 0.0,
            duotone_mix: 0.0,
            posterize_levels: 5.0,
            ink_edge: 0.0,
            thermal_mix: 0.0,
            mosaic_size: 0.0,
            motion: 0.0,
            last_nonzero_motion: 0.65,
            param_a: 0.5,
            param_b: 0.5,
            param_c: 0.5,
            chip_scroll_y: 0.0,
            fx_search: String::new(),
            fx_search_focused: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxMode {
    Clean,
    Ascii,
    Halftone,
    Dither,
    Quantize,
}

impl FxMode {
    pub fn header_label(self) -> &'static str {
        match self {
            Self::Clean => "CLEAN",
            Self::Ascii => "ASCII MATRIX",
            Self::Halftone => "HALFTONE",
            Self::Dither => "BAYER DITHER",
            Self::Quantize => "RETRO QUANTIZE",
        }
    }
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Clean => "CLEAN",
            Self::Ascii => "ASCII",
            Self::Halftone => "HALFTONE",
            Self::Dither => "DITHER",
            Self::Quantize => "QUANT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxPalette {
    Orig,
    OneBit,
    GameBoy,
    Cga,
    Pico8,
}

pub const ALL_FX_PALETTES: [FxPalette; 5] = [
    FxPalette::Orig,
    FxPalette::OneBit,
    FxPalette::GameBoy,
    FxPalette::Cga,
    FxPalette::Pico8,
];

impl FxPalette {
    pub fn label(self) -> &'static str {
        match self {
            Self::Orig => "ORIG",
            Self::OneBit => "1-BIT",
            Self::GameBoy => "GB",
            Self::Cga => "CGA",
            Self::Pico8 => "PICO-8",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Shader,
    Video,
    Image,
    Scene,
}

impl ItemKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Shader => "SHDR",
            Self::Video => "VID",
            Self::Image => "4K",
            Self::Scene => "SCN",
        }
    }
}

/// Origin bucket for a Library entry (`ADR-0009 §5` / `v2.3.0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemSource {
    Curated,
    Wallhaven,
    PolyHaven,
    Space,
    Konachan,
    AlphaCoders,
    BuiltinShader,
    Local,
}

/// Top-level Library blade tabs (`ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS`).
/// Discriminants preserve stable `HitAction::SetFilter` codes (`4` tombstoned from retired `POLY`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterTab {
    All = 0,
    Curated = 1,
    Wallhaven = 2,
    Space = 3,
    Konachan = 5,
    AlphaCoders = 6,
    Shaders = 7,
}

pub const ALL_FILTER_TABS: [FilterTab; 7] = [
    FilterTab::All,
    FilterTab::Curated,
    FilterTab::Wallhaven,
    FilterTab::Space,
    FilterTab::Konachan,
    FilterTab::AlphaCoders,
    FilterTab::Shaders,
];

impl FilterTab {
    pub const fn code(self) -> u8 {
        self as u8
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::All),
            1 => Some(Self::Curated),
            2 => Some(Self::Wallhaven),
            3 => Some(Self::Space),
            5 => Some(Self::Konachan),
            6 => Some(Self::AlphaCoders),
            7 => Some(Self::Shaders),
            _ => None,
        }
    }
}

/// Popover minimum resolution filter (`ADR-0009 §1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolutionFilter {
    Any,
    Fhd1080p,
    Qhd2k,
    Uhd4k,
}

impl ResolutionFilter {
    pub fn matches(self, width: u32, height: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Fhd1080p => width >= 1920 && height >= 1080,
            Self::Qhd2k => width >= 2560 && height >= 1440,
            Self::Uhd4k => width >= 3840 && height >= 2160,
        }
    }
}

/// Popover exact aspect-ratio filter (`ADR-0009 §1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AspectFilter {
    Any,
    Ratio16x9,
    Ratio16x10,
    Ratio21x9,
}

impl AspectFilter {
    pub fn matches(self, width: u32, height: u32) -> bool {
        if self == Self::Any {
            return true;
        }
        if width == 0 || height == 0 {
            return false;
        }
        let ratio = width as f32 / height as f32;
        match self {
            Self::Any => true,
            Self::Ratio16x9 => {
                let target = 16.0 / 9.0;
                ((ratio - target).abs() / target) <= 0.01
            }
            Self::Ratio16x10 => {
                let target = 1.6;
                ((ratio - target).abs() / target) <= 0.01
            }
            Self::Ratio21x9 => {
                let target = 2.370;
                ((ratio - target).abs() / target) <= 0.03
            }
        }
    }
}

/// Popover content-kind filter (`ALL | IMAGES | VIDEO | SCENES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KindFilter {
    All,
    Images,
    Video,
    Scenes,
}

impl KindFilter {
    pub fn matches(self, kind: ItemKind) -> bool {
        match self {
            Self::All => true,
            Self::Images => kind == ItemKind::Image,
            Self::Video => kind == ItemKind::Video,
            Self::Scenes => kind == ItemKind::Scene,
        }
    }
}

/// Wallhaven category filter inside the `FILTERS` popover (SFW-only `purity=100` by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallhavenCategory {
    All,
    General,
    Anime,
    People,
}

impl WallhavenCategory {
    pub fn api_mask(self) -> &'static str {
        match self {
            Self::All => "111",
            Self::General => "100",
            Self::Anime => "010",
            Self::People => "001",
        }
    }
}

/// Wallhaven search sorting order (`ADR-0011`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallhavenSorting {
    Toplist,
    Hot,
    Latest,
    Favorites,
    Random,
    Relevance,
}

pub const ALL_WALLHAVEN_SORTINGS: [WallhavenSorting; 6] = [
    WallhavenSorting::Toplist,
    WallhavenSorting::Hot,
    WallhavenSorting::Latest,
    WallhavenSorting::Favorites,
    WallhavenSorting::Random,
    WallhavenSorting::Relevance,
];

impl WallhavenSorting {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_WALLHAVEN_SORTINGS.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Toplist => "TOP",
            Self::Hot => "HOT",
            Self::Latest => "NEW",
            Self::Favorites => "FAV",
            Self::Random => "RND",
            Self::Relevance => "REL",
        }
    }

    pub fn api_value(self) -> &'static str {
        match self {
            Self::Toplist => "toplist",
            Self::Hot => "hot",
            Self::Latest => "date_added",
            Self::Favorites => "favorites",
            Self::Random => "random",
            Self::Relevance => "relevance",
        }
    }
}

/// Wallhaven toplist window (`ADR-0011`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallhavenTopRange {
    Day1,
    Week1,
    Month1,
    Month6,
    Year1,
}

pub const ALL_WALLHAVEN_TOP_RANGES: [WallhavenTopRange; 5] = [
    WallhavenTopRange::Day1,
    WallhavenTopRange::Week1,
    WallhavenTopRange::Month1,
    WallhavenTopRange::Month6,
    WallhavenTopRange::Year1,
];

impl WallhavenTopRange {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_WALLHAVEN_TOP_RANGES.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Day1 => "1D",
            Self::Week1 => "1W",
            Self::Month1 => "1M",
            Self::Month6 => "6M",
            Self::Year1 => "1Y",
        }
    }

    pub fn api_value(self) -> &'static str {
        match self {
            Self::Day1 => "1d",
            Self::Week1 => "1w",
            Self::Month1 => "1M",
            Self::Month6 => "6M",
            Self::Year1 => "1y",
        }
    }
}

/// Quick topic chip strip rendered above the Filter Blade on the `WALLHAVEN` tab (`ADR-0011`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallhavenTopic {
    All,
    Landscape,
    Space,
    Cyberpunk,
    Anime,
    Minimal,
    Dark,
    Architecture,
    Nature,
}

pub const ALL_WALLHAVEN_TOPICS: [WallhavenTopic; 9] = [
    WallhavenTopic::All,
    WallhavenTopic::Landscape,
    WallhavenTopic::Space,
    WallhavenTopic::Cyberpunk,
    WallhavenTopic::Anime,
    WallhavenTopic::Minimal,
    WallhavenTopic::Dark,
    WallhavenTopic::Architecture,
    WallhavenTopic::Nature,
];

impl WallhavenTopic {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_WALLHAVEN_TOPICS.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Landscape => "LANDSCAPE",
            Self::Space => "SPACE",
            Self::Cyberpunk => "CYBERPUNK",
            Self::Anime => "ANIME",
            Self::Minimal => "MINIMAL",
            Self::Dark => "DARK",
            Self::Architecture => "ARCH",
            Self::Nature => "NATURE",
        }
    }

    pub fn query_term(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Landscape => Some("landscape"),
            Self::Space => Some("space"),
            Self::Cyberpunk => Some("cyberpunk"),
            Self::Anime => Some("anime"),
            Self::Minimal => Some("minimalism"),
            Self::Dark => Some("dark"),
            Self::Architecture => Some("architecture"),
            Self::Nature => Some("nature"),
        }
    }
}

/// Global content purity filter (`SFW | SKETCHY | NSFW`, default `SFW`).
///
/// Clicking `NSFW` immediately enables `NSFW` for `ANIME` (Konachan `.com`, zero key) and `ALPHA`,
/// while Wallhaven gracefully caps to `Sketchy (110)` when no personal Wallhaven API key is set.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentPurity {
    #[default]
    Sfw = 0,
    Sketchy = 1,
    Nsfw = 2,
}

/// Per-item content rating tracked on [`LibraryItem`] for strict instant step-down purge.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentRating {
    #[default]
    Sfw = 0,
    Sketchy = 1,
    Nsfw = 2,
}

/// Backwards-compatible alias for [`ContentPurity`].
pub type WallhavenPurity = ContentPurity;

pub const ALL_CONTENT_PURITIES: [ContentPurity; 3] = [
    ContentPurity::Sfw,
    ContentPurity::Sketchy,
    ContentPurity::Nsfw,
];

pub const ALL_WALLHAVEN_PURITIES: [ContentPurity; 3] = ALL_CONTENT_PURITIES;

impl ContentPurity {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_CONTENT_PURITIES.get(v as usize).copied()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sfw => "SFW",
            Self::Sketchy => "SKETCHY",
            Self::Nsfw => "NSFW",
        }
    }

    pub const fn pill_label(self) -> &'static str {
        match self {
            Self::Sfw => "SFW",
            Self::Sketchy => "SKT",
            Self::Nsfw => "18+",
        }
    }

    pub const fn cycle_next(self) -> Self {
        match self {
            Self::Sfw => Self::Sketchy,
            Self::Sketchy => Self::Nsfw,
            Self::Nsfw => Self::Sfw,
        }
    }

    pub const fn api_mask(self) -> &'static str {
        match self {
            Self::Sfw => "100",
            Self::Sketchy => "110",
            Self::Nsfw => "111",
        }
    }

    pub const fn allows(self, rating: ContentRating) -> bool {
        (rating as u8) <= (self as u8)
    }
}

impl From<bp_catalog::ContentPurity> for ContentPurity {
    fn from(value: bp_catalog::ContentPurity) -> Self {
        match value {
            bp_catalog::ContentPurity::Sfw => Self::Sfw,
            bp_catalog::ContentPurity::Sketchy => Self::Sketchy,
            bp_catalog::ContentPurity::Nsfw => Self::Nsfw,
        }
    }
}

impl From<ContentPurity> for bp_catalog::ContentPurity {
    fn from(value: ContentPurity) -> Self {
        match value {
            ContentPurity::Sfw => Self::Sfw,
            ContentPurity::Sketchy => Self::Sketchy,
            ContentPurity::Nsfw => Self::Nsfw,
        }
    }
}

impl From<bp_catalog::ContentRating> for ContentRating {
    fn from(value: bp_catalog::ContentRating) -> Self {
        match value {
            bp_catalog::ContentRating::Sfw => Self::Sfw,
            bp_catalog::ContentRating::Sketchy => Self::Sketchy,
            bp_catalog::ContentRating::Nsfw => Self::Nsfw,
        }
    }
}

impl From<ContentRating> for bp_catalog::ContentRating {
    fn from(value: ContentRating) -> Self {
        match value {
            ContentRating::Sfw => Self::Sfw,
            ContentRating::Sketchy => Self::Sketchy,
            ContentRating::Nsfw => Self::Nsfw,
        }
    }
}

/// Curated Wallhaven palette swatches matching Wallhaven API `colors` hex values (`ADR-0011`).
pub const WALLHAVEN_COLOR_SWATCHES: [u32; 10] = [
    0x000000, 0x424153, 0xFFFFFF, 0xCC3333, 0xFF6600,
    0xE7D8B1, 0x669900, 0x0066CC, 0x663399, 0xEA4C88,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    Fill,
    Fit,
    Stretch,
}

/// Per-source network fetch status surfaced in Library empty states (prevents offline/429
/// errors from silently collapsing into a misleading "NO WALLPAPERS FOUND" card).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SourceFetchStatus {
    #[default]
    Idle,
    Offline,
    RateLimited,
    AuthError,
    Error(String),
}

/// Discovered on-disk cached/downloaded/imported wallpaper shown in Studio's collapsible `SAVED` drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWallpaperItem {
    pub id: AssetId,
    pub title: String,
    pub source: ItemSource,
    pub source_label: String,
    pub kind: ItemKind,
    pub rating: ContentRating,
    pub path: String,
    pub thumb_image_id: u32,
    pub mtime_sec: u64,
}

#[derive(Clone, Debug)]
pub struct LibraryItem {
    /// Stable non-zero identifier used across virtualization, hover, hit-test, and LRU thumbnails.
    pub id: AssetId,
    pub title: String,
    pub kind: ItemKind,
    pub source: ItemSource,
    /// Per-item content rating (`Sfw` / `Sketchy` / `Nsfw`).
    pub rating: ContentRating,
    /// Master width in pixels (`0` if procedural shader / unknown).
    pub width: u32,
    /// Master height in pixels (`0` if procedural shader / unknown).
    pub height: u32,
    /// Verified whole tags from catalog v2, shader metadata, or Wallhaven proofs (never raw titles).
    pub tags: Vec<String>,
    /// Verified source category (`"anime"`, `"general"`, `"people"`, or `None`).
    pub category: Option<String>,
    /// Measured relative luminance in `0.0..=1.0`, if known.
    pub luma: Option<f32>,
    /// Verified 24-bit RGB palette entries.
    pub colors: Vec<u32>,
    /// Optional registered presenter image ID (full 384x216 / 480x270 thumbnail).
    pub thumb_image_id: u32,
    /// Optional registered presenter LQIP image ID (64x36 placeholder).
    pub lqip_image_id: u32,
    /// 0.0 = showing LQIP, 1.0 = sharp thumbnail fully faded in (`160ms`).
    pub sharp_alpha: f32,
    /// Masonry aspect ratio factor (height / width).
    pub height_ratio: f32,
}

#[derive(Clone, Debug)]
pub struct MonitorSpec {
    pub id: String,
    pub label: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveDrag {
    None,
    Scale,
    Density,
    Speed,
    Grain,
    Crt,
    Chroma,
    SplitWipe,
    FxMotion,
    FxParam(u8),
    FxChipScroll,
}

/// Bounded LRU cache key for filtered/interleaved Library search results (`O2.3`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FilterCacheKey {
    pub catalog_rev: u64,
    pub items_len: usize,
    pub query: String,
    pub filter_tab: FilterTab,
    pub sort: WallhavenSorting,
    pub top_range: WallhavenTopRange,
    pub topic: WallhavenTopic,
    pub purity: ContentPurity,
    pub nsfw_only: bool,
    pub res_filter: ResolutionFilter,
    pub aspect_filter: AspectFilter,
    pub kind_filter: KindFilter,
    pub category: WallhavenCategory,
    pub color_filter: Option<u32>,
    pub wallhaven_enabled: bool,
    pub konachan_enabled: bool,
    pub has_alphacoders_key: bool,
    pub wh_results_query: Option<String>,
    pub extra_results_query: Option<String>,
}

const FILTER_CACHE_CAP: usize = 16;

#[derive(Clone, Debug, Default)]
struct LibraryFilterCache {
    entries: VecDeque<(FilterCacheKey, Arc<Vec<usize>>)>,
    hits: u64,
    misses: u64,
}

impl LibraryFilterCache {
    fn get(&mut self, key: &FilterCacheKey) -> Option<Arc<Vec<usize>>> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == key) {
            self.hits = self.hits.saturating_add(1);
            if pos > 0 {
                if let Some(entry) = self.entries.remove(pos) {
                    let val = Arc::clone(&entry.1);
                    self.entries.push_front(entry);
                    return Some(val);
                }
            }
            return self.entries.front().map(|(_, v)| Arc::clone(v));
        }
        None
    }

    fn insert(&mut self, key: FilterCacheKey, indices: Vec<usize>) -> Arc<Vec<usize>> {
        self.misses = self.misses.saturating_add(1);
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= FILTER_CACHE_CAP {
            self.entries.pop_back();
        }
        let shared = Arc::new(indices);
        self.entries.push_front((key, Arc::clone(&shared)));
        shared
    }

    fn clear_stale_rev(&mut self, catalog_rev: u64) {
        self.entries.retain(|(k, _)| k.catalog_rev == catalog_rev);
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Clone)]
pub struct GuiState {
    pub view: GuiView,
    pub theme_id: ThemeId,
    pub auto_adapt: bool,
    pub auto_adapt_dark: bool,
    pub wallpaper_luma: f32,
    pub bottom_left_luma: f32,
    pub ui_scale: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,

    // Active canvas image slot (1 = Studio hero; 0 = procedural architectural backdrop).
    pub hero_image_id: u32,

    // Library
    pub items: Vec<LibraryItem>,
    pub selected_idx: usize,
    pub selected_asset_id: Option<AssetId>,
    pub hovered_idx: Option<usize>,
    pub hovered_asset_id: Option<AssetId>,
    pub filter: FilterTab,
    pub res_filter: ResolutionFilter,
    pub aspect_filter: AspectFilter,
    pub kind_filter: KindFilter,
    pub wallhaven_enabled: bool,
    pub konachan_enabled: bool,
    pub wallhaven_category: WallhavenCategory,
    pub wallhaven_sorting: WallhavenSorting,
    pub wallhaven_top_range: WallhavenTopRange,
    pub wallhaven_topic: WallhavenTopic,
    pub content_purity: ContentPurity,
    pub nsfw_only: bool,
    pub color_filter: Option<u32>,
    /// Committed active Wallhaven API key (only updated on explicit commit, never per keystroke).
    pub wh_api_key_input: String,
    /// Uncommitted edit buffer for the Wallhaven API key input.
    pub wh_api_key_draft: String,
    pub wh_api_key_editing: bool,
    /// Committed active Alpha Coders API key (only updated on explicit commit, never per keystroke).
    pub ac_api_key_input: String,
    /// Uncommitted edit buffer for the Alpha Coders API key input.
    pub ac_api_key_draft: String,
    pub ac_api_key_editing: bool,
    pub wallhaven_page: u32,
    pub wallhaven_last_page: u32,
    pub wallhaven_total: u32,
    pub wallhaven_loading_more: bool,
    pub wallhaven_searching: bool,
    /// Raw trimmed query string that produced the current instant Wallhaven batch.
    pub wallhaven_results_query: Option<String>,
    /// Raw trimmed query string that produced the current live Extra Sources batches.
    pub extra_results_query: Option<String>,
    pub extra_loading_space: bool,
    pub extra_loading_poly: bool,
    pub extra_loading_konachan: bool,
    pub extra_loading_alphacoders: bool,
    pub wh_fetch_status: SourceFetchStatus,
    pub space_fetch_status: SourceFetchStatus,
    pub konachan_fetch_status: SourceFetchStatus,
    pub alphacoders_fetch_status: SourceFetchStatus,
    pub space_page: u16,
    pub space_has_more: bool,
    pub polyhaven_page: u16,
    pub polyhaven_has_more: bool,
    pub konachan_page: u16,
    pub konachan_has_more: bool,
    pub alphacoders_page: u16,
    pub alphacoders_has_more: bool,
    pub query: String,
    pub filters_open: bool,
    pub search_open: bool,
    pub import_open: bool,
    pub import_path: String,
    pub scroll_y: f32,
    pub library_scroll_y: f32,
    pub studio_scroll_y: f32,
    pub studio_drawer_open: bool,
    pub studio_drawer_scroll_y: f32,
    pub saved_items: Vec<SavedWallpaperItem>,
    pub library_rev: u64,
    pub catalog_rev: u64,
    pub masonry: MasonryLayout,
    filter_cache: RefCell<LibraryFilterCache>,
    pub drag_over_window: bool,
    pub dropped_files: Vec<String>,

    // Primary Effects Studio mode (mutually exclusive)
    pub fx_mode: FxMode,
    pub fx_state: FxState,
    pub fx_palette: FxPalette,
    pub fx_bayer: u8,
    pub fx_scale: f32,
    pub fx_density: f32,
    pub fx_speed: f32,

    // Stackable Post-FX toggles + amounts (separate from primary mode)
    pub post_crt: bool,
    pub fx_crt: f32,
    pub post_chroma: bool,
    pub fx_chroma: f32,
    pub post_grain: bool,
    pub fx_grain: f32,
    pub split_enabled: bool,
    pub split_pos: f32,
    pub depth_ai_enabled: bool,
    pub depth_model_state: DepthModelUiState,

    // Displays & Daemon state
    pub monitors: Vec<MonitorSpec>,
    pub target_display: String,
    pub fit_mode: FitMode,
    pub render_scale: f32,
    pub fps_limit: u32,
    /// Live daemon telemetry FPS reported over IPC (never overwrites the user's `fps_limit`).
    pub daemon_fps: Option<u32>,
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
    pub autostart_enabled: bool,
    pub autostart_supported: bool,
    pub daemon_running: bool,
    pub daemon_paused: bool,
    pub daemon_auto_paused: bool,
    pub daemon_rss_mb: f32,
    pub daemon_gpu_ms: f32,
    pub ipc_busy: bool,
    pub status: String,
    pub status_kind: StatusKind,
    pub status_tag: Option<StatusTag>,
    pub status_dismissed: bool,
    pub status_ttl_sec: f32,
    pub status_scope: Option<GuiView>,

    // Interaction & motion
    pub active_drag: ActiveDrag,
    pub hovered_hit: Option<crate::clay::HitAction>,
    pub hovered_hit_rect: Option<(f32, f32, f32, f32)>,
    pub applied_asset_id: Option<AssetId>,
    pub applied_dirty: bool,
    pub motion: GuiMotion,
    pub quit_requested: bool,
    pub haptic_count: u32,
}

impl std::fmt::Debug for GuiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuiState")
            .field("view", &self.view)
            .field("theme_id", &self.theme_id)
            .field("viewport_w", &self.viewport_w)
            .field("viewport_h", &self.viewport_h)
            .field("items_len", &self.items.len())
            .field("saved_items_len", &self.saved_items.len())
            .field("studio_drawer_open", &self.studio_drawer_open)
            .field("selected_idx", &self.selected_idx)
            .field("filter", &self.filter)
            .field("query", &self.query)
            .field("color_filter", &self.color_filter)
            .field("konachan_enabled", &self.konachan_enabled)
            .field("wh_api_key_input", &"<redacted>")
            .field("wh_api_key_draft", &"<redacted>")
            .field("wh_api_key_editing", &self.wh_api_key_editing)
            .field("ac_api_key_input", &"<redacted>")
            .field("ac_api_key_draft", &"<redacted>")
            .field("ac_api_key_editing", &self.ac_api_key_editing)
            .field("active_drag", &self.active_drag)
            .field("fps_limit", &self.fps_limit)
            .field("daemon_fps", &self.daemon_fps)
            .finish_non_exhaustive()
    }
}

impl GuiState {
    pub fn new(view: GuiView, theme_id: ThemeId, reduced_motion: bool) -> Self {
        let luma = if theme_id.is_dark() { 0.24 } else { 0.78 };
        let (pal, dark) = resolve_theme_palette(theme_id, false, luma, theme_id.is_dark());
        let items = default_items();
        let selected_asset_id = items.first().map(|it| it.id);
        let mut s = Self {
            view,
            theme_id,
            auto_adapt: false,
            auto_adapt_dark: dark,
            wallpaper_luma: luma,
            bottom_left_luma: luma,
            ui_scale: 2.0,
            viewport_w: 1280.0,
            viewport_h: 760.0,
            hero_image_id: 0,
            items,
            selected_idx: 0,
            selected_asset_id,
            hovered_idx: None,
            hovered_asset_id: None,
            filter: FilterTab::All,
            res_filter: ResolutionFilter::Any,
            aspect_filter: AspectFilter::Any,
            kind_filter: KindFilter::All,
            wallhaven_enabled: true,
            konachan_enabled: false,
            wallhaven_category: WallhavenCategory::All,
            wallhaven_sorting: WallhavenSorting::Toplist,
            wallhaven_top_range: WallhavenTopRange::Month1,
            wallhaven_topic: WallhavenTopic::All,
            content_purity: ContentPurity::Sfw,
            nsfw_only: false,
            color_filter: None,
            wh_api_key_input: String::new(),
            wh_api_key_draft: String::new(),
            wh_api_key_editing: false,
            ac_api_key_input: String::new(),
            ac_api_key_draft: String::new(),
            ac_api_key_editing: false,
            wallhaven_page: 0,
            wallhaven_last_page: 0,
            wallhaven_total: 0,
            wallhaven_loading_more: false,
            wallhaven_searching: false,
            wallhaven_results_query: None,
            extra_results_query: None,
            extra_loading_space: false,
            extra_loading_poly: false,
            extra_loading_konachan: false,
            extra_loading_alphacoders: false,
            wh_fetch_status: SourceFetchStatus::Idle,
            space_fetch_status: SourceFetchStatus::Idle,
            konachan_fetch_status: SourceFetchStatus::Idle,
            alphacoders_fetch_status: SourceFetchStatus::Idle,
            space_page: 0,
            space_has_more: false,
            polyhaven_page: 0,
            polyhaven_has_more: false,
            konachan_page: 0,
            konachan_has_more: false,
            alphacoders_page: 0,
            alphacoders_has_more: false,
            query: String::new(),
            filters_open: false,
            search_open: false,
            import_open: false,
            import_path: String::new(),
            scroll_y: 0.0,
            library_scroll_y: 0.0,
            studio_scroll_y: 0.0,
            studio_drawer_open: false,
            studio_drawer_scroll_y: 0.0,
            saved_items: Vec::new(),
            library_rev: 1,
            catalog_rev: 1,
            masonry: MasonryLayout::default(),
            filter_cache: RefCell::new(LibraryFilterCache::default()),
            drag_over_window: false,
            dropped_files: Vec::new(),
            fx_mode: FxMode::Ascii,
            fx_state: FxState::default(),
            fx_palette: FxPalette::Orig,
            fx_bayer: 4,
            fx_scale: 0.75,
            fx_density: 64.0,
            fx_speed: 1.0,
            post_crt: false,
            fx_crt: 0.35,
            post_chroma: false,
            fx_chroma: 0.25,
            post_grain: false,
            fx_grain: 0.0,
            split_enabled: false,
            split_pos: 0.50,
            depth_ai_enabled: false,
            depth_model_state: DepthModelUiState::NotInstalled,
            monitors: default_monitors(),
            target_display: "d1".to_string(),
            fit_mode: FitMode::Fill,
            render_scale: 1.0,
            fps_limit: 60,
            daemon_fps: None,
            pause_fullscreen: true,
            pause_battery: true,
            autostart_enabled: false,
            autostart_supported: cfg!(any(target_os = "macos", target_os = "windows")),
            daemon_running: false,
            daemon_paused: false,
            daemon_auto_paused: false,
            daemon_rss_mb: 0.0,
            daemon_gpu_ms: 0.0,
            ipc_busy: false,
            status: String::new(),
            status_kind: StatusKind::Info,
            status_tag: None,
            status_dismissed: false,
            status_ttl_sec: 0.0,
            status_scope: None,
            active_drag: ActiveDrag::None,
            hovered_hit: None,
            hovered_hit_rect: None,
            applied_asset_id: None,
            applied_dirty: false,
            motion: GuiMotion::new(pal, reduced_motion),
            quit_requested: false,
            haptic_count: 0,
        };
        s.sync_tab_spring_snap();
        s.sync_layout();
        s
    }

    pub fn set_theme(&mut self, id: ThemeId) {
        self.theme_id = id;
        let (pal, next_dark) = resolve_theme_palette(id, self.auto_adapt, self.wallpaper_luma, self.auto_adapt_dark);
        if self.auto_adapt {
            self.auto_adapt_dark = next_dark;
        }
        self.motion.theme_fade.transition_to(pal, self.motion.reduced_motion);
    }

    pub fn set_auto_adapt(&mut self, on: bool) {
        self.auto_adapt = on;
        let (pal, next_dark) = resolve_theme_palette(self.theme_id, on, self.wallpaper_luma, self.auto_adapt_dark);
        if on {
            self.auto_adapt_dark = next_dark;
        }
        self.motion.theme_fade.transition_to(pal, self.motion.reduced_motion);
    }

    pub fn set_wallpaper_luma(&mut self, luma: f32, bottom_left_luma: f32) {
        let clamped = if luma.is_finite() { luma.clamp(0.0, 1.0) } else { self.wallpaper_luma };
        let clamped_bl = if bottom_left_luma.is_finite() {
            bottom_left_luma.clamp(0.0, 1.0)
        } else {
            self.bottom_left_luma
        };
        self.wallpaper_luma = clamped;
        self.bottom_left_luma = clamped_bl;
        let (pal, next_dark) =
            resolve_theme_palette(self.theme_id, self.auto_adapt, self.wallpaper_luma, self.auto_adapt_dark);
        if self.auto_adapt {
            self.auto_adapt_dark = next_dark;
        }
        self.motion.theme_fade.transition_to(pal, self.motion.reduced_motion);
    }

    pub fn set_split_pos(&mut self, pos: f32, snap: bool) {
        let clamped = if pos.is_finite() { pos.clamp(0.05, 0.95) } else { 0.50 };
        self.split_pos = clamped;
        self.motion.split_pos.set_target(clamped, snap || self.motion.reduced_motion);
    }

    pub fn set_status(&mut self, msg: String) {
        let trimmed = msg.trim();
        if trimmed.is_empty() {
            self.clear_status();
            return;
        }
        if trimmed.ends_with("...") || trimmed.ends_with('\u{2026}') {
            self.set_status_busy(msg, None);
        } else if is_error_status(trimmed) {
            self.set_status_error(msg);
        } else {
            self.set_status_info(msg);
        }
    }

    pub fn clear_status(&mut self) {
        self.status.clear();
        self.status_kind = StatusKind::Info;
        self.status_tag = None;
        self.status_dismissed = true;
        self.status_ttl_sec = 0.0;
        self.status_scope = None;
    }

    pub fn set_status_info(&mut self, msg: String) {
        if msg.trim().is_empty() {
            self.clear_status();
            return;
        }
        self.status = msg;
        self.status_kind = StatusKind::Info;
        self.status_tag = None;
        self.status_dismissed = false;
        self.status_ttl_sec = STATUS_TTL_INFO_SEC;
        self.status_scope = Some(self.view);
    }

    pub fn set_status_busy(&mut self, msg: String, tag: Option<StatusTag>) {
        if msg.trim().is_empty() {
            self.clear_status();
            return;
        }
        self.status = msg;
        self.status_kind = StatusKind::Busy;
        self.status_tag = tag;
        self.status_dismissed = false;
        self.status_ttl_sec = f32::INFINITY;
        self.status_scope = Some(self.view);
    }

    pub fn set_status_error(&mut self, msg: String) {
        if msg.trim().is_empty() {
            self.clear_status();
            return;
        }
        self.status = msg;
        self.status_kind = StatusKind::Error;
        self.status_tag = None;
        self.status_dismissed = false;
        self.status_ttl_sec = STATUS_TTL_ERROR_SEC;
        self.status_scope = Some(self.view);
    }

    pub fn clear_status_tag(&mut self, tag: StatusTag) -> bool {
        if self.status_tag == Some(tag) && self.status_is_visible() {
            self.dismiss_status();
            true
        } else {
            false
        }
    }

    pub fn status_is_error(&self) -> bool {
        self.status_kind == StatusKind::Error
    }

    pub fn status_is_busy(&self) -> bool {
        self.status_kind == StatusKind::Busy
    }

    pub fn dismiss_status(&mut self) {
        self.status_dismissed = true;
        self.status_ttl_sec = 0.0;
        self.status_tag = None;
    }

    /// Returns `true` when the toast has remaining TTL, is not dismissed, and is in scope.
    pub fn status_is_visible(&self) -> bool {
        if self.status_dismissed || self.status.trim().is_empty() {
            return false;
        }
        if self.status_ttl_sec.is_nan() || self.status_ttl_sec <= 0.0 {
            return false;
        }
        if let Some(scope) = self.status_scope {
            if scope != self.view && self.status_kind != StatusKind::Error {
                return false;
            }
        }
        true
    }

    /// Returns `true` when any text input in the active view currently owns keyboard focus.
    pub fn has_text_input_focus(&self) -> bool {
        (self.view == GuiView::Library
            && (self.wh_api_key_editing
                || self.ac_api_key_editing
                || self.search_open
                || self.import_open))
            || (self.view == GuiView::Studio && self.fx_state.fx_search_focused)
    }

    /// Dismiss active text-input focus and uncommitted API key drafts (e.g. on outside click).
    /// Preserves `import_path` so an accidental click outside the Import bar never destroys a typed path.
    pub fn blur_text_inputs(&mut self) {
        self.fx_state.fx_search_focused = false;
        self.cancel_wh_api_key_edit();
        self.cancel_ac_api_key_edit();
        self.search_open = false;
        self.import_open = false;
    }

    /// Dismiss only uncommitted API key edits without closing an open Search bar.
    pub fn blur_api_key_edits(&mut self) {
        self.cancel_wh_api_key_edit();
        self.cancel_ac_api_key_edit();
    }

    /// Decrement toast TTL by `dt_sec`. Returns `true` while active or on the exact expiry frame.
    pub fn tick_status(&mut self, dt_sec: f32) -> bool {
        if !self.status_is_visible() {
            return false;
        }
        if self.status_ttl_sec.is_infinite() {
            return true;
        }
        let dt = if dt_sec.is_finite() && dt_sec > 0.0 { dt_sec } else { 0.0 };
        self.status_ttl_sec = (self.status_ttl_sec - dt).max(0.0);
        if self.status_ttl_sec <= 0.0 {
            self.status_dismissed = true;
            return true;
        }
        true
    }

    pub fn set_fx_category(&mut self, cat: FxCategory) {
        if self.fx_state.active_category != cat {
            self.fx_state.active_category = cat;
            self.fx_state.chip_scroll_y = 0.0;
            if cat != FxCategory::All {
                self.fx_state.fx_search_focused = false;
            }
        }
    }

    pub fn set_fx_motion(&mut self, value: f32) {
        let clamped = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let snapped = if clamped < 0.03 { 0.0 } else { clamped };
        self.fx_state.motion = snapped;
        if snapped >= 0.03 {
            self.fx_state.last_nonzero_motion = snapped;
        }
    }

    pub fn toggle_fx_motion(&mut self) {
        if self.fx_state.motion > 0.001 {
            self.fx_state.last_nonzero_motion = self.fx_state.motion.clamp(0.15, 1.0);
            self.fx_state.motion = 0.0;
        } else {
            let fallback = studio_fx_desc(self.fx_state.selected_fx)
                .default_motion
                .max(self.fx_state.last_nonzero_motion)
                .max(0.55);
            self.fx_state.motion = fallback.clamp(0.15, 1.0);
        }
    }

    pub fn push_fx_search_char(&mut self, ch: char) {
        if self.fx_state.fx_search.chars().count() >= 48 || ch.is_control() {
            return;
        }
        self.fx_state.fx_search.push(ch);
        self.fx_state.chip_scroll_y = 0.0;
    }

    pub fn pop_fx_search_char(&mut self) {
        if self.fx_state.fx_search.pop().is_some() {
            self.fx_state.chip_scroll_y = 0.0;
        }
    }

    pub fn clear_fx_search(&mut self) {
        self.fx_state.fx_search.clear();
        self.fx_state.chip_scroll_y = 0.0;
    }

    pub fn select_studio_fx(&mut self, id: StudioFxId) {
        let desc = studio_fx_desc(id);
        let was_particles = self.fx_state.live_fx == Some(LiveFxId::Particles);
        let changed = self.fx_state.selected_fx != id || self.fx_state.live_fx.is_some();
        if id != StudioFxId::Clean && self.fx_state.active_category != FxCategory::All {
            self.fx_state.active_category = desc.category;
        }
        if was_particles {
            // Particles repurposes `fx_palette` as weather kind (AUTO|SNOW|FLIES|RAIN|EMBER);
            // reset to Orig when leaving Particles so weather presets never leak as retro palettes.
            self.fx_palette = FxPalette::Orig;
        }
        if changed {
            self.fx_state.param_a = 0.5;
            self.fx_state.param_b = 0.5;
            self.fx_state.param_c = 0.5;
        }
        match id {
            StudioFxId::MatrixRain => {
                self.fx_state.selected_fx = id;
                self.fx_state.live_fx = None;
                self.fx_state.matrix_rain = true;
                self.fx_state.motion = desc.default_motion;
                self.fx_mode = FxMode::Clean;
            }
            _ => {
                self.fx_state.selected_fx = id;
                self.fx_state.live_fx = None;
                self.fx_state.matrix_rain = false;
                self.fx_state.motion = desc.default_motion;
                if let Some(legacy) = desc.legacy_mode {
                    self.fx_mode = legacy;
                } else {
                    self.fx_mode = FxMode::Clean;
                }
                if id == StudioFxId::Clean {
                    self.fx_palette = FxPalette::Orig;
                    self.post_grain = false;
                    self.fx_grain = 0.0;
                    self.post_crt = false;
                    self.post_chroma = false;
                    self.split_enabled = false;
                }
            }
        }
    }

    /// Returns `true` when any visual FX pass, palette, post-FX, or AI depth is active.
    pub fn fx_is_active(&self) -> bool {
        self.fx_state.live_fx.is_some()
            || self.fx_state.selected_fx != StudioFxId::Clean
            || self.fx_mode != FxMode::Clean
            || self.fx_palette != FxPalette::Orig
            || (self.post_crt && self.fx_crt > 0.001)
            || (self.post_chroma && self.fx_chroma > 0.001)
            || (self.post_grain && self.fx_grain > 0.001)
            || (self.depth_ai_enabled && self.depth_model_state == DepthModelUiState::Ready)
    }

    /// Returns `true` when any Studio FX control differs from its clean default (shows `[ RESET ]`).
    pub fn fx_is_modified(&self) -> bool {
        self.fx_is_active()
            || self.split_enabled
            || self.post_crt
            || self.post_chroma
            || self.post_grain
            || self.depth_ai_enabled
            || self.fx_bayer != 4
            || self.fx_state.motion > 0.001
            || (self.fx_speed - 1.0).abs() > 0.01
            || (self.fx_scale - 0.75).abs() > 0.01
            || (self.fx_density - 64.0).abs() > 0.5
            || (self.fx_crt - 0.35).abs() > 0.01
            || (self.fx_chroma - 0.25).abs() > 0.01
            || (self.fx_state.param_a - 0.5).abs() > 0.01
            || (self.fx_state.param_b - 0.5).abs() > 0.01
            || (self.fx_state.param_c - 0.5).abs() > 0.01
    }

    /// Reset all Studio FX modes, sliders, palettes, split compare, and depth toggle to clean defaults.
    pub fn reset_studio_fx(&mut self) {
        let active_category = self.fx_state.active_category;
        let chip_scroll_y = self.fx_state.chip_scroll_y;
        let fx_search = std::mem::take(&mut self.fx_state.fx_search);
        let fx_search_focused = self.fx_state.fx_search_focused;
        self.fx_mode = FxMode::Clean;
        self.fx_state = FxState {
            active_category,
            selected_fx: StudioFxId::Clean,
            chip_scroll_y,
            fx_search,
            fx_search_focused,
            ..FxState::default()
        };
        self.fx_palette = FxPalette::Orig;
        self.fx_bayer = 4;
        self.fx_scale = 0.75;
        self.fx_density = 64.0;
        self.fx_speed = 1.0;
        self.post_crt = false;
        self.fx_crt = 0.35;
        self.post_chroma = false;
        self.fx_chroma = 0.25;
        self.post_grain = false;
        self.fx_grain = 0.0;
        self.split_enabled = false;
        self.set_split_pos(crate::motion::DETENT_SPLIT, true);
        self.depth_ai_enabled = false;
        self.active_drag = ActiveDrag::None;
        self.motion.detents.reset();
    }

    /// Auto-disable `[ A/B ]` split wipe if turning off a slider/palette leaves zero active FX.
    pub fn sync_split_guard(&mut self) {
        if !self.fx_is_active() {
            self.split_enabled = false;
        }
    }

    /// Toggle `[ A/B ]` split compare via `\` keyboard shortcut (disabled on `Clean` when `!fx_active`).
    pub fn toggle_split_shortcut(&mut self) -> bool {
        if self.fx_is_active() || self.split_enabled {
            self.split_enabled = !self.split_enabled;
            true
        } else {
            false
        }
    }

    /// Returns `true` when the currently selected item in Studio/Library is a procedural/custom shader.
    pub fn selected_item_is_shader(&self) -> bool {
        if let Some(aid) = self.effective_selected_id() {
            if let Some(it) = self.items.iter().find(|it| it.id == aid) {
                return it.kind == ItemKind::Shader;
            }
            if let Some(sv) = self.saved_items.iter().find(|it| it.id == aid) {
                return sv.kind == ItemKind::Shader;
            }
        }
        self.items
            .get(self.selected_idx)
            .is_some_and(|it| it.kind == ItemKind::Shader)
    }

    /// Returns `true` when `items` contains at least one `Video` or `Scene` entry.
    pub fn has_video_or_scene_items(&self) -> bool {
        self.items
            .iter()
            .any(|it| matches!(it.kind, ItemKind::Video | ItemKind::Scene))
    }

    /// Returns `true` when the `KIND:` filter row is relevant for the active Library tab
    /// (only `ALL` and `CURATED` can surface local/curated videos or scenes).
    pub fn has_visible_video_or_scene_items(&self) -> bool {
        match self.filter {
            FilterTab::All => self.has_video_or_scene_items(),
            FilterTab::Curated => self.items.iter().any(|it| {
                matches!(it.source, ItemSource::Curated | ItemSource::Local)
                    && matches!(it.kind, ItemKind::Video | ItemKind::Scene)
            }),
            _ => false,
        }
    }

    /// Active fetch status for the currently selected Library source tab.
    pub fn active_source_fetch_status(&self) -> &SourceFetchStatus {
        match self.filter {
            FilterTab::Wallhaven => &self.wh_fetch_status,
            FilterTab::Space => &self.space_fetch_status,
            FilterTab::Konachan => &self.konachan_fetch_status,
            FilterTab::AlphaCoders => &self.alphacoders_fetch_status,
            FilterTab::All => {
                if self.wh_fetch_status != SourceFetchStatus::Idle {
                    &self.wh_fetch_status
                } else if self.space_fetch_status != SourceFetchStatus::Idle {
                    &self.space_fetch_status
                } else {
                    &SourceFetchStatus::Idle
                }
            }
            _ => &SourceFetchStatus::Idle,
        }
    }

    /// Reset fetch status back to `Idle` for a source tab (e.g. on manual retry or filter reset).
    pub fn clear_source_fetch_status(&mut self, tab: FilterTab) {
        match tab {
            FilterTab::Wallhaven => self.wh_fetch_status = SourceFetchStatus::Idle,
            FilterTab::Space => self.space_fetch_status = SourceFetchStatus::Idle,
            FilterTab::Konachan => self.konachan_fetch_status = SourceFetchStatus::Idle,
            FilterTab::AlphaCoders => self.alphacoders_fetch_status = SourceFetchStatus::Idle,
            FilterTab::All => {
                self.wh_fetch_status = SourceFetchStatus::Idle;
                self.space_fetch_status = SourceFetchStatus::Idle;
                self.konachan_fetch_status = SourceFetchStatus::Idle;
                self.alphacoders_fetch_status = SourceFetchStatus::Idle;
            }
            _ => {}
        }
    }

    /// Count active popover filters applicable to the current tab (excluding `content_purity`,
    /// which is always directly visible on its dedicated Filter Blade pill).
    pub fn active_popover_filter_count(&self) -> usize {
        if self.filter == FilterTab::Shaders {
            return 0;
        }
        let mut count = 0usize;
        if self.res_filter != ResolutionFilter::Any {
            count += 1;
        }
        if self.content_purity == ContentPurity::Nsfw && self.nsfw_only {
            count += 1;
        }
        if self.aspect_filter != AspectFilter::Any {
            count += 1;
        }
        if self.kind_filter != KindFilter::All && self.has_visible_video_or_scene_items() {
            count += 1;
        }
        let is_wh_tab = matches!(self.filter, FilterTab::All | FilterTab::Wallhaven);
        if is_wh_tab {
            if self.wallhaven_category != WallhavenCategory::All {
                count += 1;
            }
            if self.wallhaven_sorting != WallhavenSorting::Toplist
                || self.wallhaven_top_range != WallhavenTopRange::Month1
            {
                count += 1;
            }
        }
        if matches!(
            self.filter,
            FilterTab::All | FilterTab::Wallhaven | FilterTab::Curated
        ) && self.color_filter.is_some()
        {
            count += 1;
        }
        count
    }

    pub fn select_live_fx(&mut self, id: LiveFxId) {
        if self.fx_state.live_fx != Some(id) {
            // LIVE environmental modes never inherit retro studio palettes, and Particles
            // repurposes `fx_palette` as weather kind (AUTO|SNOW|FLIES|RAIN|EMBER).
            self.fx_palette = FxPalette::Orig;
        }
        self.fx_state.active_category = FxCategory::Live;
        self.fx_state.live_fx = Some(id);
        self.fx_state.selected_fx = StudioFxId::Clean;
        self.fx_state.matrix_rain = false;
        self.fx_mode = FxMode::Clean;
    }

    pub fn toggle_depth_ai(&mut self) {
        if self.depth_model_state == DepthModelUiState::Ready {
            self.depth_ai_enabled = !self.depth_ai_enabled;
        } else {
            self.depth_ai_enabled = false;
        }
    }

    pub fn set_view(&mut self, v: GuiView) {
        if self.view != v {
            // Persist active scroll slot for the outgoing view and restore the incoming view slot.
            match self.view {
                GuiView::Library => {
                    self.library_scroll_y = if self.scroll_y.is_finite() {
                        self.scroll_y.clamp(0.0, self.masonry.max_scroll_y())
                    } else {
                        0.0
                    };
                    // Close Library-only overlays & discard uncommitted key drafts when navigating away (`A03-14`).
                    self.search_open = false;
                    self.import_open = false;
                    self.filters_open = false;
                    self.cancel_wh_api_key_edit();
                    self.cancel_ac_api_key_edit();
                }
                GuiView::Studio => {
                    let max_studio = self.items.len().saturating_sub(STUDIO_INDEX_VISIBLE_ROWS) as f32
                        * STUDIO_INDEX_ROW_H;
                    self.studio_scroll_y = if self.scroll_y.is_finite() {
                        self.scroll_y.clamp(0.0, max_studio)
                    } else {
                        0.0
                    };
                    self.fx_state.fx_search_focused = false;
                }
                GuiView::Displays => {}
            }
            self.active_drag = ActiveDrag::None;
            self.hovered_hit = None;
            self.hovered_hit_rect = None;
            if self.status_scope.is_some_and(|sc| sc != v) && self.status_kind != StatusKind::Error {
                self.dismiss_status();
            }
            self.view = v;
            self.scroll_y = match v {
                GuiView::Library => {
                    if self.library_scroll_y.is_finite() {
                        self.library_scroll_y.clamp(0.0, self.masonry.max_scroll_y())
                    } else {
                        0.0
                    }
                }
                GuiView::Studio => {
                    let max_studio = self.items.len().saturating_sub(STUDIO_INDEX_VISIBLE_ROWS) as f32
                        * STUDIO_INDEX_ROW_H;
                    if self.studio_scroll_y.is_finite() {
                        self.studio_scroll_y.clamp(0.0, max_studio)
                    } else {
                        0.0
                    }
                }
                GuiView::Displays => 0.0,
            };
        }
        self.sync_tab_spring();
    }

    fn tab_underline_metrics(view: GuiView) -> (f32, f32) {
        match view {
            GuiView::Library => (0.0, 58.0),
            GuiView::Studio => (72.0, 54.0),
            GuiView::Displays => (140.0, 66.0),
        }
    }

    pub fn sync_tab_spring(&mut self) {
        let (x, w) = Self::tab_underline_metrics(self.view);
        self.motion.set_tab_target(x, w);
    }

    /// Snap the tab underline spring directly to the active view (no cold-start slide from Library).
    pub fn sync_tab_spring_snap(&mut self) {
        let (x, w) = Self::tab_underline_metrics(self.view);
        self.motion.tab_underline_x.set_target(x, true);
        self.motion.tab_underline_w.set_target(w, true);
    }

    /// `Escape` closes top-most overlay or visible toast (`Drag -> KeyEdit -> Import -> Filters -> Search -> Drop -> Toast`); NEVER quits.
    pub fn handle_escape(&mut self) {
        if self.active_drag != ActiveDrag::None {
            self.active_drag = ActiveDrag::None;
        } else if self.fx_state.fx_search_focused {
            self.fx_state.fx_search_focused = false;
        } else if self.wh_api_key_editing {
            self.cancel_wh_api_key_edit();
        } else if self.ac_api_key_editing {
            self.cancel_ac_api_key_edit();
        } else if self.import_open {
            self.import_open = false;
            self.import_path.clear();
        } else if self.filters_open {
            self.filters_open = false;
        } else if self.search_open {
            self.search_open = false;
        } else if self.drag_over_window {
            self.drag_over_window = false;
            self.motion.drop_overlay_alpha.set_target(0.0, self.motion.reduced_motion);
        } else if self.status_is_visible() {
            self.dismiss_status();
        } else if self.view == GuiView::Studio && self.studio_drawer_open {
            self.studio_drawer_open = false;
        }
        // Intentionally never sets `quit_requested = true`.
    }

    pub fn set_drag_over(&mut self, active: bool) {
        self.drag_over_window = active;
        self.motion.drop_overlay_alpha.set_target(if active { 1.0 } else { 0.0 }, self.motion.reduced_motion);
    }

    /// Returns `true` when any secondary popover filter differs from default.
    pub fn has_active_popover_filters(&self) -> bool {
        self.res_filter != ResolutionFilter::Any
            || self.aspect_filter != AspectFilter::Any
            || self.kind_filter != KindFilter::All
            || self.wallhaven_category != WallhavenCategory::All
            || self.wallhaven_sorting != WallhavenSorting::Toplist
            || self.wallhaven_top_range != WallhavenTopRange::Month1
            || self.content_purity != ContentPurity::Sfw
            || (self.content_purity == ContentPurity::Nsfw && self.nsfw_only)
            || self.color_filter.is_some()
    }

    /// Returns `true` when any tab, topic, popover filter, or query constrains the catalog.
    pub fn has_any_filter(&self) -> bool {
        self.filter != FilterTab::All
            || self.wallhaven_topic != WallhavenTopic::All
            || !self.query.trim().is_empty()
            || self.has_active_popover_filters()
    }

    pub fn mark_library_dirty(&mut self) {
        self.library_rev = self.library_rev.wrapping_add(1).max(1);
        self.catalog_rev = self.catalog_rev.wrapping_add(1).max(1);
        self.filter_cache.borrow_mut().clear_stale_rev(self.catalog_rev);
    }

    /// Build the cache key covering all inputs that affect Library filtering & interleaving.
    pub fn filter_cache_key(&self) -> FilterCacheKey {
        FilterCacheKey {
            catalog_rev: self.catalog_rev,
            items_len: self.items.len(),
            query: self.query.trim().to_string(),
            filter_tab: self.filter,
            sort: self.wallhaven_sorting,
            top_range: self.wallhaven_top_range,
            topic: self.wallhaven_topic,
            purity: self.content_purity,
            nsfw_only: self.content_purity == ContentPurity::Nsfw && self.nsfw_only,
            res_filter: self.res_filter,
            aspect_filter: self.aspect_filter,
            kind_filter: self.kind_filter,
            category: self.wallhaven_category,
            color_filter: self.color_filter,
            wallhaven_enabled: self.wallhaven_enabled,
            konachan_enabled: self.konachan_enabled,
            has_alphacoders_key: self.has_alphacoders_api_key(),
            wh_results_query: self.wallhaven_results_query.as_deref().map(|s| s.trim().to_string()),
            extra_results_query: self.extra_results_query.as_deref().map(|s| s.trim().to_string()),
        }
    }

    /// Return `(hits, misses)` counters for the Library filter/search cache.
    pub fn filter_cache_stats(&self) -> (u64, u64) {
        let c = self.filter_cache.borrow();
        (c.hits, c.misses)
    }

    /// Clear all cached filtered index slices immediately (e.g. on purity step-down purge).
    pub fn clear_filter_cache(&self) {
        self.filter_cache.borrow_mut().clear();
    }

    /// Returns `true` when `action` is currently hovered at the given control rect.
    /// Disambiguates duplicate actions rendered at distinct rects (e.g. Filter Blade `FILTERS`
    /// vs popover header `[ × ]`, or Filter Blade purity pill vs popover `CONTENT:` segments).
    pub fn is_hit_hovered_at(
        &self,
        action: crate::clay::HitAction,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> bool {
        if self.hovered_hit != Some(action) {
            return false;
        }
        match self.hovered_hit_rect {
            Some((hx, hy, hw, hh)) => {
                let cx = x + w * 0.5;
                let cy = y + h * 0.5;
                cx >= hx - 1.0 && cx <= hx + hw + 1.0 && cy >= hy - 1.0 && cy <= hy + hh + 1.0
            }
            None => true,
        }
    }

    /// Strictly purge any resident items whose [`ContentRating`] exceeds `self.content_purity`,
    /// clear `filter_cache`, and reset selection to the theme default shader if the active item
    /// was purged. Returns the purged [`AssetId`]s so the host pipeline can free GPU slots and
    /// delete cached disk thumbnails.
    pub fn purge_disallowed_items(&mut self) -> Vec<AssetId> {
        let allowed = self.content_purity;
        let mut purged: Vec<AssetId> = self
            .items
            .iter()
            .filter(|it| !allowed.allows(it.rating))
            .map(|it| it.id)
            .collect();
        for sv in &self.saved_items {
            if !allowed.allows(sv.rating) && !purged.contains(&sv.id) {
                purged.push(sv.id);
            }
        }
        self.clear_filter_cache();
        if purged.is_empty() {
            return purged;
        }
        let sel_was_purged = self
            .effective_selected_id()
            .is_some_and(|aid| purged.contains(&aid));
        if self
            .hovered_asset_id
            .is_some_and(|hid| purged.contains(&hid))
        {
            self.hovered_asset_id = None;
            self.hovered_idx = None;
        }
        if self
            .applied_asset_id
            .is_some_and(|aid| purged.contains(&aid))
        {
            self.applied_asset_id = None;
        }
        self.items.retain(|it| allowed.allows(it.rating));
        self.saved_items
            .retain(|sv| allowed.allows(sv.rating) && !purged.contains(&sv.id));
        if sel_was_purged {
            self.select_default_shader_fallback();
        } else {
            self.reconcile_selection();
        }
        self.mark_library_dirty();
        self.sync_layout();
        purged
    }

    /// Purge any resident `ItemSource::Wallhaven` items rated `ContentRating::Nsfw` (used when
    /// the user clears their personal Wallhaven API key while `content_purity == Nsfw`, because
    /// keyless Wallhaven is strictly capped to `Sketchy`).
    pub fn purge_wallhaven_nsfw_items(&mut self) -> Vec<AssetId> {
        let mut purged: Vec<AssetId> = self
            .items
            .iter()
            .filter(|it| it.source == ItemSource::Wallhaven && it.rating == ContentRating::Nsfw)
            .map(|it| it.id)
            .collect();
        for sv in &self.saved_items {
            if sv.source == ItemSource::Wallhaven
                && sv.rating == ContentRating::Nsfw
                && !purged.contains(&sv.id)
            {
                purged.push(sv.id);
            }
        }
        self.clear_filter_cache();
        if purged.is_empty() {
            return purged;
        }
        let sel_was_purged = self
            .effective_selected_id()
            .is_some_and(|aid| purged.contains(&aid));
        if self
            .hovered_asset_id
            .is_some_and(|hid| purged.contains(&hid))
        {
            self.hovered_asset_id = None;
            self.hovered_idx = None;
        }
        if self
            .applied_asset_id
            .is_some_and(|aid| purged.contains(&aid))
        {
            self.applied_asset_id = None;
        }
        self.items
            .retain(|it| !(it.source == ItemSource::Wallhaven && it.rating == ContentRating::Nsfw));
        self.saved_items.retain(|sv| {
            !(purged.contains(&sv.id)
                || (sv.source == ItemSource::Wallhaven && sv.rating == ContentRating::Nsfw))
        });
        if sel_was_purged {
            self.select_default_shader_fallback();
        } else {
            self.reconcile_selection();
        }
        self.mark_library_dirty();
        self.sync_layout();
        purged
    }

    /// Select the theme's matching built-in shader (or first shader / first item) after a Studio hero purge.
    pub fn select_default_shader_fallback(&mut self) {
        let preferred_title = match self.theme_id {
            ThemeId::LimestoneBraun => "LIMESTONE SILK WAVE",
            ThemeId::BlueprintFog => "BLUEPRINT FLOW",
            ThemeId::CeladonSage => "CELADON DEW",
            ThemeId::MorningMist => "ALPINE MIST",
            ThemeId::TwilightSlate => "MONOLITH SHAFT",
        };
        if let Some(idx) = self
            .items
            .iter()
            .position(|it| it.kind == ItemKind::Shader && it.title == preferred_title)
            .or_else(|| self.items.iter().position(|it| it.kind == ItemKind::Shader))
        {
            self.selected_idx = idx;
            self.selected_asset_id = Some(self.items[idx].id);
        } else if !self.items.is_empty() {
            self.selected_idx = 0;
            self.selected_asset_id = Some(self.items[0].id);
        } else {
            self.selected_idx = 0;
            self.selected_asset_id = None;
        }
    }

    /// Reset scroll & stale hover whenever a query or filter changes (`ADR-0009 §5`).
    pub fn reset_scroll_and_hover(&mut self) {
        self.library_scroll_y = 0.0;
        if self.view == GuiView::Library {
            self.scroll_y = 0.0;
        }
        self.hovered_idx = None;
        self.hovered_asset_id = None;
        self.motion.tick_hover(None, 0.0);
        self.motion.tick_hover_asset(None, 0.0);
    }

    pub fn set_filter(&mut self, tab: FilterTab) {
        let auto_enable = (tab == FilterTab::Wallhaven && !self.wallhaven_enabled)
            || (tab == FilterTab::Konachan && !self.konachan_enabled);
        let tab_changed = self.filter != tab;
        if tab_changed || auto_enable {
            self.filter = tab;
            if tab == FilterTab::Wallhaven {
                self.wallhaven_enabled = true;
            } else if tab == FilterTab::Konachan {
                self.konachan_enabled = true;
            }
            if tab_changed && !self.ipc_busy && self.status_scope == Some(GuiView::Library) {
                self.dismiss_status();
            }
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_konachan_enabled(&mut self, enabled: bool) {
        if self.konachan_enabled != enabled {
            self.konachan_enabled = enabled;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn toggle_konachan_enabled(&mut self) {
        self.set_konachan_enabled(!self.konachan_enabled);
    }

    pub fn set_resolution_filter(&mut self, res: ResolutionFilter) {
        if self.res_filter != res {
            self.res_filter = res;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_aspect_filter(&mut self, aspect: AspectFilter) {
        if self.aspect_filter != aspect {
            self.aspect_filter = aspect;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_kind_filter(&mut self, kind: KindFilter) {
        let resolved = if self.has_video_or_scene_items() {
            kind
        } else {
            KindFilter::All
        };
        if self.kind_filter != resolved {
            self.kind_filter = resolved;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_enabled(&mut self, enabled: bool) {
        if self.wallhaven_enabled != enabled {
            self.wallhaven_enabled = enabled;
            if !enabled {
                self.wallhaven_results_query = None;
            }
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_category(&mut self, category: WallhavenCategory) {
        if self.wallhaven_category != category {
            self.wallhaven_category = category;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_sorting(&mut self, sorting: WallhavenSorting) {
        if self.wallhaven_sorting != sorting {
            self.wallhaven_sorting = sorting;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_top_range(&mut self, range: WallhavenTopRange) {
        if self.wallhaven_top_range != range {
            self.wallhaven_top_range = range;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_topic(&mut self, topic: WallhavenTopic) {
        let next = if topic != WallhavenTopic::All && self.wallhaven_topic == topic {
            WallhavenTopic::All
        } else {
            topic
        };
        if self.wallhaven_topic != next {
            self.wallhaven_topic = next;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn has_wallhaven_api_key(&self) -> bool {
        !self.wh_api_key_input.trim().is_empty()
    }

    /// Set global content purity (`SFW | SKETCHY | NSFW`), never blocking `NSFW` when Wallhaven
    /// API key is absent, and immediately purging disallowed items when stepping down.
    pub fn set_content_purity(&mut self, purity: ContentPurity) -> Vec<AssetId> {
        let prev = self.content_purity;
        let prev_nsfw_only = self.nsfw_only;
        self.content_purity = purity;
        if purity != ContentPurity::Nsfw {
            self.nsfw_only = false;
        }
        let purged = if (purity as u8) < (prev as u8) {
            self.purge_disallowed_items()
        } else {
            Vec::new()
        };
        if prev != purity || prev_nsfw_only != self.nsfw_only {
            self.clear_filter_cache();
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
        purged
    }

    /// Toggle dedicated `ONLY NSFW` feed mode (fail-closed: always `false` unless `content_purity == Nsfw`).
    pub fn set_nsfw_only(&mut self, on: bool) {
        let next = on && self.content_purity == ContentPurity::Nsfw;
        if self.nsfw_only != next {
            self.nsfw_only = next;
            self.clear_filter_cache();
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    /// Saved items currently visible under the active purity / `ONLY NSFW` filter.
    pub fn visible_saved_items(&self) -> Vec<&SavedWallpaperItem> {
        let only_nsfw = self.content_purity == ContentPurity::Nsfw && self.nsfw_only;
        self.saved_items
            .iter()
            .filter(|sv| {
                self.content_purity.allows(sv.rating)
                    && (!only_nsfw || sv.rating == ContentRating::Nsfw)
            })
            .collect()
    }

    pub fn set_wallhaven_purity(&mut self, purity: ContentPurity) {
        let _ = self.set_content_purity(purity);
    }

    pub fn focus_wallhaven_key_input(&mut self) {
        self.filters_open = true;
        self.set_hovered_asset(None);
        self.start_wh_api_key_edit();
    }

    pub fn set_color_filter(&mut self, color: Option<u32>) {
        let next = if color.is_some() && self.color_filter == color { None } else { color };
        if self.color_filter != next {
            self.color_filter = next;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    /// Begin editing the Wallhaven API key: snapshot the committed key into the draft buffer.
    /// No-op when already editing so clicking inside the input never wipes an in-progress draft.
    pub fn start_wh_api_key_edit(&mut self) {
        if self.wh_api_key_editing {
            return;
        }
        self.cancel_ac_api_key_edit();
        self.wh_api_key_draft = self.wh_api_key_input.clone();
        self.wh_api_key_editing = true;
        self.search_open = false;
        self.import_open = false;
    }

    /// Commit the draft buffer as the active Wallhaven API key. Returns `true` when the key changed.
    pub fn commit_wh_api_key(&mut self) -> bool {
        let next = self.wh_api_key_draft.trim().to_string();
        let changed = next != self.wh_api_key_input;
        self.wh_api_key_draft.clear();
        self.wh_api_key_editing = false;
        self.wh_api_key_input = next;
        if changed {
            self.sync_layout();
        }
        changed
    }

    /// Discard the uncommitted draft without touching the committed key.
    pub fn cancel_wh_api_key_edit(&mut self) {
        self.wh_api_key_draft.clear();
        self.wh_api_key_editing = false;
    }

    pub fn toggle_wallhaven_key_edit(&mut self) {
        if self.wh_api_key_editing {
            self.commit_wh_api_key();
        } else {
            self.start_wh_api_key_edit();
        }
    }

    pub fn clear_wallhaven_key(&mut self) {
        self.wh_api_key_input.clear();
        self.wh_api_key_draft.clear();
        self.wh_api_key_editing = false;
        self.reset_scroll_and_hover();
        self.sync_layout();
    }

    pub fn push_wh_api_key_char(&mut self, ch: char) {
        if !ch.is_ascii_graphic()
            || self.wh_api_key_draft.chars().count() >= MAX_WH_API_KEY_CHARS
        {
            return;
        }
        self.wh_api_key_draft.push(ch);
    }

    pub fn pop_wh_api_key_char(&mut self) {
        self.wh_api_key_draft.pop();
    }

    /// Masked bullet representation of the configured (or in-edit draft) Wallhaven API key.
    pub fn wallhaven_api_key_masked(&self) -> String {
        let src = if self.wh_api_key_editing {
            self.wh_api_key_draft.trim()
        } else {
            self.wh_api_key_input.trim()
        };
        let n = src.chars().count();
        if n == 0 {
            String::new()
        } else {
            "\u{2022}".repeat(n.min(16))
        }
    }

    pub fn has_alphacoders_api_key(&self) -> bool {
        !self.ac_api_key_input.trim().is_empty()
    }

    /// Begin editing the Alpha Coders API key: snapshot the committed key into the draft buffer.
    /// No-op when already editing so clicking inside the input never wipes an in-progress draft.
    pub fn start_ac_api_key_edit(&mut self) {
        if self.ac_api_key_editing {
            return;
        }
        self.cancel_wh_api_key_edit();
        self.ac_api_key_draft = self.ac_api_key_input.clone();
        self.ac_api_key_editing = true;
        self.search_open = false;
        self.import_open = false;
    }

    /// Commit the draft buffer as the active Alpha Coders API key. Returns `true` when the key changed.
    pub fn commit_ac_api_key(&mut self) -> bool {
        let next = self.ac_api_key_draft.trim().to_string();
        let changed = next != self.ac_api_key_input;
        self.ac_api_key_draft.clear();
        self.ac_api_key_editing = false;
        self.ac_api_key_input = next;
        if changed {
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
        changed
    }

    /// Discard the uncommitted Alpha Coders draft without touching the committed key.
    pub fn cancel_ac_api_key_edit(&mut self) {
        self.ac_api_key_draft.clear();
        self.ac_api_key_editing = false;
    }

    pub fn toggle_alphacoders_key_edit(&mut self) {
        if self.ac_api_key_editing {
            self.commit_ac_api_key();
        } else {
            self.start_ac_api_key_edit();
        }
    }

    pub fn clear_alphacoders_key(&mut self) {
        self.ac_api_key_input.clear();
        self.ac_api_key_draft.clear();
        self.ac_api_key_editing = false;
        self.reset_scroll_and_hover();
        self.sync_layout();
    }

    pub fn focus_alphacoders_key_input(&mut self) {
        self.filters_open = true;
        self.set_hovered_asset(None);
        self.start_ac_api_key_edit();
    }

    pub fn push_ac_api_key_char(&mut self, ch: char) {
        if !ch.is_ascii_graphic()
            || self.ac_api_key_draft.chars().count() >= MAX_AC_API_KEY_CHARS
        {
            return;
        }
        self.ac_api_key_draft.push(ch);
    }

    pub fn pop_ac_api_key_char(&mut self) {
        self.ac_api_key_draft.pop();
    }

    /// Masked bullet representation of the configured (or in-edit draft) Alpha Coders API key.
    pub fn alphacoders_api_key_masked(&self) -> String {
        let src = if self.ac_api_key_editing {
            self.ac_api_key_draft.trim()
        } else {
            self.ac_api_key_input.trim()
        };
        let n = src.chars().count();
        if n == 0 {
            String::new()
        } else {
            "\u{2022}".repeat(n.min(16))
        }
    }

    /// Apply a decoded [`ExtendedHitAction`] directly onto `GuiState`.
    pub fn apply_extended_action(&mut self, act: ExtendedHitAction) -> bool {
        match act {
            ExtendedHitAction::ToggleWallhavenKeyEdit => {
                self.toggle_wallhaven_key_edit();
                true
            }
            ExtendedHitAction::ClearWallhavenKey => {
                self.clear_wallhaven_key();
                true
            }
            ExtendedHitAction::ToggleKonachanEnabled => {
                self.toggle_konachan_enabled();
                true
            }
            ExtendedHitAction::ToggleAlphaCodersKeyEdit => {
                self.toggle_alphacoders_key_edit();
                true
            }
            ExtendedHitAction::ClearAlphaCodersKey => {
                self.clear_alphacoders_key();
                true
            }
            ExtendedHitAction::FocusAlphaCodersKey => {
                self.focus_alphacoders_key_input();
                true
            }
            ExtendedHitAction::FocusWallhavenKey => {
                self.focus_wallhaven_key_input();
                true
            }
            ExtendedHitAction::ToggleDepthAi => {
                self.toggle_depth_ai();
                true
            }
            ExtendedHitAction::InstallDepthModel => true,
            ExtendedHitAction::SelectLiveFx(code) => {
                if let Some(id) = live_fx_from_u8(code) {
                    self.select_live_fx(id);
                    true
                } else {
                    false
                }
            }
            ExtendedHitAction::SetWallhavenSorting(code) => {
                if let Some(s) = WallhavenSorting::from_u8(code) {
                    self.set_wallhaven_sorting(s);
                    true
                } else {
                    false
                }
            }
            ExtendedHitAction::SetWallhavenTopRange(code) => {
                if let Some(r) = WallhavenTopRange::from_u8(code) {
                    self.set_wallhaven_top_range(r);
                    true
                } else {
                    false
                }
            }
            ExtendedHitAction::SetWallhavenTopic(code) => {
                if let Some(t) = WallhavenTopic::from_u8(code) {
                    self.set_wallhaven_topic(t);
                    true
                } else {
                    false
                }
            }
            ExtendedHitAction::SetContentPurity(code) => {
                if let Some(p) = ContentPurity::from_u8(code) {
                    let _ = self.set_content_purity(p);
                    true
                } else {
                    false
                }
            }
            ExtendedHitAction::SetNsfwOnly(on) => {
                self.set_nsfw_only(on);
                true
            }
            ExtendedHitAction::SetColorFilter(rgb) => {
                self.set_color_filter(rgb);
                true
            }
        }
    }

    pub fn set_query(&mut self, mut q: String) {
        if q.chars().count() > MAX_QUERY_CHARS {
            let cut = q.char_indices().nth(MAX_QUERY_CHARS).map_or(q.len(), |(i, _)| i);
            q.truncate(cut);
        }
        if self.query != q {
            self.query = q;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn push_query_char(&mut self, ch: char) {
        if self.query.chars().count() >= MAX_QUERY_CHARS {
            return;
        }
        self.query.push(ch);
        self.reset_scroll_and_hover();
        self.sync_layout();
    }

    pub fn push_import_char(&mut self, ch: char) {
        if self.import_path.len() + ch.len_utf8() > MAX_IMPORT_PATH_BYTES {
            return;
        }
        self.import_path.push(ch);
    }

    pub fn pop_query_char(&mut self) {
        if self.query.pop().is_some() {
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    /// Clear the active Library search query while keeping the Search bar focus unchanged.
    pub fn clear_query(&mut self) {
        if !self.query.is_empty() {
            self.query.clear();
            self.wallhaven_results_query = None;
            self.reset_scroll_and_hover();
            self.sync_layout();
        }
    }

    pub fn reset_filters(&mut self) {
        let stepping_down = self.content_purity != ContentPurity::Sfw;
        self.filter = FilterTab::All;
        self.res_filter = ResolutionFilter::Any;
        self.aspect_filter = AspectFilter::Any;
        self.kind_filter = KindFilter::All;
        self.wallhaven_enabled = true;
        self.wallhaven_category = WallhavenCategory::All;
        self.wallhaven_sorting = WallhavenSorting::Toplist;
        self.wallhaven_top_range = WallhavenTopRange::Month1;
        self.wallhaven_topic = WallhavenTopic::All;
        self.content_purity = ContentPurity::Sfw;
        self.nsfw_only = false;
        self.color_filter = None;
        self.wallhaven_results_query = None;
        self.query.clear();
        if stepping_down {
            let _ = self.purge_disallowed_items();
        }
        self.reset_scroll_and_hover();
        self.sync_layout();
    }

    /// Keep `selected_idx` and `selected_asset_id` strictly synchronized (`A03-05`/`A04-07`),
    /// preserving standalone `saved_items` selections in Studio.
    pub fn reconcile_selection(&mut self) {
        if self.items.is_empty() {
            self.selected_idx = 0;
            if self
                .selected_asset_id
                .is_none_or(|aid| !self.saved_items.iter().any(|it| it.id == aid))
            {
                self.selected_asset_id = None;
            }
            return;
        }
        if let Some(aid) = self.selected_asset_id {
            if let Some(idx) = self.items.iter().position(|it| it.id == aid) {
                self.selected_idx = idx;
                return;
            }
            if self.saved_items.iter().any(|it| it.id == aid) {
                self.selected_idx = self.selected_idx.min(self.items.len() - 1);
                return;
            }
        }
        let fallback_idx = self.selected_idx.min(self.items.len() - 1);
        self.selected_idx = fallback_idx;
        self.selected_asset_id = Some(self.items[fallback_idx].id);
    }

    pub fn effective_selected_id(&self) -> Option<AssetId> {
        if let Some(aid) = self.selected_asset_id {
            if self.items.iter().any(|it| it.id == aid)
                || self.saved_items.iter().any(|it| it.id == aid)
            {
                return Some(aid);
            }
        }
        self.items.get(self.selected_idx).or_else(|| self.items.first()).map(|it| it.id)
    }

    /// Combined user query + active Wallhaven topic term used for instant Wallhaven batches.
    pub fn effective_wallhaven_query(&self) -> String {
        let trimmed = self.query.trim();
        match self.wallhaven_topic.query_term() {
            Some(term) if !trimmed.is_empty() => format!("{trimmed} {term}"),
            Some(term) => term.to_string(),
            None => trimmed.to_string(),
        }
    }

    /// Scroll the Studio Swiss Index just enough to keep `selected_idx` inside the 5 visible rows.
    pub fn ensure_studio_selection_visible(&mut self) {
        if self.view != GuiView::Studio || self.items.is_empty() {
            return;
        }
        let total = self.items.len();
        let max_rows = total.min(STUDIO_INDEX_VISIBLE_ROWS);
        let max_start = total.saturating_sub(max_rows);
        let sel = self.selected_idx.min(total - 1);
        let cur_start = if self.scroll_y.is_finite() {
            ((self.scroll_y.max(0.0) / STUDIO_INDEX_ROW_H).floor() as usize).min(max_start)
        } else {
            0
        };
        let target_start = if sel >= cur_start.saturating_add(max_rows) {
            sel.saturating_sub(max_rows.saturating_sub(1)).min(max_start)
        } else if sel < cur_start {
            sel.min(max_start)
        } else {
            return;
        };
        self.scroll_y = target_start as f32 * STUDIO_INDEX_ROW_H;
        self.studio_scroll_y = self.scroll_y;
    }

    /// Scroll the Library masonry grid just enough to keep the selected card inside the visible
    /// viewport safe area between the Command Blade and bottom Filter Blade.
    pub fn ensure_library_selection_visible(&mut self) {
        if self.view != GuiView::Library {
            return;
        }
        let Some(aid) = self.effective_selected_id() else {
            return;
        };
        let Some(card) = self.masonry.find_card_by_asset_id(aid, self.scroll_y) else {
            return;
        };
        let safe_top = crate::virtual_grid::MASONRY_TOP_INSET;
        let safe_bot = (self.viewport_h - crate::virtual_grid::MASONRY_BOTTOM_INSET).max(safe_top + 80.0);
        let max_s = self.masonry.max_scroll_y();
        let next_scroll = if card.y < safe_top {
            (self.scroll_y - (safe_top - card.y)).clamp(0.0, max_s)
        } else if card.y + card.h > safe_bot {
            (self.scroll_y + (card.y + card.h - safe_bot)).clamp(0.0, max_s)
        } else {
            return;
        };
        self.scroll_y = next_scroll;
        self.library_scroll_y = next_scroll;
    }

    /// Move Library keyboard selection by `delta` over the currently visible `filtered_indices()`
    /// (never selecting hidden/filtered-out items) and scroll the masonry wall to keep it visible.
    pub fn step_library_selection(&mut self, delta: isize) -> Option<AssetId> {
        let filtered = self.filtered_indices_arc();
        if filtered.is_empty() {
            return None;
        }
        let cur_pos = self
            .effective_selected_id()
            .and_then(|aid| filtered.iter().position(|&idx| self.items.get(idx).is_some_and(|it| it.id == aid)));
        let next_pos = match cur_pos {
            Some(pos) => (pos as isize + delta).clamp(0, (filtered.len() - 1) as isize) as usize,
            None => {
                if delta < 0 {
                    filtered.len() - 1
                } else {
                    0
                }
            }
        };
        let item_idx = filtered[next_pos];
        let aid = self.items.get(item_idx)?.id;
        self.selected_idx = item_idx;
        self.selected_asset_id = Some(aid);
        self.ensure_library_selection_visible();
        Some(aid)
    }

    pub fn select_asset(&mut self, id: AssetId) -> Option<usize> {
        let idx = self.items.iter().position(|it| it.id == id)?;
        self.selected_idx = idx;
        self.selected_asset_id = Some(id);
        self.ensure_studio_selection_visible();
        Some(idx)
    }

    pub fn set_hovered_asset(&mut self, id: Option<AssetId>) {
        self.hovered_asset_id = id;
        self.hovered_idx = id.and_then(|aid| self.items.iter().position(|it| it.id == aid));
    }

    /// Deterministic hash of all inputs affecting masonry geometry & filtering.
    pub fn layout_signature(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        mix(&self.library_rev.to_le_bytes());
        mix(&(self.items.len() as u64).to_le_bytes());
        mix(&[self.filter as u8, self.res_filter as u8, self.aspect_filter as u8, self.kind_filter as u8]);
        mix(&[
            u8::from(self.wallhaven_enabled),
            u8::from(self.konachan_enabled),
            u8::from(self.has_alphacoders_api_key()),
            self.wallhaven_category as u8,
            self.wallhaven_sorting as u8,
            self.wallhaven_top_range as u8,
            self.wallhaven_topic as u8,
            self.content_purity as u8,
            u8::from(self.content_purity == ContentPurity::Nsfw && self.nsfw_only),
        ]);
        if let Some(c) = self.color_filter {
            mix(&[1]);
            mix(&c.to_le_bytes());
        } else {
            mix(&[0]);
        }
        mix(self.query.trim().as_bytes());
        mix(&[0xfe]);
        if let Some(wq) = &self.wallhaven_results_query {
            mix(&[1]);
            mix(wq.trim().as_bytes());
        } else {
            mix(&[0]);
        }
        mix(&[0xfd]);
        if let Some(eq) = &self.extra_results_query {
            mix(&[1]);
            mix(eq.trim().as_bytes());
        } else {
            mix(&[0]);
        }
        mix(&[0xff]);
        mix(&self.viewport_w.to_bits().to_le_bytes());
        mix(&self.viewport_h.to_bits().to_le_bytes());
        h
    }

    /// Rebuild [`MasonryLayout`] once when query, filter, items, or viewport dimensions changed.
    pub fn sync_layout(&mut self) {
        if self.kind_filter != KindFilter::All && !self.has_video_or_scene_items() {
            self.kind_filter = KindFilter::All;
        }
        self.reconcile_selection();
        let sig = self.layout_signature();
        if !self.masonry.matches(sig, self.viewport_w, self.viewport_h) {
            let filtered = self.filtered_indices_arc();
            self.masonry
                .rebuild(&self.items, &filtered, self.viewport_w, self.viewport_h, sig);
        }
        let max_s = self.masonry.max_scroll_y();
        self.library_scroll_y = if self.library_scroll_y.is_finite() {
            self.library_scroll_y.clamp(0.0, max_s)
        } else {
            0.0
        };
        let max_studio = self.items.len().saturating_sub(STUDIO_INDEX_VISIBLE_ROWS) as f32
            * STUDIO_INDEX_ROW_H;
        self.studio_scroll_y = if self.studio_scroll_y.is_finite() {
            self.studio_scroll_y.clamp(0.0, max_studio)
        } else {
            0.0
        };
        if self.view == GuiView::Library {
            self.scroll_y = if self.scroll_y.is_finite() {
                self.scroll_y.clamp(0.0, max_s)
            } else {
                0.0
            };
        } else if self.view == GuiView::Studio {
            self.scroll_y = if self.scroll_y.is_finite() {
                self.scroll_y.clamp(0.0, max_studio)
            } else {
                0.0
            };
        }
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        (*self.filtered_indices_arc()).clone()
    }

    /// Cached filtered/interleaved indices keyed by [`FilterCacheKey`], avoiding full
    /// catalog scans on tab toggles, popover open/close, view switches, and resizes (`O2.3`).
    pub fn filtered_indices_arc(&self) -> Arc<Vec<usize>> {
        let key = self.filter_cache_key();
        if let Some(cached) = self.filter_cache.borrow_mut().get(&key) {
            return cached;
        }
        let computed = self.compute_filtered_indices();
        self.filter_cache.borrow_mut().insert(key, computed)
    }

    fn compute_filtered_indices(&self) -> Vec<usize> {
        let trimmed = self.query.trim();
        let parsed = (!trimmed.is_empty()).then(|| bp_catalog::search::Query::parse(trimmed));
        let effective_wh_query = self.effective_wallhaven_query();
        let wh_results_query_matches = self.wallhaven_results_query.as_deref().is_some_and(|q| {
            let q = q.trim();
            q.eq_ignore_ascii_case(trimmed)
                || (!effective_wh_query.is_empty()
                    && q.eq_ignore_ascii_case(effective_wh_query.trim()))
        });
        let extra_results_query_matches = self
            .extra_results_query
            .as_deref()
            .is_some_and(|q| q.trim().eq_ignore_ascii_case(trimmed));
        let mut tag_refs: Vec<&str> = Vec::new();
        let raw: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                if !self.content_purity.allows(it.rating) {
                    return false;
                }
                if self.content_purity == ContentPurity::Nsfw
                    && self.nsfw_only
                    && it.rating != ContentRating::Nsfw
                {
                    return false;
                }
                let source_ok = match self.filter {
                    FilterTab::All => match it.source {
                        ItemSource::Wallhaven => self.wallhaven_enabled,
                        ItemSource::Konachan => self.konachan_enabled,
                        ItemSource::AlphaCoders => self.has_alphacoders_api_key(),
                        ItemSource::PolyHaven => false,
                        _ => true,
                    },
                    FilterTab::Curated => matches!(it.source, ItemSource::Curated | ItemSource::Local),
                    FilterTab::Wallhaven => self.wallhaven_enabled && it.source == ItemSource::Wallhaven,
                    FilterTab::Space => it.source == ItemSource::Space,
                    FilterTab::Konachan => self.konachan_enabled && it.source == ItemSource::Konachan,
                    FilterTab::AlphaCoders => self.has_alphacoders_api_key() && it.source == ItemSource::AlphaCoders,
                    FilterTab::Shaders => it.kind == ItemKind::Shader || it.source == ItemSource::BuiltinShader,
                };
                if !source_ok {
                    return false;
                }
                if it.source == ItemSource::Wallhaven && self.wallhaven_category != WallhavenCategory::All {
                    let want = match self.wallhaven_category {
                        WallhavenCategory::General => "general",
                        WallhavenCategory::Anime => "anime",
                        WallhavenCategory::People => "people",
                        WallhavenCategory::All => "",
                    };
                    if it.category.as_deref() != Some(want) {
                        return false;
                    }
                }
                let is_procedural_shader =
                    it.kind == ItemKind::Shader || it.source == ItemSource::BuiltinShader;
                if !(self.filter == FilterTab::Shaders && is_procedural_shader) {
                    if !self.kind_filter.matches(it.kind) {
                        return false;
                    }
                    if !self.res_filter.matches(it.width, it.height) {
                        return false;
                    }
                    if !self.aspect_filter.matches(it.width, it.height) {
                        return false;
                    }
                    if let Some(want) = self.color_filter {
                        let (wr, wg, wb) = rgb_channels(want);
                        let matched = it.colors.iter().any(|&c| {
                            c == want || {
                                let (r, g, b) = rgb_channels(c);
                                let dr = i32::from(r) - i32::from(wr);
                                let dg = i32::from(g) - i32::from(wg);
                                let db = i32::from(b) - i32::from(wb);
                                dr * dr + dg * dg + db * db <= 52 * 52
                            }
                        });
                        if !matched {
                            return false;
                        }
                    }
                }
                let Some(query) = &parsed else {
                    return true;
                };
                let kind = match it.kind {
                    ItemKind::Image => bp_catalog::search::Kind::Image,
                    ItemKind::Video => bp_catalog::search::Kind::Video,
                    ItemKind::Shader => bp_catalog::search::Kind::Shader,
                    ItemKind::Scene => bp_catalog::search::Kind::Scene,
                };
                tag_refs.clear();
                tag_refs.extend(it.tags.iter().map(String::as_str));
                let row = bp_catalog::search::SearchItem {
                    width: it.width,
                    height: it.height,
                    kind,
                    luma: it.luma.map(f64::from),
                    colors: &it.colors,
                    category: it.category.as_deref(),
                    tags: &tag_refs,
                };
                let is_extra_source = matches!(
                    it.source,
                    ItemSource::PolyHaven
                        | ItemSource::Space
                        | ItemSource::Konachan
                        | ItemSource::AlphaCoders
                );
                if (it.source == ItemSource::Wallhaven && it.tags.is_empty() && wh_results_query_matches)
                    || (is_extra_source && extra_results_query_matches)
                {
                    query.matches_filters(&row)
                } else {
                    query.admits(&row)
                }
            })
            .map(|(i, _)| i)
            .collect();

        // On the default `ALL` gallery with no search query, interleave Wallhaven, Extra Sources
        // (Space / PolyHaven / Konachan / AlphaCoders), Curated/Local photography, and Built-in
        // Shaders so the opening fold showcases every active source immediately.
        if self.filter == FilterTab::All && parsed.is_none() && raw.len() > 4 {
            let mut local_or_curated = Vec::new();
            let mut wallhaven = Vec::new();
            let mut extras = Vec::new();
            let mut shaders = Vec::new();
            for idx in &raw {
                match self.items[*idx].source {
                    ItemSource::Wallhaven => wallhaven.push(*idx),
                    ItemSource::PolyHaven
                    | ItemSource::Space
                    | ItemSource::Konachan
                    | ItemSource::AlphaCoders => extras.push(*idx),
                    ItemSource::Curated | ItemSource::Local => local_or_curated.push(*idx),
                    ItemSource::BuiltinShader => shaders.push(*idx),
                }
            }
            if !shaders.is_empty()
                && (!local_or_curated.is_empty() || !wallhaven.is_empty() || !extras.is_empty())
            {
                let mut mixed = Vec::with_capacity(raw.len());
                let (mut ci, mut wi, mut ei, mut si) = (0usize, 0usize, 0usize, 0usize);
                while ci < local_or_curated.len()
                    || wi < wallhaven.len()
                    || ei < extras.len()
                    || si < shaders.len()
                {
                    if wi < wallhaven.len() {
                        mixed.push(wallhaven[wi]);
                        wi += 1;
                    }
                    if ei < extras.len() {
                        mixed.push(extras[ei]);
                        ei += 1;
                    }
                    if ci < local_or_curated.len() {
                        mixed.push(local_or_curated[ci]);
                        ci += 1;
                    }
                    if si < shaders.len() {
                        mixed.push(shaders[si]);
                        si += 1;
                    }
                    if wi < wallhaven.len() {
                        mixed.push(wallhaven[wi]);
                        wi += 1;
                    }
                    if ei < extras.len() {
                        mixed.push(extras[ei]);
                        ei += 1;
                    }
                    if ci < local_or_curated.len() {
                        mixed.push(local_or_curated[ci]);
                        ci += 1;
                    }
                }
                return mixed;
            }
        }
        raw
    }
}

fn rgb_channels(rgb: u32) -> (u8, u8, u8) {
    (
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
    )
}

type DefaultItemSpec = (&'static str, ItemKind, ItemSource, u32, u32, f32, &'static [&'static str]);

pub fn default_items() -> Vec<LibraryItem> {
    let raw: [DefaultItemSpec; 12] = [
        ("AURORA", ItemKind::Shader, ItemSource::BuiltinShader, 0, 0, 0.72, &["aurora borealis", "sky"]),
        ("MIST FIELD", ItemKind::Image, ItemSource::Curated, 3840, 2160, 1.05, &["fog", "field"]),
        ("LIMESTONE", ItemKind::Image, ItemSource::Curated, 2560, 1600, 0.62, &["architecture", "texture"]),
        ("MONOLITH", ItemKind::Shader, ItemSource::BuiltinShader, 0, 0, 1.15, &["brutalism", "minimalism"]),
        ("DRIFT", ItemKind::Video, ItemSource::Curated, 3840, 2160, 0.88, &["abstract", "wave"]),
        ("SAND WAVE", ItemKind::Shader, ItemSource::BuiltinShader, 0, 0, 1.02, &["sand", "dunes"]),
        ("BOTANICAL", ItemKind::Image, ItemSource::Curated, 3440, 1440, 0.94, &["nature", "leaf"]),
        ("PAVILION", ItemKind::Scene, ItemSource::Curated, 2560, 1440, 0.78, &["architecture", "building"]),
        ("SPIRAL GLYPH", ItemKind::Shader, ItemSource::BuiltinShader, 0, 0, 1.10, &["geometry", "abstract"]),
        ("CONCRETE", ItemKind::Image, ItemSource::Curated, 3840, 2160, 0.82, &["concrete", "brutalism"]),
        ("TERRACE", ItemKind::Image, ItemSource::Curated, 1920, 1080, 0.95, &["architecture", "landscape"]),
        ("ARCHWAY", ItemKind::Scene, ItemSource::Curated, 2560, 1440, 0.80, &["architecture", "interior"]),
    ];
    raw.into_iter()
        .enumerate()
        .map(|(i, (title, kind, source, width, height, height_ratio, tags))| LibraryItem {
            id: asset_id_from_key(&format!("default:{i}:{title}")),
            title: title.into(),
            kind,
            source,
            rating: ContentRating::Sfw,
            width,
            height,
            tags: tags.iter().map(|t| (*t).to_string()).collect(),
            category: None,
            luma: Some(0.45),
            colors: Vec::new(),
            thumb_image_id: 0,
            lqip_image_id: 0,
            sharp_alpha: 1.0,
            height_ratio,
        })
        .collect()
}

pub fn default_monitors() -> Vec<MonitorSpec> {
    vec![
        MonitorSpec {
            id: "d1".into(),
            label: "MAIN".into(),
            is_primary: true,
            x: 0,
            y: 0,
            width: 3456,
            height: 2234,
        },
        MonitorSpec {
            id: "d2".into(),
            label: "EXT".into(),
            is_primary: false,
            x: 3456,
            y: 260,
            width: 2560,
            height: 1440,
        },
    ]
}
