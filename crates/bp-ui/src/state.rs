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
/// Visible Swiss Index rows and row pitch in Effects Studio (`views.rs`).
pub const STUDIO_INDEX_VISIBLE_ROWS: usize = 5;
pub const STUDIO_INDEX_ROW_H: f32 = 30.0;

/// Default toast TTL durations (`ADR-0011`).
pub const STATUS_TTL_INFO_SEC: f32 = 3.5;
pub const STATUS_TTL_ERROR_SEC: f32 = 8.0;

/// Returns `true` when a status toast string represents an error condition.
pub fn is_error_status(msg: &str) -> bool {
    let up = msg.to_ascii_uppercase();
    up.contains("ERR")
        || up.contains("FAIL")
        || up.contains("INVALID")
        || up.contains("HTTP 4")
        || up.contains("HTTP 5")
        || up.contains("BLOCK")
        || up.contains("DENY")
        || up.contains("TIMEOUT")
}

/// Studio FX category tabs (`STYLE | LIVE | BLUR | OPTICS | ANALOG`, `ADR-0010 D3/D4`, `ADR-0011`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FxCategory {
    Style,
    Live,
    Blur,
    Optics,
    Analog,
}

pub const ALL_FX_CATEGORIES: [FxCategory; 5] = [
    FxCategory::Style,
    FxCategory::Live,
    FxCategory::Blur,
    FxCategory::Optics,
    FxCategory::Analog,
];

impl FxCategory {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_FX_CATEGORIES.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Style => "STYLE",
            Self::Live => "LIVE",
            Self::Blur => "BLUR",
            Self::Optics => "OPTICS",
            Self::Analog => "ANALOG",
        }
    }
}

/// Complete catalog of 27 Studio & Desktop effects (`ADR-0010 D4`, `ADR-0011`; CMYK removed).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StudioFxId {
    // STYLE (12)
    Clean,
    Ascii,
    MatrixRain,
    Halftone,
    BayerDither,
    BlueNoiseDither,
    Quantize,
    Mosaic,
    Duotone,
    Posterize,
    InkSobel,
    Thermal,
    // BLUR (4)
    GaussianBlur,
    FrostedGlass,
    TiltShift,
    RadialBlur,
    // OPTICS (5)
    Bloom,
    Halation,
    Orton,
    Liquid,
    Kaleidoscope,
    // ANALOG (6)
    Crt,
    Vhs,
    Glitch,
    Chroma,
    Grain,
    Split,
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
}

pub const ALL_STUDIO_FX: [StudioFxDesc; 27] = [
    // STYLE (12; CmykHalftone removed per ADR-0011)
    StudioFxDesc { id: StudioFxId::Clean, label: "CLEAN", short_label: "CLEAN", category: FxCategory::Style, animated: false, legacy_mode: Some(FxMode::Clean) },
    StudioFxDesc { id: StudioFxId::Ascii, label: "ASCII MATRIX", short_label: "ASCII", category: FxCategory::Style, animated: false, legacy_mode: Some(FxMode::Ascii) },
    StudioFxDesc { id: StudioFxId::MatrixRain, label: "MATRIX RAIN", short_label: "MATRIX", category: FxCategory::Style, animated: true, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Halftone, label: "HALFTONE", short_label: "HALFTONE", category: FxCategory::Style, animated: false, legacy_mode: Some(FxMode::Halftone) },
    StudioFxDesc { id: StudioFxId::BayerDither, label: "BAYER DITHER", short_label: "DITHER", category: FxCategory::Style, animated: false, legacy_mode: Some(FxMode::Dither) },
    StudioFxDesc { id: StudioFxId::BlueNoiseDither, label: "BLUE-NOISE", short_label: "B-NOISE", category: FxCategory::Style, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Quantize, label: "RETRO QUANTIZE", short_label: "QUANT", category: FxCategory::Style, animated: false, legacy_mode: Some(FxMode::Quantize) },
    StudioFxDesc { id: StudioFxId::Mosaic, label: "PIXEL MOSAIC", short_label: "MOSAIC", category: FxCategory::Style, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Duotone, label: "DUOTONE", short_label: "DUOTONE", category: FxCategory::Style, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Posterize, label: "POSTERIZE", short_label: "POSTER", category: FxCategory::Style, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::InkSobel, label: "INK / SOBEL", short_label: "INK", category: FxCategory::Style, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Thermal, label: "THERMAL", short_label: "THERMAL", category: FxCategory::Style, animated: false, legacy_mode: None },
    // BLUR
    StudioFxDesc { id: StudioFxId::GaussianBlur, label: "GAUSSIAN BLUR", short_label: "GAUSS", category: FxCategory::Blur, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::FrostedGlass, label: "FROSTED GLASS", short_label: "FROST", category: FxCategory::Blur, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::TiltShift, label: "TILT-SHIFT", short_label: "TILT", category: FxCategory::Blur, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::RadialBlur, label: "RADIAL BLUR", short_label: "RADIAL", category: FxCategory::Blur, animated: false, legacy_mode: None },
    // OPTICS
    StudioFxDesc { id: StudioFxId::Bloom, label: "BLOOM", short_label: "BLOOM", category: FxCategory::Optics, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Halation, label: "HALATION", short_label: "HALAT", category: FxCategory::Optics, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Orton, label: "ORTON GLOW", short_label: "ORTON", category: FxCategory::Optics, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Liquid, label: "LIQUID REFRACT", short_label: "LIQUID", category: FxCategory::Optics, animated: true, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Kaleidoscope, label: "KALEIDOSCOPE", short_label: "KALEIDO", category: FxCategory::Optics, animated: true, legacy_mode: None },
    // ANALOG
    StudioFxDesc { id: StudioFxId::Crt, label: "CRT SCAN", short_label: "CRT", category: FxCategory::Analog, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Vhs, label: "VHS TRACKING", short_label: "VHS", category: FxCategory::Analog, animated: true, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Glitch, label: "DIGITAL GLITCH", short_label: "GLITCH", category: FxCategory::Analog, animated: true, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Chroma, label: "CHROMA SPLIT", short_label: "CHROMA", category: FxCategory::Analog, animated: false, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Grain, label: "FILM GRAIN", short_label: "GRAIN", category: FxCategory::Analog, animated: true, legacy_mode: None },
    StudioFxDesc { id: StudioFxId::Split, label: "A/B SPLIT WIPE", short_label: "SPLIT", category: FxCategory::Analog, animated: false, legacy_mode: None },
];

pub fn studio_fx_from_u8(v: u8) -> Option<StudioFxId> {
    ALL_STUDIO_FX.iter().find(|d| d.id as u8 == v).map(|d| d.id)
}

pub fn studio_fx_in_category(cat: FxCategory) -> Vec<&'static StudioFxDesc> {
    ALL_STUDIO_FX.iter().filter(|d| d.category == cat).collect()
}

pub fn studio_fx_desc(id: StudioFxId) -> &'static StudioFxDesc {
    ALL_STUDIO_FX
        .iter()
        .find(|d| d.id == id)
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

/// Extended FX parameter state backing the tabbed 33-effect Studio slab (`ADR-0010 D3/D4`, `ADR-0011`).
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
}

impl Default for FxState {
    fn default() -> Self {
        Self {
            active_category: FxCategory::Style,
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
            mosaic_size: 8.0,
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

/// Origin bucket for a Library entry (`ADR-0009 §5`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemSource {
    Curated,
    BuiltinShader,
    Local,
    Wallhaven,
}

/// Top-level Library blade tabs (`ALL | CURATED | WALLHAVEN | SHADERS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterTab {
    All,
    Curated,
    Wallhaven,
    Shaders,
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

/// Wallhaven purity filter (`NSFW` unlocks only when a personal Wallhaven API key is present).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallhavenPurity {
    Sfw,
    Sketchy,
    Nsfw,
}

pub const ALL_WALLHAVEN_PURITIES: [WallhavenPurity; 3] = [
    WallhavenPurity::Sfw,
    WallhavenPurity::Sketchy,
    WallhavenPurity::Nsfw,
];

impl WallhavenPurity {
    pub fn from_u8(v: u8) -> Option<Self> {
        ALL_WALLHAVEN_PURITIES.get(v as usize).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sfw => "SFW",
            Self::Sketchy => "SKETCHY",
            Self::Nsfw => "NSFW",
        }
    }

    pub fn api_mask(self) -> &'static str {
        match self {
            Self::Sfw => "100",
            Self::Sketchy => "110",
            Self::Nsfw => "111",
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

#[derive(Clone, Debug)]
pub struct LibraryItem {
    /// Stable non-zero identifier used across virtualization, hover, hit-test, and LRU thumbnails.
    pub id: AssetId,
    pub title: String,
    pub kind: ItemKind,
    pub source: ItemSource,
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
    pub wallhaven_category: WallhavenCategory,
    pub wallhaven_sorting: WallhavenSorting,
    pub wallhaven_top_range: WallhavenTopRange,
    pub wallhaven_topic: WallhavenTopic,
    pub wallhaven_purity: WallhavenPurity,
    pub color_filter: Option<u32>,
    /// Committed active Wallhaven API key (only updated on explicit commit, never per keystroke).
    pub wh_api_key_input: String,
    /// Uncommitted edit buffer for the Wallhaven API key input.
    pub wh_api_key_draft: String,
    pub wh_api_key_editing: bool,
    pub wallhaven_page: u32,
    pub wallhaven_last_page: u32,
    pub wallhaven_total: u32,
    pub wallhaven_loading_more: bool,
    pub wallhaven_searching: bool,
    /// Raw trimmed query string that produced the current instant Wallhaven batch.
    pub wallhaven_results_query: Option<String>,
    pub query: String,
    pub filters_open: bool,
    pub search_open: bool,
    pub import_open: bool,
    pub import_path: String,
    pub scroll_y: f32,
    pub library_scroll_y: f32,
    pub studio_scroll_y: f32,
    pub library_rev: u64,
    pub masonry: MasonryLayout,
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
    pub daemon_running: bool,
    pub daemon_paused: bool,
    pub daemon_rss_mb: f32,
    pub daemon_gpu_ms: f32,
    pub ipc_busy: bool,
    pub status: String,
    pub status_dismissed: bool,
    pub status_ttl_sec: f32,
    pub status_scope: Option<GuiView>,

    // Interaction & motion
    pub active_drag: ActiveDrag,
    pub motion: GuiMotion,
    pub quit_requested: bool,
    pub apply_requested: bool,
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
            .field("selected_idx", &self.selected_idx)
            .field("filter", &self.filter)
            .field("query", &self.query)
            .field("color_filter", &self.color_filter)
            .field("wh_api_key_input", &"<redacted>")
            .field("wh_api_key_draft", &"<redacted>")
            .field("wh_api_key_editing", &self.wh_api_key_editing)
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
            wallhaven_category: WallhavenCategory::All,
            wallhaven_sorting: WallhavenSorting::Toplist,
            wallhaven_top_range: WallhavenTopRange::Month1,
            wallhaven_topic: WallhavenTopic::All,
            wallhaven_purity: WallhavenPurity::Sfw,
            color_filter: None,
            wh_api_key_input: String::new(),
            wh_api_key_draft: String::new(),
            wh_api_key_editing: false,
            wallhaven_page: 0,
            wallhaven_last_page: 0,
            wallhaven_total: 0,
            wallhaven_loading_more: false,
            wallhaven_searching: false,
            wallhaven_results_query: None,
            query: String::new(),
            filters_open: false,
            search_open: false,
            import_open: false,
            import_path: String::new(),
            scroll_y: 0.0,
            library_scroll_y: 0.0,
            studio_scroll_y: 0.0,
            library_rev: 1,
            masonry: MasonryLayout::default(),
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
            post_grain: true,
            fx_grain: 16.0,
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
            daemon_running: true,
            daemon_paused: false,
            daemon_rss_mb: 26.4,
            daemon_gpu_ms: 1.4,
            ipc_busy: false,
            status: String::new(),
            status_dismissed: false,
            status_ttl_sec: 0.0,
            status_scope: None,
            active_drag: ActiveDrag::None,
            motion: GuiMotion::new(pal, reduced_motion),
            quit_requested: false,
            apply_requested: false,
            haptic_count: 0,
        };
        s.sync_tab_spring_snap();
        s.sync_layout();
        s
    }

    pub fn set_theme(&mut self, id: ThemeId) {
        self.theme_id = id;
        let (pal, next_dark) = resolve_theme_palette(id, self.auto_adapt, self.wallpaper_luma, self.auto_adapt_dark);
        self.auto_adapt_dark = next_dark;
        self.motion.theme_fade.transition_to(pal, self.motion.reduced_motion);
    }

    pub fn set_auto_adapt(&mut self, on: bool) {
        self.auto_adapt = on;
        let (pal, next_dark) = resolve_theme_palette(self.theme_id, on, self.wallpaper_luma, self.auto_adapt_dark);
        self.auto_adapt_dark = next_dark;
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
        self.auto_adapt_dark = next_dark;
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
            self.status.clear();
            self.status_dismissed = true;
            self.status_ttl_sec = 0.0;
            self.status_scope = None;
            return;
        }
        let ttl = if trimmed.ends_with("...") || trimmed.ends_with('\u{2026}') {
            f32::INFINITY
        } else if is_error_status(trimmed) {
            STATUS_TTL_ERROR_SEC
        } else {
            STATUS_TTL_INFO_SEC
        };
        self.status = msg;
        self.status_dismissed = false;
        self.status_ttl_sec = ttl;
        self.status_scope = Some(self.view);
    }

    pub fn dismiss_status(&mut self) {
        self.status_dismissed = true;
        self.status_ttl_sec = 0.0;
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
            if scope != self.view && !is_error_status(&self.status) {
                return false;
            }
        }
        true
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
        self.fx_state.active_category = cat;
    }

    pub fn select_studio_fx(&mut self, id: StudioFxId) {
        let desc = studio_fx_desc(id);
        self.fx_state.active_category = desc.category;
        match id {
            StudioFxId::Crt => self.post_crt = !self.post_crt,
            StudioFxId::Chroma => self.post_chroma = !self.post_chroma,
            StudioFxId::Grain => self.post_grain = !self.post_grain,
            StudioFxId::Split => self.split_enabled = !self.split_enabled,
            StudioFxId::MatrixRain => {
                self.fx_state.selected_fx = id;
                self.fx_state.live_fx = None;
                self.fx_state.matrix_rain = true;
                self.fx_mode = FxMode::Clean;
            }
            _ => {
                self.fx_state.selected_fx = id;
                self.fx_state.live_fx = None;
                self.fx_state.matrix_rain = false;
                if let Some(legacy) = desc.legacy_mode {
                    self.fx_mode = legacy;
                } else {
                    self.fx_mode = FxMode::Clean;
                }
            }
        }
    }

    pub fn select_live_fx(&mut self, id: LiveFxId) {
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
                    // Close Library-only overlays & discard uncommitted key draft when navigating away (`A03-14`).
                    self.search_open = false;
                    self.import_open = false;
                    self.filters_open = false;
                    self.cancel_wh_api_key_edit();
                }
                GuiView::Studio => {
                    let max_studio = self.items.len().saturating_sub(STUDIO_INDEX_VISIBLE_ROWS) as f32
                        * STUDIO_INDEX_ROW_H;
                    self.studio_scroll_y = if self.scroll_y.is_finite() {
                        self.scroll_y.clamp(0.0, max_studio)
                    } else {
                        0.0
                    };
                }
                GuiView::Displays => {}
            }
            self.active_drag = ActiveDrag::None;
            if self.status_scope.is_some_and(|sc| sc != v) && !is_error_status(&self.status) {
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
        } else if self.wh_api_key_editing {
            self.cancel_wh_api_key_edit();
        } else if self.import_open {
            self.import_open = false;
        } else if self.filters_open {
            self.filters_open = false;
        } else if self.search_open {
            self.search_open = false;
        } else if self.drag_over_window {
            self.drag_over_window = false;
            self.motion.drop_overlay_alpha.set_target(0.0, self.motion.reduced_motion);
        } else if self.status_is_visible() {
            self.dismiss_status();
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
            || self.wallhaven_purity != WallhavenPurity::Sfw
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
        let auto_enable = tab == FilterTab::Wallhaven && !self.wallhaven_enabled;
        if self.filter != tab || auto_enable {
            self.filter = tab;
            if tab == FilterTab::Wallhaven {
                self.wallhaven_enabled = true;
            }
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_resolution_filter(&mut self, res: ResolutionFilter) {
        if self.res_filter != res {
            self.res_filter = res;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_aspect_filter(&mut self, aspect: AspectFilter) {
        if self.aspect_filter != aspect {
            self.aspect_filter = aspect;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_kind_filter(&mut self, kind: KindFilter) {
        if self.kind_filter != kind {
            self.kind_filter = kind;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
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
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_category(&mut self, category: WallhavenCategory) {
        if self.wallhaven_category != category {
            self.wallhaven_category = category;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_sorting(&mut self, sorting: WallhavenSorting) {
        if self.wallhaven_sorting != sorting {
            self.wallhaven_sorting = sorting;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_top_range(&mut self, range: WallhavenTopRange) {
        if self.wallhaven_top_range != range {
            self.wallhaven_top_range = range;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_wallhaven_topic(&mut self, topic: WallhavenTopic) {
        if self.wallhaven_topic != topic {
            self.wallhaven_topic = topic;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn has_wallhaven_api_key(&self) -> bool {
        !self.wh_api_key_input.trim().is_empty()
    }

    pub fn set_wallhaven_purity(&mut self, purity: WallhavenPurity) {
        let resolved = if purity == WallhavenPurity::Nsfw && !self.has_wallhaven_api_key() {
            WallhavenPurity::Sfw
        } else {
            purity
        };
        if self.wallhaven_purity != resolved {
            self.wallhaven_purity = resolved;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn set_color_filter(&mut self, color: Option<u32>) {
        let next = if color.is_some() && self.color_filter == color { None } else { color };
        if self.color_filter != next {
            self.color_filter = next;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    /// Begin editing the Wallhaven API key: snapshot the committed key into the draft buffer.
    pub fn start_wh_api_key_edit(&mut self) {
        self.wh_api_key_draft = self.wh_api_key_input.clone();
        self.wh_api_key_editing = true;
        self.search_open = false;
        self.import_open = false;
    }

    /// Commit the draft buffer as the active Wallhaven API key. Returns `true` when the key changed.
    pub fn commit_wh_api_key(&mut self) -> bool {
        let next = self.wh_api_key_draft.trim().to_string();
        let changed = next != self.wh_api_key_input;
        self.wh_api_key_editing = false;
        self.wh_api_key_input = next;
        if !self.has_wallhaven_api_key() && self.wallhaven_purity == WallhavenPurity::Nsfw {
            self.set_wallhaven_purity(WallhavenPurity::Sfw);
        }
        if changed {
            self.mark_library_dirty();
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
        if self.wallhaven_purity == WallhavenPurity::Nsfw {
            self.set_wallhaven_purity(WallhavenPurity::Sfw);
        }
        self.reset_scroll_and_hover();
        self.mark_library_dirty();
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
            ExtendedHitAction::SetWallhavenPurity(code) => {
                if let Some(p) = WallhavenPurity::from_u8(code) {
                    self.set_wallhaven_purity(p);
                    true
                } else {
                    false
                }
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
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn push_query_char(&mut self, ch: char) {
        if self.query.chars().count() >= MAX_QUERY_CHARS {
            return;
        }
        self.query.push(ch);
        self.reset_scroll_and_hover();
        self.mark_library_dirty();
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
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn reset_filters(&mut self) {
        self.filter = FilterTab::All;
        self.res_filter = ResolutionFilter::Any;
        self.aspect_filter = AspectFilter::Any;
        self.kind_filter = KindFilter::All;
        self.wallhaven_enabled = true;
        self.wallhaven_category = WallhavenCategory::All;
        self.wallhaven_sorting = WallhavenSorting::Toplist;
        self.wallhaven_top_range = WallhavenTopRange::Month1;
        self.wallhaven_topic = WallhavenTopic::All;
        self.wallhaven_purity = WallhavenPurity::Sfw;
        self.color_filter = None;
        self.wallhaven_results_query = None;
        self.query.clear();
        self.reset_scroll_and_hover();
        self.mark_library_dirty();
        self.sync_layout();
    }

    /// Keep `selected_idx` and `selected_asset_id` strictly synchronized (`A03-05`/`A04-07`).
    pub fn reconcile_selection(&mut self) {
        if self.items.is_empty() {
            self.selected_idx = 0;
            self.selected_asset_id = None;
            return;
        }
        if let Some(aid) = self.selected_asset_id {
            if let Some(idx) = self.items.iter().position(|it| it.id == aid) {
                self.selected_idx = idx;
                return;
            }
        }
        let fallback_idx = self.selected_idx.min(self.items.len() - 1);
        self.selected_idx = fallback_idx;
        self.selected_asset_id = Some(self.items[fallback_idx].id);
    }

    pub fn effective_selected_id(&self) -> Option<AssetId> {
        if let Some(aid) = self.selected_asset_id {
            if self.items.iter().any(|it| it.id == aid) {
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
            self.wallhaven_category as u8,
            self.wallhaven_sorting as u8,
            self.wallhaven_top_range as u8,
            self.wallhaven_topic as u8,
            self.wallhaven_purity as u8,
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
        mix(&[0xff]);
        mix(&self.viewport_w.to_bits().to_le_bytes());
        mix(&self.viewport_h.to_bits().to_le_bytes());
        h
    }

    /// Rebuild [`MasonryLayout`] once when query, filter, items, or viewport dimensions changed.
    pub fn sync_layout(&mut self) {
        self.reconcile_selection();
        let sig = self.layout_signature();
        if !self.masonry.matches(sig, self.viewport_w, self.viewport_h) {
            let filtered = self.filtered_indices();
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
        let trimmed = self.query.trim();
        let parsed = (!trimmed.is_empty()).then(|| bp_catalog::search::Query::parse(trimmed));
        let effective_wh_query = self.effective_wallhaven_query();
        let wh_results_query_matches = self.wallhaven_results_query.as_deref().is_some_and(|q| {
            let q = q.trim();
            q.eq_ignore_ascii_case(trimmed)
                || (!effective_wh_query.is_empty()
                    && q.eq_ignore_ascii_case(effective_wh_query.trim()))
        });
        let mut tag_refs: Vec<&str> = Vec::new();
        let raw: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let source_ok = match self.filter {
                    FilterTab::All => it.source != ItemSource::Wallhaven || self.wallhaven_enabled,
                    FilterTab::Curated => matches!(it.source, ItemSource::Curated | ItemSource::Local),
                    FilterTab::Wallhaven => self.wallhaven_enabled && it.source == ItemSource::Wallhaven,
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
                if it.source == ItemSource::Wallhaven && it.tags.is_empty() && wh_results_query_matches {
                    query.matches_filters(&row)
                } else {
                    query.admits(&row)
                }
            })
            .map(|(i, _)| i)
            .collect();

        // On the default `ALL` gallery with no search query, interleave Wallhaven, Curated/Local
        // photography, and Built-in Shaders so the opening fold showcases rich photography + live
        // GPU shaders immediately instead of burying images behind 95 consecutive shader tiles.
        if self.filter == FilterTab::All && parsed.is_none() && raw.len() > 4 {
            let mut local_or_curated = Vec::new();
            let mut wallhaven = Vec::new();
            let mut shaders = Vec::new();
            for idx in &raw {
                match self.items[*idx].source {
                    ItemSource::Wallhaven => wallhaven.push(*idx),
                    ItemSource::Curated | ItemSource::Local => local_or_curated.push(*idx),
                    ItemSource::BuiltinShader => shaders.push(*idx),
                }
            }
            if !shaders.is_empty() && (!local_or_curated.is_empty() || !wallhaven.is_empty()) {
                let mut mixed = Vec::with_capacity(raw.len());
                let (mut ci, mut wi, mut si) = (0usize, 0usize, 0usize);
                while ci < local_or_curated.len() || wi < wallhaven.len() || si < shaders.len() {
                    if wi < wallhaven.len() {
                        mixed.push(wallhaven[wi]);
                        wi += 1;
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
