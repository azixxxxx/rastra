//! NASA Images API / SVS / JWST / ESA Hubble connector (`US-PD` / `Public Domain`).

use crate::connectors::space_feeds::{classify_space_image, SpaceImageClass};
use crate::connectors::{strip_html, truncate_utf8, Candidate};
use crate::error::CatalogError;
use crate::json::{self, Value};
use crate::url::encode_query;

/// NASA Images API search endpoint for 4K+ imagery and 4K MP4 loops.
pub fn search_url(query: &str, page_size: u16) -> String {
    format!(
        "https://images-api.nasa.gov/search?q={}&media_type=image,video&page_size={}",
        encode_query(query),
        page_size.clamp(1, 100)
    )
}

/// Paginated NASA Images API search endpoint (`page` clamped to `1..=100`).
pub fn search_url_page(query: &str, page: u16, page_size: u16) -> String {
    format!(
        "https://images-api.nasa.gov/search?q={}&media_type=image,video&page={}&page_size={}",
        encode_query(query),
        page.clamp(1, 100),
        page_size.clamp(1, 100)
    )
}

/// NASA asset collection URL listing `~orig`/`~large` variants.
pub fn collection_url(nasa_id: &str) -> String {
    format!("https://images-assets.nasa.gov/image/{}/collection.json", encode_query(nasa_id))
}

/// One item parsed from the NASA Images API search response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NasaItem {
    /// NASA asset id.
    pub nasa_id: String,
    /// Title.
    pub title: String,
    /// Center label.
    pub center: String,
    /// Preview thumbnail URL.
    pub thumb_url: String,
    /// Media type reported by the API (`image` or `video`).
    pub media_type: String,
}

fn has_third_party_rights_restriction(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "all rights reserved",
        "copyright",
        "\u{00a9}",
        "cc by-nc",
        "cc-by-nc",
        "cc by-sa",
        "cc-by-sa",
        "cc by-nd",
        "cc-by-nd",
        "noncommercial",
        "non-commercial",
        "sharealike",
        "share-alike",
        "getty images",
        "reuters",
        "associated press",
        "ap photo",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// Parse `https://images-api.nasa.gov/search` JSON into items.
/// Filters out diagrams, charts, artist concepts, portraits/logos via [`classify_space_image`],
/// rejects third-party restricted rights notices, cleans HTML/entities, and deduplicates by id.
pub fn parse_search(body: &[u8]) -> Result<Vec<NasaItem>, CatalogError> {
    let root = json::parse(body)?;
    let items = root
        .get("collection")
        .and_then(|c| c.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("NASA response missing collection.items".into()))?;
    let mut out: Vec<NasaItem> = Vec::new();
    for item in items {
        let Some(data) = item.get("data").and_then(Value::as_array).and_then(|a| a.first()) else {
            continue;
        };
        let Some(nasa_id) = data.str_field("nasa_id") else { continue };
        if nasa_id.is_empty()
            || !nasa_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            continue;
        }
        if out.iter().any(|existing| existing.nasa_id.eq_ignore_ascii_case(nasa_id)) {
            continue;
        }
        let raw_title = data.str_field("title").unwrap_or("");
        let clean_title = strip_html(raw_title);
        let title = if clean_title.is_empty() {
            nasa_id.replace(['_', '-'], " ")
        } else {
            clean_title
        };
        let raw_center = data.str_field("center").unwrap_or("NASA");
        let clean_center = strip_html(raw_center);
        let center = if clean_center.is_empty() {
            "NASA".to_string()
        } else {
            clean_center
        };
        let description = strip_html(data.str_field("description").unwrap_or(""));
        let secondary_creator = strip_html(data.str_field("secondary_creator").unwrap_or(""));
        let keywords: Vec<String> = data
            .get("keywords")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(32)
                    .filter_map(Value::as_str)
                    .map(strip_html)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let rights_text = format!("{title} {description} {secondary_creator}");
        if has_third_party_rights_restriction(&rights_text) {
            continue;
        }
        let summary = if keywords.is_empty() {
            description
        } else if description.is_empty() {
            keywords.join(" ")
        } else {
            format!("{description} {}", keywords.join(" "))
        };
        if classify_space_image(nasa_id, &title, &summary) != SpaceImageClass::Photo {
            continue;
        }
        let media_type = data.str_field("media_type").unwrap_or("image");
        let thumb_url = item
            .get("links")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|l| l.str_field("href"))
            .unwrap_or("")
            .to_string();
        out.push(NasaItem {
            nasa_id: nasa_id.to_string(),
            title: truncate_utf8(&title, 200),
            center: truncate_utf8(&center, 120),
            thumb_url,
            media_type: media_type.to_string(),
        });
    }
    Ok(out)
}

/// Parse `collection.json` asset URLs.
pub fn parse_collection(body: &[u8]) -> Result<Vec<String>, CatalogError> {
    let root = json::parse(body)?;
    let arr = root
        .as_array()
        .ok_or_else(|| CatalogError::Invalid("NASA collection must be a JSON array".into()))?;
    let mut out = Vec::new();
    for v in arr {
        if let Some(url) = v.as_str() {
            if crate::url::is_catalog_asset_url(url) {
                out.push(url.to_string());
            }
        }
    }
    Ok(out)
}

/// Pick the best master asset for a NASA item: 4K MP4 video when `prefer_video`, else `~orig` JPEG.
/// Returns `(url, size_label)` where `size_label` is `orig` or `large`; the caller decides the
/// media kind from the URL extension (`image` vs `video`).
pub fn select_master(assets: &[String], prefer_video: bool) -> Option<(String, String)> {
    if prefer_video {
        if let Some(mp4) = assets.iter().find(|u| u.ends_with("~orig.mp4") || u.ends_with("~large.mp4")) {
            let kind = if mp4.ends_with("~orig.mp4") { "orig" } else { "large" };
            return Some((mp4.clone(), kind.to_string()));
        }
    }
    for suffix in ["~orig.jpg", "~orig.png", "~large.jpg", "~large.png"] {
        if let Some(url) = assets.iter().find(|u| u.ends_with(suffix)) {
            return Some((url.clone(), suffix.trim_start_matches('~').trim_end_matches(".jpg").trim_end_matches(".png").to_string()));
        }
    }
    None
}

/// Convert a NASA item plus selected master into a catalog candidate.
pub fn to_candidate(item: &NasaItem, master_url: &str, kind: &str) -> Candidate {
    let attribution = format!("NASA / {}", item.center);
    Candidate {
        id: format!("nasa-{}", crate::connectors::slugify(&item.nasa_id)),
        title: item.title.clone(),
        source: "NASA Image and Video Library".to_string(),
        license: "US-PD".to_string(),
        attribution,
        master_url: master_url.to_string(),
        thumb_url: item.thumb_url.clone(),
        kind: kind.to_string(),
        width: None,
        height: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &[u8] = br#"{"collection":{"items":[{"href":"https://images-assets.nasa.gov/image/carina_nebula/collection.json","data":[{"nasa_id":"carina_nebula","title":"Carina Nebula","center":"STScI (Webb)","media_type":"image"}],"links":[{"href":"https://images-assets.nasa.gov/image/carina_nebula/carina_nebula~thumb.jpg"}]}]}}"#;

    #[test]
    fn parses_search_and_collection() {
        let items = parse_search(SEARCH).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].nasa_id, "carina_nebula");
        assert_eq!(items[0].center, "STScI (Webb)");
        let coll = br#"["https://images-assets.nasa.gov/image/carina_nebula/carina_nebula~thumb.jpg","https://images-assets.nasa.gov/image/carina_nebula/carina_nebula~orig.jpg","https://evil.example/x.jpg"]"#;
        let assets = parse_collection(coll).unwrap();
        assert_eq!(assets.len(), 2);
        let (master, size_label) = select_master(&assets, false).unwrap();
        assert!(master.ends_with("~orig.jpg"));
        assert_eq!(size_label, "orig");
        let cand = to_candidate(&items[0], &master, "image");
        assert_eq!(cand.id, "nasa-carina-nebula");
        assert_eq!(cand.license, "US-PD");
        assert_eq!(cand.attribution, "NASA / STScI (Webb)");
    }

    #[test]
    fn selects_video_when_available() {
        let assets = vec![
            "https://images-assets.nasa.gov/image/x/x~orig.jpg".to_string(),
            "https://images-assets.nasa.gov/image/x/x~orig.mp4".to_string(),
        ];
        let (master, size_label) = select_master(&assets, true).unwrap();
        assert!(master.ends_with(".mp4"));
        assert_eq!(size_label, "orig");
    }

    #[test]
    fn builds_urls() {
        assert_eq!(
            search_url("carina nebula", 10),
            "https://images-api.nasa.gov/search?q=carina%20nebula&media_type=image,video&page_size=10"
        );
        assert_eq!(
            collection_url("carina_nebula"),
            "https://images-assets.nasa.gov/image/carina_nebula/collection.json"
        );
        assert_eq!(
            search_url_page("carina nebula", 3, 25),
            "https://images-api.nasa.gov/search?q=carina%20nebula&media_type=image,video&page=3&page_size=25"
        );
    }

    #[test]
    fn filters_diagrams_copyright_html_and_duplicates() {
        let body = br#"{"collection":{"items":[
            {"data":[{"nasa_id":"sky_map_1","title":"Sky map of Orion","center":"GSFC","media_type":"image"}]},
            {"data":[{"nasa_id":"concept_1","title":"Exoplanet","description":"Artist's concept of a gas giant","center":"JPL","media_type":"image"}]},
            {"data":[{"nasa_id":"rights_1","title":"Milky Way","secondary_creator":"Copyright Getty Images","center":"NASA","media_type":"image"}]},
            {"data":[{"nasa_id":"carina_1","title":"<i>Carina &amp; Nebula&#8217;s Cliffs</i>","center":"<b>STScI</b>","media_type":"image"}]},
            {"data":[{"nasa_id":"CARINA_1","title":"Duplicate ID","center":"STScI","media_type":"image"}]}
        ]}}"#;
        let items = parse_search(body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].nasa_id, "carina_1");
        assert_eq!(items[0].title, "Carina & Nebula\u{2019}s Cliffs");
        assert_eq!(items[0].center, "STScI");
    }
}
