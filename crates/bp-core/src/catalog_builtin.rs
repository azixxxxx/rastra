//! Offline curated open-license catalog (`MIT` content platform baseline).
//!
//! Only bundled `builtin://` shaders live here: every image entry is sourced from the signed
//! `catalog/v1/index.json` (embedded by `bp-catalog::builtin_index`) or the external
//! `catalog/v2/` pack, so this module never points at HTML pages or stale hosts.

use serde::{Deserialize, Serialize};

use crate::binary::ascii_lower;

/// One curated open-license wallpaper or shader entry in the offline built-in catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub title: String,
    pub source: String,
    pub category: String,
    pub resolution: String,
    pub license: String,
    pub attribution: String,
    pub url: String,
    pub sha256: String,
    pub kind: String,
}

#[allow(clippy::too_many_arguments)]
fn entry(
    id: &str,
    title: &str,
    source: &str,
    category: &str,
    resolution: &str,
    license: &str,
    attribution: &str,
    url: &str,
    kind: &str,
) -> CatalogEntry {
    CatalogEntry {
        id: id.to_string(),
        title: title.to_string(),
        source: source.to_string(),
        category: category.to_string(),
        resolution: resolution.to_string(),
        license: license.to_string(),
        attribution: attribution.to_string(),
        url: url.to_string(),
        sha256: String::new(),
        kind: kind.to_string(),
    }
}

/// Static curated open built-in shaders (real asset URLs come from signed `catalog/v1`/`v2`).
pub fn builtin_open_catalog() -> Vec<CatalogEntry> {
    let mut jwst = entry(
        "jwst-cosmic-cliffs-4k",
        "JWST Cosmic Cliffs (Carina Nebula)",
        "NASA/STScI",
        "space",
        "1920x1111",
        "CC-BY-4.0",
        "NASA, ESA, CSA, STScI",
        "https://images-assets.nasa.gov/image/carina_nebula/carina_nebula~large.jpg",
        "image",
    );
    jwst.sha256 = "e84c3f04074f32bada99d54c7d5b8632bba687ed287850674bcd26a692be34bd".to_string();
    vec![
        jwst,
        entry(
            "shader-aurora-builtin",
            "Aurora (Builtin Open Shader)",
            "Rastra Builtin",
            "shader",
            "Native 4K+",
            "MIT",
            "Rastra contributors",
            "builtin://aurora",
            "shader",
        ),
        entry(
            "shader-nebula-builtin",
            "Nebula (Builtin Open Shader)",
            "Rastra Builtin",
            "shader",
            "Native 4K+",
            "MIT",
            "Rastra contributors",
            "builtin://nebula",
            "shader",
        ),
    ]
}

/// Strict license whitelist: only permissive/open and public-domain licenses are allowed.
/// Exact untrimmed match (no whitespace tolerance) to stay in lockstep with catalog validators.
pub fn is_license_allowed(license: &str) -> bool {
    matches!(
        license,
        "Public Domain"
            | "US-PD"
            | "CC0-1.0"
            | "CC-BY-4.0"
            | "MIT"
            | "BSD-3-Clause"
            | "Apache-2.0"
    )
}

/// Asset hosts that serve direct image/video bytes (no HTML gallery pages).
fn open_host_allowed(host: &str) -> bool {
    matches!(
        ascii_lower(host).as_str(),
        "images-assets.nasa.gov"
            | "svs.gsfc.nasa.gov"
            | "cdn.esahubble.org"
            | "stsci-opo.org"
            | "upload.wikimedia.org"
            | "thumb.wikimedia.org"
            | "images2.metmuseum.org"
            | "www.artic.edu"
            | "openaccess-cdn.clevelandart.org"
            | "api.nga.gov"
            | "iip.smk.dk"
            | "iiif.wellcomecollection.org"
    )
}

/// Allow only official open asset domains over `https://` or `builtin://` bundled open shaders.
pub fn is_open_host_allowed(url: &str) -> bool {
    if url.is_empty() || url.len() > 2048 {
        return false;
    }
    if url
        .as_bytes()
        .iter()
        .any(|&c| c < 0x20 || c == 0x7F || c == b' ' || c == b'\\' || c == b'"' || c == b'<' || c == b'>')
    {
        return false;
    }
    if let Some(rest) = url.strip_prefix("builtin://") {
        return !rest.is_empty()
            && rest.len() <= 96
            && rest
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains('@') || authority.matches(':').count() > 1 {
        return false;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if port.is_some_and(|p| p != "443") {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    if host.contains(':') || !open_host_allowed(host) {
        return false;
    }
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = &tail[..path_end];
    if path.to_ascii_lowercase().contains("%2e") {
        return false;
    }
    if path.split('/').any(|seg| seg == "." || seg == ".." || seg.contains('\\')) {
        return false;
    }
    true
}

/// Render a deterministic pipe-delimited table of catalog entries.
pub fn format_catalog_table(entries: &[CatalogEntry]) -> String {
    let mut out = String::from("id | title | kind | category | resolution | license | source | url");
    for e in entries {
        out.push('\n');
        out.push_str(&e.id);
        out.push_str(" | ");
        out.push_str(&e.title);
        out.push_str(" | ");
        out.push_str(&e.kind);
        out.push_str(" | ");
        out.push_str(&e.category);
        out.push_str(" | ");
        out.push_str(&e.resolution);
        out.push_str(" | ");
        out.push_str(&e.license);
        out.push_str(" | ");
        out.push_str(&e.source);
        out.push_str(" | ");
        out.push_str(&e.url);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_open_catalog_entries_pass_license_host_and_uniqueness_rules() {
        let entries = builtin_open_catalog();
        assert!(!entries.is_empty());
        let mut has_shader = false;
        for (i, e) in entries.iter().enumerate() {
            assert!(!e.id.is_empty());
            assert!(!e.title.is_empty());
            assert!(!e.source.is_empty());
            assert!(!e.category.is_empty());
            assert!(!e.resolution.is_empty());
            assert!(!e.attribution.is_empty());
            assert!(!e.url.is_empty());
            assert!(e.kind == "image" || e.kind == "shader");
            assert!(is_license_allowed(&e.license), "license {}", e.license);
            assert!(is_open_host_allowed(&e.url), "url {}", e.url);
            // Image entries (if ever added) must carry a real sha256 and never an HTML page URL.
            if e.kind == "image" {
                assert_eq!(e.sha256.len(), 64, "{}", e.id);
                assert!(is_open_host_allowed(&e.url), "{}", e.url);
            }
            if e.kind == "shader" {
                has_shader = true;
            }
            for (j, other) in entries.iter().enumerate() {
                if i != j {
                    assert_ne!(e.id, other.id);
                }
            }
        }
        assert!(has_shader);
    }

    #[test]
    fn catalog_license_whitelist_rejects_nc_nd_sa_proprietary_and_unknown() {
        let allowed = [
            "Public Domain",
            "US-PD",
            "CC0-1.0",
            "CC-BY-4.0",
            "MIT",
            "BSD-3-Clause",
            "Apache-2.0",
        ];
        for l in allowed {
            assert!(is_license_allowed(l), "should allow {l}");
        }
        let rejected = [
            "",
            "  MIT  ",
            "\nMIT\t",
            "CC BY-NC-SA",
            "CC-BY-SA-4.0",
            "CC-BY-NC-SA-4.0",
            "CC-BY-NC-4.0",
            "CC-BY-ND-4.0",
            "NC",
            "ND",
            "Proprietary",
            "All Rights Reserved",
            "WTFPL",
            "GPL-3.0",
            "cc-by-4.0",
        ];
        for l in rejected {
            assert!(!is_license_allowed(l), "should reject {l}");
        }
    }

    #[test]
    fn catalog_host_allowlist_accepts_official_https_and_builtin_only() {
        let allowed = [
            "https://images-assets.nasa.gov/image/a.png",
            "https://svs.gsfc.nasa.gov/1234/",
            "https://stsci-opo.org/STScI-01.jpg",
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/a.png",
            "https://thumb.wikimedia.org/wikipedia/commons/thumb/a/ab/a.png/500px-a.png",
            "https://cdn.esahubble.org/archives/images/large/heic1509a.jpg",
            "https://images2.metmuseum.org/CRDImages/ep/original/DP-1.jpg",
            "builtin://aurora",
            "https://UPLOAD.WIKIMEDIA.ORG/wikipedia/commons/a/ab/a.png",
            "https://upload.wikimedia.org:443/wikipedia/commons/a/ab/a.png",
        ];
        for u in allowed {
            assert!(is_open_host_allowed(u), "should allow {u}");
        }
        let rejected = [
            "",
            "http://images-assets.nasa.gov/image/a.png",
            "file:///tmp/a.png",
            "javascript:alert(1)",
            "https://evil.com/a.png",
            "https://images-assets.nasa.gov.evil.com/a.png",
            "https://evil.com@images-assets.nasa.gov/a.png",
            "https://images-assets.nasa.gov\\@evil.com/a.png",
            "https://images-assets.nasa.gov:8080/a.png",
            "https://images-assets.nasa.gov/a/../b.png",
            "https://images-assets.nasa.gov/%2e%2e/b.png",
            "https://images-assets.nasa.gov/a b.png",
            "https://webbtelescope.org/resource-gallery/images",
            "https://science.nasa.gov/mission/webb/",
            "https://esahubble.org/images/",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures",
            "builtin://",
            "builtin://../evil",
            "builtin://aurora/extra",
            "ftp://upload.wikimedia.org/a.png",
            "https://images-assets.nasa.gov\u{0}/a.png",
            "https://:443/a.png",
        ];
        for u in rejected {
            assert!(!is_open_host_allowed(u), "should reject {u}");
        }
    }

    #[test]
    fn catalog_table_formatting_is_deterministic_and_includes_every_entry() {
        let entries = builtin_open_catalog();
        let table = format_catalog_table(&entries);
        assert!(table.starts_with("id | title | kind | category | resolution | license | source | url"));
        let lines: Vec<&str> = table.split('\n').collect();
        assert_eq!(lines.len(), entries.len() + 1);
        for e in &entries {
            assert!(table.contains(&e.id));
            assert!(table.contains(&e.title));
        }
        assert_eq!(
            format_catalog_table(&[]),
            "id | title | kind | category | resolution | license | source | url"
        );
    }

    #[test]
    fn catalog_entries_serialize_with_all_fields() {
        let entries = builtin_open_catalog();
        let first = &entries[0];
        let json = serde_json::to_string(first).expect("serialize");
        assert!(json.contains("\"id\":\"jwst-cosmic-cliffs-4k\""));
        assert!(json.contains("\"kind\":\"image\""));
        let parsed: CatalogEntry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(&parsed, first);
        assert_eq!(entries.len(), 3);
    }
}
