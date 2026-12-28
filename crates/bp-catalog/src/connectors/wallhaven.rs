//! Opt-in Wallhaven v1 API. All requests run on a worker via a bounded, no-redirect transport.
//! Instant native-style search: natural multi-word `q=` pass-through (with a non-blocking RU->EN
//! helper), 1 single `/search` request per page, `0` `/w/{id}` proof calls by default, and an
//! opt-in `exact_tags` toggle for strict tag proof.
#![forbid(unsafe_code)]

use super::byok::{marker_rating, ByokItem, WALLHAVEN_LICENSE, WALLHAVEN_SOURCE};
use crate::connectors::strip_html;
use crate::json::{self, Value};
pub use crate::search::PALETTE_29;
use crate::search::{Aspect, Kind, Query, Resolution, SearchItem, SearchOutcome};
use crate::url::{encode_query, is_allowed_host};
use crate::{
    CatalogError, ContentPurity, ContentRating, FetchRequest, FetchResponse, HttpFetcher, Origin,
};
use std::collections::VecDeque;
use std::fmt;
use std::ops::BitOr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const API: &str = "https://wallhaven.cc/api/v1";
const CAP: u64 = 512 * 1024;
const SPACING: Duration = Duration::from_millis(1500);
const MINUTE: Duration = Duration::from_secs(60);
/// Sleep slice for cancellable rate-limit / debounce waits.
const SLEEP_SLICE: Duration = Duration::from_millis(50);
/// Default toplist range (1 month) used for the instant empty-query feed.
pub const DEFAULT_TOP_RANGE: &str = "1M";
/// Maximum accepted rows in one search response page.
const MAX_PAGE_ROWS: usize = 100;
/// Delay between the last edit and dispatching a search.
pub const DEBOUNCE: Duration = Duration::from_millis(350);

/// Independent 3-bit Wallhaven categories bitmask (`General`, `Anime`, `People`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Categories {
    /// Include General wallpapers (`100`).
    pub general: bool,
    /// Include Anime wallpapers (`010`).
    pub anime: bool,
    /// Include People wallpapers (`001`).
    pub people: bool,
}

impl Categories {
    /// All categories (`111`).
    pub const ALL: Self = Self {
        general: true,
        anime: true,
        people: true,
    };
    /// General only (`100`).
    pub const GENERAL: Self = Self {
        general: true,
        anime: false,
        people: false,
    };
    /// Anime only (`010`).
    pub const ANIME: Self = Self {
        general: false,
        anime: true,
        people: false,
    };
    /// People only (`001`).
    pub const PEOPLE: Self = Self {
        general: false,
        anime: false,
        people: true,
    };
    /// Empty mask (`000`, unsatisfiable).
    pub const NONE: Self = Self {
        general: false,
        anime: false,
        people: false,
    };

    /// Construct from explicit booleans.
    pub const fn new(general: bool, anime: bool, people: bool) -> Self {
        Self {
            general,
            anime,
            people,
        }
    }

    /// Construct from a 3-bit mask (`0b100 = general`, `0b010 = anime`, `0b001 = people`).
    pub const fn from_bits(bits: u8) -> Self {
        Self {
            general: (bits & 0b100) != 0,
            anime: (bits & 0b010) != 0,
            people: (bits & 0b001) != 0,
        }
    }

    /// Encode as a 3-bit mask (`0b100 = general`, `0b010 = anime`, `0b001 = people`).
    pub const fn bits(self) -> u8 {
        ((self.general as u8) << 2) | ((self.anime as u8) << 1) | (self.people as u8)
    }

    /// True when no categories are enabled.
    pub const fn is_empty(self) -> bool {
        !self.general && !self.anime && !self.people
    }

    /// Wallhaven `categories=` 3-character binary mask (`"111"`, `"110"`, etc.).
    pub const fn mask(self) -> &'static str {
        match (self.general, self.anime, self.people) {
            (false, false, false) => "000",
            (false, false, true) => "001",
            (false, true, false) => "010",
            (false, true, true) => "011",
            (true, false, false) => "100",
            (true, false, true) => "101",
            (true, true, false) => "110",
            (true, true, true) => "111",
        }
    }

    /// True when a server-reported category name (`"general"` / `"anime"` / `"people"`) is admitted.
    pub fn allows_name(self, name: &str) -> bool {
        match name {
            "general" => self.general,
            "anime" => self.anime,
            "people" => self.people,
            _ => false,
        }
    }
}

impl Default for Categories {
    fn default() -> Self {
        Self::ALL
    }
}

impl BitOr for Categories {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self {
            general: self.general || rhs.general,
            anime: self.anime || rhs.anime,
            people: self.people || rhs.people,
        }
    }
}

/// Allowed source categories (presets or an arbitrary 3-bit [`Categories`] bitmask).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    /// All recognized categories (`111`).
    #[default]
    All,
    /// General only (`100`).
    General,
    /// Anime only (`010`).
    Anime,
    /// People only (`001`).
    People,
    /// Arbitrary independent 3-bit combination (`General` | `Anime` | `People`).
    Mask(Categories),
}

impl Category {
    /// Convert to an explicit 3-bit [`Categories`] bitmask.
    pub const fn to_categories(self) -> Categories {
        match self {
            Self::All => Categories::ALL,
            Self::General => Categories::GENERAL,
            Self::Anime => Categories::ANIME,
            Self::People => Categories::PEOPLE,
            Self::Mask(m) => m,
        }
    }

    /// Wallhaven `categories=` query string value.
    pub const fn mask(self) -> &'static str {
        self.to_categories().mask()
    }
}

impl From<Category> for Categories {
    fn from(value: Category) -> Self {
        value.to_categories()
    }
}

impl From<Categories> for Category {
    fn from(mask: Categories) -> Self {
        match mask {
            Categories::ALL => Self::All,
            Categories::GENERAL => Self::General,
            Categories::ANIME => Self::Anime,
            Categories::PEOPLE => Self::People,
            other => Self::Mask(other),
        }
    }
}

/// Time window for `Sorting::Toplist` (`topRange` query parameter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TopRange {
    /// Last 1 day (`1d`).
    Day1,
    /// Last 3 days (`3d`).
    Day3,
    /// Last 1 week (`1w`).
    Week1,
    /// Last 1 month (`1M`, default).
    #[default]
    Month1,
    /// Last 3 months (`3M`).
    Month3,
    /// Last 6 months (`6M`).
    Month6,
    /// Last 1 year (`1y`).
    Year1,
}

impl TopRange {
    /// Official Wallhaven `topRange` parameter value.
    pub const fn param(self) -> &'static str {
        match self {
            Self::Day1 => "1d",
            Self::Day3 => "3d",
            Self::Week1 => "1w",
            Self::Month1 => "1M",
            Self::Month3 => "3M",
            Self::Month6 => "6M",
            Self::Year1 => "1y",
        }
    }

    /// Parse a Wallhaven `topRange` value (`1d`, `3d`, `1w`, `1M`, `3M`, `6M`, `1y`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "1d" => Some(Self::Day1),
            "3d" => Some(Self::Day3),
            "1w" => Some(Self::Week1),
            "1M" | "1m" => Some(Self::Month1),
            "3M" | "3m" => Some(Self::Month3),
            "6M" | "6m" => Some(Self::Month6),
            "1y" | "1Y" => Some(Self::Year1),
            _ => None,
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Self::Day1 => 0,
            Self::Day3 => 1,
            Self::Week1 => 2,
            Self::Month1 => 3,
            Self::Month3 => 4,
            Self::Month6 => 5,
            Self::Year1 => 6,
        }
    }

    const fn from_u8(code: u8) -> Self {
        match code {
            0 => Self::Day1,
            1 => Self::Day3,
            2 => Self::Week1,
            3 => Self::Month1,
            4 => Self::Month3,
            5 => Self::Month6,
            6 => Self::Year1,
            _ => Self::Month1,
        }
    }
}

/// Content purity filter (`SFW` default; `Sketchy` optional; `NSFW` requires personal API key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purity {
    /// SFW only (`100`).
    #[default]
    Safe,
    /// SFW and sketchy (`110`, allowed without API key on Wallhaven v1).
    IncludeSketchy,
    /// SFW, sketchy and NSFW (`111`, strictly requires a non-empty personal API key).
    IncludeNsfw,
    /// NSFW only (`001`, strictly requires a non-empty personal API key).
    OnlyNsfw,
}

impl Purity {
    /// Wallhaven `purity=` 3-character binary mask.
    pub const fn mask(self) -> &'static str {
        match self {
            Self::Safe => "100",
            Self::IncludeSketchy => "110",
            Self::IncludeNsfw => "111",
            Self::OnlyNsfw => "001",
        }
    }

    /// True when this purity level requires a non-empty personal Wallhaven API key.
    pub const fn requires_api_key(self) -> bool {
        matches!(self, Self::IncludeNsfw | Self::OnlyNsfw)
    }

    /// Downgrade NSFW purity to `Safe` when unauthenticated; keep `Safe`/`IncludeSketchy`.
    pub const fn clamp_for_auth(self, authenticated: bool) -> Self {
        if self.requires_api_key() && !authenticated {
            Self::Safe
        } else {
            self
        }
    }
}

impl From<Purity> for ContentPurity {
    fn from(value: Purity) -> Self {
        match value {
            Purity::Safe => Self::Sfw,
            Purity::IncludeSketchy => Self::Sketchy,
            Purity::IncludeNsfw | Purity::OnlyNsfw => Self::Nsfw,
        }
    }
}

impl From<ContentPurity> for Purity {
    fn from(value: ContentPurity) -> Self {
        match value {
            ContentPurity::Sfw => Self::Safe,
            ContentPurity::Sketchy => Self::IncludeSketchy,
            ContentPurity::Nsfw => Self::IncludeNsfw,
        }
    }
}

/// Server-side ordering of candidates (all 7 official Wallhaven v1 sorting modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sorting {
    /// Recently added (`date_added`, also accessible as `Sorting::Latest` / `Sorting::Newest`).
    #[default]
    DateAdded,
    /// Wallhaven relevance (`relevance`).
    Relevance,
    /// Most views (`views`).
    Views,
    /// Most favorites (`favorites`).
    Favorites,
    /// Top list (`toplist`, windowed by [`TopRange`]).
    Toplist,
    /// Hot / trending (`hot`).
    Hot,
    /// Random order (`random`, paginated via server `seed`).
    Random,
}

impl Sorting {
    /// Backward-compatible alias for [`Sorting::DateAdded`].
    #[allow(non_upper_case_globals)]
    pub const Newest: Self = Self::DateAdded;
    /// Ergonomic alias for [`Sorting::DateAdded`] ("Latest").
    #[allow(non_upper_case_globals)]
    pub const Latest: Self = Self::DateAdded;

    /// Official Wallhaven `sorting=` parameter value.
    pub const fn param(self) -> &'static str {
        match self {
            Self::DateAdded => "date_added",
            Self::Relevance => "relevance",
            Self::Views => "views",
            Self::Favorites => "favorites",
            Self::Toplist => "toplist",
            Self::Hot => "hot",
            Self::Random => "random",
        }
    }

    /// Parse a sorting string (`toplist`, `hot`, `latest`, `date_added`, `views`, `favorites`,
    /// `random`, `relevance`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "date_added" | "latest" | "newest" => Some(Self::DateAdded),
            "relevance" => Some(Self::Relevance),
            "views" => Some(Self::Views),
            "favorites" | "favs" => Some(Self::Favorites),
            "toplist" | "top" => Some(Self::Toplist),
            "hot" => Some(Self::Hot),
            "random" => Some(Self::Random),
            _ => None,
        }
    }
}

/// Pagination and random-seed metadata parsed from Wallhaven `meta`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMeta {
    /// 1-based current page number.
    pub current_page: u32,
    /// 1-based last available page (`0` when empty/unknown).
    pub last_page: u32,
    /// Total matching wallpapers reported by Wallhaven.
    pub total: u64,
    /// Server-issued seed for deterministic `sorting=random` pagination.
    pub seed: Option<String>,
}

/// One page of a typed Wallhaven query. No credentials in this value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    /// Required local constraints and tags.
    pub query: Query,
    /// Source category restriction.
    pub category: Category,
    /// Explicit purity preference.
    pub purity: Purity,
    /// Display order.
    pub sorting: Sorting,
    /// One-based page, clamped to at least one.
    pub page: u16,
}

impl Search {
    /// Default to public SFW results.
    pub fn new(text: &str, page: u16) -> Self {
        let mut query = Query::parse(text);
        if marker_rating(text).is_none() {
            query.conflict = true;
        }
        Self {
            query,
            page: page.max(1),
            ..Self::default()
        }
    }

    /// Opt-in strict `/w/{id}` tag proof (default OFF: direct 1-request search).
    pub fn with_exact_tags(mut self, on: bool) -> Self {
        self.query.set_exact_tags(on);
        self
    }

    /// Builder helper: enable/disable strict tag proof in place.
    pub fn set_exact_tags(&mut self, on: bool) {
        self.query.set_exact_tags(on);
    }

    /// Builder: set `topRange` window for `Sorting::Toplist`.
    pub fn with_top_range(mut self, range: TopRange) -> Self {
        self.set_top_range(range);
        self
    }

    /// Set `topRange` window for `Sorting::Toplist`.
    pub fn set_top_range(&mut self, range: TopRange) {
        self.query.wh_opts.top_range = Some(range.to_u8());
    }

    /// Effective `topRange` window (defaults to `TopRange::Month1` = `"1M"`).
    pub fn top_range(&self) -> TopRange {
        self.query
            .wh_opts
            .top_range
            .map(TopRange::from_u8)
            .unwrap_or_default()
    }

    /// Builder: set an independent 3-bit [`Categories`] mask (`General` | `Anime` | `People`).
    pub fn with_categories(mut self, categories: Categories) -> Self {
        self.set_categories(categories);
        self
    }

    /// Set an independent 3-bit [`Categories`] mask (`General` | `Anime` | `People`).
    pub fn set_categories(&mut self, categories: Categories) {
        self.category = Category::from(categories);
        self.query.wh_opts.categories_bits = Some(categories.bits());
    }

    /// Base categories bitmask before any `"anime"` query narrowing.
    pub fn categories(&self) -> Categories {
        self.query
            .wh_opts
            .categories_bits
            .map(Categories::from_bits)
            .unwrap_or_else(|| self.category.to_categories())
    }

    /// Builder: set an explicit minimum resolution (`atleast=WxH`).
    pub fn with_atleast(mut self, width: u32, height: u32) -> Self {
        self.set_atleast(Some((width, height)));
        self
    }

    /// Set or clear an explicit minimum resolution (`atleast=WxH`).
    pub fn set_atleast(&mut self, dims: Option<(u32, u32)>) {
        self.query.wh_opts.atleast = dims.filter(|&(w, h)| {
            (1..=crate::index::MAX_DIM).contains(&w) && (1..=crate::index::MAX_DIM).contains(&h)
        });
    }

    /// Effective minimum `(width, height)` combining explicit `atleast` and parsed `query.resolution`.
    pub fn atleast(&self) -> Option<(u32, u32)> {
        match (
            self.query.wh_opts.atleast,
            self.query.resolution.map(Resolution::dimensions),
        ) {
            (Some((w1, h1)), Some((w2, h2))) => Some((w1.max(w2), h1.max(h2))),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Builder: set Wallhaven `ratios=` filter (`"16x9"`, `"16x10"`, `"21x9"`, `"landscape"`,
    /// `"portrait"`, or comma-separated valid ratios). Invalid strings are ignored safely.
    pub fn with_ratios(mut self, ratios: &str) -> Self {
        self.set_ratios(Some(ratios));
        self
    }

    /// Set or clear Wallhaven `ratios=` filter.
    pub fn set_ratios(&mut self, ratios: Option<&str>) {
        self.query.wh_opts.ratios = ratios.and_then(sanitize_ratios);
    }

    /// Explicit `ratios=` override, if set.
    pub fn ratios(&self) -> Option<&str> {
        self.query.wh_opts.ratios.as_deref()
    }

    /// Builder: set a Wallhaven 29-color palette filter (`colors=RRGGBB`). Non-palette RGB is ignored.
    pub fn with_color(mut self, rgb: u32) -> Self {
        self.set_color(Some(rgb));
        self
    }

    /// Set or clear the Wallhaven 29-color palette filter (`colors=RRGGBB`).
    pub fn set_color(&mut self, rgb: Option<u32>) {
        self.query.color = rgb.filter(|c| PALETTE_29.contains(c));
    }

    /// Effective Wallhaven 29-color palette filter.
    pub fn color(&self) -> Option<u32> {
        self.query.color
    }

    /// Builder: attach a Wallhaven `seed` for deterministic `Sorting::Random` pagination.
    pub fn with_seed(mut self, seed: &str) -> Self {
        self.set_seed(Some(seed));
        self
    }

    /// Set or clear the `seed` parameter for `Sorting::Random`.
    pub fn set_seed(&mut self, seed: Option<&str>) {
        self.query.wh_opts.seed = seed.and_then(sanitize_seed);
    }

    /// Attached `seed` for `Sorting::Random`, if any.
    pub fn seed(&self) -> Option<&str> {
        self.query.wh_opts.seed.as_deref()
    }

    fn effective_categories(&self) -> Categories {
        let base = self.categories();
        if self.query.anime && base.anime {
            Categories::ANIME
        } else {
            base
        }
    }

    fn needs_proof(&self) -> bool {
        self.query.exact_tags()
    }

    fn sanitize_q_terms(text: &str) -> String {
        let mut kept: Vec<&str> = Vec::new();
        for tok in text.split_whitespace() {
            let (decoded, converged) = crate::url::percent_decode_fixpoint_checked(tok);
            if !converged {
                continue;
            }
            let normalized: String = decoded
                .chars()
                .filter(|&c| !super::byok::is_ignorable_obfuscation_char(c))
                .map(|c| match c {
                    '\u{FF1A}' | '\u{A789}' | '\u{2236}' => ':',
                    '\u{FF01}'..='\u{FF5E}' => {
                        char::from_u32(c as u32 - 0xFEE0).unwrap_or(c).to_ascii_lowercase()
                    }
                    other => other.to_ascii_lowercase(),
                })
                .collect();
            let stripped = normalized.trim_start_matches(['+', '-', '~']);
            if let Some((key, _)) = stripped.split_once(':') {
                if matches!(key, "rating" | "purity" | "score" | "order") {
                    continue;
                }
            }
            if marker_rating(tok).is_none() {
                continue;
            }
            kept.push(tok);
        }
        kept.join(" ")
    }

    /// Natural query text sent to Wallhaven `q=`. Uses the RU->EN translated natural query when
    /// available, otherwise reconstructs all query terms (never a single anchor word).
    fn q_text(&self) -> String {
        if self.query.exact_tags() {
            let mut parts: Vec<String> = Vec::new();
            for term in self.query.terms() {
                if marker_rating(&term.name).is_none() {
                    continue;
                }
                match term.tag_id {
                    Some(id) => parts.push(format!("id:{id}")),
                    None => parts.push(term.name.clone()),
                }
            }
            parts.sort();
            return Self::sanitize_q_terms(&parts.join(" "));
        }
        if !self.query.wallhaven_query().is_empty() {
            return Self::sanitize_q_terms(self.query.wallhaven_query());
        }
        let mut parts: Vec<String> = Vec::new();
        for term in self.query.terms() {
            if marker_rating(&term.name).is_none() {
                continue;
            }
            parts.push(term.name.clone());
        }
        parts.sort();
        Self::sanitize_q_terms(&parts.join(" "))
    }

    fn ratios_param(&self) -> Option<&str> {
        if let Some(explicit) = self.query.wh_opts.ratios.as_deref() {
            return Some(explicit);
        }
        self.query.aspect.map(|aspect| match aspect {
            Aspect::Wide => "16x9",
            Aspect::Tall => "16x10",
            Aspect::Ultrawide => "21x9",
        })
    }

    /// Build a public URL. Natural multi-word queries are passed directly to `q=`.
    /// Never contains an API key (credentials are sent via `X-API-Key` header only).
    pub fn url(&self) -> String {
        let q = encode_query(&self.q_text());
        let mut url = format!(
            "{API}/search?q={q}&categories={}&purity={}&sorting={}&page={}",
            self.effective_categories().mask(),
            self.purity.mask(),
            self.sorting.param(),
            self.page.max(1)
        );
        if self.sorting == Sorting::Toplist {
            url.push_str(&format!("&topRange={}", self.top_range().param()));
        }
        if let Some((w, h)) = self.atleast() {
            url.push_str(&format!("&atleast={w}x{h}"));
        }
        if let Some(ratios) = self.ratios_param() {
            url.push_str(&format!("&ratios={ratios}"));
        }
        if let Some(rgb) = self.query.color {
            url.push_str(&format!("&colors={rgb:06x}"));
        }
        if self.sorting == Sorting::Random {
            if let Some(seed) = self.seed() {
                url.push_str(&format!("&seed={}", encode_query(seed)));
            }
        }
        url
    }

    /// Single source of truth: can this query be served by Wallhaven at all?
    /// Note: `"dark"` / `"light"` are allowed and passed to Wallhaven via `q=`.
    fn possible(&self) -> bool {
        let cats = self.effective_categories();
        let has_forbidden_term = self
            .query
            .terms()
            .iter()
            .any(|t| marker_rating(&t.name).is_none())
            || marker_rating(self.query.wallhaven_query()).is_none();
        !self.query.conflict
            && !has_forbidden_term
            && !cats.is_empty()
            && self.query.kind.is_none_or(|k| k == Kind::Image)
            && (!self.query.anime || cats.anime)
    }

    fn parse(&self, body: &[u8]) -> Result<(Vec<Candidate>, PageMeta), CatalogError> {
        let root = json::parse(body)?;
        let data = root
            .get("data")
            .and_then(Value::as_array)
            .filter(|d| d.len() <= MAX_PAGE_ROWS)
            .ok_or_else(|| invalid("invalid search page"))?;
        let meta_obj = root.get("meta");
        // Pinned tag anchors (opt-in exact_tags mode) must verify `meta.query` even on empty pages.
        if self.needs_proof() {
            if let Some(term) = self.query.terms().iter().find(|t| t.tag_id.is_some()) {
                let query = meta_obj.and_then(|v| v.get("query"));
                if query.and_then(|v| id_number(v, "id")) != term.tag_id
                    || !query
                        .and_then(|v| v.str_field("tag"))
                        .is_some_and(|tag| term.matches(tag))
                {
                    return Err(invalid("unverified tag anchor"));
                }
            }
        }
        let mut items: Vec<Candidate> = Vec::new();
        for row in data {
            if self.needs_proof() && row.get("tags").is_some() && !self.tags_match(row) {
                continue;
            }
            if let Some(card) = self.card(row) {
                if !items.iter().any(|other| other.item.id == card.item.id) {
                    items.push(card);
                }
            }
        }
        let fallback_page = u32::from(self.page.max(1));
        let current_page = meta_obj
            .and_then(|m| meta_u32(m, "current_page"))
            .unwrap_or(fallback_page);
        let last_page = meta_obj
            .and_then(|m| meta_u32(m, "last_page"))
            .unwrap_or(if items.is_empty() { 0 } else { current_page });
        let total = meta_obj
            .and_then(|m| meta_u64(m, "total"))
            .unwrap_or(items.len() as u64);
        let seed = meta_obj
            .and_then(|m| m.str_field("seed"))
            .and_then(sanitize_seed)
            .or_else(|| self.seed().map(str::to_owned));
        let meta = PageMeta {
            current_page,
            last_page,
            total,
            seed,
        };
        Ok((items, meta))
    }

    fn card(&self, row: &Value) -> Option<Candidate> {
        let id = row.str_field("id")?;
        if !(1..=16).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return None;
        }
        let category_name = match row.str_field("category")? {
            "general" => "general",
            "anime" => "anime",
            "people" => "people",
            _ => return None,
        };
        let rating = match row.str_field("purity")? {
            "sfw" => ContentRating::Sfw,
            "sketchy" => ContentRating::Sketchy,
            "nsfw" => ContentRating::Nsfw,
            _ => return None,
        };
        if !self.effective_categories().allows_name(category_name)
            || !ContentPurity::from(self.purity).allows(rating)
            || (self.purity == Purity::OnlyNsfw && rating != ContentRating::Nsfw)
        {
            return None;
        }
        let width = id_number(row, "dimension_x")?;
        let height = id_number(row, "dimension_y")?;
        if !(1..=crate::index::MAX_DIM).contains(&width)
            || !(1..=crate::index::MAX_DIM).contains(&height)
        {
            return None;
        }
        if let Some((min_w, min_h)) = self.atleast() {
            if width < min_w || height < min_h {
                return None;
            }
        }
        let mut colors = Vec::new();
        if let Some(palette) = row.get("colors").and_then(Value::as_array) {
            for color in palette.iter().take(16) {
                if let Some(hex) = color
                    .as_str()
                    .and_then(|s| s.strip_prefix('#'))
                    .filter(|h| h.len() == 6)
                {
                    if let Ok(rgb) = u32::from_str_radix(hex, 16) {
                        colors.push(rgb);
                    }
                }
            }
        }
        let metadata = SearchItem {
            width,
            height,
            kind: Kind::Image,
            category: Some(category_name),
            colors: &colors,
            luma: None,
            tags: &[],
        };
        if !self.query.wallhaven_filters(&metadata) {
            return None;
        }
        let master = row
            .str_field("path")
            .filter(|u| is_allowed_host(u, &["w.wallhaven.cc"]))?;
        let thumb = row
            .get("thumbs")
            .and_then(|v| v.str_field("large").or_else(|| v.str_field("original")))
            .filter(|u| is_allowed_host(u, &["th.wallhaven.cc"]))
            .unwrap_or(master);
        let mut tags = Vec::new();
        let purity_limit = ContentPurity::from(self.purity);
        if let Some(arr) = row.get("tags").and_then(Value::as_array) {
            // Fail closed if a row carries an abnormally huge tag array (>512) instead of
            // truncating and skipping purity/ban checks on tail tags.
            if arr.len() > 512 {
                return None;
            }
            for tag in arr {
                if let Some(raw_name) = tag.str_field("name").filter(|n| n.len() <= 256) {
                    let clean = strip_html(raw_name);
                    let tag_rating = marker_rating(&clean)?;
                    if !purity_limit.allows(tag_rating) {
                        return None;
                    }
                    if tags.len() < 64 && !clean.is_empty() {
                        tags.push(clean);
                    }
                }
            }
        }
        Some(Candidate {
            item: ByokItem {
                rating,
                id: format!("wallhaven-{id}"),
                title: format!("Wallhaven {id}"),
                width,
                height,
                master_url: master.into(),
                thumb_url: thumb.into(),
                page_url: format!("https://wallhaven.cc/w/{id}"),
                source: WALLHAVEN_SOURCE.into(),
                license: WALLHAVEN_LICENSE.into(),
                attribution: "Wallhaven community upload (unverified, opt-in)".into(),
                origin: Origin::OptInWallhaven,
            },
            category: category_name.to_string(),
            tags,
            colors,
        })
    }

    fn proof(&self, item: &ByokItem, body: &[u8]) -> Result<Option<Vec<String>>, CatalogError> {
        let root = json::parse(body)?;
        let detail = root.get("data").ok_or_else(|| invalid("missing detail"))?;
        let Some(card) = self.card(detail) else {
            return Ok(None);
        };
        if card.item != *item {
            return Ok(None);
        }
        if !self.tags_match(detail) {
            return Ok(None);
        }
        Ok(Some(card.tags))
    }

    fn tags_match(&self, detail: &Value) -> bool {
        let Some(tags) = detail
            .get("tags")
            .and_then(Value::as_array)
            .filter(|tags| tags.len() <= 512)
        else {
            return false;
        };
        self.query.terms().iter().all(|term| {
            tags.iter().any(|tag| {
                term.tag_id
                    .is_none_or(|id| id_number(tag, "id") == Some(id))
                    && tag
                        .str_field("name")
                        .is_some_and(|name| name.len() <= 256 && term.matches(name))
            })
        })
    }
}

/// Verified Wallhaven card carrying real server metadata (never synthesized from the query).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallhavenCard {
    /// Verified item, including the server-reported rating in `item.rating`.
    pub item: ByokItem,
    /// Server-reported category (`general` / `anime` / `people`).
    pub category: String,
    /// Server-reported tag names (populated from `/w/{id}` in opt-in exact_tags mode).
    pub tags: Vec<String>,
    /// Server-reported color palette.
    pub colors: Vec<u32>,
}

struct Candidate {
    item: ByokItem,
    category: String,
    tags: Vec<String>,
    colors: Vec<u32>,
}

fn id_number(value: &Value, key: &str) -> Option<u32> {
    u32::try_from(value.get(key)?.as_u64()?).ok()
}

fn meta_u64(value: &Value, key: &str) -> Option<u64> {
    let field = value.get(key)?;
    field
        .as_u64()
        .or_else(|| field.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn meta_u32(value: &Value, key: &str) -> Option<u32> {
    u32::try_from(meta_u64(value, key)?).ok()
}

fn sanitize_seed(raw: &str) -> Option<String> {
    let s = raw.trim();
    if (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Some(s.to_string())
    } else {
        None
    }
}

fn sanitize_ratios(raw: &str) -> Option<String> {
    let mut tokens: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let tok = part.trim().to_ascii_lowercase();
        if tok.is_empty() {
            continue;
        }
        if tok == "landscape" || tok == "portrait" {
            tokens.push(tok);
            continue;
        }
        let normalized = tok.replace(':', "x");
        let (lhs, rhs) = normalized.split_once('x')?;
        if lhs.is_empty()
            || rhs.is_empty()
            || lhs.len() > 3
            || rhs.len() > 3
            || !lhs.bytes().all(|b| b.is_ascii_digit())
            || !rhs.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let a: u32 = lhs.parse().ok()?;
        let b: u32 = rhs.parse().ok()?;
        if a == 0 || b == 0 {
            return None;
        }
        tokens.push(format!("{a}x{b}"));
        if tokens.len() > 16 {
            return None;
        }
    }
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(","))
    }
}

fn validate_api_key(key: Option<&str>) -> Result<Option<String>, CatalogError> {
    match key {
        None => Ok(None),
        Some(s) => {
            if s.is_empty()
                || s.len() > 128
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err(invalid("invalid API key format"));
            }
            Ok(Some(s.to_owned()))
        }
    }
}

fn invalid(message: &str) -> CatalogError {
    CatalogError::Invalid(format!("Wallhaven: {message}"))
}
fn failure(message: &str) -> CatalogError {
    CatalogError::Fetch(format!("Wallhaven: {message}"))
}

fn redact_secret_ci(haystack: &str, secret: &str) -> String {
    if secret.is_empty() {
        return haystack.to_string();
    }
    if !secret.is_ascii() {
        return haystack.replace(secret, "[REDACTED]");
    }
    let h_bytes = haystack.as_bytes();
    let s_bytes = secret.as_bytes();
    if s_bytes.len() > h_bytes.len() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < h_bytes.len() {
        if i + s_bytes.len() <= h_bytes.len()
            && h_bytes[i..i + s_bytes.len()].eq_ignore_ascii_case(s_bytes)
        {
            out.push_str("[REDACTED]");
            i += s_bytes.len();
        } else if let Some(ch) = haystack[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn sanitize_transport_error(err: CatalogError, key: Option<&str>) -> CatalogError {
    let mut detail = crate::url::redact_urls_in_text(&err.to_string());
    if let Some(secret) = key.filter(|s| !s.is_empty()) {
        detail = redact_secret_ci(&detail, secret);
        let encoded = encode_query(secret);
        if encoded != secret {
            detail = redact_secret_ci(&detail, &encoded);
        }
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("x-api-key")
        || lower.contains("authorization")
        || lower.contains("cookie:")
        || lower.contains("set-cookie:")
        || detail.contains('\r')
        || detail.contains('\n')
    {
        let mut clean = String::with_capacity(detail.len());
        for line in detail.lines() {
            let ll = line.to_ascii_lowercase();
            let piece = if ll.contains("x-api-key")
                || ll.contains("authorization")
                || ll.contains("cookie:")
                || ll.contains("set-cookie:")
            {
                "[redacted header]"
            } else {
                line.trim()
            };
            if !piece.is_empty() {
                if !clean.is_empty() {
                    clean.push_str("; ");
                }
                clean.push_str(piece);
            }
        }
        detail = clean;
    }
    if detail.len() > 240 {
        let mut end = 240;
        while end > 0 && !detail.is_char_boundary(end) {
            end -= 1;
        }
        detail.truncate(end);
        detail.push_str("...");
    }
    if detail.is_empty() {
        failure("transport failed")
    } else {
        failure(&format!("transport failed: {detail}"))
    }
}

/// A host adapter must never follow redirects or log headers. The optional delay
/// is Retry-After converted to a duration by the native transport.
pub trait Transport {
    /// Perform one bounded GET without automatic retries.
    fn get(
        &mut self,
        request: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError>;
}

struct Legacy<'a>(&'a mut dyn HttpFetcher);
impl Transport for Legacy<'_> {
    fn get(
        &mut self,
        request: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        self.0.fetch(request).map(|r| (r, None))
    }
}

#[derive(Default)]
struct Limit {
    starts: VecDeque<Instant>,
    cooldown: Option<(Instant, Duration)>,
}

impl Limit {
    fn reserve(&mut self, now: Instant) -> Result<Duration, CatalogError> {
        if self
            .cooldown
            .is_some_and(|(start, delay)| now.duration_since(start) < delay)
        {
            return Err(failure("HTTP 429 cooldown"));
        }
        self.cooldown = None;
        while self
            .starts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= MINUTE)
        {
            self.starts.pop_front();
        }
        let mut wait = self
            .starts
            .back()
            .map(|t| SPACING.saturating_sub(now.duration_since(*t)))
            .unwrap_or_default();
        if self.starts.len() >= 45 {
            wait = wait.max(MINUTE.saturating_sub(now.duration_since(self.starts[0])));
        }
        if wait.is_zero() {
            self.starts.push_back(now);
        }
        Ok(wait)
    }
}

// One worker at a time across all clients and all three endpoints. A 429
// therefore takes effect before another request can leave the process.
static LIMIT: Mutex<Limit> = Mutex::new(Limit {
    starts: VecDeque::new(),
    cooldown: None,
});

/// Lock the process-wide rate limiter, recovering cleanly from poison instead of bricking Wallhaven.
fn lock_limit() -> std::sync::MutexGuard<'static, Limit> {
    LIMIT.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sleep up to `total` in short slices, checking `job` cancellation between slices.
fn cancellable_sleep(total: Duration, job: Option<&Job>) -> Result<(), CatalogError> {
    let mut left = total;
    while !left.is_zero() {
        if let Some(j) = job {
            j.check()?;
        }
        let slice = left.min(SLEEP_SLICE);
        std::thread::sleep(slice);
        left = left.saturating_sub(slice);
    }
    if let Some(j) = job {
        j.check()?;
    }
    Ok(())
}

/// UI-side cancellation handle. Call on edits, source disable and window close.
#[derive(Default, Clone)]
pub struct Edits(Arc<AtomicU64>);

impl Edits {
    /// Invalidate outstanding pages and jobs.
    pub fn cancel(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    /// Issue a replacement job after an edit. Send it to the worker immediately.
    pub fn schedule(&self, search: Search) -> Job {
        let version = self.0.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        Job {
            search,
            edits: self.clone(),
            version,
            ready: Instant::now() + DEBOUNCE,
        }
    }

    /// Issue an immediate job without the 350 ms input debounce (used for scroll pagination).
    pub fn schedule_immediate(&self, search: Search) -> Job {
        let version = self.0.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        Job {
            search,
            edits: self.clone(),
            version,
            ready: Instant::now(),
        }
    }
}

/// A cancellable search generation.
pub struct Job {
    search: Search,
    edits: Edits,
    version: u64,
    ready: Instant,
}

impl Job {
    fn check(&self) -> Result<(), CatalogError> {
        if self.edits.0.load(Ordering::SeqCst) == self.version {
            Ok(())
        } else {
            Err(CatalogError::Cancelled)
        }
    }
}

/// Opaque candidates. Obtain displayable items only with Client::verify.
pub struct Page {
    job: Job,
    items: Vec<Candidate>,
    meta: PageMeta,
    owner: Arc<()>,
}

impl Page {
    /// Number of candidate positions available for progressive verification.
    pub fn len(&self) -> usize {
        self.items.len()
    }
    /// True if no candidates survived the metadata checks.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Pagination metadata (`current_page`, `last_page`, `total`, `seed`) parsed from `meta`.
    pub fn meta(&self) -> &PageMeta {
        &self.meta
    }
    /// True when more pages exist on Wallhaven (`current_page < last_page`).
    pub fn has_next(&self) -> bool {
        self.meta.current_page > 0 && self.meta.current_page < self.meta.last_page
    }
}

struct Cached {
    url: String,
    expires: Instant,
    body: Arc<[u8]>,
}

/// Create once per opt-in session and discard on sign-out or source disable.
/// All network operations are synchronous and belong on a background worker.
pub struct Client {
    key: Option<String>,
    owner: Arc<()>,
    cache: VecDeque<Cached>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("authenticated", &self.key.is_some())
            .field("key", &self.key.as_ref().map(|_| "[REDACTED]"))
            .field("cached_pages", &self.cache.len())
            .finish()
    }
}

impl Client {
    /// Refuse a disabled source before constructing any request.
    pub fn new(enabled: bool, key: Option<&str>) -> Result<Self, CatalogError> {
        if !enabled {
            return Err(CatalogError::License("Wallhaven is off by default: explicit opt-in to Unverified Community Source required".into()));
        }
        let key = validate_api_key(key)?;
        Ok(Self {
            key,
            cache: VecDeque::new(),
            owner: Arc::new(()),
        })
    }

    /// Construct from an owned optional personal API key, treating empty/whitespace strings as
    /// unauthenticated (`None`).
    pub fn with_api_key(enabled: bool, api_key: Option<String>) -> Result<Self, CatalogError> {
        let trimmed = api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        Self::new(enabled, trimmed)
    }

    /// Update or clear the personal API key in place. Clears cached responses and invalidates
    /// prior [`Page`] sessions when credentials change.
    pub fn set_api_key(&mut self, api_key: Option<&str>) -> Result<(), CatalogError> {
        let normalized = api_key.map(str::trim).filter(|s| !s.is_empty());
        let next = validate_api_key(normalized)?;
        if self.key != next {
            self.key = next;
            self.cache.clear();
            self.owner = Arc::new(());
        }
        Ok(())
    }

    /// False after a 401 or when no personal API key is configured.
    pub fn authenticated(&self) -> bool {
        self.key.is_some()
    }

    fn request(
        &mut self,
        transport: &mut dyn Transport,
        url: &str,
        job: Option<&Job>,
    ) -> Result<Arc<[u8]>, CatalogError> {
        if let Some(j) = job {
            j.check()?;
        }
        if !url.starts_with("https://wallhaven.cc/api/v1/")
            || !is_allowed_host(url, &["wallhaven.cc"])
        {
            return Err(CatalogError::Url("invalid Wallhaven API endpoint".into()));
        }
        if job.is_some_and(|j| j.search.purity.requires_api_key()) && !self.authenticated() {
            return Err(invalid("NSFW purity requires a personal Wallhaven API key"));
        }
        self.cache.retain(|entry| entry.expires > Instant::now());
        if let Some(entry) = self.cache.iter().find(|e| e.url == url) {
            return Ok(entry.body.clone());
        }
        let mut req = FetchRequest::get(url, CAP);
        if let Some(key) = &self.key {
            req = req.with_header("X-API-Key", key);
        }
        // Reserve a rate-limit slot and release the mutex BEFORE blocking network I/O.
        loop {
            let delay = {
                let mut gate = lock_limit();
                if let Some(j) = job {
                    j.check()?;
                }
                gate.reserve(Instant::now())?
            };
            if delay.is_zero() {
                break;
            }
            cancellable_sleep(delay, job)?;
        }
        if let Some(j) = job {
            j.check()?;
        }
        let (response, retry) = transport
            .get(&req)
            .map_err(|e| match e {
                CatalogError::Cancelled => CatalogError::Cancelled,
                other => sanitize_transport_error(other, self.key.as_deref()),
            })?;
        match response.status {
            401 => {
                self.key = None;
                self.cache.clear();
                self.owner = Arc::new(());
                return Err(failure("HTTP 401"));
            }
            429 => {
                let mut gate = lock_limit();
                gate.cooldown = Some((
                    Instant::now(),
                    retry
                        .unwrap_or(MINUTE)
                        .clamp(SPACING, Duration::from_secs(3600)),
                ));
                return Err(failure("HTTP 429"));
            }
            200 => {}
            status => return Err(failure(&format!("HTTP {status}"))),
        }
        if let Some(j) = job {
            j.check()?;
        }
        if !response.final_url.is_empty() && response.final_url != url {
            return Err(failure("redirect rejected"));
        }
        if response.body.len() as u64 > CAP {
            return Err(CatalogError::SizeCap {
                cap: CAP,
                got: response.body.len() as u64,
            });
        }
        // Validate JSON before caching so invalid HTTP 200 bodies never poison the session cache.
        if json::parse(&response.body).is_err() {
            return Err(invalid("invalid JSON response"));
        }
        let body: Arc<[u8]> = response.body.into();
        let ttl = if url.starts_with("https://wallhaven.cc/api/v1/search?") {
            900
        } else {
            86400
        };
        self.cache.push_back(Cached {
            url: url.into(),
            expires: Instant::now() + Duration::from_secs(ttl),
            body: body.clone(),
        });
        while self.cache.len() > 128
            || self.cache.iter().map(|e| e.body.len()).sum::<usize>() > 2 * 1024 * 1024
        {
            self.cache.pop_front();
        }
        Ok(body)
    }

    /// Verify a numeric tag against the tag endpoint using the same quota.
    pub fn tag(&mut self, transport: &mut dyn Transport, id: u32) -> Result<String, CatalogError> {
        let body = self.request(transport, &format!("{API}/tag/{id}"), None)?;
        let root = json::parse(&body)?;
        root.get("data")
            .filter(|row| id_number(row, "id") == Some(id))
            .and_then(|row| row.str_field("name"))
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .map(str::to_owned)
            .ok_or_else(|| invalid("invalid tag"))
    }

    /// Fetch candidate metadata after the edit debounce.
    pub fn page(&mut self, transport: &mut dyn Transport, job: Job) -> Result<Page, CatalogError> {
        job.check()?;
        cancellable_sleep(job.ready.saturating_duration_since(Instant::now()), Some(&job))?;
        job.check()?;
        let (items, meta) = if job.search.possible() {
            let body = self.request(transport, &job.search.url(), Some(&job))?;
            job.search.parse(&body)?
        } else {
            (Vec::new(), PageMeta::default())
        };
        job.check()?;
        Ok(Page {
            job,
            items,
            meta,
            owner: self.owner.clone(),
        })
    }

    /// Verify a visible position. Default mode performs ZERO `/w/{id}` calls; opt-in
    /// `exact_tags` mode fetches `/w/{id}` and requires a matching tag proof.
    pub fn verify(
        &mut self,
        transport: &mut dyn Transport,
        page: &Page,
        index: usize,
    ) -> Result<Option<ByokItem>, CatalogError> {
        Ok(self.verify_card(transport, page, index)?.map(|card| card.item))
    }

    /// Verify a visible position and return real server metadata (category, tags, colors).
    pub fn verify_card(
        &mut self,
        transport: &mut dyn Transport,
        page: &Page,
        index: usize,
    ) -> Result<Option<WallhavenCard>, CatalogError> {
        page.job.check()?;
        if !Arc::ptr_eq(&self.owner, &page.owner) {
            return Err(invalid("expired session"));
        }
        let candidate = page
            .items
            .get(index)
            .ok_or_else(|| invalid("invalid candidate position"))?;
        let search = &page.job.search;
        let mut tags = candidate.tags.clone();
        if search.needs_proof() {
            let url = format!(
                "{API}/w/{}",
                candidate.item.id.trim_start_matches("wallhaven-")
            );
            let body = self.request(transport, &url, Some(&page.job))?;
            match search.proof(&candidate.item, &body)? {
                Some(verified_tags) => tags = verified_tags,
                None => return Ok(None),
            }
        }
        page.job.check()?;
        Ok(Some(WallhavenCard {
            item: candidate.item.clone(),
            category: candidate.category.clone(),
            tags,
            colors: candidate.colors.clone(),
        }))
    }

    /// Blocking convenience for explicit searches outside the UI.
    pub fn search(
        &mut self,
        transport: &mut dyn Transport,
        search: Search,
    ) -> Result<SearchOutcome<ByokItem>, CatalogError> {
        let job = Job {
            search,
            edits: Edits::default(),
            version: 0,
            ready: Instant::now(),
        };
        let page = self.page(transport, job)?;
        let mut items = Vec::new();
        for index in 0..page.len() {
            match self.verify(transport, &page, index) {
                Ok(Some(item)) => items.push(item),
                Ok(None) => {}
                Err(e) if skip_detail_error(&e) => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(SearchOutcome::from_verified(items, true))
    }
}

fn skip_detail_error(err: &CatalogError) -> bool {
    match err {
        CatalogError::Fetch(msg) => msg.contains("HTTP 404") || msg.contains("HTTP 410"),
        _ => false,
    }
}

pub(super) fn legacy_query(text: &str, page: u16) -> Search {
    let mut search = Search::new(text, page);
    search.query.resolution = Some(Resolution::FourK);
    search.query.aspect.get_or_insert(Aspect::Wide);
    if !search.query.anime && search.query.terms().iter().all(|t| !t.entity) {
        search.category = Category::General;
    }
    search
}

pub(super) fn parse_legacy(body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
    legacy_query("", 1)
        .parse(body)
        .map(|(cards, _meta)| cards.into_iter().map(|c| c.item).collect())
}

pub(super) fn legacy_search(
    fetcher: &mut dyn HttpFetcher,
    enabled: bool,
    text: &str,
    page: u16,
    key: Option<&str>,
) -> Result<Vec<ByokItem>, CatalogError> {
    let mut client = Client::new(enabled, key)?;
    match client.search(&mut Legacy(fetcher), legacy_query(text, page))? {
        SearchOutcome::Matches(items) => Ok(items),
        SearchOutcome::NoExactMatches { .. } => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::wallhaven_translate;
    const CARD: &str = r##"{"id":"abc123","category":"anime","purity":"sfw","dimension_x":2560,"dimension_y":1600,"colors":["#0066cc"],"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg"}"##;

    #[test]
    fn spacing_rolling_window_and_retry_deadlines() {
        let mut limit = Limit::default();
        let now = Instant::now();
        assert_eq!(limit.reserve(now).unwrap(), Duration::ZERO);
        assert_eq!(
            limit.reserve(now + Duration::from_millis(1499)).unwrap(),
            Duration::from_millis(1)
        );
        assert_eq!(limit.reserve(now + SPACING).unwrap(), Duration::ZERO);
        limit.starts = VecDeque::from(vec![now; 45]);
        assert_eq!(limit.reserve(now + SPACING).unwrap(), MINUTE - SPACING);
        assert_eq!(limit.reserve(now + MINUTE).unwrap(), Duration::ZERO);
        limit.cooldown = Some((now, MINUTE * 2));
        assert!(limit.reserve(now + MINUTE * 2 - SPACING).is_err());
        assert_eq!(limit.reserve(now + MINUTE * 2).unwrap(), Duration::ZERO);
    }

    #[test]
    fn ru_to_en_helper_translates_and_preserves_wallhaven_syntax() {
        assert_eq!(wallhaven_translate("гоку"), "goku");
        assert_eq!(wallhaven_translate("аниме"), "anime");
        assert_eq!(wallhaven_translate("горы ночь"), "mountains night");
        assert_eq!(wallhaven_translate("горы ночь"), wallhaven_translate("ночь горы"));
        assert_eq!(wallhaven_translate("гоку 2k 16:9 blue"), "goku");
        assert_eq!(wallhaven_translate("+tag -bad id:123 like:abc"), "+tag -bad id:123 like:abc");
        assert_eq!(wallhaven_translate("cyberpunk city"), "city cyberpunk");
        assert_eq!(wallhaven_translate(""), "");
    }

    #[test]
    fn multi_word_queries_emit_all_terms_and_empty_query_is_toplist() {
        let s = Search::new("mountains lake", 1);
        let url = s.url();
        assert!(url.contains("mountains") && url.contains("lake"), "{url}");
        assert_eq!(s.url(), Search::new("lake mountains", 1).url());
        let mut top = Search::new("", 1);
        top.sorting = Sorting::Toplist;
        top.query.resolution = Some(Resolution::FullHd);
        let top_url = top.url();
        assert!(
            top_url.contains("q=&categories=111&purity=100&sorting=toplist&page=1&topRange=1M&atleast=1920x1080"),
            "{top_url}"
        );
    }

    #[test]
    fn metadata_must_prove_exact_id_and_name_only_in_opt_in_exact_tags_mode() {
        let s = Search::new("гоку", 1).with_exact_tags(true);
        for query in [
            r#"{"id":1,"tag":"Son Goku"}"#,
            r#"{"id":17286,"tag":"Goku Black"}"#,
            r#"{"id":17286}"#,
            "null",
        ] {
            let body = format!(r#"{{"meta":{{"query":{query}}},"data":[{CARD}]}}"#);
            assert!(s.parse(body.as_bytes()).is_err());
        }
        let s = Search::new("аниме", 1);
        let other = CARD.replace("anime", "general").replace("abc123", "abc456");
        let body =
            format!(r#"{{"meta":{{"query":{{"id":1,"tag":"anime"}}}},"data":[{other},{CARD}]}}"#);
        let (cards, _meta) = s.parse(body.as_bytes()).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].item.id, "wallhaven-abc123");
    }

    #[test]
    fn purity_roundtrips_and_preserves_each_card_rating() {
        for purity in [Purity::Safe, Purity::IncludeSketchy, Purity::IncludeNsfw] {
            let maximum = ContentPurity::from(purity);
            assert_eq!(Purity::from(maximum), purity);
            let mut search = Search::new("", 1);
            search.purity = purity;
            for (name, rating) in [
                ("sfw", ContentRating::Sfw),
                ("sketchy", ContentRating::Sketchy),
                ("nsfw", ContentRating::Nsfw),
            ] {
                let row = json::parse(CARD.replace("sfw", name).as_bytes()).unwrap();
                assert_eq!(
                    search.card(&row).map(|card| card.item.rating),
                    maximum.allows(rating).then_some(rating)
                );
            }
        }
    }

    #[test]
    fn untrusted_card_rechecks_dimensions_category_purity_palette_and_hosts() {
        let s = Search::new("аниме 2к 16:10 blue", 1);
        assert!(s.card(&json::parse(CARD.as_bytes()).unwrap()).is_some());
        for (from, to) in [
            ("anime", "general"),
            ("category", "unknown"),
            ("purity", "missing"),
            ("sfw", "sketchy"),
            ("sfw", "nsfw"),
            ("sfw", "other"),
            ("2560", "2559"),
            ("1600", "1440"),
            ("1600", "1600.5"),
            ("2560", "4294969856"),
            ("#0066cc", "#0066cd"),
            ("abc123", "../x"),
            ("w.wallhaven.cc", "w.wallhaven.cc.evil"),
            ("w.wallhaven.cc", "cdn.pixabay.com"),
        ] {
            let card = CARD.replace(from, to);
            assert!(
                s.card(&json::parse(card.as_bytes()).unwrap()).is_none(),
                "{card}"
            );
        }
    }

    #[test]
    fn multi_tag_proof_rejects_partial_names_wrong_ids_and_swapped_cards() {
        let search = Search::new("гоку аниме", 1).with_exact_tags(true);
        let item = search.card(&json::parse(CARD.as_bytes()).unwrap()).unwrap().item;
        let detail = CARD.replace(
            "}",
            r#","tags":[{"id":17286,"name":"Son Goku"},{"id":1,"name":"anime"}]}"#,
        );
        let body = format!(r#"{{"data":{detail}}}"#);
        assert!(search.proof(&item, body.as_bytes()).unwrap().is_some());
        for (from, to) in [
            ("Son Goku", "Goku Black"),
            ("Son Goku", "Goku Jr."),
            ("Son Goku", "Dragon Ball"),
            ("17286", "999"),
            ("abc123", "def123"),
            ("tags", "missing"),
            ("sfw", "nsfw"),
            (r#""name":"anime""#, r#""name":"art""#),
        ] {
            assert!(
                search
                    .proof(&item, body.replace(from, to).as_bytes())
                    .unwrap()
                    .is_none(),
                "{to}"
            );
        }
    }

    #[test]
    fn no_authentication_on_cdn_or_lookalike_hosts() {
        let mut client = Client::new(true, Some("mock_secret")).unwrap();
        let mut f = crate::fetcher::MemoryFetcher::default();
        for url in [
            "https://w.wallhaven.cc/full/a",
            "https://th.wallhaven.cc/lg/a",
            "https://wallhaven.cc.evil/api/v1/search",
            "http://wallhaven.cc/api/v1/search",
            "https://wallhaven.cc@evil/api/v1/search",
        ] {
            assert!(matches!(
                client.request(&mut Legacy(&mut f), url, None),
                Err(CatalogError::Url(_))
            ));
        }
        assert!(f.requests.is_empty());
    }

    #[test]
    fn transport_errors_propagate_sanitized_detail_without_leaking_api_key_or_headers() {
        struct FailingTransport(&'static str);
        impl Transport for FailingTransport {
            fn get(
                &mut self,
                _: &FetchRequest,
            ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
                Err(CatalogError::Fetch(self.0.into()))
            }
        }

        let err = sanitize_transport_error(
            CatalogError::Fetch("timeout: https://wallhaven.cc/api/v1/search".into()),
            Some("wh_secret_987654"),
        )
        .to_string();
        assert!(err.contains("timeout: https://wallhaven.cc/api/v1/search"), "got: {err}");

        let leaked = sanitize_transport_error(
            CatalogError::Fetch(
                "connect failed for wh_secret_987654\r\nX-API-Key: wh_secret_987654\r\nAuthorization: Bearer abc".into(),
            ),
            Some("wh_secret_987654"),
        )
        .to_string();
        assert!(leaked.contains("connect failed"), "got: {leaked}");
        assert!(!leaked.contains("wh_secret_987654"), "secret leaked: {leaked}");
        assert!(!leaked.to_ascii_lowercase().contains("x-api-key"), "header leaked: {leaked}");
        assert!(!leaked.to_ascii_lowercase().contains("authorization"), "auth header leaked: {leaked}");

        // Case-transformed AND repeated secret copies are ALL redacted.
        let upper = sanitize_transport_error(
            CatalogError::Fetch("failed for WH_SECRET_987654".into()),
            Some("wh_secret_987654"),
        )
        .to_string();
        assert!(!upper.to_ascii_lowercase().contains("wh_secret_987654"), "got: {upper}");

        let repeated = sanitize_transport_error(
            CatalogError::Fetch(
                "retry 1 WH_SECRET_987654, retry 2 Wh_Secret_987654, retry 3 wh_secret_987654"
                    .into(),
            ),
            Some("wh_secret_987654"),
        )
        .to_string();
        assert!(
            !repeated.to_ascii_lowercase().contains("wh_secret_987654"),
            "repeated secret leaked: {repeated}"
        );
        assert_eq!(repeated.matches("[REDACTED]").count(), 3, "got: {repeated}");

        let mut client = Client::new(true, Some("wh_secret_987654")).unwrap();
        let mut t = FailingTransport("host HTTP error (-3): tls handshake failed with wh_secret_987654");
        let got = client
            .request(&mut t, "https://wallhaven.cc/api/v1/tag/1", None)
            .unwrap_err()
            .to_string();
        assert!(got.contains("tls handshake failed"), "expected detail in: {got}");
        assert!(!got.contains("wh_secret_987654"), "secret leaked in: {got}");
    }

    #[test]
    fn poisoned_rate_limiter_recovers_instead_of_bricking_wallhaven() {
        // Poison LIMIT via a panicking lock holder, then verify subsequent lock acquisition succeeds.
        let _ = std::thread::spawn(|| {
            let _guard = LIMIT.lock().unwrap();
            panic!("intentional poison");
        })
        .join();
        let mut gate = lock_limit();
        let now = Instant::now();
        gate.cooldown = None;
        gate.starts.clear();
        let delay = gate.reserve(now);
        assert!(delay.is_ok());
    }

    #[test]
    fn blocks_illegal_tags_strips_selectors_and_scrubs_tag_controls() {
        // Outgoing illegal query is rejected offline before any network call.
        for bad in ["loli", "SHOTA", "gore landscape", "scat"] {
            let mut s = Search::new(bad, 1);
            for purity in [Purity::Safe, Purity::IncludeSketchy, Purity::IncludeNsfw] {
                s.purity = purity;
                assert!(!s.possible(), "expected {bad} impossible under {purity:?}");
            }
        }

        // Selector-like tokens are stripped from outgoing q=.
        let sel = Search::new(
            "rating:nsfw -rating:safe ~rating:q purity:sfw score:100 order:random rating%3Aexplicit nebula",
            1,
        );
        let url = sel.url();
        assert!(url.contains("q=nebula&"), "selectors leaked into URL: {url}");
        assert!(!url.contains("rating"), "{url}");
        assert!(!url.contains("score"), "{url}");
        assert!(!url.contains("order"), "{url}");

        // Incoming card with banned tag is dropped regardless of server purity or requested purity.
        let banned_row = json::parse(
            br#"{"id":"abc123","category":"general","purity":"sfw","dimension_x":3840,"dimension_y":2160,"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","tags":[{"name":"nature"},{"name":"loli"}]}"#,
        )
        .unwrap();
        for purity in [Purity::Safe, Purity::IncludeSketchy, Purity::IncludeNsfw] {
            let mut s = Search::new("nature", 1);
            s.purity = purity;
            assert!(s.card(&banned_row).is_none(), "banned tag must be rejected under {purity:?}");
        }

        // Incoming card with misrated NSFW tag is dropped under Safe/Sketchy, admitted under NSFW.
        let misrated = json::parse(
            br#"{"id":"abc124","category":"general","purity":"sfw","dimension_x":3840,"dimension_y":2160,"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc124.jpg","tags":[{"name":"nude"}]}"#,
        )
        .unwrap();
        assert!(Search::new("", 1).card(&misrated).is_none());
        let mut s_nsfw = Search::new("", 1);
        s_nsfw.purity = Purity::IncludeNsfw;
        assert!(s_nsfw.card(&misrated).is_some());

        // Control chars and HTML entities are scrubbed from incoming tags.
        let messy = json::parse(
            br#"{"id":"abc125","category":"general","purity":"sfw","dimension_x":3840,"dimension_y":2160,"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc125.jpg","tags":[{"name":"Sky &amp; Stars\u001b[2J"}]}"#,
        )
        .unwrap();
        let card = Search::new("", 1).card(&messy).unwrap();
        assert_eq!(card.tags, vec!["Sky & Stars [2J".to_string()]);

        // >512 tags fail closed instead of silently skipping tail tags.
        let mut many_tags = vec![r#"{"name":"nature"}"#; 512];
        many_tags.push(r#"{"name":"loli"}"#);
        let huge_tags_row = format!(
            r#"{{"id":"abc126","category":"general","purity":"sfw","dimension_x":3840,"dimension_y":2160,"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc126.jpg","tags":[{}]}}"#,
            many_tags.join(",")
        );
        assert!(Search::new("", 1)
            .card(&json::parse(huge_tags_row.as_bytes()).unwrap())
            .is_none());

        // Unicode homoglyph, separator, and double-encoded bans & selectors are rejected.
        for bad in ["l\u{043e}li", "l-o-l-i", "%6c%6f%6c%69", "l0l1"] {
            assert!(!Search::new(bad, 1).possible(), "expected impossible: {bad:?}");
        }
        let encoded_sel = Search::new("rating%253Ansfw rating\u{ff1a}explicit nebula", 1).url();
        assert!(encoded_sel.contains("q=nebula&"), "{encoded_sel}");

        // Transport errors redact inline URL secrets and Cookie headers.
        let url_cookie_err = sanitize_transport_error(
            CatalogError::Fetch(
                "failed https://wallhaven.cc/api/v1/search?apikey=URL_SECRET_555\nCookie: sid=COOKIE_SECRET_999"
                    .into(),
            ),
            Some("wh_key_1"),
        )
        .to_string();
        assert!(!url_cookie_err.contains("URL_SECRET_555"), "{url_cookie_err}");
        assert!(!url_cookie_err.contains("COOKIE_SECRET_999"), "{url_cookie_err}");
    }

    #[test]
    fn only_nsfw_purity_uses_001_mask_requires_key_and_rejects_non_nsfw_cards() {
        assert_eq!(Purity::OnlyNsfw.mask(), "001");
        assert!(Purity::OnlyNsfw.requires_api_key());
        assert_eq!(ContentPurity::from(Purity::OnlyNsfw), ContentPurity::Nsfw);
        assert_eq!(Purity::OnlyNsfw.clamp_for_auth(false), Purity::Safe);
        assert_eq!(Purity::OnlyNsfw.clamp_for_auth(true), Purity::OnlyNsfw);

        let mut search = Search::new("", 1);
        search.purity = Purity::OnlyNsfw;
        assert!(search.url().contains("&purity=001&"), "url={}", search.url());

        let body = br#"{"data":[
            {"id":"sfw001","category":"general","purity":"sfw","dimension_x":1920,"dimension_y":1080,"path":"https://w.wallhaven.cc/full/sf/wallhaven-sfw001.jpg"},
            {"id":"skt002","category":"general","purity":"sketchy","dimension_x":1920,"dimension_y":1080,"path":"https://w.wallhaven.cc/full/sk/wallhaven-skt002.jpg"},
            {"id":"nsf003","category":"general","purity":"nsfw","dimension_x":1920,"dimension_y":1080,"path":"https://w.wallhaven.cc/full/ns/wallhaven-nsf003.jpg"}
        ],"meta":{"current_page":1,"last_page":1,"total":3}}"#;
        let (items, _) = search.parse(body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item.id, "wallhaven-nsf003");
        assert_eq!(items[0].item.rating, ContentRating::Nsfw);
    }
}
