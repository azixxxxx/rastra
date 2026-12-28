//! Bounded DiskCache buckets beyond `CachePut` (ADR-0009):
//! `manifest`, `search_response` (15m TTL), `tag_proof` (24h TTL), and `thumbnail`
//! (480px compressed files; SHA-256 computed post-bounded-download, origin tracked
//! separately, single-owner batched metadata persistence).
//!
//! Every bucket is bounded by total bytes, item count, and per-item byte cap; eviction is
//! strict LRU by `atime`. File names are SHA-256 hashes of logical keys so untrusted keys
//! can never escape the bucket directory. Non-manifest buckets do not persist raw keys
//! (search queries and tag proofs stay private).

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::json::{self, Value};
use crate::license::{is_license_allowed, license_allowed_for_origin, Origin};
use crate::sha256::{is_hex_lower, sha256_hex};
use crate::url::{is_byok_asset_url, is_catalog_asset_url, parse_https};

/// Search response cache TTL: 15 minutes.
pub const SEARCH_RESPONSE_TTL_SECS: u64 = 15 * 60;
/// Tag proof cache TTL: 24 hours.
pub const TAG_PROOF_TTL_SECS: u64 = 24 * 60 * 60;
/// Maximum size of one downloaded 480px thumbnail (`2 MiB`).
pub const THUMBNAIL_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Manifest bucket caps (v2 manifest + revision-pinned index + lazily cached shards).
pub const MANIFEST_BUCKET_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Manifest bucket item cap.
pub const MANIFEST_BUCKET_MAX_ITEMS: usize = 64;
/// Search response bucket byte cap.
pub const SEARCH_BUCKET_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Search response bucket item cap.
pub const SEARCH_BUCKET_MAX_ITEMS: usize = 128;
/// Tag proof bucket byte cap.
pub const TAG_PROOF_BUCKET_MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Tag proof bucket item cap.
pub const TAG_PROOF_BUCKET_MAX_ITEMS: usize = 4096;
/// Thumbnail bucket byte cap.
pub const THUMBNAIL_BUCKET_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Thumbnail bucket item cap.
pub const THUMBNAIL_BUCKET_MAX_ITEMS: usize = 2048;
/// Thumbnail metadata is flushed automatically every N mutations (batched save).
pub const THUMBNAIL_BATCH_THRESHOLD: usize = 64;
/// Bucket metadata schema.
pub const BUCKET_SCHEMA: &str = "rastra.bucket.v1";

const MAX_BUCKET_KEY_LEN: usize = 256;

/// Metadata for one bucket item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketItem {
    /// Raw logical key (stored only for buckets that opt in, e.g. manifest).
    pub key: Option<String>,
    /// SHA-256 of the logical key; also the file name.
    pub key_hash: String,
    /// SHA-256 of stored bytes.
    pub sha256: String,
    /// Stored byte size.
    pub bytes: u64,
    /// First store unix time.
    pub stored_at: u64,
    /// Expiry unix time (`None` = no TTL).
    pub expires_at: Option<u64>,
    /// Last access unix time (LRU order).
    pub atime: u64,
    /// Origin host/URL tracked separately from the cache key.
    pub origin: Option<String>,
}

/// Result of a bucket garbage collection pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketGc {
    /// Items removed (expired, missing file, or evicted over cap).
    pub removed_items: usize,
    /// Orphan files deleted.
    pub removed_files: usize,
    /// Bytes freed.
    pub freed_bytes: u64,
    /// Bytes remaining.
    pub total_bytes: u64,
}

/// Outcome of storing a thumbnail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailOutcome {
    /// SHA-256 computed over the bounded downloaded bytes.
    pub sha256: String,
    /// Stored byte size.
    pub bytes: u64,
    /// Origin tracked separately (`https://host`).
    pub origin: String,
    /// True when the bytes came from the network.
    pub downloaded: bool,
}

/// Static configuration for a bounded bucket.
#[derive(Debug, Clone)]
pub struct BucketSpec {
    /// Bucket directory name under `<cache_root>/buckets/`.
    pub name: &'static str,
    /// Total byte cap.
    pub max_bytes: u64,
    /// Maximum item count.
    pub max_items: usize,
    /// Per-item byte cap.
    pub max_item_bytes: u64,
    /// Default TTL in seconds (`None` = no expiry).
    pub default_ttl: Option<u64>,
    /// Persist metadata immediately on every mutation (false = batched `flush`).
    pub autosave: bool,
    /// Persist raw keys in metadata (only for non-sensitive manifest keys).
    pub store_keys: bool,
}

/// Generic bounded LRU bucket with optional TTL.
#[derive(Debug, Clone)]
pub struct BoundedBucket {
    name: String,
    dir: PathBuf,
    max_bytes: u64,
    max_items: usize,
    max_item_bytes: u64,
    default_ttl: Option<u64>,
    autosave: bool,
    store_keys: bool,
    items: Vec<BucketItem>,
    dirty: bool,
    pending: usize,
    /// Key hashes removed/evicted locally since the last metadata save (merge tombstones).
    removed: HashSet<String>,
}

impl BoundedBucket {
    /// Open or initialize `<cache_root>/buckets/<spec.name>`.
    pub fn open(cache_root: &Path, spec: &BucketSpec) -> Result<Self, CatalogError> {
        let name = spec.name;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-') {
            return Err(CatalogError::Invalid(format!("invalid bucket name '{name}'")));
        }
        super::ensure_safe_dir(cache_root)?;
        let buckets_root = cache_root.join("buckets");
        super::ensure_safe_dir(&buckets_root)?;
        let dir = buckets_root.join(name);
        super::ensure_safe_dir(&dir)?;
        super::ensure_safe_dir(&dir.join("files"))?;
        let lock_path = dir.join(".bucket.lock");
        let lock_key = super::lock_key(&dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            let raw = read_bucket_items(&dir, name)?;
            let (items, dirty) = prune_missing_items(&dir, raw)?;
            let mut bucket = Self {
                name: name.to_string(),
                dir: dir.clone(),
                max_bytes: spec.max_bytes,
                max_items: spec.max_items,
                max_item_bytes: spec.max_item_bytes,
                default_ttl: spec.default_ttl,
                autosave: spec.autosave,
                store_keys: spec.store_keys,
                items,
                dirty,
                pending: 0,
                removed: HashSet::new(),
            };
            if bucket.evict_lru(None) {
                bucket.dirty = true;
            }
            if bucket.dirty {
                bucket.save_locked()?;
            }
            Ok(bucket)
        })
    }

    /// Bucket directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Bucket name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Number of stored items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True when no items are stored.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total stored bytes.
    pub fn total_bytes(&self) -> u64 {
        self.items.iter().fold(0u64, |acc, i| acc.saturating_add(i.bytes))
    }

    /// True when metadata has unsaved mutations.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Metadata snapshot.
    pub fn items(&self) -> &[BucketItem] {
        &self.items
    }

    /// Raw keys stored in this bucket (only for key-storing buckets such as `manifest`).
    pub fn keys(&self) -> Vec<String> {
        self.items.iter().filter_map(|i| i.key.clone()).collect()
    }

    fn file_path(&self, key_hash: &str) -> PathBuf {
        debug_assert!(is_hex_lower(key_hash, 64));
        self.dir.join("files").join(key_hash)
    }

    fn find_index(&self, key_hash: &str) -> Option<usize> {
        self.items.iter().position(|i| i.key_hash == key_hash)
    }

    /// Read an item through a single open file handle capped to `max_item_bytes + 1`
    /// (zero TOCTOU between metadata check and read). Expired, missing, oversized, non-regular,
    /// or corrupted items are removed and reported as `None`.
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        validate_key(key)?;
        let key_hash = sha256_hex(key.as_bytes());
        let lock_path = self.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            super::ensure_safe_dir(&self.dir.join("files"))?;
            let base = self.sync_base()?;
            self.items = base;
            let Some(idx) = self.find_index(&key_hash) else { return Ok(None) };
            if self.items[idx].expires_at.is_some_and(|e| e <= now) {
                self.remove_at(idx)?;
                self.maybe_save()?;
                return Ok(None);
            }
            let path = self.file_path(&key_hash);
            let file = match crate::fetcher::open_no_follow_read(&path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // Self-heal a missing file instead of failing with Io(NotFound).
                    self.remove_at(idx)?;
                    self.maybe_save()?;
                    return Ok(None);
                }
                Err(e) => {
                    // On Unix `O_NOFOLLOW` fails with `ELOOP` when `path` was replaced by a symlink;
                    // match Windows self-healing behavior by unlinking the symlink and returning miss.
                    if fs::symlink_metadata(&path)
                        .is_ok_and(|m| m.file_type().is_symlink() || crate::fetcher::is_reparse_point(&m))
                    {
                        self.remove_at(idx)?;
                        self.maybe_save()?;
                        return Ok(None);
                    }
                    return Err(CatalogError::Io(format!("open {}: {e}", path.display())));
                }
            };
            let meta = file
                .metadata()
                .map_err(|e| CatalogError::Io(format!("stat {}: {e}", path.display())))?;
            if !super::is_regular_meta(&meta) || meta.len() > self.max_item_bytes {
                // Close handle BEFORE removing on Windows so deletion never hits sharing violation.
                drop(file);
                self.remove_at(idx)?;
                self.maybe_save()?;
                return Ok(None);
            }
            let cap_hint = (meta.len().min(self.max_item_bytes) as usize).min(4 * 1024 * 1024);
            let mut bytes = Vec::with_capacity(cap_hint);
            // `take()` consumes and drops `file` at statement end, closing the handle before any
            // self-healing `remove_at` (critical on Windows).
            file.take(self.max_item_bytes.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|e| CatalogError::Io(format!("read {}: {e}", path.display())))?;
            if bytes.len() as u64 > self.max_item_bytes {
                self.remove_at(idx)?;
                self.maybe_save()?;
                return Ok(None);
            }
            let expected = self.items[idx].sha256.clone();
            if sha256_hex(&bytes) != expected {
                self.remove_at(idx)?;
                self.maybe_save()?;
                return Ok(None);
            }
            if self.items[idx].atime != now {
                // Defer metadata writes for read-only atime bumps (flushed on Drop / next mutation).
                self.items[idx].atime = now;
                self.dirty = true;
            }
            Ok(Some(bytes))
        })
    }

    /// Store bytes under `key` with optional separate `origin`.
    pub fn put(&mut self, key: &str, origin: Option<&str>, data: &[u8], now: u64) -> Result<(), CatalogError> {
        validate_key(key)?;
        if data.len() as u64 > self.max_item_bytes {
            return Err(CatalogError::SizeCap { cap: self.max_item_bytes, got: data.len() as u64 });
        }
        if let Some(o) = origin {
            if o.is_empty() || o.len() > 256 || o.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
                return Err(CatalogError::Invalid("bucket origin must be 1..256 printable chars".into()));
            }
        }
        let key_hash = sha256_hex(key.as_bytes());
        let sha256 = sha256_hex(data);
        let files = self.dir.join("files");
        super::ensure_safe_dir(&files)?;
        let dest = files.join(&key_hash);
        let (tmp, mut f) = super::create_unique_temp_file(&files, |tag| format!("{key_hash}.{tag}.part"))?;
        let write_result = (|| -> Result<(), CatalogError> {
            f.write_all(data)?;
            f.sync_all()?;
            Ok(())
        })();
        drop(f);
        if let Err(e) = write_result {
            if let Err(re) = super::remove_file_checked(&tmp, "remove temp bucket part") {
                eprintln!("rastra: {re}");
            }
            return Err(e);
        }
        let lock_path = self.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.dir);
        let mut committed = false;
        let res = super::with_path_lock(&lock_path, &lock_key, || {
            super::ensure_safe_dir(&files)?;
            let base = self.sync_base()?;
            self.items = base;
            if let Err(e) = crate::fetcher::rename_atomic(&tmp, &dest) {
                if let Err(re) = super::remove_file_checked(&tmp, "remove failed bucket part") {
                    eprintln!("rastra: {re}");
                }
                return Err(CatalogError::Io(format!("commit {}: {e}", dest.display())));
            }
            committed = true;
            let stored_at = self
                .find_index(&key_hash)
                .map(|i| self.items[i].stored_at)
                .unwrap_or(now);
            let expires_at = self.default_ttl.map(|ttl| now.saturating_add(ttl));
            let protect_hash = key_hash.clone();
            self.removed.remove(&key_hash);
            self.items.retain(|i| i.key_hash != key_hash);
            self.items.push(BucketItem {
                key: self.store_keys.then(|| key.to_string()),
                key_hash,
                sha256,
                bytes: data.len() as u64,
                stored_at,
                expires_at,
                atime: now,
                origin: origin.map(str::to_string),
            });
            self.evict_lru(Some(&protect_hash));
            self.dirty = true;
            self.pending += 1;
            if !self.autosave && self.pending >= THUMBNAIL_BATCH_THRESHOLD {
                self.save_locked()?;
            } else {
                self.maybe_save()?;
            }
            Ok(())
        });
        if res.is_err() && !committed {
            if let Err(re) = super::remove_file_checked(&tmp, "remove uncommitted bucket part") {
                eprintln!("rastra: {re}");
            }
        }
        res
    }

    /// Remove one key (missing keys are a no-op).
    pub fn remove(&mut self, key: &str) -> Result<(), CatalogError> {
        validate_key(key)?;
        let key_hash = sha256_hex(key.as_bytes());
        let lock_path = self.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            let base = self.sync_base()?;
            self.items = base;
            if let Some(idx) = self.find_index(&key_hash) {
                self.remove_at(idx)?;
                self.maybe_save()?;
            }
            Ok(())
        })
    }

    /// Persist metadata immediately (flush for batched buckets).
    pub fn flush(&mut self) -> Result<(), CatalogError> {
        let lock_path = self.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            self.pending = 0;
            if self.dirty {
                self.save_locked()?;
            }
            Ok(())
        })
    }

    /// Remove expired items and orphan files, then enforce byte/item caps.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
        let lock_path = self.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            let base = self.sync_base()?;
            self.items = base;
            let before_items = self.items.len();
            let mut freed_bytes = 0u64;
            let mut idx = 0;
            while idx < self.items.len() {
                if self.items[idx].expires_at.is_some_and(|e| e <= now) {
                    freed_bytes = freed_bytes.saturating_add(self.items[idx].bytes);
                    self.remove_at(idx)?;
                } else {
                    idx += 1;
                }
            }
            let files = self.dir.join("files");
            super::ensure_safe_dir(&files)?;
            let referenced: HashSet<String> = self.items.iter().map(|i| i.key_hash.clone()).collect();
            let mut removed_files = 0usize;
            let stale_before = crate::cache::unix_now().saturating_sub(600);
            for entry in fs::read_dir(&files)? {
                let entry = entry?;
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                // Never follow symlinks/reparse points inside managed cache directories.
                if !super::is_regular_meta(&meta) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let is_part = name.ends_with(".part");
                if is_part {
                    // Never delete an in-flight `.part` written by a concurrent worker.
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    if modified > stale_before {
                        continue;
                    }
                } else if !is_hex_lower(name, 64) || referenced.contains(name) {
                    // Only ever delete content-addressed orphans (`[0-9a-f]{64}`).
                    continue;
                }
                let size = meta.len();
                match super::remove_file_checked(&path, "gc bucket file") {
                    Ok(()) => {
                        removed_files += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                    Err(e) => {
                        eprintln!("rastra: bucket gc skipped locked file {}: {e}", path.display());
                    }
                }
            }
            let before_evict_bytes = self.total_bytes();
            self.evict_lru(None);
            freed_bytes = freed_bytes.saturating_add(before_evict_bytes.saturating_sub(self.total_bytes()));
            // Also sweep stale `meta.json.*.tmp` leftovers from crashed atomic saves.
            for entry in fs::read_dir(&self.dir)? {
                let entry = entry?;
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                if !super::is_regular_meta(&meta) {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if !(name.starts_with("meta.json.") && name.ends_with(".tmp")) {
                    continue;
                }
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if modified > stale_before {
                    continue;
                }
                let size = meta.len();
                match super::remove_file_checked(&path, "gc bucket temp") {
                    Ok(()) => {
                        removed_files += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                    Err(e) => {
                        eprintln!("rastra: bucket gc skipped locked temp {}: {e}", path.display());
                    }
                }
            }
            self.dirty = true;
            self.save_locked()?;
            let total_bytes = self.total_bytes();
            Ok(BucketGc {
                removed_items: before_items.saturating_sub(self.items.len()),
                removed_files,
                freed_bytes,
                total_bytes,
            })
        })
    }

    /// Latest on-disk items merged with any unsaved local state (preserving deferred atime bumps
    /// in autosave buckets as well as batched bucket mutations).
    fn sync_base(&self) -> Result<Vec<BucketItem>, CatalogError> {
        let (disk, _) = prune_missing_items(&self.dir, read_bucket_items(&self.dir, &self.name)?)?;
        if self.autosave && !self.dirty {
            Ok(disk)
        } else {
            Ok(merge_items(disk, &self.items, &self.removed))
        }
    }

    fn remove_at(&mut self, idx: usize) -> Result<(), CatalogError> {
        super::ensure_safe_dir(&self.dir.join("files"))?;
        let key_hash = self.items[idx].key_hash.clone();
        let path = self.file_path(&key_hash);
        // Delete on disk BEFORE mutating in-memory metadata or tombstones so Windows
        // ERROR_SHARING_VIOLATION / transient failures never leave orphaned files or corrupt index.
        super::remove_file_checked(&path, "remove bucket item")?;
        self.items.remove(idx);
        self.removed.insert(key_hash);
        self.dirty = true;
        Ok(())
    }

    fn evict_lru(&mut self, protect_key: Option<&str>) -> bool {
        let before_len = self.items.len();
        let before_bytes = self.total_bytes();
        evict_lru_vec(
            &self.dir,
            &mut self.items,
            self.max_bytes,
            self.max_items,
            self.store_keys,
            protect_key,
            &mut self.removed,
        );
        let changed = before_len != self.items.len() || before_bytes != self.total_bytes();
        if changed {
            self.dirty = true;
        }
        changed
    }

    fn maybe_save(&mut self) -> Result<(), CatalogError> {
        if self.autosave && self.dirty {
            self.save_locked()?;
        }
        Ok(())
    }

    /// Save metadata under the already-held bucket lock: reload disk state, merge local
    /// mutations/tombstones, plan LRU evictions non-destructively, commit `meta.json` via
    /// `create_new` + `sync_all` + `rename_atomic`, and unlink evicted blobs ONLY after commit.
    fn save_locked(&mut self) -> Result<(), CatalogError> {
        super::ensure_safe_dir(&self.dir)?;
        let (disk, _) = prune_missing_items(&self.dir, read_bucket_items(&self.dir, &self.name)?)?;
        let mut merged = merge_items(disk, &self.items, &self.removed);
        let mut next_removed = self.removed.clone();
        let evicted_hashes = plan_evict_lru_vec(
            &mut merged,
            self.max_bytes,
            self.max_items,
            self.store_keys,
            None,
            &mut next_removed,
        );
        let out = serialize_bucket_meta(&merged);
        if out.len() > 4 * 1024 * 1024 {
            return Err(CatalogError::SizeCap {
                cap: 4 * 1024 * 1024,
                got: out.len() as u64,
            });
        }
        let meta = self.dir.join("meta.json");
        let (tmp, mut f) = super::create_unique_temp_file(&self.dir, |tag| format!("meta.json.{tag}.tmp"))?;
        let write_res = (|| -> Result<(), CatalogError> {
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        drop(f);
        if let Err(e) = write_res {
            if let Err(re) = super::remove_file_checked(&tmp, "remove temp bucket meta") {
                eprintln!("rastra: {re}");
            }
            return Err(e);
        }
        if let Err(e) = crate::fetcher::rename_atomic(&tmp, &meta) {
            if let Err(re) = super::remove_file_checked(&tmp, "remove uncommitted bucket meta") {
                eprintln!("rastra: {re}");
            }
            return Err(CatalogError::Io(format!("commit {}: {e}", meta.display())));
        }
        self.items = merged;
        self.removed.clear();
        self.dirty = false;
        self.pending = 0;
        // Unlink evicted files only AFTER `meta.json` commit succeeds.
        for key_hash in evicted_hashes {
            let path = self.dir.join("files").join(&key_hash);
            if let Err(e) = super::remove_file_checked(&path, "evict bucket item") {
                eprintln!("rastra: bucket eviction unlink failed (metadata dropped): {e}");
            }
        }
        Ok(())
    }

    /// Write one blob into `files/<key_hash>` and upsert its in-memory entry while the caller
    /// already holds `.bucket.lock`. Caller must call `save_locked()` afterwards.
    fn put_blob_locked(&mut self, key: &str, data: &[u8], now: u64) -> Result<(), CatalogError> {
        validate_key(key)?;
        if data.len() as u64 > self.max_item_bytes {
            return Err(CatalogError::SizeCap { cap: self.max_item_bytes, got: data.len() as u64 });
        }
        let files = self.dir.join("files");
        super::ensure_safe_dir(&files)?;
        let key_hash = sha256_hex(key.as_bytes());
        let sha256 = sha256_hex(data);
        let dest = files.join(&key_hash);
        let (tmp, mut f) = super::create_unique_temp_file(&files, |tag| format!("{key_hash}.{tag}.part"))?;
        let write_res = (|| -> Result<(), CatalogError> {
            f.write_all(data)?;
            f.sync_all()?;
            Ok(())
        })();
        drop(f);
        if let Err(e) = write_res {
            if let Err(re) = super::remove_file_checked(&tmp, "remove temp bucket part") {
                eprintln!("rastra: {re}");
            }
            return Err(e);
        }
        if let Err(e) = crate::fetcher::rename_atomic(&tmp, &dest) {
            if let Err(re) = super::remove_file_checked(&tmp, "remove failed bucket part") {
                eprintln!("rastra: {re}");
            }
            return Err(CatalogError::Io(format!("commit {}: {e}", dest.display())));
        }
        let stored_at = self
            .find_index(&key_hash)
            .map(|i| self.items[i].stored_at)
            .unwrap_or(now);
        let expires_at = self.default_ttl.map(|ttl| now.saturating_add(ttl));
        self.removed.remove(&key_hash);
        self.items.retain(|i| i.key_hash != key_hash);
        self.items.push(BucketItem {
            key: self.store_keys.then(|| key.to_string()),
            key_hash,
            sha256,
            bytes: data.len() as u64,
            stored_at,
            expires_at,
            atime: now,
            origin: None,
        });
        self.dirty = true;
        Ok(())
    }

    /// Read one blob directly under an already-held `.bucket.lock`.
    fn get_blob_locked(&self, key: &str) -> Result<Option<Vec<u8>>, CatalogError> {
        validate_key(key)?;
        let key_hash = sha256_hex(key.as_bytes());
        let Some(idx) = self.find_index(&key_hash) else {
            return Ok(None);
        };
        let path = self.file_path(&key_hash);
        let file = match crate::fetcher::open_no_follow_read(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(CatalogError::Io(format!("open {}: {e}", path.display()))),
        };
        let meta = file
            .metadata()
            .map_err(|e| CatalogError::Io(format!("stat {}: {e}", path.display())))?;
        if !super::is_regular_meta(&meta) || meta.len() > self.max_item_bytes {
            return Ok(None);
        }
        let cap_hint = (meta.len().min(self.max_item_bytes) as usize).min(4 * 1024 * 1024);
        let mut bytes = Vec::with_capacity(cap_hint);
        file.take(self.max_item_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| CatalogError::Io(format!("read {}: {e}", path.display())))?;
        if bytes.len() as u64 > self.max_item_bytes {
            return Ok(None);
        }
        if sha256_hex(&bytes) != self.items[idx].sha256 {
            return Ok(None);
        }
        Ok(Some(bytes))
    }
}

impl Drop for BoundedBucket {
    fn drop(&mut self) {
        // Never resurrect a bucket directory that was externally deleted (e.g. cache wipe/test).
        if self.dirty && self.dir.is_dir() {
            // Flush under the bucket lock with reload-merge so a stale snapshot never overwrites
            // newer metadata written by another process.
            if let Err(e) = self.flush() {
                eprintln!("rastra: failed to flush bucket {} metadata on drop: {e}", self.name);
            }
        }
    }
}

fn read_bucket_items(dir: &Path, name: &str) -> Result<Vec<BucketItem>, CatalogError> {
    let meta_path = dir.join("meta.json");
    let parsed = match crate::fetcher::open_no_follow_read(&meta_path) {
        Ok(file) => {
            let meta = file.metadata()?;
            if !super::is_regular_meta(&meta) {
                drop(file);
                return Err(CatalogError::Io(format!(
                    "bucket {name} metadata {} is not a regular file",
                    meta_path.display()
                )));
            }
            let len = meta.len();
            if len > 4 * 1024 * 1024 {
                drop(file);
                Err(CatalogError::Invalid("bucket metadata exceeds 4 MiB cap".into()))
            } else {
                let mut buf = Vec::with_capacity(len as usize);
                // `take()` consumes and drops `file` before quarantine rename/remove.
                file.take(4 * 1024 * 1024 + 1).read_to_end(&mut buf)?;
                if buf.len() > 4 * 1024 * 1024 {
                    Err(CatalogError::Invalid("bucket metadata exceeds 4 MiB cap".into()))
                } else {
                    parse_bucket_meta(&buf, name)
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(CatalogError::Io(format!("open {}: {e}", meta_path.display()))),
    };
    match parsed {
        Ok(items) => Ok(items),
        Err(e @ (CatalogError::Json(_) | CatalogError::Invalid(_))) => {
            // Quarantine corrupt metadata with a process-unique suffix and reinitialize clean.
            let backup = dir.join(format!(
                "meta.json.corrupt.{}.{}",
                crate::cache::unix_now(),
                crate::fetcher::unique_temp_tag()
            ));
            eprintln!(
                "rastra: bucket {name} metadata corrupt ({e}); quarantining to {}",
                backup.display()
            );
            if let Err(re) = crate::fetcher::rename_atomic(&meta_path, &backup) {
                eprintln!("rastra: failed to quarantine corrupt bucket metadata: {re}");
                super::remove_file_checked(&meta_path, "remove corrupt bucket metadata")?;
            }
            Ok(Vec::new())
        }
        Err(e) => Err(e),
    }
}

fn prune_missing_items(
    dir: &Path,
    items: Vec<BucketItem>,
) -> Result<(Vec<BucketItem>, bool), CatalogError> {
    let files = dir.join("files");
    let mut kept = Vec::with_capacity(items.len());
    let mut changed = false;
    for mut item in items {
        let path = files.join(&item.key_hash);
        match crate::fetcher::retry_transient_io(|| fs::symlink_metadata(&path)) {
            Ok(m) if super::is_regular_meta(&m) => {
                // Reconcile disk length so byte-cap accounting stays accurate while letting
                // `get()` unlink oversized or tampered files through its bounded handle check.
                if item.bytes != m.len() {
                    item.bytes = m.len();
                    changed = true;
                }
                kept.push(item);
            }
            Ok(_) => {
                changed = true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                changed = true;
            }
            Err(e) => {
                return Err(CatalogError::Io(format!("stat {}: {e}", path.display())));
            }
        }
    }
    Ok((kept, changed))
}

fn merge_items(
    mut disk: Vec<BucketItem>,
    local: &[BucketItem],
    removed: &HashSet<String>,
) -> Vec<BucketItem> {
    disk.retain(|i| !removed.contains(&i.key_hash));
    for item in local {
        if removed.contains(&item.key_hash) {
            continue;
        }
        if let Some(pos) = disk.iter().position(|d| d.key_hash == item.key_hash) {
            let d = &disk[pos];
            if d.sha256 != item.sha256 {
                if d.atime > item.atime {
                    continue;
                }
                disk[pos] = item.clone();
            } else {
                let mut merged = if d.atime >= item.atime { d.clone() } else { item.clone() };
                merged.atime = d.atime.max(item.atime);
                disk[pos] = merged;
            }
        } else {
            disk.push(item.clone());
        }
    }
    disk
}

/// Non-destructively plan LRU evictions from `items`, returning the evicted `key_hash`es so
/// callers can commit `meta.json` BEFORE unlinking victim blobs.
fn plan_evict_lru_vec(
    items: &mut Vec<BucketItem>,
    max_bytes: u64,
    max_items: usize,
    store_keys: bool,
    protect_key: Option<&str>,
    removed: &mut HashSet<String>,
) -> Vec<String> {
    let mut evicted = Vec::new();
    loop {
        let total = items.iter().fold(0u64, |acc, i| acc.saturating_add(i.bytes));
        let over_bytes = total > max_bytes;
        let over_items = items.len() > max_items;
        if !over_bytes && !over_items {
            break;
        }
        let candidate = items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                if protect_key == Some(i.key_hash.as_str()) {
                    return false;
                }
                // Pin v2 manifest/index entries so lazily cached details shards never evict them.
                if store_keys {
                    if let Some(k) = i.key.as_deref() {
                        if k.starts_with("v2/manifest") || k.starts_with("v2/index-") {
                            return false;
                        }
                    }
                }
                true
            })
            .min_by(|(_, a), (_, b)| a.atime.cmp(&b.atime).then_with(|| a.key_hash.cmp(&b.key_hash)))
            .map(|(i, _)| i);
        let Some(idx) = candidate else { break };
        let item = items.remove(idx);
        removed.insert(item.key_hash.clone());
        evicted.push(item.key_hash);
    }
    evicted
}

fn evict_lru_vec(
    dir: &Path,
    items: &mut Vec<BucketItem>,
    max_bytes: u64,
    max_items: usize,
    store_keys: bool,
    protect_key: Option<&str>,
    removed: &mut HashSet<String>,
) {
    let evicted = plan_evict_lru_vec(items, max_bytes, max_items, store_keys, protect_key, removed);
    for key_hash in evicted {
        let path = dir.join("files").join(&key_hash);
        if let Err(e) = super::remove_file_checked(&path, "evict bucket item") {
            eprintln!("rastra: bucket eviction unlink failed (metadata dropped): {e}");
        }
    }
}

fn serialize_bucket_meta(items: &[BucketItem]) -> String {
    let mut out = String::new();
    out.push_str("{\"schema\":");
    json::write_json_string(BUCKET_SCHEMA, &mut out);
    out.push_str(",\"items\":[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('{');
        if let Some(k) = &item.key {
            out.push_str("\"key\":");
            json::write_json_string(k, &mut out);
            out.push(',');
        }
        out.push_str("\"key_hash\":");
        json::write_json_string(&item.key_hash, &mut out);
        out.push_str(",\"sha256\":");
        json::write_json_string(&item.sha256, &mut out);
        out.push_str(&format!(",\"bytes\":{},\"stored_at\":{}", item.bytes, item.stored_at));
        match item.expires_at {
            Some(e) => out.push_str(&format!(",\"expires_at\":{e}")),
            None => out.push_str(",\"expires_at\":null"),
        }
        out.push_str(&format!(",\"atime\":{}", item.atime));
        if let Some(o) = &item.origin {
            out.push_str(",\"origin\":");
            json::write_json_string(o, &mut out);
        }
        out.push('}');
    }
    out.push_str("]}\n");
    out
}

fn validate_key(key: &str) -> Result<(), CatalogError> {
    if key.is_empty() || key.len() > MAX_BUCKET_KEY_LEN {
        return Err(CatalogError::Invalid("bucket key must be 1..256 bytes".into()));
    }
    if key.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(CatalogError::Invalid("bucket key contains control characters".into()));
    }
    Ok(())
}

fn parse_bucket_meta(bytes: &[u8], expected_name: &str) -> Result<Vec<BucketItem>, CatalogError> {
    let root = json::parse(bytes)?;
    if root.str_field("schema") != Some(BUCKET_SCHEMA) {
        return Err(CatalogError::Invalid(format!("bucket {expected_name}: schema mismatch")));
    }
    let arr = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid(format!("bucket {expected_name}: missing items")))?;
    let mut out = Vec::with_capacity(arr.len());
    let mut seen_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
    for v in arr {
        let key_hash = v.str_field("key_hash").unwrap_or("").to_string();
        let sha256 = v.str_field("sha256").unwrap_or("").to_string();
        if !is_hex_lower(&key_hash, 64) || !is_hex_lower(&sha256, 64) {
            return Err(CatalogError::Invalid(format!("bucket {expected_name}: invalid hash in metadata")));
        }
        if !seen_hashes.insert(key_hash.clone()) {
            return Err(CatalogError::Invalid(format!("bucket {expected_name}: duplicate key_hash in metadata")));
        }
        let expires_at = match v.get("expires_at") {
            None | Some(Value::Null) => None,
            Some(x) => Some(
                x.as_u64()
                    .ok_or_else(|| CatalogError::Invalid(format!("bucket {expected_name}: invalid expires_at")))?,
            ),
        };
        let bytes = v
            .get("bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid(format!("bucket {expected_name}: missing bytes")))?;
        out.push(BucketItem {
            key: v.str_field("key").map(str::to_string),
            key_hash,
            sha256,
            bytes,
            stored_at: v.get("stored_at").and_then(Value::as_u64).unwrap_or(0),
            expires_at,
            atime: v.get("atime").and_then(Value::as_u64).unwrap_or(0),
            origin: v.str_field("origin").map(str::to_string),
        });
    }
    Ok(out)
}

/// Parameters for [`ManifestBucket::install_v2_atomic`].
pub(crate) struct V2InstallRequest<'a> {
    pub(crate) manifest_key: &'a str,
    pub(crate) prev_manifest_key: &'a str,
    pub(crate) new_index_key: &'a str,
    pub(crate) new_revision: u64,
    pub(crate) manifest_bytes: &'a [u8],
    pub(crate) index_lz4: &'a [u8],
    pub(crate) now: u64,
}
/// Bucket for v2 manifests, revision-pinned indexes, and lazily cached details shards.
#[derive(Debug, Clone)]
pub struct ManifestBucket {
    inner: BoundedBucket,
}

impl ManifestBucket {
    /// Open `<cache_root>/buckets/manifest` (`16 MiB` / `64` items / `4 MiB` per item).
    pub fn open(cache_root: &Path) -> Result<Self, CatalogError> {
        Ok(Self {
            inner: BoundedBucket::open(
                cache_root,
                &BucketSpec {
                    name: "manifest",
                    max_bytes: MANIFEST_BUCKET_MAX_BYTES,
                    max_items: MANIFEST_BUCKET_MAX_ITEMS,
                    max_item_bytes: 4 * 1024 * 1024,
                    default_ttl: None,
                    autosave: true,
                    store_keys: true,
                },
            )?,
        })
    }

    /// Read an item.
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        self.inner.get(key, now)
    }

    /// Store an item atomically.
    pub fn put(&mut self, key: &str, data: &[u8], now: u64) -> Result<(), CatalogError> {
        self.inner.put(key, None, data, now)
    }

    /// Remove an item.
    pub fn remove(&mut self, key: &str) -> Result<(), CatalogError> {
        self.inner.remove(key)
    }

    /// Stored raw keys.
    pub fn keys(&self) -> Vec<String> {
        self.inner.keys()
    }

    /// Number of stored items.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Total bytes stored.
    pub fn total_bytes(&self) -> u64 {
        self.inner.total_bytes()
    }

    /// Run GC.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
        self.inner.gc(now)
    }

    /// Atomically install a verified v2 manifest + index under a single `.bucket.lock` critical
    /// section with crash-safe two-phase commit:
    /// 1. Reload disk state and enforce monotonic revision guard (failing closed if an indexed
    ///    active manifest blob is corrupt on disk).
    /// 2. Stage 1: write `index-<rev>` + `manifest.prev.json` and commit `meta.json` BEFORE ever
    ///    touching `manifest.json` (so rollback backup is durable on disk first).
    /// 3. Stage 2: write `manifest.json` and commit `meta.json`; on failure restore in-memory
    ///    state and best-effort restore `manifest.json` from `prev_bytes`.
    /// 4. Stage 3 (post-commit): prune stale `v2/index-*` blobs only after Stage 2 succeeds.
    pub(crate) fn install_v2_atomic(
        &mut self,
        req: &V2InstallRequest<'_>,
        parse_revision: impl Fn(&[u8]) -> Option<u64>,
        index_key_for_rev: impl Fn(u64) -> String,
    ) -> Result<(), CatalogError> {
        let lock_path = self.inner.dir.join(".bucket.lock");
        let lock_key = super::lock_key(&self.inner.dir);
        super::with_path_lock(&lock_path, &lock_key, || {
            let base = self.inner.sync_base()?;
            self.inner.items = base;
            let manifest_hash = sha256_hex(req.manifest_key.as_bytes());
            let prev_indexed = self.inner.find_index(&manifest_hash).is_some();
            let prev_bytes = self.inner.get_blob_locked(req.manifest_key)?;
            if prev_indexed && prev_bytes.is_none() {
                // Fail closed rather than silently bypassing the monotonic rollback guard when an
                // indexed manifest blob was tampered or corrupted on disk.
                return Err(CatalogError::Invalid(
                    "installed v2 manifest blob is corrupt; refusing overwrite".into(),
                ));
            }
            let backup_bytes = self.inner.get_blob_locked(req.prev_manifest_key)?;
            let prev_rev = prev_bytes.as_deref().and_then(&parse_revision);
            let backup_rev = backup_bytes.as_deref().and_then(&parse_revision);
            let floor_rev = prev_rev.max(backup_rev);
            if let Some(prev) = floor_rev {
                if req.new_revision < prev {
                    return Err(CatalogError::Signature(format!(
                        "v2 manifest revision {} is older than installed revision {prev}",
                        req.new_revision
                    )));
                }
            }

            // Stage 1: persist new index and backup previous manifest + commit meta.json BEFORE
            // touching the active manifest blob.
            let snap1 = (
                self.inner.items.clone(),
                self.inner.removed.clone(),
                self.inner.dirty,
            );
            let stage1 = (|| -> Result<(), CatalogError> {
                self.inner.put_blob_locked(req.new_index_key, req.index_lz4, req.now)?;
                if let Some(prev) = prev_bytes.as_deref() {
                    self.inner.put_blob_locked(req.prev_manifest_key, prev, req.now)?;
                }
                self.inner.save_locked()
            })();
            if let Err(e) = stage1 {
                self.inner.items = snap1.0;
                self.inner.removed = snap1.1;
                self.inner.dirty = snap1.2;
                return Err(e);
            }

            // Stage 2: overwrite active manifest and commit meta.json. On failure, restore
            // in-memory state and best-effort restore the active manifest blob on disk.
            let snap2 = (
                self.inner.items.clone(),
                self.inner.removed.clone(),
                self.inner.dirty,
            );
            let stage2 = (|| -> Result<(), CatalogError> {
                self.inner
                    .put_blob_locked(req.manifest_key, req.manifest_bytes, req.now)?;
                self.inner.save_locked()
            })();
            if let Err(e) = stage2 {
                if let Some(prev) = prev_bytes.as_deref() {
                    if let Err(re) = self.inner.put_blob_locked(req.manifest_key, prev, req.now) {
                        eprintln!("rastra: failed to restore v2 manifest blob after commit error: {re}");
                    }
                }
                self.inner.items = snap2.0;
                self.inner.removed = snap2.1;
                self.inner.dirty = snap2.2;
                return Err(e);
            }

            // Stage 3 (post-commit): prune older `v2/index-*` blobs only after the new manifest
            // is durably committed.
            let keep_new = index_key_for_rev(req.new_revision);
            let keep_old = prev_rev.map(index_key_for_rev);
            let stale_hashes: Vec<String> = self
                .inner
                .items
                .iter()
                .filter_map(|item| {
                    let k = item.key.as_deref()?;
                    if k.starts_with("v2/index-")
                        && k != keep_new
                        && keep_old.as_deref() != Some(k)
                    {
                        Some(item.key_hash.clone())
                    } else {
                        None
                    }
                })
                .collect();
            let mut pruned = false;
            for key_hash in stale_hashes {
                if let Some(idx) = self.inner.find_index(&key_hash) {
                    match self.inner.remove_at(idx) {
                        Ok(()) => pruned = true,
                        Err(e) => {
                            eprintln!("rastra: failed to prune stale v2 index blob {key_hash}: {e}");
                        }
                    }
                }
            }
            if pruned {
                if let Err(e) = self.inner.save_locked() {
                    eprintln!("rastra: failed to persist post-install v2 prune metadata: {e}");
                }
            }
            Ok(())
        })
    }
}

/// Search response cache bucket with a 15-minute TTL.
#[derive(Debug, Clone)]
pub struct SearchResponseBucket {
    inner: BoundedBucket,
}

impl SearchResponseBucket {
    /// Open `<cache_root>/buckets/search_response`.
    pub fn open(cache_root: &Path) -> Result<Self, CatalogError> {
        Ok(Self {
            inner: BoundedBucket::open(
                cache_root,
                &BucketSpec {
                    name: "search_response",
                    max_bytes: SEARCH_BUCKET_MAX_BYTES,
                    max_items: SEARCH_BUCKET_MAX_ITEMS,
                    max_item_bytes: 512 * 1024,
                    default_ttl: Some(SEARCH_RESPONSE_TTL_SECS),
                    autosave: true,
                    store_keys: false,
                },
            )?,
        })
    }

    /// Read a cached response (expired entries are removed and return `None`).
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        self.inner.get(key, now)
    }

    /// Store a response; expires at `now + 900s`.
    pub fn put(&mut self, key: &str, body: &[u8], now: u64) -> Result<(), CatalogError> {
        self.inner.put(key, None, body, now)
    }

    /// Number of cached responses.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Total bytes.
    pub fn total_bytes(&self) -> u64 {
        self.inner.total_bytes()
    }

    /// Remove expired entries and orphans.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
        self.inner.gc(now)
    }
}

/// Tag proof cache bucket with a 24-hour TTL.
#[derive(Debug, Clone)]
pub struct TagProofBucket {
    inner: BoundedBucket,
}

impl TagProofBucket {
    /// Open `<cache_root>/buckets/tag_proof`.
    pub fn open(cache_root: &Path) -> Result<Self, CatalogError> {
        Ok(Self {
            inner: BoundedBucket::open(
                cache_root,
                &BucketSpec {
                    name: "tag_proof",
                    max_bytes: TAG_PROOF_BUCKET_MAX_BYTES,
                    max_items: TAG_PROOF_BUCKET_MAX_ITEMS,
                    max_item_bytes: 64 * 1024,
                    default_ttl: Some(TAG_PROOF_TTL_SECS),
                    autosave: true,
                    store_keys: false,
                },
            )?,
        })
    }

    /// Read a cached proof (expired entries are removed and return `None`).
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        self.inner.get(key, now)
    }

    /// Store a proof; expires at `now + 86_400s`.
    pub fn put(&mut self, key: &str, body: &[u8], now: u64) -> Result<(), CatalogError> {
        self.inner.put(key, None, body, now)
    }

    /// Number of cached proofs.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Total bytes.
    pub fn total_bytes(&self) -> u64 {
        self.inner.total_bytes()
    }

    /// Remove expired entries and orphans.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
        self.inner.gc(now)
    }
}

/// 480px thumbnail bucket: bounded downloads, SHA-256 computed post-download, origin tracked
/// separately, single-owner batched metadata save (`flush`).
#[derive(Debug, Clone)]
pub struct ThumbnailBucket {
    inner: BoundedBucket,
}

impl ThumbnailBucket {
    /// Open `<cache_root>/buckets/thumbnail`.
    pub fn open(cache_root: &Path) -> Result<Self, CatalogError> {
        Ok(Self {
            inner: BoundedBucket::open(
                cache_root,
                &BucketSpec {
                    name: "thumbnail",
                    max_bytes: THUMBNAIL_BUCKET_MAX_BYTES,
                    max_items: THUMBNAIL_BUCKET_MAX_ITEMS,
                    max_item_bytes: THUMBNAIL_MAX_BYTES,
                    default_ttl: None,
                    autosave: false,
                    store_keys: false,
                },
            )?,
        })
    }

    /// Read a cached thumbnail. Access-time updates are batched until [`Self::flush`].
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        self.inner.get(key, now)
    }

    /// Store already-downloaded bytes, tracking `origin` separately from the key.
    pub fn put_bytes(&mut self, key: &str, origin: &str, data: &[u8], now: u64) -> Result<ThumbnailOutcome, CatalogError> {
        self.inner.put(key, Some(origin), data, now)?;
        Ok(ThumbnailOutcome {
            sha256: sha256_hex(data),
            bytes: data.len() as u64,
            origin: origin.to_string(),
            downloaded: false,
        })
    }

    /// Download a thumbnail with a hard `2 MiB` cap, compute SHA-256 after the bounded download,
    /// track the origin host separately, and store it. Metadata is persisted in batches.
    pub fn fetch_and_store(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        key: &str,
        url: &str,
        now: u64,
    ) -> Result<ThumbnailOutcome, CatalogError> {
        validate_key(key)?;
        if !is_catalog_asset_url(url) && !is_byok_asset_url(url) {
            return Err(CatalogError::Url(format!(
                "thumbnail URL host not allowed: {}",
                crate::url::redact_url_for_log(url)
            )));
        }
        let Some((host, _)) = parse_https(url) else {
            return Err(CatalogError::Url(format!(
                "thumbnail URL rejected: {}",
                crate::url::redact_url_for_log(url)
            )));
        };
        let origin = format!("https://{host}");
        let mut req = FetchRequest::get(url, THUMBNAIL_MAX_BYTES).with_header("User-Agent", "RastraCatalog/1.1");
        if host == "www.artic.edu" || host == "artic.edu" {
            req = req.with_header("AIC-User-Agent", "RastraCatalog/1.1 (+https://github.com/azixxxxx/rastra)");
        }
        let resp = fetcher.fetch(&req)?;
        if resp.status != 200 {
            return Err(CatalogError::Fetch(format!(
                "{}: HTTP {}",
                crate::url::redact_url_for_log(url),
                resp.status
            )));
        }
        if !resp.final_url.is_empty() {
            let Some((final_host, _)) = parse_https(&resp.final_url) else {
                return Err(CatalogError::Url(format!(
                    "thumbnail final URL rejected: {}",
                    crate::url::redact_url_for_log(url)
                )));
            };
            if final_host != host {
                return Err(CatalogError::Url(format!(
                    "thumbnail redirect host mismatch: expected '{host}', got '{final_host}'"
                )));
            }
        }
        if resp.body.len() as u64 > THUMBNAIL_MAX_BYTES {
            return Err(CatalogError::SizeCap { cap: THUMBNAIL_MAX_BYTES, got: resp.body.len() as u64 });
        }
        // SHA-256 is computed only after the bounded download has completed.
        let sha256 = sha256_hex(&resp.body);
        let bytes = resp.body.len() as u64;
        self.inner.put(key, Some(&origin), &resp.body, now)?;
        Ok(ThumbnailOutcome { sha256, bytes, origin, downloaded: true })
    }

    /// Persist batched metadata (single-owner save).
    pub fn flush(&mut self) -> Result<(), CatalogError> {
        self.inner.flush()
    }

    /// True when metadata has unsaved mutations.
    pub fn is_dirty(&self) -> bool {
        self.inner.is_dirty()
    }

    /// Number of stored thumbnails.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Total bytes.
    pub fn total_bytes(&self) -> u64 {
        self.inner.total_bytes()
    }

    /// Metadata snapshot (origin is tracked here, separate from the hashed key).
    pub fn items(&self) -> &[BucketItem] {
        self.inner.items()
    }

    /// Remove expired entries, orphans, and enforce caps.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
        self.inner.gc(now)
    }
}

/// Convenience guard used by callers that want license whitelist checks for cached origins.
pub fn thumbnail_license_ok(license: &str) -> bool {
    is_license_allowed(license)
        || license_allowed_for_origin(license, Origin::OptInWallhaven)
        || license_allowed_for_origin(license, Origin::ByokPixabay)
        || license_allowed_for_origin(license, Origin::ByokAlphaCoders)
        || license_allowed_for_origin(license, Origin::OptInKonachan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bp-catalog-bucket-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn search_bucket_ttl_and_privacy() {
        let root = temp_root("search");
        let mut b = SearchResponseBucket::open(&root).unwrap();
        b.put("query:гоку аниме", b"{\"items\":[]}", 1000).unwrap();
        assert_eq!(b.get("query:гоку аниме", 1000 + SEARCH_RESPONSE_TTL_SECS - 1).unwrap().as_deref(), Some(&b"{\"items\":[]}"[..]));
        // Expired at exactly TTL seconds.
        assert!(b.get("query:гоку аниме", 1000 + SEARCH_RESPONSE_TTL_SECS).unwrap().is_none());
        assert_eq!(b.len(), 0);
        // Raw search query must never be persisted to metadata.
        b.put("secret query text", b"x", 2000).unwrap();
        let meta = fs::read_to_string(root.join("buckets/search_response/meta.json")).unwrap();
        assert!(!meta.contains("secret"));
        assert!(!meta.contains("гоку"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tag_proof_bucket_ttl_24h() {
        let root = temp_root("proof");
        let mut b = TagProofBucket::open(&root).unwrap();
        b.put("tag:17286", b"{\"id\":17286}", 500).unwrap();
        assert!(b.get("tag:17286", 500 + TAG_PROOF_TTL_SECS - 1).unwrap().is_some());
        assert!(b.get("tag:17286", 500 + TAG_PROOF_TTL_SECS).unwrap().is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn thumbnail_bucket_bounded_download_origin_and_batched_save() {
        let root = temp_root("thumb");
        let mut b = ThumbnailBucket::open(&root).unwrap();
        let url = "https://images.metmuseum.org/CRDImages/ep/web-large/DP-1.jpg";
        let body = vec![7u8; 4096];
        let mut f = MemoryFetcher::default();
        f.insert(url, 200, body.clone());
        let out = b.fetch_and_store(&mut f, "entry:met-1", url, 100).unwrap();
        assert!(out.downloaded);
        assert_eq!(out.origin, "https://images.metmuseum.org");
        assert_eq!(out.sha256, sha256_hex(&body));
        assert_eq!(out.bytes, 4096);
        assert!(b.is_dirty(), "metadata save is batched");
        let meta_path = root.join("buckets/thumbnail/meta.json");
        assert!(!meta_path.exists(), "no metadata file before flush");
        b.flush().unwrap();
        assert!(!b.is_dirty());
        let meta = fs::read_to_string(&meta_path).unwrap();
        assert!(meta.contains("https://images.metmuseum.org"));
        assert!(!meta.contains("entry:met-1"), "raw key is not persisted");
        // Origin is tracked separately from key in memory.
        assert_eq!(b.items()[0].origin.as_deref(), Some("https://images.metmuseum.org"));
        assert!(b.items()[0].key.is_none());
        // Reopen from disk: item survives and bytes verify.
        drop(b);
        let mut b2 = ThumbnailBucket::open(&root).unwrap();
        assert_eq!(b2.get("entry:met-1", 200).unwrap().unwrap(), body);
        // Foreign host rejected before any network access.
        let mut f2 = MemoryFetcher::default();
        assert!(matches!(
            b2.fetch_and_store(&mut f2, "evil", "https://evil.example/x.jpg", 300),
            Err(CatalogError::Url(_))
        ));
        // Oversize download rejected by cap.
        let big = vec![1u8; THUMBNAIL_MAX_BYTES as usize + 1];
        let mut f3 = MemoryFetcher::default();
        f3.insert(url, 200, big);
        assert!(matches!(
            b2.fetch_and_store(&mut f3, "big", url, 300),
            Err(CatalogError::SizeCap { .. })
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn buckets_enforce_item_and_byte_caps_and_gc_orphans() {
        let root = temp_root("caps");
        let spec = BucketSpec { name: "manifest", max_bytes: 1000, max_items: 3, max_item_bytes: 400, default_ttl: None, autosave: true, store_keys: true };
        let mut b = BoundedBucket::open(&root, &spec).unwrap();
        for i in 0..5 {
            b.put(&format!("k{i}"), None, &vec![i as u8; 300], 10 + i as u64).unwrap();
        }
        assert!(b.len() <= 3, "item cap enforced");
        assert!(b.total_bytes() <= 1000, "byte cap enforced");
        // Per-item cap.
        assert!(matches!(b.put("big", None, &vec![0u8; 401], 99), Err(CatalogError::SizeCap { .. })));
        // Orphan and stale part files are removed by gc; arbitrary files are preserved.
        let files = root.join("buckets/manifest/files");
        fs::write(files.join("deadbeef"), b"keep").unwrap();
        let orphan_hex = "b".repeat(64);
        fs::write(files.join(&orphan_hex), b"orphan").unwrap();
        let part = files.join("x.part");
        fs::write(&part, b"part").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&part)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let gc = b.gc(100).unwrap();
        assert_eq!(gc.removed_files, 2);
        assert!(gc.freed_bytes > 0);
        assert!(files.join("deadbeef").exists(), "arbitrary files must never be deleted");
        assert!(!files.join(&orphan_hex).exists());
        // Key-storing bucket persists keys for pruning.
        assert!(b.keys().iter().any(|k| k == "k4"));
        // Reopen keeps within caps.
        let b2 = BoundedBucket::open(&root, &spec).unwrap();
        assert!(b2.len() <= 3);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_bucket_evicts_lru_and_rejects_corrupt_files() {
        let root = temp_root("manifest");
        let mut b = ManifestBucket::open(&root).unwrap();
        b.put("v2/a", b"aaaa", 1).unwrap();
        b.put("v2/b", b"bbbb", 2).unwrap();
        assert_eq!(b.get("v2/a", 3).unwrap().as_deref(), Some(&b"aaaa"[..]));
        assert_eq!(b.keys().len(), 2);
        // Corrupt file bytes -> treated as miss and removed.
        let hash = sha256_hex(b"v2/b");
        fs::write(root.join("buckets/manifest/files").join(hash), b"corrupt").unwrap();
        assert!(b.get("v2/b", 4).unwrap().is_none());
        assert_eq!(b.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn evict_lru_unlink_failure_does_not_double_remove_or_panic() {
        let root = temp_root("evict");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 1000,
            max_items: 2,
            max_item_bytes: 400,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        let mut b = BoundedBucket::open(&root, &spec).unwrap();
        // Victim at index 0 (non-last): second remove would delete the innocent "keep" item.
        b.put("victim", None, &vec![1u8; 300], 1).unwrap();
        b.put("keep", None, &vec![2u8; 300], 2).unwrap();
        let victim_path = root.join("buckets/manifest/files").join(sha256_hex(b"victim"));
        fs::remove_file(&victim_path).unwrap();
        fs::create_dir_all(victim_path.join("blocker")).unwrap();
        b.put("k3", None, &vec![3u8; 300], 3).unwrap();
        assert!(b.len() <= 2, "item cap must hold even when unlink fails");
        assert!(b.keys().iter().any(|k| k == "keep"), "innocent neighbor must survive");
        assert!(b.keys().iter().any(|k| k == "k3"), "new key must survive");
        // Victim at the last index: second remove would panic out-of-bounds in the old code.
        let root2 = temp_root("evict2");
        let mut b2 = BoundedBucket::open(&root2, &spec).unwrap();
        b2.put("p", None, &vec![2u8; 300], 2).unwrap();
        b2.put("v", None, &vec![1u8; 300], 1).unwrap();
        let v_path = root2.join("buckets/manifest/files").join(sha256_hex(b"v"));
        fs::remove_file(&v_path).unwrap();
        fs::create_dir_all(v_path.join("blocker")).unwrap();
        // Force eviction of the last-index victim (oldest atime) directly.
        b2.max_items = 1;
        b2.evict_lru(None);
        assert!(b2.len() <= 1, "item cap must hold");
        assert!(b2.keys().iter().any(|k| k == "p"), "neighbor must survive last-index eviction");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn corrupt_metadata_is_quarantined_and_bucket_reopens_clean() {
        let root = temp_root("corruptmeta");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 10_000,
            max_items: 8,
            max_item_bytes: 1000,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        {
            let mut b = BoundedBucket::open(&root, &spec).unwrap();
            b.put("k", None, b"data", 1).unwrap();
        }
        let meta_path = root.join("buckets/manifest/meta.json");
        fs::write(&meta_path, b"{truncated").unwrap();
        let reopened = BoundedBucket::open(&root, &spec).expect("corrupt meta must recover");
        assert_eq!(reopened.len(), 0);
        let quarantined = fs::read_dir(root.join("buckets/manifest"))
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("meta.json.corrupt."));
        assert!(quarantined, "corrupt meta must be quarantined");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn get_missing_file_self_heals_instead_of_returning_io_error() {
        let root = temp_root("missingfile");
        let mut b = ManifestBucket::open(&root).unwrap();
        b.put("k", b"payload", 1).unwrap();
        let hash = sha256_hex(b"k");
        fs::remove_file(root.join("buckets/manifest/files").join(&hash)).unwrap();
        assert_eq!(b.get("k", 2).unwrap(), None, "missing file must self-heal as cache miss");
        assert_eq!(b.len(), 0);
        // Reopen confirms pruned metadata.
        let reopened = ManifestBucket::open(&root).unwrap();
        assert_eq!(reopened.len(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_bucket_puts_preserve_all_entries() {
        let root = temp_root("concurrentbucket");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 10_000_000,
            max_items: 256,
            max_item_bytes: 10_000,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        let _ = BoundedBucket::open(&root, &spec).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for t in 0..4u8 {
            let root = root.clone();
            let barrier = barrier.clone();
            let spec = spec.clone();
            handles.push(std::thread::spawn(move || {
                let mut b = BoundedBucket::open(&root, &spec).unwrap();
                barrier.wait();
                for j in 0..3u8 {
                    let key = format!("t{t}-k{j}");
                    let data = vec![t * 10 + j + 1; 128 + usize::from(j)];
                    b.put(&key, None, &data, 100 + u64::from(t) * 10 + u64::from(j)).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let reopened = BoundedBucket::open(&root, &spec).unwrap();
        assert_eq!(reopened.len(), 12, "lost bucket updates: {:?}", reopened.keys());
        for t in 0..4u8 {
            for j in 0..3u8 {
                assert!(reopened.keys().iter().any(|k| k == &format!("t{t}-k{j}")));
            }
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn bucket_gc_rejects_symlinked_files_dir_and_skips_symlinked_entries() {
        use std::os::unix::fs::symlink;
        let root = temp_root("bucketsymlink");
        let mut b = ManifestBucket::open(&root).unwrap();
        b.put("k", b"payload", 1).unwrap();

        let victim_dir = temp_root("bucketvictim");
        fs::create_dir_all(&victim_dir).unwrap();
        let victim = victim_dir.join("victim.txt");
        fs::write(&victim, b"precious").unwrap();
        let files = root.join("buckets/manifest/files");
        let link_name = "c".repeat(64);
        symlink(&victim, files.join(&link_name)).unwrap();
        b.gc(2).unwrap();
        assert!(victim.exists(), "bucket gc must not follow symlinks inside files/");
        assert!(fs::symlink_metadata(files.join(&link_name)).is_ok());

        let real_files = root.join("buckets/manifest/files_real");
        fs::rename(&files, &real_files).unwrap();
        symlink(&victim_dir, &files).unwrap();
        let err = b.gc(3).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        assert!(victim.exists(), "symlinked files dir must not be enumerated/deleted");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&victim_dir);
    }

    #[test]
    fn batched_bucket_drop_merges_with_newer_disk_state() {
        let root = temp_root("batchmerge");
        let mut a = ThumbnailBucket::open(&root).unwrap();
        let mut b = ThumbnailBucket::open(&root).unwrap();
        a.put_bytes("k1", "https://images.metmuseum.org", b"one", 10).unwrap();
        b.put_bytes("k2", "https://images.metmuseum.org", b"two", 11).unwrap();
        drop(a);
        drop(b);
        let mut reopened = ThumbnailBucket::open(&root).unwrap();
        assert_eq!(reopened.get("k1", 20).unwrap().as_deref(), Some(&b"one"[..]));
        assert_eq!(reopened.get("k2", 20).unwrap().as_deref(), Some(&b"two"[..]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn thumbnail_license_guard_covers_all_opt_in_and_byok_tiers() {
        assert!(thumbnail_license_ok("CC0-1.0"));
        assert!(thumbnail_license_ok("Wallhaven Unverified"));
        assert!(thumbnail_license_ok("Konachan Unverified"));
        assert!(thumbnail_license_ok("Alpha Coders Personal BYOK"));
        assert!(thumbnail_license_ok("Pixabay Content License"));
        assert!(!thumbnail_license_ok("CC-BY-SA-4.0"));
        assert!(!thumbnail_license_ok("Proprietary"));
    }

    #[test]
    fn autosave_bucket_preserves_lru_atime_across_subsequent_put_and_gc_sweeps_stale_tmp() {
        let root = temp_root("lru_autosave");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 1000,
            max_items: 2,
            max_item_bytes: 400,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        let mut b = BoundedBucket::open(&root, &spec).unwrap();
        b.put("hot", None, &vec![1u8; 300], 10).unwrap();
        b.put("cold", None, &vec![2u8; 300], 20).unwrap();
        // Reading "hot" bumps its atime to 50; next put must evict "cold" (20), NOT "hot" (50)!
        assert!(b.get("hot", 50).unwrap().is_some());
        b.put("fresh", None, &vec![3u8; 300], 60).unwrap();
        assert!(b.keys().iter().any(|k| k == "hot"), "hot key should survive LRU eviction");
        assert!(b.keys().iter().any(|k| k == "fresh"));
        assert!(!b.keys().iter().any(|k| k == "cold"), "cold key should be evicted");

        // Stale meta.json.*.tmp is cleaned by gc.
        let stale_tmp = root.join("buckets/manifest/meta.json.999.1.tmp");
        fs::write(&stale_tmp, b"partial").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&stale_tmp)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let gc = b.gc(100).unwrap();
        assert_eq!(gc.removed_files, 1);
        assert!(!stale_tmp.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn thumbnail_url_rejection_redacts_secret_query_params() {
        let root = temp_root("thumb_redact");
        let mut tb = ThumbnailBucket::open(&root).unwrap();
        let mut f = crate::fetcher::MemoryFetcher::default();
        let err = tb
            .fetch_and_store(&mut f, "k", "https://evil.example/img.jpg?key=TOP_SECRET_999", 10)
            .unwrap_err()
            .to_string();
        assert!(!err.contains("TOP_SECRET_999"), "leaked secret in error: {err}");
        assert!(err.contains("[REDACTED]"), "{err}");

        // Invalid final_url after allowed initial URL must also redact secrets in the error.
        struct BadFinalFetcher;
        impl HttpFetcher for BadFinalFetcher {
            fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Ok(crate::fetcher::FetchResponse {
                    status: 200,
                    body: vec![1, 2, 3],
                    final_url: "http://not-https.example/x.jpg".into(),
                })
            }
        }
        let err2 = tb
            .fetch_and_store(
                &mut BadFinalFetcher,
                "k2",
                "https://images.metmuseum.org/x.jpg?token=FINAL_SECRET_777",
                11,
            )
            .unwrap_err()
            .to_string();
        assert!(!err2.contains("FINAL_SECRET_777"), "leaked secret in final_url err: {err2}");
        assert!(err2.contains("[REDACTED]"), "{err2}");
        drop(tb);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn get_reads_through_bounded_handle_and_self_heals_oversized_file() {
        let root = temp_root("bounded_read");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 4096,
            max_items: 8,
            max_item_bytes: 256,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        let mut b = BoundedBucket::open(&root, &spec).unwrap();
        b.put("k1", None, b"small-ok", 10).unwrap();
        let hash = sha256_hex(b"k1");
        let file_path = root.join("buckets/manifest/files").join(&hash);
        // Overwrite with > max_item_bytes on disk while meta still has the old size.
        fs::write(&file_path, vec![b'X'; 512]).unwrap();
        assert_eq!(b.get("k1", 20).unwrap(), None, "oversized file must self-heal as miss");
        assert_eq!(b.len(), 0);
        assert!(!file_path.exists(), "oversized file must be unlinked");
        drop(b);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn drop_does_not_resurrect_externally_deleted_bucket_dir() {
        let root = temp_root("drop_no_resurrect");
        {
            let mut b = ManifestBucket::open(&root).unwrap();
            b.put("k1", b"hello", 10).unwrap();
            // Deferred atime bump marks dirty = true without writing meta.json.
            assert!(b.get("k1", 20).unwrap().is_some());
            fs::remove_dir_all(&root).unwrap();
        }
        assert!(
            !root.exists(),
            "BoundedBucket::drop must not recreate an externally deleted cache directory"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_sharing_violation_preserves_index_in_remove_at_and_retries_transient_locks() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = temp_root("win_share");
        let spec = BucketSpec {
            name: "manifest",
            max_bytes: 8192,
            max_items: 8,
            max_item_bytes: 1024,
            default_ttl: None,
            autosave: true,
            store_keys: true,
        };
        let mut b = BoundedBucket::open(&root, &spec).unwrap();
        b.put("locked", None, b"keep-me", 10).unwrap();
        let hash = sha256_hex(b"locked");
        let file_path = root.join("buckets/manifest/files").join(&hash);

        // Part 1: persistent exclusive handle (share_mode = 0) triggers ERROR_SHARING_VIOLATION.
        // remove() must fail WITHOUT mutating in-memory items or setting dirty.
        let excl = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&file_path)
            .unwrap();
        let err = b.remove("locked").unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)), "expected Io error, got {err:?}");
        assert_eq!(b.len(), 1, "in-memory index must not be mutated on failed unlink");
        assert!(!b.is_dirty(), "dirty flag must remain false when remove_at fails");
        assert!(file_path.exists(), "locked file must still exist");
        drop(excl);

        // Once the lock is released, the entry is still intact and readable, and remove succeeds.
        assert_eq!(b.get("locked", 20).unwrap().as_deref(), Some(&b"keep-me"[..]));
        b.remove("locked").unwrap();
        assert_eq!(b.len(), 0);
        assert!(!file_path.exists());

        // Part 2: transient sharing violation released after 60ms succeeds transparently via retry.
        b.put("transient", None, b"retry-me", 30).unwrap();
        let t_hash = sha256_hex(b"transient");
        let t_path = root.join("buckets/manifest/files").join(&t_hash);
        let t_excl = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&t_path)
            .unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(t_excl);
        });
        b.remove("transient").expect("transient sharing violation must succeed on retry");
        releaser.join().unwrap();
        assert_eq!(b.len(), 0);
        assert!(!t_path.exists());

        // Part 3: transient sharing violation on meta.json during atomic rename succeeds via retry.
        let meta_path = root.join("buckets/manifest/meta.json");
        let m_excl = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&meta_path)
            .unwrap();
        let meta_releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(m_excl);
        });
        b.put("after-meta-lock", None, b"ok", 40)
            .expect("atomic meta.json rename must survive transient sharing violation");
        meta_releaser.join().unwrap();
        assert_eq!(b.len(), 1);

        drop(b);
        let _ = fs::remove_dir_all(&root);
    }
}
