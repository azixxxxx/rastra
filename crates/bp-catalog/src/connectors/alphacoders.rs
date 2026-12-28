//! Alpha Coders API v4.0 BYOK connector (free personal API key).
//!
//! Supports all six target wallpaper categories (Anime, Abstract/3D/Minimal, Cars/Supercars,
//! Cyberpunk/Sci-Fi, Nature, Space) via `https://api.alphacoders.com/4.0/{contents,search,random}`.
//! Results carry community copyrights and are strictly excluded from the built-in MIT catalog.

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::connectors::byok::{marker_rating, ByokItem};
use crate::connectors::{strip_html, truncate_utf8};
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, FetchResponse, HttpFetcher, IMAGE_MAX_BYTES};
use crate::index::MAX_DIM;
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{
    encode_query, is_allowed_host, is_alphacoders_asset_url, redact_urls_in_text,
    ALPHACODERS_API_HOSTS, ALPHACODERS_PAGE_HOSTS,
};
use crate::{ContentPurity, ContentRating, ExtraSourceKind, SourcePage};

/// Alpha Coders API v4.0 base URL.
pub const API_BASE: &str = "https://api.alphacoders.com/4.0";
/// Source label for Alpha Coders BYOK items.
pub const ALPHACODERS_SOURCE: &str = "Alpha Coders (BYOK)";
/// License label for Alpha Coders BYOK items (never accepted into the built-in MIT index).
pub const ALPHACODERS_LICENSE: &str = "Alpha Coders Personal BYOK";
/// Descriptive User-Agent sent on Alpha Coders requests.
pub const USER_AGENT: &str = "Rastra/2.1 (+https://github.com/azixxxxx/rastra)";
/// Free personal tier rolling limit (`<= 30 req/min`).
pub const MAX_REQUESTS_PER_MINUTE: usize = 30;
/// Free personal tier pagination ceiling (`200` pages).
pub const MAX_FREE_PAGES: u16 = 200;
/// Alpha Coders v4.0 page size (`30` items per list page).
pub const PAGE_SIZE: usize = 30;
/// Maximum accepted JSON response size (`2 MiB`).
pub const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
/// Default minimum wallpaper width (`1920` px).
pub const DEFAULT_MIN_WIDTH: u32 = 1920;
/// Default minimum wallpaper height (`1080` px).
pub const DEFAULT_MIN_HEIGHT: u32 = 1080;

const WINDOW: Duration = Duration::from_secs(60);
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);
const MAX_ROWS_PER_PAGE: usize = 100;
const MAX_TERM_CHARS: usize = 128;

/// Sort mode for `GET /4.0/contents`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AlphaCodersSort {
    /// Highest rated desktop wallpapers.
    #[default]
    HighestRated,
    /// Most recently submitted desktop wallpapers.
    Newest,
}

impl AlphaCodersSort {
    /// API query parameter value.
    pub fn as_param(self) -> &'static str {
        match self {
            Self::HighestRated => "highest_rated",
            Self::Newest => "newest",
        }
    }
}

/// Curated v2.1 preset categories for Alpha Coders search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaCodersCategory {
    /// Anime wallpapers.
    Anime,
    /// Abstract, 3D renders, and minimalist wallpapers.
    Abstract3dMinimal,
    /// Cars and supercars wallpapers.
    CarsSupercars,
    /// Cyberpunk and sci-fi wallpapers.
    CyberpunkSciFi,
    /// Nature and landscape wallpapers.
    Nature,
    /// Space and cosmic wallpapers.
    Space,
}

impl AlphaCodersCategory {
    /// All six target v2.1 categories.
    pub const ALL: [Self; 6] = [
        Self::Anime,
        Self::Abstract3dMinimal,
        Self::CarsSupercars,
        Self::CyberpunkSciFi,
        Self::Nature,
        Self::Space,
    ];

    /// Curated search term sent to `/4.0/search`.
    pub fn search_term(self) -> &'static str {
        match self {
            Self::Anime => "anime landscape",
            Self::Abstract3dMinimal => "abstract 3d minimal",
            Self::CarsSupercars => "supercar",
            Self::CyberpunkSciFi => "cyberpunk sci fi",
            Self::Nature => "nature landscape",
            Self::Space => "space nebula",
        }
    }
}

/// Supported Alpha Coders API v4.0 endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlphaCodersEndpoint {
    /// Paginated wallpaper feed (`GET /4.0/contents`).
    Contents {
        /// Sort order.
        sort: AlphaCodersSort,
        /// 1-based page index (`1..=200`).
        page: u16,
    },
    /// Paginated keyword/tag search (`GET /4.0/search`).
    Search {
        /// Search term (trimmed, `1..=128` characters).
        term: String,
        /// 1-based page index (`1..=200`).
        page: u16,
    },
    /// Non-paginated random wallpaper sample (`GET /4.0/random`).
    Random,
}

impl AlphaCodersEndpoint {
    /// 1-based page index represented by this endpoint (`1` for `Random`).
    pub fn page_number(&self) -> u16 {
        match self {
            Self::Contents { page, .. } | Self::Search { page, .. } => (*page).clamp(1, MAX_FREE_PAGES),
            Self::Random => 1,
        }
    }
}

/// Client-side resolution and orientation filter applied to returned Alpha Coders wallpapers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlphaCodersFilter {
    /// Minimum accepted image width in pixels (default `1920`).
    pub min_width: u32,
    /// Minimum accepted image height in pixels (default `1080`).
    pub min_height: u32,
    /// When `true` (default), strictly require `width > height`.
    pub landscape_only: bool,
}

impl Default for AlphaCodersFilter {
    fn default() -> Self {
        Self {
            min_width: DEFAULT_MIN_WIDTH,
            min_height: DEFAULT_MIN_HEIGHT,
            landscape_only: true,
        }
    }
}

impl AlphaCodersFilter {
    /// 2K QHD landscape filter (`>= 2560x1440`, `width > height`).
    pub fn two_k() -> Self {
        Self { min_width: 2560, min_height: 1440, landscape_only: true }
    }

    /// 4K UHD landscape filter (`>= 3840x2160`, `width > height`).
    pub fn four_k() -> Self {
        Self { min_width: 3840, min_height: 2160, landscape_only: true }
    }

    fn allows(&self, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
            return false;
        }
        if width < self.min_width || height < self.min_height {
            return false;
        }
        !self.landscape_only || width > height
    }
}

/// Rate-limit metadata extracted from HTTP response headers (`X-RateLimit-Limit`, `Retry-After`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimitHeaders {
    /// Value of `X-RateLimit-Limit` when present.
    pub limit: Option<u32>,
    /// Value of `X-RateLimit-Remaining` when present.
    pub remaining: Option<u32>,
    /// Delay parsed from `Retry-After` (seconds) when present.
    pub retry_after: Option<Duration>,
}

/// Parse `X-RateLimit-Limit`, `X-RateLimit-Remaining`, and `Retry-After` headers case-insensitively.
pub fn parse_rate_limit_headers(headers: &[(String, String)]) -> RateLimitHeaders {
    let mut out = RateLimitHeaders::default();
    for (name, value) in headers {
        let trimmed = value.trim();
        if name.eq_ignore_ascii_case("x-ratelimit-limit") {
            if let Ok(n) = trimmed.parse::<u32>() {
                if n > 0 {
                    out.limit = Some(n);
                }
            }
        } else if name.eq_ignore_ascii_case("x-ratelimit-remaining") {
            if let Ok(n) = trimmed.parse::<u32>() {
                out.remaining = Some(n);
            }
        } else if name.eq_ignore_ascii_case("retry-after") {
            if let Ok(secs) = trimmed.parse::<u64>() {
                let clamped = secs.clamp(1, MAX_RETRY_AFTER.as_secs());
                out.retry_after = Some(Duration::from_secs(clamped));
            } else if let Some(delta) = parse_http_date_delta(trimmed) {
                let clamped = delta.clamp(1, MAX_RETRY_AFTER.as_secs());
                out.retry_after = Some(Duration::from_secs(clamped));
            }
        }
    }
    out
}

/// Parse an RFC 7231 IMF-fixdate (`Wed, 21 Oct 2026 07:28:00 GMT`) into seconds from now.
fn parse_http_date_delta(raw: &str) -> Option<u64> {
    let target = parse_imf_fixdate_unix(raw)?;
    let now = crate::cache::unix_now();
    Some(target.saturating_sub(now))
}

fn parse_imf_fixdate_unix(raw: &str) -> Option<u64> {
    // Format: "Wed, 21 Oct 2026 07:28:00 GMT"
    let (_, rest) = raw.split_once(',')?;
    let parts: Vec<&str> = rest.split_whitespace().collect();
    if parts.len() != 5 || !parts[4].eq_ignore_ascii_case("GMT") {
        return None;
    }
    let day: u32 = parts[0].parse().ok()?;
    let month: u32 = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=31).contains(&day) {
        return None;
    }
    let mut hms = parts[3].split(':');
    let hour: u64 = hms.next()?.parse().ok()?;
    let min: u64 = hms.next()?.parse().ok()?;
    let sec: u64 = hms.next()?.parse().ok()?;
    if hms.next().is_some() || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    if days < 0 {
        return None;
    }
    let total = (days as u64)
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + min * 60 + sec)?;
    Some(total)
}

/// Howard Hinnant's civil-from-epoch day count (1970-01-01 = 0) with calendar validation.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if leap { 29 } else { 28 },
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + (doe as i64) - 719_468)
}

/// Header-aware transport for Alpha Coders requests.
pub trait AlphaCodersTransport {
    /// Execute one bounded GET request and return the response with parsed rate-limit headers.
    fn get(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, RateLimitHeaders), CatalogError>;
}

struct FetcherAdapter<'a>(&'a mut dyn HttpFetcher);

impl AlphaCodersTransport for FetcherAdapter<'_> {
    fn get(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, RateLimitHeaders), CatalogError> {
        let (resp, raw_headers) = self.0.fetch_with_headers(req)?;
        Ok((resp, parse_rate_limit_headers(&raw_headers)))
    }
}

/// Non-blocking sliding-window rate limiter enforcing `<= 30 req/min` and `Retry-After` cooldowns.
///
/// The mutex guarding this state is only held for in-memory timestamp checks and is NEVER held
/// across network I/O or thread sleeps.
#[derive(Debug)]
pub struct AlphaCodersRateLimiter {
    starts: VecDeque<Instant>,
    limit_per_min: usize,
    cooldown_until: Option<Instant>,
}

impl Default for AlphaCodersRateLimiter {
    fn default() -> Self {
        Self::new(MAX_REQUESTS_PER_MINUTE)
    }
}

impl AlphaCodersRateLimiter {
    /// Create a rate limiter capped at `limit_per_min` (clamped to `1..=30`).
    pub fn new(limit_per_min: usize) -> Self {
        Self {
            starts: VecDeque::new(),
            limit_per_min: limit_per_min.clamp(1, MAX_REQUESTS_PER_MINUTE),
            cooldown_until: None,
        }
    }

    /// Current effective per-minute ceiling (`1..=30`).
    pub fn limit_per_min(&self) -> usize {
        self.limit_per_min
    }

    /// Reserve one request slot at `now` without blocking. Returns `Err(wait)` when throttled.
    pub fn try_reserve_at(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(until) = self.cooldown_until {
            if now < until {
                return Err(until.saturating_duration_since(now));
            }
            self.cooldown_until = None;
        }
        while self
            .starts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            self.starts.pop_front();
        }
        if self.starts.len() >= self.limit_per_min {
            let oldest = self.starts[0];
            let wait = WINDOW.saturating_sub(now.duration_since(oldest));
            return Err(wait.max(Duration::from_millis(1)));
        }
        self.starts.push_back(now);
        Ok(())
    }

    /// Update limits and cooldown state from a completed response's status and headers.
    pub fn record_response(&mut self, now: Instant, status: u16, headers: RateLimitHeaders) {
        if let Some(server_limit) = headers.limit {
            self.limit_per_min = (server_limit as usize).clamp(1, MAX_REQUESTS_PER_MINUTE);
        }
        if status == 429 || headers.remaining == Some(0) {
            let delay = headers
                .retry_after
                .unwrap_or(DEFAULT_RETRY_AFTER)
                .clamp(Duration::from_secs(1), MAX_RETRY_AFTER);
            self.cooldown_until = Some(now + delay);
        }
    }

    /// Clear recorded request timestamps and cooldown state.
    pub fn reset(&mut self) {
        self.starts.clear();
        self.cooldown_until = None;
        self.limit_per_min = MAX_REQUESTS_PER_MINUTE;
    }
}

static GLOBAL_LIMITER: Mutex<AlphaCodersRateLimiter> = Mutex::new(AlphaCodersRateLimiter {
    starts: VecDeque::new(),
    limit_per_min: MAX_REQUESTS_PER_MINUTE,
    cooldown_until: None,
});

fn lock_global_limiter() -> MutexGuard<'static, AlphaCodersRateLimiter> {
    GLOBAL_LIMITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_limiter(limiter: &Mutex<AlphaCodersRateLimiter>) -> MutexGuard<'_, AlphaCodersRateLimiter> {
    limiter
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Acquire the process-wide rate limiter (recovering cleanly from poison) and execute `f`.
pub fn with_global_rate_limiter<R>(f: impl FnOnce(&mut AlphaCodersRateLimiter) -> R) -> R {
    let mut guard = lock_global_limiter();
    f(&mut guard)
}

/// Validate an Alpha Coders personal API key format without echoing the key in any error.
pub fn validate_api_key(key: &str) -> Result<(), CatalogError> {
    let trimmed = key.trim();
    if trimmed.len() != key.len() {
        return Err(CatalogError::Invalid(
            "Alpha Coders: API key must not contain leading or trailing whitespace".into(),
        ));
    }
    if !(8..=128).contains(&key.len())
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(CatalogError::Invalid(
            "Alpha Coders: invalid API key format".into(),
        ));
    }
    Ok(())
}

/// Build an authenticated Alpha Coders API v4.0 URL. Never log the returned string without
/// calling [`crate::url::redact_url_for_log`].
pub fn build_url(api_key: &str, endpoint: &AlphaCodersEndpoint) -> Result<String, CatalogError> {
    validate_api_key(api_key)?;
    let auth = encode_query(api_key);
    let url = match endpoint {
        AlphaCodersEndpoint::Contents { sort, page } => {
            let p = (*page).clamp(1, MAX_FREE_PAGES);
            format!(
                "{API_BASE}/contents?auth={auth}&content_type=wallpaper&sort={}&page={p}",
                sort.as_param()
            )
        }
        AlphaCodersEndpoint::Search { term, page } => {
            let cleaned = term.trim();
            if cleaned.is_empty() {
                return Err(CatalogError::Invalid(
                    "Alpha Coders: search term must not be empty".into(),
                ));
            }
            if cleaned.chars().count() > MAX_TERM_CHARS {
                return Err(CatalogError::Invalid(
                    "Alpha Coders: search term exceeds 128 characters".into(),
                ));
            }
            if cleaned.bytes().any(|b| b < 0x20 || b == 0x7f) {
                return Err(CatalogError::Invalid(
                    "Alpha Coders: search term contains control characters".into(),
                ));
            }
            if marker_rating(cleaned).is_none() {
                return Err(CatalogError::Invalid(
                    "Alpha Coders: prohibited search term".into(),
                ));
            }
            let p = (*page).clamp(1, MAX_FREE_PAGES);
            format!(
                "{API_BASE}/search?auth={auth}&content_type=wallpaper&term={}&page={p}",
                encode_query(cleaned)
            )
        }
        AlphaCodersEndpoint::Random => {
            format!("{API_BASE}/random?auth={auth}&content_type=wallpaper")
        }
    };
    if !is_allowed_host(&url, &ALPHACODERS_API_HOSTS) {
        return Err(CatalogError::Url(
            "Alpha Coders: constructed URL rejected by host allowlist".into(),
        ));
    }
    Ok(url)
}

/// Redact any secret token, encoded key, query credentials, or sensitive headers from error strings.
pub fn sanitize_error_text(raw: &str, api_key: &str) -> String {
    let mut detail = redact_urls_in_text(raw);
    if !api_key.is_empty() {
        detail = replace_ascii_case_insensitive(&detail, api_key, "[REDACTED]");
        let encoded = encode_query(api_key);
        if encoded != api_key {
            detail = replace_ascii_case_insensitive(&detail, &encoded, "[REDACTED]");
        }
    }
    let mut clean = String::with_capacity(detail.len());
    for line in detail.lines() {
        let lower = line.to_ascii_lowercase();
        let piece = if lower.contains("authorization:")
            || lower.contains("x-api-key:")
            || lower.contains("cookie:")
            || lower.contains("set-cookie:")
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
    if clean.len() > 240 {
        let mut end = 240;
        while end > 0 && !clean.is_char_boundary(end) {
            end -= 1;
        }
        clean.truncate(end);
        clean.push_str("...");
    }
    clean
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || !needle.is_ascii() {
        return haystack.replace(needle, replacement);
    }
    let needle_bytes = needle.as_bytes();
    let h_bytes = haystack.as_bytes();
    if needle_bytes.len() > h_bytes.len() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < h_bytes.len() {
        if i + needle_bytes.len() <= h_bytes.len()
            && h_bytes[i..i + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes)
        {
            out.push_str(replacement);
            i += needle_bytes.len();
        } else if let Some(ch) = haystack[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Stateful Alpha Coders API v4.0 client. `Debug` always redacts `api_key`.
pub struct AlphaCodersClient {
    api_key: String,
    purity: ContentPurity,
    nsfw_only: bool,
    filter: AlphaCodersFilter,
    limiter: Option<Arc<Mutex<AlphaCodersRateLimiter>>>,
}

impl fmt::Debug for AlphaCodersClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlphaCodersClient")
            .field("api_key", &"<redacted>")
            .field("purity", &self.purity)
            .field("nsfw_only", &self.nsfw_only)
            .field("filter", &self.filter)
            .field("custom_limiter", &self.limiter.is_some())
            .finish()
    }
}

impl AlphaCodersClient {
    /// Create a client validated against the personal API key format using the process-wide limiter.
    pub fn new(api_key: impl Into<String>) -> Result<Self, CatalogError> {
        let key = api_key.into();
        validate_api_key(&key)?;
        Ok(Self {
            api_key: key,
            purity: ContentPurity::Sfw,
            nsfw_only: false,
            filter: AlphaCodersFilter::default(),
            limiter: None,
        })
    }

    /// Create a client bound to an isolated rate limiter (for deterministic testing or per-pool quotas).
    pub fn with_limiter(
        api_key: impl Into<String>,
        limiter: Arc<Mutex<AlphaCodersRateLimiter>>,
    ) -> Result<Self, CatalogError> {
        let mut client = Self::new(api_key)?;
        client.limiter = Some(limiter);
        Ok(client)
    }

    /// Override the default SFW limit for subsequent requests.
    pub fn with_purity(mut self, purity: ContentPurity) -> Self {
        self.purity = purity;
        if purity != ContentPurity::Nsfw {
            self.nsfw_only = false;
        }
        self
    }

    /// Restrict results strictly to `ContentRating::Nsfw` items when `purity == ContentPurity::Nsfw`.
    pub fn with_nsfw_only(mut self, nsfw_only: bool) -> Self {
        self.nsfw_only = nsfw_only && self.purity == ContentPurity::Nsfw;
        self
    }

    /// Override minimum resolution / landscape filter.
    pub fn with_filter(mut self, filter: AlphaCodersFilter) -> Self {
        self.filter = filter;
        self
    }

    /// Fetch a page via a plain [`HttpFetcher`].
    pub fn fetch(
        &self,
        fetcher: &mut dyn HttpFetcher,
        endpoint: &AlphaCodersEndpoint,
    ) -> Result<SourcePage, CatalogError> {
        self.fetch_with_transport(&mut FetcherAdapter(fetcher), endpoint)
    }

    /// Fetch `/4.0/contents` sorted desktop wallpapers.
    pub fn contents(
        &self,
        fetcher: &mut dyn HttpFetcher,
        sort: AlphaCodersSort,
        page: u16,
    ) -> Result<SourcePage, CatalogError> {
        self.fetch(fetcher, &AlphaCodersEndpoint::Contents { sort, page })
    }

    /// Fetch `/4.0/search` wallpapers for a query term.
    pub fn search(
        &self,
        fetcher: &mut dyn HttpFetcher,
        term: &str,
        page: u16,
    ) -> Result<SourcePage, CatalogError> {
        self.fetch(fetcher, &AlphaCodersEndpoint::Search { term: term.to_string(), page })
    }

    /// Fetch `/4.0/search` wallpapers for a curated v2.1 category preset.
    pub fn search_category(
        &self,
        fetcher: &mut dyn HttpFetcher,
        category: AlphaCodersCategory,
        page: u16,
    ) -> Result<SourcePage, CatalogError> {
        self.search(fetcher, category.search_term(), page)
    }

    /// Fetch `/4.0/contents` sorted desktop wallpapers using a header-aware [`AlphaCodersTransport`].
    pub fn contents_with_transport(
        &self,
        transport: &mut dyn AlphaCodersTransport,
        sort: AlphaCodersSort,
        page: u16,
    ) -> Result<SourcePage, CatalogError> {
        self.fetch_with_transport(transport, &AlphaCodersEndpoint::Contents { sort, page })
    }

    /// Fetch `/4.0/search` wallpapers using a header-aware [`AlphaCodersTransport`].
    pub fn search_with_transport(
        &self,
        transport: &mut dyn AlphaCodersTransport,
        term: &str,
        page: u16,
    ) -> Result<SourcePage, CatalogError> {
        self.fetch_with_transport(
            transport,
            &AlphaCodersEndpoint::Search { term: term.to_string(), page },
        )
    }

    /// Fetch `/4.0/random` desktop wallpapers.
    pub fn random(&self, fetcher: &mut dyn HttpFetcher) -> Result<SourcePage, CatalogError> {
        self.fetch(fetcher, &AlphaCodersEndpoint::Random)
    }

    /// Fetch using a header-aware [`AlphaCodersTransport`] that surfaces `X-RateLimit-Limit` and `Retry-After`.
    pub fn fetch_with_transport(
        &self,
        transport: &mut dyn AlphaCodersTransport,
        endpoint: &AlphaCodersEndpoint,
    ) -> Result<SourcePage, CatalogError> {
        let url = build_url(&self.api_key, endpoint)?;

        // Reserve a rate-limit slot and release the mutex BEFORE any network I/O.
        let reserve_res = match &self.limiter {
            Some(custom) => lock_limiter(custom).try_reserve_at(Instant::now()),
            None => lock_global_limiter().try_reserve_at(Instant::now()),
        };
        if let Err(wait) = reserve_res {
            let secs = wait.as_secs().max(1);
            return Err(CatalogError::Fetch(format!(
                "Alpha Coders: rate limit active, retry after {secs}s"
            )));
        }

        let req = FetchRequest::get(&url, MAX_RESPONSE_BYTES)
            .with_header("User-Agent", USER_AGENT)
            .with_header("Accept", "application/json");
        let (resp, headers) = transport.get(&req).map_err(|err| {
            let safe = sanitize_error_text(&err.to_string(), &self.api_key);
            CatalogError::Fetch(if safe.is_empty() {
                "Alpha Coders: transport failed".into()
            } else {
                format!("Alpha Coders: {safe}")
            })
        })?;

        // Update limiter state briefly AFTER I/O completes.
        match &self.limiter {
            Some(custom) => lock_limiter(custom).record_response(Instant::now(), resp.status, headers),
            None => lock_global_limiter().record_response(Instant::now(), resp.status, headers),
        }

        if resp.status == 429 {
            let retry_secs = headers
                .retry_after
                .unwrap_or(DEFAULT_RETRY_AFTER)
                .as_secs()
                .max(1);
            return Err(CatalogError::Fetch(format!(
                "Alpha Coders: HTTP 429 rate limited, retry after {retry_secs}s"
            )));
        }
        if resp.status == 401 || resp.status == 403 {
            return Err(CatalogError::Fetch(format!(
                "Alpha Coders: HTTP {} authentication rejected",
                resp.status
            )));
        }
        if resp.status != 200 {
            return Err(CatalogError::Fetch(format!(
                "Alpha Coders: HTTP {}",
                resp.status
            )));
        }
        if !resp.final_url.is_empty()
            && !is_allowed_host(&resp.final_url, &ALPHACODERS_API_HOSTS)
        {
            return Err(CatalogError::Url(
                "Alpha Coders: redirect host rejected by allowlist".into(),
            ));
        }
        if resp.body.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(CatalogError::SizeCap {
                cap: MAX_RESPONSE_BYTES,
                got: resp.body.len() as u64,
            });
        }
        parse_page_filtered(
            &resp.body,
            endpoint,
            self.filter,
            Some(&self.api_key),
            self.purity,
            self.purity == ContentPurity::Nsfw && self.nsfw_only,
        )
    }
}

/// Parse an Alpha Coders API v4.0 JSON response into a [`SourcePage`].
pub fn parse_page(
    body: &[u8],
    endpoint: &AlphaCodersEndpoint,
    filter: AlphaCodersFilter,
    redact_secret: Option<&str>,
) -> Result<SourcePage, CatalogError> {
    parse_page_filtered(body, endpoint, filter, redact_secret, ContentPurity::Sfw, false)
}

/// Parse a response at an explicit rating limit. Missing rating metadata is
/// common on v4, so inspect titles and tags as well as dedicated rating fields.
pub fn parse_page_with_purity(
    body: &[u8],
    endpoint: &AlphaCodersEndpoint,
    filter: AlphaCodersFilter,
    redact_secret: Option<&str>,
    purity: ContentPurity,
) -> Result<SourcePage, CatalogError> {
    parse_page_filtered(body, endpoint, filter, redact_secret, purity, false)
}

fn parse_page_filtered(
    body: &[u8],
    endpoint: &AlphaCodersEndpoint,
    filter: AlphaCodersFilter,
    redact_secret: Option<&str>,
    purity: ContentPurity,
    nsfw_only: bool,
) -> Result<SourcePage, CatalogError> {
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_RESPONSE_BYTES,
            got: body.len() as u64,
        });
    }
    let root = json::parse(body)?;
    if root.get("success").and_then(Value::as_bool) == Some(false) {
        let raw_err = root.str_field("error").unwrap_or("request rejected");
        let sanitized = sanitize_error_text(raw_err, redact_secret.unwrap_or(""));
        if sanitized.eq_ignore_ascii_case("invalid_auth") {
            return Err(CatalogError::Fetch(
                "Alpha Coders: invalid API key".into(),
            ));
        }
        return Err(CatalogError::Fetch(format!("Alpha Coders: {sanitized}")));
    }

    let rows = root
        .get("contents")
        .or_else(|| root.get("wallpapers"))
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("Alpha Coders response missing contents array".into()))?;
    if rows.len() > MAX_ROWS_PER_PAGE {
        return Err(CatalogError::Invalid(
            "Alpha Coders response exceeds max rows per page".into(),
        ));
    }

    let mut items = Vec::new();
    let eff_nsfw_only = purity == ContentPurity::Nsfw && nsfw_only;
    for row in rows {
        if let Some(item) = parse_item(row, filter, purity, eff_nsfw_only) {
            if !items.iter().any(|existing: &ByokItem| existing.id == item.id) {
                items.push(item);
            }
        }
    }

    let page = endpoint.page_number();
    let total = root
        .get("total_match")
        .or_else(|| root.get("total"))
        .and_then(parse_u64_flexible);
    let has_more = match endpoint {
        AlphaCodersEndpoint::Random => false,
        AlphaCodersEndpoint::Contents { .. } | AlphaCodersEndpoint::Search { .. } => {
            if page >= MAX_FREE_PAGES {
                false
            } else if let Some(total_count) = total {
                (page as u64).saturating_mul(PAGE_SIZE as u64) < total_count
            } else {
                rows.len() >= PAGE_SIZE
            }
        }
    };

    Ok(SourcePage {
        source: ExtraSourceKind::AlphaCoders,
        items,
        page,
        has_more,
        total,
    })
}

fn item_rating(row: &Value) -> Option<ContentRating> {
    let mut rating = match row.get("rating") {
        None => ContentRating::Sfw,
        Some(value) => match value.as_str()?.trim().to_ascii_lowercase().as_str() {
            "sfw" | "safe" | "g" | "general" | "family" => ContentRating::Sfw,
            "sketchy" | "questionable" | "ecchi" | "q" => ContentRating::Sketchy,
            "nsfw" | "explicit" | "nude" | "e" => ContentRating::Nsfw,
            _ => return None,
        },
    };
    for key in ["nsfw", "is_nsfw"] {
        if let Some(flag) = row.get(key) {
            if flag.as_bool()? {
                rating = ContentRating::Nsfw;
            }
        }
    }
    for key in ["name", "alt_text", "title"] {
        if let Some(text) = row.str_field(key) {
            rating = rating.max(marker_rating(text)?);
        }
    }
    if let Some(tags) = row.get("tags") {
        if let Some(text) = tags.as_str() {
            rating = rating.max(marker_rating(text)?);
        } else {
            let arr = tags.as_array()?;
            if arr.len() > 512 {
                return None;
            }
            for tag in arr {
                let name = tag.str_field("name").or_else(|| tag.as_str())?;
                rating = rating.max(marker_rating(name)?);
            }
        }
    }
    Some(rating)
}

fn parse_item(
    row: &Value,
    filter: AlphaCodersFilter,
    purity: ContentPurity,
    nsfw_only: bool,
) -> Option<ByokItem> {
    let rating = item_rating(row)?;
    if !purity.allows(rating) || (nsfw_only && rating != ContentRating::Nsfw) {
        return None;
    }
    if let Some(content_type) = row.str_field("content_type") {
        let lower = content_type.to_ascii_lowercase();
        if !matches!(lower.as_str(), "wallpaper" | "desktop") {
            return None;
        }
    }
    let id = parse_id(row)?;
    let width = parse_u32_flexible(row.get("width")?)?;
    let height = parse_u32_flexible(row.get("height")?)?;
    if !filter.allows(width, height) {
        return None;
    }
    if let Some(file_size) = row.get("file_size").and_then(parse_u64_flexible) {
        if file_size > IMAGE_MAX_BYTES {
            return None;
        }
    }

    let master_url = row
        .str_field("src")
        .or_else(|| row.str_field("url_image"))
        .filter(|u| is_alphacoders_asset_url(u))?;

    let thumb_url = row
        .str_field("thumb_800")
        .filter(|u| is_alphacoders_asset_url(u))
        .or_else(|| row.str_field("thumb_350").filter(|u| is_alphacoders_asset_url(u)))
        .or_else(|| row.str_field("thumb").filter(|u| is_alphacoders_asset_url(u)))
        .or_else(|| row.str_field("url_thumb").filter(|u| is_alphacoders_asset_url(u)))
        .unwrap_or(master_url);

    let page_url = row
        .str_field("url_page")
        .filter(|u| is_allowed_host(u, &ALPHACODERS_PAGE_HOSTS))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if id.bytes().all(|b| b.is_ascii_digit()) {
                format!("https://wall.alphacoders.com/big.php?i={id}")
            } else {
                String::new()
            }
        });

    let title = extract_title(row, &id);
    let submitter = row
        .get("submitted_by")
        .and_then(|v| v.str_field("name"))
        .map(strip_html)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_utf8(&s, 80));
    let attribution = match submitter {
        Some(name) => format!("Submitted by {name} via Alpha Coders"),
        None => format!("Alpha Coders community wallpaper ({id})"),
    };

    Some(ByokItem {
        rating,
        id: format!("alphacoders-{id}"),
        title,
        master_url: master_url.to_string(),
        thumb_url: thumb_url.to_string(),
        width,
        height,
        source: ALPHACODERS_SOURCE.to_string(),
        page_url,
        license: ALPHACODERS_LICENSE.to_string(),
        attribution,
        origin: Origin::ByokAlphaCoders,
    })
}

fn parse_id(row: &Value) -> Option<String> {
    let v = row.get("content_id").or_else(|| row.get("id"))?;
    let id = if let Some(n) = v.as_u64() {
        n.to_string()
    } else {
        v.as_str()?.trim().to_string()
    };
    if !(1..=32).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(id)
}

fn parse_u32_flexible(value: &Value) -> Option<u32> {
    if let Some(n) = value.as_u64() {
        return u32::try_from(n).ok();
    }
    value.as_str()?.trim().parse::<u32>().ok()
}

fn parse_u64_flexible(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    value.as_str()?.trim().parse::<u64>().ok()
}

fn extract_title(row: &Value, id: &str) -> String {
    for field in ["name", "alt_text"] {
        if let Some(raw) = row.str_field(field) {
            let clean = strip_html(raw);
            if !clean.is_empty() {
                return truncate_utf8(&clean, 160);
            }
        }
    }
    if let Some(tags) = row.get("tags").and_then(Value::as_array) {
        let names: Vec<String> = tags
            .iter()
            .take(4)
            .filter_map(|t| t.str_field("name").or_else(|| t.as_str()))
            .map(strip_html)
            .filter(|s| !s.is_empty())
            .collect();
        if !names.is_empty() {
            return truncate_utf8(&names.join(", "), 160);
        }
    }
    format!("Alpha Coders Wallpaper {id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use crate::{ExtraSourceConfig, ExtraSourceDiscovery, ExtraSourceQuery};

    #[test]
    fn both_discovery_transports_apply_purity_and_keep_item_ratings() {
        let key = "test_personal_key_123456";
        let config = ExtraSourceConfig {
            alphacoders_api_key: Some(key.into()),
            ..Default::default()
        };
        let mut discovery =
            ExtraSourceDiscovery::new(config).with_alphacoders_limiter(Arc::default());
        let mut fetcher = MemoryFetcher::default();
        let body = br#"{"contents":[
          {"id":1,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/1.jpg"},
          {"id":2,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/2.jpg","tags":[{"name":"Ecchi"}]},
          {"id":3,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/3.jpg","rating":"safe","nsfw":true},
          {"id":4,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/4.jpg","tags":["explicit","guro"]}
        ]}"#;
        for endpoint in [
            AlphaCodersEndpoint::Contents {
                sort: AlphaCodersSort::HighestRated,
                page: 1,
            },
            AlphaCodersEndpoint::Search {
                term: "city".into(),
                page: 1,
            },
        ] {
            fetcher.insert(&build_url(key, &endpoint).unwrap(), 200, body.to_vec());
        }
        let ratings = [
            ContentRating::Sfw,
            ContentRating::Sketchy,
            ContentRating::Nsfw,
        ];
        for (purity, count) in [
            (ContentPurity::Nsfw, 3),
            (ContentPurity::Sketchy, 2),
            (ContentPurity::Sfw, 1),
        ] {
            let query = ExtraSourceQuery::new("", 1).with_purity(purity);
            let page = discovery
                .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &query)
                .unwrap();
            let header_page = discovery
                .fetch_alphacoders_with_transport(
                    &mut FetcherAdapter(&mut fetcher),
                    &ExtraSourceQuery::new("city", 1).with_purity(purity),
                )
                .unwrap();
            assert_eq!(page.items, header_page.items);
            assert_eq!(
                page.items.iter().map(|i| i.rating).collect::<Vec<_>>(),
                ratings[..count]
            );
        }
    }

    #[test]
    fn combines_markers_and_rejects_forbidden_or_unknown_metadata() {
        for (fields, expected) in [
            (r#""rating":"questionable""#, Some(ContentRating::Sketchy)),
            (r#""name":"Sketchy""#, Some(ContentRating::Sketchy)),
            (r#""rating":"explicit""#, Some(ContentRating::Nsfw)),
            (r#""tags":"city NSFW""#, Some(ContentRating::Nsfw)),
            (r#""is_nsfw":true"#, Some(ContentRating::Nsfw)),
            (
                r#""rating":"sketchy","alt_text":"Nude""#,
                Some(ContentRating::Nsfw),
            ),
            (r#""name":"R-18""#, Some(ContentRating::Nsfw)),
            (r#""rating":"unclassified""#, None),
            (r#""nsfw":"invalid""#, None),
            (r#""tags":[{"name":"child"}]"#, None),
            (r#""nsfw":true,"alt_text":"GORE""#, None),
            (r#""tags":["explicit","underage"]"#, None),
        ] {
            let row = json::parse(format!("{{{fields}}}").as_bytes()).unwrap();
            assert_eq!(item_rating(&row), expected, "{fields}");
        }
    }

    #[test]
    fn rejects_prohibited_search_terms_and_parses_http_date_retry_after() {
        let key = "test_personal_key_123456";
        for bad in ["loli", "SHOTA", "gore"] {
            assert!(
                build_url(
                    key,
                    &AlphaCodersEndpoint::Search { term: bad.into(), page: 1 }
                )
                .is_err(),
                "prohibited term {bad} must fail"
            );
        }

        // RFC 7231 IMF-fixdate parsing: epoch sanity + future date clamped to MAX_RETRY_AFTER.
        assert_eq!(parse_imf_fixdate_unix("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(parse_imf_fixdate_unix("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480));
        assert_eq!(parse_imf_fixdate_unix("Mon, 31 Feb 2026 00:00:00 GMT"), None);
        let parsed = parse_rate_limit_headers(&[(
            "Retry-After".into(),
            "Fri, 01 Jan 2099 00:00:00 GMT".into(),
        )]);
        assert_eq!(parsed.retry_after, Some(MAX_RETRY_AFTER));
        let past = parse_rate_limit_headers(&[(
            "Retry-After".into(),
            "Thu, 01 Jan 1970 00:00:00 GMT".into(),
        )]);
        assert_eq!(past.retry_after, Some(Duration::from_secs(1)));
    }

    #[test]
    fn nsfw_only_keeps_strictly_nsfw_items_and_fails_closed_below_nsfw() {
        let key = "test_personal_key_123456";
        let config = ExtraSourceConfig {
            alphacoders_api_key: Some(key.into()),
            ..Default::default()
        };
        let mut discovery =
            ExtraSourceDiscovery::new(config).with_alphacoders_limiter(Arc::default());
        let mut fetcher = MemoryFetcher::default();
        let body = br#"{"contents":[
          {"id":1,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/1.jpg"},
          {"id":2,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/2.jpg","tags":[{"name":"Ecchi"}]},
          {"id":3,"width":1920,"height":1080,"src":"https://images2.alphacoders.com/3.jpg","rating":"safe","nsfw":true}
        ]}"#;
        let endpoint = AlphaCodersEndpoint::Contents {
            sort: AlphaCodersSort::HighestRated,
            page: 1,
        };
        fetcher.insert(&build_url(key, &endpoint).unwrap(), 200, body.to_vec());

        let q = ExtraSourceQuery::new("", 1)
            .with_purity(ContentPurity::Nsfw)
            .with_nsfw_only(true);
        assert!(q.nsfw_only);
        let page = discovery
            .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &q)
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, "alphacoders-3");
        assert_eq!(page.items[0].rating, ContentRating::Nsfw);

        let q_sfw = ExtraSourceQuery::new("", 1)
            .with_purity(ContentPurity::Sfw)
            .with_nsfw_only(true);
        assert!(!q_sfw.nsfw_only);
    }
}
