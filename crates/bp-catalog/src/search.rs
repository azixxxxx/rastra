//! Exact RU/EN tag search. Only trusted metadata can establish a match.
#![forbid(unsafe_code)]

mod dictionary;
mod parse;

pub use parse::{normalize, transliterate, wallhaven_translate, PALETTE_29};
use std::cmp::Reverse;

/// Minimum size on both axes.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Resolution {
    /// 1920x1080.
    FullHd,
    /// 2560x1440.
    TwoK,
    /// 3840x2160.
    FourK,
}

impl Resolution {
    /// Inclusive lower bounds.
    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Self::FullHd => (1920, 1080),
            Self::TwoK => (2560, 1440),
            Self::FourK => (3840, 2160),
        }
    }
}

/// Aspect buckets measured from pixel dimensions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Aspect {
    /// 16:9.
    Wide,
    /// 16:10.
    Tall,
    /// 21:9.
    Ultrawide,
}

impl Aspect {
    /// ADR-0009 relative tolerances, calculated without float rounding.
    pub fn matches(self, width: u32, height: u32) -> bool {
        let (target, tolerance) = match self {
            Self::Wide => (1778, 1),
            Self::Tall => (1600, 1),
            Self::Ultrawide => (2370, 3),
        };
        let expected = u64::from(height) * target;
        height != 0 && (u64::from(width) * 1000).abs_diff(expected) * 100 <= expected * tolerance
    }
}

/// Content type from the index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// Static bitmap.
    Image,
    /// Motion picture.
    Video,
    /// Procedural shader.
    Shader,
    /// Scene package.
    Scene,
}

/// Mandatory normalized term with optional verified Wallhaven ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Term {
    /// Canonical English name or transliteration.
    pub name: String,
    /// Only known IDs are eligible for a server-side proof.
    pub tag_id: Option<u32>,
    pub(crate) entity: bool,
    original: Option<String>,
}

impl Term {
    pub(crate) fn matches(&self, tag: &str) -> bool {
        // The common case is a canonical, lowercase index tag. Avoid a
        // per-card string allocation even when most of the index misses.
        let normalized;
        let tag = if tag
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ')
            && !tag.starts_with(' ')
            && !tag.ends_with(' ')
            && !tag.contains("  ")
        {
            tag
        } else {
            normalized = normalize(tag);
            &normalized
        };
        self.name.eq_ignore_ascii_case(tag)
            || self.original.as_deref() == Some(tag)
            || (!self.entity && parse::concept(tag) == Some(self.name.as_str()))
    }
}

/// Internal Wallhaven-specific typed query extensions stored on `Query` so `wallhaven::Search`
/// keeps its public field layout backward-compatible while supporting rich typed filters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WallhavenOpts {
    /// Encoded `TopRange` index (`None` => default `1M`).
    pub(crate) top_range: Option<u8>,
    /// Explicit 3-bit category mask (`bit2=general, bit1=anime, bit0=people`).
    pub(crate) categories_bits: Option<u8>,
    /// Explicit minimum resolution override `(width, height)`.
    pub(crate) atleast: Option<(u32, u32)>,
    /// Explicit Wallhaven `ratios` parameter (validated, e.g. `"16x9"`, `"16x9,16x10"`, `"landscape"`).
    pub(crate) ratios: Option<String>,
    /// Server seed for deterministic `sorting=random` pagination.
    pub(crate) seed: Option<String>,
}

/// Parsed query. Conflicts are unsatisfiable, never last-write-wins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// Lower bound on both dimensions.
    pub resolution: Option<Resolution>,
    /// Required aspect ratio.
    pub aspect: Option<Aspect>,
    /// True for dark, false for light.
    pub dark: Option<bool>,
    /// Exact 24-bit RGB palette entry.
    pub color: Option<u32>,
    /// Required media kind.
    pub kind: Option<Kind>,
    /// Require verified anime category.
    pub anime: bool,
    terms: Vec<Term>,
    pub(crate) conflict: bool,
    /// Natural RU->EN translated query for Wallhaven `q=` (empty when no free-text terms).
    wallhaven_q: String,
    /// Opt-in strict `/w/{id}` tag-proof toggle (default `false`: direct 1-request search).
    exact_tags: bool,
    /// Optional Wallhaven-specific typed options (`topRange`, `categories`, `atleast`, `ratios`, `seed`).
    pub(crate) wh_opts: WallhavenOpts,
}

/// A borrowed row. Do not populate tags or category from titles or descriptions.
#[derive(Clone, Copy, Debug)]
pub struct SearchItem<'a> {
    /// Master width.
    pub width: u32,
    /// Master height.
    pub height: u32,
    /// Media type.
    pub kind: Kind,
    /// Measured relative luminance in 0..=1.
    pub luma: Option<f64>,
    /// Verified RGB palette.
    pub colors: &'a [u32],
    /// Verified source category.
    pub category: Option<&'a str>,
    /// Whole verified tags, including canonical names for entities.
    pub tags: &'a [&'a str],
}

/// A completed search with no implicit fallback.
#[derive(Debug, PartialEq, Eq)]
pub enum SearchOutcome<T = usize> {
    /// Only admitted items, in display order.
    Matches(Vec<T>),
    /// No evidence for this query.
    NoExactMatches {
        /// Offer the opt-in action only while Wallhaven is disabled.
        suggest_wallhaven: bool,
    },
}

impl<T> SearchOutcome<T> {
    /// Convert already verified results to a display state.
    pub fn from_verified(items: Vec<T>, wallhaven_enabled: bool) -> Self {
        if items.is_empty() {
            Self::NoExactMatches {
                suggest_wallhaven: !wallhaven_enabled,
            }
        } else {
            Self::Matches(items)
        }
    }
}

impl Query {
    /// All mandatory tags, including the anime anchor if requested.
    pub fn terms(&self) -> &[Term] {
        &self.terms
    }

    /// Natural RU->EN translated query text for Wallhaven `q=`.
    pub fn wallhaven_query(&self) -> &str {
        &self.wallhaven_q
    }

    /// Override the Wallhaven `q=` text (used by direct `Search` builders).
    pub fn set_wallhaven_query(&mut self, q: String) {
        self.wallhaven_q = q;
    }

    /// True when strict `/w/{id}` tag proof is opted in.
    pub fn exact_tags(&self) -> bool {
        self.exact_tags
    }

    /// Enable or disable opt-in strict `/w/{id}` tag proof (default off).
    pub fn set_exact_tags(&mut self, on: bool) {
        self.exact_tags = on;
    }

    /// Builder-style opt-in strict tag proof toggle.
    pub fn with_exact_tags(mut self, on: bool) -> Self {
        self.exact_tags = on;
        self
    }

    /// Check all hard filters except tag evidence.
    pub(crate) fn filters(&self, row: &SearchItem<'_>) -> bool {
        !self.conflict
            && self.resolution.is_none_or(|r| {
                let (w, h) = r.dimensions();
                row.width >= w && row.height >= h
            })
            && self.aspect.is_none_or(|a| a.matches(row.width, row.height))
            && self.kind.is_none_or(|k| k == row.kind)
            && self.dark.is_none_or(|dark| {
                row.luma
                    .is_some_and(|l| (0.0..=1.0).contains(&l) && (l < 0.5) == dark)
            })
            && self.color.is_none_or(|c| row.colors.contains(&c))
            && (!self.anime || row.category == Some("anime"))
    }

    /// Wallhaven card hard-filter check: identical to `filters` except `dark`/`light` does not
    /// reject cards with `luma: None` because Wallhaven has no luma field and filters `"dark"` /
    /// `"light"` server-side via `q=`.
    pub(crate) fn wallhaven_filters(&self, row: &SearchItem<'_>) -> bool {
        !self.conflict
            && self.resolution.is_none_or(|r| {
                let (w, h) = r.dimensions();
                row.width >= w && row.height >= h
            })
            && self.aspect.is_none_or(|a| a.matches(row.width, row.height))
            && self.kind.is_none_or(|k| k == row.kind)
            && self.color.is_none_or(|c| row.colors.contains(&c))
            && (!self.anime || row.category == Some("anime"))
    }

    /// Public hard-filter check for instant server-filtered Wallhaven results (`ADR-0010 D6`).
    /// Uses Wallhaven card semantics where `dark`/`light` is filtered server-side via `q=` and
    /// cards carry `luma: None`.
    pub fn matches_filters(&self, row: &SearchItem<'_>) -> bool {
        self.wallhaven_filters(row)
    }

    /// Verified category is sufficient evidence for the local anime filter.
    pub fn admits(&self, row: &SearchItem<'_>) -> bool {
        self.filters(row)
            && self.terms.iter().all(|term| {
                (self.anime && term.name == "anime") || row.tags.iter().any(|tag| term.matches(tag))
            })
    }

    /// Return row indices. Rank admitted rows by pixel count, preserving source order on ties.
    pub fn search(&self, rows: &[SearchItem<'_>], wallhaven_enabled: bool) -> SearchOutcome {
        let mut hits: Vec<_> = (0..rows.len()).filter(|&i| self.admits(&rows[i])).collect();
        hits.sort_by_key(|&i| Reverse(u64::from(rows[i].width) * u64::from(rows[i].height)));
        SearchOutcome::from_verified(hits, wallhaven_enabled)
    }
}
