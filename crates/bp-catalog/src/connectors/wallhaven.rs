//! Opt-in Wallhaven v1 API. All requests run on a worker via a bounded, no-redirect transport.
#![forbid(unsafe_code)]

use super::byok::{ByokItem, WALLHAVEN_LICENSE, WALLHAVEN_SOURCE};
use crate::json::{self, Value};
use crate::search::{Aspect, Kind, Query, Resolution, SearchItem, SearchOutcome, Term};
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
    /// Top list.
    Toplist,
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

    fn category(&self) -> Category {
        if self.query.anime {
            Category::Anime
        } else {
            self.category
        }
    }

    fn anchor(&self) -> Option<&Term> {
        self.query
            .terms()
            .iter()
            .max_by_key(|t| (t.name != "anime", t.tag_id.is_some(), t.entity))
    }

    fn needs_proof(&self) -> bool {
        self.query.terms().len() > 1 || self.anchor().is_some_and(|t| t.tag_id.is_none())
    }

    /// Build a public URL. Tag anchors are emitted only from the verified table.
    pub fn url(&self) -> String {
        let q = self
            .anchor()
            .map(|t| match t.tag_id {
                Some(id) => format!("id:{id}"),
                None => encode_query(&t.name),
            })
            .unwrap_or_default();
        let sorting = match self.sorting {
            Sorting::Newest => "date_added",
            Sorting::Relevance => "relevance",
            Sorting::Favorites => "favorites",
            Sorting::Toplist => "toplist",
        };
        let mut url = format!(
            "{API}/search?q={q}&categories={}&purity={}&sorting={sorting}&page={}",
            self.category().mask(),
            self.purity.mask(),
            self.page.max(1)
        );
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

    fn possible(&self) -> bool {
        !self.query.conflict
            && self.query.kind.is_none_or(|k| k == Kind::Image)
            && (!self.query.anime || matches!(self.category, Category::All | Category::Anime))
    }

    fn parse(&self, body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
        let root = json::parse(body)?;
        let data = root
            .get("data")
            .and_then(Value::as_array)
            .filter(|d| d.len() <= 24)
            .ok_or_else(|| invalid("invalid search page"))?;
        if data.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(term) = self.anchor().filter(|t| t.tag_id.is_some()) {
            let query = root.get("meta").and_then(|v| v.get("query"));
            if query.and_then(|v| id_number(v, "id")) != term.tag_id
                || !query
                    .and_then(|v| v.str_field("tag"))
                    .is_some_and(|tag| term.matches(tag))
            {
                return Err(invalid("unverified tag anchor"));
            }
        }
        let mut items = Vec::new();
        for row in data {
            if row.get("tags").is_some() && !self.tags_match(row) {
                continue;
            }
            if let Some(item) = self.card(row) {
                if !items.iter().any(|other: &ByokItem| other.id == item.id) {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }

    fn card(&self, row: &Value) -> Option<ByokItem> {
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
        let metadata = SearchItem {
            width,
            height,
            kind: Kind::Image,
            category: row.str_field("category"),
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
        Some(ByokItem {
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
        })
    }

    fn proof(&self, item: &ByokItem, body: &[u8]) -> Result<bool, CatalogError> {
        let root = json::parse(body)?;
        let detail = root.get("data").ok_or_else(|| invalid("missing detail"))?;
        if self.card(detail).as_ref() != Some(item) {
            return Ok(false);
        }
        Ok(self.tags_match(detail))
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
            Err(failure("cancelled"))
        }
    }
}

/// Opaque candidates. Obtain displayable items only with Client::verify.
pub struct Page {
    job: Job,
    items: Vec<ByokItem>,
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
        let mut limiter = loop {
            let mut gate = LIMIT
                .lock()
                .map_err(|_| failure("rate limiter unavailable"))?;
            if let Some(j) = job {
                j.check()?;
            }
            let delay = gate.reserve(Instant::now())?;
            if delay.is_zero() {
                break gate;
            }
            drop(gate);
            std::thread::sleep(delay);
        };
        let (response, retry) = transport
            .get(&req)
            .map_err(|e| sanitize_transport_error(e, self.key.as_deref()))?;
        match response.status {
            401 => {
                self.key = None;
                self.cache.clear();
                self.owner = Arc::new(());
                return Err(failure("HTTP 401"));
            }
            429 => {
                limiter.cooldown = Some((Instant::now(), retry.unwrap_or(MINUTE).max(SPACING)));
                return Err(failure("HTTP 429"));
            }
            200 => {}
            status => return Err(failure(&format!("HTTP {status}"))),
        }
        drop(limiter);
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
        std::thread::sleep(job.ready.saturating_duration_since(Instant::now()));
        job.check()?;
        let items = if job.search.possible() && job.search.query.dark.is_none() {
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

    /// Verify a visible position. Wrong, stale and incomplete proofs never produce a card.
    pub fn verify(
        &mut self,
        transport: &mut dyn Transport,
        page: &Page,
        index: usize,
    ) -> Result<Option<ByokItem>, CatalogError> {
        page.job.check()?;
        if !Arc::ptr_eq(&self.owner, &page.owner) {
            return Err(invalid("expired session"));
        }
        let item = page
            .items
            .get(index)
            .ok_or_else(|| invalid("invalid candidate position"))?;
        let search = &page.job.search;
        if search.needs_proof() {
            let url = format!("{API}/w/{}", item.id.trim_start_matches("wallhaven-"));
            let body = self.request(transport, &url, Some(&page.job))?;
            if !search.proof(item, &body)? {
                return Ok(None);
            }
        }
        page.job.check()?;
        Ok(Some(item.clone()))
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
            if let Some(item) = self.verify(transport, &page, index)? {
                items.push(item);
            }
        }
        Ok(SearchOutcome::from_verified(items, true))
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
    legacy_query("", 1).parse(body)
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
    fn metadata_must_prove_exact_id_and_name() {
        let s = Search::new("гоку", 1);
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
        assert_eq!(cards[0].id, "wallhaven-abc123");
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
        let search = Search::new("гоку аниме", 1);
        let item = search.card(&json::parse(CARD.as_bytes()).unwrap()).unwrap();
        let detail = CARD.replace(
            "}",
            r#","tags":[{"id":17286,"name":"Son Goku"},{"id":1,"name":"anime"}]}"#,
        );
        let body = format!(r#"{{"data":{detail}}}"#);
        assert!(search.proof(&item, body.as_bytes()).unwrap());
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
                !search
                    .proof(&item, body.replace(from, to).as_bytes())
                    .unwrap(),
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

        let mut client = Client::new(true, Some("wh_secret_987654")).unwrap();
        let mut t = FailingTransport("host HTTP error (-3): tls handshake failed with wh_secret_987654");
        let got = client
            .request(&mut t, "https://wallhaven.cc/api/v1/tag/1", None)
            .unwrap_err()
            .to_string();
        assert!(got.contains("tls handshake failed"), "expected detail in: {got}");
        assert!(!got.contains("wh_secret_987654"), "secret leaked in: {got}");
    }
}
