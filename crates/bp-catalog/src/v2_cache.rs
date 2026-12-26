//! Bounded DiskCache buckets beyond `CachePut` (ADR-0009):
//! `manifest`, `search_response` (15m TTL), `tag_proof` (24h TTL), and `thumbnail`
//! (480px compressed files; SHA-256 computed post-bounded-download, origin tracked
//! separately, single-owner batched metadata persistence).
//!
//! Every bucket is bounded by total bytes, item count, and per-item byte cap; eviction is
//! strict LRU by `atime`. File names are SHA-256 hashes of logical keys so untrusted keys
//! can never escape the bucket directory. Non-manifest buckets do not persist raw keys
//! (search queries and tag proofs stay private).

use std::fs;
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
}

impl BoundedBucket {
    /// Open or initialize `<cache_root>/buckets/<spec.name>`.
    pub fn open(cache_root: &Path, spec: &BucketSpec) -> Result<Self, CatalogError> {
        let name = spec.name;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-') {
            return Err(CatalogError::Invalid(format!("invalid bucket name '{name}'")));
        }
        let dir = cache_root.join("buckets").join(name);
        fs::create_dir_all(dir.join("files"))?;
        let meta_path = dir.join("meta.json");
        let mut recovered = false;
        let mut items = if meta_path.exists() {
            let meta = fs::metadata(&meta_path)?;
            let parsed = if meta.len() > 4 * 1024 * 1024 {
                Err(CatalogError::Invalid("bucket metadata exceeds 4 MiB cap".into()))
            } else {
                fs::read(&meta_path)
                    .map_err(CatalogError::from)
                    .and_then(|bytes| parse_bucket_meta(&bytes, name))
            };
            match parsed {
                Ok(items) => items,
                Err(e) => {
                    // Quarantine corrupt metadata and reinitialize an empty index (self-healing).
                    let backup = dir.join(format!("meta.json.corrupt.{}", crate::cache::unix_now()));
                    eprintln!(
                        "rastra: bucket {name} metadata corrupt ({e}); quarantining to {}",
                        backup.display()
                    );
                    if let Err(re) = fs::rename(&meta_path, &backup) {
                        eprintln!("rastra: failed to quarantine corrupt bucket metadata: {re}");
                        let _ = fs::remove_file(&meta_path);
                    }
                    recovered = true;
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let files = dir.join("files");
        let before = items.len();
        items.retain(|i| {
            fs::metadata(files.join(&i.key_hash))
                .map(|m| m.is_file() && m.len() == i.bytes)
                .unwrap_or(false)
        });
        let pruned = before != items.len();
        let mut bucket = Self {
            name: name.to_string(),
            dir,
            max_bytes: spec.max_bytes,
            max_items: spec.max_items,
            max_item_bytes: spec.max_item_bytes,
            default_ttl: spec.default_ttl,
            autosave: spec.autosave,
            store_keys: spec.store_keys,
            items,
            dirty: recovered || pruned,
            pending: 0,
        };
        let evicted = bucket.evict_lru(None);
        if evicted {
            bucket.dirty = true;
        }
        if bucket.dirty {
            bucket.save()?;
        }
        Ok(bucket)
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

    /// Read an item. Expired, missing, or corrupted items are removed and reported as `None`.
    pub fn get(&mut self, key: &str, now: u64) -> Result<Option<Vec<u8>>, CatalogError> {
        validate_key(key)?;
        let key_hash = sha256_hex(key.as_bytes());
        let Some(idx) = self.find_index(&key_hash) else { return Ok(None) };
        if self.items[idx].expires_at.is_some_and(|e| e <= now) {
            self.remove_at(idx)?;
            self.maybe_save()?;
            return Ok(None);
        }
        let path = self.file_path(&key_hash);
        let meta_len = fs::metadata(&path).map_err(|e| CatalogError::Io(format!("stat {}: {e}", path.display())))?.len();
        if meta_len > self.max_item_bytes {
            self.remove_at(idx)?;
            self.maybe_save()?;
            return Ok(None);
        }
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.remove_at(idx)?;
                self.maybe_save()?;
                return Ok(None);
            }
            Err(e) => return Err(CatalogError::Io(format!("read {}: {e}", path.display()))),
        };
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
        let dest = files.join(&key_hash);
        let tmp = files.join(format!("{key_hash}.{}.part", crate::fetcher::unique_temp_tag()));
        let write_result = (|| -> Result<(), CatalogError> {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(CatalogError::Io(format!("commit {}: {e}", dest.display())));
        }
        let stored_at = self
            .find_index(&key_hash)
            .map(|i| self.items[i].stored_at)
            .unwrap_or(now);
        let expires_at = self.default_ttl.map(|ttl| now.saturating_add(ttl));
        let protect_hash = key_hash.clone();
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
            self.flush()?;
        } else {
            self.maybe_save()?;
        }
        Ok(())
    }

    /// Remove one key (missing keys are a no-op).
    pub fn remove(&mut self, key: &str) -> Result<(), CatalogError> {
        validate_key(key)?;
        let key_hash = sha256_hex(key.as_bytes());
        if let Some(idx) = self.find_index(&key_hash) {
            self.remove_at(idx)?;
            self.maybe_save()?;
        }
        Ok(())
    }

    /// Persist metadata immediately (flush for batched buckets).
    pub fn flush(&mut self) -> Result<(), CatalogError> {
        self.pending = 0;
        if self.dirty {
            self.save()?;
        }
        Ok(())
    }

    /// Remove expired items and orphan files, then enforce byte/item caps.
    pub fn gc(&mut self, now: u64) -> Result<BucketGc, CatalogError> {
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
        let referenced: Vec<String> = self.items.iter().map(|i| i.key_hash.clone()).collect();
        let mut removed_files = 0usize;
        let stale_before = crate::cache::unix_now().saturating_sub(600);
        if files.is_dir() {
            for entry in fs::read_dir(&files)? {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if !path.is_file() {
                    continue;
                }
                let is_part = name.ends_with(".part");
                let is_orphan = !referenced.iter().any(|r| r == name);
                if !is_part && !is_orphan {
                    continue;
                }
                if is_part {
                    // Never delete an in-flight `.part` written by a concurrent worker.
                    let modified = fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    if modified > stale_before {
                        continue;
                    }
                }
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                match fs::remove_file(&path) {
                    Ok(()) => {
                        removed_files += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(CatalogError::Io(format!("gc {}: {e}", path.display()))),
                }
            }
        }
        let before_evict_bytes = self.total_bytes();
        self.evict_lru(None);
        freed_bytes = freed_bytes.saturating_add(before_evict_bytes.saturating_sub(self.total_bytes()));
        self.dirty = true;
        self.save()?;
        let total_bytes = self.total_bytes();
        Ok(BucketGc {
            removed_items: before_items.saturating_sub(self.items.len()),
            removed_files,
            freed_bytes,
            total_bytes,
        })
    }

    fn remove_at(&mut self, idx: usize) -> Result<(), CatalogError> {
        let item = self.items.remove(idx);
        let path = self.file_path(&item.key_hash);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                self.dirty = true;
                return Err(CatalogError::Io(format!("remove {}: {e}", path.display())));
            }
        }
        self.dirty = true;
        Ok(())
    }

    fn evict_lru(&mut self, protect_key: Option<&str>) -> bool {
        let mut changed = false;
        loop {
            let over_bytes = self.total_bytes() > self.max_bytes;
            let over_items = self.items.len() > self.max_items;
            if !over_bytes && !over_items {
                break;
            }
            let candidate = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| {
                    if protect_key == Some(i.key_hash.as_str()) {
                        return false;
                    }
                    // Pin v2 manifest/index entries so lazily cached details shards never evict them.
                    if self.store_keys {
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
            // `remove_at` removes the metadata entry before attempting unlink; never remove twice.
            if let Err(e) = self.remove_at(idx) {
                eprintln!("rastra: bucket eviction unlink failed (metadata dropped): {e}");
            }
            changed = true;
        }
        changed
    }

    fn maybe_save(&mut self) -> Result<(), CatalogError> {
        if self.autosave && self.dirty {
            self.save()?;
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), CatalogError> {
        let mut out = String::new();
        out.push_str("{\"schema\":");
        json::write_json_string(BUCKET_SCHEMA, &mut out);
        out.push_str(",\"items\":[");
        for (i, item) in self.items.iter().enumerate() {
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
        let meta = self.dir.join("meta.json");
        let tmp = self.dir.join(format!("meta.json.{}.tmp", crate::fetcher::unique_temp_tag()));
        let write_res = (|| -> Result<(), CatalogError> {
            use std::io::Write;
            let mut f = fs::File::create(&tmp)?;
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, &meta) {
            let _ = fs::remove_file(&tmp);
            return Err(CatalogError::Io(format!("commit {}: {e}", meta.display())));
        }
        self.dirty = false;
        Ok(())
    }
}

impl Drop for BoundedBucket {
    fn drop(&mut self) {
        if self.dirty {
            if let Err(e) = self.save() {
                eprintln!("rastra: failed to flush bucket {} metadata on drop: {e}", self.name);
            }
        }
    }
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
            return Err(CatalogError::Url(format!("thumbnail URL host not allowed: {url}")));
        }
        let Some((host, _)) = parse_https(url) else {
            return Err(CatalogError::Url(format!("thumbnail URL rejected: {url}")));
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
                return Err(CatalogError::Url(format!("thumbnail final URL rejected: {url}")));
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use std::sync::atomic::{AtomicU32, Ordering};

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
        // Orphan and stale part files are removed by gc.
        let files = root.join("buckets/manifest/files");
        fs::write(files.join("deadbeef"), b"orphan").unwrap();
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
}
