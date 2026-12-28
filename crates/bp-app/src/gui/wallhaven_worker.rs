//! Non-blocking background Wallhaven live search & infinite-pagination worker
//! (`ADR-0009 §2, §4`, `ADR-0010 D6`, `ADR-0011`).
//!
//! Instant native-style search: a single `/api/v1/search` request per page with natural
//! multi-word `q=` pass-through (plus a non-blocking RU->EN helper), **zero** `/w/{id}` proof
//! calls by default, and an explicit opt-in `exact_tags` toggle.
//!
//! Distinguishes **query generation** (`append = false`, resets feed, 350 ms input debounce) from
//! **next-page append** (`append = true`, preserves generation & existing cards, zero input
//! debounce, single in-flight page request). Enforces `Redirect NEVER` and `X-API-Key`
//! host-pinned ONLY to `wallhaven.cc`.

use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::connectors::byok::ByokItem;
use bp_catalog::connectors::wallhaven::{
    Categories, Category, Client, Edits, Job, Purity, Search, Sorting, TopRange, WallhavenCard,
};
use bp_catalog::search::Resolution;
use bp_catalog::CatalogError;
use bp_host::LiveHost;

use crate::catalog_runtime::HostHttpFetcher;
use crate::gui::wake_signal::WakeSignal;

/// Timeout per Wallhaven API JSON request (`12s`).
const WALLHAVEN_TIMEOUT_MS: u32 = 12_000;
/// Maximum cards admitted per search page on the background worker.
const MAX_CARDS_PER_PAGE: usize = 24;
/// Maximum grace wait during `Drop` so window exit never stalls.
const WORKER_DROP_GRACE: Duration = Duration::from_millis(600);

/// One verified Wallhaven result card carrying real server metadata.
#[derive(Clone, Debug)]
pub struct VerifiedWallhavenCard {
    pub item: ByokItem,
    pub category: String,
    pub tags: Vec<String>,
    pub colors: Vec<u32>,
}

/// Rich typed Wallhaven search specification (`ADR-0011`).
#[derive(Clone, PartialEq, Eq)]
pub struct WallhavenSearchSpec {
    /// Raw user search text (empty for Toplist / Hot / Latest / Random feed browsing).
    pub raw_query: String,
    /// Wallhaven sorting mode (`Toplist`, `Hot`, `DateAdded`, `Views`, `Favorites`, `Random`, `Relevance`).
    pub sorting: Sorting,
    /// Time window for `Sorting::Toplist` (`1d`, `3d`, `1w`, `1M`, `3M`, `6M`, `1y`).
    pub top_range: TopRange,
    /// Independent 3-bit category bitmask (`General`, `Anime`, `People`).
    pub categories: Categories,
    /// Purity filter (`Safe` default; `IncludeSketchy` optional; `IncludeNsfw` requires `api_key`).
    pub purity: Purity,
    /// Optional minimum resolution `(width, height)`.
    pub atleast: Option<(u32, u32)>,
    /// Optional Wallhaven `ratios=` filter (e.g. `"16x9"`, `"16x10"`, `"21x9"`, `"landscape"`).
    pub ratio: Option<String>,
    /// Optional Wallhaven 29-color palette RGB (`0xRRGGBB`).
    pub color: Option<u32>,
    /// Optional personal Wallhaven API key (never printed in `Debug` output).
    pub api_key: Option<String>,
}

impl Default for WallhavenSearchSpec {
    fn default() -> Self {
        Self {
            raw_query: String::new(),
            sorting: Sorting::Toplist,
            top_range: TopRange::Month1,
            categories: Categories::ALL,
            purity: Purity::Safe,
            atleast: Some(Resolution::FullHd.dimensions()),
            ratio: None,
            color: None,
            api_key: None,
        }
    }
}

impl fmt::Debug for WallhavenSearchSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WallhavenSearchSpec")
            .field("raw_query", &self.raw_query)
            .field("sorting", &self.sorting)
            .field("top_range", &self.top_range)
            .field("categories", &self.categories)
            .field("purity", &self.purity)
            .field("atleast", &self.atleast)
            .field("ratio", &self.ratio)
            .field("color", &self.color)
            .field(
                "api_key",
                &self
                    .api_key
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl WallhavenSearchSpec {
    /// Convert this typed spec into a `bp_catalog::connectors::wallhaven::Search`.
    pub fn to_search(&self, page: u16, seed: Option<&str>, exact_tags: bool) -> Search {
        let mut search = Search::new(&self.raw_query, page.max(1));
        search.set_categories(self.categories);
        search.purity = self.purity;
        search.sorting = self.sorting;
        search.set_top_range(self.top_range);
        search.set_exact_tags(exact_tags);
        if let Some((w, h)) = self.atleast {
            search.set_atleast(Some((w, h)));
        }
        if let Some(ratio) = self.ratio.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            search.set_ratios(Some(ratio));
        }
        if let Some(rgb) = self.color {
            search.set_color(Some(rgb));
        }
        if self.sorting == Sorting::Random
            && let Some(s) = seed.map(str::trim).filter(|s| !s.is_empty())
        {
            search.set_seed(Some(s));
        }
        search
    }
}

/// Result batch delivered back to the UI thread.
#[derive(Clone, Debug)]
pub struct WallhavenUpdate {
    pub generation: u64,
    pub raw_query: String,
    pub items: Vec<VerifiedWallhavenCard>,
    #[allow(dead_code)]
    pub page: u32,
    #[allow(dead_code)]
    pub last_page: u32,
    #[allow(dead_code)]
    pub total: u64,
    #[allow(dead_code)]
    pub seed: Option<String>,
    #[allow(dead_code)]
    pub append: bool,
    #[allow(dead_code)]
    pub rate_limited: bool,
    pub status: String,
    pub done: bool,
}

struct PendingSearch {
    generation: u64,
    raw_query: String,
    append: bool,
    api_key: Option<String>,
    search: Search,
    job: Job,
}

struct SharedState {
    pending: Option<PendingSearch>,
    in_flight_generation: Option<u64>,
    shutdown: bool,
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if let Ok(mut done) = self.0.0.lock() {
            *done = true;
            self.0.1.notify_all();
        }
    }
}

/// Cancellable background Wallhaven live search & infinite-pagination worker.
pub struct WallhavenWorker {
    edits: Edits,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    tx: Sender<WallhavenUpdate>,
    rx: Receiver<WallhavenUpdate>,
    generation: u64,
    exact_tags: bool,
    default_api_key: Option<String>,
    handle: Option<JoinHandle<()>>,
}

fn normalize_key(key: Option<String>) -> Option<String> {
    key.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

impl WallhavenWorker {
    #[allow(dead_code)]
    pub fn spawn(api_key: Option<String>) -> Self {
        Self::spawn_with_wake(api_key, None)
    }

    pub(crate) fn spawn_with_wake(
        api_key: Option<String>,
        wake: Option<Arc<WakeSignal>>,
    ) -> Self {
        let default_api_key = normalize_key(api_key);
        let edits = Edits::default();
        let shared = Arc::new((
            Mutex::new(SharedState {
                pending: None,
                in_flight_generation: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<WallhavenUpdate>();
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let tx_bg = tx.clone();
        let init_key = default_api_key.clone();
        let handle = match thread::Builder::new()
            .name("rastra-wallhaven-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(shared_bg, tx_bg, init_key, wake);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn Wallhaven worker thread: {e}");
                if let Ok(mut d) = done.0.lock() {
                    *d = true;
                }
                None
            }
        };

        Self {
            edits,
            shared,
            done,
            tx,
            rx,
            generation: 0,
            exact_tags: false,
            default_api_key,
            handle,
        }
    }

    /// Update the worker's default personal Wallhaven API key (used by `schedule_with_raw`).
    #[allow(dead_code)]
    pub fn set_api_key(&mut self, api_key: Option<String>) {
        self.default_api_key = normalize_key(api_key);
    }

    /// Explicit opt-in strict `/w/{id}` tag proof toggle (default OFF = instant search).
    #[allow(dead_code)]
    pub fn set_exact_tags(&mut self, on: bool) {
        self.exact_tags = on;
    }

    /// True while a page request is queued or in-flight for the current generation.
    #[allow(dead_code)]
    pub fn is_busy(&self) -> bool {
        self.shared.0.lock().is_ok_and(|st| {
            st.pending.is_some() || st.in_flight_generation == Some(self.generation)
        })
    }

    /// True if the background worker thread failed to spawn or exited unexpectedly.
    pub fn is_dead(&self) -> bool {
        self.handle.is_none() || self.done.0.lock().is_ok_and(|d| *d)
    }

    /// Cancel any in-flight or debounced search immediately.
    pub fn cancel(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.edits.cancel();
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = None;
        }
        self.generation
    }

    /// Cancel any in-flight/debounced search and drain all buffered updates so stale results
    /// from a prior purity tier can never leak onto the UI thread.
    pub fn cancel_and_drain(&mut self) -> u64 {
        let next = self.cancel();
        while self.rx.try_recv().is_ok() {}
        next
    }

    /// Schedule a rich typed search or next-page append (`ADR-0011`).
    ///
    /// - `append == false`: starts a **new query generation** (cancels prior work, resets feed,
    ///   uses the standard `350 ms` input debounce when `page == 1` and `raw_query` is non-empty,
    ///   or immediate dispatch for empty-query feed switches).
    /// - `append == true`: preserves the **current query generation**, skips the `350 ms` input
    ///   debounce (`Edits::schedule_immediate`), and enforces a **single in-flight page request**
    ///   (duplicate scroll triggers while a page is already queued/in-flight are ignored safely).
    #[allow(dead_code)]
    pub fn schedule_page(
        &mut self,
        spec: WallhavenSearchSpec,
        page: u16,
        append: bool,
        seed: Option<String>,
    ) -> u64 {
        self.schedule_page_internal(spec, page, append, seed, false)
    }

    /// Immediate dispatch variant (skips the 350 ms input debounce, e.g. on Search Enter or Retry).
    pub fn schedule_page_immediate(
        &mut self,
        spec: WallhavenSearchSpec,
        page: u16,
        append: bool,
        seed: Option<String>,
    ) -> u64 {
        self.schedule_page_internal(spec, page, append, seed, true)
    }

    fn schedule_page_internal(
        &mut self,
        spec: WallhavenSearchSpec,
        page: u16,
        append: bool,
        seed: Option<String>,
        immediate: bool,
    ) -> u64 {
        let page_clamped = page.max(1);
        let worker_dead = self.is_dead();
        if append {
            if self.generation == 0 {
                self.generation = 1;
            }
        } else {
            self.generation = self.generation.wrapping_add(1).max(1);
        }

        let search = spec.to_search(page_clamped, seed.as_deref(), self.exact_tags);
        let gen_id = self.generation;
        let raw_owned = spec.raw_query.trim().to_string();
        let effective_key = normalize_key(spec.api_key);

        if worker_dead {
            self.send_update(WallhavenUpdate {
                generation: gen_id,
                raw_query: raw_owned,
                items: Vec::new(),
                page: 0,
                last_page: 0,
                total: 0,
                seed,
                append,
                rate_limited: false,
                status: "WALLHAVEN: WORKER UNAVAILABLE".to_string(),
                done: true,
            });
            return gen_id;
        }
        // Perform the `append` busy check and `Edits::schedule*` in a single critical section
        // so duplicate append triggers never cancel an in-flight page via TOCTOU.
        if let Ok(mut st) = self.shared.0.lock() {
            if append && (st.pending.is_some() || st.in_flight_generation == Some(gen_id)) {
                return gen_id;
            }
            let job = if immediate || append || raw_owned.is_empty() {
                self.edits.schedule_immediate(search.clone())
            } else {
                self.edits.schedule(search.clone())
            };
            st.pending = Some(PendingSearch {
                generation: gen_id,
                raw_query: raw_owned,
                append,
                api_key: effective_key,
                search,
                job,
            });
            self.shared.1.notify_all();
        }
        gen_id
    }

    /// Backward-compatible page scheduler carrying both the filter-augmented query and the raw
    /// user query.
    #[allow(dead_code)]
    pub fn schedule_with_raw(
        &mut self,
        query: &str,
        raw_query: &str,
        category: Category,
        page: u16,
    ) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        let page_clamped = page.max(1);
        let mut search = Search::new(query, page_clamped);
        search.category = category;
        search.purity = Purity::Safe;
        search.set_exact_tags(self.exact_tags);
        if query.trim().is_empty() {
            // Instant native-style toplist feed: sorting=toplist&topRange=1M&categories=111
            // &purity=100&atleast=1920x1080 in ONE request with zero /w/{id} calls.
            search.sorting = Sorting::Toplist;
            search.query.resolution = Some(Resolution::FullHd);
        } else {
            search.sorting = Sorting::Relevance;
        }
        let job = self.edits.schedule(search.clone());
        let gen_id = self.generation;
        let raw_owned = raw_query.trim().to_string();
        if self.handle.is_none() {
            // Dead spawn: never leave the UI stuck in `wallhaven_searching = true`.
            self.send_update(WallhavenUpdate {
                generation: gen_id,
                raw_query: raw_owned,
                items: Vec::new(),
                page: u32::from(page_clamped),
                last_page: 0,
                total: 0,
                seed: None,
                append: false,
                rate_limited: false,
                status: "WALLHAVEN: WORKER UNAVAILABLE".to_string(),
                done: true,
            });
            return gen_id;
        }
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = Some(PendingSearch {
                generation: gen_id,
                raw_query: raw_owned,
                append: false,
                api_key: self.default_api_key.clone(),
                search,
                job,
            });
            self.shared.1.notify_all();
        }
        gen_id
    }

    fn send_update(&self, update: WallhavenUpdate) {
        if let Err(e) = self.tx.send(update) {
            eprintln!("rastra: Wallhaven update channel closed: {e}");
        }
    }

    /// Non-blocking drain of latest update matching the current generation.
    #[allow(dead_code)]
    pub fn drain_latest(&self) -> Option<WallhavenUpdate> {
        let mut latest = None;
        while let Ok(update) = self.rx.try_recv() {
            if update.generation == self.generation {
                latest = Some(update);
            }
        }
        latest
    }

    /// Non-blocking drain of ALL updates matching the current generation in arrival order
    /// (preserves consecutive page appends without dropping intermediate pages).
    #[allow(dead_code)]
    pub fn drain_updates(&self) -> Vec<WallhavenUpdate> {
        let mut out = Vec::new();
        while let Ok(update) = self.rx.try_recv() {
            if update.generation == self.generation {
                out.push(update);
            }
        }
        out
    }
}

impl Drop for WallhavenWorker {
    fn drop(&mut self) {
        self.edits.cancel();
        if let Ok(mut st) = self.shared.0.lock() {
            st.shutdown = true;
            st.pending = None;
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = if let Ok(mut finished) = self.done.0.lock() {
            let mut wait_left = WORKER_DROP_GRACE;
            let mut ok = *finished;
            while !ok && !wait_left.is_zero() {
                let start = Instant::now();
                match self.done.1.wait_timeout(finished, wait_left) {
                    Ok((next, _)) => {
                        finished = next;
                        ok = *finished;
                        wait_left = wait_left.saturating_sub(start.elapsed());
                    }
                    Err(_) => break,
                }
            }
            ok
        } else {
            false
        };
        if exited {
            if handle.join().is_err() {
                eprintln!("rastra: Wallhaven worker panicked on shutdown");
            }
        } else {
            eprintln!("rastra: Wallhaven worker still finishing request on exit; detaching");
            drop(handle);
        }
    }
}

fn send_logged(
    tx: &Sender<WallhavenUpdate>,
    wake: Option<&Arc<WakeSignal>>,
    update: WallhavenUpdate,
) {
    if let Err(e) = tx.send(update) {
        eprintln!("rastra: Wallhaven update channel closed: {e}");
    } else if let Some(w) = wake {
        w.notify();
    }
}

fn is_rate_limit_error(err: &CatalogError) -> bool {
    let msg = err.to_string();
    msg.contains("429") || msg.to_ascii_lowercase().contains("cooldown")
}

/// Toast hygiene (`ADR-0011`): routine successful page loads return an empty status string so the
/// UI never spams `"WALLHAVEN: 24 RESULTS"` banners. Only real errors, rate limits, or non-append
/// empty results produce a user-facing status message.
fn compute_page_status(
    last_err: Option<&str>,
    verified_empty: bool,
    empty_query: bool,
    append: bool,
    key_warning: Option<&str>,
) -> String {
    if let Some(err_msg) = last_err {
        return format!("WALLHAVEN: {err_msg}");
    }
    if let Some(warn) = key_warning {
        return format!("WALLHAVEN: {warn}");
    }
    if verified_empty {
        if append {
            return String::new();
        }
        return if empty_query {
            "WALLHAVEN: TOPLIST EMPTY".to_string()
        } else {
            "WALLHAVEN: NO RESULTS".to_string()
        };
    }
    String::new()
}

fn clear_in_flight(shared: &Arc<(Mutex<SharedState>, Condvar)>) {
    if let Ok(mut st) = shared.0.lock() {
        st.in_flight_generation = None;
    }
}

fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: Sender<WallhavenUpdate>,
    api_key: Option<String>,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    let mut active_key = normalize_key(api_key);
    let mut rejected_key: Option<String> = None;
    let mut key_warning: Option<String> = None;
    let mut client = match Client::with_api_key(true, active_key.clone()) {
        Ok(c) => c,
        Err(e) => {
            if active_key.is_some() {
                key_warning = Some("INVALID API KEY".to_string());
                eprintln!("rastra: Wallhaven API key rejected ({e}); continuing without key");
                active_key = None;
            }
            match Client::new(true, None) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("rastra: Wallhaven client init failed: {e}");
                    return;
                }
            }
        }
    };

    loop {
        let pending = {
            let (lock, cv) = &*shared;
            let Ok(mut st) = lock.lock() else {
                return;
            };
            while st.pending.is_none() && !st.shutdown {
                let Ok((next, _)) = cv.wait_timeout(st, Duration::from_millis(250)) else {
                    return;
                };
                st = next;
            }
            if st.shutdown {
                return;
            }
            let Some(p) = st.pending.take() else {
                continue;
            };
            st.in_flight_generation = Some(p.generation);
            p
        };

        // Sync dynamic personal API key changes cleanly without logging secrets.
        // Never re-arm a key that Wallhaven already rejected with HTTP 401 until the user edits it.
        let desired_key = normalize_key(pending.api_key);
        let effective_desired = if desired_key.is_some() && desired_key == rejected_key {
            None
        } else {
            if desired_key != rejected_key {
                rejected_key = None;
            }
            desired_key
        };
        if effective_desired != active_key {
            match client.set_api_key(effective_desired.as_deref()) {
                Ok(()) => {
                    active_key = effective_desired;
                    key_warning = None;
                }
                Err(e) => {
                    eprintln!("rastra: Wallhaven API key update rejected ({e})");
                    key_warning = Some("INVALID API KEY".to_string());
                    if let Err(clear_err) = client.set_api_key(None) {
                        eprintln!("rastra: Wallhaven key clear failed: {clear_err}");
                    }
                    active_key = None;
                }
            }
        }

        let mut transport = HostHttpFetcher::with_timeout(&host, WALLHAVEN_TIMEOUT_MS);
        let page = match client.page(&mut transport, pending.job) {
            Ok(p) => p,
            Err(CatalogError::Cancelled) => {
                clear_in_flight(&shared);
                continue;
            }
            Err(e) => {
                let rate_limited = is_rate_limit_error(&e);
                let msg = e.to_string();
                let clean_msg = msg.strip_prefix("Wallhaven: ").unwrap_or(&msg);
                if msg.contains("HTTP 401") {
                    rejected_key = active_key.take();
                }
                clear_in_flight(&shared);
                // Do NOT advance `state.wallhaven_page` on fetch error (`page: 0`).
                send_logged(
                    &tx,
                    wake.as_ref(),
                    WallhavenUpdate {
                        generation: pending.generation,
                        raw_query: pending.raw_query.clone(),
                        items: Vec::new(),
                        page: 0,
                        last_page: 0,
                        total: 0,
                        seed: pending.search.seed().map(str::to_owned),
                        append: pending.append,
                        rate_limited,
                        status: format!("WALLHAVEN: {clean_msg}"),
                        done: true,
                    },
                );
                continue;
            }
        };

        let meta = page.meta().clone();
        let exact = pending.search.query.exact_tags();
        let empty_query = pending.search.query.wallhaven_query().is_empty()
            && pending.search.query.terms().is_empty();
        let mut verified: Vec<VerifiedWallhavenCard> = Vec::new();
        let mut cancelled = false;
        let mut last_err: Option<String> = None;
        let mut rate_limited = false;
        for idx in 0..page.len().min(MAX_CARDS_PER_PAGE) {
            match client.verify_card(&mut transport, &page, idx) {
                Ok(Some(card)) => {
                    verified.push(card_to_verified(card));
                    if exact {
                        send_logged(
                            &tx,
                            wake.as_ref(),
                            WallhavenUpdate {
                                generation: pending.generation,
                                raw_query: pending.raw_query.clone(),
                                items: verified.clone(),
                                page: meta.current_page,
                                last_page: meta.last_page,
                                total: meta.total,
                                seed: meta.seed.clone(),
                                append: pending.append,
                                rate_limited: false,
                                status: String::new(),
                                done: false,
                            },
                        );
                    }
                }
                Ok(None) => {}
                Err(CatalogError::Cancelled) => {
                    cancelled = true;
                    break;
                }
                Err(e) if skip_detail_error(&e) => continue,
                Err(e) => {
                    rate_limited = is_rate_limit_error(&e);
                    last_err = Some(e.to_string());
                    break;
                }
            }
        }
        let superseded = shared.0.lock().is_ok_and(|st| {
            st.shutdown || st.pending.as_ref().is_some_and(|p| p.generation != pending.generation)
        });
        clear_in_flight(&shared);
        if cancelled || superseded {
            continue;
        }

        let status = compute_page_status(
            last_err.as_deref(),
            verified.is_empty(),
            empty_query,
            pending.append,
            key_warning.take().as_deref(),
        );

        send_logged(
            &tx,
            wake.as_ref(),
            WallhavenUpdate {
                generation: pending.generation,
                raw_query: pending.raw_query,
                items: verified,
                page: meta.current_page,
                last_page: meta.last_page,
                total: meta.total,
                seed: meta.seed,
                append: pending.append,
                rate_limited,
                status,
                done: true,
            },
        );
    }
}

fn card_to_verified(card: WallhavenCard) -> VerifiedWallhavenCard {
    VerifiedWallhavenCard {
        item: card.item,
        category: card.category,
        tags: card.tags,
        colors: card.colors,
    }
}

fn skip_detail_error(err: &CatalogError) -> bool {
    match err {
        CatalogError::Fetch(msg) => msg.contains("HTTP 404") || msg.contains("HTTP 410"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_spec_debug_redacts_personal_api_key() {
        let secret = "wh_top_secret_key_123456";
        let spec = WallhavenSearchSpec {
            raw_query: "dark cyberpunk".into(),
            sorting: Sorting::Random,
            top_range: TopRange::Week1,
            categories: Categories::GENERAL | Categories::ANIME,
            purity: Purity::IncludeNsfw,
            atleast: Some((2560, 1440)),
            ratio: Some("16x9".into()),
            color: Some(0x0066cc),
            api_key: Some(secret.into()),
        };
        let dbg = format!("{spec:?}");
        assert!(!dbg.contains(secret), "API key leaked in Debug: {dbg}");
        assert!(dbg.contains("[REDACTED]"), "expected redaction marker: {dbg}");

        let search = spec.to_search(3, Some("Seed99"), false);
        let url = search.url();
        assert!(!url.contains(secret), "API key leaked in URL: {url}");
        assert!(url.contains("q=cyberpunk%20dark"), "{url}");
        assert!(url.contains("categories=110"), "{url}");
        assert!(url.contains("purity=111"), "{url}");
        assert!(url.contains("sorting=random&page=3"), "{url}");
        assert!(url.contains("atleast=2560x1440"), "{url}");
        assert!(url.contains("ratios=16x9"), "{url}");
        assert!(url.contains("colors=0066cc"), "{url}");
        assert!(url.contains("seed=Seed99"), "{url}");
    }

    #[test]
    fn toast_hygiene_silences_routine_success_and_keeps_errors_and_empty() {
        // Routine successful page load -> empty status (no noisy "24 RESULTS" toast).
        assert_eq!(compute_page_status(None, false, true, false, None), "");
        assert_eq!(compute_page_status(None, false, false, true, None), "");
        // End-of-feed empty append -> silent.
        assert_eq!(compute_page_status(None, true, false, true, None), "");
        // First-page empty results -> clear user feedback.
        assert_eq!(
            compute_page_status(None, true, false, false, None),
            "WALLHAVEN: NO RESULTS"
        );
        assert_eq!(
            compute_page_status(None, true, true, false, None),
            "WALLHAVEN: TOPLIST EMPTY"
        );
        // Errors / rate limits -> always surfaced.
        assert_eq!(
            compute_page_status(Some("Wallhaven: HTTP 429"), true, false, true, None),
            "WALLHAVEN: Wallhaven: HTTP 429"
        );
        assert!(is_rate_limit_error(&CatalogError::Fetch(
            "Wallhaven: HTTP 429 cooldown".into()
        )));
    }

    #[test]
    fn schedule_page_distinguishes_query_generation_from_single_in_flight_append() {
        // Build a worker without spawning a background thread so we can inspect queue state deterministically.
        let shared = Arc::new((
            Mutex::new(SharedState {
                pending: None,
                in_flight_generation: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(true), Condvar::new()));
        let (tx, rx) = mpsc::channel();
        // Dummy parked thread just so `handle` is `Some`? No — test `SharedState` + generation directly!
        let mut worker = WallhavenWorker {
            edits: Edits::default(),
            shared: Arc::clone(&shared),
            done,
            tx,
            rx,
            generation: 0,
            exact_tags: false,
            default_api_key: None,
            handle: None,
        };

        let spec = WallhavenSearchSpec::default();
        // Query reset bumps generation from 0 -> 1.
        let g1 = worker.schedule_page(spec.clone(), 1, false, None);
        assert_eq!(g1, 1);
        // Simulate an in-flight request on generation 1.
        shared.0.lock().unwrap().in_flight_generation = Some(g1);
        // Append while in-flight keeps same generation and refuses to schedule a duplicate.
        let g1_dup = worker.schedule_page(spec.clone(), 2, true, None);
        assert_eq!(g1_dup, g1);
        assert!(worker.is_busy());
        assert!(shared.0.lock().unwrap().pending.is_none());

        // New query resets generation (1 -> 2) even while gen 1 was in-flight.
        let g2 = worker.schedule_page(
            WallhavenSearchSpec {
                raw_query: "dark".into(),
                ..spec
            },
            1,
            false,
            None,
        );
        assert_eq!(g2, 2);
        // Drain updates sent by handle-less worker so channel is clean.
        let updates = worker.drain_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].generation, 2);
        assert_eq!(updates[0].page, 0);
        assert!(!updates[0].append);
    }
}
