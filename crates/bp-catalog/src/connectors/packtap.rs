//! Community open JSON pack taps (`rastra-pack.json` subscriber model).

use crate::connectors::strip_html;
use crate::error::CatalogError;
use crate::index::{validate_entry, Entry, Index, INDEX_SCHEMA};
use crate::json::{self, Value};
use crate::license::is_tos_excluded_source;
use crate::url::{redact_url_for_log, validate_pack_tap_url};

/// Pack tap schema identifier.
pub const PACK_SCHEMA: &str = "rastra.pack.v1";
/// Maximum tap manifest size.
pub const MAX_TAP_BYTES: u64 = 4 * 1024 * 1024;

/// Parsed community pack tap.
#[derive(Debug, Clone, PartialEq)]
pub struct PackTap {
    /// Pack name.
    pub name: String,
    /// Pack version.
    pub version: u64,
    /// Publisher/homepage URL (informational).
    pub homepage: String,
    /// Validated entries (must satisfy the same built-in policy as the official index).
    pub entries: Vec<Entry>,
}

/// Parse and validate a `rastra-pack.json` document.
/// Community packs obey the same strict license whitelist and host allowlist as the built-in index.
pub fn parse_pack_tap(body: &[u8]) -> Result<PackTap, CatalogError> {
    let root = json::parse_with_limits(body, MAX_TAP_BYTES as usize, 16)?;
    if root.str_field("schema") != Some(PACK_SCHEMA) {
        return Err(CatalogError::Invalid(format!("pack schema must be '{PACK_SCHEMA}'")));
    }
    let name = strip_html(root.str_field("name").unwrap_or(""));
    if name.is_empty() || name.len() > 120 {
        return Err(CatalogError::Invalid("pack name required (<= 120 bytes)".into()));
    }
    if is_tos_excluded_source(&name) {
        return Err(CatalogError::License("Pexels/Unsplash pack taps are not accepted".into()));
    }
    let version = root.get("version").and_then(Value::as_u64).unwrap_or(1);
    let homepage = root.str_field("homepage").unwrap_or("").to_string();
    if !homepage.is_empty() && !validate_pack_tap_url(&homepage) {
        return Err(CatalogError::Url("pack homepage must be https".into()));
    }
    let arr = root
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("pack missing entries array".into()))?;
    if arr.is_empty() || arr.len() > 2000 {
        return Err(CatalogError::Invalid("pack entries count out of range".into()));
    }
    // Reuse the official index parser for entries by wrapping them in a v1 index envelope.
    let mut sorted = arr.to_vec();
    sorted.sort_by(|a, b| {
        let ka = a.str_field("id").unwrap_or("");
        let kb = b.str_field("id").unwrap_or("");
        ka.cmp(kb)
    });
    let mut envelope = String::from("{\"schema\":\"");
    envelope.push_str(INDEX_SCHEMA);
    envelope.push_str("\",\"revision\":1,\"generated_at\":\"2026-01-01T00:00:00Z\",\"entries\":");
    envelope.push_str(&Value::Array(sorted).to_compact());
    envelope.push('}');
    let parsed = Index::parse(envelope.as_bytes())?;
    for entry in &parsed.entries {
        validate_entry(entry)?;
        if is_tos_excluded_source(&entry.attribution) || is_tos_excluded_source(&entry.title) {
            return Err(CatalogError::License(format!(
                "entry {}: Pexels/Unsplash attribution is excluded",
                entry.id
            )));
        }
    }
    Ok(PackTap { name, version, homepage, entries: parsed.entries })
}

/// Parse a subscription list (`{ "taps": ["https://..."] }`), validating every URL.
pub fn parse_subscriptions(body: &[u8]) -> Result<Vec<String>, CatalogError> {
    let root = json::parse_with_limits(body, 256 * 1024, 8)?;
    let arr = root
        .get("taps")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("subscriptions missing taps array".into()))?;
    if arr.len() > 64 {
        return Err(CatalogError::Invalid("too many pack taps".into()));
    }
    let mut out = Vec::new();
    for v in arr {
        let url = v.as_str().ok_or_else(|| CatalogError::Invalid("tap must be string".into()))?;
        if !validate_pack_tap_url(url) {
            return Err(CatalogError::Url(format!(
                "pack tap URL rejected: {}",
                redact_url_for_log(url)
            )));
        }
        if !out.iter().any(|u: &String| u == url) {
            out.push(url.to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = r#"{"id":"tap-sample-1","title":"Sample","source":"Open Tap","collection":"Alpine Mist","kind":"image","master_url":"https://upload.wikimedia.org/wikipedia/commons/a/alps.jpg","thumb_480_url":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/alps.jpg/480px-alps.jpg","lqip_b64":"YWJjZA==","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","dhash64":"0123456789abcdef","width":6000,"height":4000,"luma":0.5,"license":"CC0-1.0","attribution":"Commons","default_fx":"grain"}"#;
    const ENTRY_Z: &str = r#"{"id":"tap-sample-2","title":"Second","source":"Open Tap","collection":"Alpine Mist","kind":"image","master_url":"https://upload.wikimedia.org/wikipedia/commons/b/alps2.jpg","thumb_480_url":"https://upload.wikimedia.org/wikipedia/commons/thumb/b/alps2.jpg/480px-alps2.jpg","lqip_b64":"YWJjZA==","sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","dhash64":"fedcba9876543210","width":6000,"height":4000,"luma":0.5,"license":"CC0-1.0","attribution":"Commons","default_fx":"grain"}"#;

    #[test]
    fn parses_valid_pack_and_rejects_bad_license() {
        let body = format!(r#"{{"schema":"rastra.pack.v1","name":"Open Pack","version":2,"homepage":"https://packs.example.org/","entries":[{ENTRY}]}}"#);
        let tap = parse_pack_tap(body.as_bytes()).unwrap();
        assert_eq!(tap.name, "Open Pack");
        assert_eq!(tap.version, 2);
        assert_eq!(tap.entries.len(), 1);

        // Unsorted community pack entries are accepted and normalized by id.
        let unsorted = format!(r#"{{"schema":"rastra.pack.v1","name":"Unsorted","entries":[{ENTRY_Z},{ENTRY}]}}"#);
        let tap = parse_pack_tap(unsorted.as_bytes()).unwrap();
        assert_eq!(tap.entries[0].id, "tap-sample-1");
        assert_eq!(tap.entries[1].id, "tap-sample-2");

        let bad = body.replace("CC0-1.0", "CC-BY-SA-4.0");
        assert!(parse_pack_tap(bad.as_bytes()).is_err());
        let pexels = body.replace("Open Tap", "Pexels Mirror");
        assert!(parse_pack_tap(pexels.as_bytes()).is_err());
    }

    #[test]
    fn subscriptions_validate_urls() {
        let ok = br#"{"taps":["https://packs.example.org/rastra-pack.json"]}"#;
        assert_eq!(parse_subscriptions(ok).unwrap().len(), 1);
        let bad = br#"{"taps":["http://packs.example.org/x.json"]}"#;
        assert!(parse_subscriptions(bad).is_err());
        let local = br#"{"taps":["https://127.0.0.1/x.json"]}"#;
        assert!(parse_subscriptions(local).is_err());
    }
}
