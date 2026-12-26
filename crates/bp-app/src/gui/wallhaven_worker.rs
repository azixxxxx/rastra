//! Non-blocking background Wallhaven live search worker (`ADR-0009 §2, §4`).
//!
//! Enforces `350 ms` debounce + generation cancellation via `wallhaven::Edits`,
//! polite rate limits (`>= 1500 ms` spacing, `<= 45 req/min`), progressive `/api/v1/w/{id}`
//! tag verification, `Redirect NEVER`, and `X-API-Key` host-pinned ONLY to `wallhaven.cc`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::connectors::byok::ByokItem;
use bp_catalog::connectors::wallhaven::{Category, Client, Edits, Job, Purity, Search, Sorting};
use bp_host::LiveHost;

use crate::catalog_runtime::HostHttpFetcher;

/// Timeout per Wallhaven API JSON request (`12s`).
const WALLHAVEN_TIMEOUT_MS: u32 = 12_000;
/// Maximum cards verified per search page on the background worker.
const MAX_VERIFIED_CARDS_PER_PAGE: usize = 24;
/// Maximum grace wait during `Drop` so window exit never stalls.
const WORKER_DROP_GRACE: Duration = Duration::from_millis(600);

/// One verified Wallhaven result card admitted by `Client::verify`.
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
    pub items: Vec<VerifiedWallhavenCard>,
    pub status: String,
    pub done: bool,
}

struct PendingSearch {
    generation: u64,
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
    rx: Receiver<WallhavenUpdate>,
    generation: u64,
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
        let handle = match thread::Builder::new()
            .name("rastra-wallhaven-worker".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(shared_bg, tx, api_key);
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
            rx,
            generation: 0,
            handle,
        }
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

    /// Schedule a new debounced Wallhaven search (`350 ms` debounce, cancels previous generation).
    pub fn schedule(&mut self, query: &str, category: Category) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        let mut search = Search::new(query, 1);
        search.category = category;
        search.purity = Purity::Safe;
        search.sorting = if query.trim().is_empty() {
            Sorting::Toplist
        } else {
            Sorting::Relevance
        };
        let job = self.edits.schedule(search.clone());
        let gen_id = self.generation;
        if let Ok(mut st) = self.shared.0.lock() {
            st.pending = Some(PendingSearch {
                generation: gen_id,
                search,
                job,
            });
            self.shared.1.notify_all();
        }
        gen_id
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

fn worker_loop(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: Sender<WallhavenUpdate>,
    api_key: Option<String>,
) {
    let host = LiveHost;
    let mut client = match Client::new(true, api_key.as_deref()) {
        Ok(c) => c,
        Err(_) => match Client::new(true, None) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("rastra: Wallhaven client init failed: {e}");
                return;
            }
        },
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
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("cancelled") {
                    continue;
                }
                let _ = tx.send(WallhavenUpdate {
                    generation: pending.generation,
                    items: Vec::new(),
                    status: format!("WALLHAVEN: {msg}"),
                    done: true,
                });
                continue;
            }
        };

        let mut verified = Vec::new();
        let req_tags: Vec<String> = pending
            .search
            .query
            .terms()
            .iter()
            .map(|t| t.name.clone())
            .collect();
        let req_color: Vec<u32> = pending.search.query.color.into_iter().collect();
        let inferred_category = if pending.search.query.anime || pending.search.category == Category::Anime {
            "anime"
        } else if pending.search.category == Category::General {
            "general"
        } else if pending.search.category == Category::People {
            "people"
        } else {
            "general"
        };

        let mut cancelled = false;
        let mut last_err: Option<String> = None;
        for idx in 0..page.len().min(MAX_VERIFIED_CARDS_PER_PAGE) {
            match client.verify(&mut transport, &page, idx) {
                Ok(Some(item)) => {
                    verified.push(VerifiedWallhavenCard {
                        item,
                        category: inferred_category.to_string(),
                        tags: req_tags.clone(),
                        colors: req_color.clone(),
                    });
                }
                Ok(None) => {}
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("cancelled") {
                        cancelled = true;
                        break;
                    }
                    last_err = Some(msg);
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
                format!("WALLHAVEN: {} VERIFIED ({err_msg})", verified.len())
            }
        } else if verified.is_empty() {
            "WALLHAVEN: NO EXACT MATCHES".to_string()
        } else {
            format!("WALLHAVEN: {} VERIFIED", verified.len())
        };

        let _ = tx.send(WallhavenUpdate {
            generation: pending.generation,
            items: verified,
            status,
            done: true,
        });
    }
}
