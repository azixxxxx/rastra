//! Konachan.net zero-key opt-in community connector (`Anime, Scenery, JDM/Cars`).
//!
//! Fetches `https://konachan.net/post.json` with strict SFW (`rating:safe`), desktop landscape
//! filtering (`width >= 1920 && height >= 1080 && width > height`), non-blocking fair-use rate
//! limiting (`1 req/s`), and descriptive `User-Agent`. Third-party artist copyrights are
//! unverified, so items are opt-in only and never enter the built-in MIT catalog.

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::connectors::byok::ByokItem;
use crate::connectors::truncate_utf8;
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher, IMAGE_MAX_BYTES};
use crate::index::MAX_DIM;
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{encode_query, is_allowed_host, is_konachan_asset_url, KONACHAN_HOSTS};
use crate::{ExtraSourceKind, SourcePage};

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

const BLOCKED_TAGS: [&str; 12] = [
    "nsfw",
    "explicit",
    "questionable",
    "hentai",
    "nude",
    "ecchi",
    "r18",
    "r-18",
    "ero",
    "gore",
    "loli",
    "shota",
];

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

/// Typed Konachan.net query builder that always enforces `rating:safe` and `width:>=1920`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonachanQuery {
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
        let user_tags = sanitize_user_tags(raw_tags);
        let unmatched_tags = !raw_tags.trim().is_empty() && user_tags.is_empty();
        Self {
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

    /// Build the verified HTTPS `post.json` URL with safe per-tag percent encoding.
    pub fn url(&self) -> String {
        let min_w = self.min_width.clamp(DEFAULT_MIN_WIDTH, MAX_DIM);
        let min_h = self.min_height.clamp(DEFAULT_MIN_HEIGHT, MAX_DIM);
        let mut tags = Vec::with_capacity(4 + MAX_USER_TAGS);
        tags.push("rating:safe".to_string());
        tags.push(format!("width:>={min_w}"));
        tags.push(self.sort.tag().to_string());
        if min_h > 0 {
            tags.push(format!("height:>={min_h}"));
        }

        let base_len = tags.len();
        for raw in &self.user_tags {
            for clean in sanitize_user_tags(raw) {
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
            "{API_BASE}?tags={encoded_tags}&limit={}&page={}",
            self.limit.clamp(1, 100),
            self.page.max(1)
        )
    }
}

/// Sanitize user-supplied tags: translate non-ASCII queries, strip injection characters and
/// leading `-`/`+`/`~`, reject any meta-tag selector (`:`), drop explicit keywords, and cap
/// both tag length and count.
pub fn sanitize_user_tags(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    if raw.trim().is_empty() {
        return out;
    }
    let translated;
    let source = if !raw.is_ascii() {
        translated = crate::search::wallhaven_translate(raw);
        translated.as_str()
    } else {
        raw
    };
    for token in source.split_whitespace() {
        if out.len() >= MAX_USER_TAGS {
            break;
        }
        if let Some(clean) = sanitize_ascii_tag(token) {
            if !out.iter().any(|t: &String| t.eq_ignore_ascii_case(&clean)) {
                out.push(clean);
            }
        }
    }
    out
}

fn sanitize_ascii_tag(token: &str) -> Option<String> {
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
    let lower = stripped.to_ascii_lowercase();
    if BLOCKED_TAGS.contains(&lower.as_str()) {
        return None;
    }
    Some(stripped.to_string())
}

/// One typed page of Konachan.net SFW landscape wallpapers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonachanPage {
    /// Filtered SFW landscape wallpaper items.
    pub items: Vec<ByokItem>,
    /// 1-based page number.
    pub page: u16,
    /// True when the server returned a full page and another page may exist.
    pub has_more: bool,
    /// Number of raw posts returned by the API before client-side landscape/SFW filtering.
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

/// Non-blocking fair-use rate limiter enforcing `<= 1 req/s` for Konachan.net.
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

/// Opt-in Konachan.net client with non-blocking `1 req/s` fair-use rate limiting.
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

    /// Fetch a page of SFW landscape wallpapers from Konachan.net.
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
        if !is_allowed_host(&url, &KONACHAN_HOSTS) {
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
        if resp.body.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(CatalogError::SizeCap {
                cap: MAX_RESPONSE_BYTES,
                got: resp.body.len() as u64,
            });
        }
        parse_posts(&resp.body, query)
    }
}

/// Parse a Konachan.net `post.json` JSON array into a filtered [`KonachanPage`].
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
    let mut items = Vec::new();
    for post in posts {
        if let Some(item) = parse_post(post, min_w, min_h) {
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

fn parse_post(post: &Value, min_w: u32, min_h: u32) -> Option<ByokItem> {
    // Strictly enforce SFW rating ("s") on every parsed post.
    if post.str_field("rating") != Some("s") {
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

    let tags_raw = post.str_field("tags").unwrap_or("");
    let tag_list: Vec<&str> = tags_raw.split_whitespace().take(64).collect();
    // Secondary SFW hygiene: reject posts carrying explicit tag markers even if misrated.
    if tag_list.iter().any(|t| {
        let lower = t.to_ascii_lowercase();
        BLOCKED_TAGS.contains(&lower.as_str())
    }) {
        return None;
    }

    let title = build_title(&tag_list, id);
    let score = post
        .get("score")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.round() as i64);
    let attribution = match score {
        Some(s) => format!("Konachan.net community upload #{id} (score {s}, unverified opt-in)"),
        None => format!("Konachan.net community upload #{id} (unverified opt-in)"),
    };

    Some(ByokItem {
        id: format!("konachan-{id}"),
        title,
        master_url: master_url.to_string(),
        thumb_url: thumb_url.to_string(),
        width,
        height,
        source: KONACHAN_SOURCE.to_string(),
        page_url: format!("https://konachan.net/post/show/{id}"),
        license: KONACHAN_LICENSE.to_string(),
        attribution,
        // Opt-in unverified community tier; never Origin::Builtin.
        origin: Origin::OptInKonachan,
    })
}

fn build_title(tags: &[&str], id: u64) -> String {
    let mut words = Vec::new();
    for tag in tags {
        if words.len() >= 4 {
            break;
        }
        let clean = tag.replace('_', " ");
        let trimmed = clean.trim();
        if !trimmed.is_empty() {
            words.push(trimmed.to_string());
        }
    }
    if words.is_empty() {
        format!("Konachan Wallpaper {id}")
    } else {
        truncate_utf8(&words.join(", "), 120)
    }
}
