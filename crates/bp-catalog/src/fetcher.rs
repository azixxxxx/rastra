//! Transport abstraction (`HttpFetcher` wired to inbox `NSURLSession`/`WinHTTP` in `bp-host`)
//! plus streaming SHA-256 verified atomic downloads.

use std::collections::BTreeMap;
use std::fs::{self, File};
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

fn header_is_sensitive(name: &str) -> bool {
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

/// Fetch `req.url`, stream bytes through SHA-256 into `<dest>.part`, verify the expected hash,
/// fsync, and atomically rename to `dest`. A failed download never leaves a partial `dest` file.
pub fn download_verified(
    fetcher: &mut dyn HttpFetcher,
    req: &FetchRequest,
    expected_sha256: &str,
    dest: &Path,
) -> Result<DownloadStats, CatalogError> {
    if !is_hex_lower(expected_sha256, 64) {
        return Err(CatalogError::Invalid("expected_sha256 must be 64 lowercase hex".into()));
    }
    let resp = fetcher.fetch(req)?;
    if resp.status != 200 {
        return Err(CatalogError::Fetch(format!(
            "{}: HTTP {}",
            crate::url::redact_url_for_log(&req.url),
            resp.status
        )));
    }
    let bytes = resp.body.len() as u64;
    if bytes > req.max_bytes {
        return Err(CatalogError::SizeCap { cap: req.max_bytes, got: bytes });
    }
    let part = unique_part_path(dest);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let write_result = (|| -> Result<String, CatalogError> {
        let mut file = File::create(&part)?;
        let mut hasher = Sha256::new();
        for chunk in resp.body.chunks(32 * 1024) {
            hasher.update(chunk);
            file.write_all(chunk)?;
        }
        file.sync_all()?;
        Ok(hasher.finalize_hex())
    })();
    let actual = match write_result {
        Ok(h) => h,
        Err(e) => {
            if let Err(cleanup) = cleanup_file(&part) {
                return Err(CatalogError::Io(format!("{e}; {cleanup}")));
            }
            return Err(e);
        }
    };
    if actual != expected_sha256 {
        cleanup_file(&part)?;
        return Err(CatalogError::HashMismatch { expected: expected_sha256.to_string(), actual });
    }
    fs::rename(&part, dest)?;
    Ok(DownloadStats { bytes, sha256: actual })
}

fn cleanup_file(path: &Path) -> Result<(), CatalogError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CatalogError::Io(format!("cleanup {}: {e}", path.display()))),
    }
}

/// Deterministic `.part` path for a destination file.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// Process-unique temporary tag (`<pid>.<seq>`) for atomic write-then-rename temp files.
pub fn unique_temp_tag() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}.{}", std::process::id(), seq)
}

/// Process-unique `.part` path next to `dest`, preventing cross-thread temp-file collisions.
pub fn unique_part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(format!(".{}.part", unique_temp_tag()));
    PathBuf::from(os)
}

/// Stream-hash a file on disk and return `(bytes, sha256_hex)`.
pub fn hash_file(path: &Path) -> Result<(u64, String), CatalogError> {
    let mut file = File::open(path)?;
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

/// Verify a file against an expected SHA-256 and byte size cap.
pub fn verify_file(path: &Path, expected_sha256: &str, max_bytes: u64) -> Result<u64, CatalogError> {
    let meta = fs::metadata(path)?;
    if meta.len() > max_bytes {
        return Err(CatalogError::SizeCap { cap: max_bytes, got: meta.len() });
    }
    let (bytes, actual) = hash_file(path)?;
    if actual != expected_sha256 {
        return Err(CatalogError::HashMismatch { expected: expected_sha256.to_string(), actual });
    }
    Ok(bytes)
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
}
