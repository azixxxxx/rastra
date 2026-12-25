//! Offline curated open-license catalog (`MITNC-1.0` content platform baseline).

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

/// Static curated open 4K/8K catalog (public-domain NASA/STScI, Commons, MIT/CC0 shaders).
pub fn builtin_open_catalog() -> Vec<CatalogEntry> {
    vec![
        entry(
            "jwst-cosmic-cliffs-4k",
            "JWST Cosmic Cliffs (Carina Nebula) 4K",
            "NASA/STScI",
            "space",
            "4K",
            "Public Domain",
            "NASA, ESA, CSA, STScI",
            "https://webbtelescope.org/resource-gallery/images",
            "image",
        ),
        entry(
            "jwst-pillars-creation-4k",
            "JWST Pillars of Creation 4K",
            "NASA/STScI",
            "space",
            "4K",
            "Public Domain",
            "NASA, ESA, CSA, STScI",
            "https://science.nasa.gov/mission/webb/",
            "image",
        ),
        entry(
            "hubble-ultra-deep-field-8k",
            "Hubble Ultra Deep Field 8K",
            "NASA/ESA Hubble",
            "space",
            "8K",
            "US-PD",
            "NASA, ESA, H. Teplitz and M. Rafelski (IPAC/Caltech), A. Koekemoer (STScI), R. Windhorst (ASU), Z. Levay (STScI)",
            "https://esahubble.org/images/",
            "image",
        ),
        entry(
            "nasa-svs-blue-marble-4k",
            "NASA SVS Blue Marble 4K",
            "NASA Scientific Visualization Studio",
            "earth",
            "4K",
            "Public Domain",
            "NASA Scientific Visualization Studio",
            "https://svs.gsfc.nasa.gov/",
            "image",
        ),
        entry(
            "nasa-svs-earth-at-night-4k",
            "NASA SVS Earth at Night 4K",
            "NASA Scientific Visualization Studio",
            "earth",
            "4K",
            "Public Domain",
            "NASA Scientific Visualization Studio",
            "https://svs.gsfc.nasa.gov/",
            "image",
        ),
        entry(
            "commons-aurora-borealis-4k",
            "Aurora Borealis Over Iceland 4K",
            "Wikimedia Commons Featured Pictures",
            "nature",
            "4K",
            "CC-BY-4.0",
            "Wikimedia Commons Featured Pictures contributors (see file page)",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_nature",
            "image",
        ),
        entry(
            "commons-sequoia-giants-8k",
            "Giant Sequoia Forest 8K",
            "Wikimedia Commons Featured Pictures",
            "nature",
            "8K",
            "CC0-1.0",
            "Wikimedia Commons Featured Pictures contributors",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_plants",
            "image",
        ),
        entry(
            "commons-sydney-opera-house-4k",
            "Sydney Opera House at Dusk 4K",
            "Wikimedia Commons Featured Pictures",
            "architecture",
            "4K",
            "CC-BY-4.0",
            "Wikimedia Commons Featured Pictures contributors",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_architecture",
            "image",
        ),
        entry(
            "commons-abstract-fluid-art-8k",
            "Abstract Fluid Art 8K",
            "Wikimedia Commons Featured Pictures",
            "abstract",
            "8K",
            "CC0-1.0",
            "Wikimedia Commons Featured Pictures contributors",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_art",
            "image",
        ),
        entry(
            "commons-milky-way-arch-4k",
            "Milky Way Arch Over Desert 4K",
            "Wikimedia Commons Featured Pictures",
            "space",
            "4K",
            "CC-BY-4.0",
            "Wikimedia Commons Featured Pictures contributors",
            "https://commons.wikimedia.org/wiki/Category:Featured_pictures_of_astronomy",
            "image",
        ),
        entry(
            "shader-aurora-builtin",
            "Aurora (Builtin Open Shader)",
            "Bloodpaper Builtin",
            "shader",
            "Native 4K+",
            "MIT",
            "Bloodpaper contributors",
            "builtin://aurora",
            "shader",
        ),
        entry(
            "shader-nebula-builtin",
            "Nebula (Builtin Open Shader)",
            "Bloodpaper Builtin",
            "shader",
            "Native 4K+",
            "MIT",
            "Bloodpaper contributors",
            "builtin://nebula",
            "shader",
        ),
    ]
}

/// Strict license whitelist: only permissive/open and public-domain licenses are allowed.
pub fn is_license_allowed(license: &str) -> bool {
    matches!(
        license.trim(),
        "Public Domain"
            | "US-PD"
            | "CC0-1.0"
            | "CC-BY-4.0"
            | "MIT"
            | "BSD-3-Clause"
            | "Apache-2.0"
    )
}

fn open_host_allowed(host: &str) -> bool {
    matches!(
        ascii_lower(host).as_str(),
        "images-assets.nasa.gov"
            | "svs.gsfc.nasa.gov"
            | "stsci-opo.org"
            | "webbtelescope.org"
            | "upload.wikimedia.org"
            | "commons.wikimedia.org"
            | "science.nasa.gov"
            | "esahubble.org"
    )
}

/// Allow only official open domains over `https://` or `builtin://` bundled open shaders.
pub fn is_open_host_allowed(url: &str) -> bool {
    if url
        .as_bytes()
        .iter()
        .any(|&c| c < 0x20 || c == 0x7F)
    {
        return false;
    }
    let low = ascii_lower(url.trim());
    if let Some(rest) = low.strip_prefix("builtin://") {
        if rest.is_empty() {
            return false;
        }
        return !rest
            .bytes()
            .any(|c| matches!(c, b'/' | b'\\' | b'?' | b'#'));
    }
    if !low.starts_with("https://") {
        return false;
    }
    let bytes = low.as_bytes();
    let mut end = bytes.len();
    let mut i = 8usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' || c == b'?' || c == b'#' {
            end = i;
            break;
        }
        if c == b'@' || c == b'\\' || c == b' ' {
            return false;
        }
        i += 1;
    }
    if end <= 8 {
        return false;
    }
    let authority = &low[8..end];
    let host = authority
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(authority);
    if host.is_empty() {
        return false;
    }
    open_host_allowed(host)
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
        assert!(entries.len() >= 10);
        let mut has_space = false;
        let mut has_nature = false;
        let mut has_arch = false;
        let mut has_shader = false;
        let mut has_4k = false;
        let mut has_8k = false;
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
            if e.category == "space" {
                has_space = true;
            }
            if e.category == "nature" || e.category == "earth" {
                has_nature = true;
            }
            if e.category == "architecture" || e.category == "abstract" {
                has_arch = true;
            }
            if e.kind == "shader" {
                has_shader = true;
            }
            if e.resolution.contains("4K") {
                has_4k = true;
            }
            if e.resolution.contains("8K") {
                has_8k = true;
            }
            for (j, other) in entries.iter().enumerate() {
                if i != j {
                    assert_ne!(e.id, other.id);
                }
            }
        }
        assert!(has_space);
        assert!(has_nature);
        assert!(has_arch);
        assert!(has_shader);
        assert!(has_4k);
        assert!(has_8k);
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
            "  MIT  ",
        ];
        for l in allowed {
            assert!(is_license_allowed(l), "should allow {l}");
        }
        let rejected = [
            "",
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
            "https://webbtelescope.org/resource-gallery/images",
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/a.png",
            "https://commons.wikimedia.org/wiki/File:Example.jpg",
            "https://science.nasa.gov/mission/webb/",
            "https://esahubble.org/images/heic0001a.jpg",
            "builtin://aurora",
            "https://COMMONS.WIKIMEDIA.ORG/wiki/File:X.jpg",
            "https://commons.wikimedia.org:443/wiki/File:X.jpg",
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
            "builtin://",
            "builtin://../evil",
            "builtin://aurora/extra",
            "ftp://commons.wikimedia.org/a.png",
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
        assert!(json.contains("\"sha256\":\"\""));
        assert!(json.contains("\"kind\":\"image\""));
        let parsed: CatalogEntry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(&parsed, first);
        assert_eq!(entries.len(), 12);
    }
}
