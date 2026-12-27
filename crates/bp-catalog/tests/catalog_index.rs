//! Contract tests over the real bundled `catalog/v1/index.json`.

use bp_catalog::index::{COLLECTIONS, DEFAULT_FX, MIN_HEIGHT, MIN_WIDTH};
use bp_catalog::{builtin_index, is_license_allowed, Index};

fn dhash_bits(hex: &str) -> u64 {
    u64::from_str_radix(hex, 16).expect("dhash64 must be 16 hex digits")
}

#[test]
fn builtin_catalog_meets_v1_contract() {
    let index = builtin_index().expect("bundled catalog/v1/index.json must parse and verify");
    let summary = index.verify(None).expect("canonical digest must verify");
    assert!(summary.entries >= 40, "expected 40+ hand-vetted entries, got {}", summary.entries);
    for (name, count) in &summary.collections {
        assert!(
            COLLECTIONS.contains(&name.as_str()),
            "unexpected collection {name}"
        );
        if name == "Museum CC0" {
            assert_eq!(*count, 0, "Museum CC0 scans/paintings are excluded in v2.1");
        } else {
            assert!(*count >= 10, "collection {name} has only {count} entries");
        }
    }
    let raw = std::fs::read_to_string("../../catalog/v1/index.json").expect("catalog/v1/index.json readable");
    let lower = raw.to_ascii_lowercase();
    assert!(!lower.contains("pexels"), "Pexels must not appear in built-in catalog");
    assert!(!lower.contains("unsplash"), "Unsplash must not appear in built-in catalog");
    assert!(!lower.contains("cc-by-sa"), "CC-BY-SA must not appear");
    assert!(!lower.contains("cc by-nc-sa"), "CC BY-NC-SA must not appear");
    assert!(!lower.contains("pixabay"), "Pixabay is BYOK only");
    assert!(!lower.contains("wallhaven"), "Wallhaven is opt-in only");
    assert!(raw.len() <= 100 * 1024, "index exceeds 100 KB budget");
    assert!(!raw.contains("utm_"), "tracking query params must be stripped");
    let lower = raw.to_ascii_lowercase();
    for junk in ["wellcome", "cleveland museum", "national gallery of art", "art institute of chicago", "metropolitan museum", "sake cup", "us navy", "metmuseum.org/crdimages"] {
        if junk == "metmuseum.org/crdimages" {
            // Met images must use the canonical images2.metmuseum.org host (no 302 redirects).
            assert!(!lower.contains("images.metmuseum.org"), "dead images.metmuseum.org 302 host found");
        } else {
            assert!(!lower.contains(junk), "museum junk {junk} found in v1 catalog");
        }
    }

    for entry in &index.entries {
        let src_lower = entry.source.to_ascii_lowercase();
        for museum in ["wellcome", "cleveland museum", "national gallery of art", "statens museum", "art institute of chicago", "metropolitan museum", "the met open access"] {
            assert!(!src_lower.contains(museum), "{}: museum junk source {}", entry.id, entry.source);
        }
        assert!(is_license_allowed(&entry.license), "{}: {}", entry.id, entry.license);
        assert!(entry.width >= MIN_WIDTH && entry.height >= MIN_HEIGHT, "{}: {}x{}", entry.id, entry.width, entry.height);
        assert!(entry.width > entry.height, "{}: must be landscape", entry.id);
        assert!(entry.width as f64 / entry.height as f64 >= 1.3, "{}: aspect too narrow", entry.id);
        let min_luma = if entry.collection == "Orbital 8K" { 0.008 } else { 0.015 };
        assert!((min_luma..=0.78).contains(&entry.luma), "{}: luma {} outside wallpaper range", entry.id, entry.luma);
        assert_ne!(entry.master_url, entry.thumb_480_url, "{}: master == thumb", entry.id);
        assert!(!entry.master_url.contains('?'), "{}: tracking query on master_url", entry.id);
        assert!(DEFAULT_FX.contains(&entry.default_fx.as_str()));
        assert!(entry.master_url.starts_with("https://"));
        assert!(entry.thumb_480_url.starts_with("https://"));
        assert_eq!(entry.sha256.len(), 64);
        assert_eq!(entry.dhash64.len(), 16);
        assert!(entry.luma >= 0.0 && entry.luma <= 1.0);
    }
}

#[test]
fn builtin_catalog_dedup_hamming_and_sha() {
    let index = builtin_index().expect("bundled catalog");
    for i in 0..index.entries.len() {
        for j in (i + 1)..index.entries.len() {
            let a = &index.entries[i];
            let b = &index.entries[j];
            assert_ne!(a.id, b.id);
            assert_ne!(a.sha256, b.sha256, "duplicate sha256 for {} and {}", a.id, b.id);
            let dist = (dhash_bits(&a.dhash64) ^ dhash_bits(&b.dhash64)).count_ones();
            assert!(dist > 6, "near-duplicate dHash ({} bits) for {} and {}", dist, a.id, b.id);
        }
    }
}

#[test]
fn builtin_catalog_roundtrip_reparse() {
    let index = builtin_index().expect("bundled catalog");
    let text = index.to_json();
    let reparsed = Index::parse(text.as_bytes()).expect("serialized index must reparse");
    assert_eq!(reparsed, index);
    let reserialized = reparsed.to_json();
    assert_eq!(text, reserialized, "to_json must be stable");
}
