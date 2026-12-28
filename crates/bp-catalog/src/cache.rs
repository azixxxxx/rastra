//! Bounded LRU disk cache for 4K/8K catalog media.
//! Default quota 2 GiB, configurable 512 MiB..20 GiB, active-wallpaper pinning,
//! 64 MiB image / 256 MiB video caps, streaming SHA-256 verification, atomic `.part` commit.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::CatalogError;
use crate::fetcher::{size_cap_for_kind, FetchRequest, HttpFetcher, IMAGE_MAX_BYTES, VIDEO_MAX_BYTES};
use crate::index::Entry;
use crate::json::{self, Value};
use crate::license::{is_license_allowed, license_allowed_for_origin, Origin};
use crate::sha256::is_hex_lower;

/// Default quota: 2 GiB.
pub const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Minimum quota: 512 MiB.
pub const MIN_QUOTA_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum quota: 20 GiB.
pub const MAX_QUOTA_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// Cache index schema.
pub const CACHE_SCHEMA: &str = "rastra.cache.v1";
const MAX_CACHE_INDEX_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum cached attribution text length (matches catalog index `attribution` limit).
const MAX_ATTRIBUTION_BYTES: usize = 512;

static ROOT_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

/// Canonical lock identity for a cache root or bucket directory.
fn lock_key(root: &Path) -> PathBuf {
    fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

fn root_mutex(key: &Path) -> Arc<Mutex<()>> {
    let map = ROOT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .entry(key.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn open_lock_file(path: &Path) -> Result<fs::File, CatalogError> {
    if let Some(parent) = path.parent() {
        ensure_safe_dir(parent)?;
    }
    let file = crate::fetcher::retry_transient_io(|| {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        crate::fetcher::configure_no_follow(&mut opts);
        opts.open(path)
    })
    .map_err(|e| CatalogError::Io(format!("open lock {}: {e}", path.display())))?;
    let meta = file
        .metadata()
        .map_err(|e| CatalogError::Io(format!("stat lock {}: {e}", path.display())))?;
    if !is_regular_meta(&meta) {
        return Err(CatalogError::Io(format!(
            "lock path {} must not be a symlink or reparse point",
            path.display()
        )));
    }
    Ok(file)
}

/// Run `f` under both a process-wide per-path mutex and a cross-process OS advisory file lock.
///
/// `std::fs::File::lock()` uses `flock` on Unix and `LockFileEx` on Windows (zero `unsafe`).
/// The project builds on Rust 1.95 where these APIs are stable.
#[allow(clippy::incompatible_msrv)]
fn with_path_lock<T>(
    lock_path: &Path,
    key: &Path,
    f: impl FnOnce() -> Result<T, CatalogError>,
) -> Result<T, CatalogError> {
    let mutex = root_mutex(key);
    let _in_process = mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let file = open_lock_file(lock_path)?;
    file.lock()
        .map_err(|e| CatalogError::Io(format!("lock {}: {e}", lock_path.display())))?;
    let result = f();
    if let Err(e) = file.unlock() {
        eprintln!("rastra: failed to unlock {}: {e}", lock_path.display());
    }
    result
}

/// Validate a managed directory is a real directory (not a symlink or Windows reparse point).
fn ensure_safe_dir(path: &Path) -> Result<(), CatalogError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink()
                || crate::fetcher::is_reparse_point(&meta)
                || !meta.is_dir()
            {
                return Err(CatalogError::Io(format!(
                    "managed directory {} must be a real directory",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
            let meta = fs::symlink_metadata(path)
                .map_err(|e| CatalogError::Io(format!("stat {}: {e}", path.display())))?;
            if meta.file_type().is_symlink()
                || crate::fetcher::is_reparse_point(&meta)
                || !meta.is_dir()
            {
                return Err(CatalogError::Io(format!(
                    "managed directory {} must be a real directory",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) => Err(CatalogError::Io(format!("stat {}: {e}", path.display()))),
    }
}

/// True when `meta` describes a regular file (never a symlink or Windows reparse point).
fn is_regular_meta(meta: &fs::Metadata) -> bool {
    crate::fetcher::is_regular_meta(meta)
}

/// True for an existing regular file (never follows symlinks or Windows reparse points).
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| is_regular_meta(&m)).unwrap_or(false)
}

/// Create a unique temp file in `dir` using `make_name(tag)` with `create_new(true)`, retrying
/// on `AlreadyExists` so Windows PID reuse after crashes never causes spurious failures.
pub(crate) fn create_unique_temp_file(
    dir: &Path,
    make_name: impl Fn(&str) -> String,
) -> Result<(PathBuf, fs::File), CatalogError> {
    for _ in 0..8 {
        let candidate = dir.join(make_name(&crate::fetcher::unique_temp_tag()));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(CatalogError::Io(format!(
                    "create temp {}: {e}",
                    candidate.display()
                )));
            }
        }
    }
    Err(CatalogError::Io(format!(
        "exhausted unique temp file attempts in {}",
        dir.display()
    )))
}

#[path = "v2_cache.rs"]
pub mod buckets;

pub use buckets::{
    BoundedBucket, BucketGc, BucketItem, ManifestBucket, SearchResponseBucket, TagProofBucket,
    ThumbnailBucket, ThumbnailOutcome, SEARCH_RESPONSE_TTL_SECS, TAG_PROOF_TTL_SECS,
    THUMBNAIL_MAX_BYTES,
};

/// Cache configuration.
#[derive(Debug, Clone)]
pub struct CacheConfig {
    /// Cache root directory.
    pub root: PathBuf,
    /// Total object quota in bytes (`512 MiB..20 GiB`).
    pub quota_bytes: u64,
    /// Per-image download cap (default `64 MiB`).
    pub image_cap_bytes: u64,
    /// Per-video download cap (default `256 MiB`).
    pub video_cap_bytes: u64,
}

impl CacheConfig {
    /// Build a config with a byte quota validated to `512 MiB..20 GiB`.
    pub fn new(root: impl Into<PathBuf>, quota_bytes: u64) -> Result<Self, CatalogError> {
        if !(MIN_QUOTA_BYTES..=MAX_QUOTA_BYTES).contains(&quota_bytes) {
            return Err(CatalogError::Invalid(format!(
                "quota {quota_bytes} outside {}..{} bytes",
                MIN_QUOTA_BYTES, MAX_QUOTA_BYTES
            )));
        }
        Ok(Self {
            root: root.into(),
            quota_bytes,
            image_cap_bytes: IMAGE_MAX_BYTES,
            video_cap_bytes: VIDEO_MAX_BYTES,
        })
    }

    /// Build a config from a quota in MiB (`512..=20480`).
    pub fn from_quota_mib(root: impl Into<PathBuf>, quota_mib: u64) -> Result<Self, CatalogError> {
        if !(512..=20_480).contains(&quota_mib) {
            return Err(CatalogError::Invalid(format!("quota_mib {quota_mib} outside 512..=20480")));
        }
        Self::new(root, quota_mib * 1024 * 1024)
    }

    /// Default 2 GiB config.
    pub fn default_at(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            quota_bytes: DEFAULT_QUOTA_BYTES,
            image_cap_bytes: IMAGE_MAX_BYTES,
            video_cap_bytes: VIDEO_MAX_BYTES,
        }
    }

    /// Effective download cap for a media kind, clamped to the hard per-kind ceilings.
    pub fn cap_for_kind(&self, kind: &str) -> Result<u64, CatalogError> {
        match kind {
            "image" => Ok(self.image_cap_bytes.min(IMAGE_MAX_BYTES)),
            "video" => Ok(self.video_cap_bytes.min(VIDEO_MAX_BYTES)),
            other => Err(CatalogError::Invalid(format!("unsupported media kind '{other}'"))),
        }
    }
}

/// Metadata for one cached object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheMeta {
    /// Logical catalog entry id.
    pub key: String,
    /// SHA-256 of object bytes.
    pub sha256: String,
    /// Object size in bytes.
    pub bytes: u64,
    /// `image` or `video`.
    pub kind: String,
    /// License string.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Last access unix seconds (LRU order).
    pub atime: u64,
    /// Pinned by the active wallpaper (never evicted).
    pub pinned: bool,
}

/// Cache status snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheStatus {
    /// Number of cached objects.
    pub entries: usize,
    /// Pinned object count.
    pub pinned: usize,
    /// Total cached bytes.
    pub total_bytes: u64,
    /// Quota in bytes.
    pub quota_bytes: u64,
    /// Bytes reclaimed to get back under quota (`0` when within quota).
    pub over_quota_bytes: u64,
    /// Oldest access timestamp.
    pub oldest_atime: Option<u64>,
}

/// Request to store one object in the cache. `Debug` strictly redacts URL query secrets and
/// sensitive headers (such as `X-API-Key` or `Authorization`).
#[derive(Clone)]
pub struct CachePut {
    /// Logical entry id.
    pub key: String,
    /// Verified `https://` master URL.
    pub url: String,
    /// Expected SHA-256 hex.
    pub expected_sha256: String,
    /// `image` or `video`.
    pub kind: String,
    /// License string.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Optional request headers.
    pub headers: Vec<(String, String)>,
}

impl std::fmt::Debug for CachePut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted_headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if crate::fetcher::header_is_sensitive(name) {
                    (name.as_str(), "<redacted>")
                } else {
                    (name.as_str(), value.as_str())
                }
            })
            .collect();
        f.debug_struct("CachePut")
            .field("key", &self.key)
            .field("url", &crate::url::redact_url_for_log(&self.url))
            .field("expected_sha256", &self.expected_sha256)
            .field("kind", &self.kind)
            .field("license", &self.license)
            .field("attribution", &self.attribution)
            .field("headers", &redacted_headers)
            .finish()
    }
}

impl CachePut {
    /// Build a put request from a validated catalog entry.
    pub fn from_entry(entry: &Entry) -> Self {
        Self {
            key: entry.id.clone(),
            url: entry.master_url.clone(),
            expected_sha256: entry.sha256.clone(),
            kind: entry.kind.clone(),
            license: entry.license.clone(),
            attribution: entry.attribution.clone(),
            headers: Vec::new(),
        }
    }
}

/// Outcome of a cache put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachePutOutcome {
    /// Final object path.
    pub path: PathBuf,
    /// Object size.
    pub bytes: u64,
    /// Verified SHA-256.
    pub sha256: String,
    /// True when the network was used.
    pub downloaded: bool,
    /// Keys evicted to satisfy the quota.
    pub evicted: Vec<String>,
}

/// Outcome of `gc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcReport {
    /// Metadata entries removed (missing files or evicted).
    pub removed_entries: usize,
    /// Object files deleted.
    pub removed_objects: usize,
    /// Stale `.part` files deleted.
    pub removed_parts: usize,
    /// Bytes freed.
    pub freed_bytes: u64,
    /// Bytes remaining.
    pub total_bytes: u64,
    /// Quota in bytes.
    pub quota_bytes: u64,
    /// Pinned entries kept.
    pub pinned: usize,
}

/// Disk-backed LRU cache.
#[derive(Debug, Clone)]
pub struct DiskCache {
    config: CacheConfig,
    entries: Vec<CacheMeta>,
}

impl DiskCache {
    /// Open or initialize the cache at `config.root`.
    pub fn open(config: CacheConfig) -> Result<Self, CatalogError> {
        ensure_safe_dir(&config.root)?;
        ensure_safe_dir(&config.root.join("objects"))?;
        let lock_path = config.root.join(".cache.lock");
        let key = lock_key(&config.root);
        let cache = with_path_lock(&lock_path, &key, || {
            let root = &config.root;
            let mut dirty = false;
            let raw_entries = read_index_for_write(root)?;
            let (entries, changed) = reconcile_entries(root, raw_entries)?;
            if changed {
                dirty = true;
            }
            let mut cache = Self { config: config.clone(), entries };
            if cache.unique_bytes() > cache.config.quota_bytes {
                let mut next = cache.entries.clone();
                let (_, victim_shas) = plan_evict_lru(&mut next, cache.config.quota_bytes, None);
                save_entries(root, &next)?;
                cache.entries = next;
                for sha in victim_shas {
                    if let Err(re) = cache.remove_object_if_unreferenced(&sha) {
                        eprintln!("rastra: failed to remove evicted object {sha}: {re}");
                    }
                }
                dirty = false;
            }
            if dirty {
                save_entries(root, &cache.entries)?;
            }
            Ok(cache)
        })?;
        Ok(cache)
    }

    /// Read-only configuration.
    pub fn config(&self) -> &CacheConfig {
        &self.config
    }

    /// Cached metadata snapshot.
    pub fn entries(&self) -> &[CacheMeta] {
        &self.entries
    }

    /// Object path for a validated 64-char lowercase hex SHA-256.
    fn object_path(&self, sha256: &str) -> PathBuf {
        debug_assert!(is_hex_lower(sha256, 64));
        self.config.root.join("objects").join(sha256)
    }

    /// Path of a cached entry key when present on disk.
    pub fn path_for(&self, key: &str) -> Option<PathBuf> {
        let meta = self.entries.iter().find(|e| e.key == key)?;
        let path = self.object_path(&meta.sha256);
        is_regular_file(&path).then_some(path)
    }

    fn unique_bytes(&self) -> u64 {
        unique_bytes_of(&self.entries)
    }

    fn remove_object_if_unreferenced(&self, sha256: &str) -> Result<(), CatalogError> {
        if self.entries.iter().any(|e| e.sha256 == sha256) {
            return Ok(());
        }
        remove_object_file(&self.config.root, sha256)
    }

    /// Reload the latest `index.json` from disk under the cache lock, pruning missing objects
    /// and reconciling stored byte sizes against actual regular-file lengths on disk.
    fn reload_locked(&mut self) -> Result<(), CatalogError> {
        let root = self.config.root.clone();
        let raw_entries = read_index_for_write(&root)?;
        let (entries, _) = reconcile_entries(&root, raw_entries)?;
        self.entries = entries;
        Ok(())
    }

    /// Current status snapshot.
    pub fn status(&self) -> CacheStatus {
        let total_bytes = self.unique_bytes();
        CacheStatus {
            entries: self.entries.len(),
            pinned: self.entries.iter().filter(|e| e.pinned).count(),
            total_bytes,
            quota_bytes: self.config.quota_bytes,
            over_quota_bytes: total_bytes.saturating_sub(self.config.quota_bytes),
            oldest_atime: self.entries.iter().map(|e| e.atime).min(),
        }
    }

    /// Pin or unpin an entry (active wallpaper is pinned so GC never evicts it).
    pub fn set_pinned(&mut self, key: &str, pinned: bool) -> Result<(), CatalogError> {
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        let key = key.to_string();
        with_path_lock(&lock_path, &lock_key, || {
            self.reload_locked()?;
            let mut next = self.entries.clone();
            let meta = next
                .iter_mut()
                .find(|e| e.key == key)
                .ok_or_else(|| CatalogError::NotFound(format!("cache key '{key}'")))?;
            meta.pinned = pinned;
            save_entries(&root, &next)?;
            self.entries = next;
            Ok(())
        })
    }

    /// Atomically replace the pinned entry set in one index write.
    ///
    /// Unpins every entry and pins `new_pinned` (if it exists in the cache). Returns `Ok(())`
    /// even when `new_pinned` is `None` or absent, after unpinning all other entries.
    pub fn replace_pins(&mut self, new_pinned: Option<&str>) -> Result<(), CatalogError> {
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        let target = new_pinned.map(str::to_string);
        with_path_lock(&lock_path, &lock_key, || {
            self.reload_locked()?;
            let mut next = self.entries.clone();
            for entry in &mut next {
                entry.pinned = target.as_deref().is_some_and(|k| entry.key == k);
            }
            save_entries(&root, &next)?;
            self.entries = next;
            Ok(())
        })
    }

    /// Update access time for LRU ordering.
    pub fn touch(&mut self, key: &str, now_unix: u64) -> Result<(), CatalogError> {
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        let key = key.to_string();
        with_path_lock(&lock_path, &lock_key, || {
            self.reload_locked()?;
            let mut next = self.entries.clone();
            let meta = next
                .iter_mut()
                .find(|e| e.key == key)
                .ok_or_else(|| CatalogError::NotFound(format!("cache key '{key}'")))?;
            meta.atime = now_unix;
            save_entries(&root, &next)?;
            self.entries = next;
            Ok(())
        })
    }

    /// Remove a corrupt cached object and all metadata entries referencing it, under lock.
    pub fn remove_corrupt_object(&mut self, sha256: &str) -> Result<(), CatalogError> {
        if !is_hex_lower(sha256, 64) {
            return Err(CatalogError::Invalid("sha256 must be 64 lowercase hex".into()));
        }
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        let sha = sha256.to_string();
        with_path_lock(&lock_path, &lock_key, || {
            self.reload_locked()?;
            remove_object_file(&root, &sha)?;
            let before = self.entries.len();
            self.entries.retain(|e| e.sha256 != sha);
            if self.entries.len() != before {
                save_entries(&root, &self.entries)?;
            }
            Ok(())
        })
    }

    /// Download (or reuse) a verified object, then evict unpinned LRU entries to fit the quota.
    pub fn put(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        put: &CachePut,
        now_unix: u64,
    ) -> Result<CachePutOutcome, CatalogError> {
        validate_put(put)?;
        let cap = self.config.cap_for_kind(&put.kind)?;
        let dest = self.object_path(&put.expected_sha256);
        ensure_safe_dir(&self.config.root.join("objects"))?;
        let mut downloaded = false;
        let mut bytes = 0u64;
        let mut have_valid = false;
        let mut part_to_commit: Option<PathBuf> = None;
        if is_regular_file(&dest) {
            match crate::fetcher::verify_file(&dest, &put.expected_sha256, cap) {
                Ok(b) => {
                    bytes = b;
                    have_valid = true;
                }
                Err(CatalogError::SizeCap { .. }) => {
                    remove_file_checked(&dest, "remove oversized cached object")?;
                }
                Err(CatalogError::HashMismatch { .. }) => {
                    remove_file_checked(&dest, "remove corrupt cached object")?;
                }
                Err(e) => return Err(e),
            }
        } else if fs::symlink_metadata(&dest).is_ok() {
            // Non-regular entry (e.g. symlink) at the content-addressed path: unlink only the link.
            remove_file_checked(&dest, "remove non-regular cached object")?;
        }
        if !have_valid {
            let mut req = FetchRequest::get(&put.url, cap).with_header("User-Agent", "RastraCatalog/1.1");
            if put.url.contains("artic.edu") {
                req = req.with_header("AIC-User-Agent", "RastraCatalog/1.1 (+https://github.com/azixxxxx/rastra)");
            }
            for (name, value) in &put.headers {
                req = req.with_header(name, value);
            }
            let part = crate::fetcher::unique_part_path(&dest);
            let resp = match fetcher.fetch_to_file(&req, &part) {
                Ok(resp) => resp,
                Err(e) => {
                    if let Err(cleanup) = remove_file_checked(&part, "cleanup part file") {
                        return Err(CatalogError::Io(format!("{e}; {cleanup}")));
                    }
                    return Err(e);
                }
            };
            if resp.status != 200 {
                remove_file_checked(&part, "cleanup non-200 part file")?;
                return Err(CatalogError::Fetch(format!(
                    "{}: HTTP {}",
                    crate::url::redact_url_for_log(&put.url),
                    resp.status
                )));
            }
            if !resp.final_url.is_empty() {
                let Some((expected_host, _)) = crate::url::parse_https(&put.url) else {
                    remove_file_checked(&part, "cleanup rejected URL part file")?;
                    return Err(CatalogError::Url(format!(
                        "cache URL rejected: {}",
                        crate::url::redact_url_for_log(&put.url)
                    )));
                };
                let Some((final_host, _)) = crate::url::parse_https(&resp.final_url) else {
                    remove_file_checked(&part, "cleanup rejected final URL part file")?;
                    return Err(CatalogError::Url(format!(
                        "cache final URL rejected: {}",
                        crate::url::redact_url_for_log(&resp.final_url)
                    )));
                };
                if final_host != expected_host {
                    remove_file_checked(&part, "cleanup redirect mismatch part file")?;
                    return Err(CatalogError::Url(format!(
                        "cache redirect host mismatch: expected '{expected_host}', got '{final_host}'"
                    )));
                }
            }
            if resp.bytes > cap {
                remove_file_checked(&part, "cleanup oversized part file")?;
                return Err(CatalogError::SizeCap { cap, got: resp.bytes });
            }
            let (written, actual) = match crate::fetcher::hash_file(&part) {
                Ok(v) => v,
                Err(e) => {
                    if let Err(cleanup) = remove_file_checked(&part, "cleanup part file") {
                        return Err(CatalogError::Io(format!("{e}; {cleanup}")));
                    }
                    return Err(e);
                }
            };
            if written > cap {
                remove_file_checked(&part, "cleanup oversized hashed part file")?;
                return Err(CatalogError::SizeCap { cap, got: written });
            }
            if actual != put.expected_sha256 {
                remove_file_checked(&part, "cleanup mismatched part file")?;
                return Err(CatalogError::HashMismatch { expected: put.expected_sha256.clone(), actual });
            }
            // Commit `.part -> object` only under the cache lock so a concurrent GC can never
            // observe the freshly downloaded object as unreferenced before metadata is saved.
            part_to_commit = Some(part);
            bytes = written;
            downloaded = true;
        }
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        let mut part_committed = false;
        let lock_res = with_path_lock(&lock_path, &lock_key, || {
            ensure_safe_dir(&root.join("objects"))?;
            if let Some(part) = part_to_commit.as_ref() {
                if let Err(e) = crate::fetcher::rename_atomic(part, &dest) {
                    if let Err(re) = remove_file_checked(part, "cleanup failed commit part") {
                        eprintln!("rastra: {re}");
                    }
                    return Err(CatalogError::Io(format!("commit {}: {e}", dest.display())));
                }
                part_committed = true;
            }
            self.reload_locked()?;
            let old_entry = self.entries.iter().find(|e| e.key == put.key).cloned();
            let new_sha = put.expected_sha256.as_str();
            // Plan phase: compute exact non-evictable unique bytes (all other pinned objects PLUS
            // the protected incoming object `new_sha`) BEFORE evicting any LRU victims.
            let mut agg: HashMap<&str, (u64, bool)> = HashMap::new();
            for e in self.entries.iter().filter(|e| e.key != put.key) {
                let slot = agg.entry(e.sha256.as_str()).or_insert((e.bytes, false));
                if e.bytes > slot.0 {
                    slot.0 = e.bytes;
                }
                slot.1 |= e.pinned;
            }
            let slot = agg.entry(new_sha).or_insert((bytes, true));
            if bytes > slot.0 {
                slot.0 = bytes;
            }
            slot.1 = true;
            let non_evictable_bytes = agg
                .values()
                .filter(|(_, protected)| *protected)
                .fold(0u64, |acc, (b, _)| acc.saturating_add(*b));
            if non_evictable_bytes > self.config.quota_bytes {
                // Never destroy victims or objects still referenced by existing entries when the
                // put cannot possibly fit.
                if let Err(re) = self.remove_object_if_unreferenced(new_sha) {
                    eprintln!("rastra: failed to clean over-quota object {new_sha}: {re}");
                }
                return Err(CatalogError::SizeCap { cap: self.config.quota_bytes, got: bytes });
            }
            let pinned = old_entry.as_ref().is_some_and(|e| e.pinned);
            let mut next_entries = self.entries.clone();
            next_entries.retain(|e| e.key != put.key);
            next_entries.push(CacheMeta {
                key: put.key.clone(),
                sha256: put.expected_sha256.clone(),
                bytes,
                kind: put.kind.clone(),
                license: put.license.clone(),
                attribution: put.attribution.clone(),
                atime: now_unix,
                pinned,
            });
            // Plan eviction non-destructively BEFORE saving the index: if `save_entries` fails
            // (e.g., Windows sharing violation), zero victim files have been deleted yet.
            let (evicted, victim_shas) =
                plan_evict_lru(&mut next_entries, self.config.quota_bytes, Some(&put.key));
            if unique_bytes_of(&next_entries) > self.config.quota_bytes {
                if let Err(re) = self.remove_object_if_unreferenced(new_sha) {
                    eprintln!("rastra: failed to clean rolled-back object {new_sha}: {re}");
                }
                return Err(CatalogError::SizeCap { cap: self.config.quota_bytes, got: bytes });
            }
            if let Err(e) = save_entries(&root, &next_entries) {
                if let Err(re) = self.remove_object_if_unreferenced(new_sha) {
                    eprintln!("rastra: failed to clean unsaved object {new_sha}: {re}");
                }
                return Err(e);
            }
            self.entries = next_entries;
            for sha in victim_shas {
                if let Err(re) = self.remove_object_if_unreferenced(&sha) {
                    eprintln!("rastra: failed to remove evicted object {sha}: {re}");
                }
            }
            if let Some(old) = old_entry {
                if old.sha256 != put.expected_sha256 {
                    if let Err(re) = self.remove_object_if_unreferenced(&old.sha256) {
                        eprintln!("rastra: failed to remove replaced object {}: {re}", old.sha256);
                    }
                }
            }
            Ok(evicted)
        });
        let evicted = match lock_res {
            Ok(evicted) => evicted,
            Err(e) => {
                if !part_committed {
                    if let Some(part) = part_to_commit.as_ref() {
                        if let Err(re) = remove_file_checked(part, "cleanup uncommitted part") {
                            eprintln!("rastra: {re}");
                        }
                    }
                }
                return Err(e);
            }
        };
        Ok(CachePutOutcome { path: dest, bytes, sha256: put.expected_sha256.clone(), downloaded, evicted })
    }

    /// Remove stale `.part` files, missing entries, unreferenced objects, and evict to quota.
    pub fn gc(&mut self, _now_unix: u64) -> Result<GcReport, CatalogError> {
        let root = self.config.root.clone();
        let lock_path = root.join(".cache.lock");
        let lock_key = lock_key(&root);
        with_path_lock(&lock_path, &lock_key, || {
            let objects = root.join("objects");
            ensure_safe_dir(&root)?;
            ensure_safe_dir(&objects)?;
            self.reload_locked()?;
            let mut freed_bytes = 0u64;
            let mut removed_parts = 0usize;
            let stale_before = unix_now().saturating_sub(600);
            for entry in fs::read_dir(&objects)? {
                let entry = entry?;
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                // Never follow symlinks/reparse points inside managed cache directories.
                if !is_regular_meta(&meta) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if !name.ends_with(".part") {
                    continue;
                }
                // Skip `.part` files younger than the staleness threshold (active downloads).
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if modified > stale_before {
                    continue;
                }
                let size = meta.len();
                match remove_file_checked(&path, "remove stale part file") {
                    Ok(()) => {
                        removed_parts += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                    Err(e) => {
                        // A locked `.part` may belong to a long active download on Windows; skip
                        // rather than aborting the entire GC pass.
                        eprintln!("rastra: gc skipped locked part {}: {e}", path.display());
                    }
                }
            }
            let before = self.entries.len();
            let (reconciled, _) = reconcile_entries(&root, self.entries.clone())?;
            self.entries = reconciled;
            let mut removed_entries = before.saturating_sub(self.entries.len());
            let before_evict_bytes = self.unique_bytes();
            let mut next_entries = self.entries.clone();
            let (evicted, victim_shas) =
                plan_evict_lru(&mut next_entries, self.config.quota_bytes, None);
            removed_entries += evicted.len();
            save_entries(&root, &next_entries)?;
            self.entries = next_entries;
            freed_bytes = freed_bytes.saturating_add(before_evict_bytes.saturating_sub(self.unique_bytes()));
            for sha in victim_shas {
                if let Err(e) = self.remove_object_if_unreferenced(&sha) {
                    eprintln!("rastra: gc skipped locked evicted object {sha}: {e}");
                }
            }
            let referenced: HashSet<&str> = self.entries.iter().map(|e| e.sha256.as_str()).collect();
            let mut removed_objects = 0usize;
            for entry in fs::read_dir(&objects)? {
                let entry = entry?;
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                if !is_regular_meta(&meta) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if name.ends_with(".part") {
                    continue;
                }
                // Only ever delete content-addressed object names (`[0-9a-f]{64}`).
                if !is_hex_lower(name, 64) {
                    continue;
                }
                if !referenced.contains(name) {
                    let size = meta.len();
                    match remove_file_checked(&path, "remove orphan object") {
                        Ok(()) => {
                            removed_objects += 1;
                            freed_bytes = freed_bytes.saturating_add(size);
                        }
                        Err(e) => {
                            eprintln!("rastra: gc skipped locked orphan {}: {e}", path.display());
                        }
                    }
                }
            }
            // Also sweep stale `index.json.*.tmp` leftovers from crashed atomic saves.
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                if !is_regular_meta(&meta) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if !(name.starts_with("index.json.") && name.ends_with(".tmp")) {
                    continue;
                }
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if modified > stale_before {
                    continue;
                }
                let size = meta.len();
                match remove_file_checked(&path, "remove stale index temp file") {
                    Ok(()) => {
                        removed_parts += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                    Err(e) => {
                        eprintln!("rastra: gc skipped locked index temp {}: {e}", path.display());
                    }
                }
            }
            let total_bytes = self.unique_bytes();
            Ok(GcReport {
                removed_entries,
                removed_objects,
                removed_parts,
                freed_bytes,
                total_bytes,
                quota_bytes: self.config.quota_bytes,
                pinned: self.entries.iter().filter(|e| e.pinned).count(),
            })
        })
    }
}

fn unique_bytes_of(entries: &[CacheMeta]) -> u64 {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut total = 0u64;
    for e in entries {
        if seen.insert(e.sha256.as_str()) {
            total = total.saturating_add(e.bytes);
        }
    }
    total
}

/// Non-destructively remove LRU victims from `entries` until within `quota_bytes`, returning
/// `(evicted_keys, victim_shas)` for post-save unlinking.
fn plan_evict_lru(
    entries: &mut Vec<CacheMeta>,
    quota_bytes: u64,
    protect_key: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let mut evicted = Vec::new();
    let mut victim_shas = Vec::new();
    loop {
        if unique_bytes_of(entries) <= quota_bytes {
            break;
        }
        let candidate = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.pinned && protect_key != Some(e.key.as_str()))
            .min_by(|(_, a), (_, b)| a.atime.cmp(&b.atime).then_with(|| a.key.cmp(&b.key)))
            .map(|(i, _)| i);
        let Some(idx) = candidate else { break };
        let meta = entries.remove(idx);
        evicted.push(meta.key);
        if !victim_shas.contains(&meta.sha256) {
            victim_shas.push(meta.sha256);
        }
    }
    (evicted, victim_shas)
}

/// Reconcile index entries against `objects/` on disk without silently dropping entries on
/// transient I/O errors (only `NotFound` or non-regular files are pruned).
fn reconcile_entries(
    root: &Path,
    entries: Vec<CacheMeta>,
) -> Result<(Vec<CacheMeta>, bool), CatalogError> {
    let objects = root.join("objects");
    let mut kept = Vec::with_capacity(entries.len());
    let mut changed = false;
    for mut e in entries {
        let path = objects.join(&e.sha256);
        match crate::fetcher::retry_transient_io(|| fs::symlink_metadata(&path)) {
            Ok(meta) if is_regular_meta(&meta) => {
                if e.bytes != meta.len() {
                    e.bytes = meta.len();
                    changed = true;
                }
                kept.push(e);
            }
            Ok(_) => {
                changed = true;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                changed = true;
            }
            Err(err) => {
                return Err(CatalogError::Io(format!("stat {}: {err}", path.display())));
            }
        }
    }
    Ok((kept, changed))
}

/// Read `index.json` for a mutating operation; corrupt (Json/Invalid) indexes are quarantined,
/// while transient I/O errors propagate without wiping the cache.
fn read_index_for_write(root: &Path) -> Result<Vec<CacheMeta>, CatalogError> {
    let index_path = root.join("index.json");
    let parsed = match crate::fetcher::open_no_follow_read(&index_path) {
        Ok(file) => {
            let meta = file.metadata()?;
            if !is_regular_meta(&meta) {
                drop(file);
                return Err(CatalogError::Io(format!(
                    "cache index {} is not a regular file",
                    index_path.display()
                )));
            }
            let len = meta.len();
            if len > MAX_CACHE_INDEX_BYTES {
                drop(file);
                Err(CatalogError::Invalid("cache index exceeds size cap".into()))
            } else {
                let mut buf = Vec::with_capacity(len as usize);
                // `take()` consumes and drops `file` before quarantine rename/remove.
                file.take(MAX_CACHE_INDEX_BYTES + 1).read_to_end(&mut buf)?;
                if buf.len() as u64 > MAX_CACHE_INDEX_BYTES {
                    Err(CatalogError::Invalid("cache index exceeds size cap".into()))
                } else {
                    parse_cache_index(&buf)
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(CatalogError::Io(format!("open {}: {e}", index_path.display()))),
    };
    match parsed {
        Ok(entries) => Ok(entries),
        Err(e @ (CatalogError::Json(_) | CatalogError::Invalid(_))) => {
            let backup = root.join(format!(
                "index.json.corrupt.{}.{}",
                unix_now(),
                crate::fetcher::unique_temp_tag()
            ));
            eprintln!(
                "rastra: disk cache index corrupt ({e}); quarantining to {}",
                backup.display()
            );
            if let Err(re) = crate::fetcher::rename_atomic(&index_path, &backup) {
                eprintln!("rastra: failed to quarantine corrupt cache index: {re}");
                remove_file_checked(&index_path, "remove corrupt cache index")?;
            }
            Ok(Vec::new())
        }
        Err(e) => Err(e),
    }
}

fn serialize_index(entries: &[CacheMeta]) -> String {
    let mut out = String::new();
    out.push_str("{\"schema\":");
    json::write_json_string(CACHE_SCHEMA, &mut out);
    out.push_str(",\"entries\":[");
    for (i, e) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('{');
        out.push_str("\"key\":");
        json::write_json_string(&e.key, &mut out);
        out.push_str(",\"sha256\":");
        json::write_json_string(&e.sha256, &mut out);
        out.push_str(&format!(",\"bytes\":{},\"kind\":", e.bytes));
        json::write_json_string(&e.kind, &mut out);
        out.push_str(",\"license\":");
        json::write_json_string(&e.license, &mut out);
        out.push_str(",\"attribution\":");
        json::write_json_string(&e.attribution, &mut out);
        out.push_str(&format!(",\"atime\":{},\"pinned\":{}}}", e.atime, e.pinned));
    }
    out.push_str("]}\n");
    out
}

/// Atomically write `index.json` via a unique `create_new` temp file + `sync_all` + rename.
/// Caller must hold the cache lock.
fn save_entries(root: &Path, entries: &[CacheMeta]) -> Result<(), CatalogError> {
    ensure_safe_dir(root)?;
    let out = serialize_index(entries);
    if out.len() as u64 > MAX_CACHE_INDEX_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_CACHE_INDEX_BYTES,
            got: out.len() as u64,
        });
    }
    let path = root.join("index.json");
    let (tmp, mut f) = create_unique_temp_file(root, |tag| format!("index.json.{tag}.tmp"))?;
    let write_res = (|| -> Result<(), CatalogError> {
        f.write_all(out.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    drop(f);
    if let Err(e) = write_res {
        if let Err(re) = remove_file_checked(&tmp, "cleanup failed index temp file") {
            eprintln!("rastra: {re}");
        }
        return Err(e);
    }
    if let Err(e) = crate::fetcher::rename_atomic(&tmp, &path) {
        if let Err(re) = remove_file_checked(&tmp, "cleanup uncommitted index temp file") {
            eprintln!("rastra: {re}");
        }
        return Err(CatalogError::Io(format!("commit {}: {e}", path.display())));
    }
    Ok(())
}

fn remove_object_file(root: &Path, sha256: &str) -> Result<(), CatalogError> {
    if !is_hex_lower(sha256, 64) {
        return Err(CatalogError::Invalid("sha256 must be 64 lowercase hex".into()));
    }
    remove_file_checked(&root.join("objects").join(sha256), "remove object")
}

pub(crate) fn remove_file_checked(path: &Path, context: &str) -> Result<(), CatalogError> {
    match crate::fetcher::remove_file_retry(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CatalogError::Io(format!("{context}: {}: {e}", path.display()))),
    }
}

fn validate_put(put: &CachePut) -> Result<(), CatalogError> {
    if put.key.is_empty() || put.key.len() > 128 {
        return Err(CatalogError::Invalid("cache key must be 1..128 bytes".into()));
    }
    if put.key.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(CatalogError::Invalid("cache key contains control characters".into()));
    }
    if put.attribution.len() > MAX_ATTRIBUTION_BYTES {
        return Err(CatalogError::Invalid(format!(
            "cache attribution exceeds {MAX_ATTRIBUTION_BYTES} bytes"
        )));
    }
    if put.attribution.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(CatalogError::Invalid("cache attribution contains control characters".into()));
    }
    if !is_hex_lower(&put.expected_sha256, 64) {
        return Err(CatalogError::Invalid("expected_sha256 must be 64 lowercase hex".into()));
    }
    if put.kind != "image" && put.kind != "video" {
        return Err(CatalogError::Invalid(format!("unsupported media kind '{}'", put.kind)));
    }
    // Enforce the hard per-kind caps regardless of config overrides.
    size_cap_for_kind(&put.kind)?;
    let whitelist = is_license_allowed(&put.license);
    if whitelist {
        if !crate::url::is_catalog_asset_url(&put.url) {
            return Err(CatalogError::Url(format!(
                "cache download URL host is not on the catalog allowlist: {}",
                crate::url::redact_url_for_log(&put.url)
            )));
        }
    } else {
        let byok_ok = (put.license == "Pixabay Content License"
            && license_allowed_for_origin(&put.license, Origin::ByokPixabay))
            || (put.license == "Wallhaven Unverified"
                && license_allowed_for_origin(&put.license, Origin::OptInWallhaven))
            || (put.license == crate::connectors::alphacoders::ALPHACODERS_LICENSE
                && license_allowed_for_origin(&put.license, Origin::ByokAlphaCoders))
            || (put.license == crate::connectors::konachan::KONACHAN_LICENSE
                && license_allowed_for_origin(&put.license, Origin::OptInKonachan));
        if !byok_ok {
            return Err(CatalogError::License(format!("cache rejected license '{}'", put.license)));
        }
        if !crate::url::is_byok_asset_url(&put.url) {
            return Err(CatalogError::Url(format!(
                "cache download URL host is not on the BYOK allowlist: {}",
                crate::url::redact_url_for_log(&put.url)
            )));
        }
    }
    Ok(())
}

fn parse_cache_index(bytes: &[u8]) -> Result<Vec<CacheMeta>, CatalogError> {
    let root = json::parse(bytes)?;
    if root.str_field("schema") != Some(CACHE_SCHEMA) {
        return Err(CatalogError::Invalid("cache index schema mismatch".into()));
    }
    let arr = root
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("cache index missing entries".into()))?;
    let mut out = Vec::with_capacity(arr.len());
    let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    for v in arr {
        let key = v.str_field("key").unwrap_or("").to_string();
        let sha256 = v.str_field("sha256").unwrap_or("").to_string();
        if key.is_empty() || !is_hex_lower(&sha256, 64) {
            return Err(CatalogError::Invalid("cache index entry invalid".into()));
        }
        if !seen_keys.insert(key.clone()) {
            return Err(CatalogError::Invalid("cache index duplicate key".into()));
        }
        out.push(CacheMeta {
            key,
            sha256,
            bytes: v.get("bytes").and_then(Value::as_u64).unwrap_or(0),
            kind: v.str_field("kind").unwrap_or("image").to_string(),
            license: v.str_field("license").unwrap_or("").to_string(),
            attribution: v.str_field("attribution").unwrap_or("").to_string(),
            atime: v.get("atime").and_then(Value::as_u64).unwrap_or(0),
            pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    Ok(out)
}

/// Current unix timestamp in seconds.
pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Human-readable status line for CLI output.
pub fn format_status(status: &CacheStatus) -> String {
    format!(
        "entries={} pinned={} total_mib={:.2} quota_mib={:.2} over_quota_mib={:.2} oldest_atime={}",
        status.entries,
        status.pinned,
        status.total_bytes as f64 / (1024.0 * 1024.0),
        status.quota_bytes as f64 / (1024.0 * 1024.0),
        status.over_quota_bytes as f64 / (1024.0 * 1024.0),
        status.oldest_atime.map(|v| v.to_string()).unwrap_or_else(|| "none".to_string())
    )
}

/// Ensure a cache root exists (helper for CLI status/gc).
pub fn ensure_root(root: &Path) -> Result<(), CatalogError> {
    fs::create_dir_all(root.join("objects"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use crate::sha256::sha256_hex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bp-catalog-cache-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn put_for(key: &str, body: &[u8], kind: &str) -> CachePut {
        CachePut {
            key: key.to_string(),
            url: format!("https://images.metmuseum.org/CRDImages/ep/original/{key}.jpg"),
            expected_sha256: sha256_hex(body),
            kind: kind.to_string(),
            license: "CC0-1.0".into(),
            attribution: "The Met".into(),
            headers: Vec::new(),
        }
    }

    #[test]
    fn quota_bounds_validated() {
        assert!(CacheConfig::from_quota_mib("/tmp/x", 511).is_err());
        assert!(CacheConfig::from_quota_mib("/tmp/x", 512).is_ok());
        assert!(CacheConfig::from_quota_mib("/tmp/x", 20_480).is_ok());
        assert!(CacheConfig::from_quota_mib("/tmp/x", 20_481).is_err());
        assert_eq!(CacheConfig::default_at("/tmp/x").quota_bytes, DEFAULT_QUOTA_BYTES);
    }

    #[test]
    fn put_verifies_and_evicts_lru_but_keeps_pinned() {
        let root = temp_root("lru");
        let mut config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        // Tiny quota via byte constructor is rejected, so use a custom 512 MiB quota and 3 small objects.
        let mut cache = DiskCache::open(config.clone()).unwrap();
        let bodies: Vec<Vec<u8>> = (0..3).map(|i| vec![i as u8 + 1; 1024]).collect();
        let mut fetcher = MemoryFetcher::default();
        let mut puts = Vec::new();
        for (i, body) in bodies.iter().enumerate() {
            let put = put_for(&format!("k{i}"), body, "image");
            fetcher.insert(&put.url, 200, body.clone());
            puts.push(put);
        }
        let first = cache.put(&mut fetcher, &puts[0], 100).unwrap();
        assert!(first.downloaded);
        assert!(first.evicted.is_empty());
        cache.set_pinned("k0", true).unwrap();
        cache.put(&mut fetcher, &puts[1], 200).unwrap();
        // Second put of k1 is a cache hit (no network call).
        let hit = cache.put(&mut fetcher, &puts[1], 250).unwrap();
        assert!(!hit.downloaded);
        cache.put(&mut fetcher, &puts[2], 300).unwrap();
        assert_eq!(cache.status().entries, 3);
        assert_eq!(cache.status().pinned, 1);

        // Force over-quota by lowering quota in a reopened config (same bytes, 512 MiB min still above 3 KiB).
        // Instead simulate with many entries to exceed a small quota using direct config override:
        config.quota_bytes = 1024;
        let mut cache2 = DiskCache::open(config).unwrap();
        let evicted = cache2.gc(400).unwrap();
        assert_eq!(evicted.total_bytes, 1024);
        assert_eq!(cache2.entries().len(), 1);
        assert_eq!(cache2.entries()[0].key, "k0");
        assert!(cache2.path_for("k0").is_some());
        assert!(cache2.path_for("k1").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hash_mismatch_never_caches() {
        let root = temp_root("hash");
        let mut cache = DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
        let body = b"evil".to_vec();
        let mut put = put_for("k", &body, "image");
        put.expected_sha256 = "b".repeat(64);
        let mut fetcher = MemoryFetcher::default();
        fetcher.insert(&put.url, 200, body);
        let err = cache.put(&mut fetcher, &put, 1).unwrap_err();
        assert!(matches!(err, CatalogError::HashMismatch { .. }));
        assert_eq!(cache.status().entries, 0);
        assert!(!root.join("objects").join(&put.expected_sha256).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn gc_removes_stale_parts_and_orphans() {
        let root = temp_root("gc");
        let mut cache = DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
        let body = vec![7u8; 4096];
        let mut fetcher = MemoryFetcher::default();
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body.clone());
        cache.put(&mut fetcher, &put, 10).unwrap();
        let stale = root.join("objects").join("stale.part");
        fs::write(&stale, b"partial").unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(old)
            .unwrap();
        fs::write(root.join("objects").join("orphan"), b"keep-arbitrary").unwrap();
        let orphan_hex = "a".repeat(64);
        fs::write(root.join("objects").join(&orphan_hex), b"orphan-bytes").unwrap();
        let report = cache.gc(20).unwrap();
        assert_eq!(report.removed_parts, 1);
        assert_eq!(report.removed_objects, 1);
        assert_eq!(report.total_bytes, 4096);
        assert!(report.freed_bytes >= 12);
        assert!(!stale.exists());
        assert!(!root.join("objects").join(&orphan_hex).exists());
        assert!(root.join("objects").join("orphan").exists(), "non-object files must never be deleted");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cap_overrides_are_clamped_and_overwrite_cleans_old_object() {
        let root = temp_root("capclamp");
        let mut config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        config.image_cap_bytes = 128 * 1024 * 1024;
        config.video_cap_bytes = 512 * 1024 * 1024;
        let mut cache = DiskCache::open(config).unwrap();
        assert_eq!(cache.config().cap_for_kind("image").unwrap(), IMAGE_MAX_BYTES);
        assert_eq!(cache.config().cap_for_kind("video").unwrap(), VIDEO_MAX_BYTES);
        // Key overwrite with new bytes removes the old unreferenced object file.
        let mut fetcher = MemoryFetcher::default();
        let body_a = vec![1u8; 2048];
        let put_a = put_for("k", &body_a, "image");
        fetcher.insert(&put_a.url, 200, body_a.clone());
        let out_a = cache.put(&mut fetcher, &put_a, 10).unwrap();
        let body_b = vec![2u8; 2048];
        let mut put_b = put_for("k", &body_b, "image");
        fetcher.insert(&put_b.url, 200, body_b.clone());
        put_b.expected_sha256 = sha256_hex(&body_b);
        let _ = cache.put(&mut fetcher, &put_b, 20).unwrap();
        assert!(!out_a.path.exists(), "old object must be removed on key overwrite");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn over_quota_put_fails_before_evicting_victims_and_preserves_prior_key() {
        let root = temp_root("plan");
        let mut config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        config.quota_bytes = 3072;
        let mut cache = DiskCache::open(config).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let pinned = put_for("pinned", &vec![3u8; 2048], "image");
        fetcher.insert(&pinned.url, 200, vec![3u8; 2048]);
        cache.put(&mut fetcher, &pinned, 1).unwrap();
        cache.set_pinned("pinned", true).unwrap();
        let victim = put_for("victim", &vec![4u8; 1024], "image");
        fetcher.insert(&victim.url, 200, vec![4u8; 1024]);
        cache.put(&mut fetcher, &victim, 2).unwrap();
        // New object 2048 B cannot fit beside pinned 2048 B within 3072 B quota even after evicting victim.
        let big = put_for("big", &vec![5u8; 2048], "image");
        fetcher.insert(&big.url, 200, vec![5u8; 2048]);
        let err = cache.put(&mut fetcher, &big, 3).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        // Victim survived (no destructive rollback) and pinned mapping intact.
        assert!(cache.path_for("victim").is_some(), "victim must not be evicted on failed put");
        assert!(cache.path_for("pinned").is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_index_is_quarantined_and_reopens_clean() {
        let root = temp_root("corruptidx");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        {
            let mut cache = DiskCache::open(config.clone()).unwrap();
            let mut fetcher = MemoryFetcher::default();
            let put = put_for("k", &vec![7u8; 1024], "image");
            fetcher.insert(&put.url, 200, vec![7u8; 1024]);
            cache.put(&mut fetcher, &put, 1).unwrap();
        }
        fs::write(root.join("index.json"), b"{broken").unwrap();
        let reopened = DiskCache::open(config).expect("corrupt index must recover");
        assert_eq!(reopened.status().entries, 0);
        let quarantined = fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("index.json.corrupt."));
        assert!(quarantined);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_foreign_hosts_and_redownloads_corrupt_objects() {
        let root = temp_root("host");
        let mut cache = DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
        let body = vec![9u8; 2048];
        let mut fetcher = MemoryFetcher::default();
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body.clone());
        let out = cache.put(&mut fetcher, &put, 10).unwrap();
        assert!(out.downloaded);
        // Shared sha256 across two keys counts storage bytes once.
        let mut second = put.clone();
        second.key = "k1".into();
        let shared = cache.put(&mut fetcher, &second, 20).unwrap();
        assert!(!shared.downloaded);
        assert_eq!(cache.status().entries, 2);
        assert_eq!(cache.status().total_bytes, 2048);
        // Corrupt the object file: next put removes and re-downloads it.
        fs::write(&out.path, b"corrupt").unwrap();
        let repaired = cache.put(&mut fetcher, &put, 30).unwrap();
        assert!(repaired.downloaded);
        assert_eq!(crate::fetcher::verify_file(&out.path, &put.expected_sha256, 64 * 1024 * 1024).unwrap(), 2048);
        // Foreign host is rejected even for a whitelisted license.
        let mut evil = put_for("k2", &body, "image");
        evil.url = "https://evil.example/x.jpg".into();
        assert!(matches!(cache.put(&mut fetcher, &evil, 40), Err(CatalogError::Url(_))));
        // BYOK license must use a BYOK host.
        let mut byok = put_for("k3", &body, "image");
        byok.license = "Pixabay Content License".into();
        assert!(matches!(cache.put(&mut fetcher, &byok, 50), Err(CatalogError::Url(_))));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_disallowed_license_and_video_cap() {
        let root = temp_root("lic");
        let mut cache = DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let mut put = put_for("k", b"data", "image");
        put.license = "CC-BY-SA-4.0".into();
        assert!(matches!(cache.put(&mut fetcher, &put, 1), Err(CatalogError::License(_))));
        assert_eq!(cache.config().cap_for_kind("video").unwrap(), 256 * 1024 * 1024);
        assert_eq!(cache.config().cap_for_kind("image").unwrap(), 64 * 1024 * 1024);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn caches_v21_extra_sources_with_strict_host_and_license_checks() {
        let root = temp_root("v21_sources");
        let mut cache = DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let cases = [
            (
                "alphacoders-1001",
                "https://images8.alphacoders.com/100/1001.jpg",
                crate::connectors::alphacoders::ALPHACODERS_LICENSE,
                b"alphacoders-bytes".as_slice(),
            ),
            (
                "konachan-220877",
                "https://konachan.net/image/09d2/220877.png",
                crate::connectors::konachan::KONACHAN_LICENSE,
                b"konachan-bytes".as_slice(),
            ),
            (
                "polyhaven-sky-bp-1",
                "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/sky/jpg_pretty/1.jpg",
                crate::connectors::polyhaven::POLYHAVEN_LICENSE,
                b"polyhaven-bytes".as_slice(),
            ),
            (
                "esawebb-weic2623a",
                "https://cdn.esawebb.org/archives/images/large/weic2623a.jpg",
                crate::connectors::space_feeds::SPACE_LICENSE,
                b"esawebb-bytes".as_slice(),
            ),
        ];
        for (i, (key, url, license, body)) in cases.iter().enumerate() {
            fetcher.insert(url, 200, body.to_vec());
            let put = CachePut {
                key: (*key).into(),
                url: (*url).into(),
                expected_sha256: sha256_hex(body),
                kind: "image".into(),
                license: (*license).into(),
                attribution: "test".into(),
                headers: Vec::new(),
            };
            let out = cache.put(&mut fetcher, &put, (i as u64) + 1).expect(key);
            assert!(out.downloaded, "{key}");
            assert!(cache.path_for(key).is_some(), "{key}");
        }
        // AlphaCoders license on non-BYOK host must still fail closed.
        let bad = CachePut {
            key: "bad-ac".into(),
            url: "https://evil.example/ac.jpg".into(),
            expected_sha256: sha256_hex(b"bad"),
            kind: "image".into(),
            license: crate::connectors::alphacoders::ALPHACODERS_LICENSE.into(),
            attribution: "test".into(),
            headers: Vec::new(),
        };
        assert!(matches!(cache.put(&mut fetcher, &bad, 99), Err(CatalogError::Url(_))));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_pins_atomically_swaps_pinned_set() {
        let root = temp_root("replacepins");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let mut cache = DiskCache::open(config.clone()).unwrap();
        let mut fetcher = MemoryFetcher::default();
        for i in 0..3u8 {
            let body = vec![i + 1; 1024];
            let put = put_for(&format!("k{i}"), &body, "image");
            fetcher.insert(&put.url, 200, body);
            cache.put(&mut fetcher, &put, 10 + u64::from(i)).unwrap();
        }
        cache.set_pinned("k0", true).unwrap();
        cache.replace_pins(Some("k2")).unwrap();
        assert_eq!(cache.status().pinned, 1);
        assert!(cache.entries().iter().find(|e| e.key == "k2").unwrap().pinned);
        assert!(!cache.entries().iter().find(|e| e.key == "k0").unwrap().pinned);

        let reopened = DiskCache::open(config).unwrap();
        assert_eq!(reopened.status().pinned, 1);
        assert!(reopened.entries().iter().find(|e| e.key == "k2").unwrap().pinned);

        let mut cache2 = reopened;
        cache2.replace_pins(Some("missing")).unwrap();
        assert_eq!(cache2.status().pinned, 0);
        cache2.replace_pins(None).unwrap();
        assert_eq!(cache2.status().pinned, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_disk_cache_put_pin_and_gc_preserve_all_entries() {
        let root = temp_root("concurrent");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let _ = DiskCache::open(config.clone()).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for t in 0..4u8 {
            let root = root.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let mut cache =
                    DiskCache::open(CacheConfig::from_quota_mib(&root, 512).unwrap()).unwrap();
                let mut fetcher = MemoryFetcher::default();
                let mut puts = Vec::new();
                for j in 0..3u8 {
                    let body = vec![t * 10 + j + 1; 1024 + usize::from(j)];
                    let put = put_for(&format!("t{t}-k{j}"), &body, "image");
                    fetcher.insert(&put.url, 200, body);
                    puts.push(put);
                }
                barrier.wait();
                for (j, put) in puts.iter().enumerate() {
                    cache
                        .put(&mut fetcher, put, 100 + u64::from(t) * 10 + j as u64)
                        .unwrap();
                    if j == 0 {
                        cache.set_pinned(&put.key, true).unwrap();
                    }
                }
                cache.gc(200).unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let reopened = DiskCache::open(config).unwrap();
        assert_eq!(
            reopened.entries().len(),
            12,
            "lost updates: {:?}",
            reopened.entries().iter().map(|e| e.key.clone()).collect::<Vec<_>>()
        );
        for e in reopened.entries() {
            assert!(reopened.path_for(&e.key).is_some(), "missing object for {}", e.key);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn gc_rejects_symlinked_objects_dir_and_never_follows_symlinked_files() {
        use std::os::unix::fs::symlink;
        let root = temp_root("symlink");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let mut cache = DiskCache::open(config).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let body = vec![5u8; 1024];
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body);
        cache.put(&mut fetcher, &put, 1).unwrap();

        let victim_dir = temp_root("victim");
        fs::create_dir_all(&victim_dir).unwrap();
        let victim = victim_dir.join("victim.txt");
        fs::write(&victim, b"precious").unwrap();
        let link_name = "b".repeat(64);
        symlink(&victim, root.join("objects").join(&link_name)).unwrap();
        cache.gc(2).unwrap();
        assert!(victim.exists(), "gc must not follow symlinks inside objects/");
        assert!(fs::symlink_metadata(root.join("objects").join(&link_name)).is_ok());

        let real_objects = root.join("objects_real");
        fs::rename(root.join("objects"), &real_objects).unwrap();
        symlink(&victim_dir, root.join("objects")).unwrap();
        let err = cache.gc(3).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        assert!(victim.exists(), "symlinked objects dir must not be enumerated/deleted");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&victim_dir);
    }

    #[test]
    fn shared_sha_pin_planning_rejects_before_evicting_shared_unpinned_entry() {
        let root = temp_root("sharedpin");
        let mut config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        config.quota_bytes = 2048;
        let mut cache = DiskCache::open(config).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let body = vec![3u8; 1024];
        let put_a = put_for("k1", &body, "image");
        fetcher.insert(&put_a.url, 200, body.clone());
        cache.put(&mut fetcher, &put_a, 1).unwrap();
        let put_b = put_for("k2", &body, "image");
        fetcher.insert(&put_b.url, 200, body.clone());
        cache.put(&mut fetcher, &put_b, 2).unwrap();
        cache.set_pinned("k2", true).unwrap();

        let big_body = vec![9u8; 2048];
        let big = put_for("big", &big_body, "image");
        fetcher.insert(&big.url, 200, big_body);
        let err = cache.put(&mut fetcher, &big, 3).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        assert!(cache.path_for("k1").is_some(), "unpinned shared entry must survive failed put");
        assert!(cache.path_for("k2").is_some());
        assert!(cache.entries().iter().any(|e| e.key == "k2" && e.pinned));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_rejects_index_over_size_cap_without_creating_file() {
        let root = temp_root("indexcap");
        fs::create_dir_all(root.join("objects")).unwrap();
        let entries: Vec<CacheMeta> = (0..9000)
            .map(|i| CacheMeta {
                key: format!("key-{i}"),
                sha256: format!("{:064x}", i),
                bytes: 1,
                kind: "image".into(),
                license: "CC0-1.0".into(),
                attribution: "x".repeat(500),
                atime: 1,
                pinned: false,
            })
            .collect();
        let err = save_entries(&root, &entries).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        assert!(!root.join("index.json").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn open_propagates_io_errors_without_quarantining_index() {
        let root = temp_root("ioidx");
        fs::create_dir_all(root.join("objects")).unwrap();
        fs::create_dir_all(root.join("index.json")).unwrap();
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let err = DiskCache::open(config).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)), "{err:?}");
        assert!(root.join("index.json").is_dir(), "transient Io must not quarantine/delete index");
        let quarantined = fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("index.json.corrupt."));
        assert!(!quarantined);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_corrupt_object_unlinks_and_prunes_referencing_entries() {
        let root = temp_root("rmcorrupt");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let mut cache = DiskCache::open(config).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let body = vec![8u8; 1024];
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body);
        cache.put(&mut fetcher, &put, 1).unwrap();
        let sha = put.expected_sha256.clone();
        fs::write(root.join("objects").join(&sha), b"corrupt").unwrap();
        cache.remove_corrupt_object(&sha).unwrap();
        assert!(cache.entries().is_empty());
        assert!(!root.join("objects").join(&sha).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shared_sha_over_quota_plan_preserves_unpinned_victim_and_redacts_bad_url() {
        let root = temp_root("shared_plan");
        let mut fetcher = MemoryFetcher::default();

        let body_p = vec![1u8; 1500];
        let body_u = vec![2u8; 1500];
        let body_k = vec![3u8; 100];
        let put_p = put_for("p", &body_p, "image");
        let put_u = put_for("u", &body_u, "image");
        let put_k = put_for("k", &body_k, "image");
        fetcher.insert(&put_p.url, 200, body_p);
        fetcher.insert(&put_u.url, 200, body_u.clone());
        fetcher.insert(&put_k.url, 200, body_k);

        let mut big_cfg = CacheConfig::from_quota_mib(&root, 512).unwrap();
        big_cfg.quota_bytes = 3500;
        let mut tight = DiskCache::open(big_cfg).unwrap();
        tight.put(&mut fetcher, &put_p, 1).unwrap();
        tight.set_pinned("p", true).unwrap();
        tight.put(&mut fetcher, &put_u, 2).unwrap();
        tight.put(&mut fetcher, &put_k, 3).unwrap();
        tight.set_pinned("k", true).unwrap();
        // Lower quota (e.g. concurrent process with tighter quota) so pinned p (1500) + rebound k (1500) = 3000 > 2000.
        tight.config.quota_bytes = 2000;
        let mut rebind_k = put_for("k", &body_u, "image");
        rebind_k.url = put_u.url.clone();
        let err = tight.put(&mut fetcher, &rebind_k, 10).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        // Unpinned "u" must NOT have been destroyed by a premature evict_lru!
        assert!(tight.path_for("u").is_some(), "unpinned victim must survive failed plan");
        assert!(tight.path_for("p").is_some());
        assert!(tight.path_for("k").is_some());

        // URL rejection errors must redact secret query params.
        let mut bad_url = put_for("secret_key", b"abc", "image");
        bad_url.url = "https://evil.example/img.jpg?apikey=MY_SECRET_123".into();
        let err_msg = tight.put(&mut fetcher, &bad_url, 11).unwrap_err().to_string();
        assert!(!err_msg.contains("MY_SECRET_123"), "leaked secret: {err_msg}");
        assert!(err_msg.contains("[REDACTED]"), "{err_msg}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn gc_sweeps_stale_index_tmp_and_reconciles_tampered_bytes() {
        let root = temp_root("tmp_and_bytes");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let mut cache = DiskCache::open(config.clone()).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let body = vec![4u8; 2048];
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body);
        cache.put(&mut fetcher, &put, 10).unwrap();

        // Tamper index.json bytes down to 0 and verify reload reconciles real file length (2048).
        let idx_path = root.join("index.json");
        let tampered = fs::read_to_string(&idx_path).unwrap().replace("\"bytes\":2048", "\"bytes\":0");
        fs::write(&idx_path, tampered).unwrap();
        let stale_tmp = root.join("index.json.12345.1.tmp");
        fs::write(&stale_tmp, b"partial").unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&stale_tmp)
            .unwrap()
            .set_modified(old)
            .unwrap();

        let report = cache.gc(20).unwrap();
        assert_eq!(report.total_bytes, 2048, "tampered bytes must be reconciled from disk");
        assert!(!stale_tmp.exists(), "stale index.json.*.tmp must be cleaned by gc");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn open_rejects_symlink_cache_root() {
        let base = temp_root("symlink_root");
        let real_dir = base.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        let link_root = base.join("link_root");
        std::os::unix::fs::symlink(&real_dir, &link_root).unwrap();
        let cfg = CacheConfig::from_quota_mib(&link_root, 512).unwrap();
        let err = DiskCache::open(cfg).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)), "expected Io error, got {err:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cache_put_debug_redacts_url_secrets_and_sensitive_headers() {
        let put = CachePut {
            key: "k".into(),
            url: "https://pixabay.com/get/a.jpg?key=PIX_SECRET_123&token=TOK_456".into(),
            expected_sha256: "a".repeat(64),
            kind: "image".into(),
            license: "Pixabay Content License".into(),
            attribution: "test".into(),
            headers: vec![
                ("Accept".into(), "image/jpeg".into()),
                ("X-API-Key".into(), "WH_HEADER_SECRET".into()),
                ("Authorization".into(), "Bearer AUTH_SECRET".into()),
                ("Cookie".into(), "sid=COOKIE_SECRET".into()),
            ],
        };
        let dbg = format!("{put:?}");
        for leaked in [
            "PIX_SECRET_123",
            "TOK_456",
            "WH_HEADER_SECRET",
            "AUTH_SECRET",
            "COOKIE_SECRET",
        ] {
            assert!(!dbg.contains(leaked), "CachePut Debug leaked {leaked}: {dbg}");
        }
        assert!(dbg.contains("image/jpeg"), "{dbg}");
    }

    #[test]
    fn over_quota_reput_same_sha_preserves_existing_object() {
        let root = temp_root("reput_same_sha");
        let mut fetcher = MemoryFetcher::default();
        let body = vec![6u8; 2048];
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body);

        let mut cfg = CacheConfig::from_quota_mib(&root, 512).unwrap();
        cfg.quota_bytes = 4096;
        let mut cache = DiskCache::open(cfg).unwrap();
        cache.put(&mut fetcher, &put, 1).unwrap();
        cache.set_pinned("k0", true).unwrap();

        cache.config.quota_bytes = 1024;
        let err = cache.put(&mut fetcher, &put, 2).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        assert!(
            cache.path_for("k0").is_some(),
            "existing object still referenced by k0 must survive over-quota reput"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_index_save_retries_transient_sharing_violation() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = temp_root("win_idx_retry");
        let config = CacheConfig::from_quota_mib(&root, 512).unwrap();
        let mut cache = DiskCache::open(config).unwrap();
        let mut fetcher = MemoryFetcher::default();
        let body = vec![4u8; 1024];
        let put = put_for("k0", &body, "image");
        fetcher.insert(&put.url, 200, body);
        cache.put(&mut fetcher, &put, 1).unwrap();

        let index_path = root.join("index.json");
        let excl = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&index_path)
            .unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(excl);
        });
        cache
            .set_pinned("k0", true)
            .expect("save_entries must survive transient Windows sharing violation");
        releaser.join().unwrap();
        assert!(cache.entries().iter().any(|e| e.key == "k0" && e.pinned));
        let _ = fs::remove_dir_all(&root);
    }
}
