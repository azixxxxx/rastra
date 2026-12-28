//! The Met Open Access API connector (400k+ `CC0`, keyless).
//! The legacy `/search` endpoint is retired (HTTP 410); object lookups via `/objects/{id}` remain live.

use crate::connectors::{strip_html, truncate_utf8, Candidate};
use crate::error::CatalogError;
use crate::json::{self, Value};
use crate::url::encode_query;

/// Met object endpoint.
pub fn object_url(object_id: u64) -> String {
    format!("https://collectionapi.metmuseum.org/public/collection/v1/objects/{object_id}")
}

/// Legacy search URL (kept for completeness; the API currently answers 410).
pub fn search_url(query: &str) -> String {
    format!(
        "https://collectionapi.metmuseum.org/public/collection/v1/search?hasImages=true&isPublicDomain=true&q={}",
        encode_query(query)
    )
}

/// Parsed Met object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetObject {
    /// Object id.
    pub object_id: u64,
    /// Title.
    pub title: String,
    /// Public-domain flag.
    pub is_public_domain: bool,
    /// Primary image URL.
    pub primary_image: String,
    /// Small web image URL.
    pub primary_image_small: String,
    /// Artist display name.
    pub artist: String,
    /// Object date.
    pub date: String,
    /// Medium.
    pub medium: String,
    /// Museum object page.
    pub object_url: String,
}

/// Parse a Met `/objects/{id}` response.
pub fn parse_object(body: &[u8]) -> Result<MetObject, CatalogError> {
    let root = json::parse(body)?;
    let object_id = root
        .get("objectID")
        .and_then(Value::as_u64)
        .ok_or_else(|| CatalogError::Invalid("Met object missing objectID".into()))?;
    let clean_title = strip_html(root.str_field("title").unwrap_or(""));
    let title = if clean_title.is_empty() {
        "Untitled".to_string()
    } else {
        truncate_utf8(&clean_title, 200)
    };
    Ok(MetObject {
        object_id,
        title,
        is_public_domain: root.get("isPublicDomain").and_then(Value::as_bool).unwrap_or(false),
        primary_image: root.str_field("primaryImage").unwrap_or("").to_string(),
        primary_image_small: root.str_field("primaryImageSmall").unwrap_or("").to_string(),
        artist: truncate_utf8(&strip_html(root.str_field("artistDisplayName").unwrap_or("")), 200),
        date: truncate_utf8(&strip_html(root.str_field("objectDate").unwrap_or("")), 80),
        medium: truncate_utf8(&strip_html(root.str_field("medium").unwrap_or("")), 160),
        object_url: root.str_field("objectURL").unwrap_or("").to_string(),
    })
}

/// True when the object is public domain and has an allowlisted master image.
pub fn is_eligible(obj: &MetObject) -> bool {
    obj.is_public_domain && crate::url::is_catalog_asset_url(&obj.primary_image)
}

/// Convert an eligible Met object into a `CC0-1.0` candidate.
pub fn to_candidate(obj: &MetObject) -> Option<Candidate> {
    if !is_eligible(obj) {
        return None;
    }
    let thumb = if crate::url::is_catalog_asset_url(&obj.primary_image_small) {
        obj.primary_image_small.clone()
    } else {
        obj.primary_image.clone()
    };
    let attribution = if obj.artist.is_empty() {
        format!("The Metropolitan Museum of Art, Open Access (CC0) - {}", obj.title)
    } else {
        format!("{}, {} - The Metropolitan Museum of Art, Open Access (CC0)", obj.artist, obj.date)
    };
    Some(Candidate {
        id: format!("met-{}-{}", obj.object_id, crate::connectors::slugify(&obj.title)),
        title: obj.title.clone(),
        source: "The Met Open Access".to_string(),
        license: "CC0-1.0".to_string(),
        attribution: truncate_utf8(&attribution, 480),
        master_url: obj.primary_image.clone(),
        thumb_url: thumb,
        kind: "image".to_string(),
        width: None,
        height: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OBJ: &[u8] = br#"{"objectID":436535,"isPublicDomain":true,"primaryImage":"https://images.metmuseum.org/CRDImages/ep/original/DP-42549-001.jpg","primaryImageSmall":"https://images.metmuseum.org/CRDImages/ep/web-large/DP-42549-001.jpg","title":"Wheat Field with Cypresses","artistDisplayName":"Vincent van Gogh","objectDate":"1889","medium":"Oil on canvas","objectURL":"https://www.metmuseum.org/art/collection/search/436535"}"#;

    #[test]
    fn parses_and_converts_public_domain_object() {
        let obj = parse_object(OBJ).unwrap();
        assert!(obj.is_public_domain);
        assert!(is_eligible(&obj));
        let cand = to_candidate(&obj).unwrap();
        assert_eq!(cand.id, "met-436535-wheat-field-with-cypresses");
        assert_eq!(cand.license, "CC0-1.0");
        assert_eq!(cand.source, "The Met Open Access");
        assert!(cand.master_url.ends_with("DP-42549-001.jpg"));
    }

    #[test]
    fn rejects_non_public_domain_and_foreign_hosts() {
        let mut obj = parse_object(OBJ).unwrap();
        obj.is_public_domain = false;
        assert!(to_candidate(&obj).is_none());
        let mut obj = parse_object(OBJ).unwrap();
        obj.primary_image = "https://evil.example/x.jpg".into();
        assert!(to_candidate(&obj).is_none());
        assert_eq!(object_url(436535), "https://collectionapi.metmuseum.org/public/collection/v1/objects/436535");
    }
}
