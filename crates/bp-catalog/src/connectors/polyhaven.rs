//! Poly Haven API connector (`CC0-1.0` Public Domain rectilinear 6K–8K backplates).
//!
//! Fetches `https://api.polyhaven.com/assets?t=hdris` (filtered to assets with `backplates`)
//! and `https://api.polyhaven.com/files/{asset_id}`, extracting strictly rectilinear
//! `backplates/*/jpg_pretty` photographs (never 360-degree equirectangular HDRIs for 2D
//! wallpapers). Sends a descriptive `User-Agent` and preserves mandatory `"Powered by Poly Haven"`
//! and `"CC0-1.0"` attribution metadata on every item.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use crate::connectors::byok::ByokItem;
use crate::connectors::{slugify, strip_html, truncate_utf8};
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher, IMAGE_MAX_BYTES};
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{
    is_allowed_host, is_polyhaven_asset_url, POLYHAVEN_API_HOSTS,
};
use crate::{ExtraSourceKind, SourcePage};

/// Poly Haven HDRI asset index endpoint (contains `backplates: true` flags).
pub const ASSETS_URL: &str = "https://api.polyhaven.com/assets?t=hdris";
/// Poly Haven per-asset files manifest base URL.
pub const FILES_BASE_URL: &str = "https://api.polyhaven.com/files";
/// Source label for Poly Haven items.
pub const POLYHAVEN_SOURCE: &str = "Poly Haven";
/// Whitelisted CC0-1.0 license tag.
pub const POLYHAVEN_LICENSE: &str = "CC0-1.0";
/// Mandatory UI attribution text required by Poly Haven API policy.
pub const POLYHAVEN_CREDIT: &str = "Powered by Poly Haven";
/// Mandatory descriptive User-Agent required by Poly Haven API policy.
pub const USER_AGENT: &str = "Rastra/2.1 (+https://github.com/azixxxxx/rastra)";
/// Maximum accepted byte size for `assets?t=hdris` (~1.2 MiB live; 4 MiB ceiling).
pub const MAX_ASSETS_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum accepted byte size for `files/{asset_id}` (`2 MiB`).
pub const MAX_FILES_BYTES: u64 = 2 * 1024 * 1024;
/// Default in-memory TTL for cached asset index and file manifests (`6h`).
pub const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
/// Default number of Poly Haven locations resolved per page.
pub const DEFAULT_SETS_PER_PAGE: u16 = 6;
/// Default rectilinear backplate shots emitted per location on browse pages.
pub const DEFAULT_SHOTS_PER_SET: usize = 2;

const MAX_CACHED_FILE_MANIFESTS: usize = 128;

/// Metadata for one Poly Haven HDRI set that includes rectilinear backplates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolyHavenAsset {
    /// Asset slug id (for example `aarfontein_dirt_road`).
    pub id: String,
    /// Human-readable location name.
    pub name: String,
    /// Poly Haven categories (`nature`, `outdoor`, `skies`, `urban`, etc.).
    pub categories: Vec<String>,
    /// Asset tags.
    pub tags: Vec<String>,
    /// Author names credited for the set.
    pub authors: Vec<String>,
    /// Download counter used for deterministic popularity ordering.
    pub download_count: u64,
    /// Verified HTTPS thumbnail URL on Poly Haven CDN (empty when absent).
    pub thumbnail_url: String,
}

/// One rectilinear `jpg_pretty` backplate image extracted from `files/{asset_id}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolyHavenBackplate {
    /// Shot identifier inside `backplates` (for example `10` or `01`).
    pub shot_id: String,
    /// Verified HTTPS download URL on `dl.polyhaven.org` / `cdn.polyhaven.org` / `cdn.polyhaven.com`.
    pub url: String,
    /// Reported JPEG size in bytes when present.
    pub size_bytes: Option<u64>,
    /// Reported MD5 checksum when present.
    pub md5: Option<String>,
}

/// Validate a Poly Haven asset id before interpolating it into a URL path.
pub fn validate_asset_id(asset_id: &str) -> Result<(), CatalogError> {
    if asset_id.is_empty()
        || asset_id.len() > 96
        || !asset_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(CatalogError::Invalid(format!(
            "Poly Haven: invalid asset id '{asset_id}'"
        )));
    }
    Ok(())
}

/// Build the verified HTTPS `files/{asset_id}` endpoint URL.
pub fn files_url(asset_id: &str) -> Result<String, CatalogError> {
    validate_asset_id(asset_id)?;
    let url = format!("{FILES_BASE_URL}/{asset_id}");
    if !is_allowed_host(&url, &POLYHAVEN_API_HOSTS) {
        return Err(CatalogError::Url(
            "Poly Haven: files URL rejected by host allowlist".into(),
        ));
    }
    Ok(url)
}

/// Parse `GET https://api.polyhaven.com/assets?t=hdris` JSON, keeping ONLY assets that include
/// rectilinear `backplates`. Results are sorted deterministically by `download_count` descending,
/// then `id` ascending.
pub fn parse_backplate_assets(body: &[u8]) -> Result<Vec<PolyHavenAsset>, CatalogError> {
    if body.len() as u64 > MAX_ASSETS_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_ASSETS_BYTES,
            got: body.len() as u64,
        });
    }
    let root = json::parse_with_limits(body, MAX_ASSETS_BYTES as usize, json::MAX_DEPTH)?;
    let entries = root
        .as_object()
        .ok_or_else(|| CatalogError::Invalid("Poly Haven assets payload must be a JSON object".into()))?;

    let mut out = Vec::new();
    for (asset_id, meta) in entries {
        if validate_asset_id(asset_id).is_err() {
            continue;
        }
        let has_backplates = meta.get("backplates").and_then(Value::as_bool) == Some(true)
            || meta
                .get("attributes")
                .and_then(|a| a.get("backplates"))
                .and_then(Value::as_bool)
                == Some(true);
        if !has_backplates {
            continue;
        }

        let name = meta
            .str_field("name")
            .map(strip_html)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_utf8(&s, 140))
            .unwrap_or_else(|| asset_id.replace(['_', '-'], " "));

        let categories = extract_string_array(meta.get("categories"), 24);
        let tags = extract_string_array(meta.get("tags"), 32);
        let authors = meta
            .get("authors")
            .and_then(Value::as_object)
            .map(|pairs| {
                pairs
                    .iter()
                    .take(8)
                    .map(|(author, _)| truncate_utf8(&strip_html(author), 80))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let download_count = meta
            .get("download_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let thumbnail_url = meta
            .str_field("thumbnail_url")
            .filter(|u| is_polyhaven_asset_url(u))
            .unwrap_or("")
            .to_string();

        out.push(PolyHavenAsset {
            id: asset_id.clone(),
            name,
            categories,
            tags,
            authors,
            download_count,
            thumbnail_url,
        });
    }

    out.sort_by(|a, b| {
        b.download_count
            .cmp(&a.download_count)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Parse `GET https://api.polyhaven.com/files/{asset_id}` JSON and extract ONLY rectilinear
/// `backplates/<shot>/jpg_pretty` downloads. Never falls back to 360-degree equirectangular HDRIs.
pub fn parse_backplate_files(
    asset_id: &str,
    body: &[u8],
) -> Result<Vec<PolyHavenBackplate>, CatalogError> {
    validate_asset_id(asset_id)?;
    if body.len() as u64 > MAX_FILES_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_FILES_BYTES,
            got: body.len() as u64,
        });
    }
    let root = json::parse_with_limits(body, MAX_FILES_BYTES as usize, json::MAX_DEPTH)?;
    let Some(backplates) = root.get("backplates").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for (shot_id, shot_val) in backplates {
        if shot_id.is_empty()
            || shot_id.len() > 64
            || !shot_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            || shot_id.contains("..")
        {
            continue;
        }
        let Some(pretty) = shot_val.get("jpg_pretty") else {
            continue;
        };
        let Some(url) = pretty.str_field("url").filter(|u| is_polyhaven_asset_url(u)) else {
            continue;
        };
        let size_bytes = pretty.get("size").and_then(Value::as_u64);
        if let Some(size) = size_bytes {
            if size > IMAGE_MAX_BYTES {
                continue;
            }
        }
        let md5 = pretty
            .str_field("md5")
            .filter(|m| m.len() == 32 && m.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|m| m.to_ascii_lowercase());

        out.push(PolyHavenBackplate {
            shot_id: shot_id.clone(),
            url: url.to_string(),
            size_bytes,
            md5,
        });
    }

    out.sort_by(|a, b| match (a.shot_id.parse::<u64>(), b.shot_id.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb).then_with(|| a.shot_id.cmp(&b.shot_id)),
        _ => a.shot_id.cmp(&b.shot_id),
    });
    Ok(out)
}

/// Filter Poly Haven backplate assets by whitespace-separated case-insensitive query tokens.
pub fn filter_assets<'a>(assets: &'a [PolyHavenAsset], query: &str) -> Vec<&'a PolyHavenAsset> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if terms.is_empty() {
        return assets.iter().collect();
    }
    assets
        .iter()
        .filter(|asset| {
            let id_l = asset.id.to_ascii_lowercase();
            let name_l = asset.name.to_ascii_lowercase();
            terms.iter().all(|term| {
                id_l.contains(term)
                    || name_l.contains(term)
                    || asset
                        .categories
                        .iter()
                        .any(|c| c.to_ascii_lowercase().contains(term))
                    || asset.tags.iter().any(|t| t.to_ascii_lowercase().contains(term))
            })
        })
        .collect()
}

/// Convert one Poly Haven asset + rectilinear backplate shot into a built-in `CC0-1.0` [`ByokItem`].
pub fn to_byok_item(asset: &PolyHavenAsset, shot: &PolyHavenBackplate) -> ByokItem {
    let thumb_url = if !asset.thumbnail_url.is_empty() && is_polyhaven_asset_url(&asset.thumbnail_url) {
        asset.thumbnail_url.clone()
    } else {
        shot.url.clone()
    };
    let attribution = if asset.authors.is_empty() {
        format!("{POLYHAVEN_CREDIT} ({POLYHAVEN_LICENSE})")
    } else {
        format!(
            "{} — {POLYHAVEN_CREDIT} ({POLYHAVEN_LICENSE})",
            asset.authors.join(", ")
        )
    };
    ByokItem {
        rating: crate::ContentRating::Sfw,
        id: format!("polyhaven-{}-bp-{}", slugify(&asset.id), slugify(&shot.shot_id)),
        title: truncate_utf8(&format!("{} (Backplate {})", asset.name, shot.shot_id), 160),
        master_url: shot.url.clone(),
        thumb_url,
        // Exact pixel dimensions of individual backplates are decoded on download (typically 6K-8K).
        width: 0,
        height: 0,
        source: POLYHAVEN_SOURCE.to_string(),
        page_url: format!("https://polyhaven.com/a/{}", asset.id),
        license: POLYHAVEN_LICENSE.to_string(),
        attribution,
        origin: Origin::Builtin,
    }
}

struct CachedFiles {
    fetched_at: Instant,
    shots: Vec<PolyHavenBackplate>,
}

/// Caching-friendly Poly Haven API client for rectilinear `CC0-1.0` backplate discovery.
#[derive(Default)]
pub struct PolyHavenClient {
    cache_ttl: Option<Duration>,
    assets_cache: Option<(Instant, Vec<PolyHavenAsset>)>,
    files_cache: BTreeMap<String, CachedFiles>,
    files_order: VecDeque<String>,
}

impl std::fmt::Debug for PolyHavenClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PolyHavenClient")
            .field("cache_ttl", &self.ttl())
            .field("cached_assets", &self.assets_cache.as_ref().map(|(_, v)| v.len()))
            .field("cached_file_manifests", &self.files_cache.len())
            .finish()
    }
}

impl PolyHavenClient {
    /// Create a new Poly Haven client with the default 6-hour in-memory metadata cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure a custom metadata cache TTL.
    pub fn with_cache_ttl(mut self, ttl: Duration) -> Self {
        self.cache_ttl = Some(ttl);
        self
    }

    fn ttl(&self) -> Duration {
        self.cache_ttl.unwrap_or(DEFAULT_CACHE_TTL)
    }

    /// Clear cached index and file manifests.
    pub fn clear_cache(&mut self) {
        self.assets_cache = None;
        self.files_cache.clear();
        self.files_order.clear();
    }

    /// Load (or return cached) list of all Poly Haven assets having rectilinear backplates.
    pub fn list_backplate_assets(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
    ) -> Result<&[PolyHavenAsset], CatalogError> {
        let now = Instant::now();
        let fresh = self
            .assets_cache
            .as_ref()
            .is_some_and(|(ts, _)| now.duration_since(*ts) < self.ttl());
        if !fresh {
            if !is_allowed_host(ASSETS_URL, &POLYHAVEN_API_HOSTS) {
                return Err(CatalogError::Url(
                    "Poly Haven: assets URL rejected by host allowlist".into(),
                ));
            }
            let req = FetchRequest::get(ASSETS_URL, MAX_ASSETS_BYTES)
                .with_header("User-Agent", USER_AGENT)
                .with_header("Accept", "application/json");
            let resp = fetcher.fetch(&req)?;
            if resp.status != 200 {
                return Err(CatalogError::Fetch(format!(
                    "Poly Haven assets: HTTP {}",
                    resp.status
                )));
            }
            let assets = parse_backplate_assets(&resp.body)?;
            self.assets_cache = Some((now, assets));
        }
        Ok(self
            .assets_cache
            .as_ref()
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[]))
    }

    /// Load (or return cached) rectilinear `jpg_pretty` backplate shots for one `asset_id`.
    pub fn list_asset_shots(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        asset_id: &str,
    ) -> Result<Vec<PolyHavenBackplate>, CatalogError> {
        validate_asset_id(asset_id)?;
        let now = Instant::now();
        if let Some(entry) = self.files_cache.get(asset_id) {
            if now.duration_since(entry.fetched_at) < self.ttl() {
                return Ok(entry.shots.clone());
            }
        }
        let url = files_url(asset_id)?;
        let req = FetchRequest::get(&url, MAX_FILES_BYTES)
            .with_header("User-Agent", USER_AGENT)
            .with_header("Accept", "application/json");
        let resp = fetcher.fetch(&req)?;
        if resp.status != 200 {
            return Err(CatalogError::Fetch(format!(
                "Poly Haven files/{asset_id}: HTTP {}",
                resp.status
            )));
        }
        let shots = parse_backplate_files(asset_id, &resp.body)?;
        self.insert_files_cache(asset_id.to_string(), CachedFiles { fetched_at: now, shots: shots.clone() });
        Ok(shots)
    }

    /// Fetch ALL rectilinear `jpg_pretty` backplates for a specific Poly Haven asset.
    pub fn fetch_asset_backplates(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        asset: &PolyHavenAsset,
    ) -> Result<Vec<ByokItem>, CatalogError> {
        let shots = self.list_asset_shots(fetcher, &asset.id)?;
        Ok(shots.iter().map(|shot| to_byok_item(asset, shot)).collect())
    }

    /// Fetch one paginated slice of rectilinear Poly Haven backplates into a unified [`SourcePage`].
    ///
    /// `sets_per_page` controls how many backplate locations are resolved per page (`1..=24`),
    /// and `max_shots_per_set` caps how many shots are emitted from each location (`1..=30`).
    pub fn fetch_page(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        query: &str,
        page: u16,
        sets_per_page: u16,
        max_shots_per_set: usize,
    ) -> Result<SourcePage, CatalogError> {
        let all_assets = self.list_backplate_assets(fetcher)?.to_vec();
        let filtered = filter_assets(&all_assets, query);
        let total = filtered.len() as u64;

        let page_num = page.max(1);
        let per_page = sets_per_page.clamp(1, 24) as usize;
        let shots_cap = max_shots_per_set.clamp(1, 30);
        let start = (page_num as usize).saturating_sub(1).saturating_mul(per_page);
        if start >= filtered.len() {
            return Ok(SourcePage {
                source: ExtraSourceKind::PolyHaven,
                items: Vec::new(),
                page: page_num,
                has_more: false,
                total: Some(total),
            });
        }
        let end = start.saturating_add(per_page).min(filtered.len());
        let has_more = end < filtered.len();
        let selected: Vec<PolyHavenAsset> = filtered[start..end].iter().map(|a| (*a).clone()).collect();

        let mut items = Vec::new();
        let mut last_err: Option<CatalogError> = None;
        let mut succeeded = 0usize;
        for asset in &selected {
            match self.list_asset_shots(fetcher, &asset.id) {
                Ok(shots) => {
                    succeeded += 1;
                    for shot in shots.iter().take(shots_cap) {
                        items.push(to_byok_item(asset, shot));
                    }
                }
                Err(err) => last_err = Some(err),
            }
        }
        if succeeded == 0 {
            return Err(last_err.unwrap_or_else(|| {
                CatalogError::Fetch("Poly Haven: no asset manifests fetched".into())
            }));
        }

        Ok(SourcePage {
            source: ExtraSourceKind::PolyHaven,
            items,
            page: page_num,
            has_more,
            total: Some(total),
        })
    }

    fn insert_files_cache(&mut self, key: String, value: CachedFiles) {
        if !self.files_cache.contains_key(&key) {
            self.files_order.push_back(key.clone());
        }
        self.files_cache.insert(key, value);
        while self.files_cache.len() > MAX_CACHED_FILE_MANIFESTS {
            if let Some(oldest) = self.files_order.pop_front() {
                self.files_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }
}

fn extract_string_array(value: Option<&Value>, cap: usize) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(cap)
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| truncate_utf8(s, 64))
                .collect()
        })
        .unwrap_or_default()
}
