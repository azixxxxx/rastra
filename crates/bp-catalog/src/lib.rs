//! `bp-catalog`: legally-clean `MITNC-1.0` 4K/8K open content platform for Rastra `v1.1.0`.
//!
//! Zero external crates: strict JSON, SHA-256, LRU disk cache, connectors, and the
//! signed/verified `catalog/v1/index.json` schema are implemented in pure Rust over an
//! [`fetcher::HttpFetcher`] trait wired to inbox `NSURLSession`/`WinHTTP` in `bp-host`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod cache;
pub mod connectors;
pub mod error;
pub mod fetcher;
pub mod index;
pub mod json;
pub mod license;
pub mod search;
pub mod sha256;
pub mod url;

pub use cache::{
    buckets, format_status, CacheConfig, CacheMeta, CachePut, CachePutOutcome, CacheStatus,
    DiskCache, GcReport, DEFAULT_QUOTA_BYTES, MAX_QUOTA_BYTES, MIN_QUOTA_BYTES,
};
pub use error::CatalogError;
pub use fetcher::{
    download_verified, hash_file, size_cap_for_kind, verify_file, FetchRequest, FetchResponse,
    HttpFetcher, IMAGE_MAX_BYTES, VIDEO_MAX_BYTES,
};
pub use index::{
    builtin_index, index_v2, load_manifest, validate_entry, Entry, Index, ManifestEndpoints,
    ManifestSource, Signature, SignatureVerifier, VerifiedSummary, COLLECTIONS, INDEX_SCHEMA,
};
pub use license::{is_license_allowed, license_rejection_reason, Origin};

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Human-readable policy summary used by `rastra catalog --policy`.
pub fn policy_summary() -> String {
    let mut out = String::from("license_whitelist:");
    for (i, lic) in license::WHITELIST.iter().enumerate() {
        out.push_str(if i == 0 { " " } else { ", " });
        out.push_str(lic);
    }
    out.push_str("; rejected: CC-BY-SA*, CC BY-NC-SA*, NC, ND, Pexels, Unsplash (default catalog); cache quota 512 MiB..20 GiB (default 2 GiB); caps image 64 MiB / video 256 MiB");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_summary_lists_whitelist() {
        let s = policy_summary();
        assert!(s.contains("US-PD"));
        assert!(s.contains("CC0-1.0"));
        assert!(s.contains("CC-BY-SA*"));
        assert!(s.contains("Pexels"));
    }

    #[test]
    fn version_is_v1_1() {
        assert_eq!(VERSION, "1.1.0");
    }
}
