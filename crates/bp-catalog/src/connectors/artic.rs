//! Art Institute of Chicago IIIF connector (`api.artic.edu`, 50k+ `CC0`, keyless).
//! All requests must carry the `AIC-User-Agent` header or the API answers 403.

use crate::connectors::{strip_html, truncate_utf8, Candidate};
use crate::error::CatalogError;
use crate::fetcher::FetchRequest;
use crate::json::{self, Value};
use crate::url::encode_query;

/// Required user agent for AIC API and IIIF requests.
pub const AIC_USER_AGENT: &str = "RastraCatalog/1.0 (+https://github.com/azixxxxx/rastra)";

/// Build a bounded request with the mandatory AIC headers.
pub fn request(url: &str, max_bytes: u64) -> FetchRequest {
    FetchRequest::get(url, max_bytes)
        .with_header("AIC-User-Agent", AIC_USER_AGENT)
        .with_header("User-Agent", AIC_USER_AGENT)
}

/// Public-domain artwork search URL (keyless).
pub fn search_url(query: &str, limit: u16) -> String {
    let fields = "id,title,image_id,is_public_domain,artist_display,date_display";
    format!(
        "https://api.artic.edu/api/v1/artworks/search?q={}&query%5Bterm%5D%5Bis_public_domain%5D=true&fields={}&limit={}",
        encode_query(query),
        fields,
        limit.clamp(1, 100)
    )
}

/// IIIF `info.json` URL for dimensions.
pub fn info_url(image_id: &str) -> String {
    format!("https://www.artic.edu/iiif/2/{image_id}/info.json")
}

/// IIIF master image URL at a requested width (AIC caps at the artwork's native width).
pub fn image_url(image_id: &str, width: u32) -> String {
    format!("https://www.artic.edu/iiif/2/{image_id}/full/{width},/0/default.jpg")
}

/// IIIF 480px thumbnail URL.
pub fn thumb_url(image_id: &str) -> String {
    image_url(image_id, 480)
}

/// One artwork parsed from the AIC search response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticItem {
    /// Artwork id.
    pub id: u64,
    /// Title.
    pub title: String,
    /// IIIF image id.
    pub image_id: String,
    /// Artist display line.
    pub artist: String,
    /// Date display.
    pub date: String,
}

/// Parse AIC `/api/v1/artworks/search` JSON.
pub fn parse_search(body: &[u8]) -> Result<Vec<ArticItem>, CatalogError> {
    let root = json::parse(body)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("AIC response missing data".into()))?;
    let mut out = Vec::new();
    for v in data {
        if v.get("is_public_domain").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(id) = v.get("id").and_then(Value::as_u64) else { continue };
        let Some(image_id) = v.str_field("image_id") else { continue };
        if image_id.is_empty()
            || !image_id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
            || image_id.len() > 64
        {
            continue;
        }
        let clean_title = strip_html(v.str_field("title").unwrap_or(""));
        let title = if clean_title.is_empty() {
            "Untitled".to_string()
        } else {
            clean_title
        };
        let clean_artist = strip_html(v.str_field("artist_display").unwrap_or(""));
        let artist = if clean_artist.is_empty() {
            "Unknown artist".to_string()
        } else {
            clean_artist
        };
        let date = strip_html(v.str_field("date_display").unwrap_or(""));
        out.push(ArticItem {
            id,
            title: truncate_utf8(&title, 200),
            image_id: image_id.to_string(),
            artist: truncate_utf8(&artist, 200),
            date: truncate_utf8(&date, 80),
        });
    }
    Ok(out)
}

/// Parse IIIF `info.json` into `(width, height)`.
pub fn parse_info(body: &[u8]) -> Result<(u32, u32), CatalogError> {
    let root = json::parse(body)?;
    let w = root.get("width").and_then(Value::as_u64).ok_or_else(|| CatalogError::Invalid("info.json missing width".into()))?;
    let h = root.get("height").and_then(Value::as_u64).ok_or_else(|| CatalogError::Invalid("info.json missing height".into()))?;
    Ok((
        u32::try_from(w).map_err(|_| CatalogError::Invalid("width overflow".into()))?,
        u32::try_from(h).map_err(|_| CatalogError::Invalid("height overflow".into()))?,
    ))
}

/// Convert an AIC artwork into a `CC0-1.0` candidate.
pub fn to_candidate(item: &ArticItem, width: u32, height: u32) -> Candidate {
    let attribution = if item.date.is_empty() {
        format!("{} - Art Institute of Chicago (CC0)", item.artist)
    } else {
        format!("{}, {} - Art Institute of Chicago (CC0)", item.artist, item.date)
    };
    Candidate {
        id: format!("aic-{}-{}", item.id, crate::connectors::slugify(&item.title)),
        title: item.title.clone(),
        source: "Art Institute of Chicago".to_string(),
        license: "CC0-1.0".to_string(),
        attribution: truncate_utf8(&attribution, 480),
        master_url: image_url(&item.image_id, width),
        thumb_url: thumb_url(&item.image_id),
        kind: "image".to_string(),
        width: Some(width),
        height: Some(height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &[u8] = br#"{"pagination":{"total":62347},"data":[{"id":874,"title":"Landscape","date_display":"c. 1895","artist_display":"Jean Charles Cazin (French, 1841-1901)","is_public_domain":true,"image_id":"3a34f988-f779-2e96-1786-8945b6b9c87d"},{"id":1,"title":"No","is_public_domain":true,"image_id":"bad/id"}]}"#;

    #[test]
    fn parses_search_and_info() {
        let items = parse_search(SEARCH).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 874);
        let (w, h) = parse_info(br#"{"width":2829,"height":2250}"#).unwrap();
        assert_eq!((w, h), (2829, 2250));
        let cand = to_candidate(&items[0], w, h);
        assert_eq!(cand.license, "CC0-1.0");
        assert_eq!(cand.id, "aic-874-landscape");
        assert!(cand.master_url.contains("/full/2829,/0/default.jpg"));
        assert!(cand.attribution.contains("Art Institute of Chicago"));
    }

    #[test]
    fn request_carries_aic_header() {
        let req = request(&info_url("abc"), 1024);
        assert!(req.headers.iter().any(|(k, v)| k == "AIC-User-Agent" && v == AIC_USER_AGENT));
        assert!(search_url("landscape", 3).contains("is_public_domain%5D=true"));
    }
}
