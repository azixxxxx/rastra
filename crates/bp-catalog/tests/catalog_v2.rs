//! Contract tests over the real `catalog/v2/` (`rastra.catalog.v2`) produced by
//! `scripts/curate-catalog.py --v2`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bp_catalog::cache::ManifestBucket;
use bp_catalog::fetcher::MemoryFetcher;
use bp_catalog::index::index_v2::{
    decode_details, decode_index, index_bucket_key, install_v2, load_details_lazy, load_installed_v2,
    load_v2_or_v1, CatalogTier, V2Manifest, Aspect, MAX_ENTRIES, MAX_INDEX_LZ4_BYTES_CAP,
    MAX_INDEX_RAW_BYTES, ResolutionTier, GITHUB_RAW_V2_MANIFEST_URL,
};
use bp_catalog::index::DEFAULT_FX;
use bp_catalog::{builtin_index, is_license_allowed};

fn index_luma(entry: &bp_catalog::index::index_v2::V2Entry) -> f64 {
    entry.luma()
}

fn v2_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/v2")
}

fn load_real() -> (V2Manifest, Vec<u8>, Vec<u8>) {
    let dir = v2_dir();
    let manifest_bytes = std::fs::read(dir.join("manifest.json")).expect("catalog/v2/manifest.json readable");
    let index_bytes = std::fs::read(dir.join("index.lz4")).expect("catalog/v2/index.lz4 readable");
    let manifest = V2Manifest::parse(&manifest_bytes).expect("manifest parses");
    manifest.verify(None).expect("manifest digest verifies");
    (manifest, manifest_bytes, index_bytes)
}

#[test]
fn v2_catalog_meets_contract() {
    let (manifest, _, index_bytes) = load_real();
    assert_eq!(manifest.schema, "rastra.catalog.v2");
    assert!(manifest.revision >= 2, "v2.1 zero-junk catalog must bump revision >= 2");
    assert!(manifest.entry_count as usize >= 40, "expected >= 40 hand-vetted curated entries, got {}", manifest.entry_count);
    assert!(manifest.entry_count as usize <= 200, "hand-vetted zero-junk pack must stay focused (<= 200), got {}", manifest.entry_count);
    assert!(manifest.entry_count as usize <= MAX_ENTRIES);
    assert!(manifest.index_lz4_bytes <= MAX_INDEX_LZ4_BYTES_CAP, "index.lz4 exceeds 2 MiB cap");
    assert!(manifest.index_lz4_bytes <= 2 * 1024 * 1024);
    assert!(manifest.index_raw_bytes <= MAX_INDEX_RAW_BYTES as u64);
    assert_eq!(index_bytes.len() as u64, manifest.index_lz4_bytes);
    assert!(manifest.details_shards.len() <= 64);

    let index = decode_index(&manifest, &index_bytes).expect("index.lz4 decodes and validates");
    assert_eq!(index.len(), manifest.entry_count as usize);
    assert_eq!(index.shard_count(), manifest.details_shards.len());

    let mut shard_entry_sum = 0u32;
    let mut shard_details: Vec<Vec<bp_catalog::index::index_v2::DetailsEntry>> = Vec::new();
    for shard in &manifest.details_shards {
        shard_entry_sum += shard.entry_count;
        let path = v2_dir().join(&shard.file);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(bytes.len() as u64, shard.lz4_bytes);
        let details = decode_details(shard, &bytes).unwrap_or_else(|e| panic!("{}: {e}", shard.file));
        assert_eq!(details.entries.len(), shard.entry_count as usize);
        for d in &details.entries {
            assert_eq!(d.sha256.len(), 64);
            assert!(DEFAULT_FX.contains(&d.default_fx.as_str()));
            assert!(d.master_url.starts_with("https://"));
            assert!(d.thumb_url.starts_with("https://"));
            assert!(d.license_url.starts_with("https://"));
            assert!(!d.attribution.is_empty());
            let lower = d.attribution.to_ascii_lowercase();
            assert!(!lower.contains("pexels") && !lower.contains("unsplash") && !lower.contains("pixabay") && !lower.contains("wallhaven"));
        }
        shard_details.push(details.entries);
    }
    assert_eq!(shard_entry_sum, manifest.entry_count);

    // Distribution + per-entry policy checks.
    let mut counts_aspect = [0usize; 4];
    let mut counts_res = [0usize; 3];
    let mut ids = HashSet::new();
    let mut shas = HashSet::new();
    let mut dhashes: Vec<u64> = Vec::with_capacity(index.len());
    let mut offset = 0usize;
    for entry in index.iter() {
        assert!(ids.insert(entry.id.clone()), "duplicate id {}", entry.id);
        assert!(is_license_allowed(index.license_of(entry).unwrap()));
        let src = index.source_of(entry).unwrap();
        assert!(!src.is_empty());
        assert!(
            matches!(src, "Wikimedia Commons" | "ESA/Hubble" | "NASA Image and Video Library"),
            "unexpected v2 source {src}"
        );
        assert!(entry.width >= 1920 && entry.height >= 1080, "{}: {}x{}", entry.id, entry.width, entry.height);
        assert!(entry.width > entry.height && (entry.width as f64 / entry.height as f64) >= 1.3, "{}: must be landscape ({}x{})", entry.id, entry.width, entry.height);
        assert_eq!(Aspect::from_dimensions(entry.width, entry.height), entry.aspect, "{}", entry.id);
        assert!(!index.tag_names(entry).is_empty(), "{} has no tags", entry.id);
        counts_aspect[entry.aspect.code() as usize] += 1;
        match entry.resolution().expect("entry resolution tier") {
            ResolutionTier::R1080p => counts_res[0] += 1,
            ResolutionTier::R2k => counts_res[1] += 1,
            ResolutionTier::R4k => counts_res[2] += 1,
        }
        // Verify the matching details record invariants.
        let d = &shard_details[entry.shard_id as usize][entry.detail_index as usize];
        assert_ne!(d.master_url, d.thumb_url, "{}: master == thumb", entry.id);
        assert!(d.master_url.starts_with("https://") && d.thumb_url.starts_with("https://"));
        let lower_attr = d.attribution.to_ascii_lowercase();
        for bad in ["wellcome", "cleveland museum", "national gallery of art", "statens museum", "art institute of chicago", "metropolitan museum"] {
            assert!(!lower_attr.contains(bad), "{}: museum junk attribution", entry.id);
        }
        assert!((0.008..=0.78).contains(&index_luma(entry)), "{}: luma {} out of wallpaper range", entry.id, index_luma(entry));
        assert!(shas.insert(d.sha256.clone()), "duplicate master sha256 for {}", entry.id);
        assert_ne!(d.dhash64, 0);
        dhashes.push(d.dhash64);
        offset += 1;
    }
    assert_eq!(offset, index.len());
    // Aspect mix must cover all three ADR buckets.
    assert!(counts_aspect[0] > 0 && counts_aspect[1] > 0 && counts_aspect[2] > 0, "aspect mix {counts_aspect:?}");
    // All resolution tiers represented.
    assert!(counts_res[0] > 0 && counts_res[1] > 0 && counts_res[2] > 0, "resolution mix {counts_res:?}");

    // dHash dedup invariant: Hamming distance > 6 for every pair (bucketed pigeonhole prefilter).
    let mut buckets: [std::collections::HashMap<u16, Vec<u64>>; 4] = Default::default();
    for &dh in &dhashes {
        for (k, bucket) in buckets.iter().enumerate() {
            let cv = ((dh >> (16 * k)) & 0xFFFF) as u16;
            for b in 0..16u32 {
                if let Some(list) = bucket.get(&(cv ^ (1u16 << b))) {
                    for &other in list {
                        assert!((other ^ dh).count_ones() > 6, "near-duplicate dHash pair");
                    }
                }
            }
            if let Some(list) = bucket.get(&cv) {
                for &other in list {
                    assert!((other ^ dh).count_ones() > 6, "near-duplicate dHash pair");
                }
            }
        }
        for (k, bucket) in buckets.iter_mut().enumerate() {
            let cv = ((dh >> (16 * k)) & 0xFFFF) as u16;
            bucket.entry(cv).or_default().push(dh);
        }
    }

    // Repository weight guard: compressed catalog stays lightweight, zero embedded JPEG/base64.
    let mut total_bytes = 0u64;
    for entry in std::fs::read_dir(v2_dir()).unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() {
            total_bytes += std::fs::metadata(&p).unwrap().len();
        }
    }
    assert!(total_bytes <= 10 * 1024 * 1024, "catalog/v2 is {total_bytes} bytes (> 10 MiB budget)");
    let manifest_text = std::fs::read_to_string(v2_dir().join("manifest.json")).unwrap();
    assert!(!manifest_text.to_ascii_lowercase().contains("data:image"));
    assert!(!manifest_text.to_ascii_lowercase().contains("pexels"));
    assert!(!manifest_text.to_ascii_lowercase().contains("wallhaven"));
}

#[test]
fn v2_install_load_and_lazy_details_work_with_real_catalog() {
    let (manifest, manifest_bytes, index_bytes) = load_real();
    let dir = std::env::temp_dir().join(format!("bp-catalog-v2-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut bucket = ManifestBucket::open(&dir).unwrap();
    let loaded = install_v2(&mut bucket, &manifest_bytes, &index_bytes, 100).unwrap();
    assert_eq!(loaded.manifest, manifest);
    assert_eq!(loaded.index.len(), manifest.entry_count as usize);
    assert!(bucket.keys().iter().any(|k| k == &index_bucket_key(manifest.revision)));

    // Reopen from disk and load the installed v2 tier.
    drop(bucket);
    let mut bucket = ManifestBucket::open(&dir).unwrap();
    let reloaded = load_installed_v2(&mut bucket, 200).expect("installed v2 must reload");
    assert_eq!(reloaded.manifest, manifest);
    assert_eq!(reloaded.index.len(), manifest.entry_count as usize);
    match load_v2_or_v1(&mut bucket, 200, &builtin_index().unwrap()) {
        CatalogTier::V2(v) => assert_eq!(v.manifest.revision, manifest.revision),
        CatalogTier::V1(_) => panic!("expected v2 tier"),
    }

    // Lazy details: fetch once from the mock mirror, then hit the bucket cache.
    let base = "https://raw.githubusercontent.com/azixxxxx/rastra/main/catalog/v2";
    let shard = &manifest.details_shards[0];
    let shard_bytes = std::fs::read(v2_dir().join(&shard.file)).unwrap();
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(&format!("{base}/{}", shard.file), 200, shard_bytes);
    let d1 = load_details_lazy(&mut bucket, &mut fetcher, &manifest, 0, base, 300).unwrap();
    assert_eq!(d1.entries.len(), shard.entry_count as usize);
    let d2 = load_details_lazy(&mut bucket, &mut fetcher, &manifest, 0, base, 310).unwrap();
    assert_eq!(d1, d2);
    assert_eq!(fetcher.requests.len(), 1, "cached shard must not refetch");
    drop(bucket);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v2_manifest_endpoint_constants_are_consistent() {
    assert!(GITHUB_RAW_V2_MANIFEST_URL.ends_with("/catalog/v2/manifest.json"));
    assert!(GITHUB_RAW_V2_MANIFEST_URL.starts_with("https://raw.githubusercontent.com/"));
}
