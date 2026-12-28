//! `bp-catalog`: legally-clean `MIT` 4K/8K open content platform for Rastra `v2.1.0`.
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
    download_verified, hash_file, size_cap_for_kind, verify_file, FetchFileResponse, FetchRequest,
    FetchResponse, HttpFetcher, IMAGE_MAX_BYTES, VIDEO_MAX_BYTES,
};
pub use index::{
    builtin_index, index_v2, load_manifest, validate_entry, Entry, Index, ManifestEndpoints,
    ManifestSource, Signature, SignatureVerifier, VerifiedSummary, COLLECTIONS, INDEX_SCHEMA,
};
pub use license::{is_license_allowed, license_rejection_reason, Origin};

/// Crate version string.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Maximum content rating admitted by a discovery request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentPurity {
    /// Family-friendly content only.
    #[default]
    Sfw,
    /// Also include suggestive content.
    Sketchy,
    /// Also include explicit content, subject to source-specific restrictions.
    Nsfw,
}

/// Rating of one result, independent of the requested maximum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentRating {
    /// Family-friendly content.
    #[default]
    Sfw,
    /// Suggestive content.
    Sketchy,
    /// Explicit content.
    Nsfw,
}

impl ContentPurity {
    /// Whether this request admits the given rating.
    pub const fn allows(self, rating: ContentRating) -> bool {
        match rating {
            ContentRating::Sfw => true,
            ContentRating::Sketchy => !matches!(self, Self::Sfw),
            ContentRating::Nsfw => matches!(self, Self::Nsfw),
        }
    }

    /// Stable configuration value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sfw => "sfw",
            Self::Sketchy => "sketchy",
            Self::Nsfw => "nsfw",
        }
    }
}

impl std::str::FromStr for ContentPurity {
    type Err = CatalogError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "sfw" => Ok(Self::Sfw),
            "sketchy" => Ok(Self::Sketchy),
            "nsfw" => Ok(Self::Nsfw),
            _ => Err(CatalogError::Invalid("unknown content purity".into())),
        }
    }
}

/// Additional v2.1 wallpaper sources available alongside the built-in catalog and Wallhaven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtraSourceKind {
    /// Alpha Coders API v4.0 (free personal BYOK API key; all 6 wallpaper categories).
    AlphaCoders,
    /// Konachan (zero-key opt-in community anime & scenery wallpaper board).
    Konachan,
    /// Poly Haven API (zero-key built-in `CC0-1.0` 6K–8K rectilinear backplates).
    PolyHaven,
    /// ESA/Webb + ESA/Hubble + ESO RSS 2.0 feeds (zero-key built-in `CC-BY-4.0` space imagery).
    SpaceFeeds,
}

impl ExtraSourceKind {
    /// All four v2.1 extra content sources in canonical display order.
    pub const ALL: [Self; 4] = [
        Self::PolyHaven,
        Self::SpaceFeeds,
        Self::AlphaCoders,
        Self::Konachan,
    ];

    /// Stable lowercase identifier for UI state, IPC, and config serialization.
    pub fn id(self) -> &'static str {
        match self {
            Self::AlphaCoders => "alphacoders",
            Self::Konachan => "konachan",
            Self::PolyHaven => "polyhaven",
            Self::SpaceFeeds => "space_feeds",
        }
    }

    /// Human-readable display name for Library source tabs.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::AlphaCoders => "Alpha Coders",
            Self::Konachan => "Konachan",
            Self::PolyHaven => "Poly Haven",
            Self::SpaceFeeds => "ESA / ESO Space",
        }
    }

    /// True when the source requires a user-supplied personal API key (BYOK).
    pub fn requires_api_key(self) -> bool {
        matches!(self, Self::AlphaCoders)
    }

    /// True when the source carries third-party community copyrights and requires explicit opt-in.
    pub fn requires_opt_in(self) -> bool {
        matches!(self, Self::AlphaCoders | Self::Konachan)
    }

    /// True when every returned item uses an MIT-safe built-in whitelist license (`CC0-1.0`/`CC-BY-4.0`).
    pub fn is_builtin_mit_safe(self) -> bool {
        matches!(self, Self::PolyHaven | Self::SpaceFeeds)
    }

    /// Concise license policy label for UI badges.
    pub fn license_summary(self) -> &'static str {
        match self {
            Self::AlphaCoders => connectors::alphacoders::ALPHACODERS_LICENSE,
            Self::Konachan => connectors::konachan::KONACHAN_LICENSE,
            Self::PolyHaven => connectors::polyhaven::POLYHAVEN_LICENSE,
            Self::SpaceFeeds => connectors::space_feeds::SPACE_LICENSE,
        }
    }

    /// Mandatory UI attribution banner required by the source's API/license terms, if any.
    pub fn required_attribution_banner(self) -> Option<&'static str> {
        match self {
            Self::PolyHaven => Some(connectors::polyhaven::POLYHAVEN_CREDIT),
            Self::SpaceFeeds => {
                Some("Credit: ESA/Webb, NASA & CSA; ESA/Hubble & NASA; ESO (CC-BY-4.0)")
            }
            Self::AlphaCoders | Self::Konachan => None,
        }
    }
}

/// Unified paginated discovery page returned by any v2.1 extra source connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePage {
    /// Connector that produced this page.
    pub source: ExtraSourceKind,
    /// Normalized wallpaper items ready for Library cards and verified caching.
    pub items: Vec<connectors::byok::ByokItem>,
    /// 1-based page number.
    pub page: u16,
    /// True when a subsequent page is likely available.
    pub has_more: bool,
    /// Total matching items/sets when known by the source.
    pub total: Option<u64>,
}

/// Unified query parameters for [`ExtraSourceDiscovery::fetch_page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraSourceQuery {
    /// Optional search query or tag filter (empty = curated/top browse feed).
    pub query: String,
    /// 1-based page number (clamped to `>= 1`).
    pub page: u16,
    /// Requested items (or Poly Haven sets) per page (`0` uses each connector's default).
    pub per_page: u16,
    /// Maximum rating for community content. Defaults to SFW.
    pub purity: ContentPurity,
    /// When `true` and `purity == ContentPurity::Nsfw`, admit only explicit (`ContentRating::Nsfw`) items.
    pub nsfw_only: bool,
}

impl Default for ExtraSourceQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            page: 1,
            per_page: 0,
            purity: ContentPurity::Sfw,
            nsfw_only: false,
        }
    }
}

impl ExtraSourceQuery {
    /// Construct a query for `text` at 1-based `page`.
    pub fn new(text: impl Into<String>, page: u16) -> Self {
        Self {
            query: text.into(),
            page: page.max(1),
            ..Self::default()
        }
    }

    /// Select the maximum content rating for this request.
    pub fn with_purity(mut self, purity: ContentPurity) -> Self {
        self.purity = purity;
        if purity != ContentPurity::Nsfw {
            self.nsfw_only = false;
        }
        self
    }

    /// Restrict results strictly to `ContentRating::Nsfw` items when `purity == ContentPurity::Nsfw`.
    pub fn with_nsfw_only(mut self, nsfw_only: bool) -> Self {
        self.nsfw_only = nsfw_only && self.purity == ContentPurity::Nsfw;
        self
    }

    /// Set a custom per-page limit.
    pub fn with_per_page(mut self, per_page: u16) -> Self {
        self.per_page = per_page;
        self
    }
}

/// Runtime credentials and opt-in switches for [`ExtraSourceDiscovery`].
/// `Debug` strictly redacts `alphacoders_api_key`.
#[derive(Clone, Default)]
pub struct ExtraSourceConfig {
    /// Optional user-supplied Alpha Coders API v4.0 personal key.
    pub alphacoders_api_key: Option<String>,
    /// Explicit opt-in flag for Konachan (`Unverified Community Source`).
    pub konachan_opt_in: bool,
    /// Image variant for ESA/Webb/Hubble/ESO space feeds (`Large` 4K–16K or `Wallpaper5`).
    pub space_variant: connectors::space_feeds::SpaceImageVariant,
}

impl std::fmt::Debug for ExtraSourceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtraSourceConfig")
            .field(
                "alphacoders_api_key",
                &self.alphacoders_api_key.as_ref().map(|_| "<redacted>"),
            )
            .field("konachan_opt_in", &self.konachan_opt_in)
            .field("space_variant", &self.space_variant)
            .finish()
    }
}

/// Stateful unified discovery facade over all four v2.1 extra sources (`AlphaCoders`,
/// `Konachan`, `PolyHaven`, `SpaceFeeds`). Holds in-memory TTL caches for Poly Haven and
/// observatory RSS feeds while enforcing rate-limit and opt-in policies.
#[derive(Debug, Default)]
pub struct ExtraSourceDiscovery {
    config: ExtraSourceConfig,
    polyhaven: connectors::polyhaven::PolyHavenClient,
    space_feeds: connectors::space_feeds::SpaceFeedsClient,
    alphacoders_limiter:
        Option<std::sync::Arc<std::sync::Mutex<connectors::alphacoders::AlphaCodersRateLimiter>>>,
}

impl ExtraSourceDiscovery {
    /// Construct a new discovery facade with the given opt-in and BYOK configuration.
    pub fn new(config: ExtraSourceConfig) -> Self {
        Self {
            config,
            polyhaven: connectors::polyhaven::PolyHavenClient::new(),
            space_feeds: connectors::space_feeds::SpaceFeedsClient::new(),
            alphacoders_limiter: None,
        }
    }

    /// Bind an isolated Alpha Coders rate limiter (useful for per-pool quotas or deterministic tests).
    pub fn with_alphacoders_limiter(
        mut self,
        limiter: std::sync::Arc<std::sync::Mutex<connectors::alphacoders::AlphaCodersRateLimiter>>,
    ) -> Self {
        self.alphacoders_limiter = Some(limiter);
        self
    }

    /// Update or clear the user's personal Alpha Coders API key.
    pub fn set_alphacoders_key(&mut self, api_key: Option<String>) {
        self.config.alphacoders_api_key = api_key;
    }

    /// Update the explicit user opt-in switch for Konachan.
    pub fn set_konachan_opt_in(&mut self, opt_in: bool) {
        self.config.konachan_opt_in = opt_in;
    }

    /// Update the image variant returned for ESA/Webb/Hubble/ESO feeds.
    pub fn set_space_variant(&mut self, variant: connectors::space_feeds::SpaceImageVariant) {
        self.config.space_variant = variant;
    }

    /// Clear cached Poly Haven and Space RSS metadata.
    pub fn clear_caches(&mut self) {
        self.polyhaven.clear_cache();
        self.space_feeds.clear_cache();
    }

    fn alphacoders_client(
        &self,
    ) -> Result<connectors::alphacoders::AlphaCodersClient, CatalogError> {
        let key = self.config.alphacoders_api_key.as_deref().ok_or_else(|| {
            CatalogError::License("Alpha Coders requires a personal BYOK API key".into())
        })?;
        match &self.alphacoders_limiter {
            Some(limiter) => {
                connectors::alphacoders::AlphaCodersClient::with_limiter(key, limiter.clone())
            }
            None => connectors::alphacoders::AlphaCodersClient::new(key),
        }
    }

    /// Fetch one normalized Alpha Coders [`SourcePage`] through an explicit header-aware
    /// [`connectors::alphacoders::AlphaCodersTransport`].
    pub fn fetch_alphacoders_with_transport(
        &self,
        transport: &mut dyn connectors::alphacoders::AlphaCodersTransport,
        query: &ExtraSourceQuery,
    ) -> Result<SourcePage, CatalogError> {
        let page = query.page.max(1);
        let trimmed = query.query.trim();
        let client = self
            .alphacoders_client()?
            .with_purity(query.purity)
            .with_nsfw_only(query.purity == ContentPurity::Nsfw && query.nsfw_only);
        if trimmed.is_empty() {
            client.contents_with_transport(
                transport,
                connectors::alphacoders::AlphaCodersSort::HighestRated,
                page,
            )
        } else {
            client.search_with_transport(transport, trimmed, page)
        }
    }

    /// Fetch one normalized [`SourcePage`] from any of the four v2.1 extra sources.
    pub fn fetch_page(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        source: ExtraSourceKind,
        query: &ExtraSourceQuery,
    ) -> Result<SourcePage, CatalogError> {
        let page = query.page.max(1);
        let trimmed = query.query.trim();
        match source {
            ExtraSourceKind::AlphaCoders => {
                let client = self
                    .alphacoders_client()?
                    .with_purity(query.purity)
                    .with_nsfw_only(query.purity == ContentPurity::Nsfw && query.nsfw_only);
                if trimmed.is_empty() {
                    client.contents(
                        fetcher,
                        connectors::alphacoders::AlphaCodersSort::HighestRated,
                        page,
                    )
                } else {
                    client.search(fetcher, trimmed, page)
                }
            }
            ExtraSourceKind::Konachan => {
                let client =
                    connectors::konachan::KonachanClient::new(self.config.konachan_opt_in)?;
                let mut kq = connectors::konachan::KonachanQuery::new_with_purity(
                    trimmed,
                    page,
                    query.purity,
                )
                .with_nsfw_only(query.purity == ContentPurity::Nsfw && query.nsfw_only);
                if query.per_page > 0 {
                    kq = kq.with_limit(query.per_page);
                }
                Ok(client.fetch(fetcher, &kq)?.into_source_page())
            }
            ExtraSourceKind::PolyHaven => {
                let sets_per_page = if query.per_page > 0 {
                    query.per_page
                } else {
                    connectors::polyhaven::DEFAULT_SETS_PER_PAGE
                };
                self.polyhaven.fetch_page(
                    fetcher,
                    trimmed,
                    page,
                    sets_per_page,
                    connectors::polyhaven::DEFAULT_SHOTS_PER_SET,
                )
            }
            ExtraSourceKind::SpaceFeeds => {
                let per_page = if query.per_page > 0 { query.per_page } else { 24 };
                self.space_feeds.fetch_page(
                    fetcher,
                    &connectors::space_feeds::SpaceObservatory::ALL,
                    trimmed,
                    page,
                    per_page,
                    self.config.space_variant,
                )
            }
        }
    }
}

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
    use std::str::FromStr;

    #[test]
    fn purity_defaults_roundtrip_and_rating_limits() {
        assert_eq!(ExtraSourceQuery::default().purity, ContentPurity::Sfw);
        assert_eq!(ExtraSourceQuery::new("x", 1).purity, ContentPurity::Sfw);
        assert_eq!(ContentRating::default(), ContentRating::Sfw);
        let ratings = [
            ContentRating::Sfw,
            ContentRating::Sketchy,
            ContentRating::Nsfw,
        ];
        for (i, purity) in [
            ContentPurity::Sfw,
            ContentPurity::Sketchy,
            ContentPurity::Nsfw,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(ContentPurity::from_str(purity.as_str()).unwrap(), purity);
            for (j, rating) in ratings.into_iter().enumerate() {
                assert_eq!(purity.allows(rating), j <= i);
            }
        }
        assert!("unknown".parse::<ContentPurity>().is_err());
    }

    #[test]
    fn policy_summary_lists_whitelist() {
        let s = policy_summary();
        assert!(s.contains("US-PD"));
        assert!(s.contains("CC0-1.0"));
        assert!(s.contains("CC-BY-SA*"));
        assert!(s.contains("Pexels"));
    }

    #[test]
    fn version_matches_cargo_pkg() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    }
}
