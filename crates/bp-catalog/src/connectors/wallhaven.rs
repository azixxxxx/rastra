//! Opt-in Wallhaven v1 API. All requests run on a worker via a bounded, no-redirect transport.
//! Instant native-style search: natural multi-word `q=` pass-through (with a non-blocking RU->EN
//! helper), 1 single `/search` request per page, `0` `/w/{id}` proof calls by default, and an
//! opt-in `exact_tags` toggle for strict tag proof.
#![forbid(unsafe_code)]

use super::byok::{ByokItem, WALLHAVEN_LICENSE, WALLHAVEN_SOURCE};
use crate::json::{self, Value};
use crate::search::{Aspect, Kind, Query, Resolution, SearchItem, SearchOutcome};
use crate::url::{encode_query, is_allowed_host};
use crate::{CatalogError, FetchRequest, FetchResponse, HttpFetcher, Origin};
use std::collections::VecDeque;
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

/// Allowed source categories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    /// All recognized categories.
    #[default]
    All,
    /// General only.
    General,
    /// Anime only.
    Anime,
    /// People only.
    People,
}

impl Category {
    fn mask(self) -> &'static str {
        match self {
            Self::All => "111",
            Self::General => "100",
            Self::Anime => "010",
            Self::People => "001",
        }
    }
}

/// Additional purity levels require authenticated opt-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purity {
    /// SFW only.
    #[default]
    Safe,
    /// SFW and sketchy.
    IncludeSketchy,
    /// SFW, sketchy and NSFW.
    IncludeNsfw,
}

impl Purity {
    fn mask(self) -> &'static str {
        match self {
            Self::Safe => "100",
            Self::IncludeSketchy => "110",
            Self::IncludeNsfw => "111",
        }
    }
    fn allows(self, value: &str) -> bool {
        match value {
            "sfw" => true,
            "sketchy" => self != Self::Safe,
            "nsfw" => self == Self::IncludeNsfw,
            _ => false,
        }
    }
}

/// Server-side ordering of candidates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sorting {
    /// Recently added.
    #[default]
    Newest,
    /// Wallhaven relevance.
    Relevance,
    /// Favorites count.
    Favorites,
    /// Top list (default `1M` range).
    Toplist,
    /// Hot / trending.
    Hot,
    /// Random order.
    Random,
}

impl Sorting {
    fn param(self) -> &'static str {
        match self {
            Self::Newest => "date_added",
            Self::Relevance => "relevance",
            Self::Favorites => "favorites",
            Self::Toplist => "toplist",
            Self::Hot => "hot",
            Self::Random => "random",
        }
    }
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
        Self {
            query: Query::parse(text),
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

    fn category(&self) -> Category {
        if self.query.anime && matches!(self.category, Category::All | Category::Anime) {
            Category::Anime
        } else {
            self.category
        }
    }

    fn needs_proof(&self) -> bool {
        self.query.exact_tags()
    }

    /// Natural query text sent to Wallhaven `q=`. Uses the RU->EN translated natural query when
    /// available, otherwise reconstructs all query terms (never a single anchor word).
    fn q_text(&self) -> String {
        if self.query.exact_tags() {
            let mut parts: Vec<String> = Vec::new();
            for term in self.query.terms() {
                match term.tag_id {
                    Some(id) => parts.push(format!("id:{id}")),
                    None => parts.push(term.name.clone()),
                }
            }
            parts.sort();
            return parts.join(" ");
        }
        if !self.query.wallhaven_query().is_empty() {
            return self.query.wallhaven_query().to_string();
        }
        let mut parts: Vec<String> = Vec::new();
        for term in self.query.terms() {
            parts.push(term.name.clone());
        }
        parts.sort();
        parts.join(" ")
    }

    /// Build a public URL. Natural multi-word queries are passed directly to `q=`.
    pub fn url(&self) -> String {
        let q = encode_query(&self.q_text());
        let mut url = format!(
            "{API}/search?q={q}&categories={}&purity={}&sorting={}&page={}",
            self.category().mask(),
            self.purity.mask(),
            self.sorting.param(),
            self.page.max(1)
        );
        if self.sorting == Sorting::Toplist {
            url.push_str(&format!("&topRange={DEFAULT_TOP_RANGE}"));
        }
        if let Some(size) = self.query.resolution {
            let (w, h) = size.dimensions();
            url.push_str(&format!("&atleast={w}x{h}"));
        }
        if let Some(aspect) = self.query.aspect {
            url.push_str(match aspect {
                Aspect::Wide => "&ratios=16x9",
                Aspect::Tall => "&ratios=16x10",
                Aspect::Ultrawide => "&ratios=21x9",
            });
        }
        if let Some(rgb) = self.query.color {
            url.push_str(&format!("&colors={rgb:06x}"));
        }
        url
    }

    /// Single source of truth: can this query be served by Wallhaven at all?
    fn possible(&self) -> bool {
        !self.query.conflict
            && self.query.kind.is_none_or(|k| k == Kind::Image)
            && self.query.dark.is_none()
            && (!self.query.anime || matches!(self.category, Category::All | Category::Anime))
    }

    fn parse(&self, body: &[u8]) -> Result<Vec<Candidate>, CatalogError> {
        let root = json::parse(body)?;
        let data = root
            .get("data")
            .and_then(Value::as_array)
            .filter(|d| d.len() <= MAX_PAGE_ROWS)
            .ok_or_else(|| invalid("invalid search page"))?;
        // Pinned tag anchors (opt-in exact_tags mode) must verify `meta.query` even on empty pages.
        if self.needs_proof() {
            if let Some(term) = self.query.terms().iter().find(|t| t.tag_id.is_some()) {
                let query = root.get("meta").and_then(|v| v.get("query"));
                if query.and_then(|v| id_number(v, "id")) != term.tag_id
                    || !query
                        .and_then(|v| v.str_field("tag"))
                        .is_some_and(|tag| term.matches(tag))
                {
                    return Err(invalid("unverified tag anchor"));
                }
            }
        }
        if data.is_empty() {
            return Ok(Vec::new());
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
        Ok(items)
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
        let category = match row.str_field("category")? {
            "general" => Category::General,
            "anime" => Category::Anime,
            "people" => Category::People,
            _ => return None,
        };
        if (self.category() != Category::All && self.category() != category)
            || !self.purity.allows(row.str_field("purity")?)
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
        let category_name = match category {
            Category::General => "general",
            Category::Anime => "anime",
            Category::People => "people",
            Category::All => "general",
        };
        let metadata = SearchItem {
            width,
            height,
            kind: Kind::Image,
            category: Some(category_name),
            colors: &colors,
            luma: None,
            tags: &[],
        };
        if !self.query.filters(&metadata) {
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
        if let Some(arr) = row.get("tags").and_then(Value::as_array) {
            for tag in arr.iter().take(64) {
                if let Some(name) = tag.str_field("name").filter(|n| n.len() <= 256) {
                    tags.push(name.to_string());
                }
            }
        }
        Some(Candidate {
            item: ByokItem {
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
    /// Verified item.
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

fn invalid(message: &str) -> CatalogError {
    CatalogError::Invalid(format!("Wallhaven: {message}"))
}
fn failure(message: &str) -> CatalogError {
    CatalogError::Fetch(format!("Wallhaven: {message}"))
}

fn sanitize_transport_error(err: CatalogError, key: Option<&str>) -> CatalogError {
    let mut detail = err.to_string();
    if let Some(secret) = key.filter(|s| !s.is_empty()) {
        detail = detail.replace(secret, "[REDACTED]");
        // Case-insensitive fallback for transformed copies of the secret.
        let lower_detail = detail.to_ascii_lowercase();
        let lower_secret = secret.to_ascii_lowercase();
        if let Some(pos) = lower_detail.find(&lower_secret) {
            let end = pos + secret.len();
            if detail.is_char_boundary(pos) && detail.is_char_boundary(end) {
                detail.replace_range(pos..end, "[REDACTED]");
            }
        }
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("x-api-key")
        || lower.contains("authorization")
        || detail.contains('\r')
        || detail.contains('\n')
    {
        let mut clean = String::with_capacity(detail.len());
        for line in detail.lines() {
            let ll = line.to_ascii_lowercase();
            let piece = if ll.contains("x-api-key") || ll.contains("authorization") {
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

impl Client {
    /// Refuse a disabled source before constructing any request.
    pub fn new(enabled: bool, key: Option<&str>) -> Result<Self, CatalogError> {
        if !enabled {
            return Err(CatalogError::License("Wallhaven is off by default: explicit opt-in to Unverified Community Source required".into()));
        }
        if key.is_some_and(|s| {
            s.is_empty()
                || s.len() > 128
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }) {
            return Err(invalid("invalid API key format"));
        }
        Ok(Self {
            key: key.map(str::to_owned),
            cache: VecDeque::new(),
            owner: Arc::new(()),
        })
    }

    /// False after a 401. Re-enable only by explicit credential replacement.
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
        if job.is_some_and(|j| j.search.purity != Purity::Safe) && !self.authenticated() {
            return Err(invalid("additional purity levels require authentication"));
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
                gate.cooldown = Some((Instant::now(), retry.unwrap_or(MINUTE).max(SPACING)));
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
        let items = if job.search.possible() {
            let body = self.request(transport, &job.search.url(), Some(&job))?;
            job.search.parse(&body)?
        } else {
            Vec::new()
        };
        job.check()?;
        Ok(Page {
            job,
            items,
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
        .map(|cards| cards.into_iter().map(|c| c.item).collect())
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
        let cards = s.parse(body.as_bytes()).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].item.id, "wallhaven-abc123");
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

        // Case-transformed secret copies are also redacted.
        let upper = sanitize_transport_error(
            CatalogError::Fetch("failed for WH_SECRET_987654".into()),
            Some("wh_secret_987654"),
        )
        .to_string();
        assert!(!upper.to_ascii_lowercase().contains("wh_secret_987654"), "got: {upper}");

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
}
