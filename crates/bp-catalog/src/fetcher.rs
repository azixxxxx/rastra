//! Transport abstraction (`HttpFetcher` wired to inbox `NSURLSession`/`WinHTTP` in `bp-host`)
//! plus streaming SHA-256 verified atomic downloads.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::CatalogError;
use crate::sha256::{is_hex_lower, Sha256};

/// Maximum downloaded image payload (`64 MiB`).
pub const IMAGE_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum downloaded video payload (`256 MiB`).
pub const VIDEO_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Size cap for a catalog media kind.
pub fn size_cap_for_kind(kind: &str) -> Result<u64, CatalogError> {
    match kind {
        "image" => Ok(IMAGE_MAX_BYTES),
        "video" => Ok(VIDEO_MAX_BYTES),
        other => Err(CatalogError::Invalid(format!("unsupported media kind '{other}'"))),
    }
}

/// Outbound fetch request. The host implementation must enforce `max_bytes` while streaming.
#[derive(Clone, PartialEq, Eq)]
pub struct FetchRequest {
    /// Absolute `https://` URL.
    pub url: String,
    /// Hard byte cap.
    pub max_bytes: u64,
    /// Extra headers (for example `AIC-User-Agent`, `User-Agent`, or `X-API-Key`).
    pub headers: Vec<(String, String)>,
}

pub(crate) fn header_is_sensitive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "x-api-key"
            | "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-auth-token"
            | "api-key"
    ) || lower.contains("key")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("auth")
        || lower.contains("cookie")
        || lower.contains("passwd")
        || lower.contains("password")
        || lower.contains("signature")
        || lower.contains("credential")
        || lower.contains("session")
        || lower.starts_with("x-amz-")
        || lower.starts_with("x-goog-")
}

impl std::fmt::Debug for FetchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if header_is_sensitive(name) {
                    (name.as_str(), "<redacted>")
                } else {
                    (name.as_str(), value.as_str())
                }
            })
            .collect();
        f.debug_struct("FetchRequest")
            .field("url", &crate::url::redact_url_for_log(&self.url))
            .field("max_bytes", &self.max_bytes)
            .field("headers", &redacted)
            .finish()
    }
}

impl FetchRequest {
    /// Construct a GET request with a byte cap.
    pub fn get(url: &str, max_bytes: u64) -> Self {
        Self { url: url.to_string(), max_bytes, headers: Vec::new() }
    }

    /// Attach a header.
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

/// Fetch response body (already bounded by the host transport).
#[derive(Clone, PartialEq, Eq)]
pub struct FetchResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response bytes.
    pub body: Vec<u8>,
    /// Final URL after redirects (empty when unknown).
    pub final_url: String,
}

impl std::fmt::Debug for FetchResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FetchResponse")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .field("final_url", &crate::url::redact_url_for_log(&self.final_url))
            .finish()
    }
}

/// Result metadata for a file-backed download via [`HttpFetcher::fetch_to_file`].
#[derive(Clone, PartialEq, Eq)]
pub struct FetchFileResponse {
    /// HTTP status code.
    pub status: u16,
    /// Bytes written to the destination file (`0` when `status != 200`).
    pub bytes: u64,
    /// Final URL after redirects (empty when unknown).
    pub final_url: String,
}

impl std::fmt::Debug for FetchFileResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FetchFileResponse")
            .field("status", &self.status)
            .field("bytes", &self.bytes)
            .field("final_url", &crate::url::redact_url_for_log(&self.final_url))
            .finish()
    }
}

/// Minimal synchronous HTTP transport trait. Zero TLS crates in Rust: `bp-host` implements this
/// over `NSURLSession` (macOS) and `WinHTTP` (Windows 11).
pub trait HttpFetcher {
    /// Perform a bounded GET request.
    fn fetch(&mut self, req: &FetchRequest) -> Result<FetchResponse, CatalogError>;

    /// Perform a bounded GET request and return response headers alongside the body
    /// (for example `Retry-After`, `X-RateLimit-Limit`, `X-RateLimit-Remaining`).
    ///
    /// Default implementation delegates to [`HttpFetcher::fetch`] with an empty header list.
    fn fetch_with_headers(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Vec<(String, String)>), CatalogError> {
        self.fetch(req).map(|resp| (resp, Vec::new()))
    }

    /// Perform a bounded GET request and write the body directly to a new file at `dest`
    /// without buffering the entire payload in memory when the transport supports disk streaming.
    ///
    /// On non-200 status or error, `dest` is not left behind. The default implementation falls
    /// back to [`HttpFetcher::fetch`] and writes atomically via `create_new`.
    fn fetch_to_file(
        &mut self,
        req: &FetchRequest,
        dest: &Path,
    ) -> Result<FetchFileResponse, CatalogError> {
        let resp = self.fetch(req)?;
        if resp.status != 200 {
            return Ok(FetchFileResponse {
                status: resp.status,
                bytes: 0,
                final_url: resp.final_url,
            });
        }
        let bytes = resp.body.len() as u64;
        if bytes > req.max_bytes {
            return Err(CatalogError::SizeCap {
                cap: req.max_bytes,
                got: bytes,
            });
        }
        let mut file = OpenOptions::new().write(true).create_new(true).open(dest)?;
        let write_result = (|| -> Result<(), CatalogError> {
            for chunk in resp.body.chunks(32 * 1024) {
                file.write_all(chunk)?;
            }
            file.sync_all()?;
            Ok(())
        })();
        drop(file);
        if let Err(e) = write_result {
            if let Err(cleanup) = cleanup_file(dest) {
                return Err(CatalogError::Io(format!("{e}; {cleanup}")));
            }
            return Err(e);
        }
        Ok(FetchFileResponse {
            status: 200,
            bytes,
            final_url: resp.final_url,
        })
    }
}

#[derive(Debug)]
struct MockResponse {
    status: u16,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
}

/// Deterministic in-memory fetcher for tests and offline fixtures.
#[derive(Debug, Default)]
pub struct MemoryFetcher {
    responses: BTreeMap<String, MockResponse>,
    /// Recorded requests.
    pub requests: Vec<FetchRequest>,
}

impl MemoryFetcher {
    /// Insert a canned response for `url`.
    pub fn insert(&mut self, url: &str, status: u16, body: Vec<u8>) {
        self.responses.insert(
            url.to_string(),
            MockResponse { status, body, headers: Vec::new() },
        );
    }

    /// Insert a canned response with HTTP response headers for `url`.
    pub fn insert_with_headers(
        &mut self,
        url: &str,
        status: u16,
        body: Vec<u8>,
        headers: Vec<(String, String)>,
    ) {
        self.responses.insert(url.to_string(), MockResponse { status, body, headers });
    }
}

impl HttpFetcher for MemoryFetcher {
    fn fetch(&mut self, req: &FetchRequest) -> Result<FetchResponse, CatalogError> {
        self.fetch_with_headers(req).map(|(resp, _)| resp)
    }

    fn fetch_with_headers(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Vec<(String, String)>), CatalogError> {
        self.requests.push(req.clone());
        let resp = self.responses.get(&req.url).ok_or_else(|| {
            CatalogError::Fetch(format!(
                "no mock response for {}",
                crate::url::redact_url_for_log(&req.url)
            ))
        })?;
        if resp.body.len() as u64 > req.max_bytes {
            return Err(CatalogError::SizeCap {
                cap: req.max_bytes,
                got: resp.body.len() as u64,
            });
        }
        Ok((
            FetchResponse {
                status: resp.status,
                body: resp.body.clone(),
                final_url: req.url.clone(),
            },
            resp.headers.clone(),
        ))
    }
}

/// Statistics from a verified download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadStats {
    /// Bytes written.
    pub bytes: u64,
    /// Verified SHA-256 hex.
    pub sha256: String,
}

/// Fetch `req.url`, stream bytes to `<dest>.<tag>.part`, stream-hash via SHA-256 without
/// buffering the full payload in memory, verify the expected hash, and atomically rename to `dest`.
/// A failed download never leaves a partial `dest` or `.part` file.
pub fn download_verified(
    fetcher: &mut dyn HttpFetcher,
    req: &FetchRequest,
    expected_sha256: &str,
    dest: &Path,
) -> Result<DownloadStats, CatalogError> {
    if !is_hex_lower(expected_sha256, 64) {
        return Err(CatalogError::Invalid("expected_sha256 must be 64 lowercase hex".into()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = unique_part_path(dest);
    let resp = match fetcher.fetch_to_file(req, &part) {
        Ok(resp) => resp,
        Err(e) => {
            if let Err(cleanup) = cleanup_file(&part) {
                return Err(CatalogError::Io(format!("{e}; {cleanup}")));
            }
            return Err(e);
        }
    };
    if resp.status != 200 {
        cleanup_file(&part)?;
        return Err(CatalogError::Fetch(format!(
            "{}: HTTP {}",
            crate::url::redact_url_for_log(&req.url),
            resp.status
        )));
    }
    if resp.bytes > req.max_bytes {
        cleanup_file(&part)?;
        return Err(CatalogError::SizeCap { cap: req.max_bytes, got: resp.bytes });
    }
    let (bytes, actual) = match hash_file(&part) {
        Ok(v) => v,
        Err(e) => {
            if let Err(cleanup) = cleanup_file(&part) {
                return Err(CatalogError::Io(format!("{e}; {cleanup}")));
            }
            return Err(e);
        }
    };
    if bytes > req.max_bytes {
        cleanup_file(&part)?;
        return Err(CatalogError::SizeCap { cap: req.max_bytes, got: bytes });
    }
    if actual != expected_sha256 {
        cleanup_file(&part)?;
        return Err(CatalogError::HashMismatch { expected: expected_sha256.to_string(), actual });
    }
    if let Err(e) = rename_atomic(&part, dest) {
        if let Err(cleanup) = cleanup_file(&part) {
            return Err(CatalogError::Io(format!("commit {}: {e}; {cleanup}", dest.display())));
        }
        return Err(CatalogError::Io(format!("commit {}: {e}", dest.display())));
    }
    Ok(DownloadStats { bytes, sha256: actual })
}

fn cleanup_file(path: &Path) -> Result<(), CatalogError> {
    match remove_file_retry(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CatalogError::Io(format!("cleanup {}: {e}", path.display()))),
    }
}

/// True when `err` is a transient Windows sharing/lock violation (`ERROR_ACCESS_DENIED` = 5,
/// `ERROR_SHARING_VIOLATION` = 32, `ERROR_LOCK_VIOLATION` = 33) or `Interrupted`.
pub(crate) fn is_transient_io_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Interrupted {
        return true;
    }
    #[cfg(windows)]
    {
        // 5 = ERROR_ACCESS_DENIED, 32 = ERROR_SHARING_VIOLATION, 33 = ERROR_LOCK_VIOLATION
        matches!(err.raw_os_error(), Some(5 | 32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Retry transient Windows file-locking/AV sharing violations with bounded exponential backoff.
pub(crate) fn retry_transient_io<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const DELAYS_MS: [u64; 6] = [10, 20, 40, 80, 160, 250];
    let mut attempt = 0usize;
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if is_transient_io_error(&e) && attempt < DELAYS_MS.len() => {
                std::thread::sleep(std::time::Duration::from_millis(DELAYS_MS[attempt]));
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// True when `meta` is a Windows reparse point (junction, symlink, mount point).
#[cfg(windows)]
pub(crate) fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// True when `meta` describes a regular file (never a symlink or Windows reparse point).
pub(crate) fn is_regular_meta(meta: &fs::Metadata) -> bool {
    meta.file_type().is_file() && !meta.file_type().is_symlink() && !is_reparse_point(meta)
}

/// Clear the read-only attribute on an existing regular non-reparse file (strictly Windows-only,
/// where `FILE_ATTRIBUTE_READONLY` blocks `DeleteFileW`/`MoveFileExW` without touching Unix modes).
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_if_regular(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if is_regular_meta(&meta) && meta.permissions().readonly() {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            if let Err(e) = fs::set_permissions(path, perms) {
                eprintln!("rastra: failed to clear readonly attribute on {}: {e}", path.display());
            }
        }
    }
}

#[cfg(not(windows))]
fn clear_readonly_if_regular(_path: &Path) {}

/// Remove a file with transient Windows sharing/access-denied retries.
pub(crate) fn remove_file_retry(path: &Path) -> std::io::Result<()> {
    let mut cleared_readonly = false;
    retry_transient_io(|| {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if !cleared_readonly && e.kind() == std::io::ErrorKind::PermissionDenied => {
                cleared_readonly = true;
                clear_readonly_if_regular(path);
                fs::remove_file(path)
            }
            Err(e) => Err(e),
        }
    })
}

/// Atomically rename `src` over `dst` with transient Windows sharing/access-denied retries.
pub(crate) fn rename_atomic(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut cleared_readonly = false;
    retry_transient_io(|| {
        match fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(e) if !cleared_readonly && e.kind() == std::io::ErrorKind::PermissionDenied => {
                cleared_readonly = true;
                clear_readonly_if_regular(dst);
                fs::rename(src, dst)
            }
            Err(e) => Err(e),
        }
    })
}

/// Configure `OpenOptions` to avoid following symlinks / Windows reparse points on open.
pub(crate) fn configure_no_follow(opts: &mut OpenOptions) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NOFOLLOW: i32 = 0x0100;
        opts.custom_flags(O_NOFOLLOW);
    }
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "x86")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NOFOLLOW: i32 = 0x20000;
        opts.custom_flags(O_NOFOLLOW);
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux aarch64 `<asm-generic/fcntl.h>`: O_NOFOLLOW = 0o0100000 = 0x8000 (0x10000 is O_DIRECT).
        const O_NOFOLLOW: i32 = 0x8000;
        opts.custom_flags(O_NOFOLLOW);
    }
}

/// Open an existing file for reading without following symlinks/reparse points, with transient
/// Windows retry. Caller must still inspect `file.metadata()` via [`is_regular_meta`] (on Windows
/// `FILE_FLAG_OPEN_REPARSE_POINT` opens the reparse point handle itself so the caller can reject it
/// with zero TOCTOU).
pub(crate) fn open_no_follow_read(path: &Path) -> std::io::Result<File> {
    retry_transient_io(|| {
        let mut opts = OpenOptions::new();
        opts.read(true);
        configure_no_follow(&mut opts);
        opts.open(path)
    })
}

/// Deterministic `.part` path for a destination file.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// Process-unique temporary tag (`<pid>.<seq>.<nanos_hex>`) for atomic write-then-rename temp
/// files, immune to Windows PID reuse across crashes.
pub fn unique_temp_tag() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!("{}.{}.{:x}", std::process::id(), seq, nanos)
}

/// Process-unique `.part` path next to `dest`, preventing cross-thread temp-file collisions.
pub fn unique_part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(format!(".{}.part", unique_temp_tag()));
    PathBuf::from(os)
}

/// Stream-hash a file on disk and return `(bytes, sha256_hex)`.
pub fn hash_file(path: &Path) -> Result<(u64, String), CatalogError> {
    let mut file = open_no_follow_read(path)?;
    let meta = file.metadata()?;
    if !is_regular_meta(&meta) {
        return Err(CatalogError::Io(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok((total, hasher.finalize_hex()))
}

/// Verify a file against an expected SHA-256 and byte size cap through a single open handle
/// (no TOCTOU between metadata check and streaming hash).
pub fn verify_file(path: &Path, expected_sha256: &str, max_bytes: u64) -> Result<u64, CatalogError> {
    let file = open_no_follow_read(path)?;
    let meta = file.metadata()?;
    if !is_regular_meta(&meta) {
        return Err(CatalogError::Io(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    if meta.len() > max_bytes {
        return Err(CatalogError::SizeCap { cap: max_bytes, got: meta.len() });
    }
    let mut limited = file.take(max_bytes.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err(CatalogError::SizeCap { cap: max_bytes, got: total });
        }
        hasher.update(&buf[..n]);
    }
    let actual = hasher.finalize_hex();
    if actual != expected_sha256 {
        return Err(CatalogError::HashMismatch { expected: expected_sha256.to_string(), actual });
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::sha256_hex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bp-catalog-fetch-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn caps_by_kind() {
        assert_eq!(size_cap_for_kind("image").unwrap(), 64 * 1024 * 1024);
        assert_eq!(size_cap_for_kind("video").unwrap(), 256 * 1024 * 1024);
        assert!(size_cap_for_kind("shader").is_err());
    }

    #[test]
    fn verified_download_commits_atomically() {
        let dir = temp_dir("ok");
        let body = vec![42u8; 70_000];
        let hash = sha256_hex(&body);
        let url = "https://images.metmuseum.org/x.jpg";
        let mut f = MemoryFetcher::default();
        f.insert(url, 200, body.clone());
        let dest = dir.join("object.jpg");
        let stats = download_verified(&mut f, &FetchRequest::get(url, IMAGE_MAX_BYTES), &hash, &dest).unwrap();
        assert_eq!(stats.bytes, 70_000);
        assert_eq!(stats.sha256, hash);
        assert!(dest.exists());
        assert!(!part_path(&dest).exists());
        assert_eq!(verify_file(&dest, &hash, IMAGE_MAX_BYTES).unwrap(), 70_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hash_mismatch_leaves_no_destination_or_part() {
        let dir = temp_dir("mismatch");
        let body = b"evil bytes".to_vec();
        let url = "https://images.metmuseum.org/x.jpg";
        let mut f = MemoryFetcher::default();
        f.insert(url, 200, body);
        let dest = dir.join("object.jpg");
        let err = download_verified(&mut f, &FetchRequest::get(url, IMAGE_MAX_BYTES), &"a".repeat(64), &dest).unwrap_err();
        assert!(matches!(err, CatalogError::HashMismatch { .. }));
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_cap_and_http_status_rejected() {
        let dir = temp_dir("cap");
        let url = "https://images.metmuseum.org/x.jpg";
        let mut f = MemoryFetcher::default();
        f.insert(url, 200, vec![0u8; 100]);
        let err = download_verified(&mut f, &FetchRequest::get(url, 10), &"a".repeat(64), &dir.join("a.jpg")).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
        let mut f = MemoryFetcher::default();
        f.insert(url, 404, Vec::new());
        let err = download_verified(&mut f, &FetchRequest::get(url, 10), &"a".repeat(64), &dir.join("a.jpg")).unwrap_err();
        assert!(matches!(err, CatalogError::Fetch(_)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_request_debug_redacts_api_key() {
        let req = FetchRequest::get("https://wallhaven.cc/api/v1/search?q=id:1", 4096)
            .with_header("Accept", "application/json")
            .with_header("X-API-Key", "super_secret_token_12345")
            .with_header("x-api-key", "lowercase_secret_67890");
        let dbg = format!("{req:?}");
        assert!(!dbg.contains("super_secret_token_12345"), "leaked key in Debug: {dbg}");
        assert!(!dbg.contains("lowercase_secret_67890"), "leaked lowercase key in Debug: {dbg}");
        assert!(dbg.contains("<redacted>"));
        assert!(dbg.contains("application/json"));
    }

    #[test]
    fn fetch_response_debug_redacts_final_url_and_summarizes_body() {
        let resp = FetchResponse {
            status: 200,
            body: vec![1u8, 2, 3, 4],
            final_url: "https://pixabay.com/api/?key=SECRET_VALUE_123&q=space".into(),
        };
        let dbg = format!("{resp:?}");
        assert!(!dbg.contains("SECRET_VALUE_123"), "leaked key in Debug: {dbg}");
        assert!(dbg.contains("[REDACTED]"), "{dbg}");
        assert!(dbg.contains("body_len: 4"), "{dbg}");
        assert!(!dbg.contains("[1, 2, 3"), "body must not be dumped: {dbg}");
    }

    #[test]
    fn download_verified_cleans_part_on_rename_error_and_refuses_existing_dest_part() {
        let dir = temp_dir("rename_err");
        let body = b"valid-payload".to_vec();
        let hash = sha256_hex(&body);
        let url = "https://images.metmuseum.org/x.jpg";
        let mut f = MemoryFetcher::default();
        f.insert(url, 200, body.clone());
        // Making `dest` an existing non-empty directory forces fs::rename to fail cross-platform.
        let dest = dir.join("blocked_dir");
        fs::create_dir_all(dest.join("child")).unwrap();
        let err = download_verified(&mut f, &FetchRequest::get(url, IMAGE_MAX_BYTES), &hash, &dest)
            .unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        let leftover_parts = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().ends_with(".part"));
        assert!(!leftover_parts, "failed rename must not leave .part behind");

        // fetch_to_file uses create_new and refuses to overwrite an existing file.
        let existing = dir.join("preexisting.part");
        fs::write(&existing, b"keep").unwrap();
        let err = f
            .fetch_to_file(&FetchRequest::get(url, IMAGE_MAX_BYTES), &existing)
            .unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)));
        assert_eq!(fs::read(&existing).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&dir);
    }
}
