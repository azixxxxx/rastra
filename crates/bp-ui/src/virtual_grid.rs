//! Virtualized 4-column masonry layout for 10,000+ Library items inside fixed `clay.h` caps.
//!
//! Cumulative Y coordinates per column are computed ONCE when filtered items or viewport width
//! change. Each frame binary-searches the 4 columns to produce a single [`VisibleWindow`]
//! (`<= 32` cards) shared by render, hover, hit-test, and async thumbnail scheduling.

use crate::state::LibraryItem;

/// Stable non-zero identifier addressing a Library card independently of mutable vector indices.
pub type AssetId = u64;

/// Number of masonry columns matching `docs/DESIGN.md` & `02-library-celadon.jpg`.
pub const MASONRY_COLS: usize = 4;
/// Horizontal and vertical gap between sharp `0px` masonry tiles (logical points).
pub const MASONRY_GAP: f32 = 10.0;
/// Top inset clearing the floating Command Blade (`top: 24 + h: 40 + breathing room`).
pub const MASONRY_TOP_INSET: f32 = 82.0;
/// Bottom breathing room below the last masonry row so cards scroll clear of the Filter Blade.
pub const MASONRY_BOTTOM_INSET: f32 = 88.0;
/// Vertical overscan band (logical points) for seamless fast scrolling & thumbnail prefetch.
pub const DEFAULT_OVERSCAN_PX: f32 = 24.0;
/// Dynamic viewport-aware card ceiling (`ADR-0010 D3`: `64` prevents bottom holes at `2880x1800`
/// and portrait viewports while staying safely inside `CLAY_MAX_ELEMS = 256`).
pub const MAX_VISIBLE_CARDS: usize = 64;
/// Absolute upper bound ensuring `clay.h` element pool (`256`) can never saturate with LQIP crossfade.
const MAX_ONSCREEN_HARD_CAP: usize = 96;
/// Shared minimum viewport dimensions matching `views.rs` (`A04-13`).
pub const MIN_VIEWPORT_W: f32 = 640.0;
pub const MIN_VIEWPORT_H: f32 = 420.0;

/// Fixed `clay.h` arena & command ceilings (`host/native/ui/bp_ui_clay.c`).
pub const CLAY_ARENA_CAP_BYTES: u32 = 384 * 1024;
pub const CLAY_MAX_ELEMS: usize = 256;
pub const CLAY_MAX_RAW_CMDS: usize = 512;
pub const CLAY_MAX_FINAL_CMDS: usize = 2048;

/// Deterministic non-zero 64-bit FNV-1a hash used to derive stable [`AssetId`] values from keys.
pub fn asset_id_from_key(key: &str) -> AssetId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// Precomputed vertical geometry for one card inside a masonry column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasonryCard {
    pub asset_id: AssetId,
    pub item_idx: usize,
    pub col: u8,
    pub y_top: f32,
    pub y_bottom: f32,
    pub height: f32,
}

/// One visible card inside the shared [`VisibleWindow`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisibleCard {
    pub asset_id: AssetId,
    pub item_idx: usize,
    pub col: usize,
    /// Screen-space X coordinate (logical points).
    pub x: f32,
    /// Screen-space Y coordinate after subtracting `scroll_y` (logical points).
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Vertical distance from viewport center (logical points) for thumbnail priority ordering.
    pub dist_from_center: f32,
    /// `true` when intersecting the actual viewport; `false` when overscan-only.
    pub on_screen: bool,
}

/// Single per-frame visible slice shared by render, hover, hit-test, and thumbnail scheduling.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleWindow {
    pub cards: Vec<VisibleCard>,
    pub generation: u64,
    pub scroll_y: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub max_scroll_y: f32,
}

impl VisibleWindow {
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn card_by_asset_id(&self, id: AssetId) -> Option<&VisibleCard> {
        self.cards.iter().find(|c| c.asset_id == id)
    }

    pub fn hit_test(&self, px: f32, py: f32) -> Option<&VisibleCard> {
        self.cards
            .iter()
            .rev()
            .find(|c| px >= c.x && px <= c.x + c.w && py >= c.y && py <= c.y + c.h)
    }

    /// Return visible `AssetId`s ordered for background thumbnail scheduling:
    /// on-screen cards closest to the viewport center first, then overscan cards.
    pub fn thumbnail_priority_ids(&self) -> Vec<AssetId> {
        let mut refs: Vec<&VisibleCard> = self.cards.iter().collect();
        refs.sort_by(|a, b| {
            b.on_screen
                .cmp(&a.on_screen)
                .then_with(|| a.dist_from_center.total_cmp(&b.dist_from_center))
                .then_with(|| a.asset_id.cmp(&b.asset_id))
        });
        refs.into_iter().map(|c| c.asset_id).collect()
    }
}

/// Precomputed 4-column masonry index with monotonically increasing cumulative Y per column.
#[derive(Clone, Debug)]
pub struct MasonryLayout {
    cols: [Vec<MasonryCard>; MASONRY_COLS],
    col_w: f32,
    viewport_w: f32,
    viewport_h: f32,
    gap: f32,
    top_inset: f32,
    total_height: f32,
    max_scroll_y: f32,
    item_count: usize,
    generation: u64,
    signature: u64,
}

impl Default for MasonryLayout {
    fn default() -> Self {
        Self {
            cols: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            col_w: 0.0,
            viewport_w: 0.0,
            viewport_h: 0.0,
            gap: MASONRY_GAP,
            top_inset: MASONRY_TOP_INSET,
            total_height: 0.0,
            max_scroll_y: 0.0,
            item_count: 0,
            generation: 0,
            signature: 0,
        }
    }
}

impl MasonryLayout {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn signature(&self) -> u64 {
        self.signature
    }

    pub fn col_width(&self) -> f32 {
        self.col_w
    }

    pub fn total_height(&self) -> f32 {
        self.total_height
    }

    pub fn max_scroll_y(&self) -> f32 {
        self.max_scroll_y
    }

    pub fn item_count(&self) -> usize {
        self.item_count
    }

    pub fn column(&self, idx: usize) -> &[MasonryCard] {
        self.cols.get(idx).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn matches(&self, signature: u64, viewport_w: f32, viewport_h: f32) -> bool {
        let vw = if viewport_w.is_finite() {
            viewport_w.max(MIN_VIEWPORT_W)
        } else {
            1280.0
        };
        let vh = if viewport_h.is_finite() {
            viewport_h.max(MIN_VIEWPORT_H)
        } else {
            760.0
        };
        self.generation > 0
            && self.signature == signature
            && (self.viewport_w - vw).abs() < 0.01
            && (self.viewport_h - vh).abs() < 0.01
    }

    /// Recompute cumulative Y coordinates across all 4 columns (shortest-column placement).
    /// Increments `generation` only when called.
    pub fn rebuild(
        &mut self,
        items: &[LibraryItem],
        filtered_indices: &[usize],
        viewport_w: f32,
        viewport_h: f32,
        signature: u64,
    ) {
        let vw = if viewport_w.is_finite() { viewport_w.max(MIN_VIEWPORT_W) } else { 1280.0 };
        let vh = if viewport_h.is_finite() { viewport_h.max(MIN_VIEWPORT_H) } else { 760.0 };
        let gap = MASONRY_GAP;
        let col_w = ((vw - gap * (MASONRY_COLS as f32 - 1.0)) / MASONRY_COLS as f32).max(16.0);

        for col in &mut self.cols {
            col.clear();
        }
        let est_per_col = filtered_indices.len().div_ceil(MASONRY_COLS);
        for col in &mut self.cols {
            if col.capacity() < est_per_col {
                col.reserve(est_per_col - col.capacity());
            }
        }

        let mut col_y = [MASONRY_TOP_INSET; MASONRY_COLS];
        for &item_idx in filtered_indices {
            let Some(item) = items.get(item_idx) else {
                continue;
            };
            // Place each card in the currently shortest column for balanced masonry heights.
            let mut best_col = 0usize;
            let mut best_y = col_y[0];
            for (c, &cy) in col_y.iter().enumerate().skip(1) {
                if cy + 0.01 < best_y {
                    best_y = cy;
                    best_col = c;
                }
            }
            let hr = if item.height_ratio.is_finite() {
                item.height_ratio.clamp(0.58, 1.25)
            } else {
                0.78
            };
            let tile_h = (col_w * hr).round().max(16.0);
            let y_top = best_y;
            let y_bottom = y_top + tile_h;
            self.cols[best_col].push(MasonryCard {
                asset_id: item.id,
                item_idx,
                col: best_col as u8,
                y_top,
                y_bottom,
                height: tile_h,
            });
            col_y[best_col] = y_bottom + gap;
        }

        let mut max_bottom = 0.0f32;
        for col in &self.cols {
            if let Some(last) = col.last() {
                max_bottom = max_bottom.max(last.y_bottom);
            }
        }
        self.col_w = col_w;
        self.viewport_w = vw;
        self.viewport_h = vh;
        self.gap = gap;
        self.top_inset = MASONRY_TOP_INSET;
        self.total_height = if filtered_indices.is_empty() {
            0.0
        } else {
            max_bottom + MASONRY_BOTTOM_INSET
        };
        self.max_scroll_y = (self.total_height - vh).max(0.0);
        self.item_count = filtered_indices.len();
        self.generation = self.generation.wrapping_add(1).max(1);
        self.signature = signature;
    }

    /// Binary-search the 4 precomputed columns to build one [`VisibleWindow`] capped at
    /// [`MAX_VISIBLE_CARDS`] (`64`, expanding up to `MAX_ONSCREEN_HARD_CAP` = `96` on tall viewports).
    /// Complexity is `O(MASONRY_COLS * log N + visible)`.
    pub fn visible_window(
        &self,
        raw_scroll_y: f32,
        viewport_h: f32,
        overscan_px: f32,
    ) -> VisibleWindow {
        let vh = if viewport_h.is_finite() { viewport_h.max(1.0) } else { self.viewport_h.max(1.0) };
        let overscan = if overscan_px.is_finite() { overscan_px.max(0.0) } else { DEFAULT_OVERSCAN_PX };
        let max_scroll = (self.total_height - vh).max(0.0);
        let scroll_y = if raw_scroll_y.is_finite() {
            raw_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };

        if self.item_count == 0 {
            return VisibleWindow {
                cards: Vec::new(),
                generation: self.generation,
                scroll_y: 0.0,
                viewport_w: self.viewport_w,
                viewport_h: vh,
                max_scroll_y: 0.0,
            };
        }

        let min_y = scroll_y - overscan;
        let max_y = scroll_y + vh + overscan;
        let view_center = vh * 0.5;
        let mut cards = Vec::with_capacity(MAX_VISIBLE_CARDS.min(self.item_count));
        let mut on_screen_count = 0usize;

        for (col_idx, col) in self.cols.iter().enumerate() {
            // Strictly monotonic y_bottom -> binary search first card possibly intersecting [min_y, max_y].
            let start = col.partition_point(|c| c.y_bottom < min_y);
            let x = col_idx as f32 * (self.col_w + self.gap);
            for card in &col[start..] {
                if card.y_top > max_y {
                    break;
                }
                let y = card.y_top - scroll_y;
                let y_bot = y + card.height;
                let on_screen = y_bot >= 0.0 && y <= vh;
                if on_screen {
                    on_screen_count += 1;
                }
                let dist_from_center = ((y + card.height * 0.5) - view_center).abs();
                cards.push(VisibleCard {
                    asset_id: card.asset_id,
                    item_idx: card.item_idx,
                    col: col_idx,
                    x,
                    y,
                    w: self.col_w,
                    h: card.height,
                    dist_from_center,
                    on_screen,
                });
            }
        }

        // Dynamic viewport-aware cap: never discard visible on-screen tiles (up to hard Clay safety cap).
        let effective_cap = MAX_VISIBLE_CARDS.max(on_screen_count.min(MAX_ONSCREEN_HARD_CAP));
        if cards.len() > effective_cap {
            cards.sort_by(|a, b| {
                b.on_screen
                    .cmp(&a.on_screen)
                    .then_with(|| a.dist_from_center.total_cmp(&b.dist_from_center))
                    .then_with(|| a.asset_id.cmp(&b.asset_id))
            });
            cards.truncate(effective_cap);
        }

        // Deterministic top-to-bottom, left-to-right draw order.
        cards.sort_by(|a, b| {
            a.y.total_cmp(&b.y)
                .then_with(|| a.col.cmp(&b.col))
                .then_with(|| a.asset_id.cmp(&b.asset_id))
        });

        VisibleWindow {
            cards,
            generation: self.generation,
            scroll_y,
            viewport_w: self.viewport_w,
            viewport_h: vh,
            max_scroll_y: max_scroll,
        }
    }

    /// Look up one card's layout rectangle by stable `AssetId` (returns viewport-relative Y).
    pub fn find_card_by_asset_id(&self, id: AssetId, raw_scroll_y: f32) -> Option<VisibleCard> {
        let scroll_y = if raw_scroll_y.is_finite() {
            raw_scroll_y.clamp(0.0, self.max_scroll_y)
        } else {
            0.0
        };
        for (col_idx, col) in self.cols.iter().enumerate() {
            if let Some(card) = col.iter().find(|c| c.asset_id == id) {
                let x = col_idx as f32 * (self.col_w + self.gap);
                let y = card.y_top - scroll_y;
                let y_bot = y + card.height;
                let on_screen = y_bot >= 0.0 && y <= self.viewport_h;
                let dist_from_center = ((y + card.height * 0.5) - self.viewport_h * 0.5).abs();
                return Some(VisibleCard {
                    asset_id: card.asset_id,
                    item_idx: card.item_idx,
                    col: col_idx,
                    x,
                    y,
                    w: self.col_w,
                    h: card.height,
                    dist_from_center,
                    on_screen,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clay::HitAction;
    use crate::ffi::BP_UI_CMD_GLASS;
    use crate::state::{
        AspectFilter, ContentRating, FilterTab, GuiState, GuiView, ItemKind, ItemSource,
        KindFilter, LibraryItem, ResolutionFilter, WallhavenCategory,
    };
    use crate::theme::ThemeId;
    use crate::UiContext;
    use std::collections::HashSet;

    fn synthetic_10k_items() -> Vec<LibraryItem> {
        let mut items = Vec::with_capacity(10_000);
        let ratios = [0.5625f32, 0.625, 0.72, 0.85, 1.0, 1.15, 0.68, 0.94];
        let dims = [
            (1920u32, 1080u32), // 1080p 16:9
            (2560, 1440),       // 2K 16:9
            (2560, 1600),       // 2K 16:10
            (3440, 1440),       // 2K+ 21:9
            (3840, 2160),       // 4K 16:9
            (5120, 2160),       // 4K+ 21:9
        ];
        for i in 0..10_000usize {
            let (w, h) = dims[i % dims.len()];
            let kind = match i % 5 {
                0 => ItemKind::Shader,
                1 => ItemKind::Video,
                2 => ItemKind::Scene,
                _ => ItemKind::Image,
            };
            let source = match i % 4 {
                0 => ItemSource::BuiltinShader,
                1 => ItemSource::Wallhaven,
                _ => ItemSource::Curated,
            };
            let is_goku = i % 500 == 7;
            let title = if is_goku {
                format!("SON GOKU #{i:04}")
            } else {
                format!("ITEM {i:04}")
            };
            let tags = if is_goku {
                vec!["Son Goku".to_string()]
            } else if i % 20 == 0 {
                vec!["mountain".to_string()]
            } else {
                vec!["landscape".to_string()]
            };
            let category = if source == ItemSource::Wallhaven {
                Some("anime".to_string())
            } else {
                None
            };
            items.push(LibraryItem {
                id: asset_id_from_key(&format!("synth:{i}")),
                title,
                kind,
                source,
                rating: ContentRating::Sfw,
                width: if kind == ItemKind::Shader { 0 } else { w },
                height: if kind == ItemKind::Shader { 0 } else { h },
                tags,
                category,
                luma: Some(0.35),
                colors: Vec::new(),
                thumb_image_id: 0,
                lqip_image_id: 0,
                sharp_alpha: 1.0,
                height_ratio: ratios[i % ratios.len()],
            });
        }
        items
    }

    #[test]
    fn masonry_10k_monotonic_binary_search_and_visible_cap() {
        let items = synthetic_10k_items();
        let all_idx: Vec<usize> = (0..items.len()).collect();
        let mut layout = MasonryLayout::default();
        layout.rebuild(&items, &all_idx, 1280.0, 760.0, 42);
        assert_eq!(layout.item_count(), 10_000);
        assert_eq!(layout.generation(), 1);

        // Verify strictly monotonic cumulative Y per column (required for binary search).
        let mut seen_ids = HashSet::with_capacity(10_000);
        let mut total_placed = 0usize;
        for c in 0..MASONRY_COLS {
            let col = layout.column(c);
            total_placed += col.len();
            let mut prev_bottom = -1.0f32;
            for card in col {
                assert!(card.y_top > prev_bottom, "non-monotonic column {c}");
                assert!(card.y_bottom > card.y_top);
                assert!(seen_ids.insert(card.asset_id), "duplicate AssetId");
                prev_bottom = card.y_bottom;
            }
        }
        assert_eq!(total_placed, 10_000);

        // Sweep fast scrolls from 0 to max_scroll across normal, tall, portrait, and ultra-wide viewports.
        for &(vw, vh) in &[(1280.0f32, 760.0), (1120.0, 680.0), (2560.0, 1440.0), (2880.0, 1800.0), (3440.0, 1440.0), (1080.0, 1920.0), (1280.0, 2400.0)] {
            layout.rebuild(&items, &all_idx, vw, vh, 99);
            let max_s = layout.max_scroll_y();
            assert!(max_s > 10_000.0);
            for step in 0..=40 {
                let sy = max_s * (step as f32 / 40.0);
                let win = layout.visible_window(sy, vh, DEFAULT_OVERSCAN_PX);
                assert!(!win.is_empty(), "empty window at scroll={sy}/{max_s} vw={vw} vh={vh}");
                assert!(
                    win.cards.len() <= MAX_ONSCREEN_HARD_CAP,
                    "visible hard cap exceeded: {} > {MAX_ONSCREEN_HARD_CAP}",
                    win.cards.len()
                );
                // Coverage invariant: no on-screen card dropped (`A04-02`).
                let mut brute_on_screen = 0usize;
                for c in 0..MASONRY_COLS {
                    for card in layout.column(c) {
                        let y = card.y_top - win.scroll_y;
                        if y + card.height >= 0.0 && y <= vh {
                            brute_on_screen += 1;
                        }
                    }
                }
                let actual_on_screen = win.cards.iter().filter(|c| c.on_screen).count();
                assert_eq!(
                    actual_on_screen,
                    brute_on_screen.min(MAX_ONSCREEN_HARD_CAP),
                    "dropped on-screen card at {vw}x{vh} scroll={sy}"
                );
                // Priority ordering: on-screen cards strictly precede overscan-only cards.
                let prio = win.thumbnail_priority_ids();
                assert_eq!(prio.len(), win.cards.len());
                let mut seen_offscreen = false;
                for pid in prio {
                    let c = win.card_by_asset_id(pid).expect("priority id present");
                    if !c.on_screen {
                        seen_offscreen = true;
                    } else {
                        assert!(!seen_offscreen, "on-screen card ranked behind overscan");
                    }
                }
            }
        }

        // Handle NaN/negative/excess scroll gracefully.
        let win_nan = layout.visible_window(f32::NAN, 760.0, DEFAULT_OVERSCAN_PX);
        assert_eq!(win_nan.scroll_y, 0.0);
        let win_hi = layout.visible_window(999_999_999.0, 760.0, DEFAULT_OVERSCAN_PX);
        let expected_max_760 = (layout.total_height() - 760.0).max(0.0);
        assert!((win_hi.scroll_y - expected_max_760).abs() < 0.01);
    }

    #[test]
    fn filters_exact_dimensions_aspect_and_scroll_hover_reset() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.items = synthetic_10k_items();
        s.mark_library_dirty();
        s.sync_layout();

        // Wallhaven is enabled by default in v2.1 (`ADR-0011`) and surfaces Wallhaven items.
        assert!(s.wallhaven_enabled);
        s.set_filter(FilterTab::Wallhaven);
        assert!(s.wallhaven_enabled);
        assert_eq!(s.scroll_y, 0.0);
        let wh_count = s.filtered_indices().len();
        assert_eq!(wh_count, 2500);
        assert!(s.filtered_indices().iter().all(|&i| s.items[i].source == ItemSource::Wallhaven));

        // Explicitly disabling Wallhaven yields 0 items on Wallhaven tab (never pads).
        s.set_wallhaven_enabled(false);
        assert!(s.filtered_indices().is_empty());
        s.set_wallhaven_enabled(true);
        assert_eq!(s.filtered_indices().len(), 2500);

        // 4K+ & 21:9 exact check (only 5120x2160 matches both).
        s.set_filter(FilterTab::All);
        s.set_resolution_filter(ResolutionFilter::Uhd4k);
        s.set_aspect_filter(AspectFilter::Ratio21x9);
        let ultra_4k = s.filtered_indices();
        assert!(!ultra_4k.is_empty());
        for &i in &ultra_4k {
            let it = &s.items[i];
            assert!(it.width >= 3840 && it.height >= 2160);
            let r = it.width as f32 / it.height as f32;
            assert!(((r - 2.370).abs() / 2.370) <= 0.03, "bad 21:9 ratio: {r}");
        }

        // Scroll & hover must reset on query/filter change.
        s.reset_filters();
        s.scroll_y = 4200.0;
        s.hovered_idx = Some(12);
        s.hovered_asset_id = Some(s.items[12].id);
        s.set_query("SON GOKU".to_string());
        assert_eq!(s.scroll_y, 0.0);
        assert_eq!(s.hovered_idx, None);
        assert_eq!(s.hovered_asset_id, None);
        assert_eq!(s.filtered_indices().len(), 20);

        // Zero exact matches never pads with unrelated items.
        s.set_query("NONEXISTENT_XYZ_9999".to_string());
        assert!(s.filtered_indices().is_empty());
        s.set_kind_filter(KindFilter::Video);
        assert!(s.filtered_indices().is_empty());

        // Escape closes Filters popover before Search, and never quits.
        s.search_open = true;
        s.filters_open = true;
        s.handle_escape();
        assert!(!s.filters_open && s.search_open && !s.quit_requested);
        s.handle_escape();
        assert!(!s.search_open && !s.quit_requested);
    }

    #[test]
    fn wallhaven_enabled_tracked_by_filter_indicators_and_reset() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        assert!(s.wallhaven_enabled);
        assert!(!s.has_active_popover_filters());
        assert!(!s.has_any_filter());

        s.set_wallhaven_sorting(crate::state::WallhavenSorting::Hot);
        assert!(s.has_active_popover_filters());
        assert!(s.has_any_filter());

        s.scroll_y = 120.0;
        s.hovered_idx = Some(1);
        s.hovered_asset_id = Some(s.items[1].id);
        s.reset_filters();
        assert!(s.wallhaven_enabled);
        assert_eq!(s.wallhaven_category, WallhavenCategory::All);
        assert_eq!(s.wallhaven_sorting, crate::state::WallhavenSorting::Toplist);
        assert!(!s.has_active_popover_filters());
        assert!(!s.has_any_filter());
        assert_eq!(s.scroll_y, 0.0);
        assert_eq!(s.hovered_idx, None);
        assert_eq!(s.hovered_asset_id, None);
    }

    #[test]
    fn library_overlays_never_overlap_at_min_viewport_height() {
        let _g = crate::tests::CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");

        for &(vw, vh) in &[(640.0f32, 420.0), (1120.0, 680.0), (1280.0, 760.0)] {
            let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.filters_open = true;
            s.search_open = true;
            s.import_open = true;
            s.sync_layout();
            let (_out, hits, _win) = ui.build_frame_with_window(&s, 1.0 / 60.0);

            let overlays: Vec<_> = hits
                .iter()
                .filter(|h| {
                    matches!(
                        h.action,
                        HitAction::FocusSearch | HitAction::FocusImport | HitAction::ResetFilters
                    )
                })
                .collect();
            for i in 0..overlays.len() {
                for j in (i + 1)..overlays.len() {
                    let a = overlays[i];
                    let b = overlays[j];
                    let overlap_x = a.x < b.x + b.w && b.x < a.x + a.w;
                    let overlap_y = a.y < b.y + b.h && b.y < a.y + a.h;
                    assert!(
                        !(overlap_x && overlap_y),
                        "overlay overlap at {vw}x{vh}: {:?} vs {:?}",
                        a,
                        b
                    );
                }
            }
        }
    }

    #[test]
    fn stress_10k_items_never_overflows_clay_arena_or_command_caps() {
        let _g = crate::tests::CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
        let (used, cap) = (ui.arena_used(), ui.arena_capacity());
        assert!(cap <= CLAY_ARENA_CAP_BYTES && used <= cap);

        let mut s = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
        s.items = synthetic_10k_items();
        // Force worst-case simultaneous LQIP + sharp crossfade + all overlays open!
        for it in &mut s.items {
            it.thumb_image_id = 10;
            it.lqip_image_id = 11;
            it.sharp_alpha = 0.5;
        }
        s.filters_open = true;
        s.search_open = true;
        s.import_open = true;
        s.set_drag_over(true);
        s.mark_library_dirty();
        s.sync_layout();

        let mut max_cmds = 0u32;
        let mut max_arena = 0u32;
        let max_s = s.masonry.max_scroll_y();
        let test_scrolls = [0.0, 500.0, max_s * 0.25, max_s * 0.5, max_s * 0.75, max_s];
        let test_views = [
            (1280.0f32, 760.0f32),
            (1120.0, 680.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (640.0, 420.0),
        ];

        for &(vw, vh) in &test_views {
            s.viewport_w = vw;
            s.viewport_h = vh;
            s.sync_layout();
            for &sy in &test_scrolls {
                s.scroll_y = sy.min(s.masonry.max_scroll_y());
                let (out, hits, win) = ui.build_frame_with_window(&s, 1.0 / 60.0);
                assert!(win.cards.len() <= MAX_VISIBLE_CARDS);
                assert!(
                    out.cmd_count() as usize <= CLAY_MAX_FINAL_CMDS,
                    "final cmd cap overflow at {vw}x{vh} scroll={sy}: {}",
                    out.cmd_count()
                );
                assert!(
                    out.arena_used_bytes() <= CLAY_ARENA_CAP_BYTES,
                    "arena overflow: {}",
                    out.arena_used_bytes()
                );
                assert!(out.cmd_count() > 10 && !hits.is_empty());
                max_cmds = max_cmds.max(out.cmd_count());
                max_arena = max_arena.max(out.arena_used_bytes());
            }
        }

        // Rapid query switching + filter popover toggling across 10k items.
        for (q, flt, res, asp, knd, wh, cat) in [
            ("", FilterTab::All, ResolutionFilter::Any, AspectFilter::Any, KindFilter::All, false, WallhavenCategory::All),
            ("mountains", FilterTab::Curated, ResolutionFilter::Fhd1080p, AspectFilter::Ratio16x9, KindFilter::Images, false, WallhavenCategory::All),
            ("", FilterTab::Wallhaven, ResolutionFilter::Qhd2k, AspectFilter::Ratio16x10, KindFilter::All, true, WallhavenCategory::Anime),
            ("SON GOKU", FilterTab::All, ResolutionFilter::Any, AspectFilter::Any, KindFilter::All, true, WallhavenCategory::Anime),
            ("NO_MATCH_ZZZZ", FilterTab::All, ResolutionFilter::Uhd4k, AspectFilter::Ratio21x9, KindFilter::Video, false, WallhavenCategory::All),
            ("", FilterTab::Shaders, ResolutionFilter::Any, AspectFilter::Any, KindFilter::All, false, WallhavenCategory::All),
        ] {
            s.set_wallhaven_enabled(wh);
            s.set_wallhaven_category(cat);
            s.set_filter(flt);
            s.set_resolution_filter(res);
            s.set_aspect_filter(asp);
            s.set_kind_filter(knd);
            s.set_query(q.to_string());
            let (out, hits, win) = ui.build_frame_with_window(&s, 1.0 / 60.0);
            assert!(win.cards.len() <= MAX_VISIBLE_CARDS);
            assert!(out.cmd_count() as usize <= CLAY_MAX_FINAL_CMDS);
            assert!(out.arena_used_bytes() <= CLAY_ARENA_CAP_BYTES);
            assert!(!hits.is_empty());
            if q == "NO_MATCH_ZZZZ" {
                assert!(win.is_empty());
                assert!(out.cmds().iter().any(|c| c.kind == BP_UI_CMD_GLASS));
            }
            max_cmds = max_cmds.max(out.cmd_count());
            max_arena = max_arena.max(out.arena_used_bytes());
        }

        // Keep exact metrics visible when run with --nocapture.
        eprintln!("stress_10k: max_final_cmds={max_cmds}/{CLAY_MAX_FINAL_CMDS}, arena={max_arena}/{CLAY_ARENA_CAP_BYTES}");
    }

    #[test]
    fn v231_mt13_library_keyboard_grid_navigation_and_scroll_visibility() {
        let mut s = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
        s.viewport_w = 1280.0;
        s.viewport_h = 760.0;
        s.items = (0..40usize)
            .map(|i| {
                let is_shader = i % 2 == 0;
                LibraryItem {
                    id: asset_id_from_key(&format!("nav:{i}")),
                    title: format!("CARD {i:02}"),
                    kind: if is_shader { ItemKind::Shader } else { ItemKind::Image },
                    source: if is_shader {
                        ItemSource::BuiltinShader
                    } else {
                        ItemSource::Curated
                    },
                    rating: ContentRating::Sfw,
                    width: if is_shader { 0 } else { 2560 },
                    height: if is_shader { 0 } else { 1440 },
                    tags: Vec::new(),
                    category: None,
                    luma: Some(0.4),
                    colors: Vec::new(),
                    thumb_image_id: 0,
                    lqip_image_id: 0,
                    sharp_alpha: 1.0,
                    height_ratio: 0.92,
                }
            })
            .collect();
        // Filter to Curated only (20 odd-indexed items; even-indexed shaders are hidden).
        s.set_filter(FilterTab::Curated);
        s.mark_library_dirty();
        s.sync_layout();
        let filtered = s.filtered_indices();
        assert_eq!(filtered.len(), 20);

        // Start from hidden item 0 -> stepping right lands on first visible filtered item.
        s.selected_idx = 0;
        s.selected_asset_id = Some(s.items[0].id);
        let first = s.step_library_selection(1).expect("step into filtered list");
        assert_eq!(first, s.items[filtered[0]].id);

        // Right (+1), Down (+4), Left (-1), Up (-4) only visit filtered items.
        let right = s.step_library_selection(1).unwrap();
        assert_eq!(right, s.items[filtered[1]].id);
        let down = s.step_library_selection(MASONRY_COLS as isize).unwrap();
        assert_eq!(down, s.items[filtered[5]].id);
        let left = s.step_library_selection(-1).unwrap();
        assert_eq!(left, s.items[filtered[4]].id);
        let up = s.step_library_selection(-(MASONRY_COLS as isize)).unwrap();
        assert_eq!(up, s.items[filtered[0]].id);

        // Stepping down repeatedly to the bottom scrolls the grid so the selected card stays visible.
        for _ in 0..6 {
            s.step_library_selection(MASONRY_COLS as isize);
        }
        assert_eq!(s.effective_selected_id(), Some(s.items[filtered[19]].id));
        assert!(s.scroll_y > 0.0 && (s.scroll_y - s.library_scroll_y).abs() < 0.01);
        let card = s
            .masonry
            .find_card_by_asset_id(s.items[filtered[19]].id, s.scroll_y)
            .expect("selected card in masonry");
        assert!(card.y >= MASONRY_TOP_INSET - 0.5 && card.y + card.h <= s.viewport_h - MASONRY_BOTTOM_INSET + 0.5);
    }

    #[cfg(bp_ui_has_presenter)]
    #[test]
    fn render_g7_library_states_headless() {
        let _g = crate::tests::CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let out_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("ui-renders");
        std::fs::create_dir_all(&out_dir).expect("mkdir ui-renders");

        let (w_pt, h_pt, scale) = (1280u32, 760u32, 2.0f32);
        let (w_px, h_px) = ((w_pt as f32 * scale) as u32, (h_pt as f32 * scale) as u32);
        let mut ui = UiContext::init(w_pt as f32, h_pt as f32).expect("clay init");
        let mut pres = crate::Presenter::new_headless(w_px, h_px, scale).expect("headless presenter");

        let mut tile_ids = Vec::new();
        for t in 0..8usize {
            let tile = crate::artwork::synth_library_tile(t, 384, 216);
            let id = 2 + t as u32;
            pres.upload_image(id, &tile, 384, 216).expect("upload tile");
            tile_ids.push(id);
        }

        let make_lib = |theme: ThemeId| {
            let mut s = GuiState::new(GuiView::Library, theme, true);
            for (idx, it) in s.items.iter_mut().enumerate() {
                it.thumb_image_id = tile_ids[idx % tile_ids.len()];
                it.sharp_alpha = 1.0;
                it.width = if idx % 3 == 0 { 3840 } else { 2560 };
                it.height = if idx % 3 == 0 { 2160 } else { 1440 };
            }
            s.selected_idx = 5;
            s.selected_asset_id = s.items.get(5).map(|i| i.id);
            s.mark_library_dirty();
            s.sync_layout();
            s
        };

        let render = |ui: &mut UiContext, pres: &mut crate::Presenter, s: &GuiState, name: &str| {
            let (out, _hits, win) = ui.build_frame_with_window(s, 1.0 / 60.0);
            let p = out_dir.join(name);
            pres.render_headless_png(&out, w_px, h_px, scale, &p).expect("render png");
            let bytes = std::fs::metadata(&p).expect("meta").len();
            assert!(bytes > 10_000, "unexpectedly small render {name}: {bytes}");
            eprintln!("rendered {name}: {bytes} B, visible={}, cmds={}, arena={}/{}, gpu={} B", win.cards.len(), out.cmd_count(), out.arena_used_bytes(), out.arena_cap_bytes(), pres.gpu_bytes());
        };

        // 1. Default Celadon Library (blade: ALL | CURATED | WALLHAVEN | SHADERS | FILTERS | SEARCH | + IMPORT)
        let s_def = make_lib(ThemeId::CeladonSage);
        render(&mut ui, &mut pres, &s_def, "v110-library-celadon-default.png");

        // 2. Celadon Library with FILTERS popover open + active badges
        let mut s_flt = make_lib(ThemeId::CeladonSage);
        s_flt.filters_open = true;
        s_flt.set_resolution_filter(ResolutionFilter::Qhd2k);
        s_flt.set_aspect_filter(AspectFilter::Ratio16x9);
        s_flt.set_wallhaven_enabled(false);
        render(&mut ui, &mut pres, &s_flt, "v110-library-celadon-filters.png");

        // 3. Celadon Library NO EXACT MATCHES empty state (with inline ENABLE WALLHAVEN button)
        let mut s_empty = make_lib(ThemeId::CeladonSage);
        s_empty.set_query("ГОКУ 4K".to_string());
        s_empty.search_open = true;
        s_empty.set_wallhaven_enabled(false);
        render(&mut ui, &mut pres, &s_empty, "v110-library-celadon-empty.png");

        // 4. Twilight Slate dark-mode parity with FILTERS popover open
        let mut s_dark = make_lib(ThemeId::TwilightSlate);
        s_dark.filters_open = true;
        s_dark.set_wallhaven_enabled(true);
        s_dark.set_wallhaven_category(WallhavenCategory::Anime);
        render(&mut ui, &mut pres, &s_dark, "v110-library-twilight-filters.png");
    }
}
