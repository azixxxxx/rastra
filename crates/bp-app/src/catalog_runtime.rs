//! Native HTTP transport bridge (`bp-host` ABI v3.1 -> `bp-catalog`), `catalog/v2/`
//! discovery/loading (`load_v2_or_v1`), lazy `details-*.lz4` resolution, and secret-free
//! Wallhaven API key lookup (`ADR-0009`, `ADR-0010 D6`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[cfg(windows)]
const WIN_FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const WIN_FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// True when `meta` is a Windows reparse point (symlink, junction, mount point, etc.).
#[cfg(windows)]
pub(crate) fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & WIN_FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// True when `meta` is a symlink or Windows reparse point.
pub(crate) fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || is_reparse_point(meta)
}

/// True when `meta` is a regular file and neither a symlink nor a Windows reparse point.
pub(crate) fn is_regular_meta(meta: &fs::Metadata) -> bool {
    meta.file_type().is_file() && !is_symlink_or_reparse(meta)
}

/// True when `path` exists as a regular file without following symlinks or Windows reparse points.
pub(crate) fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| is_regular_meta(&m))
        .unwrap_or(false)
}

/// Validate a managed directory is a real directory (not a symlink or Windows reparse point),
/// creating it if missing.
pub(crate) fn ensure_safe_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_symlink_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "managed directory {} must be a real directory (not symlink/reparse point)",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)
                .map_err(|err| format!("create directory {} failed: {err}", path.display()))?;
            let meta = fs::symlink_metadata(path)
                .map_err(|err| format!("stat directory {} failed: {err}", path.display()))?;
            if is_symlink_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "managed directory {} must be a real directory (not symlink/reparse point)",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(e) => Err(format!("stat directory {} failed: {e}", path.display())),
    }
}

/// True if `err` is a transient Windows sharing/lock/access/exists error that may clear on retry
/// (`ERROR_ACCESS_DENIED = 5`, `ERROR_SHARING_VIOLATION = 32`, `ERROR_LOCK_VIOLATION = 33`,
/// `ERROR_ALREADY_EXISTS = 183`).
#[cfg(windows)]
pub(crate) fn is_win_transient_fs_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || err.kind() == std::io::ErrorKind::AlreadyExists
        || matches!(err.raw_os_error(), Some(5 | 32 | 33 | 183))
}

/// Retry `fs::remove_file` on transient Windows sharing/lock errors; `NotFound` is `Ok(())`.
pub(crate) fn remove_file_retry(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut cleared_readonly = false;
        for attempt in 0..6u64 {
            match fs::remove_file(path) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) if is_win_transient_fs_err(&e) && attempt < 5 => {
                    if !cleared_readonly
                        && let Ok(meta) = fs::symlink_metadata(path)
                        && is_regular_meta(&meta)
                        && meta.permissions().readonly()
                    {
                        let mut perms = meta.permissions();
                        // Windows-only: clears FILE_ATTRIBUTE_READONLY on a regular non-reparse file.
                        #[allow(clippy::permissions_set_readonly_false)]
                        perms.set_readonly(false);
                        if let Err(pe) = fs::set_permissions(path, perms) {
                            eprintln!(
                                "rastra: failed to clear readonly bit before remove on {}: {pe}",
                                path.display()
                            );
                        }
                        cleared_readonly = true;
                    }
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("remove_file_retry returns on Ok or final Err")
    }
    #[cfg(not(windows))]
    {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Atomic same-directory rename replacing `dest`, refusing to replace symlink/reparse targets
/// (re-checked before every retry attempt) and retrying transient Windows sharing/lock/access
/// errors with bounded backoff.
pub(crate) fn rename_replace_retry(src: &Path, dest: &Path) -> std::io::Result<()> {
    let check_dest_not_reparse = || -> std::io::Result<()> {
        if let Ok(meta) = fs::symlink_metadata(dest)
            && is_symlink_or_reparse(&meta)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("refusing to replace symlink/reparse target {}", dest.display()),
            ));
        }
        Ok(())
    };
    #[cfg(windows)]
    {
        let mut cleared_readonly = false;
        for attempt in 0..8u64 {
            check_dest_not_reparse()?;
            match fs::rename(src, dest) {
                Ok(()) => return Ok(()),
                Err(e) if is_win_transient_fs_err(&e) && attempt < 7 => {
                    if !cleared_readonly
                        && let Ok(meta) = fs::symlink_metadata(dest)
                        && is_regular_meta(&meta)
                        && meta.permissions().readonly()
                    {
                        let mut perms = meta.permissions();
                        // Windows-only: clears FILE_ATTRIBUTE_READONLY on a regular non-reparse file.
                        #[allow(clippy::permissions_set_readonly_false)]
                        perms.set_readonly(false);
                        if let Err(pe) = fs::set_permissions(dest, perms) {
                            eprintln!(
                                "rastra: failed to clear readonly bit on {}: {pe}",
                                dest.display()
                            );
                        }
                        cleared_readonly = true;
                    }
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("rename_replace_retry returns on Ok or final Err")
    }
    #[cfg(not(windows))]
    {
        check_dest_not_reparse()?;
        fs::rename(src, dest)
    }
}

/// Publish `staged` to `dest` strictly WITHOUT overwriting an existing `dest`.
/// Retries `hard_link` on transient Windows sharing/access errors; if hard links are unsupported
/// by the filesystem (e.g. FAT32/exFAT), falls back to atomic `create_new(true)` copy.
fn publish_no_overwrite(staged: &Path, dest: &Path) -> Result<(), CatalogError> {
    #[cfg(windows)]
    let link_res = {
        let mut last = Err(io::Error::other("unreachable"));
        for attempt in 0..6u64 {
            match fs::hard_link(staged, dest) {
                Ok(()) => {
                    last = Ok(());
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    last = Err(e);
                    break;
                }
                Err(e)
                    if (e.kind() == io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(5 | 32 | 33)))
                        && attempt < 5 =>
                {
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
                Err(e) => {
                    last = Err(e);
                    break;
                }
            }
        }
        last
    };
    #[cfg(not(windows))]
    let link_res = fs::hard_link(staged, dest);

    match link_res {
        Ok(()) => {
            cleanup_temp_file(staged);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            cleanup_temp_file(staged);
            Err(CatalogError::Io(format!(
                "refusing to overwrite existing destination file {}",
                dest.display()
            )))
        }
        Err(_) => {
            // Filesystem without hard-link support (e.g. FAT32/exFAT): use atomic `create_new(true)`
            // so a concurrently created `dest` is NEVER overwritten.
            let copy_res = (|| -> io::Result<()> {
                let mut reader = fs::File::open(staged)?;
                let mut writer = OpenOptions::new().write(true).create_new(true).open(dest)?;
                io::copy(&mut reader, &mut writer)?;
                writer.sync_all()?;
                Ok(())
            })();
            cleanup_temp_file(staged);
            match copy_res {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(CatalogError::Io(
                    format!(
                        "refusing to overwrite existing destination file {}",
                        dest.display()
                    ),
                )),
                Err(e) => Err(CatalogError::Io(format!(
                    "commit downloaded file {}: {e}",
                    dest.display()
                ))),
            }
        }
    }
}

use bp_catalog::cache::{ManifestBucket, unix_now};
use bp_catalog::connectors::{alphacoders, wallhaven};
use bp_catalog::index::index_v2::{
    CatalogTier, DetailsEntry, MAX_DETAILS_LZ4_BYTES, MAX_INDEX_LZ4_BYTES_CAP,
    MAX_V2_MANIFEST_BYTES, ShardRef, V2Details, V2Endpoints, V2Index, V2Loaded, V2Manifest,
    base_url_of, builtin_v2_index_bytes, builtin_v2_manifest_bytes, builtin_v2_shard_bytes,
    decode_details, decode_index, install_v2, load_installed_v2, load_v2_or_v1, shard_bucket_key,
};
use bp_catalog::url::{is_catalog_asset_url, parse_https};
use bp_catalog::{
    CatalogError, FetchFileResponse, FetchRequest, FetchResponse, HttpFetcher, Index,
    builtin_index,
};
use bp_core::binary::{join_path_style, read_file_capped};
use bp_core::config::WallpaperConfig;
use bp_host::{
    BP_CAP_HTTP_STREAM, BP_ERR_CANCELLED, BP_ERR_INTEGRITY, BP_ERR_INVALID_ARG, BP_ERR_TIMEOUT,
    BP_ERR_TOO_LARGE, BP_OK, HttpHeader, WallpaperHost, has_cap,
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
    last_rate_limit_retry_after: Option<Duration>,
}

impl<'a> HostHttpFetcher<'a> {
    pub fn new(host: &'a dyn WallpaperHost) -> Self {
        Self::with_timeout(host, 30_000)
    }

    pub fn with_timeout(host: &'a dyn WallpaperHost, timeout_ms: u32) -> Self {
        Self {
            host,
            timeout_ms: timeout_ms.max(1_000),
            last_rate_limit_retry_after: None,
        }
    }

    /// Returns the most recent `Retry-After` delay observed on an HTTP 429/503 response.
    pub(crate) fn last_rate_limit_retry_after(&self) -> Option<Duration> {
        self.last_rate_limit_retry_after
    }

    fn fetch_ex(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        self.last_rate_limit_retry_after = None;
        static DL_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = DL_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "bp_http_fetch_{}_{seq}_{nanos:x}.bin",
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
        let safe_url = bp_catalog::url::redact_url_for_log(&req.url);
        match res {
            Ok(info) => {
                let retry_after = (info.retry_after_sec > 0)
                    .then(|| Duration::from_secs(u64::from(info.retry_after_sec)));
                let status = if info.http_status == 0 && info.err_code == BP_OK {
                    200
                } else {
                    info.http_status
                };
                if status == 429 || status == 503 {
                    self.last_rate_limit_retry_after = retry_after;
                }
                if info.err_code != BP_OK && (status == 0 || status == 200) {
                    cleanup_temp_file(&tmp);
                    return Err(map_host_http_error(info.err_code, req.max_bytes, &safe_url));
                }
                if status == 200 && info.err_code == BP_OK {
                    let is_regular = fs::symlink_metadata(&tmp)
                        .map(|m| is_regular_meta(&m))
                        .unwrap_or(false);
                    if !is_regular {
                        cleanup_temp_file(&tmp);
                        return Err(CatalogError::Io(format!(
                            "non-regular HTTP buffer at {}",
                            tmp.display()
                        )));
                    }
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
                Err(map_host_http_error(code, req.max_bytes, &safe_url))
            }
        }
    }
}

fn map_host_http_error(code: i32, max_bytes: u64, safe_url: &str) -> CatalogError {
    match code {
        BP_ERR_CANCELLED => CatalogError::Cancelled,
        BP_ERR_TOO_LARGE => CatalogError::SizeCap {
            cap: max_bytes,
            got: max_bytes.saturating_add(1),
        },
        BP_ERR_TIMEOUT => CatalogError::Fetch(format!("timeout: {safe_url}")),
        BP_ERR_INTEGRITY => CatalogError::Fetch(format!("integrity check failed: {safe_url}")),
        BP_ERR_INVALID_ARG => CatalogError::Invalid(format!(
            "host HTTP rejected request policy: {safe_url}"
        )),
        other => CatalogError::Fetch(format!("host HTTP error ({other}): {safe_url}")),
    }
}

fn cleanup_temp_file(path: &Path) {
    if let Err(e) = remove_file_retry(path) {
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

    fn fetch_with_headers(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Vec<(String, String)>), CatalogError> {
        let (resp, retry_after) = self.fetch_ex(req)?;
        let mut headers = Vec::new();
        if let Some(delay) = retry_after {
            headers.push(("Retry-After".to_string(), delay.as_secs().max(1).to_string()));
        }
        Ok((resp, headers))
    }

    fn fetch_to_file(
        &mut self,
        req: &FetchRequest,
        dest: &Path,
    ) -> Result<FetchFileResponse, CatalogError> {
        if fs::symlink_metadata(dest).is_ok() {
            return Err(CatalogError::Io(format!(
                "refusing to overwrite existing destination file {}",
                dest.display()
            )));
        }
        let parent = dest.parent().ok_or_else(|| {
            CatalogError::Io(format!("invalid destination path {}", dest.display()))
        })?;
        ensure_safe_dir(parent).map_err(CatalogError::Io)?;

        static FILE_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download");
        let staged = parent.join(format!(
            ".{name}.{}.{seq}.{nanos:x}.part",
            std::process::id()
        ));
        let staged_str = staged.to_string_lossy().into_owned();
        let headers: Vec<HttpHeader> = req
            .headers
            .iter()
            .map(|(name, value)| HttpHeader {
                name: name.clone(),
                value: value.clone(),
            })
            .collect();
        let safe_url = bp_catalog::url::redact_url_for_log(&req.url);
        match self.host.http_download_ex(
            &req.url,
            &staged_str,
            req.max_bytes,
            self.timeout_ms,
            None,
            &headers,
        ) {
            Ok(info) => {
                let status = if info.http_status == 0 && info.err_code == BP_OK {
                    200
                } else {
                    info.http_status
                };
                if info.err_code != BP_OK && (status == 0 || status == 200) {
                    cleanup_temp_file(&staged);
                    return Err(map_host_http_error(info.err_code, req.max_bytes, &safe_url));
                }
                if status == 200 && info.err_code == BP_OK {
                    let meta = match fs::symlink_metadata(&staged) {
                        Ok(m) if is_regular_meta(&m) => m,
                        Ok(_) => {
                            cleanup_temp_file(&staged);
                            return Err(CatalogError::Io(format!(
                                "non-regular downloaded file {}",
                                staged.display()
                            )));
                        }
                        Err(e) => {
                            cleanup_temp_file(&staged);
                            return Err(CatalogError::Io(format!(
                                "stat downloaded file {}: {e}",
                                staged.display()
                            )));
                        }
                    };
                    if meta.len() > req.max_bytes {
                        cleanup_temp_file(&staged);
                        return Err(CatalogError::SizeCap {
                            cap: req.max_bytes,
                            got: meta.len(),
                        });
                    }
                    publish_no_overwrite(&staged, dest)?;
                    Ok(FetchFileResponse {
                        status: 200,
                        bytes: meta.len(),
                        final_url: req.url.clone(),
                    })
                } else {
                    cleanup_temp_file(&staged);
                    Ok(FetchFileResponse {
                        status,
                        bytes: 0,
                        final_url: req.url.clone(),
                    })
                }
            }
            Err(code) => {
                cleanup_temp_file(&staged);
                Err(map_host_http_error(code, req.max_bytes, &safe_url))
            }
        }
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

impl alphacoders::AlphaCodersTransport for HostHttpFetcher<'_> {
    fn get(
        &mut self,
        request: &FetchRequest,
    ) -> Result<(FetchResponse, alphacoders::RateLimitHeaders), CatalogError> {
        let (resp, raw_headers) = self.fetch_with_headers(request)?;
        Ok((resp, alphacoders::parse_rate_limit_headers(&raw_headers)))
    }
}

/// True when `url` is a valid HTTPS URL on the built-in catalog asset allowlist (`CATALOG_HOSTS`).
pub fn is_allowed_catalog_host(url: &str) -> bool {
    is_catalog_asset_url(url)
}

fn is_safe_shard_filename(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("details-") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".lz4") else {
        return false;
    };
    !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Read optional user Wallhaven API key from `RASTRA_WALLHAVEN_API_KEY`, config, or
/// `<config_dir>/wallhaven.key`. Never logged or placed into URLs.
pub fn resolve_wallhaven_api_key(cfg: &WallpaperConfig, env: &AppEnv) -> Option<String> {
    resolve_secret_key(
        "RASTRA_WALLHAVEN_API_KEY",
        cfg.wallhaven_api_key.as_opt_str(),
        "wallhaven.key",
        env,
    )
}

/// Read optional user Alpha Coders BYOK API key from `RASTRA_ALPHACODERS_API_KEY`, config, or
/// `<config_dir>/alphacoders.key`. Never logged or persisted in catalog metadata (Alpha Coders
/// API v4.0 authenticates via the `auth=` query parameter, which is redacted in all logs/errors).
pub fn resolve_alphacoders_api_key(cfg: &WallpaperConfig, env: &AppEnv) -> Option<String> {
    resolve_secret_key(
        "RASTRA_ALPHACODERS_API_KEY",
        cfg.alphacoders_api_key.as_opt_str(),
        "alphacoders.key",
        env,
    )
}

fn read_secret_file_no_follow(parent: &Path, key_file: &Path) -> Option<String> {
    let parent_meta = fs::symlink_metadata(parent).ok()?;
    if is_symlink_or_reparse(&parent_meta) || !parent_meta.is_dir() {
        eprintln!(
            "rastra: ignoring secret key inside non-regular or symlinked config dir {}",
            parent.display()
        );
        return None;
    }

    let lmeta = fs::symlink_metadata(key_file).ok()?;
    if !is_regular_meta(&lmeta) {
        eprintln!(
            "rastra: ignoring non-regular or symlinked secret key file {}",
            key_file.display()
        );
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = lmeta.permissions().mode();
        if mode & 0o077 != 0 {
            eprintln!(
                "rastra: ignoring world/group-readable {} (mode {:o}); use chmod 600",
                key_file.display(),
                mode & 0o777
            );
            return None;
        }
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open reparse point itself (no-follow) so handle metadata check closes TOCTOU.
        opts.custom_flags(WIN_FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // macOS `<sys/fcntl.h>`: O_NOFOLLOW = 0x0100 (never follow symlinks or hang on symlinked FIFO).
        opts.custom_flags(0x0100);
    }
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "x86")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x2_0000);
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux aarch64 `<asm-generic/fcntl.h>`: O_NOFOLLOW = 0o0100000 = 0x8000 (0x10000 is O_DIRECT).
        opts.custom_flags(0x8000);
    }
    let file = opts.open(key_file).ok()?;
    let fmeta = file.metadata().ok()?;
    if !is_regular_meta(&fmeta) {
        eprintln!(
            "rastra: ignoring non-regular or reparse-point secret key handle {}",
            key_file.display()
        );
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if fmeta.dev() != lmeta.dev() || fmeta.ino() != lmeta.ino() {
            eprintln!(
                "rastra: ignoring secret key file changed between stat and open {}",
                key_file.display()
            );
            return None;
        }
        if fmeta.permissions().mode() & 0o077 != 0 {
            eprintln!(
                "rastra: ignoring world/group-readable {} after open; use chmod 600",
                key_file.display()
            );
            return None;
        }
    }
    if fmeta.len() > 256 {
        eprintln!(
            "rastra: ignoring oversized secret key file {} ({} bytes)",
            key_file.display(),
            fmeta.len()
        );
        return None;
    }
    let mut bytes = Vec::with_capacity(fmeta.len() as usize);
    file.take(257).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 256 {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn resolve_secret_key(
    env_var: &str,
    cfg_value: Option<&str>,
    key_filename: &str,
    env: &AppEnv,
) -> Option<String> {
    if let Ok(raw) = std::env::var(env_var) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(k) = cfg_value.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(k.to_string());
    }
    let cfg_path = PathBuf::from(env.config_path());
    if let Some(parent) = cfg_path.parent() {
        let key_file = parent.join(key_filename);
        return read_secret_file_no_follow(parent, &key_file);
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

    // 2. Exe-adjacent portable directory & macOS .app Contents/Resources/catalog/v2.
    //    Release builds trust ONLY the immediate exe dir and standard bundle Resources;
    //    the 6-ancestor dev walk (Cargo `target/.../out` -> repo `catalog/v2`) is debug-only.
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(debug_assertions)]
        {
            push_release_exe_catalog_v2_dirs(&exe, &mut dirs);
            push_exe_ancestor_catalog_v2_dirs(&exe, &mut dirs);
        }
        #[cfg(not(debug_assertions))]
        push_release_exe_catalog_v2_dirs(&exe, &mut dirs);
    }

    // 3. Working-directory fallback is dev-only (never trusted in release builds).
    #[cfg(debug_assertions)]
    dirs.push(PathBuf::from("catalog").join("v2"));

    let mut seen = HashSet::with_capacity(dirs.len());
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

pub(crate) fn push_release_exe_catalog_v2_dirs(exe: &Path, dirs: &mut Vec<PathBuf>) {
    if let Some(dir) = exe.parent() {
        dirs.push(dir.join("catalog").join("v2"));
        if dir.file_name().and_then(|n| n.to_str()) == Some("MacOS")
            && let Some(contents) = dir.parent()
        {
            dirs.push(contents.join("Resources").join("catalog").join("v2"));
        }
    }
}

#[cfg(any(debug_assertions, test))]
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

/// Active two-tier catalog (`V2` external pack or built-in `V1` offline fallback).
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

// ---- Process-wide shared ManifestBucket registry (eliminates 3-thread meta.json races) ----

type SharedBucket = Arc<Mutex<ManifestBucket>>;

fn bucket_registry() -> &'static Mutex<HashMap<PathBuf, SharedBucket>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, SharedBucket>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn shared_manifest_bucket(root: &Path) -> Result<SharedBucket, CatalogError> {
    ensure_safe_dir(root).map_err(CatalogError::Io)?;
    let key = fs::canonicalize(root).map_err(|e| {
        CatalogError::Io(format!(
            "canonicalize manifest bucket dir {}: {e}",
            root.display()
        ))
    })?;
    {
        let map = bucket_registry()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(bucket) = map.get(&key) {
            return Ok(Arc::clone(bucket));
        }
    }
    // Open outside the global registry lock so slow file I/O never stalls unrelated buckets.
    let bucket = ManifestBucket::open(&key)?;
    let mut map = bucket_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = map.get(&key) {
        return Ok(Arc::clone(existing));
    }
    // Reclaim idle entries whose directories were removed so long sessions/tests never grow unbounded.
    if map.len() >= 32 {
        map.retain(|path, arc| Arc::strong_count(arc) > 1 || path.is_dir());
    }
    let arc: SharedBucket = Arc::new(Mutex::new(bucket));
    map.insert(key, Arc::clone(&arc));
    Ok(arc)
}

fn lock_bucket(bucket: &SharedBucket) -> std::sync::MutexGuard<'_, ManifestBucket> {
    bucket.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---- Shared bounded shard LRU across GUI, ThumbWorker, and ApplyWorker ----

const SHARD_LRU_MAX: usize = 8;

struct ShardLru {
    entries: Vec<(String, Arc<V2Details>)>,
}

fn shard_lru() -> &'static Mutex<ShardLru> {
    static LRU: OnceLock<Mutex<ShardLru>> = OnceLock::new();
    LRU.get_or_init(|| {
        Mutex::new(ShardLru {
            entries: Vec::new(),
        })
    })
}

fn shard_lru_key(shard: &ShardRef) -> String {
    format!("{}:{}", shard.shard, shard.sha256)
}

fn shard_lru_get(key: &str) -> Option<Arc<V2Details>> {
    let mut lru = shard_lru()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(pos) = lru.entries.iter().position(|(k, _)| k == key) {
        let entry = lru.entries.remove(pos);
        let details = Arc::clone(&entry.1);
        lru.entries.push(entry);
        Some(details)
    } else {
        None
    }
}

fn shard_lru_insert(key: String, details: Arc<V2Details>) {
    let mut lru = shard_lru()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    lru.entries.retain(|(k, _)| k != &key);
    lru.entries.push((key, details));
    while lru.entries.len() > SHARD_LRU_MAX {
        lru.entries.remove(0);
    }
}

struct LocalV2Candidate {
    dir: Option<PathBuf>,
    manifest_bytes: Vec<u8>,
    index_bytes: Vec<u8>,
    manifest: V2Manifest,
    index: V2Index,
}

fn load_builtin_v2_candidate() -> Option<LocalV2Candidate> {
    let m_bytes = builtin_v2_manifest_bytes().to_vec();
    let i_bytes = builtin_v2_index_bytes().to_vec();
    let manifest = V2Manifest::parse(&m_bytes).ok()?;
    manifest.verify(None).ok()?;
    let index = decode_index(&manifest, &i_bytes).ok()?;
    Some(LocalV2Candidate {
        dir: None,
        manifest_bytes: m_bytes,
        index_bytes: i_bytes,
        manifest,
        index,
    })
}

fn find_best_local_v2(env: &AppEnv) -> Option<LocalV2Candidate> {
    let mut best: Option<LocalV2Candidate> = load_builtin_v2_candidate();
    for dir in catalog_v2_search_dirs(env) {
        if fs::symlink_metadata(&dir).is_ok_and(|m| is_symlink_or_reparse(&m) || !m.is_dir()) {
            eprintln!(
                "rastra: skipped symlinked/reparse catalog dir {}",
                dir.display()
            );
            continue;
        }
        let m_path = dir.join("manifest.json");
        let i_path = dir.join("index.lz4");
        if !is_regular_file(&m_path) || !is_regular_file(&i_path) {
            continue;
        }
        let m_bytes = match read_file_capped(&m_path, MAX_V2_MANIFEST_BYTES) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("rastra: skipped unreadable catalog manifest {}: {e}", m_path.display());
                continue;
            }
        };
        let manifest = match V2Manifest::parse(&m_bytes) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("rastra: skipped corrupt catalog manifest {}: {e}", m_path.display());
                continue;
            }
        };
        if let Err(e) = manifest.verify(None) {
            eprintln!("rastra: skipped unverified catalog manifest {}: {e}", m_path.display());
            continue;
        }
        let i_bytes = match read_file_capped(&i_path, MAX_INDEX_LZ4_BYTES_CAP) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("rastra: skipped unreadable catalog index {}: {e}", i_path.display());
                continue;
            }
        };
        let index = match decode_index(&manifest, &i_bytes) {
            Ok(idx) => idx,
            Err(e) => {
                eprintln!("rastra: skipped invalid catalog index {}: {e}", i_path.display());
                continue;
            }
        };
        let replace = match &best {
            Some(cur) => {
                manifest.revision > cur.manifest.revision
                    || (manifest.revision == cur.manifest.revision && cur.dir.is_none())
            }
            None => true,
        };
        if replace {
            best = Some(LocalV2Candidate {
                dir: Some(dir),
                manifest_bytes: m_bytes,
                index_bytes: i_bytes,
                manifest,
                index,
            });
        }
    }
    best
}

/// Load `rastra.catalog.v2` (installing the highest verified local `catalog/v2/` pack into the
/// bounded `ManifestBucket` when newer), or fall back cleanly to built-in `v1`.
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
    let best = find_best_local_v2(env);

    let bucket = match shared_manifest_bucket(&bucket_root) {
        Ok(b) => b,
        Err(e) => {
            eprintln!(
                "rastra: failed to open catalog v2 metadata bucket ({}): {e}",
                bucket_root.display()
            );
            // Read-only offline load directly from a verified local catalog/v2 pack.
            if let Some(cand) = best {
                return LoadedCatalog {
                    tier: CatalogTier::V2(V2Loaded {
                        manifest: cand.manifest,
                        index: cand.index,
                    }),
                    local_v2_dir: cand.dir,
                    bucket_root,
                };
            }
            return LoadedCatalog {
                tier: CatalogTier::V1(offline_v1),
                local_v2_dir: None,
                bucket_root,
            };
        }
    };

    let mut upgrade_failed_cand = false;
    {
        let mut guard = lock_bucket(&bucket);
        let installed_rev = load_installed_v2(&mut guard, now)
            .map(|l| l.manifest.revision)
            .unwrap_or(0);
        if let Some(cand) = &best
            && cand.manifest.revision > installed_rev
            && let Err(e) = install_v2(
                &mut guard,
                &cand.manifest_bytes,
                &cand.index_bytes,
                now,
            )
        {
            upgrade_failed_cand = true;
            let loc = cand
                .dir
                .as_ref()
                .map(|d| d.display().to_string())
                .unwrap_or_else(|| "<builtin-v2>".to_string());
            eprintln!("rastra: failed to persist newer catalog/v2 from {loc}: {e}");
        }
    }

    let tier = if upgrade_failed_cand {
        if let Some(cand) = best {
            return LoadedCatalog {
                tier: CatalogTier::V2(V2Loaded {
                    manifest: cand.manifest,
                    index: cand.index,
                }),
                local_v2_dir: cand.dir,
                bucket_root,
            };
        }
        let mut guard = lock_bucket(&bucket);
        load_v2_or_v1(&mut guard, now, &offline_v1)
    } else {
        let mut guard = lock_bucket(&bucket);
        load_v2_or_v1(&mut guard, now, &offline_v1)
    };
    let local_v2_dir = match (&tier, &best) {
        (CatalogTier::V2(v2), Some(cand))
            if v2.manifest.revision == cand.manifest.revision
                && v2.manifest.canonical_digest() == cand.manifest.canonical_digest() =>
        {
            cand.dir.clone()
        }
        _ => None,
    };
    LoadedCatalog {
        tier,
        local_v2_dir,
        bucket_root,
    }
}

/// Resolve a base URL for lazy details shards, falling back from a configured R2 endpoint to
/// GitHub raw when the R2 URL is empty or invalid.
fn v2_details_base_url() -> Result<String, String> {
    let endpoints = V2Endpoints::default();
    let mut last_err = String::from("no catalog v2 endpoint configured");
    for candidate in [
        endpoints.r2.as_deref(),
        Some(endpoints.github_raw.as_str()),
    ]
    .into_iter()
    .flatten()
    {
        if candidate.trim().is_empty() {
            continue;
        }
        match base_url_of(candidate) {
            Some(base) => return Ok(base),
            None => last_err = format!("invalid catalog v2 base URL: {candidate}"),
        }
    }
    Err(last_err)
}

/// Lazily decode and cache one `details-XX.lz4` shard (`in-memory -> shared LRU -> bucket ->
/// local dir -> HTTPS`), returning the verified [`DetailsEntry`] for `(shard_id, detail_index)`.
/// Default 30 s network timeout; background thumbnail workers call
/// [`resolve_v2_detail_with_timeout`] with their own 5 s budget.
#[allow(clippy::too_many_arguments)]
pub fn resolve_v2_detail(
    bucket_root: &Path,
    local_v2_dir: Option<&Path>,
    manifest: &V2Manifest,
    shard_id: u16,
    detail_index: u16,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    host: Option<&dyn WallpaperHost>,
) -> Result<DetailsEntry, String> {
    resolve_v2_detail_with_timeout(
        bucket_root,
        local_v2_dir,
        manifest,
        shard_id,
        detail_index,
        shard_cache,
        host,
        30_000,
    )
}

/// Same as [`resolve_v2_detail`] with an explicit network timeout (`timeout_ms`).
#[allow(clippy::too_many_arguments)]
pub fn resolve_v2_detail_with_timeout(
    bucket_root: &Path,
    local_v2_dir: Option<&Path>,
    manifest: &V2Manifest,
    shard_id: u16,
    detail_index: u16,
    shard_cache: &mut HashMap<String, Arc<V2Details>>,
    host: Option<&dyn WallpaperHost>,
    timeout_ms: u32,
) -> Result<DetailsEntry, String> {
    let pick = |details: &Arc<V2Details>| -> Result<DetailsEntry, String> {
        let entry = details
            .entries
            .get(detail_index as usize)
            .cloned()
            .ok_or_else(|| {
                format!("details index {detail_index} out of range for shard {shard_id}")
            })?;
        // D04-P2-11 defense-in-depth: never hand back a catalog master/thumb URL outside CATALOG_HOSTS.
        if !is_allowed_catalog_host(&entry.master_url) {
            return Err("catalog master URL host rejected".to_string());
        }
        if !is_allowed_catalog_host(&entry.thumb_url) {
            return Err("catalog thumbnail URL host rejected".to_string());
        }
        Ok(entry)
    };

    let shard = manifest
        .shard(shard_id)
        .ok_or_else(|| format!("unknown catalog v2 shard {shard_id}"))?;
    if !is_safe_shard_filename(&shard.file) {
        return Err(format!("invalid catalog v2 shard filename: {}", shard.file));
    }
    let lru_key = shard_lru_key(shard);
    if let Some(details) = shard_cache.get(&lru_key) {
        return pick(details);
    }
    if let Some(details) = shard_lru_get(&lru_key) {
        shard_cache.insert(lru_key, Arc::clone(&details));
        return pick(&details);
    }

    let now = unix_now();
    let key = shard_bucket_key(shard);
    let bucket = match shared_manifest_bucket(bucket_root) {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!(
                "rastra: catalog v2 metadata bucket unavailable at {} ({e}); continuing without bucket cache",
                bucket_root.display()
            );
            None
        }
    };

    // 1. Check cached shard in ManifestBucket (short lock; never held across I/O or network).
    if let Some(b) = &bucket {
        let cached = {
            let mut guard = lock_bucket(b);
            guard.get(&key, now)
        };
        match cached {
            Ok(Some(bytes)) => match decode_details(shard, &bytes) {
                Ok(decoded) => {
                    let arc = Arc::new(decoded);
                    let out = pick(&arc)?;
                    shard_lru_insert(lru_key.clone(), Arc::clone(&arc));
                    shard_cache.insert(lru_key, arc);
                    return Ok(out);
                }
                Err(_) => {
                    let mut guard = lock_bucket(b);
                    if let Err(e) = guard.remove(&key) {
                        eprintln!(
                            "rastra: failed to evict corrupt cached shard {}: {e}",
                            shard.file
                        );
                    }
                }
            },
            Ok(None) => {}
            Err(e) => eprintln!("rastra: bucket read failed for {}: {e}", shard.file),
        }
    }

    // 2. Check local/installed `catalog/v2/details-XX.lz4` (offline zero-network path).
    if let Some(dir) = local_v2_dir {
        let local_path = dir.join(&shard.file);
        if is_regular_file(&local_path) {
            match read_file_capped(&local_path, MAX_DETAILS_LZ4_BYTES) {
                Ok(bytes) => match decode_details(shard, &bytes) {
                    Ok(decoded) => {
                        let arc = Arc::new(decoded);
                        let out = pick(&arc)?;
                        if let Some(b) = &bucket {
                            let mut guard = lock_bucket(b);
                            if let Err(e) = guard.put(&key, &bytes, now) {
                                eprintln!(
                                    "rastra: failed to cache details shard {}: {e}",
                                    shard.file
                                );
                            }
                        }
                        shard_lru_insert(lru_key.clone(), Arc::clone(&arc));
                        shard_cache.insert(lru_key, arc);
                        return Ok(out);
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

    // 2b. Check embedded verified `catalog/v2/details-XX.lz4` shard (release offline path).
    // `decode_details` enforces the active manifest's exact SHA-256, so mismatched revisions
    // cleanly skip to the network path.
    if let Some(bytes) = builtin_v2_shard_bytes(shard_id)
        && let Ok(decoded) = decode_details(shard, bytes)
    {
        let arc = Arc::new(decoded);
        let out = pick(&arc)?;
        if let Some(b) = &bucket {
            let mut guard = lock_bucket(b);
            if let Err(e) = guard.put(&key, bytes, now) {
                eprintln!(
                    "rastra: failed to cache builtin details shard {}: {e}",
                    shard.file
                );
            }
        }
        shard_lru_insert(lru_key.clone(), Arc::clone(&arc));
        shard_cache.insert(lru_key, arc);
        return Ok(out);
    }

    // 3. Lazy network fetch via native `HostHttpFetcher` with bounded timeout (no bucket lock held).
    let Some(h) = host else {
        return Err(format!("details shard {} unavailable offline", shard.file));
    };
    if !has_cap(h.host_caps(), BP_CAP_HTTP_STREAM) {
        return Err("BP_ERR_UNSUPPORTED: native HTTPS downloader unavailable".to_string());
    }
    let base_url = v2_details_base_url()?;
    let url = format!("{}/{}", base_url.trim_end_matches('/'), shard.file);
    if parse_https(&url).is_none() {
        return Err(format!("invalid catalog v2 shard URL for {}", shard.file));
    }
    let req = FetchRequest::get(&url, MAX_DETAILS_LZ4_BYTES);
    let mut fetcher = HostHttpFetcher::with_timeout(h, timeout_ms);
    let resp = fetcher
        .fetch(&req)
        .map_err(|e| format!("lazy details fetch {}: {e}", shard.file))?;
    if resp.status != 200 {
        return Err(format!("lazy details fetch {}: HTTP {}", shard.file, resp.status));
    }
    let decoded = decode_details(shard, &resp.body)
        .map_err(|e| format!("lazy details decode {}: {e}", shard.file))?;
    let arc = Arc::new(decoded);
    let out = pick(&arc)?;
    if let Some(b) = &bucket {
        let mut guard = lock_bucket(b);
        if let Err(e) = guard.put(&key, &resp.body, now) {
            eprintln!("rastra: failed to cache fetched details shard {}: {e}", shard.file);
        }
    }
    shard_lru_insert(lru_key.clone(), Arc::clone(&arc));
    shard_cache.insert(lru_key, arc);
    Ok(out)
}

/// Pack a `[u8; 3]` RGB triple into `0x00RRGGBB`.
pub fn v2_entry_color_u32(rgb: [u8; 3]) -> u32 {
    (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2])
}

/// Curated verified concept tags for all built-in WGSL shaders (never derived from raw
/// unverified strings). Co-located with the active `bp_core::shader::builtin_shader_metas()` set
/// (covers all 95 surviving v2.1 shaders and legacy aliases across all 10 visual schools).
pub fn builtin_shader_tags(id: &str) -> Vec<String> {
    let explicit: Option<&[&str]> = match id {
        "aurora" => Some(&["aurora borealis", "sky", "night"]),
        "monolith_shaft" => Some(&["brutalism", "concrete", "architecture"]),
        "limestone_silk_wave" => Some(&["minimalism", "texture", "wave"]),
        "alpine_mist" => Some(&["alps", "mountain", "fog"]),
        "blueprint_flow" => Some(&["architecture", "geometry", "abstract"]),
        "celadon_dew" => Some(&["minimalism", "glass", "nature"]),
        "nebula" => Some(&["space", "nebula", "stars"]),
        "obsidian_caustics" => Some(&["water", "reflection", "dark"]),
        "travertine_drift" => Some(&["stone", "texture", "minimalism"]),
        "kinetic_grid" => Some(&["grid", "geometry", "kinetic"]),
        "nordic_fjord" => Some(&["water", "mountain", "fog"]),
        "solar_corona" => Some(&["sun", "space", "fire"]),
        "cobalt_ripple" => Some(&["water", "ripple", "blue"]),
        "terracotta_dunes" => Some(&["desert", "dunes", "earth"]),
        "glass_prism" => Some(&["glass", "rainbow", "abstract"]),
        "zen_ink" => Some(&["ink", "minimalism", "zen"]),
        "monolith_beam" => Some(&["brutalism", "light", "architecture"]),
        "limestone_silk" => Some(&["limestone", "texture", "minimalism"]),
        "alpine_mist_layers" => Some(&["alps", "mountain", "layers"]),
        "blueprint_iso_grid" => Some(&["blueprint", "grid", "geometry"]),
        "celadon_dew_ripples" => Some(&["celadon", "water", "ripple"]),
        "bauhaus_kinetic_planes" => Some(&["bauhaus", "geometry", "planes"]),
        "swiss_horizon_dither" => Some(&["swiss", "dither", "horizon"]),
        "travertine_caustics" => Some(&["travertine", "caustics", "stone"]),
        "mineral_strata" => Some(&["mineral", "strata", "texture"]),
        "paper_grain_field" => Some(&["paper", "grain", "texture"]),
        "orbital_arc_sweep" => Some(&["space", "orbit", "arc"]),
        "smoked_slate_aurora" => Some(&["aurora", "slate", "night"]),
        _ => None,
    };
    let tags: &[&str] = if let Some(t) = explicit {
        t
    } else if let Some(meta) = bp_core::shader::builtin_shader_metas()
        .iter()
        .find(|m| m.id == id)
    {
        match meta.school {
            "Silk & Architectural Fabric" => &["silk", "fabric", "minimalism"],
            "Blueprint & Technical Cadence" => &["blueprint", "architecture", "geometry"],
            "Celestial & Deep Nebula" => &["space", "nebula", "night"],
            "Kinetic Bauhaus Geometry" => &["bauhaus", "geometry", "kinetic"],
            "Optics, Caustics & Liquid Glass" => &["glass", "water", "caustics"],
            "Topography & Desert Dunes" => &["desert", "landscape", "dunes"],
            "Light Monoliths & Brutalist Shafts" => &["brutalism", "architecture", "light"],
            "Atmospheric Horizons & Mist" => &["horizon", "fog", "sky"],
            "Print, Risograph & Tactile Minerals" => &["stone", "texture", "print"],
            "Minimalist Organic & Bio-Flow" => &["nature", "organic", "minimalism"],
            _ => &["shader", "geometry", "minimalism"],
        }
    } else {
        &["abstract", "minimalism"]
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

    #[test]
    fn release_exe_search_includes_macos_bundle_resources_only() {
        let app_exe = Path::new("/Applications/Rastra.app/Contents/MacOS/rastra");
        let mut dirs = Vec::new();
        push_release_exe_catalog_v2_dirs(app_exe, &mut dirs);
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/Applications/Rastra.app/Contents/MacOS/catalog/v2"),
                PathBuf::from("/Applications/Rastra.app/Contents/Resources/catalog/v2"),
            ]
        );

        let cli_exe = Path::new("/usr/local/bin/rastra");
        let mut cli_dirs = Vec::new();
        push_release_exe_catalog_v2_dirs(cli_exe, &mut cli_dirs);
        assert_eq!(cli_dirs, vec![PathBuf::from("/usr/local/bin/catalog/v2")]);
    }

    #[test]
    fn every_builtin_shader_has_explicit_curated_tags() {
        for id in bp_core::shader::library_ids() {
            let tags = builtin_shader_tags(id);
            assert!(!tags.is_empty(), "{id}");
            assert_ne!(
                tags,
                vec!["abstract".to_string(), "minimalism".to_string()],
                "shader {id} fell back to generic tags"
            );
        }
    }

    struct ShardFetchHost {
        shard_bytes: Vec<u8>,
        calls: AtomicUsize,
        timeout_seen: AtomicUsize,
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
            timeout_ms: u32,
            _: Option<&[u8; 32]>,
            _: &[HttpHeader],
        ) -> Result<HttpDownloadResult, BpErr> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.timeout_seen.store(timeout_ms as usize, Ordering::SeqCst);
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
            timeout_seen: AtomicUsize::new(0),
        };
        let mut cache = HashMap::new();
        let entry = resolve_v2_detail_with_timeout(
            &bucket_root,
            Some(&local_dir),
            &manifest,
            0,
            0,
            &mut cache,
            Some(&host),
            5_000,
        )
        .expect("corrupt local shard must fall through to network fallback");
        assert_eq!(host.calls.load(Ordering::SeqCst), 1);
        assert_eq!(host.timeout_seen.load(Ordering::SeqCst), 5_000);
        assert_eq!(entry.thumb_url, "https://images-assets.nasa.gov/image/test/test~thumb.jpg");
        let _ = fs::remove_dir_all(&root);
    }

    fn cleanup_temp_dir(path: &Path) {
        if let Err(e) = fs::remove_dir_all(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            panic!("failed to remove temp test dir {}: {e}", path.display());
        }
    }

    #[test]
    fn load_catalog_auto_upgrades_stale_rev1_bucket_to_builtin_v2_rev2() {
        let root = std::env::temp_dir().join(format!(
            "rastra_v2_rev1_upgrade_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        let env = AppEnv {
            os_tag: 1,
            home: root.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let bucket_root = PathBuf::from(env.catalog_cache_dir()).join("v2_meta");
        fs::create_dir_all(&bucket_root).unwrap();

        // Pre-seed bucket with a valid revision=1 manifest + index (simulating v2.0.0 cache).
        let mut stale_manifest = V2Manifest::parse(builtin_v2_manifest_bytes()).unwrap();
        stale_manifest.revision = 1;
        stale_manifest.signature = Some(bp_catalog::index::Signature {
            alg: "sha256-digest".into(),
            key_id: "catalog-v2".into(),
            value_hex: stale_manifest.canonical_digest(),
        });
        {
            let bucket = shared_manifest_bucket(&bucket_root).unwrap();
            let mut guard = lock_bucket(&bucket);
            install_v2(
                &mut guard,
                stale_manifest.to_json().as_bytes(),
                builtin_v2_index_bytes(),
                unix_now(),
            )
            .unwrap();
        }

        let loaded = load_catalog(&env);
        match &loaded.tier {
            CatalogTier::V2(v2) => {
                assert!(v2.manifest.revision >= 2, "must upgrade from stale rev1");
                assert_eq!(v2.index.len(), 69, "must load the 69 hand-vetted v2 entries");
                let mut sc = HashMap::new();
                let d0 = resolve_v2_detail_with_timeout(
                    &loaded.bucket_root,
                    None,
                    &v2.manifest,
                    0,
                    0,
                    &mut sc,
                    None,
                    1_000,
                )
                .expect("embedded v2 details shard must resolve offline without local_v2_dir");
                assert!(d0.master_url.starts_with("https://"));
            }
            CatalogTier::V1(_) => panic!("expected upgraded V2 catalog"),
        }
        cleanup_temp_dir(&root);
    }

    #[test]
    fn shard_cache_keyed_by_sha256_never_serves_stale_revision() {
        let root = std::env::temp_dir().join(format!(
            "rastra_v2_shard_rev_isolation_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        let bucket_root = root.join("v2_meta");
        let dir_r1 = root.join("r1");
        let dir_r2 = root.join("r2");
        fs::create_dir_all(&dir_r1).unwrap();
        fs::create_dir_all(&dir_r2).unwrap();

        let mk_rev = |rev: u64, url: &str, dir: &Path| -> V2Manifest {
            let details = V2Details {
                shard_id: 0,
                entries: vec![DetailsEntry {
                    master_url: url.into(),
                    thumb_url: url.into(),
                    sha256: format!("{rev:064x}"),
                    dhash64: rev,
                    attribution: "NASA".into(),
                    license_url: "https://www.nasa.gov/".into(),
                    default_fx: "none".into(),
                }],
            };
            let raw = encode_details_raw(&details).unwrap();
            let lz4 = compress_lz4(&raw);
            fs::write(dir.join("details-00.lz4"), &lz4).unwrap();
            V2Manifest {
                schema: V2_SCHEMA.into(),
                revision: rev,
                generated_at: "2026-12-27T00:00:00Z".into(),
                entry_count: 1,
                index_lz4_sha256: "0".repeat(64),
                index_lz4_bytes: 64,
                index_raw_bytes: 128,
                details_shards: vec![ShardRef {
                    shard: 0,
                    file: "details-00.lz4".into(),
                    sha256: sha256_hex(&lz4),
                    lz4_bytes: lz4.len() as u64,
                    raw_bytes: raw.len() as u64,
                    entry_count: 1,
                }],
                signature: None,
            }
        };

        let m1 = mk_rev(1, "https://images-assets.nasa.gov/image/rev1/a.jpg", &dir_r1);
        let m2 = mk_rev(2, "https://images-assets.nasa.gov/image/rev2/b.jpg", &dir_r2);
        let mut shared_cache = HashMap::new();

        let e1 = resolve_v2_detail_with_timeout(
            &bucket_root,
            Some(&dir_r1),
            &m1,
            0,
            0,
            &mut shared_cache,
            None,
            1_000,
        )
        .unwrap();
        let e2 = resolve_v2_detail_with_timeout(
            &bucket_root,
            Some(&dir_r2),
            &m2,
            0,
            0,
            &mut shared_cache,
            None,
            1_000,
        )
        .unwrap();
        assert_eq!(e1.master_url, "https://images-assets.nasa.gov/image/rev1/a.jpg");
        assert_eq!(e2.master_url, "https://images-assets.nasa.gov/image/rev2/b.jpg");
        cleanup_temp_dir(&root);
    }

    #[test]
    fn shared_manifest_bucket_returns_same_arc_on_clean_cache() {
        let root = std::env::temp_dir().join(format!(
            "rastra_shared_bucket_clean_{}",
            std::process::id()
        ));
        cleanup_temp_dir(&root);
        let bucket_root = root.join("v2_meta");
        assert!(!bucket_root.exists());
        let b1 = shared_manifest_bucket(&bucket_root).expect("first open creates and canonicalizes");
        let b2 = shared_manifest_bucket(&bucket_root).expect("second open hits same canonical key");
        assert!(
            Arc::ptr_eq(&b1, &b2),
            "clean cache must never split into two competing ManifestBucket instances"
        );
        cleanup_temp_dir(&root);
    }

    struct RateLimitedHost {
        calls: AtomicUsize,
        retry_after_sec: u32,
    }

    impl WallpaperHost for RateLimitedHost {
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
                retry_after_sec: self.retry_after_sec,
                bytes_written: 0,
                sha256_hex: String::new(),
            })
        }
    }

    #[test]
    fn host_http_fetcher_propagates_429_retry_after_through_extra_source_discovery() {
        use bp_catalog::connectors::alphacoders::{AlphaCodersRateLimiter, AlphaCodersTransport};
        use bp_catalog::{ExtraSourceConfig, ExtraSourceDiscovery, ExtraSourceKind, ExtraSourceQuery};

        let host = RateLimitedHost {
            calls: AtomicUsize::new(0),
            retry_after_sec: 120,
        };
        let mut fetcher = HostHttpFetcher::new(&host);

        // Direct AlphaCodersTransport impl exposes Retry-After from native ABI v3.1.
        let (resp, hdrs) = AlphaCodersTransport::get(
            &mut fetcher,
            &FetchRequest::get("https://api.alphacoders.com/4.0/contents", 65_536),
        )
        .unwrap();
        assert_eq!(resp.status, 429);
        assert_eq!(hdrs.retry_after, Some(Duration::from_secs(120)));

        // Production ExtraSourceDiscovery::fetch_page(&mut HostHttpFetcher) path propagates 429 Retry-After.
        let limiter = Arc::new(Mutex::new(AlphaCodersRateLimiter::default()));
        let mut discovery = ExtraSourceDiscovery::new(ExtraSourceConfig {
            alphacoders_api_key: Some("AC_HostBridgeKey_221".into()),
            ..ExtraSourceConfig::default()
        })
        .with_alphacoders_limiter(limiter);

        let err1 = discovery
            .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &ExtraSourceQuery::default())
            .unwrap_err()
            .to_string();
        assert!(
            err1.contains("HTTP 429") && err1.contains("retry after 120s"),
            "expected Retry-After 120s via HostHttpFetcher, got: {err1}"
        );
        let calls_after_429 = host.calls.load(Ordering::SeqCst);
        let err2 = discovery
            .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &ExtraSourceQuery::default())
            .unwrap_err()
            .to_string();
        assert!(err2.contains("rate limit active"), "expected cooldown active: {err2}");
        assert_eq!(
            host.calls.load(Ordering::SeqCst),
            calls_after_429,
            "active cooldown must prevent a second host HTTP call"
        );
    }

    #[test]
    fn catalog_host_allowlist_and_shard_filename_reject_disallowed_inputs_before_network() {
        assert!(is_allowed_catalog_host(
            "https://images-assets.nasa.gov/image/test/test~orig.jpg"
        ));
        assert!(is_allowed_catalog_host(
            "https://cdn.esawebb.org/archives/images/large/weic2623a.jpg"
        ));
        for bad in [
            "https://evil.example/payload.jpg",
            "http://images-assets.nasa.gov/image/test/test~orig.jpg",
            "https://images.pexels.com/photos/1.jpeg",
            "https://127.0.0.1/secret.jpg",
        ] {
            assert!(!is_allowed_catalog_host(bad), "must reject {bad}");
        }

        let root = std::env::temp_dir().join(format!(
            "rastra_catalog_allowlist_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        let bucket_root = root.join("v2_meta");
        let host = ShardFetchHost {
            shard_bytes: Vec::new(),
            calls: AtomicUsize::new(0),
            timeout_seen: AtomicUsize::new(0),
        };

        // 1. Disallowed shard filename with traversal must fail BEFORE any network I/O.
        let bad_shard_manifest = V2Manifest {
            schema: V2_SCHEMA.into(),
            revision: 1,
            generated_at: "2026-12-27T00:00:00Z".into(),
            entry_count: 1,
            index_lz4_sha256: "0".repeat(64),
            index_lz4_bytes: 64,
            index_raw_bytes: 128,
            details_shards: vec![ShardRef {
                shard: 0,
                file: "../evil.lz4".into(),
                sha256: "a".repeat(64),
                lz4_bytes: 32,
                raw_bytes: 64,
                entry_count: 1,
            }],
            signature: None,
        };
        let mut cache = HashMap::new();
        let err = resolve_v2_detail_with_timeout(
            &bucket_root,
            None,
            &bad_shard_manifest,
            0,
            0,
            &mut cache,
            Some(&host),
            1_000,
        )
        .unwrap_err();
        assert!(err.contains("invalid catalog v2 shard filename"), "{err}");
        assert_eq!(host.calls.load(Ordering::SeqCst), 0);

        // 2. Disallowed master_url inside a cached details entry is rejected by defense-in-depth check.
        let shard_ref = ShardRef {
            shard: 0,
            file: "details-00.lz4".into(),
            sha256: "b".repeat(64),
            lz4_bytes: 32,
            raw_bytes: 64,
            entry_count: 1,
        };
        let mut poisoned_cache = HashMap::new();
        poisoned_cache.insert(
            shard_lru_key(&shard_ref),
            Arc::new(V2Details {
                shard_id: 0,
                entries: vec![DetailsEntry {
                    master_url: "https://evil.example/payload.jpg".into(),
                    thumb_url: "https://images-assets.nasa.gov/image/test/thumb.jpg".into(),
                    sha256: "a".repeat(64),
                    dhash64: 1,
                    attribution: "Test".into(),
                    license_url: "https://www.nasa.gov/".into(),
                    default_fx: "none".into(),
                }],
            }),
        );
        let valid_manifest = V2Manifest {
            details_shards: vec![shard_ref],
            ..bad_shard_manifest
        };
        let err2 = resolve_v2_detail_with_timeout(
            &bucket_root,
            None,
            &valid_manifest,
            0,
            0,
            &mut poisoned_cache,
            Some(&host),
            1_000,
        )
        .unwrap_err();
        assert!(err2.contains("host rejected"), "{err2}");
        assert_eq!(host.calls.load(Ordering::SeqCst), 0);
        cleanup_temp_dir(&root);
    }

    #[test]
    fn host_http_fetcher_fetch_to_file_streams_to_dest_and_refuses_overwrite() {
        let root = std::env::temp_dir().join(format!(
            "rastra_stream_file_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        fs::create_dir_all(&root).unwrap();
        let payload = vec![0x5a; 4096];
        let host = ShardFetchHost {
            shard_bytes: payload.clone(),
            calls: AtomicUsize::new(0),
            timeout_seen: AtomicUsize::new(0),
        };
        let mut fetcher = HostHttpFetcher::new(&host);
        let dest = root.join("streamed.part");
        let req = FetchRequest::get("https://images.metmuseum.org/a.jpg", 8192);
        let resp = fetcher.fetch_to_file(&req, &dest).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.bytes, 4096);
        assert_eq!(fs::read(&dest).unwrap(), payload);

        // Second call to the same path must refuse to overwrite an existing file.
        let err = fetcher.fetch_to_file(&req, &dest).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        cleanup_temp_dir(&root);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_secret_key_rejects_symlinked_key_file() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = std::env::temp_dir().join(format!(
            "rastra_secret_symlink_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        fs::create_dir_all(&root).unwrap();
        let target = root.join("real_secret.txt");
        fs::write(&target, "wh_secret_via_symlink").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();

        let env = AppEnv {
            os_tag: 1,
            home: root.to_string_lossy().into_owned(),
            appdata: String::new(),
            local_appdata: String::new(),
            system_root: String::new(),
        };
        let cfg_path = PathBuf::from(env.config_path());
        let cfg_dir = cfg_path.parent().unwrap();
        fs::create_dir_all(cfg_dir).unwrap();
        symlink(&target, cfg_dir.join("wallhaven.key")).unwrap();

        let cfg = WallpaperConfig::default();
        assert_eq!(
            resolve_secret_key(
                "RASTRA_TEST_UNSET_KEY_VAR",
                cfg.wallhaven_api_key.as_opt_str(),
                "wallhaven.key",
                &env
            ),
            None
        );
        cleanup_temp_dir(&root);
    }

    #[test]
    fn host_http_fetcher_rejects_non_ok_err_code_with_http_200() {
        struct BadErrCodeHost;
        impl WallpaperHost for BadErrCodeHost {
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
                Ok(HttpDownloadResult {
                    err_code: BP_ERR_TOO_LARGE,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: 0,
                    sha256_hex: String::new(),
                })
            }
        }

        let host = BadErrCodeHost;
        let mut fetcher = HostHttpFetcher::new(&host);
        let req = FetchRequest::get("https://images.metmuseum.org/a.jpg", 1024);
        assert!(matches!(
            fetcher.fetch(&req),
            Err(CatalogError::SizeCap { cap: 1024, .. })
        ));

        let root = std::env::temp_dir().join(format!(
            "rastra_errcode200_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        fs::create_dir_all(&root).unwrap();
        let dest = root.join("out.bin");
        assert!(matches!(
            fetcher.fetch_to_file(&req, &dest),
            Err(CatalogError::SizeCap { cap: 1024, .. })
        ));
        assert!(!dest.exists());
        cleanup_temp_dir(&root);
    }

    #[test]
    fn host_http_fetcher_fetch_to_file_never_overwrites_or_deletes_concurrently_created_dest() {
        struct RacingHost {
            dest: PathBuf,
        }
        impl WallpaperHost for RacingHost {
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
                staged_path: &str,
                _: u64,
                _: u32,
                _: Option<&[u8; 32]>,
                _: &[HttpHeader],
            ) -> Result<HttpDownloadResult, BpErr> {
                // Simulate another process creating `dest` mid-download.
                fs::write(&self.dest, b"OTHER_WRITER_DATA").map_err(|_| BP_ERR_IO)?;
                fs::write(staged_path, b"MY_DOWNLOAD_DATA").map_err(|_| BP_ERR_IO)?;
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: 16,
                    sha256_hex: sha256_hex(b"MY_DOWNLOAD_DATA"),
                })
            }
        }

        let root = std::env::temp_dir().join(format!(
            "rastra_fetch_race_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        fs::create_dir_all(&root).unwrap();
        let dest = root.join("target.bin");
        let host = RacingHost { dest: dest.clone() };
        let mut fetcher = HostHttpFetcher::new(&host);
        let req = FetchRequest::get("https://images.metmuseum.org/a.jpg", 1024);
        let err = fetcher.fetch_to_file(&req, &dest).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        assert_eq!(
            fs::read(&dest).unwrap(),
            b"OTHER_WRITER_DATA",
            "concurrently created dest must remain intact"
        );
        cleanup_temp_dir(&root);
    }

    #[cfg(windows)]
    #[test]
    fn exe_ancestor_walk_handles_windows_verbatim_and_unc_paths() {
        let verbatim = Path::new(r"\\?\C:\repo\target\debug\build\bp-app\abc123\out\rastra.exe");
        let mut dirs = Vec::new();
        push_exe_ancestor_catalog_v2_dirs(verbatim, &mut dirs);
        assert!(
            dirs.contains(&PathBuf::from(r"\\?\C:\repo\catalog\v2")),
            "expected verbatim ancestor walk to reach repo catalog/v2, got: {dirs:?}"
        );

        let unc = Path::new(r"\\fileserver\share\repo\target\debug\rastra.exe");
        let mut unc_dirs = Vec::new();
        push_exe_ancestor_catalog_v2_dirs(unc, &mut unc_dirs);
        assert!(
            unc_dirs.contains(&PathBuf::from(r"\\fileserver\share\repo\catalog\v2")),
            "expected UNC ancestor walk to reach repo catalog/v2, got: {unc_dirs:?}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn exe_ancestor_walk_handles_posix_paths() {
        let exe = Path::new("/opt/repo/target/debug/build/bp-app/abc123/out/rastra");
        let mut dirs = Vec::new();
        push_exe_ancestor_catalog_v2_dirs(exe, &mut dirs);
        assert!(
            dirs.contains(&PathBuf::from("/opt/repo/catalog/v2")),
            "expected POSIX ancestor walk to reach repo catalog/v2, got: {dirs:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn resolve_secret_key_rejects_windows_junction_parent_and_accepts_regular_file() {
        let root = std::env::temp_dir().join(format!(
            "rastra_win_junction_secret_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        let real_dir = root.join("real_secret_dir");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("wallhaven.key"), "wh_secret_through_junction\n").unwrap();

        let fake_appdata = root.join("appdata");
        fs::create_dir_all(&fake_appdata).unwrap();
        let rastra_junction = fake_appdata.join("Rastra");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&rastra_junction)
            .arg(&real_dir)
            .output()
            .expect("invoke mklink /J");
        assert!(
            status.status.success(),
            "mklink /J failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );

        let env = AppEnv {
            os_tag: 2,
            home: root.to_string_lossy().into_owned(),
            appdata: fake_appdata.to_string_lossy().into_owned(),
            local_appdata: root.to_string_lossy().into_owned(),
            system_root: String::new(),
        };
        let cfg = WallpaperConfig::default();
        assert_eq!(
            resolve_secret_key(
                "RASTRA_TEST_UNSET_WIN_KEY_VAR",
                cfg.wallhaven_api_key.as_opt_str(),
                "wallhaven.key",
                &env
            ),
            None,
            "junction parent directory must be rejected for secret key files"
        );

        // Regular directory + regular key file works and trims whitespace; >256 bytes rejected.
        let clean_appdata = root.join("clean_appdata");
        let clean_rastra = clean_appdata.join("Rastra");
        fs::create_dir_all(&clean_rastra).unwrap();
        fs::write(clean_rastra.join("wallhaven.key"), "  wh_valid_key_123 \r\n").unwrap();
        let clean_env = AppEnv {
            appdata: clean_appdata.to_string_lossy().into_owned(),
            ..env
        };
        assert_eq!(
            resolve_secret_key(
                "RASTRA_TEST_UNSET_WIN_KEY_VAR",
                None,
                "wallhaven.key",
                &clean_env
            ),
            Some("wh_valid_key_123".to_string())
        );
        fs::write(clean_rastra.join("wallhaven.key"), "x".repeat(300)).unwrap();
        assert_eq!(
            resolve_secret_key(
                "RASTRA_TEST_UNSET_WIN_KEY_VAR",
                None,
                "wallhaven.key",
                &clean_env
            ),
            None
        );

        let _ = fs::remove_dir(&rastra_junction);
        cleanup_temp_dir(&root);
    }

    #[cfg(windows)]
    #[test]
    fn rename_replace_retry_recovers_from_readonly_and_transient_sharing_lock() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = std::env::temp_dir().join(format!(
            "rastra_win_rename_retry_{}_{}",
            std::process::id(),
            unix_now()
        ));
        cleanup_temp_dir(&root);
        fs::create_dir_all(&root).unwrap();

        // 1. Overwriting a read-only regular file succeeds.
        let dest = root.join("dest.jpg");
        let src = root.join("src.tmp");
        fs::write(&dest, b"old-bytes").unwrap();
        let mut perms = fs::metadata(&dest).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&dest, perms).unwrap();
        fs::write(&src, b"new-bytes").unwrap();
        rename_replace_retry(&src, &dest).expect("rename over readonly target must succeed");
        assert_eq!(fs::read(&dest).unwrap(), b"new-bytes");

        // 2. Transient exclusive lock held for 45 ms clears during retry backoff.
        let src2 = root.join("src2.tmp");
        fs::write(&src2, b"after-lock-bytes").unwrap();
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&dest)
            .expect("open dest exclusively");
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(45));
            drop(locked);
        });
        rename_replace_retry(&src2, &dest).expect("rename must retry past transient sharing lock");
        releaser.join().unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"after-lock-bytes");

        // 3. `remove_file_retry` removes a read-only regular file cleanly.
        let ro_file = root.join("readonly_delete.tmp");
        fs::write(&ro_file, b"ro-data").unwrap();
        let mut ro_perms = fs::metadata(&ro_file).unwrap().permissions();
        ro_perms.set_readonly(true);
        fs::set_permissions(&ro_file, ro_perms).unwrap();
        remove_file_retry(&ro_file).expect("remove_file_retry must clear readonly bit and delete");
        assert!(!ro_file.exists());

        cleanup_temp_dir(&root);
    }
}
