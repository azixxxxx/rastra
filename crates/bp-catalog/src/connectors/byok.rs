//! Optional user-BYOK connectors: Pixabay (user API key) and off-by-default opt-in Wallhaven
//! (`Unverified Community Source`). Neither source is ever part of the built-in catalog.

use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{encode_query, is_allowed_host, is_pixabay_asset_url};
pub use crate::{ContentPurity, ContentRating};

/// License label for Pixabay BYOK results.
pub const PIXABAY_LICENSE: &str = "Pixabay Content License";
/// License label for opt-in Wallhaven results.
pub const WALLHAVEN_LICENSE: &str = "Wallhaven Unverified";
/// Source label for Wallhaven results.
pub const WALLHAVEN_SOURCE: &str = "Wallhaven (Unverified Community Source)";

/// One BYOK result. Never inserted into `catalog/v1/index.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByokItem {
    /// Source-local id.
    pub id: String,
    /// Title/tags.
    pub title: String,
    /// Master asset URL.
    pub master_url: String,
    /// Thumbnail URL.
    pub thumb_url: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Source label.
    pub source: String,
    /// Source page URL.
    pub page_url: String,
    /// License class label.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Content classification reported or inferred by the connector.
    pub rating: ContentRating,
    /// Origin.
    pub origin: Origin,
}

/// Highest rating indicated by whole tag components. A forbidden marker
/// rejects the row outright, even when it follows an explicit marker.
pub(super) fn marker_rating(text: &str) -> Option<ContentRating> {
    let lower = text.to_ascii_lowercase();
    let mut rating = ContentRating::Sfw;
    let mut previous = "";
    for token in lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        let marker = match token {
            "loli" | "lolicon" | "shota" | "shotacon" | "cub" | "child" | "children"
            | "underage" | "minor" | "gore" | "guro" | "scat" | "bestiality" | "zoophilia"
            | "rape" | "incest" => return None,
            "nsfw" | "explicit" | "hentai" | "nude" | "nudity" | "r18" | "ero" => {
                ContentRating::Nsfw
            }
            "18" if previous == "r" => ContentRating::Nsfw,
            "ecchi" | "questionable" | "sketchy" => ContentRating::Sketchy,
            _ => ContentRating::Sfw,
        };
        rating = rating.max(marker);
        previous = token;
    }
    Some(rating)
}

/// Validate a Pixabay API key shape (never logged, never persisted in the catalog).
pub fn validate_pixabay_key(key: &str) -> Result<(), CatalogError> {
    if (10..=96).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        Ok(())
    } else {
        Err(CatalogError::Invalid("invalid Pixabay API key format".into()))
    }
}

/// Pixabay search URL restricted to large photos.
pub fn pixabay_url(key: &str, query: &str, page: u16, per_page: u16) -> Result<String, CatalogError> {
    validate_pixabay_key(key)?;
    Ok(format!(
        "https://pixabay.com/api/?key={}&q={}&image_type=photo&min_width=3840&min_height=2160&safesearch=true&page={}&per_page={}",
        encode_query(key),
        encode_query(query),
        page.max(1),
        per_page.clamp(3, 200)
    ))
}

/// Scale `(width, height)` proportionally so the longest edge does not exceed `max_edge`.
fn scale_to_max_edge(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest == 0 || longest <= max_edge {
        return (width, height);
    }
    let scale = |v: u32| -> u32 {
        ((u64::from(v) * u64::from(max_edge)) / u64::from(longest)).min(u64::from(u32::MAX)) as u32
    };
    (scale(width), scale(height))
}

/// Parse a Pixabay API response into BYOK items.
pub fn parse_pixabay(body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
    let root = json::parse(body)?;
    let hits = root
        .get("hits")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("Pixabay response missing hits".into()))?;
    let mut out = Vec::new();
    for hit in hits {
        let Some(id) = hit.get("id").and_then(Value::as_u64) else { continue };
        let orig_width = hit.get("imageWidth").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let orig_height = hit.get("imageHeight").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        // Select the asset variant BEFORE validating/recording dimensions: `imageURL` is the
        // original master, while `fullHDURL` and `largeImageURL` are capped at 1920px / 1280px.
        let (master_url, width, height) = if let Some(url) =
            hit.str_field("imageURL").filter(|u| is_pixabay_asset_url(u))
        {
            (url, orig_width, orig_height)
        } else if let Some(url) =
            hit.str_field("fullHDURL").filter(|u| is_pixabay_asset_url(u))
        {
            let (w, h) = scale_to_max_edge(orig_width, orig_height, 1920);
            (url, w, h)
        } else if let Some(url) =
            hit.str_field("largeImageURL").filter(|u| is_pixabay_asset_url(u))
        {
            let (w, h) = scale_to_max_edge(orig_width, orig_height, 1280);
            (url, w, h)
        } else {
            continue;
        };
        if width < crate::index::MIN_WIDTH || height < crate::index::MIN_HEIGHT {
            continue;
        }
        let thumb = hit
            .str_field("previewURL")
            .filter(|u| is_pixabay_asset_url(u))
            .unwrap_or(master_url);
        let tags = hit.str_field("tags").unwrap_or("Pixabay photo");
        let page_url = hit.str_field("pageURL").unwrap_or("");
        let page_url = if is_allowed_host(page_url, &["pixabay.com"]) { page_url } else { "" };
        out.push(ByokItem {
            id: format!("pixabay-{id}"),
            title: tags.to_string(),
            master_url: master_url.to_string(),
            thumb_url: thumb.to_string(),
            width,
            height,
            source: "Pixabay (BYOK)".to_string(),
            page_url: page_url.to_string(),
            license: PIXABAY_LICENSE.to_string(),
            attribution: format!("{tags} - Pixabay contributor ({id})"),
            rating: ContentRating::Sfw,
            origin: Origin::ByokPixabay,
        });
    }
    Ok(out)
}

/// Run a Pixabay BYOK search over the injected fetcher.
pub fn pixabay_search(
    fetcher: &mut dyn HttpFetcher,
    key: &str,
    query: &str,
    page: u16,
) -> Result<Vec<ByokItem>, CatalogError> {
    let url = pixabay_url(key, query, page, 20)?;
    const MAX_PIXABAY_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
    let resp = fetcher
        .fetch(&FetchRequest::get(&url, MAX_PIXABAY_RESPONSE_BYTES))
        .map_err(|err| {
            let safe = crate::connectors::alphacoders::sanitize_error_text(&err.to_string(), key);
            CatalogError::Fetch(if safe.is_empty() {
                "pixabay: transport failed".into()
            } else {
                format!("pixabay: {safe}")
            })
        })?;
    if resp.status != 200 {
        return Err(CatalogError::Fetch(format!("pixabay: HTTP {}", resp.status)));
    }
    if resp.body.len() as u64 > MAX_PIXABAY_RESPONSE_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_PIXABAY_RESPONSE_BYTES,
            got: resp.body.len() as u64,
        });
    }
    parse_pixabay(&resp.body)
}

/// SFW Wallhaven URL. The compatibility key argument is deliberately ignored.
pub fn wallhaven_url(query: &str, page: u16, _api_key: Option<&str>) -> String {
    super::wallhaven::legacy_query(query, page).url()
}

/// Parse unqueried General SFW results (4K+, 16:9). Use Client for search proofs.
pub fn parse_wallhaven(body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
    super::wallhaven::parse_legacy(body)
}

/// Run an opt-in Wallhaven search using the original synchronous transport.
pub fn wallhaven_search(
    fetcher: &mut dyn HttpFetcher,
    opt_in: bool,
    query: &str,
    page: u16,
    api_key: Option<&str>,
) -> Result<Vec<ByokItem>, CatalogError> {
    super::wallhaven::legacy_search(fetcher, opt_in, query, page, api_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;

    #[test]
    fn pixabay_key_and_parse() {
        assert!(validate_pixabay_key("12345678-abcdef").is_ok());
        assert!(validate_pixabay_key("short").is_err());
        assert!(validate_pixabay_key("bad key!").is_err());
        let body = br#"{"total":2,"hits":[{"id":42,"pageURL":"https://pixabay.com/photos/x-42/","tags":"alps, mist","previewURL":"https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg","imageURL":"https://cdn.pixabay.com/photo/2020/01/01/x.jpg","fullHDURL":"https://cdn.pixabay.com/photo/2020/01/01/x_1920.jpg","imageWidth":3840,"imageHeight":2160},{"id":43,"imageWidth":1920,"imageHeight":1080,"imageURL":"https://cdn.pixabay.com/photo/2020/01/01/small.jpg"}]}"#;
        let items = parse_pixabay(body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].origin, Origin::ByokPixabay);
        assert_eq!(items[0].license, PIXABAY_LICENSE);
        assert_eq!(items[0].width, 3840);
        assert!(items[0].master_url.ends_with("/x.jpg"));
    }

    #[test]
    fn wallhaven_requires_opt_in_and_filters_small() {
        let mut fetcher = MemoryFetcher::default();
        let url = wallhaven_url("mountains", 1, None);
        fetcher.insert(
            &url,
            200,
            br#"{"data":[{"id":"abc123","category":"general","purity":"sfw","url":"https://wallhaven.cc/w/abc123","path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","thumbs":{"large":"https://th.wallhaven.cc/lg/ab/abc123.jpg"},"dimension_x":3840,"dimension_y":2160},{"id":"small","category":"general","purity":"sfw","url":"https://wallhaven.cc/w/small","path":"https://w.wallhaven.cc/full/aa/small.jpg","dimension_x":1920,"dimension_y":1080}]}"#.to_vec(),
        );
        fetcher.insert(
            "https://wallhaven.cc/api/v1/w/abc123",
            200,
            br#"{"data":{"id":"abc123","category":"general","purity":"sfw","path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","thumbs":{"large":"https://th.wallhaven.cc/lg/ab/abc123.jpg"},"dimension_x":3840,"dimension_y":2160,"tags":[{"name":"mountains"}]}}"#.to_vec(),
        );
        let err = wallhaven_search(&mut fetcher, false, "mountains", 1, None).unwrap_err();
        assert!(matches!(err, CatalogError::License(_)));
        let items = wallhaven_search(&mut fetcher, true, "mountains", 1, None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].origin, Origin::OptInWallhaven);
        assert_eq!(items[0].source, WALLHAVEN_SOURCE);
        assert_eq!(items[0].license, WALLHAVEN_LICENSE);
    }

    #[test]
    fn pixabay_url_builder_encodes_query() {
        let url = pixabay_url("12345678-abcdef", "swiss alps", 2, 20).unwrap();
        assert!(url.contains("q=swiss%20alps"));
        assert!(url.contains("min_width=3840"));
        assert!(!url.contains("safesecret"));
    }

    #[test]
    fn pixabay_accepts_documented_get_urls_and_rejects_downscaled_fallbacks() {
        // Official documented live shape: masters served from https://pixabay.com/get/...
        let body = br#"{"total":3,"hits":[
            {"id":100,"pageURL":"https://pixabay.com/photos/x-100/","tags":"alps, mist",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg",
             "imageURL":"https://pixabay.com/get/ed6a9364a9fd0a76647.jpg",
             "fullHDURL":"https://pixabay.com/get/ed6a9369fd0a76647_1920.jpg",
             "largeImageURL":"https://pixabay.com/get/ed6a99fd0a76647_1280.jpg",
             "imageWidth":3840,"imageHeight":2160},
            {"id":101,"pageURL":"https://pixabay.com/photos/y-101/","tags":"only large",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/y_150.jpg",
             "largeImageURL":"https://pixabay.com/get/onlylarge_1280.jpg",
             "imageWidth":3840,"imageHeight":2160},
            {"id":102,"pageURL":"https://pixabay.com/photos/z-102/","tags":"only fullhd",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/z_150.jpg",
             "fullHDURL":"https://pixabay.com/get/onlyfullhd_1920.jpg",
             "imageWidth":3840,"imageHeight":2160}
        ]}"#;
        let items = parse_pixabay(body).unwrap();
        assert_eq!(items.len(), 1, "1280px/1920px fallbacks must not be advertised as 4K");
        assert_eq!(items[0].id, "pixabay-100");
        assert_eq!(items[0].master_url, "https://pixabay.com/get/ed6a9364a9fd0a76647.jpg");
        assert_eq!(items[0].thumb_url, "https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg");
        assert_eq!(items[0].width, 3840);
        assert_eq!(items[0].height, 2160);
    }

    #[test]
    fn pixabay_scales_fallback_dimensions_to_variant_max_edge() {
        assert_eq!(scale_to_max_edge(3840, 2160, 1280), (1280, 720));
        assert_eq!(scale_to_max_edge(3840, 2160, 1920), (1920, 1080));
        assert_eq!(scale_to_max_edge(1080, 1920, 1280), (720, 1280));
        assert_eq!(scale_to_max_edge(800, 600, 1280), (800, 600));
        assert_eq!(scale_to_max_edge(0, 0, 1280), (0, 0));
    }

    #[test]
    fn pixabay_search_redacts_key_and_enforces_body_cap() {
        struct LeakyFetcher;
        impl HttpFetcher for LeakyFetcher {
            fn fetch(&mut self, req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Err(CatalogError::Fetch(format!(
                    "TLS failed for {} with key={}",
                    req.url, "12345678-abcdef"
                )))
            }
        }
        let err = pixabay_search(&mut LeakyFetcher, "12345678-abcdef", "alps", 1).unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains("12345678-abcdef"), "leaked key in error: {msg}");

        struct BigFetcher;
        impl HttpFetcher for BigFetcher {
            fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Ok(crate::fetcher::FetchResponse {
                    status: 200,
                    body: vec![b' '; 2 * 1024 * 1024 + 1],
                    final_url: String::new(),
                })
            }
        }
        let err = pixabay_search(&mut BigFetcher, "12345678-abcdef", "alps", 1).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
    }
}
