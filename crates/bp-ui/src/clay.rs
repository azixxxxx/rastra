use crate::ffi::*;
use crate::virtual_grid::AssetId;

/// Logical hit rectangle recorded alongside Clay layout for exact click/drag dispatch.
#[derive(Clone, Copy, Debug)]
pub struct HitRegion {
    pub action: HitAction,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitAction {
    TabLibrary,
    TabStudio,
    TabDisplays,
    TogglePause,
    Apply,
    ThemeSwatch(usize),
    SelectItem(usize),
    ApplyItem(usize),
    OpenItemStudio(usize),
    SelectAsset(AssetId),
    ApplyAsset(AssetId),
    OpenAssetStudio(AssetId),
    ToggleStudioDrawer,
    SelectSavedAsset(AssetId),
    ApplySavedAsset(AssetId),
    SetFxMode(u8),
    SetFxCategory(u8),
    SelectStudioFx(u8),
    SetFxPalette(u8),
    SetFxBayer(u8),
    TogglePostCrt,
    TogglePostChroma,
    TogglePostGrain,
    ToggleSplit,
    DismissStatus,
    DragScale,
    DragDensity,
    DragSpeed,
    DragGrain,
    DragCrt,
    DragChroma,
    DragSplitWipe,
    ToggleFxMotion,
    DragFxMotion,
    DragFxParam(u8),
    DragFxChipScroll,
    FocusFxSearch,
    ClearFxSearch,
    SetFilter(u8),
    ToggleFilters,
    SetResolutionFilter(u8),
    SetAspectFilter(u8),
    SetKindFilter(u8),
    SetWallhavenEnabled(bool),
    SetWallhavenCategory(u8),
    EnableWallhaven,
    ResetFilters,
    ToggleSearch,
    ToggleImport,
    FocusSearch,
    FocusImport,
    SelectMonitor(usize),
    TargetAll,
    SetFit(u8),
    SetRenderScale(u8),
    SetFps(u32),
    TogglePauseFs,
    TogglePauseBat,
    SetAutoAdapt(bool),
}

/// Extended v2.1 hit actions encoded safely in high [`HitAction::SelectItem`] sentinel space
/// so existing exhaustive `match HitAction` blocks outside `bp-ui` remain compile-compatible
/// until Wave 2 (`V21-D`) wires `gui.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtendedHitAction {
    ToggleWallhavenKeyEdit,
    ClearWallhavenKey,
    ToggleDepthAi,
    InstallDepthModel,
    ToggleKonachanEnabled,
    ToggleAlphaCodersKeyEdit,
    ClearAlphaCodersKey,
    FocusAlphaCodersKey,
    FocusWallhavenKey,
    SelectLiveFx(u8),
    SetWallhavenSorting(u8),
    SetWallhavenTopRange(u8),
    SetWallhavenTopic(u8),
    SetContentPurity(u8),
    SetNsfwOnly(bool),
    SetColorFilter(Option<u32>),
}

impl HitAction {
    /// Safe zero-side-effect hit blocker for floating glass slabs, popovers, blades, and modals.
    ///
    /// Uses `SelectItem(usize::MAX)` so existing exhaustive `match` arms outside `bp-ui` remain
    /// compile-compatible while `items.get(usize::MAX)` is always `None` on click and hover.
    pub const BLOCK: HitAction = HitAction::SelectItem(usize::MAX);

    const EXT_KEY_EDIT: usize = usize::MAX - 1;
    const EXT_KEY_CLEAR: usize = usize::MAX - 2;
    const EXT_DEPTH_TOGGLE: usize = usize::MAX - 3;
    const EXT_DEPTH_INSTALL: usize = usize::MAX - 4;
    const EXT_KONACHAN_TOGGLE: usize = usize::MAX - 5;
    const EXT_AC_KEY_EDIT: usize = usize::MAX - 6;
    const EXT_AC_KEY_CLEAR: usize = usize::MAX - 7;
    const EXT_AC_KEY_FOCUS: usize = usize::MAX - 8;
    const EXT_WH_KEY_FOCUS: usize = usize::MAX - 9;
    const EXT_NSFW_ONLY_OFF: usize = usize::MAX - 10;
    const EXT_NSFW_ONLY_ON: usize = usize::MAX - 11;
    const EXT_LIVE_FX_HI: usize = usize::MAX - 0x0100;
    const EXT_LIVE_FX_LO: usize = usize::MAX - 0x01FF;
    const EXT_WH_SORT_HI: usize = usize::MAX - 0x0200;
    const EXT_WH_SORT_LO: usize = usize::MAX - 0x02FF;
    const EXT_WH_RANGE_HI: usize = usize::MAX - 0x0300;
    const EXT_WH_RANGE_LO: usize = usize::MAX - 0x03FF;
    const EXT_WH_TOPIC_HI: usize = usize::MAX - 0x0400;
    const EXT_WH_TOPIC_LO: usize = usize::MAX - 0x04FF;
    const EXT_WH_PURITY_HI: usize = usize::MAX - 0x0500;
    const EXT_WH_PURITY_LO: usize = usize::MAX - 0x05FF;
    const EXT_COLOR_NONE: usize = usize::MAX - 0x0000_FFFF;
    const EXT_COLOR_HI: usize = usize::MAX - 0x0001_0000;
    const EXT_COLOR_LO: usize = usize::MAX - 0x0100_FFFF;

    #[allow(non_upper_case_globals)]
    pub const ToggleWallhavenKeyEdit: HitAction = HitAction::SelectItem(Self::EXT_KEY_EDIT);
    #[allow(non_upper_case_globals)]
    pub const ClearWallhavenKey: HitAction = HitAction::SelectItem(Self::EXT_KEY_CLEAR);
    #[allow(non_upper_case_globals)]
    pub const ToggleDepthAi: HitAction = HitAction::SelectItem(Self::EXT_DEPTH_TOGGLE);
    #[allow(non_upper_case_globals)]
    pub const InstallDepthModel: HitAction = HitAction::SelectItem(Self::EXT_DEPTH_INSTALL);
    #[allow(non_upper_case_globals)]
    pub const ToggleKonachanEnabled: HitAction = HitAction::SelectItem(Self::EXT_KONACHAN_TOGGLE);
    #[allow(non_upper_case_globals)]
    pub const ToggleAlphaCodersKeyEdit: HitAction = HitAction::SelectItem(Self::EXT_AC_KEY_EDIT);
    #[allow(non_upper_case_globals)]
    pub const ClearAlphaCodersKey: HitAction = HitAction::SelectItem(Self::EXT_AC_KEY_CLEAR);
    #[allow(non_upper_case_globals)]
    pub const FocusAlphaCodersKey: HitAction = HitAction::SelectItem(Self::EXT_AC_KEY_FOCUS);
    #[allow(non_upper_case_globals)]
    pub const FocusWallhavenKey: HitAction = HitAction::SelectItem(Self::EXT_WH_KEY_FOCUS);

    #[inline]
    pub const fn select_live_fx(code: u8) -> HitAction {
        HitAction::SelectItem(Self::EXT_LIVE_FX_HI - code as usize)
    }

    #[inline]
    pub const fn set_wallhaven_sorting(code: u8) -> HitAction {
        HitAction::SelectItem(Self::EXT_WH_SORT_HI - code as usize)
    }

    #[inline]
    pub const fn set_wallhaven_top_range(code: u8) -> HitAction {
        HitAction::SelectItem(Self::EXT_WH_RANGE_HI - code as usize)
    }

    #[inline]
    pub const fn set_wallhaven_topic(code: u8) -> HitAction {
        HitAction::SelectItem(Self::EXT_WH_TOPIC_HI - code as usize)
    }

    #[inline]
    pub const fn set_content_purity(code: u8) -> HitAction {
        HitAction::SelectItem(Self::EXT_WH_PURITY_HI - code as usize)
    }

    #[inline]
    pub const fn set_wallhaven_purity(code: u8) -> HitAction {
        Self::set_content_purity(code)
    }

    #[inline]
    pub const fn set_nsfw_only(on: bool) -> HitAction {
        HitAction::SelectItem(if on {
            Self::EXT_NSFW_ONLY_ON
        } else {
            Self::EXT_NSFW_ONLY_OFF
        })
    }

    #[inline]
    pub const fn set_color_filter(rgb: Option<u32>) -> HitAction {
        match rgb {
            None => HitAction::SelectItem(Self::EXT_COLOR_NONE),
            Some(c) => HitAction::SelectItem(Self::EXT_COLOR_LO + (c & 0x00FF_FFFF) as usize),
        }
    }

    #[inline]
    pub const fn extended(self) -> Option<ExtendedHitAction> {
        let HitAction::SelectItem(v) = self else {
            return None;
        };
        if v == Self::EXT_KEY_EDIT {
            Some(ExtendedHitAction::ToggleWallhavenKeyEdit)
        } else if v == Self::EXT_KEY_CLEAR {
            Some(ExtendedHitAction::ClearWallhavenKey)
        } else if v == Self::EXT_DEPTH_TOGGLE {
            Some(ExtendedHitAction::ToggleDepthAi)
        } else if v == Self::EXT_DEPTH_INSTALL {
            Some(ExtendedHitAction::InstallDepthModel)
        } else if v == Self::EXT_KONACHAN_TOGGLE {
            Some(ExtendedHitAction::ToggleKonachanEnabled)
        } else if v == Self::EXT_AC_KEY_EDIT {
            Some(ExtendedHitAction::ToggleAlphaCodersKeyEdit)
        } else if v == Self::EXT_AC_KEY_CLEAR {
            Some(ExtendedHitAction::ClearAlphaCodersKey)
        } else if v == Self::EXT_AC_KEY_FOCUS {
            Some(ExtendedHitAction::FocusAlphaCodersKey)
        } else if v == Self::EXT_WH_KEY_FOCUS {
            Some(ExtendedHitAction::FocusWallhavenKey)
        } else if v == Self::EXT_NSFW_ONLY_OFF {
            Some(ExtendedHitAction::SetNsfwOnly(false))
        } else if v == Self::EXT_NSFW_ONLY_ON {
            Some(ExtendedHitAction::SetNsfwOnly(true))
        } else if v >= Self::EXT_LIVE_FX_LO && v <= Self::EXT_LIVE_FX_HI {
            Some(ExtendedHitAction::SelectLiveFx((Self::EXT_LIVE_FX_HI - v) as u8))
        } else if v >= Self::EXT_WH_SORT_LO && v <= Self::EXT_WH_SORT_HI {
            Some(ExtendedHitAction::SetWallhavenSorting((Self::EXT_WH_SORT_HI - v) as u8))
        } else if v >= Self::EXT_WH_RANGE_LO && v <= Self::EXT_WH_RANGE_HI {
            Some(ExtendedHitAction::SetWallhavenTopRange((Self::EXT_WH_RANGE_HI - v) as u8))
        } else if v >= Self::EXT_WH_TOPIC_LO && v <= Self::EXT_WH_TOPIC_HI {
            Some(ExtendedHitAction::SetWallhavenTopic((Self::EXT_WH_TOPIC_HI - v) as u8))
        } else if v >= Self::EXT_WH_PURITY_LO && v <= Self::EXT_WH_PURITY_HI {
            Some(ExtendedHitAction::SetContentPurity((Self::EXT_WH_PURITY_HI - v) as u8))
        } else if v == Self::EXT_COLOR_NONE {
            Some(ExtendedHitAction::SetColorFilter(None))
        } else if v >= Self::EXT_COLOR_LO && v <= Self::EXT_COLOR_HI {
            Some(ExtendedHitAction::SetColorFilter(Some((v - Self::EXT_COLOR_LO) as u32)))
        } else {
            None
        }
    }

    #[inline]
    pub const fn is_blocker(self) -> bool {
        matches!(self, Self::SelectItem(usize::MAX))
    }
}

pub struct UiBuilder {
    pub hits: Vec<HitRegion>,
    hit_z: Vec<i16>,
    pub scale: f32,
    pub cur_z: i16,
}

impl UiBuilder {
    pub(crate) fn new(scale: f32) -> Self {
        Self {
            hits: Vec::with_capacity(96),
            hit_z: Vec::with_capacity(96),
            scale: scale.max(1.0),
            cur_z: 30,
        }
    }

    pub fn hash(id: &str, idx: u32) -> u32 {
        unsafe { bp_ui_clay_hash_id(id.as_ptr(), id.len() as u32, idx) }
    }

    pub(crate) fn open(&self, desc: &BpUiElemDesc) {
        unsafe { bp_ui_clay_open(desc) }
    }

    pub(crate) fn close(&self) {
        unsafe { bp_ui_clay_close() }
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub(crate) fn text(&self, s: &str, font_id: u16, size: f32, color: BpUiColor, letter_spacing: f32, flags: u16, wrap: bool) {
        if s.is_empty() {
            return;
        }
        let td = BpUiTextDesc {
            utf8: s.as_ptr(),
            len: s.len() as u32,
            font_id,
            flags,
            font_size: size,
            letter_spacing,
            line_height: size * 1.25,
            wrap: u8::from(wrap),
            pad0: 0,
            pad1: 0,
            color,
        };
        unsafe { bp_ui_clay_text(&td) }
    }

    pub fn hit(&mut self, action: HitAction, x: f32, y: f32, w: f32, h: f32) {
        self.hits.push(HitRegion { action, x, y, w, h });
        self.hit_z.push(self.cur_z);
    }

    pub fn blocker(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.hit(HitAction::BLOCK, x, y, w, h);
    }

    /// Stably sort hit regions by ascending `z_index` so reverse-order hit-testing always honors
    /// visual stacking order (blockers pushed before controls at equal `z` sit underneath them).
    pub(crate) fn sort_hits_by_z(&mut self) {
        let len = self.hits.len();
        if len <= 1 {
            return;
        }
        let mut order: Vec<usize> = (0..len).collect();
        order.sort_by_key(|&i| (self.hit_z[i], i));
        let sorted = order.into_iter().map(|i| self.hits[i]).collect();
        self.hits = sorted;
        self.hit_z.sort();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, color: BpUiColor, stroke_px: f32, dashed: bool, dash_len: f32) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_LINE,
            flags: if dashed { BP_UI_FLAG_DASHED } else { 0 },
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
            color,
            p0: stroke_px.max(0.25),
            p2: dash_len,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_rect(&self, x: f32, y: f32, w: f32, h: f32, fill: BpUiColor, border: BpUiColor, border_px: f32) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_RECT,
            x,
            y,
            w,
            h,
            color: fill,
            color2: border,
            p0: border_px,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_glass(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: BpUiColor,
        border: BpUiColor,
        border_px: f32,
        grain_alpha: f32,
        rim_alpha: f32,
        shadow_alpha: f32,
        double_frame: bool,
    ) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_GLASS,
            flags: if double_frame { BP_UI_FLAG_GLASS_DOUBLE } else { 0 },
            x,
            y,
            w,
            h,
            color: fill,
            color2: border,
            p0: border_px,
            p1: grain_alpha,
            p2: rim_alpha,
            p3: shadow_alpha,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_ticks(&self, x: f32, y: f32, w: f32, h: f32, color: BpUiColor, arm: f32, stroke_px: f32, inner: bool) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_TICKS,
            flags: if inner { BP_UI_FLAG_TICKS_INNER } else { 0 },
            x,
            y,
            w,
            h,
            color,
            p0: arm,
            p1: stroke_px.max(0.25),
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_image(&self, x: f32, y: f32, w: f32, h: f32, image_id: u32, opacity: f32, cover: bool, blur: bool) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_IMAGE,
            flags: (if cover { BP_UI_FLAG_IMAGE_COVER } else { 0 }) | (if blur { BP_UI_FLAG_IMAGE_BLUR } else { 0 }),
            x,
            y,
            w,
            h,
            image_id,
            p0: opacity.clamp(0.0, 1.0),
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn raw_text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, font_id: u16, size: f32, color: BpUiColor, ls: f32, flags: u32) {
        if s.is_empty() {
            return;
        }
        let c = BpUiCmd {
            kind: BP_UI_CMD_TEXT,
            flags,
            x,
            y,
            w,
            h,
            color,
            font_id,
            p0: size,
            p1: ls,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, s.as_ptr(), s.len() as u32, self.cur_z) }
    }

    pub(crate) fn raw_clip_push(&self, x: f32, y: f32, w: f32, h: f32) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_CLIP_PUSH,
            flags: BP_UI_FLAG_CLIP_X | BP_UI_FLAG_CLIP_Y,
            x,
            y,
            w,
            h,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    pub(crate) fn raw_clip_pop(&self) {
        let c = BpUiCmd {
            kind: BP_UI_CMD_CLIP_POP,
            ..BpUiCmd::default()
        };
        unsafe { bp_ui_clay_push_raw_cmd_z(&c, std::ptr::null(), 0, self.cur_z) }
    }

    pub fn hit_test(&self, px: f32, py: f32) -> Option<HitRegion> {
        // Reverse order so top-most overlays win.
        self.hits
            .iter()
            .rev()
            .copied()
            .find(|h| px >= h.x && px <= h.x + h.w && py >= h.y && py <= h.y + h.h)
    }
}

pub fn elem_fixed(id: u32, dir: u32, w: f32, h: f32) -> BpUiElemDesc {
    BpUiElemDesc {
        id_hash: id,
        direction: dir,
        w_type: BP_SIZE_FIXED,
        w_val: w,
        h_type: BP_SIZE_FIXED,
        h_val: h,
        ..BpUiElemDesc::default()
    }
}

pub fn elem_hug_w_fixed_h(dir: u32, h: f32) -> BpUiElemDesc {
    BpUiElemDesc {
        direction: dir,
        w_type: BP_SIZE_FIT,
        h_type: BP_SIZE_FIXED,
        h_val: h,
        ..BpUiElemDesc::default()
    }
}

pub fn elem_fill_w_hug_h(dir: u32) -> BpUiElemDesc {
    BpUiElemDesc {
        direction: dir,
        w_type: BP_SIZE_GROW,
        h_type: BP_SIZE_FIT,
        ..BpUiElemDesc::default()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn elem_floating(id: u32, x: f32, y: f32, w: f32, h: f32, h_hug: bool, z: i16, passthrough: bool) -> BpUiElemDesc {
    BpUiElemDesc {
        id_hash: id,
        direction: BP_DIR_COL,
        w_type: BP_SIZE_FIXED,
        w_val: w,
        h_type: if h_hug { BP_SIZE_FIT } else { BP_SIZE_FIXED },
        h_val: if h_hug { 0.0 } else { h },
        floating: 1,
        passthrough: u8::from(passthrough),
        z_index: z,
        float_x: x,
        float_y: y,
        ..BpUiElemDesc::default()
    }
}
