//! Non-blocking background worker for the 4 v2.1 extra wallpaper sources (`V21-E` / `ADR-0011`):
//! - `PolyHaven` (zero-key built-in `CC0-1.0` 6K–8K backplates, `"Powered by Poly Haven"`)
//! - `SpaceFeeds` (zero-key built-in `CC-BY-4.0` ESA/Webb, ESA/Hubble & ESO imagery)
//! - `Konachan` (zero-key opt-in anime & scenery wallpaper board)
//! - `AlphaCoders` (personal BYOK API v4.0 key; all 6 wallpaper categories)
//!
//! Runs strictly off the GUI thread over inbox OS TLS 1.3 (`HostHttpFetcher`), preserves
//! required source attributions, and degrades silently offline.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bp_catalog::connectors::byok::ByokItem;
use bp_catalog::{
    ContentPurity, ExtraSourceConfig, ExtraSourceDiscovery, ExtraSourceKind, ExtraSourceQuery,
};
use bp_host::LiveHost;

use crate::catalog_runtime::HostHttpFetcher;
use crate::gui::wake_signal::WakeSignal;

const EXTRA_TIMEOUT_MS: u32 = 12_000;
/// Input debounce for typed ExtraSources queries (matches Wallhaven's 350 ms debounce, `D03-P1-19`).
pub(crate) const EXTRA_SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);
const WORKER_DROP_GRACE: Duration = Duration::from_millis(500);

/// One normalized batch delivered from any of the 4 v2.1 extra sources.
#[derive(Clone, Debug)]
pub(crate) struct ExtraSourceUpdate {
    pub generation: u64,
    pub source: ExtraSourceKind,
    pub query_text: String,
    pub items: Vec<ByokItem>,
    pub attribution: Option<&'static str>,
    pub page: u16,
    pub has_more: bool,
    pub error: Option<String>,
}

pub(crate) fn source_slot(source: ExtraSourceKind) -> usize {
    match source {
        ExtraSourceKind::PolyHaven => 0,
        ExtraSourceKind::SpaceFeeds => 1,
        ExtraSourceKind::Konachan => 2,
        ExtraSourceKind::AlphaCoders => 3,
    }
}

fn bump_generation(slot: &AtomicU64) -> u64 {
    let mut cur = slot.load(Ordering::SeqCst);
    loop {
        let cand = cur.wrapping_add(1).max(1);
        match slot.compare_exchange_weak(cur, cand, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break cand,
            Err(observed) => cur = observed,
        }
    }
}

struct PendingExtraJob {
    generation: u64,
    source: ExtraSourceKind,
    query: ExtraSourceQuery,
    ready_at: Instant,
}

struct SharedState {
    queue: VecDeque<PendingExtraJob>,
    config_update: Option<ExtraSourceConfig>,
    shutdown: bool,
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let mut done = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.0.1.notify_all();
    }
}

/// Non-blocking cancellable worker fetching pages from `ExtraSourceDiscovery`.
pub(crate) struct ExtraSourcesWorker {
    generations: Arc<[AtomicU64; 4]>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    done: Arc<(Mutex<bool>, Condvar)>,
    wake: Option<Arc<WakeSignal>>,
    tx: Sender<ExtraSourceUpdate>,
    rx: Receiver<ExtraSourceUpdate>,
    config: ExtraSourceConfig,
    purity: ContentPurity,
    nsfw_only: bool,
    handle: Option<JoinHandle<()>>,
}

impl ExtraSourcesWorker {
    #[allow(dead_code)]
    pub(crate) fn spawn(config: ExtraSourceConfig) -> Self {
        Self::spawn_with_wake(config, None)
    }

    pub(crate) fn spawn_with_wake(
        config: ExtraSourceConfig,
        wake: Option<Arc<WakeSignal>>,
    ) -> Self {
        let generations = Arc::new([
            AtomicU64::new(1),
            AtomicU64::new(1),
            AtomicU64::new(1),
            AtomicU64::new(1),
        ]);
        let shared = Arc::new((
            Mutex::new(SharedState {
                queue: VecDeque::new(),
                config_update: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (tx, rx) = mpsc::channel::<ExtraSourceUpdate>();

        let gen_bg = Arc::clone(&generations);
        let sh_bg = Arc::clone(&shared);
        let done_bg = Arc::clone(&done);
        let tx_bg = tx.clone();
        let wake_bg = wake.clone();
        let init_cfg = config.clone();
        let handle = match thread::Builder::new()
            .name("rastra-extra-sources".to_string())
            .spawn(move || {
                let _guard = DoneGuard(done_bg);
                worker_loop(gen_bg, sh_bg, tx_bg, init_cfg, wake_bg);
            }) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("rastra: failed to spawn extra sources worker: {e}");
                let mut d = done.0.lock().unwrap_or_else(|p| p.into_inner());
                *d = true;
                None
            }
        };

        Self {
            generations,
            shared,
            done,
            wake,
            tx,
            rx,
            config,
            purity: ContentPurity::Sfw,
            nsfw_only: false,
            handle,
        }
    }

    /// Enabled sources for the current BYOK / opt-in configuration.
    /// `PolyHaven` is intentionally excluded so the GUI never hits `api.polyhaven.com`.
    pub(crate) fn active_sources(&self) -> Vec<ExtraSourceKind> {
        let mut out = vec![ExtraSourceKind::SpaceFeeds];
        if self.config.konachan_opt_in {
            out.push(ExtraSourceKind::Konachan);
        }
        if self
            .config
            .alphacoders_api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
        {
            out.push(ExtraSourceKind::AlphaCoders);
        }
        out
    }

    /// Update the global content purity used by `Konachan` and `AlphaCoders` queries.
    pub(crate) fn set_purity(&mut self, purity: ContentPurity) {
        self.purity = purity;
        if purity != ContentPurity::Nsfw {
            self.nsfw_only = false;
        }
    }

    /// Update the dedicated `ONLY NSFW` flag (fail-closed: always `false` unless `purity == Nsfw`).
    pub(crate) fn set_nsfw_only(&mut self, nsfw_only: bool) {
        self.nsfw_only = nsfw_only && self.purity == ContentPurity::Nsfw;
    }

    #[cfg(test)]
    pub(crate) fn purity(&self) -> ContentPurity {
        self.purity
    }

    /// Update purity, bump all source generations, clear queued jobs, and drain stale updates
    /// so in-flight higher-rating results can never arrive after a purity step-down purge.
    pub(crate) fn purge_and_set_purity(&mut self, purity: ContentPurity) {
        self.purity = purity;
        if purity != ContentPurity::Nsfw {
            self.nsfw_only = false;
        }
        for slot in self.generations.iter() {
            bump_generation(slot);
        }
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.queue.clear();
            self.shared.1.notify_all();
        }
        while self.rx.try_recv().is_ok() {}
    }

    /// Update opt-in / BYOK credentials on the live worker without exposing secrets in logs.
    /// Cancels in-flight generations for disabled sources AND any active source whose config changed.
    pub(crate) fn update_config(&mut self, config: ExtraSourceConfig) {
        let prev = std::mem::replace(&mut self.config, config.clone());
        let active = self.active_sources();
        let mut invalidated = [false; 4];
        for src in [
            ExtraSourceKind::PolyHaven,
            ExtraSourceKind::SpaceFeeds,
            ExtraSourceKind::Konachan,
            ExtraSourceKind::AlphaCoders,
        ] {
            let changed = match src {
                ExtraSourceKind::PolyHaven => false,
                ExtraSourceKind::SpaceFeeds => prev.space_variant != self.config.space_variant,
                ExtraSourceKind::Konachan => prev.konachan_opt_in != self.config.konachan_opt_in,
                ExtraSourceKind::AlphaCoders => {
                    prev.alphacoders_api_key != self.config.alphacoders_api_key
                }
            };
            if !active.contains(&src) || changed {
                let slot = source_slot(src);
                bump_generation(&self.generations[slot]);
                invalidated[slot] = true;
            }
        }
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.queue
                .retain(|j| active.contains(&j.source) && !invalidated[source_slot(j.source)]);
            st.config_update = Some(config);
            self.shared.1.notify_all();
        }
    }

    /// Start a new query generation across all currently enabled extra sources.
    ///
    /// Non-empty page-1 queries are debounced by [`EXTRA_SEARCH_DEBOUNCE`] (`350 ms`, matching
    /// Wallhaven) so rapid typing cancels intermediate generations with zero HTTP requests
    /// (`D03-P1-19`). Empty startup/cleared queries and `page > 1` pagination dispatch immediately.
    pub(crate) fn schedule_all_enabled(&mut self, query_text: &str, page: u16) -> u64 {
        let trimmed = query_text.trim();
        let delay = if page <= 1 && !trimmed.is_empty() {
            EXTRA_SEARCH_DEBOUNCE
        } else {
            Duration::ZERO
        };
        self.schedule_all_enabled_with_delay(trimmed, page, delay)
    }

    /// Start a new query generation immediately (zero debounce, e.g. on explicit Search Enter).
    pub(crate) fn schedule_all_enabled_immediate(&mut self, query_text: &str, page: u16) -> u64 {
        self.schedule_all_enabled_with_delay(query_text.trim(), page, Duration::ZERO)
    }

    /// True if the background worker thread failed to spawn or exited unexpectedly.
    pub(crate) fn is_dead(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_finished())
            || self.done.0.lock().map_or(true, |d| *d)
    }

    /// Schedule an immediate fetch for a single active source (tab switch refresh or infinite scroll)
    /// without cancelling other sources' in-flight work.
    pub(crate) fn schedule_source_immediate(
        &mut self,
        source: ExtraSourceKind,
        query_text: &str,
        page: u16,
    ) -> Option<u64> {
        if !self.active_sources().contains(&source) {
            return None;
        }
        let per_page = match source {
            ExtraSourceKind::PolyHaven => 6,
            _ => 18,
        };
        let trimmed = query_text.trim();
        let next_gen = bump_generation(&self.generations[source_slot(source)]);
        if self.is_dead() {
            if let Err(e) = self.tx.send(ExtraSourceUpdate {
                generation: next_gen,
                source,
                query_text: trimmed.to_string(),
                items: Vec::new(),
                attribution: source.required_attribution_banner(),
                page: page.max(1),
                has_more: false,
                error: Some("WORKER UNAVAILABLE".to_string()),
            }) {
                eprintln!("rastra: extra sources update channel closed: {e}");
            } else if let Some(w) = &self.wake {
                w.notify();
            }
            return Some(next_gen);
        }
        let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.retain(|j| j.source != source);
        st.queue.push_back(PendingExtraJob {
            generation: next_gen,
            source,
            query: ExtraSourceQuery::new(trimmed, page.max(1))
                .with_per_page(per_page)
                .with_purity(self.purity)
                .with_nsfw_only(self.purity == ContentPurity::Nsfw && self.nsfw_only),
            ready_at: Instant::now(),
        });
        self.shared.1.notify_all();
        Some(next_gen)
    }

    fn schedule_all_enabled_with_delay(
        &mut self,
        trimmed_query: &str,
        page: u16,
        delay: Duration,
    ) -> u64 {
        let sources = self.active_sources();
        let mut last_gen = 1u64;
        let ready_at = Instant::now() + delay;
        let mut gens = [0u64; 4];
        for (i, slot) in self.generations.iter().enumerate() {
            gens[i] = bump_generation(slot);
            last_gen = gens[i];
        }
        if self.is_dead() {
            let mut sent_any = false;
            for source in sources {
                if let Err(e) = self.tx.send(ExtraSourceUpdate {
                    generation: gens[source_slot(source)],
                    source,
                    query_text: trimmed_query.to_string(),
                    items: Vec::new(),
                    attribution: source.required_attribution_banner(),
                    page: page.max(1),
                    has_more: false,
                    error: Some("WORKER UNAVAILABLE".to_string()),
                }) {
                    eprintln!("rastra: extra sources update channel closed: {e}");
                } else {
                    sent_any = true;
                }
            }
            if sent_any && let Some(w) = &self.wake {
                w.notify();
            }
            return last_gen;
        }
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.queue.clear();
            for source in sources {
                let per_page = match source {
                    ExtraSourceKind::PolyHaven => 6,
                    _ => 18,
                };
                st.queue.push_back(PendingExtraJob {
                    generation: gens[source_slot(source)],
                    source,
                    query: ExtraSourceQuery::new(trimmed_query, page.max(1))
                        .with_per_page(per_page)
                        .with_purity(self.purity)
                        .with_nsfw_only(self.purity == ContentPurity::Nsfw && self.nsfw_only),
                    ready_at,
                });
            }
            self.shared.1.notify_all();
        }
        last_gen
    }

    #[cfg(test)]
    pub(crate) fn pending_debounce_state(&self) -> (usize, Option<u64>, Option<Duration>) {
        if let Ok(st) = self.shared.0.lock() {
            let count = st.queue.len();
            let front_gen = st.queue.front().map(|j| j.generation);
            let rem = st
                .queue
                .front()
                .map(|j| j.ready_at.saturating_duration_since(Instant::now()));
            (count, front_gen, rem)
        } else {
            (0, None, None)
        }
    }

    /// Non-blocking drain of all completed updates matching each source's active generation.
    pub(crate) fn drain_updates(&self) -> Vec<ExtraSourceUpdate> {
        let mut out = Vec::new();
        while let Ok(u) = self.rx.try_recv() {
            let cur = self.generations[source_slot(u.source)].load(Ordering::SeqCst);
            if u.generation == cur {
                out.push(u);
            }
        }
        out
    }
}

impl Drop for ExtraSourcesWorker {
    fn drop(&mut self) {
        for slot in self.generations.iter() {
            bump_generation(slot);
        }
        {
            let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.queue.clear();
            self.shared.1.notify_all();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        let exited = {
            let mut finished = self.done.0.lock().unwrap_or_else(|e| e.into_inner());
            let deadline = Instant::now() + WORKER_DROP_GRACE;
            let mut ok = *finished;
            while !ok {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let (next, _) = self
                    .done
                    .1
                    .wait_timeout(finished, left)
                    .unwrap_or_else(|e| e.into_inner());
                finished = next;
                ok = *finished;
            }
            ok
        };
        if exited || handle.is_finished() {
            if handle.join().is_err() {
                eprintln!("rastra: extra sources worker panicked on shutdown");
            }
        } else {
            eprintln!("rastra: extra sources worker still finishing on exit; detaching");
            drop(handle);
        }
    }
}

/// Pop the first job whose `ready_at <= now`, avoiding head-of-line blocking when an immediate
/// job is queued behind another source's 350 ms debounced job.
fn pop_earliest_ready_job(
    queue: &mut VecDeque<PendingExtraJob>,
    now: Instant,
) -> Result<Option<PendingExtraJob>, Duration> {
    if queue.is_empty() {
        return Ok(None);
    }
    if let Some(pos) = queue.iter().position(|j| now >= j.ready_at) {
        return Ok(queue.remove(pos));
    }
    let min_ready = queue
        .iter()
        .map(|j| j.ready_at)
        .min()
        .unwrap_or(now);
    Err(min_ready
        .saturating_duration_since(now)
        .min(Duration::from_millis(250)))
}

const MAX_WORKER_RETRY_AFTER: Duration = Duration::from_secs(300);
const FALLBACK_429_COOLDOWN: Duration = Duration::from_secs(15);

fn execute_extra_fetch(
    discovery: &mut ExtraSourceDiscovery,
    host: &dyn bp_host::WallpaperHost,
    job: &PendingExtraJob,
    cooldown_until: &mut [Option<Instant>; 4],
    now: Instant,
) -> ExtraSourceUpdate {
    let slot = source_slot(job.source);
    if let Some(until) = cooldown_until[slot] {
        if now < until {
            let secs = until.saturating_duration_since(now).as_secs().max(1);
            return ExtraSourceUpdate {
                generation: job.generation,
                source: job.source,
                query_text: job.query.query.clone(),
                items: Vec::new(),
                attribution: job.source.required_attribution_banner(),
                page: job.query.page,
                has_more: false,
                error: Some(format!("HTTP 429 rate limit active; retry after {secs}s")),
            };
        }
        cooldown_until[slot] = None;
    }

    let mut fetcher = HostHttpFetcher::with_timeout(host, EXTRA_TIMEOUT_MS);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        discovery.fetch_page(&mut fetcher, job.source, &job.query)
    }));
    let observed_retry_after = fetcher.last_rate_limit_retry_after();
    match res {
        Ok(Ok(page)) => {
            cooldown_until[slot] = None;
            ExtraSourceUpdate {
                generation: job.generation,
                source: job.source,
                query_text: job.query.query.clone(),
                items: page.items,
                attribution: job.source.required_attribution_banner(),
                page: page.page,
                has_more: page.has_more,
                error: None,
            }
        }
        Ok(Err(e)) => {
            let msg = e.to_string();
            if let Some(delay) = observed_retry_after {
                let bounded = delay.clamp(Duration::from_secs(1), MAX_WORKER_RETRY_AFTER);
                cooldown_until[slot] = Some(Instant::now() + bounded);
            } else if msg.contains("429") {
                cooldown_until[slot] = Some(Instant::now() + FALLBACK_429_COOLDOWN);
            }
            ExtraSourceUpdate {
                generation: job.generation,
                source: job.source,
                query_text: job.query.query.clone(),
                items: Vec::new(),
                attribution: job.source.required_attribution_banner(),
                page: job.query.page,
                has_more: false,
                error: Some(msg),
            }
        }
        Err(_) => ExtraSourceUpdate {
            generation: job.generation,
            source: job.source,
            query_text: job.query.query.clone(),
            items: Vec::new(),
            attribution: job.source.required_attribution_banner(),
            page: job.query.page,
            has_more: false,
            error: Some("EXTRA SOURCE WORKER PANICKED".to_string()),
        },
    }
}

fn worker_loop(
    generations: Arc<[AtomicU64; 4]>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    tx: Sender<ExtraSourceUpdate>,
    init_cfg: ExtraSourceConfig,
    wake: Option<Arc<WakeSignal>>,
) {
    let host = LiveHost;
    let mut prev_ac_key = init_cfg.alphacoders_api_key.clone();
    let mut prev_space_variant = init_cfg.space_variant;
    let mut discovery = ExtraSourceDiscovery::new(init_cfg);
    let mut cooldown_until: [Option<Instant>; 4] = [None; 4];

    loop {
        let (job, cfg_update) = {
            let (lock, cv) = &*shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if st.shutdown {
                    return;
                }
                if let Some(cfg) = st.config_update.take() {
                    break (None, Some(cfg));
                }
                let now = Instant::now();
                match pop_earliest_ready_job(&mut st.queue, now) {
                    Ok(Some(ready_job)) => break (Some(ready_job), None),
                    Ok(None) => {
                        let (next, _) = cv
                            .wait_timeout(st, Duration::from_millis(250))
                            .unwrap_or_else(|e| e.into_inner());
                        st = next;
                    }
                    Err(wait_for) => {
                        let (next, _) = cv
                            .wait_timeout(st, wait_for)
                            .unwrap_or_else(|e| e.into_inner());
                        st = next;
                    }
                }
            }
        };

        if let Some(cfg) = cfg_update {
            if cfg.alphacoders_api_key != prev_ac_key {
                prev_ac_key = cfg.alphacoders_api_key.clone();
                cooldown_until[source_slot(ExtraSourceKind::AlphaCoders)] = None;
            }
            if cfg.space_variant != prev_space_variant {
                prev_space_variant = cfg.space_variant;
                cooldown_until[source_slot(ExtraSourceKind::SpaceFeeds)] = None;
            }
            discovery.set_alphacoders_key(cfg.alphacoders_api_key);
            discovery.set_konachan_opt_in(cfg.konachan_opt_in);
            discovery.set_space_variant(cfg.space_variant);
        }

        let Some(job) = job else {
            continue;
        };
        let slot = source_slot(job.source);
        if generations[slot].load(Ordering::SeqCst) != job.generation {
            continue;
        }

        let update = execute_extra_fetch(
            &mut discovery,
            &host,
            &job,
            &mut cooldown_until,
            Instant::now(),
        );

        if generations[slot].load(Ordering::SeqCst) == job.generation {
            if let Err(e) = tx.send(update) {
                eprintln!("rastra: extra sources channel closed: {e}");
            } else if let Some(w) = &wake {
                w.notify();
            }
        }
    }
}

/// Verified concept tags attached to an extra-source card so search/filters match cleanly.
pub(crate) fn extra_source_tags(source: ExtraSourceKind, item: &ByokItem) -> Vec<String> {
    let mut tags = match source {
        ExtraSourceKind::PolyHaven => vec![
            "polyhaven".to_string(),
            "backplate".to_string(),
            "cc0".to_string(),
            "Powered by Poly Haven".to_string(),
        ],
        ExtraSourceKind::SpaceFeeds => vec![
            "space".to_string(),
            "webb".to_string(),
            "hubble".to_string(),
            "eso".to_string(),
            "observatory".to_string(),
            "nebula".to_string(),
            "astronomy".to_string(),
            "cc-by-4.0".to_string(),
        ],
        ExtraSourceKind::Konachan => vec!["anime".to_string(), "konachan".to_string()],
        ExtraSourceKind::AlphaCoders => vec!["alphacoders".to_string()],
    };
    let lower_title = item.title.to_ascii_lowercase();
    for kw in ["landscape", "nature", "dark", "night", "architecture", "minimal", "sky", "galaxy"] {
        if lower_title.contains(kw) {
            tags.push(kw.to_string());
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_sources_exclude_polyhaven_include_space_and_gate_byok_and_opt_in() {
        let base = ExtraSourcesWorker::spawn(ExtraSourceConfig::default());
        assert_eq!(base.active_sources(), vec![ExtraSourceKind::SpaceFeeds]);
        assert!(!base.active_sources().contains(&ExtraSourceKind::PolyHaven));
        assert!(
            ExtraSourceKind::SpaceFeeds
                .required_attribution_banner()
                .unwrap()
                .contains("CC-BY-4.0")
        );

        let mut full = ExtraSourcesWorker::spawn(ExtraSourceConfig {
            alphacoders_api_key: Some("ac_test_personal_key".into()),
            konachan_opt_in: true,
            ..ExtraSourceConfig::default()
        });
        assert_eq!(
            full.active_sources(),
            vec![
                ExtraSourceKind::SpaceFeeds,
                ExtraSourceKind::Konachan,
                ExtraSourceKind::AlphaCoders,
            ]
        );
        assert_eq!(full.purity(), ContentPurity::Sfw);
        full.purge_and_set_purity(ContentPurity::Nsfw);
        assert_eq!(full.purity(), ContentPurity::Nsfw);
        assert_eq!(full.pending_debounce_state().0, 0);
    }

    #[test]
    fn extra_sources_worker_debounces_non_empty_queries_and_cancels_superseded() {
        let mut worker = ExtraSourcesWorker::spawn(ExtraSourceConfig::default());
        let g1 = worker.schedule_all_enabled("c", 1);
        let g2 = worker.schedule_all_enabled("cy", 1);
        let g3 = worker.schedule_all_enabled("cyberpunk", 1);
        assert!(g3 > g2 && g2 > g1);

        // Superseded keystrokes are cleared; only the latest generation remains queued behind
        // the 350 ms debounce window with zero immediate network dispatch.
        let (queued_count, front_gen, remaining) = worker.pending_debounce_state();
        assert_eq!(queued_count, worker.active_sources().len());
        assert_eq!(front_gen, Some(g3));
        assert!(
            remaining.is_some_and(|d| d > Duration::from_millis(100) && d <= EXTRA_SEARCH_DEBOUNCE),
            "expected active ~350 ms debounce window, got {remaining:?}"
        );
        assert!(worker.drain_updates().is_empty());
    }

    #[test]
    fn extra_sources_worker_per_source_schedule_respects_gating_and_isolates_generations() {
        let mut worker = ExtraSourcesWorker::spawn(ExtraSourceConfig::default());
        // Disabled opt-in / BYOK / retired PolyHaven sources must refuse scheduling.
        assert_eq!(
            worker.schedule_source_immediate(ExtraSourceKind::PolyHaven, "alps", 1),
            None
        );
        assert_eq!(
            worker.schedule_source_immediate(ExtraSourceKind::Konachan, "anime", 1),
            None
        );
        assert_eq!(
            worker.schedule_source_immediate(ExtraSourceKind::AlphaCoders, "nebula", 1),
            None
        );

        // Queue debounced Space, then schedule ONLY Konachan: Space generation stays intact.
        let g_all = worker.schedule_all_enabled("galaxy", 1);
        assert!(g_all > 0);
        let sp_gen_before = worker.generations[source_slot(ExtraSourceKind::SpaceFeeds)]
            .load(Ordering::SeqCst);

        worker.update_config(ExtraSourceConfig {
            konachan_opt_in: true,
            alphacoders_api_key: Some("ac_test_key".into()),
            ..ExtraSourceConfig::default()
        });
        let g_kon = worker
            .schedule_source_immediate(ExtraSourceKind::Konachan, "anime", 1)
            .expect("Konachan enabled after update_config");
        assert!(g_kon > 0);
        // Scheduling Konachan must NEVER bump SpaceFeeds generation.
        assert_eq!(
            worker.generations[source_slot(ExtraSourceKind::SpaceFeeds)].load(Ordering::SeqCst),
            sp_gen_before
        );
    }

    #[test]
    fn immediate_job_is_not_head_of_line_blocked_by_debounced_front_job() {
        let now = Instant::now();
        let mut queue = VecDeque::new();
        queue.push_back(PendingExtraJob {
            generation: 2,
            source: ExtraSourceKind::SpaceFeeds,
            query: ExtraSourceQuery::new("nebula", 1),
            ready_at: now + EXTRA_SEARCH_DEBOUNCE,
        });
        queue.push_back(PendingExtraJob {
            generation: 3,
            source: ExtraSourceKind::Konachan,
            query: ExtraSourceQuery::new("sky", 1),
            ready_at: now,
        });

        let popped = pop_earliest_ready_job(&mut queue, now)
            .expect("ready job should be popped immediately")
            .expect("some job");
        assert_eq!(popped.source, ExtraSourceKind::Konachan);
        assert_eq!(queue.len(), 1);
        assert!(matches!(pop_earliest_ready_job(&mut queue, now), Err(d) if d > Duration::ZERO));
    }

    #[test]
    fn update_config_bumps_generation_when_active_source_settings_change() {
        let mut worker = ExtraSourcesWorker::spawn(ExtraSourceConfig {
            alphacoders_api_key: Some("ac_key_v1".into()),
            konachan_opt_in: true,
            ..ExtraSourceConfig::default()
        });
        let ac_gen_before = worker.generations[source_slot(ExtraSourceKind::AlphaCoders)]
            .load(Ordering::SeqCst);
        let kon_gen_before =
            worker.generations[source_slot(ExtraSourceKind::Konachan)].load(Ordering::SeqCst);

        // Changing AlphaCoders API key must cancel in-flight AlphaCoders requests while leaving
        // unchanged Konachan generation untouched.
        worker.update_config(ExtraSourceConfig {
            alphacoders_api_key: Some("ac_key_v2".into()),
            konachan_opt_in: true,
            ..ExtraSourceConfig::default()
        });
        assert!(
            worker.generations[source_slot(ExtraSourceKind::AlphaCoders)].load(Ordering::SeqCst)
                > ac_gen_before
        );
        assert_eq!(
            worker.generations[source_slot(ExtraSourceKind::Konachan)].load(Ordering::SeqCst),
            kon_gen_before
        );
    }

    #[test]
    fn extra_sources_worker_enforces_http_429_retry_after_backoff_with_zero_extra_calls() {
        use bp_host::{
            BP_CAP_HTTP_STREAM, BP_ERR_UNSUPPORTED, BP_OK, BpErr, HttpDownloadResult, HttpHeader,
            MonitorInfo, RenderImageFxOpts, RunShaderOpts, RunVideoOpts, RunWebOpts, WallpaperHost,
        };
        use std::sync::atomic::AtomicUsize;

        struct RateLimit429Host {
            calls: AtomicUsize,
        }
        impl WallpaperHost for RateLimit429Host {
            fn host_caps(&self) -> u64 { BP_CAP_HTTP_STREAM }
            fn platform_os(&self) -> i32 { 0 }
            fn list_monitors(&self) -> Vec<MonitorInfo> { Vec::new() }
            fn is_fullscreen_active(&self) -> bool { false }
            fn is_on_battery(&self) -> bool { false }
            fn is_low_power_mode(&self) -> bool { false }
            fn current_exe_path(&self) -> String { String::new() }
            fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn render_image_fx_png(&self, _: &RenderImageFxOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn ipc_request(&self, _: &str, _: &str) -> Result<String, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn spawn_daemon(&self, _: &str, _: &str) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_daemon(&self, _: &str, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn force_stop(&self, _: i64, _: &str, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, BpErr> { Err(BP_ERR_UNSUPPORTED) }
            fn terminate_pid(&self, _: i64) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_video(&self, _: &RunVideoOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_shader(&self, _: &RunShaderOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_web(&self, _: &RunWebOpts<'_>) -> BpErr { BP_ERR_UNSUPPORTED }
            fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> BpErr { BP_ERR_UNSUPPORTED }
            fn http_download_ex(
                &self,
                _: &str,
                _: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[HttpHeader],
            ) -> Result<HttpDownloadResult, BpErr> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 429,
                    retry_after_sec: 120,
                    bytes_written: 0,
                    sha256_hex: String::new(),
                })
            }
        }

        let host = RateLimit429Host {
            calls: AtomicUsize::new(0),
        };
        let mut discovery = ExtraSourceDiscovery::new(ExtraSourceConfig {
            konachan_opt_in: true,
            ..ExtraSourceConfig::default()
        });
        let mut cooldowns: [Option<Instant>; 4] = [None; 4];
        let job = PendingExtraJob {
            generation: 1,
            source: ExtraSourceKind::Konachan,
            query: ExtraSourceQuery::new("sky", 1),
            ready_at: Instant::now(),
        };

        let first = execute_extra_fetch(&mut discovery, &host, &job, &mut cooldowns, Instant::now());
        assert!(first.error.is_some());
        let calls_after_first = host.calls.load(Ordering::SeqCst);
        assert_eq!(calls_after_first, 1);
        assert!(
            cooldowns[source_slot(ExtraSourceKind::Konachan)].is_some(),
            "429 Retry-After must arm worker cooldown"
        );

        // Immediate retry must be short-circuited locally with ZERO additional HTTP calls.
        let second = execute_extra_fetch(&mut discovery, &host, &job, &mut cooldowns, Instant::now());
        assert!(
            second.error.as_deref().is_some_and(|e| e.contains("429") && e.contains("retry after")),
            "expected cooldown error, got {:?}",
            second.error
        );
        assert_eq!(
            host.calls.load(Ordering::SeqCst),
            calls_after_first,
            "active Retry-After cooldown must prevent second HTTP request"
        );
    }
}
