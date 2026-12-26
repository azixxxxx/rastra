use crate::motion::GuiMotion;
use crate::theme::{resolve_theme_palette, ThemeId};
use crate::virtual_grid::{asset_id_from_key, AssetId, MasonryLayout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiView {
    Library,
    Studio,
    Displays,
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

#[derive(Clone, Debug)]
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
    pub wallhaven_searching: bool,
    pub query: String,
    pub filters_open: bool,
    pub search_open: bool,
    pub import_open: bool,
    pub import_path: String,
    pub scroll_y: f32,
    pub library_rev: u64,
    pub masonry: MasonryLayout,
    pub drag_over_window: bool,
    pub dropped_files: Vec<String>,

    // Primary Effects Studio mode (mutually exclusive)
    pub fx_mode: FxMode,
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

    // Displays & Daemon state
    pub monitors: Vec<MonitorSpec>,
    pub target_display: String,
    pub fit_mode: FitMode,
    pub render_scale: f32,
    pub fps_limit: u32,
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
    pub daemon_running: bool,
    pub daemon_paused: bool,
    pub daemon_rss_mb: f32,
    pub daemon_gpu_ms: f32,
    pub ipc_busy: bool,
    pub status: String,

    // Interaction & motion
    pub active_drag: ActiveDrag,
    pub motion: GuiMotion,
    pub quit_requested: bool,
    pub apply_requested: bool,
    pub haptic_count: u32,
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
            wallhaven_enabled: false,
            wallhaven_category: WallhavenCategory::All,
            wallhaven_searching: false,
            query: String::new(),
            filters_open: false,
            search_open: false,
            import_open: false,
            import_path: String::new(),
            scroll_y: 0.0,
            library_rev: 1,
            masonry: MasonryLayout::default(),
            drag_over_window: false,
            dropped_files: Vec::new(),
            fx_mode: FxMode::Ascii,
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
            monitors: default_monitors(),
            target_display: "d1".to_string(),
            fit_mode: FitMode::Fill,
            render_scale: 0.75,
            fps_limit: 60,
            pause_fullscreen: true,
            pause_battery: true,
            daemon_running: true,
            daemon_paused: false,
            daemon_rss_mb: 26.4,
            daemon_gpu_ms: 1.4,
            ipc_busy: false,
            status: String::new(),
            active_drag: ActiveDrag::None,
            motion: GuiMotion::new(pal, reduced_motion),
            quit_requested: false,
            apply_requested: false,
            haptic_count: 0,
        };
        s.sync_tab_spring();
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

    pub fn set_view(&mut self, v: GuiView) {
        self.view = v;
        self.sync_tab_spring();
    }

    pub fn sync_tab_spring(&mut self) {
        let (x, w) = match self.view {
            GuiView::Library => (0.0, 58.0),
            GuiView::Studio => (72.0, 54.0),
            GuiView::Displays => (140.0, 66.0),
        };
        self.motion.set_tab_target(x, w);
    }

    /// `Escape` closes top-most overlay first (`Drag -> Import -> Filters -> Search -> Drop`); NEVER quits.
    pub fn handle_escape(&mut self) {
        if self.active_drag != ActiveDrag::None {
            self.active_drag = ActiveDrag::None;
        } else if self.import_open {
            self.import_open = false;
        } else if self.filters_open {
            self.filters_open = false;
        } else if self.search_open {
            self.search_open = false;
        } else if self.drag_over_window {
            self.drag_over_window = false;
            self.motion.drop_overlay_alpha.set_target(0.0, self.motion.reduced_motion);
        }
        // Intentionally never sets `quit_requested = true`.
    }

    pub fn set_drag_over(&mut self, active: bool) {
        self.drag_over_window = active;
        self.motion.drop_overlay_alpha.set_target(if active { 1.0 } else { 0.0 }, self.motion.reduced_motion);
    }

    /// Returns `true` when any secondary popover filter or opt-in toggle is active.
    pub fn has_active_popover_filters(&self) -> bool {
        self.res_filter != ResolutionFilter::Any
            || self.aspect_filter != AspectFilter::Any
            || self.kind_filter != KindFilter::All
            || self.wallhaven_enabled
    }

    /// Returns `true` when any tab, popover filter, or query constrains the catalog.
    pub fn has_any_filter(&self) -> bool {
        self.filter != FilterTab::All
            || !self.query.trim().is_empty()
            || self.has_active_popover_filters()
    }

    pub fn mark_library_dirty(&mut self) {
        self.library_rev = self.library_rev.wrapping_add(1).max(1);
    }

    /// Reset scroll & stale hover whenever a query or filter changes (`ADR-0009 §5`).
    pub fn reset_scroll_and_hover(&mut self) {
        self.scroll_y = 0.0;
        self.hovered_idx = None;
        self.hovered_asset_id = None;
        self.motion.tick_hover(None, 0.0);
        self.motion.tick_hover_asset(None, 0.0);
    }

    pub fn set_filter(&mut self, tab: FilterTab) {
        if self.filter != tab {
            self.filter = tab;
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

    pub fn set_query(&mut self, q: String) {
        if self.query != q {
            self.query = q;
            self.reset_scroll_and_hover();
            self.mark_library_dirty();
            self.sync_layout();
        }
    }

    pub fn push_query_char(&mut self, ch: char) {
        self.query.push(ch);
        self.reset_scroll_and_hover();
        self.mark_library_dirty();
        self.sync_layout();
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
        self.wallhaven_enabled = false;
        self.wallhaven_category = WallhavenCategory::All;
        self.query.clear();
        self.reset_scroll_and_hover();
        self.mark_library_dirty();
        self.sync_layout();
    }

    pub fn select_asset(&mut self, id: AssetId) -> Option<usize> {
        let idx = self.items.iter().position(|it| it.id == id)?;
        self.selected_idx = idx;
        self.selected_asset_id = Some(id);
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
        mix(&[u8::from(self.wallhaven_enabled), self.wallhaven_category as u8]);
        mix(self.query.trim().as_bytes());
        mix(&[0xff]);
        mix(&self.viewport_w.to_bits().to_le_bytes());
        mix(&self.viewport_h.to_bits().to_le_bytes());
        h
    }

    /// Rebuild [`MasonryLayout`] once when query, filter, items, or viewport dimensions changed.
    pub fn sync_layout(&mut self) {
        let sig = self.layout_signature();
        if self.masonry.matches(sig, self.viewport_w, self.viewport_h) {
            return;
        }
        let filtered = self.filtered_indices();
        self.masonry
            .rebuild(&self.items, &filtered, self.viewport_w, self.viewport_h, sig);
        let max_s = self.masonry.max_scroll_y();
        if !self.scroll_y.is_finite() {
            self.scroll_y = 0.0;
        } else {
            self.scroll_y = self.scroll_y.clamp(0.0, max_s);
        }
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let trimmed = self.query.trim();
        let parsed = (!trimmed.is_empty()).then(|| bp_catalog::search::Query::parse(trimmed));
        let mut tag_refs: Vec<&str> = Vec::new();
        self.items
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
                if !self.kind_filter.matches(it.kind) {
                    return false;
                }
                if !self.res_filter.matches(it.width, it.height) {
                    return false;
                }
                if !self.aspect_filter.matches(it.width, it.height) {
                    return false;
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
                query.admits(&row)
            })
            .map(|(i, _)| i)
            .collect()
    }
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
