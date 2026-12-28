//! Konachan zero-key opt-in community connector (`Anime, Scenery, JDM/Cars`).
//!
//! Uses konachan.net for SFW (default) and konachan.com for broader queries, desktop landscape
//! filtering (`width >= 1920 && height >= 1080 && width > height`), non-blocking fair-use rate
//! limiting (`1 req/s`), and descriptive `User-Agent`. Third-party artist copyrights are
//! unverified, so items are opt-in only and never enter the built-in MIT catalog.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::connectors::byok::{marker_rating, ByokItem};
use crate::connectors::{strip_html, truncate_utf8};
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher, IMAGE_MAX_BYTES};
use crate::index::MAX_DIM;
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{encode_query, is_allowed_host, is_konachan_asset_url, KONACHAN_API_HOSTS};
use crate::{ContentPurity, ContentRating, ExtraSourceKind, SourcePage};

/// Konachan.net JSON post listing endpoint.
pub const API_BASE: &str = "https://konachan.net/post.json";
/// Source label for opt-in Konachan items.
pub const KONACHAN_SOURCE: &str = "Konachan (Unverified Community Source)";
/// License label for opt-in Konachan items (never accepted into the built-in MIT index).
pub const KONACHAN_LICENSE: &str = "Konachan Unverified";
/// Descriptive User-Agent required for fair-use requests.
pub const USER_AGENT: &str = "Rastra/2.1 (+https://github.com/azixxxxx/rastra)";
/// Fair-use minimum interval between requests (`1 req/s`).
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// Cooldown applied on HTTP 429 or 503 responses.
pub const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(5);
/// Default minimum accepted width (`1920` px).
pub const DEFAULT_MIN_WIDTH: u32 = 1920;
/// Default minimum accepted height (`1080` px).
pub const DEFAULT_MIN_HEIGHT: u32 = 1080;
/// Default page size (`40` posts; server max `100`).
pub const DEFAULT_LIMIT: u16 = 40;
/// Maximum JSON payload size (`2 MiB`).
pub const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;

const MAX_USER_TAGS: usize = 6;
const MAX_TAG_BYTES: usize = 64;
const MAX_POSTS_PER_PAGE: usize = 200;

fn domain(purity: ContentPurity) -> &'static str {
    match purity {
        ContentPurity::Sfw => "konachan.net",
        ContentPurity::Sketchy | ContentPurity::Nsfw => "konachan.com",
    }
}

/// Safe ordering options for Konachan post queries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KonachanSort {
    /// Highest community score first (`order:score`).
    #[default]
    Score,
    /// Most recently uploaded posts (`order:id_desc`).
    Newest,
    /// Widest landscape images first (`order:landscape`).
    Landscape,
}

impl KonachanSort {
    fn tag(self) -> &'static str {
        match self {
            Self::Score => "order:score",
            Self::Newest => "order:id_desc",
            Self::Landscape => "order:landscape",
        }
    }
}

/// Typed Konachan query with an SFW default and a mandatory desktop resolution floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonachanQuery {
    /// Maximum rating for both server selection and client-side filtering.
    pub purity: ContentPurity,
    /// When `true` and `purity == ContentPurity::Nsfw`, request and admit only `rating:explicit` posts.
    pub nsfw_only: bool,
    /// Optional user search tags (sanitized before URL construction).
    pub user_tags: Vec<String>,
    /// True when non-empty raw user tags produced zero valid ASCII tags; `fetch` must then
    /// return an empty page instead of silently falling back to an unfiltered top feed.
    pub unmatched_tags: bool,
    /// Minimum desktop width in pixels (clamped to `>= 1920`).
    pub min_width: u32,
    /// Minimum desktop height in pixels (clamped to `>= 1080`).
    pub min_height: u32,
    /// Result ordering.
    pub sort: KonachanSort,
    /// 1-based page number.
    pub page: u16,
    /// Maximum rows requested (`1..=100`).
    pub limit: u16,
}

impl Default for KonachanQuery {
    fn default() -> Self {
        Self {
            purity: ContentPurity::Sfw,
            nsfw_only: false,
            user_tags: Vec::new(),
            unmatched_tags: false,
            min_width: DEFAULT_MIN_WIDTH,
            min_height: DEFAULT_MIN_HEIGHT,
            sort: KonachanSort::Score,
            page: 1,
            limit: DEFAULT_LIMIT,
        }
    }
}

impl KonachanQuery {
    /// Construct a safe desktop wallpaper query from raw whitespace-separated user search tags.
    pub fn new(raw_tags: &str, page: u16) -> Self {
        Self::new_with_purity(raw_tags, page, ContentPurity::Sfw)
    }

    /// Set the maximum rating before sanitizing the user's search terms.
    pub fn new_with_purity(raw_tags: &str, page: u16, purity: ContentPurity) -> Self {
        let user_tags = sanitize_tags(raw_tags, purity);
        let unmatched_tags = !raw_tags.trim().is_empty() && user_tags.is_empty();
        Self {
            purity,
            user_tags,
            unmatched_tags,
            page: page.max(1),
            ..Self::default()
        }
    }

    /// Raise the minimum width/height floor (always clamped to at least `1920x1080`).
    pub fn with_min_resolution(mut self, width: u32, height: u32) -> Self {
        self.min_width = width.clamp(DEFAULT_MIN_WIDTH, MAX_DIM);
        self.min_height = height.clamp(DEFAULT_MIN_HEIGHT, MAX_DIM);
        self
    }

    /// Set requested rows per page (`1..=100`).
    pub fn with_limit(mut self, limit: u16) -> Self {
        self.limit = limit.clamp(1, 100);
        self
    }

    /// Set ordering mode.
    pub fn with_sort(mut self, sort: KonachanSort) -> Self {
        self.sort = sort;
        self
    }

    /// Restrict results strictly to explicit (`rating:explicit`) posts when `purity == ContentPurity::Nsfw`.
    pub fn with_nsfw_only(mut self, nsfw_only: bool) -> Self {
        self.nsfw_only = nsfw_only && self.purity == ContentPurity::Nsfw;
        self
    }

    /// Build the verified HTTPS `post.json` URL with safe per-tag percent encoding.
    pub fn url(&self) -> String {
        let min_w = self.min_width.clamp(DEFAULT_MIN_WIDTH, MAX_DIM);
        let min_h = self.min_height.clamp(DEFAULT_MIN_HEIGHT, MAX_DIM);
        let mut tags = Vec::with_capacity(4 + MAX_USER_TAGS);
        match self.purity {
            ContentPurity::Sfw => tags.push("rating:safe".to_string()),
            ContentPurity::Sketchy => tags.push("-rating:explicit".to_string()),
            ContentPurity::Nsfw => {
                if self.nsfw_only {
                    tags.push("rating:explicit".to_string());
                }
            }
        }
        tags.push(format!("width:>={min_w}"));
        tags.push(self.sort.tag().to_string());
        if min_h > 0 {
            tags.push(format!("height:>={min_h}"));
        }

        let base_len = tags.len();
        for raw in &self.user_tags {
            for clean in sanitize_tags(raw, self.purity) {
                if tags.len() >= base_len + MAX_USER_TAGS {
                    break;
                }
                if !tags.iter().any(|t| t.eq_ignore_ascii_case(&clean)) {
                    tags.push(clean);
                }
            }
        }

        let encoded_tags = tags
            .iter()
            .map(|t| encode_query(t))
            .collect::<Vec<_>>()
            .join("+");
        format!(
            "https://{}/post.json?tags={encoded_tags}&limit={}&page={}",
            domain(self.purity),
            self.limit.clamp(1, 100),
            self.page.max(1)
        )
    }
}

/// Sanitize user-supplied tags: translate non-ASCII queries, strip injection characters and
/// leading `-`/`+`/`~`, reject any meta-tag selector (`:`), drop explicit keywords, and cap
/// both tag length and count.
pub fn sanitize_user_tags(raw: &str) -> Vec<String> {
    sanitize_tags(raw, ContentPurity::Sfw)
}

fn contains_colon_or_encoded(token: &str) -> bool {
    let (decoded, converged) = crate::url::percent_decode_fixpoint_checked(token);
    if !converged {
        return true;
    }
    [token, decoded.as_str()].iter().any(|s| {
        s.chars()
            .any(|c| matches!(c, ':' | '\u{FF1A}' | '\u{A789}' | '\u{2236}'))
    })
}

fn sanitize_tags(raw: &str, purity: ContentPurity) -> Vec<String> {
    let mut out = Vec::new();
    if raw.trim().is_empty() {
        return out;
    }
    // Fail closed on any unconditionally prohibited marker anywhere in the raw query.
    if marker_rating(raw).is_none() {
        return out;
    }
    let translated;
    let source = if !raw.is_ascii() {
        // Drop selectors (including percent-encoded / fullwidth colons) before translation.
        let terms = raw
            .split_whitespace()
            .filter(|t| !contains_colon_or_encoded(t))
            .collect::<Vec<_>>();
        translated = crate::search::wallhaven_translate(&terms.join(" "));
        translated.as_str()
    } else {
        raw
    };
    for token in source.split_whitespace() {
        if out.len() >= MAX_USER_TAGS {
            break;
        }
        if let Some(clean) = sanitize_ascii_tag(token, purity) {
            if !out.iter().any(|t: &String| t.eq_ignore_ascii_case(&clean)) {
                out.push(clean);
            }
        }
    }
    out
}

fn sanitize_ascii_tag(token: &str, purity: ContentPurity) -> Option<String> {
    if contains_colon_or_encoded(token) {
        return None;
    }
    // Inspect the raw token (including percent-encoded/hyphenated forms) before stripping `%`.
    if !purity.allows(marker_rating(token)?) {
        return None;
    }
    // Keep printable non-delimiter booru tag characters only; prevents query/tag injection.
    let cleaned: String = token
        .chars()
        .filter(|c| {
            c.is_ascii_graphic()
                && !matches!(
                    c,
                    '&' | '?' | '#' | '%' | '\\' | '"' | '\'' | '<' | '>' | '`' | ';'
                )
        })
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let stripped = cleaned.trim_start_matches(['-', '+', '~']);
    if stripped.is_empty() || stripped.contains(':') || stripped.len() > MAX_TAG_BYTES {
        return None;
    }
    if !purity.allows(marker_rating(stripped)?) {
        return None;
    }
    Some(stripped.to_string())
}

/// One typed page of Konachan landscape wallpapers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonachanPage {
    /// Filtered landscape wallpaper items.
    pub items: Vec<ByokItem>,
    /// 1-based page number.
    pub page: u16,
    /// True when the server returned a full page and another page may exist.
    pub has_more: bool,
    /// Number of raw posts returned by the API before client-side landscape/rating filtering.
    pub raw_count: usize,
}

impl KonachanPage {
    /// Convert into the unified [`SourcePage`] facade struct.
    pub fn into_source_page(self) -> SourcePage {
        SourcePage {
            source: ExtraSourceKind::Konachan,
            items: self.items,
            page: self.page,
            has_more: self.has_more,
            total: None,
        }
    }
}

/// Non-blocking fair-use rate limiter enforcing `<= 1 req/s` for Konachan.
///
/// The mutex is only held for timestamp updates and is NEVER held across network I/O or sleeps.
#[derive(Debug, Default)]
pub struct KonachanRateLimiter {
    last_request: Option<Instant>,
    cooldown_until: Option<Instant>,
}

impl KonachanRateLimiter {
    /// Reserve a request slot at `now` without blocking. Returns `Err(wait)` if throttled.
    pub fn try_reserve_at(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(until) = self.cooldown_until {
            if now < until {
                return Err(until.saturating_duration_since(now));
            }
            self.cooldown_until = None;
        }
        if let Some(last) = self.last_request {
            let elapsed = now.duration_since(last);
            if elapsed < MIN_INTERVAL {
                return Err(MIN_INTERVAL - elapsed);
            }
        }
        self.last_request = Some(now);
        Ok(())
    }

    /// Record HTTP 429/503 cooldown after a completed request.
    pub fn record_status(&mut self, now: Instant, status: u16) {
        if status == 429 || status == 503 {
            self.cooldown_until = Some(now + RATE_LIMIT_COOLDOWN);
        }
    }

    /// Clear recorded timestamps and cooldowns.
    pub fn reset(&mut self) {
        self.last_request = None;
        self.cooldown_until = None;
    }
}

static GLOBAL_LIMITER: Mutex<KonachanRateLimiter> = Mutex::new(KonachanRateLimiter {
    last_request: None,
    cooldown_until: None,
});

fn lock_global_limiter() -> MutexGuard<'static, KonachanRateLimiter> {
    GLOBAL_LIMITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_limiter(limiter: &Mutex<KonachanRateLimiter>) -> MutexGuard<'_, KonachanRateLimiter> {
    limiter
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Acquire the process-wide Konachan rate limiter (recovering cleanly from poison) and execute `f`.
pub fn with_global_rate_limiter<R>(f: impl FnOnce(&mut KonachanRateLimiter) -> R) -> R {
    let mut guard = lock_global_limiter();
    f(&mut guard)
}

/// Opt-in Konachan client with non-blocking `1 req/s` fair-use rate limiting.
#[derive(Debug)]
pub struct KonachanClient {
    opt_in: bool,
    limiter: Option<Arc<Mutex<KonachanRateLimiter>>>,
}

impl KonachanClient {
    /// Construct a Konachan client. Refuses requests unless `opt_in == true`.
    pub fn new(opt_in: bool) -> Result<Self, CatalogError> {
        if !opt_in {
            return Err(CatalogError::License(
                "Konachan is off by default: explicit opt-in to Unverified Community Source required"
                    .into(),
            ));
        }
        Ok(Self { opt_in, limiter: None })
    }

    /// Construct a client bound to an isolated rate limiter for deterministic testing.
    pub fn with_limiter(
        opt_in: bool,
        limiter: Arc<Mutex<KonachanRateLimiter>>,
    ) -> Result<Self, CatalogError> {
        let mut client = Self::new(opt_in)?;
        client.limiter = Some(limiter);
        Ok(client)
    }

    /// Fetch a page of landscape wallpapers at the requested purity.
    pub fn fetch(
        &self,
        fetcher: &mut dyn HttpFetcher,
        query: &KonachanQuery,
    ) -> Result<KonachanPage, CatalogError> {
        if !self.opt_in {
            return Err(CatalogError::License(
                "Konachan opt-in is required before fetching".into(),
            ));
        }
        if query.unmatched_tags {
            // Non-empty user query produced zero valid tags: never fall back to an unfiltered feed.
            return Ok(KonachanPage {
                items: Vec::new(),
                page: query.page.max(1),
                has_more: false,
                raw_count: 0,
            });
        }
        let url = query.url();
        if !is_allowed_host(&url, &KONACHAN_API_HOSTS) {
            return Err(CatalogError::Url(
                "Konachan: URL rejected by host allowlist".into(),
            ));
        }

        // Reserve rate-limit slot and release mutex BEFORE network I/O.
        let reserve = match &self.limiter {
            Some(custom) => lock_limiter(custom).try_reserve_at(Instant::now()),
            None => lock_global_limiter().try_reserve_at(Instant::now()),
        };
        if let Err(wait) = reserve {
            let ms = wait.as_millis().max(1);
            return Err(CatalogError::Fetch(format!(
                "Konachan: rate limit active, retry after {ms}ms"
            )));
        }

        let req = FetchRequest::get(&url, MAX_RESPONSE_BYTES)
            .with_header("User-Agent", USER_AGENT)
            .with_header("Accept", "application/json");
        let resp = fetcher.fetch(&req)?;

        match &self.limiter {
            Some(custom) => lock_limiter(custom).record_status(Instant::now(), resp.status),
            None => lock_global_limiter().record_status(Instant::now(), resp.status),
        }

        if resp.status == 429 || resp.status == 503 {
            return Err(CatalogError::Fetch(format!(
                "Konachan: HTTP {} rate limited",
                resp.status
            )));
        }
        if resp.status != 200 {
            return Err(CatalogError::Fetch(format!(
                "Konachan: HTTP {}",
                resp.status
            )));
        }
        if !resp.final_url.is_empty() && !is_allowed_host(&resp.final_url, &KONACHAN_API_HOSTS) {
            return Err(CatalogError::Url(
                "Konachan: redirect host rejected by allowlist".into(),
            ));
        }
        if resp.body.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(CatalogError::SizeCap {
                cap: MAX_RESPONSE_BYTES,
                got: resp.body.len() as u64,
            });
        }
        parse_posts(&resp.body, query)
    }
}

/// Parse a Konachan `post.json` JSON array into a filtered [`KonachanPage`].
pub fn parse_posts(body: &[u8], query: &KonachanQuery) -> Result<KonachanPage, CatalogError> {
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_RESPONSE_BYTES,
            got: body.len() as u64,
        });
    }
    let root = json::parse(body)?;
    let posts = root
        .as_array()
        .ok_or_else(|| CatalogError::Invalid("Konachan response must be a JSON array".into()))?;
    if posts.len() > MAX_POSTS_PER_PAGE {
        return Err(CatalogError::Invalid(
            "Konachan response exceeds maximum posts per page".into(),
        ));
    }

    let min_w = query.min_width.clamp(DEFAULT_MIN_WIDTH, MAX_DIM);
    let min_h = query.min_height.clamp(DEFAULT_MIN_HEIGHT, MAX_DIM);
    let nsfw_only = query.purity == ContentPurity::Nsfw && query.nsfw_only;
    let mut items = Vec::new();
    for post in posts {
        if let Some(item) = parse_post(post, min_w, min_h, query.purity, nsfw_only) {
            if !items.iter().any(|existing: &ByokItem| existing.id == item.id) {
                items.push(item);
            }
        }
    }

    let limit = query.limit.clamp(1, 100) as usize;
    Ok(KonachanPage {
        items,
        page: query.page.max(1),
        has_more: posts.len() >= limit,
        raw_count: posts.len(),
    })
}

fn parse_post(
    post: &Value,
    min_w: u32,
    min_h: u32,
    purity: ContentPurity,
    nsfw_only: bool,
) -> Option<ByokItem> {
    let rating = match post.str_field("rating")? {
        "s" => ContentRating::Sfw,
        "q" => ContentRating::Sketchy,
        "e" => ContentRating::Nsfw,
        _ => return None,
    };
    if !purity.allows(rating) || (nsfw_only && rating != ContentRating::Nsfw) {
        return None;
    }
    if let Some(status) = post.str_field("status") {
        if status != "active" {
            return None;
        }
    }
    if post.get("is_held").and_then(Value::as_bool) == Some(true) {
        return None;
    }

    let id = post.get("id").and_then(Value::as_u64)?;
    if id == 0 {
        return None;
    }
    let width = u32::try_from(post.get("width")?.as_u64()?).ok()?;
    let height = u32::try_from(post.get("height")?.as_u64()?).ok()?;
    if width < min_w || height < min_h || width <= height || width > MAX_DIM || height > MAX_DIM {
        return None;
    }
    if let Some(file_size) = post.get("file_size").and_then(Value::as_u64) {
        if file_size > IMAGE_MAX_BYTES {
            return None;
        }
    }

    let master_url = post
        .str_field("file_url")
        .filter(|u| is_konachan_asset_url(u))
        .or_else(|| post.str_field("jpeg_url").filter(|u| is_konachan_asset_url(u)))?;
    let thumb_url = post
        .str_field("sample_url")
        .filter(|u| is_konachan_asset_url(u))
        .or_else(|| post.str_field("preview_url").filter(|u| is_konachan_asset_url(u)))
        .unwrap_or(master_url);

    let tags_raw = match post.get("tags") {
        Some(tags) => tags.as_str()?,
        None => "",
    };
    // Inspect every tag before limiting the display title, even on misrated posts.
    if !purity.allows(marker_rating(tags_raw)?) {
        return None;
    }
    let host = domain(purity);
    let title = build_title(tags_raw, id);
    let score = post
        .get("score")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.round() as i64);
    let attribution = match score {
        Some(s) => format!("{host} community upload #{id} (score {s}, unverified opt-in)"),
        None => format!("{host} community upload #{id} (unverified opt-in)"),
    };

    Some(ByokItem {
        rating,
        id: format!("konachan-{id}"),
        title,
        master_url: master_url.to_string(),
        thumb_url: thumb_url.to_string(),
        width,
        height,
        source: KONACHAN_SOURCE.to_string(),
        page_url: format!("https://{host}/post/show/{id}"),
        license: KONACHAN_LICENSE.to_string(),
        attribution,
        // Opt-in unverified community tier; never Origin::Builtin.
        origin: Origin::OptInKonachan,
    })
}

fn build_title(tags: &str, id: u64) -> String {
    let mut words = Vec::new();
    for tag in tags.split_whitespace() {
        if words.len() >= 4 {
            break;
        }
        if tag.contains(':') {
            continue;
        }
        let clean = strip_html(&tag.replace('_', " "));
        if !clean.is_empty() {
            words.push(clean);
        }
    }
    if words.is_empty() {
        format!("Konachan Wallpaper {id}")
    } else {
        truncate_utf8(&words.join(", "), 120)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use crate::url::is_api_url;

    fn post(id: u32, rating: &str, tags: &str) -> String {
        format!(
            r#"{{"id":{id},"rating":"{rating}","tags":"{tags}","width":1920,"height":1080,
                    "file_url":"https://konachan.com/image/{id}.jpg"}}"#
        )
    }

    #[test]
    fn routes_filters_and_preserves_server_ratings() {
        let body = format!(
            "[{}]",
            [
                post(1, "s", "city"),
                post(2, "q", "ecchi"),
                post(3, "e", "explicit"),
                post(4, "unknown", "city"),
            ]
            .join(",")
        );
        let ratings = [
            ContentRating::Sfw,
            ContentRating::Sketchy,
            ContentRating::Nsfw,
        ];
        for (purity, host, selector, count) in [
            (ContentPurity::Sfw, "konachan.net", "rating%3Asafe+", 1),
            (
                ContentPurity::Sketchy,
                "konachan.com",
                "-rating%3Aexplicit+",
                2,
            ),
            (ContentPurity::Nsfw, "konachan.com", "", 3),
        ] {
            let mut query = KonachanQuery::new_with_purity(
                "rating:explicit -RaTiNg:safe +rating:q ~rating:e city",
                1,
                purity,
            );
            assert_eq!(query.user_tags, ["city"]);
            assert!(KonachanQuery::new_with_purity("rating:e -rating:s", 1, purity).unmatched_tags);
            let url = query.url();
            query.user_tags.push("-rating:explicit rating:e".into());
            assert_eq!(query.url(), url);
            assert!(url.starts_with(&format!("https://{host}/post.json?tags={selector}width")));
            assert!(is_api_url(&url));
            assert!(!is_api_url(&url.replace("https:", "http:")));
            assert!(!is_api_url(&url.replace(host, "konachan.com.evil")));
            let mut fetcher = MemoryFetcher::default();
            fetcher.insert(&url, 200, body.as_bytes().to_vec());
            let client = KonachanClient::with_limiter(true, Arc::default()).unwrap();
            let page = client.fetch(&mut fetcher, &query).unwrap();
            let actual: Vec<_> = page.items.iter().map(|item| item.rating).collect();
            assert_eq!(actual, ratings[..count]);
            assert!(page
                .items
                .iter()
                .all(|i| i.page_url.starts_with(&format!("https://{host}/"))));
        }
    }

    #[test]
    fn blocks_forbidden_tags_beyond_display_limit_and_rechecks_misrated_posts() {
        for purity in [
            ContentPurity::Sfw,
            ContentPurity::Sketchy,
            ContentPurity::Nsfw,
        ] {
            for banned in [
                "loli", "SHOTA", "cub", "child", "underage", "gore", "guro", "scat", "tag_loli",
            ] {
                let query = KonachanQuery::new_with_purity(banned, 1, purity);
                assert!(query.unmatched_tags);
                let body = format!(
                    "[{}]",
                    post(1, "s", &format!("{}{banned}", "city ".repeat(70)))
                );
                assert!(parse_posts(body.as_bytes(), &query)
                    .unwrap()
                    .items
                    .is_empty());
            }
            let query = KonachanQuery::new_with_purity("аниме rating:e -rating:s", 1, purity);
            assert_eq!(query.user_tags, ["anime"]);
            for (tag, minimum) in [
                ("questionable", ContentRating::Sketchy),
                ("nude", ContentRating::Nsfw),
            ] {
                let body = format!("[{}]", post(1, "s", tag));
                let page = parse_posts(body.as_bytes(), &query).unwrap();
                assert_eq!(!page.items.is_empty(), purity.allows(minimum));
                assert_eq!(
                    !sanitize_tags(tag, purity).is_empty(),
                    purity.allows(minimum)
                );
            }
        }
        assert_eq!(
            build_title("rating:s order:score night_sky &amp; stars", 42),
            "night sky, &, stars"
        );

        // Homoglyph, separator, leetspeak, and percent-encoded bans + selectors must fail closed.
        for bad in ["l\u{043e}li", "l-o-l-i", "l0l1", "%6c%6f%6c%69", "rating%3Aexplicit", "rating\u{ff1a}e"] {
            let q = KonachanQuery::new_with_purity(bad, 1, ContentPurity::Nsfw);
            assert!(q.unmatched_tags, "expected unmatched/blocked for {bad:?}");
        }
        let obfuscated_post = format!("[{}]", post(9, "s", "city l\u{043e}li"));
        assert!(parse_posts(
            obfuscated_post.as_bytes(),
            &KonachanQuery::new_with_purity("city", 1, ContentPurity::Nsfw),
        )
        .unwrap()
        .items
        .is_empty());
    }

    #[test]
    fn nsfw_only_requests_explicit_posts_and_fails_closed_below_nsfw() {
        let sfw_q = KonachanQuery::new_with_purity("city", 1, ContentPurity::Sfw).with_nsfw_only(true);
        assert!(!sfw_q.nsfw_only, "nsfw_only must stay false on SFW");
        let sk_q = KonachanQuery::new_with_purity("city", 1, ContentPurity::Sketchy).with_nsfw_only(true);
        assert!(!sk_q.nsfw_only, "nsfw_only must stay false on Sketchy");

        let nsfw_q = KonachanQuery::new_with_purity("city", 1, ContentPurity::Nsfw).with_nsfw_only(true);
        assert!(nsfw_q.nsfw_only);
        let url = nsfw_q.url();
        assert!(
            url.starts_with("https://konachan.com/post.json?tags=rating%3Aexplicit+"),
            "expected rating:explicit on konachan.com, got {url}"
        );

        let body = format!(
            "[{}]",
            [
                post(10, "s", "city"),
                post(11, "q", "ecchi"),
                post(12, "e", "explicit"),
            ]
            .join(",")
        );
        let page = parse_posts(body.as_bytes(), &nsfw_q).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, "konachan-12");
        assert_eq!(page.items[0].rating, ContentRating::Nsfw);
    }
}
