use crate::motion::GuiMotion;
use crate::theme::{resolve_theme_palette, ThemeId};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterTab {
    All,
    Shaders,
    Video,
    Images,
    Scenes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    Fill,
    Fit,
    Stretch,
}

#[derive(Clone, Debug)]
pub struct LibraryItem {
    pub title: String,
    pub kind: ItemKind,
    /// Optional registered presenter image ID (full 480x270 thumbnail).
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

    // Active canvas image slot (0 = procedural architectural backdrop).
    pub hero_image_id: u32,

    // Library
    pub items: Vec<LibraryItem>,
    pub selected_idx: usize,
    pub hovered_idx: Option<usize>,
    pub filter: FilterTab,
    pub query: String,
    pub search_open: bool,
    pub import_open: bool,
    pub import_path: String,
    pub scroll_y: f32,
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
            items: default_items(),
            selected_idx: 0,
            hovered_idx: None,
            filter: FilterTab::All,
            query: String::new(),
            search_open: false,
            import_open: false,
            import_path: String::new(),
            scroll_y: 0.0,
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

    /// `Escape` closes top-most overlay first (Drag -> Import -> Search -> Drop); NEVER quits.
    pub fn handle_escape(&mut self) {
        if self.active_drag != ActiveDrag::None {
            self.active_drag = ActiveDrag::None;
        } else if self.import_open {
            self.import_open = false;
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

    pub fn filtered_indices(&self) -> Vec<usize> {
        let q = self.query.trim().to_ascii_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let kind_ok = match self.filter {
                    FilterTab::All => true,
                    FilterTab::Shaders => it.kind == ItemKind::Shader,
                    FilterTab::Video => it.kind == ItemKind::Video,
                    FilterTab::Images => it.kind == ItemKind::Image,
                    FilterTab::Scenes => it.kind == ItemKind::Scene,
                };
                if !kind_ok {
                    return false;
                }
                q.is_empty() || it.title.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

pub fn default_items() -> Vec<LibraryItem> {
    vec![
        LibraryItem { title: "AURORA".into(), kind: ItemKind::Shader, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.72 },
        LibraryItem { title: "MIST FIELD".into(), kind: ItemKind::Image, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 1.05 },
        LibraryItem { title: "LIMESTONE".into(), kind: ItemKind::Image, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.62 },
        LibraryItem { title: "MONOLITH".into(), kind: ItemKind::Shader, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 1.15 },
        LibraryItem { title: "DRIFT".into(), kind: ItemKind::Video, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.88 },
        LibraryItem { title: "SAND WAVE".into(), kind: ItemKind::Shader, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 1.02 },
        LibraryItem { title: "BOTANICAL".into(), kind: ItemKind::Image, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.94 },
        LibraryItem { title: "PAVILION".into(), kind: ItemKind::Scene, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.78 },
        LibraryItem { title: "SPIRAL GLYPH".into(), kind: ItemKind::Shader, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 1.10 },
        LibraryItem { title: "CONCRETE".into(), kind: ItemKind::Image, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.82 },
        LibraryItem { title: "TERRACE".into(), kind: ItemKind::Image, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.95 },
        LibraryItem { title: "ARCHWAY".into(), kind: ItemKind::Scene, thumb_image_id: 0, lqip_image_id: 0, sharp_alpha: 1.0, height_ratio: 0.80 },
    ]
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
