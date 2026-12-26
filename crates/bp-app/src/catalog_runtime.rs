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

    // 2. Exe-adjacent portable & dev build directories (walk up to 6 ancestors to cover Cargo
    //    deep build paths such as `target/debug/build/bp-app/<hash>/out/...` -> repo `catalog/v2`).
    if let Ok(exe) = std::env::current_exe() {
        push_exe_ancestor_catalog_v2_dirs(&exe, &mut dirs);
    }

    // 3. Working directory fallback (`./catalog/v2`).
    dirs.push(PathBuf::from("catalog").join("v2"));
    dirs
}

pub(crate) fn push_exe_ancestor_catalog_v2_dirs(exe: &Path, dirs: &mut Vec<PathBuf>) {
    if let Some(mut dir) = exe.parent() {
        for _ in 0..=6 {
            dirs.push(dir.join("catalog").join("v2"));
            let Some(parent) = dir.parent() else {
                break;
            };
            dir = parent;
        }
    }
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
    //    If corrupt or unreadable, log a warning and fall through to network fallback.
    if let Some(dir) = local_v2_dir {
        let local_path = dir.join(&shard.file);
        if local_path.is_file() {
            match read_file_capped(&local_path, MAX_DETAILS_LZ4_BYTES) {
                Ok(bytes) => match decode_details(shard, &bytes) {
                    Ok(decoded) => {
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
                                format!(
                                    "details index {detail_index} out of range for shard {shard_id}"
                                )
                            });
                        shard_cache.insert(shard_id, arc);
                        return out;
                    }
                    Err(e) => {
                        eprintln!(
                            "rastra: corrupt local details shard {} ({e}); falling back to network",
                            local_path.display()
                        );
                    }
                },
                Err(e) => {
                    eprintln!(
                        "rastra: failed to read local details shard {} ({e}); falling back to network",
                        local_path.display()
                    );
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use bp_catalog::index::index_v2::{
        ShardRef, V2_SCHEMA, compress_lz4, encode_details_raw,
    };
    use bp_catalog::sha256::sha256_hex;
    use bp_host::{
        BP_ERR_IO, BP_ERR_UNSUPPORTED, BpErr, HttpDownloadResult, MonitorInfo, RenderImageFxOpts,
        RunShaderOpts, RunVideoOpts, RunWebOpts,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn exe_ancestor_walk_reaches_six_levels_for_deep_cargo_build_paths() {
        let deep_exe = Path::new("/repo/target/debug/build/bp-app/abcdef123456/out/rastra.exe");
        let mut dirs = Vec::new();
        push_exe_ancestor_catalog_v2_dirs(deep_exe, &mut dirs);
        assert!(
            dirs.contains(&PathBuf::from("/repo/catalog/v2")),
            "expected 6-ancestor walk to reach /repo/catalog/v2, got: {dirs:?}"
        );
    }

    struct ShardFetchHost {
        shard_bytes: Vec<u8>,
        calls: AtomicUsize,
    }

    impl WallpaperHost for ShardFetchHost {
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
            dest_path: &str,
            _: u64,
            _: u32,
            _: Option<&[u8; 32]>,
            _: &[HttpHeader],
        ) -> Result<HttpDownloadResult, BpErr> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            fs::write(dest_path, &self.shard_bytes).map_err(|_| BP_ERR_IO)?;
            Ok(HttpDownloadResult {
                err_code: BP_OK,
                http_status: 200,
                retry_after_sec: 0,
                bytes_written: self.shard_bytes.len() as u64,
                sha256_hex: sha256_hex(&self.shard_bytes),
            })
        }
    }

    #[test]
    fn corrupt_local_details_shard_falls_through_to_network_fallback() {
        let root = std::env::temp_dir().join(format!(
            "rastra_corrupt_shard_fallback_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&root);
        let bucket_root = root.join("v2_meta");
        let local_dir = root.join("local_v2");
        fs::create_dir_all(&local_dir).unwrap();

        let details = V2Details {
            shard_id: 0,
            entries: vec![DetailsEntry {
                master_url: "https://images-assets.nasa.gov/image/test/test~orig.jpg".into(),
                thumb_url: "https://images-assets.nasa.gov/image/test/test~thumb.jpg".into(),
                sha256: "a".repeat(64),
                dhash64: 0x0123_4567_89ab_cdef,
                attribution: "NASA".into(),
                license_url: "https://www.nasa.gov/nasa-brand-center/images-and-media/".into(),
                default_fx: "none".into(),
            }],
        };
        let raw = encode_details_raw(&details).unwrap();
        let compressed = compress_lz4(&raw);
        let manifest = V2Manifest {
            schema: V2_SCHEMA.into(),
            revision: 1,
            generated_at: "2026-12-26T00:00:00Z".into(),
            entry_count: 1,
            index_lz4_sha256: "0".repeat(64),
            index_lz4_bytes: 64,
            index_raw_bytes: 128,
            details_shards: vec![ShardRef {
                shard: 0,
                file: "details-00.lz4".into(),
                sha256: sha256_hex(&compressed),
                lz4_bytes: compressed.len() as u64,
                raw_bytes: raw.len() as u64,
                entry_count: 1,
            }],
            signature: None,
        };

        // Write corrupt bytes to local `details-00.lz4`.
        fs::write(local_dir.join("details-00.lz4"), b"CORRUPT_LOCAL_SHARD").unwrap();

        let host = ShardFetchHost {
            shard_bytes: compressed,
            calls: AtomicUsize::new(0),
        };
        let mut cache = HashMap::new();
        let entry = resolve_v2_detail(
            &bucket_root,
            Some(&local_dir),
            &manifest,
            0,
            0,
            &mut cache,
            Some(&host),
        )
        .expect("corrupt local shard must fall through to network fallback");
        assert_eq!(host.calls.load(Ordering::SeqCst), 1);
        assert_eq!(entry.thumb_url, "https://images-assets.nasa.gov/image/test/test~thumb.jpg");
        let _ = fs::remove_dir_all(&root);
    }
}
