//! Native HTTP transport bridge (`bp-host` ABI v3.1 -> `bp-catalog`), `catalog/v2/`
//! discovery/loading (`load_v2_or_v1`), lazy `details-*.lz4` resolution, and secret-free
//! Wallhaven API key lookup (`ADR-0009`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bp_catalog::cache::{ManifestBucket, unix_now};
use bp_catalog::connectors::wallhaven;
use bp_catalog::index::index_v2::{
    CatalogTier, DetailsEntry, MAX_DETAILS_LZ4_BYTES, MAX_INDEX_LZ4_BYTES_CAP,
    MAX_V2_MANIFEST_BYTES, V2Details, V2Endpoints, V2Manifest, base_url_of, decode_details,
    install_v2, load_details_lazy, load_installed_v2, load_v2_or_v1, shard_bucket_key,
};
use bp_catalog::{
    CatalogError, FetchRequest, FetchResponse, HttpFetcher, Index, builtin_index,
};
use bp_core::binary::{join_path_style, read_file_capped};
use bp_core::config::WallpaperConfig;
use bp_host::{
    BP_CAP_HTTP_STREAM, BP_ERR_INTEGRITY, BP_ERR_INVALID_ARG, BP_ERR_TIMEOUT, BP_ERR_TOO_LARGE,
    BP_OK, HttpHeader, WallpaperHost, has_cap,
};

use crate::commands::AppEnv;

/// `bp_catalog::HttpFetcher` and `wallhaven::Transport` backed by inbox OS TLS 1.3
/// (`NSURLSession` on macOS, `WinHTTP` on Windows 11) via `bp_host_http_download_ex` (ABI v3.1).
///
/// Preserves HTTP status codes (`401`/`429`/etc.) and `Retry-After`, enforces `Redirect NEVER`
/// and `X-API-Key` host pinning to `https://wallhaven.cc`, and never logs secret header values.
pub struct HostHttpFetcher<'a> {
    host: &'a dyn WallpaperHost,
    timeout_ms: u32,
}

impl<'a> HostHttpFetcher<'a> {
    pub fn new(host: &'a dyn WallpaperHost) -> Self {
        Self::with_timeout(host, 30_000)
    }

    pub fn with_timeout(host: &'a dyn WallpaperHost, timeout_ms: u32) -> Self {
        Self {
            host,
            timeout_ms: timeout_ms.max(1_000),
        }
    }

    fn fetch_ex(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        static DL_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = DL_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!(
            "bp_http_fetch_{}_{seq}.bin",
            std::process::id()
        ));
        let tmp_str = tmp.to_string_lossy().into_owned();
        let headers: Vec<HttpHeader> = req
            .headers
            .iter()
            .map(|(name, value)| HttpHeader {
                name: name.clone(),
                value: value.clone(),
            })
            .collect();

        let res = self.host.http_download_ex(
            &req.url,
            &tmp_str,
            req.max_bytes,
            self.timeout_ms,
            None,
            &headers,
        );
        match res {
            Ok(info) => {
                let retry_after = (info.retry_after_sec > 0)
                    .then(|| Duration::from_secs(u64::from(info.retry_after_sec)));
                let status = if info.http_status == 0 && info.err_code == BP_OK {
                    200
                } else {
                    info.http_status
                };
                if status == 200 && info.err_code == BP_OK {
                    let body = read_file_capped(&tmp, req.max_bytes).map_err(CatalogError::Io);
                    cleanup_temp_file(&tmp);
                    Ok((
                        FetchResponse {
                            status: 200,
                            body: body?,
                            final_url: req.url.clone(),
                        },
                        retry_after,
                    ))
                } else {
                    cleanup_temp_file(&tmp);
                    Ok((
                        FetchResponse {
                            status,
                            body: Vec::new(),
                            final_url: req.url.clone(),
                        },
                        retry_after,
                    ))
                }
            }
            Err(code) => {
                cleanup_temp_file(&tmp);
                match code {
                    BP_ERR_TOO_LARGE => Err(CatalogError::SizeCap {
                        cap: req.max_bytes,
                        got: req.max_bytes.saturating_add(1),
                    }),
                    BP_ERR_TIMEOUT => Err(CatalogError::Fetch(format!("timeout: {}", req.url))),
                    BP_ERR_INTEGRITY => Err(CatalogError::Fetch(format!(
                        "integrity check failed: {}",
                        req.url
                    ))),
                    BP_ERR_INVALID_ARG => Err(CatalogError::Invalid(format!(
                        "host HTTP rejected request policy: {}",
                        req.url
                    ))),
                    other => Err(CatalogError::Fetch(format!(
                        "host HTTP error ({other}): {}",
                        req.url
                    ))),
                }
            }
        }
    }
}

fn cleanup_temp_file(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!(
            "rastra: failed to clean temporary HTTP buffer {}: {e}",
            path.display()
        );
    }
}

impl HttpFetcher for HostHttpFetcher<'_> {
    fn fetch(&mut self, req: &FetchRequest) -> Result<FetchResponse, CatalogError> {
        self.fetch_ex(req).map(|(resp, _)| resp)
    }
}

impl wallhaven::Transport for HostHttpFetcher<'_> {
    fn get(
        &mut self,
        request: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        self.fetch_ex(request)
    }
}

/// Read optional user Wallhaven API key from `RASTRA_WALLHAVEN_API_KEY`, config, or
/// `<config_dir>/wallhaven.key`. Never logged or placed into URLs.
pub fn resolve_wallhaven_api_key(cfg: &WallpaperConfig, env: &AppEnv) -> Option<String> {
    if let Ok(raw) = std::env::var("RASTRA_WALLHAVEN_API_KEY") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(k) = cfg.wallhaven_api_key.as_opt_str() {
        return Some(k.to_string());
    }
    let cfg_path = PathBuf::from(env.config_path());
    if let Some(parent) = cfg_path.parent() {
        let key_file = parent.join("wallhaven.key");
        if key_file.is_file()
            && let Ok(bytes) = read_file_capped(&key_file, 256)
            && let Ok(text) = String::from_utf8(bytes)
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Ordered candidate directories for an external `catalog/v2/` installation (never embedded via
/// `include_bytes!`). Setting `RASTRA_CATALOG_V2_DIR=none` disables local discovery for testing.
pub fn catalog_v2_search_dirs(env: &AppEnv) -> Vec<PathBuf> {
    if let Ok(override_dir) = std::env::var("RASTRA_CATALOG_V2_DIR") {
        let trimmed = override_dir.trim();
        if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("disabled") {
            return Vec::new();
        }
        if !trimmed.is_empty() {
            return vec![PathBuf::from(trimmed)];
        }
    }

    let mut dirs = Vec::new();
    // 1. User data directory (`~/.local/share/rastra/catalog/v2` / `%LOCALAPPDATA%\Rastra\catalog\v2`).
    if env.os_tag == 2 {
        if !env.local_appdata.is_empty() {
            dirs.push(PathBuf::from(join_path_style(
                &env.local_appdata,
                "Rastra/catalog/v2",
            )));
        } else if !env.home.is_empty() {
            dirs.push(PathBuf::from(join_path_style(
                &env.home,
                "AppData/Local/Rastra/catalog/v2",
            )));
        }
    } else if !env.home.is_empty() {
        dirs.push(PathBuf::from(join_path_style(
            &env.home,
            ".local/share/rastra/catalog/v2",
        )));
        if env.os_tag == 1 {
            dirs.push(PathBuf::from(join_path_style(
                &env.home,
                "Library/Application Support/Rastra/catalog/v2",
            )));
        }
    }

    // 2. Exe-adjacent portable & dev build directories (`target/release/rastra` and
    //    `target/debug/deps/<test>` -> repo `catalog/v2`).
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        dirs.push(exe_dir.join("catalog").join("v2"));
        if let Some(p1) = exe_dir.parent() {
            dirs.push(p1.join("catalog").join("v2"));
            if let Some(p2) = p1.parent() {
                dirs.push(p2.join("catalog").join("v2"));
                if let Some(p3) = p2.parent() {
                    dirs.push(p3.join("catalog").join("v2"));
                }
            }
        }
    }

    // 3. Working directory fallback (`./catalog/v2`).
    dirs.push(PathBuf::from("catalog").join("v2"));
    dirs
}

/// Active two-tier catalog (`V2` 5k–10k external pack or built-in `V1` 60-item offline fallback).
pub struct LoadedCatalog {
    pub tier: CatalogTier,
    pub local_v2_dir: Option<PathBuf>,
    pub bucket_root: PathBuf,
}

impl LoadedCatalog {
    pub fn tier_name(&self) -> &'static str {
        match self.tier {
            CatalogTier::V2(_) => "v2",
            CatalogTier::V1(_) => "v1",
        }
    }

    pub fn entry_count(&self) -> usize {
        match &self.tier {
            CatalogTier::V2(v2) => v2.index.len(),
            CatalogTier::V1(v1) => v1.entries.len(),
        }
    }
}

/// Load `rastra.catalog.v2` via `load_v2_or_v1` (installing any discovered local `catalog/v2/`
/// pack into the bounded `ManifestBucket` when newer), or fall back cleanly to built-in `v1`.
pub fn load_catalog(env: &AppEnv) -> LoadedCatalog {
    let offline_v1 = builtin_index().unwrap_or_else(|e| {
        eprintln!("rastra: failed to load built-in v1 catalog fallback: {e}");
        Index {
            schema: bp_catalog::INDEX_SCHEMA.to_string(),
            revision: 0,
            generated_at: String::new(),
            signature: None,
            entries: Vec::new(),
        }
    });

    let bucket_root = PathBuf::from(env.catalog_cache_dir()).join("v2_meta");
    let now = unix_now();
    let mut local_v2_dir: Option<PathBuf> = None;

    let mut bucket = match ManifestBucket::open(&bucket_root) {
        Ok(b) => b,
        Err(e) => {
            eprintln!(
                "rastra: failed to open catalog v2 metadata bucket ({}): {e}",
                bucket_root.display()
            );
            return LoadedCatalog {
                tier: CatalogTier::V1(offline_v1),
                local_v2_dir: None,
                bucket_root,
            };
        }
    };

    let installed_rev = load_installed_v2(&mut bucket, now)
        .map(|l| l.manifest.revision)
        .unwrap_or(0);

    for dir in catalog_v2_search_dirs(env) {
        let m_path = dir.join("manifest.json");
        let i_path = dir.join("index.lz4");
        if !m_path.is_file() || !i_path.is_file() {
            continue;
        }
        let Ok(m_bytes) = read_file_capped(&m_path, MAX_V2_MANIFEST_BYTES) else {
            continue;
        };
        let Ok(manifest) = V2Manifest::parse(&m_bytes) else {
            continue;
        };
        if manifest.verify(None).is_err() {
            continue;
        }
        if manifest.revision > installed_rev {
            let Ok(i_bytes) = read_file_capped(&i_path, MAX_INDEX_LZ4_BYTES_CAP) else {
                continue;
            };
            if let Err(e) = install_v2(&mut bucket, &m_bytes, &i_bytes, now) {
                eprintln!(
                    "rastra: skipped invalid local catalog/v2 at {}: {e}",
                    dir.display()
                );
                continue;
            }
        }
        local_v2_dir = Some(dir);
        break;
    }

    let tier = load_v2_or_v1(&mut bucket, now, &offline_v1);
    LoadedCatalog {
        tier,
        local_v2_dir,
        bucket_root,
    }
}

/// Lazily decode and cache one `details-XX.lz4` shard (`in-memory -> bucket -> local dir -> HTTPS`),
/// returning the verified [`DetailsEntry`] for `(shard_id, detail_index)`.
#[allow(clippy::too_many_arguments)]
pub fn resolve_v2_detail(
    bucket_root: &Path,
    local_v2_dir: Option<&Path>,
    manifest: &V2Manifest,
    shard_id: u16,
    detail_index: u16,
    shard_cache: &mut HashMap<u16, Arc<V2Details>>,
    host: Option<&dyn WallpaperHost>,
) -> Result<DetailsEntry, String> {
    if let Some(details) = shard_cache.get(&shard_id) {
        return details
            .entries
            .get(detail_index as usize)
            .cloned()
            .ok_or_else(|| {
                format!("details index {detail_index} out of range for shard {shard_id}")
            });
    }

    let shard = manifest
        .shard(shard_id)
        .ok_or_else(|| format!("unknown catalog v2 shard {shard_id}"))?;
    let now = unix_now();
    let key = shard_bucket_key(shard);
    let mut bucket = ManifestBucket::open(bucket_root).ok();

    // 1. Check cached shard in ManifestBucket.
    if let Some(b) = bucket.as_mut()
        && let Ok(Some(cached)) = b.get(&key, now)
    {
        match decode_details(shard, &cached) {
            Ok(decoded) => {
                let arc = Arc::new(decoded);
                let out = arc
                    .entries
                    .get(detail_index as usize)
                    .cloned()
                    .ok_or_else(|| {
                        format!("details index {detail_index} out of range for shard {shard_id}")
                    });
                shard_cache.insert(shard_id, arc);
                return out;
            }
            Err(_) => {
                if let Err(e) = b.remove(&key) {
                    eprintln!(
                        "rastra: failed to evict corrupt cached shard {}: {e}",
                        shard.file
                    );
                }
            }
        }
    }

    // 2. Check local/installed `catalog/v2/details-XX.lz4` (offline zero-network path).
    if let Some(dir) = local_v2_dir {
        let local_path = dir.join(&shard.file);
        if local_path.is_file() {
            let bytes = read_file_capped(&local_path, MAX_DETAILS_LZ4_BYTES)
                .map_err(|e| format!("read {}: {e}", local_path.display()))?;
            let decoded =
                decode_details(shard, &bytes).map_err(|e| format!("decode {}: {e}", shard.file))?;
            if let Some(b) = bucket.as_mut()
                && let Err(e) = b.put(&key, &bytes, now)
            {
                eprintln!("rastra: failed to cache details shard {}: {e}", shard.file);
            }
            let arc = Arc::new(decoded);
            let out = arc
                .entries
                .get(detail_index as usize)
                .cloned()
                .ok_or_else(|| {
                    format!("details index {detail_index} out of range for shard {shard_id}")
                });
            shard_cache.insert(shard_id, arc);
            return out;
        }
    }

    // 3. Lazy network fetch via `load_details_lazy` over native `HostHttpFetcher` (ABI v3.1).
    let Some(h) = host else {
        return Err(format!(
            "details shard {} unavailable offline",
            shard.file
        ));
    };
    if !has_cap(h.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    let Some(b) = bucket.as_mut() else {
        return Err("catalog v2 metadata bucket unavailable".to_string());
    };
    let endpoints = V2Endpoints::default();
    let manifest_url = endpoints
        .r2
        .as_deref()
        .unwrap_or(endpoints.github_raw.as_str());
    let base_url = base_url_of(manifest_url)
        .ok_or_else(|| format!("invalid catalog v2 base URL: {manifest_url}"))?;
    let mut fetcher = HostHttpFetcher::new(h);
    let decoded = load_details_lazy(b, &mut fetcher, manifest, shard_id, &base_url, now)
        .map_err(|e| format!("lazy details fetch {}: {e}", shard.file))?;
    let arc = Arc::new(decoded);
    let out = arc
        .entries
        .get(detail_index as usize)
        .cloned()
        .ok_or_else(|| format!("details index {detail_index} out of range for shard {shard_id}"));
    shard_cache.insert(shard_id, arc);
    out
}

/// Pack a `[u8; 3]` RGB triple into `0x00RRGGBB`.
pub fn v2_entry_color_u32(rgb: [u8; 3]) -> u32 {
    (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2])
}

/// Curated verified concept tags for built-in WGSL shaders (never derived from raw unverified strings).
pub fn builtin_shader_tags(id: &str) -> Vec<String> {
    let tags: &[&str] = match id {
        "aurora" => &["aurora borealis", "sky", "night"],
        "monolith_shaft" => &["brutalism", "concrete", "architecture"],
        "limestone_silk_wave" => &["minimalism", "texture", "wave"],
        "alpine_mist" => &["alps", "mountain", "fog"],
        "blueprint_flow" => &["architecture", "geometry", "abstract"],
        "celadon_dew" => &["minimalism", "glass", "nature"],
        "liquid_metal" => &["abstract", "minimalism", "reflection"],
        "bauhaus_grid" => &["geometry", "minimalism", "abstract"],
        "concrete_rain" => &["concrete", "rain", "brutalism"],
        "orbital_horizon" => &["space", "earth", "planet"],
        "dusk_dunes" => &["desert", "dunes", "dusk"],
        "obsidian_ripple" => &["water", "wave", "abstract"],
        "glass_prism" => &["glass", "rainbow", "abstract"],
        "nordic_fjord" => &["water", "mountain", "fog"],
        "solar_corona" => &["sun", "space", "fire"],
        "terrazzo_drift" => &["texture", "pattern", "minimalism"],
        _ => &["abstract", "minimalism"],
    };
    tags.iter().map(|t| (*t).to_string()).collect()
}
