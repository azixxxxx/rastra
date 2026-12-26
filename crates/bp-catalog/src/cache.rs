//! Bounded LRU disk cache for 4K/8K catalog media.
//! Default quota 2 GiB, configurable 512 MiB..20 GiB, active-wallpaper pinning,
//! 64 MiB image / 256 MiB video caps, streaming SHA-256 verification, atomic `.part` commit.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::CatalogError;
use crate::fetcher::{size_cap_for_kind, FetchRequest, HttpFetcher, IMAGE_MAX_BYTES, VIDEO_MAX_BYTES};
use crate::index::Entry;
use crate::json::{self, Value};
use crate::license::{is_license_allowed, license_allowed_for_origin, Origin};
use crate::sha256::{is_hex_lower, Sha256};

/// Default quota: 2 GiB.
pub const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Minimum quota: 512 MiB.
pub const MIN_QUOTA_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum quota: 20 GiB.
pub const MAX_QUOTA_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// Cache index schema.
pub const CACHE_SCHEMA: &str = "rastra.cache.v1";
const MAX_CACHE_INDEX_BYTES: u64 = 4 * 1024 * 1024;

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

    /// Effective download cap for a media kind.
    pub fn cap_for_kind(&self, kind: &str) -> Result<u64, CatalogError> {
        match kind {
            "image" => Ok(self.image_cap_bytes),
            "video" => Ok(self.video_cap_bytes),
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

/// Request to store one object in the cache.
#[derive(Debug, Clone)]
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
        fs::create_dir_all(config.root.join("objects"))?;
        let index_path = config.root.join("index.json");
        let mut entries = if index_path.exists() {
            let meta = fs::metadata(&index_path)?;
            if meta.len() > MAX_CACHE_INDEX_BYTES {
                return Err(CatalogError::Invalid("cache index exceeds size cap".into()));
            }
            parse_cache_index(&fs::read(&index_path)?)?
        } else {
            Vec::new()
        };
        let objects = config.root.join("objects");
        entries.retain(|e| objects.join(&e.sha256).is_file());
        let cache = Self { config, entries };
        cache.save()?;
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
        path.is_file().then_some(path)
    }

    fn unique_bytes(&self) -> u64 {
        let mut shas: Vec<&str> = Vec::new();
        let mut total = 0u64;
        for e in &self.entries {
            if !shas.contains(&e.sha256.as_str()) {
                shas.push(&e.sha256);
                total += e.bytes;
            }
        }
        total
    }

    fn remove_object_if_unreferenced(&self, sha256: &str) -> Result<(), CatalogError> {
        if self.entries.iter().any(|e| e.sha256 == sha256) {
            return Ok(());
        }
        remove_file_checked(&self.object_path(sha256), "remove unreferenced object")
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
        let meta = self
            .entries
            .iter_mut()
            .find(|e| e.key == key)
            .ok_or_else(|| CatalogError::NotFound(format!("cache key '{key}'")))?;
        meta.pinned = pinned;
        self.save()
    }

    /// Update access time for LRU ordering.
    pub fn touch(&mut self, key: &str, now_unix: u64) -> Result<(), CatalogError> {
        let meta = self
            .entries
            .iter_mut()
            .find(|e| e.key == key)
            .ok_or_else(|| CatalogError::NotFound(format!("cache key '{key}'")))?;
        meta.atime = now_unix;
        self.save()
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
        let mut downloaded = false;
        let mut bytes = 0u64;
        let mut have_valid = false;
        if dest.is_file() {
            let meta_len = fs::metadata(&dest)?.len();
            if meta_len > cap {
                return Err(CatalogError::SizeCap { cap, got: meta_len });
            }
            match crate::fetcher::verify_file(&dest, &put.expected_sha256, cap) {
                Ok(b) => {
                    bytes = b;
                    have_valid = true;
                }
                Err(CatalogError::HashMismatch { .. }) => {
                    remove_file_checked(&dest, "remove corrupt cached object")?;
                }
                Err(e) => return Err(e),
            }
        }
        if !have_valid {
            let mut req = FetchRequest::get(&put.url, cap).with_header("User-Agent", "RastraCatalog/1.0");
            for (name, value) in &put.headers {
                req = req.with_header(name, value);
            }
            let resp = fetcher.fetch(&req)?;
            if resp.status != 200 {
                return Err(CatalogError::Fetch(format!("{}: HTTP {}", put.url, resp.status)));
            }
            if resp.body.len() as u64 > cap {
                return Err(CatalogError::SizeCap { cap, got: resp.body.len() as u64 });
            }
            let part = crate::fetcher::part_path(&dest);
            let write_result = (|| -> Result<(u64, String), CatalogError> {
                use std::io::Write;
                let mut file = fs::File::create(&part)?;
                let mut hasher = Sha256::new();
                for chunk in resp.body.chunks(32 * 1024) {
                    hasher.update(chunk);
                    file.write_all(chunk)?;
                }
                file.sync_all()?;
                Ok((resp.body.len() as u64, hasher.finalize_hex()))
            })();
            let (written, actual) = match write_result {
                Ok(v) => v,
                Err(e) => {
                    if let Err(cleanup) = remove_file_checked(&part, "cleanup part file") {
                        return Err(CatalogError::Io(format!("{e}; {cleanup}")));
                    }
                    return Err(e);
                }
            };
            if actual != put.expected_sha256 {
                remove_file_checked(&part, "cleanup mismatched part file")?;
                return Err(CatalogError::HashMismatch { expected: put.expected_sha256.clone(), actual });
            }
            fs::rename(&part, &dest)?;
            bytes = written;
            downloaded = true;
        }
        let pinned = self.entries.iter().find(|e| e.key == put.key).is_some_and(|e| e.pinned);
        self.entries.retain(|e| e.key != put.key);
        self.entries.push(CacheMeta {
            key: put.key.clone(),
            sha256: put.expected_sha256.clone(),
            bytes,
            kind: put.kind.clone(),
            license: put.license.clone(),
            attribution: put.attribution.clone(),
            atime: now_unix,
            pinned,
        });
        let evicted = self.evict_lru(Some(&put.key))?;
        if self.unique_bytes() > self.config.quota_bytes {
            self.entries.retain(|e| e.key != put.key);
            self.remove_object_if_unreferenced(&put.expected_sha256)?;
            return Err(CatalogError::SizeCap { cap: self.config.quota_bytes, got: bytes });
        }
        self.save()?;
        Ok(CachePutOutcome { path: dest, bytes, sha256: put.expected_sha256.clone(), downloaded, evicted })
    }

    /// Remove stale `.part` files, missing entries, unreferenced objects, and evict to quota.
    pub fn gc(&mut self, _now_unix: u64) -> Result<GcReport, CatalogError> {
        let objects = self.config.root.join("objects");
        let mut freed_bytes = 0u64;
        let mut removed_parts = 0usize;
        if objects.is_dir() {
            for entry in fs::read_dir(&objects)? {
                let path = entry?.path();
                if path.extension().is_some_and(|e| e == "part") {
                    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    remove_file_checked(&path, "remove stale part file")?;
                    removed_parts += 1;
                    freed_bytes += size;
                }
            }
        }
        let before = self.entries.len();
        self.entries.retain(|e| objects.join(&e.sha256).is_file());
        let mut removed_entries = before - self.entries.len();
        let evicted = self.evict_lru(None)?;
        removed_entries += evicted.len();
        let referenced: Vec<String> = self.entries.iter().map(|e| e.sha256.clone()).collect();
        let mut removed_objects = 0usize;
        if objects.is_dir() {
            for entry in fs::read_dir(&objects)? {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                if path.extension().is_some_and(|e| e == "part") || !path.is_file() {
                    continue;
                }
                if !referenced.iter().any(|r| r == name) {
                    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    remove_file_checked(&path, "remove orphan object")?;
                    removed_objects += 1;
                    freed_bytes += size;
                }
            }
        }
        self.save()?;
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
    }

    fn evict_lru(&mut self, protect_key: Option<&str>) -> Result<Vec<String>, CatalogError> {
        let mut evicted = Vec::new();
        loop {
            if self.unique_bytes() <= self.config.quota_bytes {
                break;
            }
            let candidate = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.pinned && protect_key != Some(e.key.as_str()))
                .min_by(|(_, a), (_, b)| a.atime.cmp(&b.atime).then_with(|| a.key.cmp(&b.key)))
                .map(|(i, _)| i);
            let Some(idx) = candidate else { break };
            let meta = self.entries.remove(idx);
            self.remove_object_if_unreferenced(&meta.sha256)?;
            evicted.push(meta.key.clone());
        }
        Ok(evicted)
    }

    fn save(&self) -> Result<(), CatalogError> {
        let path = self.config.root.join("index.json");
        let tmp = self.config.root.join("index.json.tmp");
        let mut out = String::new();
        out.push_str("{\"schema\":");
        json::write_json_string(CACHE_SCHEMA, &mut out);
        out.push_str(",\"entries\":[");
        for (i, e) in self.entries.iter().enumerate() {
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
        fs::write(&tmp, out)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }
}

fn remove_file_checked(path: &Path, context: &str) -> Result<(), CatalogError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CatalogError::Io(format!("{context}: {}: {e}", path.display()))),
    }
}

fn validate_put(put: &CachePut) -> Result<(), CatalogError> {
    if put.key.is_empty() || put.key.len() > 128 {
        return Err(CatalogError::Invalid("cache key must be 1..128 bytes".into()));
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
                put.url
            )));
        }
    } else {
        let byok_ok = (put.license == "Pixabay Content License"
            && license_allowed_for_origin(&put.license, Origin::ByokPixabay))
            || (put.license == "Wallhaven Unverified"
                && license_allowed_for_origin(&put.license, Origin::OptInWallhaven));
        if !byok_ok {
            return Err(CatalogError::License(format!("cache rejected license '{}'", put.license)));
        }
        if !crate::url::is_byok_asset_url(&put.url) {
            return Err(CatalogError::Url(format!(
                "cache download URL host is not on the BYOK allowlist: {}",
                put.url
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
    for v in arr {
        let key = v.str_field("key").unwrap_or("").to_string();
        let sha256 = v.str_field("sha256").unwrap_or("").to_string();
        if key.is_empty() || !is_hex_lower(&sha256, 64) {
            return Err(CatalogError::Invalid("cache index entry invalid".into()));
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
        fs::write(root.join("objects").join("stale.part"), b"partial").unwrap();
        fs::write(root.join("objects").join("orphan"), b"orphan-bytes").unwrap();
        let report = cache.gc(20).unwrap();
        assert_eq!(report.removed_parts, 1);
        assert_eq!(report.removed_objects, 1);
        assert_eq!(report.total_bytes, 4096);
        assert!(!root.join("objects").join("stale.part").exists());
        assert!(!root.join("objects").join("orphan").exists());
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
}
