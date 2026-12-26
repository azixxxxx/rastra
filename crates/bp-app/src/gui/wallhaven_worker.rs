//! Non-blocking background Wallhaven live search worker (`ADR-0009 §2, §4`, `ADR-0010 D6`).
//!
//! Instant native-style search: a single `/api/v1/search` request per page with natural
//! multi-word `q=` pass-through (plus a non-blocking RU->EN helper), **zero** `/w/{id}` proof
//! calls by default, and an explicit opt-in `exact_tags` toggle. Enforces `350 ms` debounce,
//! generation cancellation via `wallhaven::Edits`, `Redirect NEVER`, and `X-API-Key` host-pinned
//! ONLY to `wallhaven.cc`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::connectors::byok::ByokItem;
use bp_catalog::connectors::wallhaven::{
    Category, Client, Edits, Job, Purity, Search, Sorting, WallhavenCard,
};
use bp_catalog::search::Resolution;
use bp_catalog::CatalogError;
use bp_host::LiveHost;

use crate::catalog_runtime::HostHttpFetcher;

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

/// Result batch delivered back to the UI thread.
#[derive(Clone, Debug)]
pub struct WallhavenUpdate {
    pub generation: u64,
    pub raw_query: String,
    pub items: Vec<VerifiedWallhavenCard>,
    pub status: String,
    pub done: bool,
}

struct PendingSearch {
    generation: u64,
    raw_query: String,
    search: Search,
    job: Job,
}

struct SharedState {
    pending: Option<PendingSearch>,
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

/// Cancellable background Wallhaven live search worker.
pub struct WallhavenWorker {
    edits: Edits,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    tx: Sender<WallhavenUpdate>,
    rx: Receiver<WallhavenUpdate>,
    generation: u64,
    exact_tags: bool,
    handle: Option<JoinHandle<()>>,
}

impl WallhavenWorker {
    pub fn spawn(api_key: Option<String>) -> Self {
        let edits = Edits::default();
        let shared = Arc::new((
            Mutex::new(SharedState {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<WallhavenUpdate>();
        let shared_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let tx_bg = tx.clone();
        let handle = match thread::Builder::new()
            .name("rastra-wallhaven-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(shared_bg, tx_bg, api_key);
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
            handle,
        }
    }

    /// Explicit opt-in strict `/w/{id}` tag proof toggle (default OFF = instant search).
    #[allow(dead_code)]
    pub fn set_exact_tags(&mut self, on: bool) {
        self.exact_tags = on;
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

    /// Schedule a specific page carrying both the filter-augmented query and the raw user query.
    pub fn schedule_with_raw(
        &mut self,
        query: &str,
        raw_query: &str,
        category: Category,
        page: u16,
    ) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        let mut search = Search::new(query, page.max(1));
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
                status: "WALLHAVEN: WORKER UNAVAILABLE".to_string(),
                done: true,
            });
            return gen_id;
        }
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = Some(PendingSearch {
                generation: gen_id,
                raw_query: raw_owned,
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

    /// Non-blocking drain of latest updates matching the current generation.
    pub fn drain_latest(&self) -> Option<WallhavenUpdate> {
        let mut latest = None;
        while let Ok(update) = self.rx.try_recv() {
            if update.generation == self.generation {
                latest = Some(update);
            }
        }
        latest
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

fn send_logged(tx: &Sender<WallhavenUpdate>, update: WallhavenUpdate) {
    if let Err(e) = tx.send(update) {
        eprintln!("rastra: Wallhaven update channel closed: {e}");
    }
}

fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: Sender<WallhavenUpdate>,
    api_key: Option<String>,
) {
    let host = LiveHost;
    let mut init_warning: Option<String> = None;
    let mut client = match Client::new(true, api_key.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            if api_key.is_some() {
                init_warning = Some("INVALID API KEY IGNORED".to_string());
                eprintln!("rastra: Wallhaven API key rejected ({e}); continuing without key");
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
            p
        };

        let mut transport = HostHttpFetcher::with_timeout(&host, WALLHAVEN_TIMEOUT_MS);
        let page = match client.page(&mut transport, pending.job) {
            Ok(p) => p,
            Err(CatalogError::Cancelled) => continue,
            Err(e) => {
                let msg = e.to_string();
                send_logged(
                    &tx,
                    WallhavenUpdate {
                        generation: pending.generation,
                        raw_query: pending.raw_query.clone(),
                        items: Vec::new(),
                        status: format!("WALLHAVEN: {msg}"),
                        done: true,
                    },
                );
                continue;
            }
        };

        let exact = pending.search.query.exact_tags();
        let empty_query = pending.search.query.wallhaven_query().is_empty()
            && pending.search.query.terms().is_empty();
        let mut verified: Vec<VerifiedWallhavenCard> = Vec::new();
        let mut cancelled = false;
        let mut last_err: Option<String> = None;
        for idx in 0..page.len().min(MAX_CARDS_PER_PAGE) {
            match client.verify_card(&mut transport, &page, idx) {
                Ok(Some(card)) => {
                    verified.push(card_to_verified(card));
                    if exact {
                        // Opt-in strict proof streams progressively; default mode is instant below.
                        send_logged(
                            &tx,
                            WallhavenUpdate {
                                generation: pending.generation,
                                raw_query: pending.raw_query.clone(),
                                items: verified.clone(),
                                status: format!("WALLHAVEN: {} VERIFIED", verified.len()),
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
                    last_err = Some(e.to_string());
                    break;
                }
            }
        }
        if cancelled {
            continue;
        }

        let status = if let Some(err_msg) = last_err {
            if verified.is_empty() {
                format!("WALLHAVEN: {err_msg}")
            } else {
                format!("WALLHAVEN: {} RESULTS ({err_msg})", verified.len())
            }
        } else if verified.is_empty() {
            if let Some(warn) = &init_warning {
                format!("WALLHAVEN: NO RESULTS ({warn})")
            } else if empty_query {
                "WALLHAVEN: TOPLIST EMPTY".to_string()
            } else {
                "WALLHAVEN: NO RESULTS".to_string()
            }
        } else if let Some(warn) = &init_warning {
            format!("WALLHAVEN: {} RESULTS ({warn})", verified.len())
        } else {
            format!("WALLHAVEN: {} RESULTS", verified.len())
        };

        send_logged(
            &tx,
            WallhavenUpdate {
                generation: pending.generation,
                raw_query: pending.raw_query,
                items: verified,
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
