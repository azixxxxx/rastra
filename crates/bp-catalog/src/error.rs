//! Typed errors for catalog parsing, connectors, downloads, and cache operations.

use std::fmt;

/// Catalog subsystem error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// Malformed JSON payload.
    Json(crate::json::JsonError),
    /// Filesystem error with context.
    Io(String),
    /// Schema or value validation failure.
    Invalid(String),
    /// License policy rejection.
    License(String),
    /// URL policy rejection.
    Url(String),
    /// Transport failure reported by an [`crate::fetcher::HttpFetcher`].
    Fetch(String),
    /// SHA-256 verification mismatch.
    HashMismatch {
        /// Expected lowercase hex digest.
        expected: String,
        /// Observed lowercase hex digest.
        actual: String,
    },
    /// Payload exceeded the configured byte cap.
    SizeCap {
        /// Configured byte cap.
        cap: u64,
        /// Observed byte size.
        got: u64,
    },
    /// Signature or digest verification failure.
    Signature(String),
    /// Requested object is not present.
    NotFound(String),
    /// Operation was cancelled by the caller (generation edit or shutdown).
    Cancelled,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogError::Json(e) => write!(f, "json: {e}"),
            CatalogError::Io(m) => write!(f, "io: {m}"),
            CatalogError::Invalid(m) => write!(f, "invalid catalog: {m}"),
            CatalogError::License(m) => write!(f, "license rejected: {m}"),
            CatalogError::Url(m) => write!(f, "url rejected: {m}"),
            CatalogError::Fetch(m) => write!(f, "fetch failed: {m}"),
            CatalogError::HashMismatch { expected, actual } => {
                write!(f, "sha256 mismatch: expected {expected}, got {actual}")
            }
            CatalogError::SizeCap { cap, got } => {
                write!(f, "payload size {got} exceeds cap {cap}")
            }
            CatalogError::Signature(m) => write!(f, "signature rejected: {m}"),
            CatalogError::NotFound(m) => write!(f, "not found: {m}"),
            CatalogError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<crate::json::JsonError> for CatalogError {
    fn from(e: crate::json::JsonError) -> Self {
        CatalogError::Json(e)
    }
}

impl From<std::io::Error> for CatalogError {
    fn from(e: std::io::Error) -> Self {
        CatalogError::Io(e.to_string())
    }
}

impl From<std::str::Utf8Error> for CatalogError {
    fn from(e: std::str::Utf8Error) -> Self {
        CatalogError::Invalid(format!("invalid utf-8: {e}"))
    }
}
