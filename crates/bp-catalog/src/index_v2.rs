//! `rastra.catalog.v2`: compressed external 10k catalog with rollback-protected manifest,
//! LZ4 block index/details shards, lazy shard loading, and atomic update fallback
//! (`last-known-good v2 -> built-in v1`). See `docs/adr/0009`.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use crate::cache::buckets::ManifestBucket;
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::index::{Index, Signature, SignatureVerifier};
use crate::json::{self, Value};
use crate::sha256::{is_hex_lower, sha256_hex};

#[path = "v2_codec.rs"]
pub mod codec;

pub use codec::{
    compress_lz4, decompress_lz4, encode_details_raw, encode_index_raw, parse_details_raw,
    parse_index_raw, MAX_DETAILS_LZ4_BYTES, MAX_INDEX_LZ4_BYTES,
};

/// Schema identifier for the v2 manifest.
pub const V2_SCHEMA: &str = "rastra.catalog.v2";
/// Maximum number of entries in catalog v2.
pub const MAX_ENTRIES: usize = 10_000;
/// Maximum compressed index size (`2 MiB`).
pub const MAX_INDEX_LZ4_BYTES_CAP: u64 = 2 * 1024 * 1024;
/// Maximum uncompressed index size (`8 MiB`).
pub const MAX_INDEX_RAW_BYTES: usize = 8 * 1024 * 1024;
/// Maximum uncompressed details shard size (`8 MiB`).
pub const MAX_DETAILS_RAW_BYTES: usize = 8 * 1024 * 1024;
/// Maximum manifest document size (`256 KiB`).
pub const MAX_V2_MANIFEST_BYTES: u64 = 256 * 1024;
/// Maximum details shards per catalog.
pub const MAX_SHARDS: usize = 64;
/// Maximum tag ids stored inline per entry.
pub const MAX_TAGS_PER_ENTRY: usize = 4;
/// Minimum master width for v2 entries.
pub const MIN_WIDTH: u32 = 1920;
/// Minimum master height for v2 entries.
pub const MIN_HEIGHT: u32 = 1080;
/// Maximum accepted master dimension.
pub const MAX_DIM: u32 = 32768;

/// Magic header of the raw v2 index.
pub const INDEX_MAGIC: &[u8; 8] = b"RSTRC2IX";
/// Magic header of a raw v2 details shard.
pub const DETAILS_MAGIC: &[u8; 8] = b"RSTRC2DT";
/// Fixed index header size.
pub const INDEX_HEADER_SIZE: usize = 32;
/// Fixed index entry record size.
pub const INDEX_RECORD_SIZE: usize = 42;
/// Fixed details header size.
pub const DETAILS_HEADER_SIZE: usize = 32;
/// Fixed details record size.
pub const DETAILS_RECORD_SIZE: usize = 68;

/// Default GitHub raw manifest URL for catalog v2.
pub const GITHUB_RAW_V2_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/azixxxxx/rastra/main/catalog/v2/manifest.json";
/// Bucket key holding the active v2 manifest.
pub const MANIFEST_BUCKET_KEY: &str = "v2/manifest.json";
/// Bucket key holding the last-known-good v2 manifest backup.
pub const PREV_MANIFEST_BUCKET_KEY: &str = "v2/manifest.prev.json";

/// Embedded verified `catalog/v2/manifest.json` so release binaries always carry the latest
/// hand-vetted curated catalog revision and auto-upgrade stale cached revisions offline.
pub fn builtin_v2_manifest_bytes() -> &'static [u8] {
    include_bytes!("../../../catalog/v2/manifest.json")
}

/// Embedded verified `catalog/v2/index.lz4` matching [`builtin_v2_manifest_bytes`].
pub fn builtin_v2_index_bytes() -> &'static [u8] {
    include_bytes!("../../../catalog/v2/index.lz4")
}

/// Embedded verified `catalog/v2/details-XX.lz4` shard matching [`builtin_v2_manifest_bytes`].
pub fn builtin_v2_shard_bytes(shard_id: u16) -> Option<&'static [u8]> {
    match shard_id {
        0 => Some(include_bytes!("../../../catalog/v2/details-00.lz4")),
        1 => Some(include_bytes!("../../../catalog/v2/details-01.lz4")),
        2 => Some(include_bytes!("../../../catalog/v2/details-02.lz4")),
        3 => Some(include_bytes!("../../../catalog/v2/details-03.lz4")),
        _ => None,
    }
}

/// Aspect-ratio bucket verified from real master dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aspect {
    /// `16:9` (`1.778 ± 1%`).
    Ratio16x9,
    /// `16:10` (`1.600 ± 1%`).
    Ratio16x10,
    /// `21:9` (`2.370 ± 3%`, covering `2560x1080` and `3440x1440`).
    Ratio21x9,
    /// Any other ratio (not part of curated v2 entries).
    Other,
}

impl Aspect {
    /// Classify dimensions into the ADR-0009 aspect buckets using exact integer math.
    pub fn from_dimensions(width: u32, height: u32) -> Self {
        if width == 0 || height == 0 {
            return Aspect::Other;
        }
        let w = width as u64;
        let h = height as u64;
        // 16:9 ±1%: |w/h - 16/9| <= 0.01 * 16/9  <=>  |9w - 16h| * 100 <= 16h
        if (9 * w).abs_diff(16 * h) * 100 <= 16 * h {
            return Aspect::Ratio16x9;
        }
        // 16:10 ±1%: |w/h - 16/10| <= 0.01 * 16/10 <=> |10w - 16h| * 100 <= 16h
        if (10 * w).abs_diff(16 * h) * 100 <= 16 * h {
            return Aspect::Ratio16x10;
        }
        // 21:9 ±3%: |w/h - 2.370| <= 0.03 * 2.370  <=>  |1000w - 2370h| * 100 <= 2370h * 3
        if (1000 * w).abs_diff(2370 * h) * 100 <= 2370 * h * 3 {
            return Aspect::Ratio21x9;
        }
        Aspect::Other
    }

    /// Canonical string label.
    pub fn as_str(&self) -> &'static str {
        match self {
            Aspect::Ratio16x9 => "16:9",
            Aspect::Ratio16x10 => "16:10",
            Aspect::Ratio21x9 => "21:9",
            Aspect::Other => "other",
        }
    }

    /// Binary code stored in the index.
    pub fn code(&self) -> u8 {
        match self {
            Aspect::Ratio16x9 => 0,
            Aspect::Ratio16x10 => 1,
            Aspect::Ratio21x9 => 2,
            Aspect::Other => 3,
        }
    }

    /// Decode a binary aspect code.
    pub fn from_code(code: u8) -> Result<Self, CatalogError> {
        match code {
            0 => Ok(Aspect::Ratio16x9),
            1 => Ok(Aspect::Ratio16x10),
            2 => Ok(Aspect::Ratio21x9),
            3 => Ok(Aspect::Other),
            other => Err(CatalogError::Invalid(format!("invalid aspect code {other}"))),
        }
    }
}

/// Resolution tier per ADR-0009.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResolutionTier {
    /// `1080p+`: `width >= 1920 && height >= 1080`.
    R1080p,
    /// `2K+`: `width >= 2560 && height >= 1440`.
    R2k,
    /// `4K+`: `width >= 3840 && height >= 2160`.
    R4k,
}

impl ResolutionTier {
    /// Highest tier satisfied by `(width, height)`, or `None` below 1080p.
    pub fn classify(width: u32, height: u32) -> Option<Self> {
        if width >= 3840 && height >= 2160 {
            Some(ResolutionTier::R4k)
        } else if width >= 2560 && height >= 1440 {
            Some(ResolutionTier::R2k)
        } else if width >= 1920 && height >= 1080 {
            Some(ResolutionTier::R1080p)
        } else {
            None
        }
    }

    /// True when `(width, height)` satisfies this tier (inclusive of higher tiers).
    pub fn matches(&self, width: u32, height: u32) -> bool {
        match self {
            ResolutionTier::R1080p => width >= 1920 && height >= 1080,
            ResolutionTier::R2k => width >= 2560 && height >= 1440,
            ResolutionTier::R4k => width >= 3840 && height >= 2160,
        }
    }

    /// Canonical filter label.
    pub fn as_str(&self) -> &'static str {
        match self {
            ResolutionTier::R1080p => "1080p+",
            ResolutionTier::R2k => "2K+",
            ResolutionTier::R4k => "4K+",
        }
    }
}

/// One compact index entry (strings inlined from the string tables at decode time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2Entry {
    /// Stable lowercase id.
    pub id: String,
    /// Human title.
    pub title: String,
    /// Master width.
    pub width: u32,
    /// Master height.
    pub height: u32,
    /// Mean relative luminance quantized to `u16`.
    pub luma_u16: u16,
    /// Ordinal inside the details shard referenced by `shard_id`.
    pub detail_index: u16,
    /// Details shard id.
    pub shard_id: u16,
    /// Inline tag ids (first `tag_count` slots are valid).
    pub tag_ids: [u16; MAX_TAGS_PER_ENTRY],
    /// Number of valid tag ids.
    pub tag_count: u8,
    /// Dominant sRGB color from the thumbnail.
    pub color: [u8; 3],
    /// Verified aspect bucket.
    pub aspect: Aspect,
    /// Index into [`V2Index::sources`].
    pub source_code: u8,
    /// Index into [`V2Index::licenses`].
    pub license_code: u8,
}

impl V2Entry {
    /// Mean relative luminance in `0.0..=1.0`.
    pub fn luma(&self) -> f64 {
        f64::from(self.luma_u16) / 65535.0
    }

    /// Highest resolution tier satisfied by this entry.
    pub fn resolution(&self) -> Option<ResolutionTier> {
        ResolutionTier::classify(self.width, self.height)
    }
}

/// Decoded v2 index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2Index {
    shard_count: usize,
    tags: Vec<String>,
    licenses: Vec<String>,
    sources: Vec<String>,
    entries: Vec<V2Entry>,
}

impl V2Index {
    /// Build an index from parts (used by tests/tools).
    pub fn new(shard_count: usize, tags: Vec<String>, licenses: Vec<String>, sources: Vec<String>, entries: Vec<V2Entry>) -> Self {
        Self { shard_count, tags, licenses, sources, entries }
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of details shards referenced.
    pub fn shard_count(&self) -> usize {
        self.shard_count
    }

    /// Entries sorted ascending by id.
    pub fn entries(&self) -> &[V2Entry] {
        &self.entries
    }

    /// Iterate entries.
    pub fn iter(&self) -> std::slice::Iter<'_, V2Entry> {
        self.entries.iter()
    }

    /// Tag table.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// License table.
    pub fn licenses(&self) -> &[String] {
        &self.licenses
    }

    /// Source table.
    pub fn sources(&self) -> &[String] {
        &self.sources
    }

    /// Resolve the license string for an entry.
    pub fn license_of(&self, entry: &V2Entry) -> Option<&str> {
        self.licenses.get(entry.license_code as usize).map(String::as_str)
    }

    /// Resolve the source string for an entry.
    pub fn source_of(&self, entry: &V2Entry) -> Option<&str> {
        self.sources.get(entry.source_code as usize).map(String::as_str)
    }

    /// Resolve valid tag strings for an entry.
    pub fn tag_names(&self, entry: &V2Entry) -> Vec<&str> {
        let n = (entry.tag_count as usize).min(MAX_TAGS_PER_ENTRY);
        entry.tag_ids[..n]
            .iter()
            .filter_map(|&t| self.tags.get(t as usize).map(String::as_str))
            .collect()
    }

    /// Look up an entry by exact id (binary search over sorted ids).
    pub fn find_by_id(&self, id: &str) -> Option<&V2Entry> {
        self.entries.binary_search_by(|e| e.id.as_str().cmp(id)).ok().map(|i| &self.entries[i])
    }
}

/// One details record: URLs, attribution, license URL, master SHA-256, dHash, default FX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsEntry {
    /// Master asset URL (catalog allowlist).
    pub master_url: String,
    /// 480px thumbnail URL (catalog allowlist).
    pub thumb_url: String,
    /// Full attribution text.
    pub attribution: String,
    /// License URL.
    pub license_url: String,
    /// Lowercase hex SHA-256 of exact master bytes.
    pub sha256: String,
    /// 64-bit difference hash.
    pub dhash64: u64,
    /// Default FX pass name.
    pub default_fx: String,
}

/// Decoded details shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2Details {
    /// Shard id from the manifest.
    pub shard_id: u16,
    /// Entries in index `detail_index` order.
    pub entries: Vec<DetailsEntry>,
}

/// Manifest reference to one details shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardRef {
    /// Shard id (0-based).
    pub shard: u16,
    /// File name (`details-<shard>.lz4`, no path separators).
    pub file: String,
    /// SHA-256 of compressed shard bytes.
    pub sha256: String,
    /// Compressed byte size.
    pub lz4_bytes: u64,
    /// Uncompressed byte size.
    pub raw_bytes: u64,
    /// Number of entries stored in this shard.
    pub entry_count: u32,
}

/// Parsed `catalog/v2/manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2Manifest {
    /// Schema identifier (`rastra.catalog.v2`).
    pub schema: String,
    /// Monotonic revision (rollback protection).
    pub revision: u64,
    /// ISO-8601 generation timestamp.
    pub generated_at: String,
    /// Number of entries across all shards (`<= 10_000`).
    pub entry_count: u32,
    /// SHA-256 of `index.lz4`.
    pub index_lz4_sha256: String,
    /// Compressed index size (`<= 2 MiB`).
    pub index_lz4_bytes: u64,
    /// Uncompressed index size (`<= 8 MiB`).
    pub index_raw_bytes: u64,
    /// Details shards.
    pub details_shards: Vec<ShardRef>,
    /// Signature/digest block.
    pub signature: Option<Signature>,
}

fn check_text(field: &str, value: &str, max_len: usize) -> Result<(), CatalogError> {
    if value.trim().is_empty() {
        return Err(CatalogError::Invalid(format!("{field} must not be empty")));
    }
    if value.len() > max_len {
        return Err(CatalogError::Invalid(format!("{field} exceeds {max_len} bytes")));
    }
    if value.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(CatalogError::Invalid(format!("{field} contains control characters")));
    }
    Ok(())
}

fn validate_shard_file(file: &str) -> Result<(), CatalogError> {
    let ok = file.starts_with("details-")
        && file.ends_with(".lz4")
        && file.len() > 12
        && file.len() <= 64
        && file[8..file.len() - 4]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        return Err(CatalogError::Invalid(format!("invalid shard file name '{file}'")));
    }
    Ok(())
}

impl V2Manifest {
    /// Parse and structurally validate a v2 manifest (signature verified separately via [`Self::verify`]).
    pub fn parse(input: &[u8]) -> Result<Self, CatalogError> {
        if input.len() as u64 > MAX_V2_MANIFEST_BYTES {
            return Err(CatalogError::SizeCap { cap: MAX_V2_MANIFEST_BYTES, got: input.len() as u64 });
        }
        let root = json::parse_with_limits(input, MAX_V2_MANIFEST_BYTES as usize, 16)?;
        let obj = root.as_object().ok_or_else(|| CatalogError::Invalid("v2 manifest must be an object".into()))?;
        let allowed = [
            "schema",
            "revision",
            "generated_at",
            "entry_count",
            "index_lz4_sha256",
            "index_lz4_bytes",
            "index_raw_bytes",
            "details_shards",
            "signature",
        ];
        for (k, _) in obj {
            if !allowed.contains(&k.as_str()) {
                return Err(CatalogError::Invalid(format!("unknown v2 manifest field '{k}'")));
            }
        }
        let schema = root.str_field("schema").unwrap_or("").to_string();
        if schema != V2_SCHEMA {
            return Err(CatalogError::Invalid(format!("unsupported v2 schema '{schema}'")));
        }
        let revision = root
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid("v2 manifest missing revision".into()))?;
        if revision == 0 {
            return Err(CatalogError::Invalid("v2 revision must be >= 1".into()));
        }
        let generated_at = root.str_field("generated_at").unwrap_or("").to_string();
        check_text("generated_at", &generated_at, 40)?;
        if !generated_at.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'T' | b'Z' | b'.' | b'+')) {
            return Err(CatalogError::Invalid("generated_at must be ISO-8601".into()));
        }
        let entry_count = root
            .get("entry_count")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid("v2 manifest missing entry_count".into()))?;
        if entry_count == 0 || entry_count as usize > MAX_ENTRIES {
            return Err(CatalogError::Invalid(format!("entry_count {entry_count} outside 1..={MAX_ENTRIES}")));
        }
        let index_lz4_sha256 = root.str_field("index_lz4_sha256").unwrap_or("").to_string();
        if !is_hex_lower(&index_lz4_sha256, 64) {
            return Err(CatalogError::Invalid("index_lz4_sha256 must be 64 lowercase hex".into()));
        }
        let index_lz4_bytes = root
            .get("index_lz4_bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid("v2 manifest missing index_lz4_bytes".into()))?;
        if index_lz4_bytes == 0 || index_lz4_bytes > MAX_INDEX_LZ4_BYTES_CAP {
            return Err(CatalogError::SizeCap { cap: MAX_INDEX_LZ4_BYTES_CAP, got: index_lz4_bytes });
        }
        let index_raw_bytes = root
            .get("index_raw_bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid("v2 manifest missing index_raw_bytes".into()))?;
        let min_raw = (INDEX_HEADER_SIZE + entry_count as usize * INDEX_RECORD_SIZE) as u64;
        if index_raw_bytes < min_raw || index_raw_bytes > MAX_INDEX_RAW_BYTES as u64 {
            return Err(CatalogError::Invalid(format!("index_raw_bytes {index_raw_bytes} outside {min_raw}..={MAX_INDEX_RAW_BYTES}")));
        }
        let shards_val = root
            .get("details_shards")
            .and_then(Value::as_array)
            .ok_or_else(|| CatalogError::Invalid("v2 manifest missing details_shards".into()))?;
        if shards_val.is_empty() || shards_val.len() > MAX_SHARDS {
            return Err(CatalogError::Invalid(format!("details_shards count {} outside 1..={MAX_SHARDS}", shards_val.len())));
        }
        let mut details_shards = Vec::with_capacity(shards_val.len());
        let mut sum_entries: u64 = 0;
        for (i, v) in shards_val.iter().enumerate() {
            let shard = v
                .get("shard")
                .and_then(Value::as_u64)
                .ok_or_else(|| CatalogError::Invalid("shard ref missing shard id".into()))?;
            let shard = u16::try_from(shard).map_err(|_| CatalogError::Invalid("shard id out of range".into()))?;
            if shard as usize >= MAX_SHARDS || shard as usize != i {
                return Err(CatalogError::Invalid(format!("shard id {shard} must be positional ({i})")));
            }
            if details_shards.iter().any(|s: &ShardRef| s.shard == shard) {
                return Err(CatalogError::Invalid(format!("duplicate shard id {shard}")));
            }
            let file = v.str_field("file").unwrap_or("").to_string();
            validate_shard_file(&file)?;
            let sha256 = v.str_field("sha256").unwrap_or("").to_string();
            if !is_hex_lower(&sha256, 64) {
                return Err(CatalogError::Invalid(format!("shard {shard}: sha256 must be 64 lowercase hex")));
            }
            let lz4_bytes = v
                .get("lz4_bytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| CatalogError::Invalid(format!("shard {shard}: missing lz4_bytes")))?;
            if lz4_bytes == 0 || lz4_bytes > MAX_DETAILS_LZ4_BYTES {
                return Err(CatalogError::SizeCap { cap: MAX_DETAILS_LZ4_BYTES, got: lz4_bytes });
            }
            let raw_bytes = v
                .get("raw_bytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| CatalogError::Invalid(format!("shard {shard}: missing raw_bytes")))?;
            let shard_entries = v
                .get("entry_count")
                .and_then(Value::as_u64)
                .ok_or_else(|| CatalogError::Invalid(format!("shard {shard}: missing entry_count")))?;
            if shard_entries == 0 || shard_entries as usize > MAX_ENTRIES {
                return Err(CatalogError::Invalid(format!("shard {shard}: entry_count out of range")));
            }
            let min_shard_raw = DETAILS_HEADER_SIZE as u64 + shard_entries * DETAILS_RECORD_SIZE as u64;
            if raw_bytes < min_shard_raw || raw_bytes > MAX_DETAILS_RAW_BYTES as u64 {
                return Err(CatalogError::Invalid(format!("shard {shard}: raw_bytes {raw_bytes} out of range")));
            }
            sum_entries += shard_entries;
            details_shards.push(ShardRef {
                shard,
                file,
                sha256,
                lz4_bytes,
                raw_bytes,
                entry_count: shard_entries as u32,
            });
        }
        if sum_entries != entry_count {
            return Err(CatalogError::Invalid(format!(
                "details_shards entry sum {sum_entries} != entry_count {entry_count}"
            )));
        }
        let signature = match root.get("signature") {
            Some(Value::Null) | None => None,
            Some(v) => {
                let sig_obj = v.as_object().ok_or_else(|| CatalogError::Invalid("signature must be object".into()))?;
                if sig_obj.len() != 3 {
                    return Err(CatalogError::Invalid("signature must have alg, key_id, value_hex".into()));
                }
                for (k, _) in sig_obj {
                    if !["alg", "key_id", "value_hex"].contains(&k.as_str()) {
                        return Err(CatalogError::Invalid(format!("unknown signature field '{k}'")));
                    }
                }
                let alg = v.str_field("alg").unwrap_or("").to_string();
                let alg_len = match alg.as_str() {
                    "sha256-digest" => 64,
                    "ed25519" => 128,
                    _ => return Err(CatalogError::Signature(format!("unsupported alg '{alg}'"))),
                };
                let key_id = v.str_field("key_id").unwrap_or("").to_string();
                let value_hex = v.str_field("value_hex").unwrap_or("").to_string();
                if key_id.is_empty() || key_id.len() > 64 {
                    return Err(CatalogError::Signature("invalid key_id".into()));
                }
                if !is_hex_lower(&value_hex, alg_len) {
                    return Err(CatalogError::Signature(format!(
                        "signature value for '{alg}' must be {alg_len} lowercase hex chars"
                    )));
                }
                Some(Signature { alg, key_id, value_hex })
            }
        };
        Ok(Self {
            schema,
            revision,
            generated_at,
            entry_count: entry_count as u32,
            index_lz4_sha256,
            index_lz4_bytes,
            index_raw_bytes,
            details_shards,
            signature,
        })
    }

    /// Canonical digest payload shared with `scripts/curate-catalog.py --v2`.
    pub fn canonical_payload(&self) -> String {
        let mut s = String::from("rastra.catalog.v2\n");
        let _ = writeln!(s, "revision={}", self.revision);
        let _ = writeln!(s, "generated_at={}", self.generated_at);
        let _ = writeln!(s, "entry_count={}", self.entry_count);
        let _ = writeln!(s, "index_lz4_sha256={}", self.index_lz4_sha256);
        let _ = writeln!(s, "index_lz4_bytes={}", self.index_lz4_bytes);
        let _ = writeln!(s, "index_raw_bytes={}", self.index_raw_bytes);
        let mut shards = self.details_shards.clone();
        shards.sort_by_key(|s| s.shard);
        for sh in shards {
            let _ = writeln!(
                s,
                "shard={}:{}:{}:{}:{}:{}",
                sh.shard, sh.file, sh.sha256, sh.lz4_bytes, sh.raw_bytes, sh.entry_count
            );
        }
        s
    }

    /// Canonical lowercase hex digest.
    pub fn canonical_digest(&self) -> String {
        sha256_hex(self.canonical_payload().as_bytes())
    }

    /// Verify signature/digest over the canonical payload.
    pub fn verify(&self, verifier: Option<&dyn SignatureVerifier>) -> Result<(), CatalogError> {
        let sig = self
            .signature
            .as_ref()
            .ok_or_else(|| CatalogError::Signature("v2 manifest missing signature block".into()))?;
        match sig.alg.as_str() {
            "sha256-digest" => {
                if verifier.is_some() {
                    return Err(CatalogError::Signature(
                        "v2 manifest signature algorithm downgrade rejected: verifier requires ed25519"
                            .into(),
                    ));
                }
                if !is_hex_lower(&sig.value_hex, 64) {
                    return Err(CatalogError::Signature(
                        "v2 sha256-digest signature must be 64 lowercase hex chars".into(),
                    ));
                }
                let digest = self.canonical_digest();
                if sig.value_hex != digest {
                    return Err(CatalogError::Signature(format!(
                        "v2 manifest digest mismatch: expected {}, computed {}",
                        sig.value_hex, digest
                    )));
                }
                Ok(())
            }
            "ed25519" => {
                if !is_hex_lower(&sig.value_hex, 128) {
                    return Err(CatalogError::Signature(
                        "v2 ed25519 signature must be 128 lowercase hex chars".into(),
                    ));
                }
                let v = verifier.ok_or_else(|| CatalogError::Signature("ed25519 v2 manifest requires a verifier".into()))?;
                if !v.verify(&sig.key_id, self.canonical_payload().as_bytes(), &sig.value_hex) {
                    return Err(CatalogError::Signature("v2 manifest ed25519 signature invalid".into()));
                }
                Ok(())
            }
            other => Err(CatalogError::Signature(format!("unsupported alg '{other}'"))),
        }
    }

    /// Find a shard reference by id.
    pub fn shard(&self, shard_id: u16) -> Option<&ShardRef> {
        self.details_shards.iter().find(|s| s.shard == shard_id)
    }

    /// Serialize the manifest to compact JSON (used by tests/tools).
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"schema\":");
        json::write_json_string(&self.schema, &mut out);
        let _ = write!(out, ",\"revision\":{},\"generated_at\":", self.revision);
        json::write_json_string(&self.generated_at, &mut out);
        let _ = write!(
            out,
            ",\"entry_count\":{},\"index_lz4_sha256\":",
            self.entry_count
        );
        json::write_json_string(&self.index_lz4_sha256, &mut out);
        let _ = write!(out, ",\"index_lz4_bytes\":{},\"index_raw_bytes\":{},\"details_shards\":[", self.index_lz4_bytes, self.index_raw_bytes);
        let mut shards = self.details_shards.clone();
        shards.sort_by_key(|s| s.shard);
        for (i, s) in shards.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"shard\":{},\"file\":", s.shard);
            json::write_json_string(&s.file, &mut out);
            out.push_str(",\"sha256\":");
            json::write_json_string(&s.sha256, &mut out);
            let _ = write!(out, ",\"lz4_bytes\":{},\"raw_bytes\":{},\"entry_count\":{}}}", s.lz4_bytes, s.raw_bytes, s.entry_count);
        }
        out.push(']');
        if let Some(sig) = &self.signature {
            out.push_str(",\"signature\":{\"alg\":");
            json::write_json_string(&sig.alg, &mut out);
            out.push_str(",\"key_id\":");
            json::write_json_string(&sig.key_id, &mut out);
            out.push_str(",\"value_hex\":");
            json::write_json_string(&sig.value_hex, &mut out);
            out.push('}');
        }
        out.push('}');
        out
    }
}

/// Decompress, verify, and parse `index.lz4` against a validated manifest.
pub fn decode_index(manifest: &V2Manifest, compressed: &[u8]) -> Result<V2Index, CatalogError> {
    if compressed.len() as u64 > MAX_INDEX_LZ4_BYTES_CAP {
        return Err(CatalogError::SizeCap { cap: MAX_INDEX_LZ4_BYTES_CAP, got: compressed.len() as u64 });
    }
    if compressed.len() as u64 != manifest.index_lz4_bytes {
        return Err(CatalogError::Invalid(format!(
            "index.lz4 is {} bytes, manifest declares {}",
            compressed.len(),
            manifest.index_lz4_bytes
        )));
    }
    let actual = sha256_hex(compressed);
    if actual != manifest.index_lz4_sha256 {
        return Err(CatalogError::HashMismatch { expected: manifest.index_lz4_sha256.clone(), actual });
    }
    let raw = decompress_lz4(compressed, manifest.index_raw_bytes as usize, MAX_INDEX_RAW_BYTES)?;
    let index = parse_index_raw(&raw, manifest.entry_count)?;
    if index.shard_count() != manifest.details_shards.len() {
        return Err(CatalogError::Invalid(format!(
            "index shard_count {} != manifest shards {}",
            index.shard_count(),
            manifest.details_shards.len()
        )));
    }
    for e in index.iter() {
        let shard = &manifest.details_shards[e.shard_id as usize];
        if shard.shard != e.shard_id {
            return Err(CatalogError::Invalid(format!("entry {}: shard ids not positional", e.id)));
        }
        if e.detail_index as u32 >= shard.entry_count {
            return Err(CatalogError::Invalid(format!(
                "entry {}: detail_index {} >= shard {} entry_count {}",
                e.id, e.detail_index, shard.shard, shard.entry_count
            )));
        }
    }
    Ok(index)
}

/// Decompress, verify, and parse one details shard against its manifest reference.
pub fn decode_details(shard: &ShardRef, compressed: &[u8]) -> Result<V2Details, CatalogError> {
    if compressed.len() as u64 > MAX_DETAILS_LZ4_BYTES {
        return Err(CatalogError::SizeCap { cap: MAX_DETAILS_LZ4_BYTES, got: compressed.len() as u64 });
    }
    if compressed.len() as u64 != shard.lz4_bytes {
        return Err(CatalogError::Invalid(format!(
            "shard {} is {} bytes, manifest declares {}",
            shard.shard,
            compressed.len(),
            shard.lz4_bytes
        )));
    }
    let actual = sha256_hex(compressed);
    if actual != shard.sha256 {
        return Err(CatalogError::HashMismatch { expected: shard.sha256.clone(), actual });
    }
    let raw = decompress_lz4(compressed, shard.raw_bytes as usize, MAX_DETAILS_RAW_BYTES)?;
    parse_details_raw(&raw, shard)
}

/// Bucket key for a revision-pinned compressed index.
pub fn index_bucket_key(revision: u64) -> String {
    format!("v2/index-{revision}.lz4")
}

/// Bucket key for a lazily cached details shard (content-addressed by SHA-256 prefix).
pub fn shard_bucket_key(shard: &ShardRef) -> String {
    let prefix = shard.sha256.get(..16).unwrap_or(&shard.sha256);
    format!("v2/shard-{}-{prefix}", shard.shard)
}

/// A verified v2 manifest + decoded index loaded from cache.
#[derive(Debug, Clone)]
pub struct V2Loaded {
    /// Active manifest.
    pub manifest: V2Manifest,
    /// Decoded compact index.
    pub index: V2Index,
}

/// Result of loading the two-tier catalog: last-known-good v2 or built-in v1 fallback.
#[derive(Debug, Clone)]
pub enum CatalogTier {
    /// Verified v2 catalog from the manifest bucket.
    V2(V2Loaded),
    /// Built-in offline v1 catalog (fallback).
    V1(Index),
}

/// Validate and atomically install a manifest + index pair into the manifest bucket under one
/// bucket lock. The rollback revision guard, writes, and stale index pruning execute atomically.
pub fn install_v2(
    bucket: &mut ManifestBucket,
    manifest_bytes: &[u8],
    index_lz4: &[u8],
    now: u64,
) -> Result<V2Loaded, CatalogError> {
    let manifest = V2Manifest::parse(manifest_bytes)?;
    manifest.verify(None)?;
    let index = decode_index(&manifest, index_lz4)?;
    let new_index_key = index_bucket_key(manifest.revision);
    bucket.install_v2_atomic(
        &crate::cache::buckets::V2InstallRequest {
            manifest_key: MANIFEST_BUCKET_KEY,
            prev_manifest_key: PREV_MANIFEST_BUCKET_KEY,
            new_index_key: &new_index_key,
            new_revision: manifest.revision,
            manifest_bytes,
            index_lz4,
            now,
        },
        |b| V2Manifest::parse(b).ok().map(|m| m.revision),
        index_bucket_key,
    )?;
    Ok(V2Loaded { manifest, index })
}

fn load_one(bucket: &mut ManifestBucket, manifest_key: &str, now: u64) -> Option<V2Loaded> {
    let manifest_bytes = bucket.get(manifest_key, now).ok()??;
    let manifest = V2Manifest::parse(&manifest_bytes).ok()?;
    manifest.verify(None).ok()?;
    let index_bytes = bucket.get(&index_bucket_key(manifest.revision), now).ok()??;
    let index = decode_index(&manifest, &index_bytes).ok()?;
    Some(V2Loaded { manifest, index })
}

/// Load the installed v2 catalog, falling back to the previous manifest backup on corruption.
/// Returns `None` when no valid v2 install exists (caller falls back to built-in v1).
pub fn load_installed_v2(bucket: &mut ManifestBucket, now: u64) -> Option<V2Loaded> {
    if let Some(loaded) = load_one(bucket, MANIFEST_BUCKET_KEY, now) {
        return Some(loaded);
    }
    load_one(bucket, PREV_MANIFEST_BUCKET_KEY, now)
}

/// Load v2 or fall back to the built-in offline v1 catalog.
pub fn load_v2_or_v1(bucket: &mut ManifestBucket, now: u64, offline_v1: &Index) -> CatalogTier {
    match load_installed_v2(bucket, now) {
        Some(loaded) => CatalogTier::V2(loaded),
        None => CatalogTier::V1(offline_v1.clone()),
    }
}

/// Candidate v2 manifest endpoints.
#[derive(Debug, Clone)]
pub struct V2Endpoints {
    /// Optional Cloudflare R2 manifest URL (configured at build time).
    pub r2: Option<String>,
    /// GitHub raw fallback manifest URL.
    pub github_raw: String,
}

impl Default for V2Endpoints {
    fn default() -> Self {
        Self {
            r2: option_env!("RASTRA_CATALOG_V2_R2_URL").map(str::to_string),
            github_raw: GITHUB_RAW_V2_MANIFEST_URL.to_string(),
        }
    }
}

/// Outcome of [`update_v2`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// A newer manifest + index was verified and installed atomically.
    Updated {
        /// New revision.
        revision: u64,
        /// Entry count.
        entry_count: u32,
        /// Endpoint that served the update.
        source: String,
    },
    /// Remote revision equals the installed revision; nothing changed.
    UpToDate {
        /// Installed revision.
        revision: u64,
    },
}

/// Derive the base URL (manifest directory) from a manifest URL.
pub fn base_url_of(manifest_url: &str) -> Option<String> {
    if !crate::url::validate_pack_tap_url(manifest_url) {
        return None;
    }
    let (base, _) = manifest_url.rsplit_once('/')?;
    Some(base.to_string())
}

fn sanitize_v2_fetch_error(err: CatalogError) -> CatalogError {
    match err {
        CatalogError::Fetch(msg) => CatalogError::Fetch(crate::url::redact_urls_in_text(&msg)),
        CatalogError::Url(msg) => CatalogError::Url(crate::url::redact_urls_in_text(&msg)),
        other => other,
    }
}

fn validate_final_url(expected_url: &str, final_url: &str) -> Result<(), CatalogError> {
    if final_url.is_empty() {
        return Err(CatalogError::Url(format!(
            "v2 response missing final URL for {}",
            crate::url::redact_url_for_log(expected_url)
        )));
    }
    let Some((expected_host, _)) = crate::url::parse_https(expected_url) else {
        return Err(CatalogError::Url(format!(
            "invalid v2 request URL: {}",
            crate::url::redact_url_for_log(expected_url)
        )));
    };
    if !crate::url::validate_pack_tap_url(final_url) {
        return Err(CatalogError::Url(format!(
            "v2 final URL rejected: {}",
            crate::url::redact_url_for_log(final_url)
        )));
    }
    let Some((final_host, _)) = crate::url::parse_https(final_url) else {
        return Err(CatalogError::Url(format!(
            "v2 final URL not HTTPS: {}",
            crate::url::redact_url_for_log(final_url)
        )));
    };
    if final_host != expected_host {
        return Err(CatalogError::Url(format!(
            "v2 redirect host mismatch: expected '{expected_host}', got '{final_host}'"
        )));
    }
    Ok(())
}

/// Fetch a manifest + index from the first healthy endpoint, verify, and install atomically.
/// Rollback guard: a manifest older than the installed revision is rejected. Any failure leaves
/// the previous install untouched.
pub fn update_v2(
    bucket: &mut ManifestBucket,
    fetcher: &mut dyn HttpFetcher,
    endpoints: &V2Endpoints,
    now: u64,
) -> Result<UpdateOutcome, CatalogError> {
    let current_rev = load_installed_v2(bucket, now).map(|l| l.manifest.revision).unwrap_or(0);
    let mut candidates: Vec<&str> = Vec::new();
    if let Some(r2) = endpoints.r2.as_deref() {
        candidates.push(r2);
    }
    candidates.push(endpoints.github_raw.as_str());
    let mut last_err: Option<CatalogError> = None;
    for url in candidates {
        let Some(base) = base_url_of(url) else {
            last_err = Some(CatalogError::Url(format!(
                "v2 manifest endpoint rejected: {}",
                crate::url::redact_url_for_log(url)
            )));
            continue;
        };
        let req = FetchRequest::get(url, MAX_V2_MANIFEST_BYTES);
        let manifest_resp = match fetcher.fetch(&req) {
            Ok(r) if r.status == 200 => r,
            Ok(r) => {
                last_err = Some(CatalogError::Fetch(format!(
                    "{}: HTTP {}",
                    crate::url::redact_url_for_log(url),
                    r.status
                )));
                continue;
            }
            Err(e) => {
                last_err = Some(sanitize_v2_fetch_error(e));
                continue;
            }
        };
        if let Err(e) = validate_final_url(url, &manifest_resp.final_url) {
            last_err = Some(e);
            continue;
        }
        let manifest = match V2Manifest::parse(&manifest_resp.body).and_then(|m| m.verify(None).map(|_| m)) {
            Ok(m) => m,
            Err(e) => {
                last_err = Some(sanitize_v2_fetch_error(e));
                continue;
            }
        };
        if manifest.revision < current_rev {
            last_err = Some(CatalogError::Signature(format!(
                "v2 manifest revision {} is older than installed revision {current_rev}",
                manifest.revision
            )));
            continue;
        }
        if manifest.revision == current_rev && current_rev > 0 {
            return Ok(UpdateOutcome::UpToDate { revision: current_rev });
        }
        let index_url = format!("{base}/index.lz4");
        let index_req = FetchRequest::get(&index_url, MAX_INDEX_LZ4_BYTES_CAP);
        let index_resp = match fetcher.fetch(&index_req) {
            Ok(r) if r.status == 200 => r,
            Ok(r) => {
                last_err = Some(CatalogError::Fetch(format!(
                    "{}: HTTP {}",
                    crate::url::redact_url_for_log(&index_url),
                    r.status
                )));
                continue;
            }
            Err(e) => {
                last_err = Some(sanitize_v2_fetch_error(e));
                continue;
            }
        };
        if let Err(e) = validate_final_url(&index_url, &index_resp.final_url) {
            last_err = Some(e);
            continue;
        }
        match install_v2(bucket, &manifest_resp.body, &index_resp.body, now) {
            Ok(_) => {
                return Ok(UpdateOutcome::Updated {
                    revision: manifest.revision,
                    entry_count: manifest.entry_count,
                    source: crate::url::redact_url_for_log(url),
                });
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| CatalogError::NotFound("no v2 manifest endpoint succeeded".into())))
}

/// Lazily load one details shard from cache, or fetch + verify + cache it from `base_url`.
pub fn load_details_lazy(
    bucket: &mut ManifestBucket,
    fetcher: &mut dyn HttpFetcher,
    manifest: &V2Manifest,
    shard_id: u16,
    base_url: &str,
    now: u64,
) -> Result<V2Details, CatalogError> {
    let shard = manifest
        .shard(shard_id)
        .ok_or_else(|| CatalogError::NotFound(format!("details shard {shard_id}")))?;
    let key = shard_bucket_key(shard);
    if let Some(cached) = bucket.get(&key, now)? {
        match decode_details(shard, &cached) {
            Ok(d) => return Ok(d),
            Err(_) => {
                bucket.remove(&key)?;
            }
        }
    }
    if !crate::url::validate_pack_tap_url(base_url) {
        return Err(CatalogError::Url(format!(
            "details base URL rejected: {}",
            crate::url::redact_url_for_log(base_url)
        )));
    }
    let url = format!("{}/{}", base_url.trim_end_matches('/'), shard.file);
    let req = FetchRequest::get(&url, MAX_DETAILS_LZ4_BYTES);
    let resp = fetcher.fetch(&req).map_err(sanitize_v2_fetch_error)?;
    if resp.status != 200 {
        return Err(CatalogError::Fetch(format!(
            "{}: HTTP {}",
            crate::url::redact_url_for_log(&url),
            resp.status
        )));
    }
    validate_final_url(&url, &resp.final_url)?;
    let details = decode_details(shard, &resp.body)?;
    bucket.put(&key, &resp.body, now)?;
    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_index() -> V2Index {
        let tags = vec!["space".to_string(), "nebula".to_string()];
        let licenses = vec!["CC0-1.0".to_string(), "US-PD".to_string()];
        let sources = vec!["NASA".to_string(), "The Met Open Access".to_string()];
        let entries = vec![
            V2Entry {
                id: "a-1".into(),
                title: "Nebula One".into(),
                width: 3840,
                height: 2160,
                luma_u16: 30000,
                detail_index: 0,
                shard_id: 0,
                tag_ids: [0, 1, 0, 0],
                tag_count: 2,
                color: [10, 20, 30],
                aspect: Aspect::Ratio16x9,
                source_code: 0,
                license_code: 1,
            },
            V2Entry {
                id: "b-2".into(),
                title: "Museum Two".into(),
                width: 2560,
                height: 1600,
                luma_u16: 40000,
                detail_index: 1,
                shard_id: 0,
                tag_ids: [0, 0, 0, 0],
                tag_count: 0,
                color: [200, 100, 50],
                aspect: Aspect::Ratio16x10,
                source_code: 1,
                license_code: 0,
            },
        ];
        V2Index::new(1, tags, licenses, sources, entries)
    }

    fn sample_details() -> V2Details {
        V2Details {
            shard_id: 0,
            entries: vec![
                DetailsEntry {
                    master_url: "https://images-assets.nasa.gov/image/x/x~large.jpg".into(),
                    thumb_url: "https://images-assets.nasa.gov/image/x/x~thumb.jpg".into(),
                    attribution: "NASA".into(),
                    license_url: "https://www.nasa.gov/nasa-brand-center/images-and-media/".into(),
                    sha256: "a".repeat(64),
                    dhash64: 0x0123_4567_89ab_cdef,
                    default_fx: "ascii".into(),
                },
                DetailsEntry {
                    master_url: "https://images.metmuseum.org/CRDImages/ep/original/DP-1.jpg".into(),
                    thumb_url: "https://images.metmuseum.org/CRDImages/ep/web-large/DP-1.jpg".into(),
                    attribution: "The Met (CC0)".into(),
                    license_url: "https://creativecommons.org/publicdomain/zero/1.0/".into(),
                    sha256: "b".repeat(64),
                    dhash64: 0xfedc_ba98_7654_3210,
                    default_fx: "halftone".into(),
                },
            ],
        }
    }

    fn sample_manifest(index_lz4: &[u8], index_raw: &[u8], details_lz4: &[u8], details_raw: &[u8]) -> V2Manifest {
        let mut m = V2Manifest {
            schema: V2_SCHEMA.into(),
            revision: 2,
            generated_at: "2026-12-26T00:00:00Z".into(),
            entry_count: 2,
            index_lz4_sha256: sha256_hex(index_lz4),
            index_lz4_bytes: index_lz4.len() as u64,
            index_raw_bytes: index_raw.len() as u64,
            details_shards: vec![ShardRef {
                shard: 0,
                file: "details-00.lz4".into(),
                sha256: sha256_hex(details_lz4),
                lz4_bytes: details_lz4.len() as u64,
                raw_bytes: details_raw.len() as u64,
                entry_count: 2,
            }],
            signature: None,
        };
        let digest = m.canonical_digest();
        m.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v2".into(), value_hex: digest });
        m
    }

    fn sample_bundle() -> (V2Manifest, Vec<u8>, Vec<u8>) {
        let index = sample_index();
        let index_raw = encode_index_raw(&index);
        let index_lz4 = compress_lz4(&index_raw);
        let details = sample_details();
        let details_raw = encode_details_raw(&details).unwrap();
        let details_lz4 = compress_lz4(&details_raw);
        let manifest = sample_manifest(&index_lz4, &index_raw, &details_lz4, &details_raw);
        (manifest, index_lz4, details_lz4)
    }

    #[test]
    fn aspect_and_resolution_buckets_match_adr() {
        assert_eq!(Aspect::from_dimensions(1920, 1080), Aspect::Ratio16x9);
        assert_eq!(Aspect::from_dimensions(2560, 1440), Aspect::Ratio16x9);
        assert_eq!(Aspect::from_dimensions(3840, 2160), Aspect::Ratio16x9);
        assert_eq!(Aspect::from_dimensions(2560, 1600), Aspect::Ratio16x10);
        assert_eq!(Aspect::from_dimensions(1920, 1200), Aspect::Ratio16x10);
        assert_eq!(Aspect::from_dimensions(2560, 1080), Aspect::Ratio21x9);
        assert_eq!(Aspect::from_dimensions(3440, 1440), Aspect::Ratio21x9);
        assert_eq!(Aspect::from_dimensions(1920, 1280), Aspect::Other);
        assert_eq!(Aspect::from_dimensions(3000, 2000), Aspect::Other);
        // ±1% inclusive edge: 16/9 * 0.99 = 1.760 exactly; 1759x1000 = 1.759 -> outside.
        assert_eq!(Aspect::from_dimensions(1759, 1000), Aspect::Other);
        assert_eq!(Aspect::from_dimensions(1760, 1000), Aspect::Ratio16x9);
        assert_eq!(ResolutionTier::classify(1920, 1080), Some(ResolutionTier::R1080p));
        assert_eq!(ResolutionTier::classify(2560, 1440), Some(ResolutionTier::R2k));
        assert_eq!(ResolutionTier::classify(2560, 1600), Some(ResolutionTier::R2k));
        assert_eq!(ResolutionTier::classify(3440, 1440), Some(ResolutionTier::R2k));
        assert_eq!(ResolutionTier::classify(3840, 2160), Some(ResolutionTier::R4k));
        assert_eq!(ResolutionTier::classify(1919, 1080), None);
        assert!(ResolutionTier::R1080p.matches(3840, 2160));
        assert!(!ResolutionTier::R4k.matches(2560, 1440));
    }

    #[test]
    fn index_and_details_roundtrip_and_verify() {
        let (manifest, index_lz4, details_lz4) = sample_bundle();
        let manifest_bytes = manifest.to_json().into_bytes();
        let parsed = V2Manifest::parse(&manifest_bytes).unwrap();
        assert_eq!(parsed, manifest);
        parsed.verify(None).unwrap();
        let index = decode_index(&parsed, &index_lz4).unwrap();
        assert_eq!(index, sample_index());
        assert_eq!(index.find_by_id("b-2").unwrap().title, "Museum Two");
        assert_eq!(index.license_of(&index.entries()[0]), Some("US-PD"));
        assert_eq!(index.source_of(&index.entries()[1]), Some("The Met Open Access"));
        assert_eq!(index.tag_names(&index.entries()[0]), vec!["space", "nebula"]);
        assert_eq!(index.entries()[0].resolution(), Some(ResolutionTier::R4k));
        let details = decode_details(&parsed.details_shards[0], &details_lz4).unwrap();
        assert_eq!(details, sample_details());
    }

    #[test]
    fn manifest_rejects_tampering_and_oversize() {
        let (mut manifest, _index_lz4, _) = sample_bundle();
        manifest.entry_count = 10_001;
        assert!(V2Manifest::parse(manifest.to_json().as_bytes()).is_err());
        let (mut manifest, index_lz4_ok, _) = sample_bundle();
        manifest.revision = 3;
        assert!(matches!(manifest.verify(None), Err(CatalogError::Signature(_))));
        let (manifest, _, _) = sample_bundle();
        let mut tampered = index_lz4_ok.clone();
        tampered[0] ^= 0xff;
        assert!(matches!(decode_index(&manifest, &tampered), Err(CatalogError::HashMismatch { .. })));
        // Wrong declared raw length must not panic.
        let (mut bad, index_lz4, _) = sample_bundle();
        bad.index_raw_bytes = 64;
        bad.signature = None;
        let digest = bad.canonical_digest();
        bad.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v2".into(), value_hex: digest });
        assert!(decode_index(&bad, &index_lz4).is_err());
    }

    #[test]
    fn codec_rejects_malformed_and_policy_violations() {
        let raw = encode_index_raw(&sample_index());
        assert!(parse_index_raw(&raw[..raw.len() - 1], 2).is_err());
        let mut bad = raw.clone();
        // Corrupt first entry aspect code to Other (mismatch with 16:9 dims).
        let entries_off = INDEX_HEADER_SIZE + 3 * 6;
        bad[entries_off + 37] = 3;
        assert!(parse_index_raw(&bad, 2).is_err());
        let details_raw = encode_details_raw(&sample_details()).unwrap();
        let shard = ShardRef {
            shard: 0,
            file: "details-00.lz4".into(),
            sha256: "0".repeat(64),
            lz4_bytes: 1,
            raw_bytes: 1,
            entry_count: 2,
        };
        let mut evil = sample_details();
        evil.entries[0].master_url = "https://evil.example/x.jpg".into();
        let evil_raw = encode_details_raw(&evil).unwrap();
        assert!(matches!(parse_details_raw(&evil_raw, &shard), Err(CatalogError::Url(_))));
        assert!(parse_details_raw(&details_raw[..details_raw.len() - 2], &shard).is_err());
    }

    struct MockFetcher {
        responses: Vec<(String, u16, Vec<u8>)>,
        requests: Vec<String>,
    }
    impl HttpFetcher for MockFetcher {
        fn fetch(&mut self, req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
            self.requests.push(req.url.clone());
            let idx = self
                .responses
                .iter()
                .position(|(u, _, _)| *u == req.url)
                .ok_or_else(|| CatalogError::Fetch(format!("no mock for {}", req.url)))?;
            let (_, status, body) = self.responses.remove(idx);
            Ok(crate::fetcher::FetchResponse { status, body, final_url: req.url.clone() })
        }
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bp-catalog-v2-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn atomic_update_rollback_and_fallback() {
        let root = temp_root("update");
        let mut bucket = ManifestBucket::open(&root).unwrap();
        let (manifest, index_lz4, _) = sample_bundle();
        let manifest_bytes = manifest.to_json().into_bytes();
        let base = "https://catalog.example.org/v2";
        let mut fetcher = MockFetcher {
            responses: vec![
                (format!("{base}/manifest.json"), 200, manifest_bytes.clone()),
                (format!("{base}/index.lz4"), 200, index_lz4.clone()),
            ],
            requests: Vec::new(),
        };
        let endpoints = V2Endpoints { r2: Some(format!("{base}/manifest.json")), github_raw: GITHUB_RAW_V2_MANIFEST_URL.into() };
        let out = update_v2(&mut bucket, &mut fetcher, &endpoints, 100).unwrap();
        assert_eq!(out, UpdateOutcome::Updated { revision: 2, entry_count: 2, source: format!("{base}/manifest.json") });
        let loaded = load_installed_v2(&mut bucket, 110).unwrap();
        assert_eq!(loaded.manifest.revision, 2);
        assert_eq!(loaded.index.len(), 2);

        // Same revision -> UpToDate without touching the install.
        let mut fetcher_same = MockFetcher {
            responses: vec![(format!("{base}/manifest.json"), 200, manifest_bytes.clone())],
            requests: Vec::new(),
        };
        assert_eq!(update_v2(&mut bucket, &mut fetcher_same, &endpoints, 120).unwrap(), UpdateOutcome::UpToDate { revision: 2 });

        // Older revision -> rejected (rollback guard), previous install untouched.
        let (mut old, _old_idx, _) = sample_bundle();
        old.revision = 1;
        old.signature = None;
        let d = old.canonical_digest();
        old.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v2".into(), value_hex: d });
        let old_bytes = old.to_json().into_bytes();
        let mut fetcher_old = MockFetcher {
            responses: vec![
                (format!("{base}/manifest.json"), 200, old_bytes),
                (GITHUB_RAW_V2_MANIFEST_URL.into(), 200, b"{\"bad\":true}".to_vec()),
            ],
            requests: Vec::new(),
        };
        assert!(update_v2(&mut bucket, &mut fetcher_old, &endpoints, 130).is_err());
        assert_eq!(load_installed_v2(&mut bucket, 140).unwrap().manifest.revision, 2);

        // Corrupted active manifest falls back to previous backup / v1.
        let offline = crate::index::builtin_index().unwrap();
        bucket.remove(MANIFEST_BUCKET_KEY).unwrap();
        // No backup written for first install -> falls back to v1.
        match load_v2_or_v1(&mut bucket, 150, &offline) {
            CatalogTier::V1(idx) => assert_eq!(idx.entries.len(), offline.entries.len()),
            CatalogTier::V2(_) => panic!("expected v1 fallback"),
        }
        // Details lazy load: fetch, verify, cache, then serve from cache.
        let (manifest, _, details_lz4) = sample_bundle();
        let mut fetcher_d = MockFetcher {
            responses: vec![(format!("{base}/details-00.lz4"), 200, details_lz4.clone())],
            requests: Vec::new(),
        };
        let d1 = load_details_lazy(&mut bucket, &mut fetcher_d, &manifest, 0, base, 200).unwrap();
        assert_eq!(d1.entries.len(), 2);
        let d2 = load_details_lazy(&mut bucket, &mut fetcher_d, &manifest, 0, base, 210).unwrap();
        assert_eq!(d1, d2);
        assert_eq!(fetcher_d.requests.len(), 1, "second load must hit the bucket cache");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_ed25519_requires_verifier() {
        let (mut m, _, _) = sample_bundle();
        m.signature = Some(Signature { alg: "ed25519".into(), key_id: "test".into(), value_hex: "a".repeat(128) });
        assert!(matches!(m.verify(None), Err(CatalogError::Signature(_))));
        struct Reject;
        impl SignatureVerifier for Reject {
            fn verify(&self, _k: &str, _m: &[u8], _s: &str) -> bool {
                false
            }
        }
        assert!(m.verify(Some(&Reject)).is_err());
    }

    #[test]
    fn manifest_rejects_sha256_downgrade_and_alg_bound_hex_length() {
        struct Reject;
        impl SignatureVerifier for Reject {
            fn verify(&self, _k: &str, _m: &[u8], _s: &str) -> bool {
                false
            }
        }
        let (m, _, _) = sample_bundle();
        assert_eq!(m.signature.as_ref().unwrap().alg, "sha256-digest");
        assert!(m.verify(None).is_ok());
        assert!(matches!(m.verify(Some(&Reject)), Err(CatalogError::Signature(_))));

        // ed25519 with 64-hex value must fail parse.
        let mut ed_short = m.clone();
        ed_short.signature = Some(Signature {
            alg: "ed25519".into(),
            key_id: "test".into(),
            value_hex: "a".repeat(64),
        });
        assert!(matches!(
            V2Manifest::parse(ed_short.to_json().as_bytes()),
            Err(CatalogError::Signature(_))
        ));

        // sha256-digest with 128-hex value must fail parse.
        let mut digest_long = m.clone();
        digest_long.signature = Some(Signature {
            alg: "sha256-digest".into(),
            key_id: "test".into(),
            value_hex: "a".repeat(128),
        });
        assert!(matches!(
            V2Manifest::parse(digest_long.to_json().as_bytes()),
            Err(CatalogError::Signature(_))
        ));
    }

    #[test]
    fn rejects_redirected_or_untrusted_final_url() {
        struct RedirectFetcher {
            body: Vec<u8>,
            final_url: String,
        }
        impl HttpFetcher for RedirectFetcher {
            fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Ok(crate::fetcher::FetchResponse {
                    status: 200,
                    body: self.body.clone(),
                    final_url: self.final_url.clone(),
                })
            }
        }
        let root = temp_root("final-url");
        let mut bucket = ManifestBucket::open(&root).unwrap();
        let (manifest, _, details_lz4) = sample_bundle();
        let base = "https://catalog.example.org/v2";
        let mut bad_details = RedirectFetcher {
            body: details_lz4,
            final_url: "https://evil.example.net/details-00.lz4".into(),
        };
        assert!(matches!(
            load_details_lazy(&mut bucket, &mut bad_details, &manifest, 0, base, 100),
            Err(CatalogError::Url(_))
        ));
        let mut bad_manifest = RedirectFetcher {
            body: manifest.to_json().into_bytes(),
            final_url: "http://127.0.0.1/manifest.json".into(),
        };
        let endpoints = V2Endpoints {
            r2: Some(format!("{base}/manifest.json")),
            github_raw: GITHUB_RAW_V2_MANIFEST_URL.into(),
        };
        assert!(matches!(
            update_v2(&mut bucket, &mut bad_manifest, &endpoints, 100),
            Err(CatalogError::Url(_))
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn builtin_v2_pack_verifies_and_decodes_all_shards() {
        let manifest = V2Manifest::parse(builtin_v2_manifest_bytes()).expect("builtin v2 manifest");
        manifest.verify(None).expect("builtin v2 manifest digest");
        assert!(manifest.revision >= 2);
        let index = decode_index(&manifest, builtin_v2_index_bytes()).expect("builtin v2 index");
        assert_eq!(index.len(), manifest.entry_count as usize);
        let mut total_details = 0usize;
        for shard in &manifest.details_shards {
            let bytes = builtin_v2_shard_bytes(shard.shard)
                .unwrap_or_else(|| panic!("missing builtin v2 shard {}", shard.shard));
            let decoded = decode_details(shard, bytes).expect("builtin v2 shard decode");
            assert_eq!(decoded.entries.len(), shard.entry_count as usize);
            total_details += decoded.entries.len();
        }
        assert_eq!(total_details, manifest.entry_count as usize);
    }

    #[test]
    fn v2_errors_redact_signed_endpoint_tokens() {
        let root = temp_root("v2-redact");
        let mut bucket = ManifestBucket::open(&root).unwrap();
        let mut fetcher = MockFetcher {
            responses: vec![(
                "https://r2.example.org/v2/manifest.json?token=R2_TOP_SECRET".into(),
                403,
                Vec::new(),
            )],
            requests: Vec::new(),
        };
        let endpoints = V2Endpoints {
            r2: Some("https://r2.example.org/v2/manifest.json?token=R2_TOP_SECRET".into()),
            github_raw: "http://invalid-host.example/manifest.json?key=GH_SECRET".into(),
        };
        let err = update_v2(&mut bucket, &mut fetcher, &endpoints, 100)
            .unwrap_err()
            .to_string();
        assert!(!err.contains("R2_TOP_SECRET"), "leaked R2 token: {err}");
        assert!(!err.contains("GH_SECRET"), "leaked GH key: {err}");
        drop(bucket);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_v2_fails_closed_when_installed_manifest_blob_is_corrupt() {
        let root = temp_root("v2-corrupt-guard");
        let mut bucket = ManifestBucket::open(&root).unwrap();
        let (manifest, index_lz4, _) = sample_bundle();
        let manifest_bytes = manifest.to_json().into_bytes();
        install_v2(&mut bucket, &manifest_bytes, &index_lz4, 100).unwrap();

        // Tamper with the installed manifest blob on disk without removing it from meta.json.
        let m_hash = sha256_hex(MANIFEST_BUCKET_KEY.as_bytes());
        std::fs::write(root.join("buckets/manifest/files").join(&m_hash), b"corrupt!").unwrap();

        // Attempting to install rev 1 (downgrade) or even rev 2 must fail closed rather than
        // silently skipping the monotonic rollback guard.
        let mut older = manifest.clone();
        older.revision = 1;
        older.signature = None;
        let d = older.canonical_digest();
        older.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v2".into(), value_hex: d });
        let err = install_v2(&mut bucket, older.to_json().as_bytes(), &index_lz4, 200).unwrap_err();
        assert!(matches!(err, CatalogError::Invalid(_)), "expected fail-closed Invalid, got {err:?}");
        drop(bucket);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn install_v2_preserves_prior_manifest_when_meta_commit_fails_on_windows() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = temp_root("v2-atomic-fail");
        let mut bucket = ManifestBucket::open(&root).unwrap();
        let (rev2, index_lz4, _) = sample_bundle();
        let rev2_bytes = rev2.to_json().into_bytes();
        install_v2(&mut bucket, &rev2_bytes, &index_lz4, 100).unwrap();

        let mut rev3 = rev2.clone();
        rev3.revision = 3;
        rev3.signature = None;
        let d = rev3.canonical_digest();
        rev3.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v2".into(), value_hex: d });
        let rev3_bytes = rev3.to_json().into_bytes();

        // Hold an exclusive handle on meta.json so Stage 1 commit fails.
        let meta_path = root.join("buckets/manifest/meta.json");
        let excl = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&meta_path)
            .unwrap();
        let err = install_v2(&mut bucket, &rev3_bytes, &index_lz4, 200).unwrap_err();
        assert!(matches!(err, CatalogError::Io(_)), "expected Io on locked meta.json, got {err:?}");
        drop(excl);

        // Installed rev 2 must remain completely intact and loadable after the failed upgrade.
        let loaded = load_installed_v2(&mut bucket, 300).expect("rev 2 must survive failed upgrade");
        assert_eq!(loaded.manifest.revision, 2);
        drop(bucket);
        let _ = std::fs::remove_dir_all(&root);
    }
}
