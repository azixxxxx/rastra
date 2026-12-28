//! Wikimedia Commons Featured Pictures connector with a strict `CC0` / `CC-BY-4.0` filter.

use crate::connectors::{strip_html, truncate_utf8, Candidate};
use crate::error::CatalogError;
use crate::json::{self, Value};
use crate::url::encode_query;

/// Commons API URL for featured picture category members with image info and 480px thumbs.
pub fn api_url(category: &str, limit: u16) -> String {
    format!(
        "https://commons.wikimedia.org/w/api.php?action=query&format=json&generator=categorymembers&gcmtitle=Category:{}&gcmtype=file&gcmlimit={}&prop=imageinfo&iiprop=url%7Csize%7Cmime%7Cextmetadata&iiurlwidth=480",
        encode_query(category),
        limit.clamp(1, 100)
    )
}

/// One Commons file parsed from `imageinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommonsItem {
    /// File title (`File:...`).
    pub title: String,
    /// Original file URL.
    pub url: String,
    /// 480px thumbnail URL.
    pub thumb_url: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// MIME type.
    pub mime: String,
    /// Mapped whitelisted license (`CC0-1.0`, `Public Domain`, `CC-BY-4.0`) or empty when rejected.
    pub license: String,
    /// Raw short license name for auditing.
    pub license_short: String,
    /// Attribution text.
    pub attribution: String,
}

fn contains_restrictive_license(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    for phrase in [
        "non-commercial",
        "noncommercial",
        "non commercial",
        "no-derivatives",
        "noderivatives",
        "no derivatives",
        "noderivs",
        "share-alike",
        "sharealike",
        "share alike",
        "all rights reserved",
        "copyright",
        "fair use",
        "gfdl",
        "gnu free",
        "free art",
        "proprietary",
    ] {
        if lower.contains(phrase) {
            return true;
        }
    }
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    for &tok in &tokens {
        if matches!(tok, "nc" | "nd" | "fal" | "gfdl" | "sa") {
            return true;
        }
    }
    false
}

fn classify_single_field(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() || contains_restrictive_license(&lower) {
        return None;
    }
    if lower == "cc0"
        || lower == "cc0-1.0"
        || lower == "cc0 1.0"
        || lower == "cc-zero"
        || lower.starts_with("cc0 ")
        || lower.starts_with("cc0-")
    {
        return Some("CC0-1.0");
    }
    if lower == "public domain"
        || lower == "pd"
        || lower.starts_with("pd-")
        || lower.starts_with("pd ")
        || lower == "us-pd"
        || lower.contains("public domain")
    {
        return Some("Public Domain");
    }
    if lower == "cc by 4.0"
        || lower == "cc-by-4.0"
        || lower == "cc-by 4.0"
        || lower == "creative commons attribution 4.0"
    {
        return Some("CC-BY-4.0");
    }
    None
}

/// Map a Commons `LicenseShortName`/`License` pair to a whitelisted license string.
/// Any ShareAlike, NonCommercial, NoDerivatives, GFDL, conflicting, or unknown license returns `None`.
pub fn map_license(short: &str, license: &str) -> Option<&'static str> {
    let s = short.trim();
    let l = license.trim();
    if contains_restrictive_license(s) || contains_restrictive_license(l) {
        return None;
    }
    match (s.is_empty(), l.is_empty()) {
        (true, true) => None,
        (false, true) => classify_single_field(s),
        (true, false) => classify_single_field(l),
        (false, false) => {
            let ms = classify_single_field(s)?;
            let ml = classify_single_field(l)?;
            if ms == ml
                || matches!(
                    (ms, ml),
                    ("CC0-1.0", "Public Domain") | ("Public Domain", "CC0-1.0")
                )
            {
                Some(ms)
            } else {
                None
            }
        }
    }
}

fn meta_value(ext: &Value, key: &str) -> String {
    ext.get(key)
        .and_then(|v| v.get("value"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// Parse a Commons API response, keeping only eligible permissive-license files.
pub fn parse_response(body: &[u8]) -> Result<Vec<CommonsItem>, CatalogError> {
    let root = json::parse(body)?;
    let pages = root
        .get("query")
        .and_then(|q| q.get("pages"))
        .and_then(Value::as_object)
        .ok_or_else(|| CatalogError::Invalid("Commons response missing query.pages".into()))?;
    let mut out = Vec::new();
    for (_, page) in pages {
        let title = page.str_field("title").unwrap_or("");
        let Some(info) = page.get("imageinfo").and_then(Value::as_array).and_then(|a| a.first()) else {
            continue;
        };
        let url = info.str_field("url").unwrap_or("").to_string();
        let thumb_url = info.str_field("thumburl").unwrap_or("").to_string();
        let mime = info.str_field("mime").unwrap_or("").to_string();
        let width = info.get("width").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let height = info.get("height").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let ext = info.get("extmetadata").unwrap_or(&Value::Null);
        let short = meta_value(ext, "LicenseShortName");
        let license = meta_value(ext, "License");
        let artist_html = meta_value(ext, "Artist");
        let artist = strip_html(&artist_html);
        let mapped = map_license(&short, &license).unwrap_or("");
        out.push(CommonsItem {
            title: title.to_string(),
            url,
            thumb_url,
            width,
            height,
            mime,
            license: mapped.to_string(),
            license_short: short,
            attribution: if artist.is_empty() { "Wikimedia Commons contributor".to_string() } else { truncate_utf8(&artist, 200) },
        });
    }
    Ok(out)
}

/// True when a Commons item passes resolution, license, MIME, and host policy.
pub fn is_eligible(item: &CommonsItem) -> bool {
    item.width >= crate::index::MIN_WIDTH
        && item.height >= crate::index::MIN_HEIGHT
        && !item.license.is_empty()
        && matches!(item.mime.as_str(), "image/jpeg" | "image/png" | "image/webp")
        && crate::url::is_catalog_asset_url(&item.url)
        && crate::url::is_catalog_asset_url(&item.thumb_url)
}

fn clean_commons_title(raw: &str) -> String {
    let without_prefix = raw.strip_prefix("File:").unwrap_or(raw);
    let mut stem = without_prefix;
    for ext in [".jpg", ".jpeg", ".png", ".webp", ".JPG", ".JPEG", ".PNG", ".WEBP"] {
        if let Some(stripped) = stem.strip_suffix(ext) {
            if !stripped.is_empty() {
                stem = stripped;
                break;
            }
        }
    }
    let replaced = stem.replace('_', " ");
    let cleaned = strip_html(&replaced);
    if cleaned.is_empty() {
        strip_html(without_prefix)
    } else {
        cleaned
    }
}

/// Convert an eligible Commons item into a catalog candidate.
pub fn to_candidate(item: &CommonsItem, kind: &str) -> Option<Candidate> {
    if !is_eligible(item) {
        return None;
    }
    let clean = item.title.strip_prefix("File:").unwrap_or(&item.title);
    let display_title = clean_commons_title(&item.title);
    let attribution = format!("{}, via Wikimedia Commons", item.attribution);
    Some(Candidate {
        id: format!("commons-{}", crate::connectors::slugify(clean)),
        title: truncate_utf8(&display_title, 200),
        source: "Wikimedia Commons".to_string(),
        license: item.license.clone(),
        attribution: truncate_utf8(&attribution, 480),
        master_url: item.url.clone(),
        thumb_url: item.thumb_url.clone(),
        kind: kind.to_string(),
        width: Some(item.width),
        height: Some(item.height),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_mapping_is_strict() {
        assert_eq!(map_license("CC0", "cc0"), Some("CC0-1.0"));
        assert_eq!(map_license("Public domain", "pd"), Some("Public Domain"));
        assert_eq!(map_license("CC BY 4.0", "cc-by-4.0"), Some("CC-BY-4.0"));
        assert_eq!(map_license("CC BY-SA 4.0", "cc-by-sa-4.0"), None);
        assert_eq!(map_license("CC BY-NC-SA 4.0", "cc-by-nc-sa-4.0"), None);
        assert_eq!(map_license("CC BY-NC 4.0", "cc-by-nc-4.0"), None);
        assert_eq!(map_license("CC BY-ND 4.0", "cc-by-nd-4.0"), None);
        assert_eq!(map_license("GFDL", "gfdl"), None);
        assert_eq!(map_license("CC BY 2.0", "cc-by-2.0"), None);
        // Contradictory metadata and full-word NC/ND/SA phrases must fail closed.
        assert_eq!(
            map_license("CC0", "Creative Commons Attribution-NonCommercial-ShareAlike 4.0"),
            None
        );
        assert_eq!(
            map_license("CC0", "Creative Commons Attribution-Non-Commercial 4.0"),
            None
        );
        assert_eq!(
            map_license("Public domain", "Creative Commons ShareAlike 4.0"),
            None
        );
        assert_eq!(map_license("CC0", "No-Derivatives 4.0"), None);
        assert_eq!(map_license("CC0", "Copyrighted"), None);
        assert_eq!(map_license("CC0", "CC BY 2.0"), None);
        assert_eq!(map_license("CC BY 4.0", ""), Some("CC-BY-4.0"));
    }

    #[test]
    fn cleans_user_facing_title_without_breaking_id_slug() {
        let item = CommonsItem {
            title: "File:Alps_2024_&amp;_Lakes.jpg".into(),
            url: "https://upload.wikimedia.org/wikipedia/commons/a/alps.jpg".into(),
            thumb_url: "https://upload.wikimedia.org/wikipedia/commons/thumb/a/alps.jpg/480px-alps.jpg".into(),
            width: 6000,
            height: 4000,
            mime: "image/jpeg".into(),
            license: "CC0-1.0".into(),
            license_short: "CC0".into(),
            attribution: "Jane Doe".into(),
        };
        let cand = to_candidate(&item, "image").unwrap();
        assert_eq!(cand.title, "Alps 2024 & Lakes");
    }

    #[test]
    fn parses_and_filters_response() {
        let body = br#"{"query":{"pages":{"1":{"title":"File:Alps.jpg","imageinfo":[{"url":"https://upload.wikimedia.org/wikipedia/commons/a/alps.jpg","thumburl":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/alps.jpg/480px-alps.jpg","width":6000,"height":4000,"mime":"image/jpeg","extmetadata":{"LicenseShortName":{"value":"CC BY 4.0"},"Artist":{"value":"<a href=\"x\">Jane Doe</a>"}}}]},"2":{"title":"File:Bad.jpg","imageinfo":[{"url":"https://upload.wikimedia.org/wikipedia/commons/a/bad.jpg","thumburl":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/bad.jpg/480px-bad.jpg","width":6000,"height":4000,"mime":"image/jpeg","extmetadata":{"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]}}}}"#;
        let items = parse_response(body).unwrap();
        assert_eq!(items.len(), 2);
        let ok: Vec<_> = items.iter().filter(|i| is_eligible(i)).collect();
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].license, "CC-BY-4.0");
        let cand = to_candidate(ok[0], "image").unwrap();
        assert_eq!(cand.id, "commons-alps-jpg");
        assert!(cand.attribution.contains("Jane Doe"));
        assert!(api_url("Featured_pictures_of_nature", 50).contains("iiurlwidth=480"));
    }
}
