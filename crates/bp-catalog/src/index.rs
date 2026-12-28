//! `catalog/v1/index.json` schema, strict validation, canonical digest signature, and manifest loader.

use std::fmt::Write as _;

use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::json::{self, Value};
use crate::license::{is_license_allowed, is_tos_excluded_source, license_rejection_reason};
use crate::sha256::{is_hex_lower, is_valid_base64, sha256_hex};
use crate::url::{is_catalog_asset_url, is_catalog_url};

#[path = "index_v2.rs"]
pub mod index_v2;

/// Schema identifier for the v1 catalog index.
pub const INDEX_SCHEMA: &str = "rastra.catalog.v1";
/// Five aesthetic collections.
pub const COLLECTIONS: [&str; 5] = [
    "Swiss Concrete",
    "Alpine Mist",
    "Orbital 8K",
    "Kinetic Silk",
    "Museum CC0",
];
/// Allowed `default_fx` pass names.
pub const DEFAULT_FX: [&str; 9] = [
    "none", "ascii", "halftone", "dither", "crt", "grain", "chromatic", "bloom", "braille",
];
/// Allowed media kinds.
pub const KINDS: [&str; 3] = ["image", "video", "shader"];
/// Minimum master width for curated entries.
pub const MIN_WIDTH: u32 = 3840;
/// Minimum master height for curated entries.
pub const MIN_HEIGHT: u32 = 2160;
/// Maximum accepted master dimension.
pub const MAX_DIM: u32 = 32768;
/// Maximum `lqip_b64` payload length.
pub const MAX_LQIP_LEN: usize = 512;
/// Maximum manifest size fetched over the network.
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// Official GitHub raw fallback manifest URL.
pub const GITHUB_RAW_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/azixxxxx/rastra/main/catalog/v1/index.json";

const ENTRY_FIELDS: [&str; 16] = [
    "id",
    "title",
    "source",
    "collection",
    "kind",
    "master_url",
    "thumb_480_url",
    "lqip_b64",
    "sha256",
    "dhash64",
    "width",
    "height",
    "luma",
    "license",
    "attribution",
    "default_fx",
];

/// One curated catalog entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Stable lowercase id.
    pub id: String,
    /// Human title.
    pub title: String,
    /// Source label.
    pub source: String,
    /// Aesthetic collection.
    pub collection: String,
    /// `image`, `video`, or `shader`.
    pub kind: String,
    /// Master asset URL.
    pub master_url: String,
    /// 480px thumbnail URL.
    pub thumb_480_url: String,
    /// Base64 LQIP payload.
    pub lqip_b64: String,
    /// SHA-256 of master bytes.
    pub sha256: String,
    /// 64-bit difference hash.
    pub dhash64: String,
    /// Master width.
    pub width: u32,
    /// Master height.
    pub height: u32,
    /// Mean relative luminance 0..1.
    pub luma: f64,
    /// Whitelisted license string.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Default FX pass.
    pub default_fx: String,
}

/// Index signature block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    /// `sha256-digest` or `ed25519`.
    pub alg: String,
    /// Key identifier.
    pub key_id: String,
    /// Lowercase hex signature or digest.
    pub value_hex: String,
}

/// Parsed `catalog/v1/index.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct Index {
    /// Schema identifier.
    pub schema: String,
    /// Monotonic revision.
    pub revision: u64,
    /// ISO-8601 generation timestamp.
    pub generated_at: String,
    /// Signature block (required by [`Index::verify`]).
    pub signature: Option<Signature>,
    /// Entries sorted by id.
    pub entries: Vec<Entry>,
}

/// External signature verifier (wired by host crypto for `ed25519` manifests).
pub trait SignatureVerifier {
    /// Verify `sig_hex` over `message` for `key_id`.
    fn verify(&self, key_id: &str, message: &[u8], sig_hex: &str) -> bool;
}

/// Verification summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSummary {
    /// Entry count.
    pub entries: usize,
    /// Canonical digest hex.
    pub digest: String,
    /// Per-collection counts.
    pub collections: Vec<(String, usize)>,
}

/// Manifest source that produced a loaded index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestSource {
    /// Cloudflare R2 mirror.
    R2,
    /// GitHub raw fallback.
    GitHubRaw,
    /// Bundled offline index.
    Offline,
}

/// Manifest endpoint configuration. `r2` is optional and configured at build time.
#[derive(Debug, Clone)]
pub struct ManifestEndpoints {
    /// Optional Cloudflare R2 manifest URL.
    pub r2: Option<String>,
    /// GitHub raw fallback URL.
    pub github_raw: String,
}

impl Default for ManifestEndpoints {
    fn default() -> Self {
        Self {
            r2: option_env!("RASTRA_CATALOG_R2_URL").map(str::to_string),
            github_raw: GITHUB_RAW_MANIFEST_URL.to_string(),
        }
    }
}

fn check_text(field: &str, value: &str, max_len: usize, allow_empty: bool) -> Result<(), CatalogError> {
    if !allow_empty && value.trim().is_empty() {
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

/// Validate one entry against the built-in catalog policy.
pub fn validate_entry(entry: &Entry) -> Result<(), CatalogError> {
    check_text("id", &entry.id, 96, false)?;
    if !entry
        .id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || entry.id.starts_with('-')
        || entry.id.ends_with('-')
    {
        return Err(CatalogError::Invalid(format!("id '{}' must be lowercase [a-z0-9-]", entry.id)));
    }
    check_text("title", &entry.title, 200, false)?;
    check_text("source", &entry.source, 160, false)?;
    check_text("attribution", &entry.attribution, 512, false)?;
    if !COLLECTIONS.contains(&entry.collection.as_str()) {
        return Err(CatalogError::Invalid(format!(
            "entry {}: unknown collection '{}'",
            entry.id, entry.collection
        )));
    }
    if !KINDS.contains(&entry.kind.as_str()) {
        return Err(CatalogError::Invalid(format!("entry {}: unknown kind '{}'", entry.id, entry.kind)));
    }
    if !DEFAULT_FX.contains(&entry.default_fx.as_str()) {
        return Err(CatalogError::Invalid(format!(
            "entry {}: unknown default_fx '{}'",
            entry.id, entry.default_fx
        )));
    }
    if let Some(reason) = license_rejection_reason(&entry.license) {
        return Err(CatalogError::License(format!("entry {}: '{}' ({reason})", entry.id, entry.license)));
    }
    if !is_license_allowed(&entry.license) {
        return Err(CatalogError::License(format!("entry {}: '{}'", entry.id, entry.license)));
    }
    if is_tos_excluded_source(&entry.source)
        || is_tos_excluded_source(&entry.master_url)
        || is_tos_excluded_source(&entry.thumb_480_url)
        || is_tos_excluded_source(&entry.title)
        || is_tos_excluded_source(&entry.attribution)
    {
        return Err(CatalogError::License(format!(
            "entry {}: Pexels/Unsplash are excluded from the built-in catalog",
            entry.id
        )));
    }
    if entry.kind == "shader" {
        if !entry.master_url.starts_with("builtin://") {
            return Err(CatalogError::Url(format!("entry {}: shader must use builtin://", entry.id)));
        }
    } else if !is_catalog_asset_url(&entry.master_url) {
        return Err(CatalogError::Url(format!(
            "entry {}: master_url host is not on the catalog allowlist",
            entry.id
        )));
    }
    if !is_catalog_url(&entry.master_url) {
        return Err(CatalogError::Url(format!("entry {}: master_url rejected", entry.id)));
    }
    if !is_catalog_asset_url(&entry.thumb_480_url) {
        return Err(CatalogError::Url(format!(
            "entry {}: thumb_480_url host is not on the catalog allowlist",
            entry.id
        )));
    }
    if entry.lqip_b64.len() > MAX_LQIP_LEN || !is_valid_base64(&entry.lqip_b64) {
        return Err(CatalogError::Invalid(format!("entry {}: lqip_b64 invalid or too long", entry.id)));
    }
    if !is_hex_lower(&entry.sha256, 64) || entry.sha256.bytes().all(|b| b == b'0') {
        return Err(CatalogError::Invalid(format!("entry {}: sha256 must be 64 lowercase hex", entry.id)));
    }
    if !is_hex_lower(&entry.dhash64, 16) {
        return Err(CatalogError::Invalid(format!("entry {}: dhash64 must be 16 lowercase hex", entry.id)));
    }
    if entry.width < MIN_WIDTH || entry.height < MIN_HEIGHT {
        return Err(CatalogError::Invalid(format!(
            "entry {}: resolution {}x{} below {}x{}",
            entry.id, entry.width, entry.height, MIN_WIDTH, MIN_HEIGHT
        )));
    }
    if entry.width > MAX_DIM || entry.height > MAX_DIM {
        return Err(CatalogError::Invalid(format!("entry {}: dimension exceeds cap", entry.id)));
    }
    if !entry.luma.is_finite() || !(0.0..=1.0).contains(&entry.luma) {
        return Err(CatalogError::Invalid(format!("entry {}: luma must be 0..1", entry.id)));
    }
    Ok(())
}

fn parse_entry(v: &Value) -> Result<Entry, CatalogError> {
    let obj = v.as_object().ok_or_else(|| CatalogError::Invalid("entry must be an object".into()))?;
    if obj.len() != ENTRY_FIELDS.len() {
        return Err(CatalogError::Invalid(format!(
            "entry has {} fields, expected {}",
            obj.len(),
            ENTRY_FIELDS.len()
        )));
    }
    for (k, _) in obj {
        if !ENTRY_FIELDS.contains(&k.as_str()) {
            return Err(CatalogError::Invalid(format!("unknown entry field '{k}'")));
        }
    }
    let req_str = |key: &str| -> Result<String, CatalogError> {
        v.str_field(key)
            .map(str::to_string)
            .ok_or_else(|| CatalogError::Invalid(format!("entry missing string field '{key}'")))
    };
    let req_u32 = |key: &str| -> Result<u32, CatalogError> {
        let n = v
            .get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid(format!("entry missing integer field '{key}'")))?;
        u32::try_from(n).map_err(|_| CatalogError::Invalid(format!("{key} out of range")))
    };
    let luma = v
        .get("luma")
        .and_then(Value::as_f64)
        .ok_or_else(|| CatalogError::Invalid("entry missing number field 'luma'".into()))?;
    Ok(Entry {
        id: req_str("id")?,
        title: req_str("title")?,
        source: req_str("source")?,
        collection: req_str("collection")?,
        kind: req_str("kind")?,
        master_url: req_str("master_url")?,
        thumb_480_url: req_str("thumb_480_url")?,
        lqip_b64: req_str("lqip_b64")?,
        sha256: req_str("sha256")?,
        dhash64: req_str("dhash64")?,
        width: req_u32("width")?,
        height: req_u32("height")?,
        luma,
        license: req_str("license")?,
        attribution: req_str("attribution")?,
        default_fx: req_str("default_fx")?,
    })
}

impl Index {
    /// Parse and structurally validate an index document (signature digest is verified separately).
    pub fn parse(input: &[u8]) -> Result<Self, CatalogError> {
        let root = json::parse_with_limits(input, json::MAX_JSON_BYTES, 16)?;
        let obj = root.as_object().ok_or_else(|| CatalogError::Invalid("index must be an object".into()))?;
        let allowed = ["schema", "revision", "generated_at", "signature", "entries"];
        for (k, _) in obj {
            if !allowed.contains(&k.as_str()) {
                return Err(CatalogError::Invalid(format!("unknown index field '{k}'")));
            }
        }
        let schema = root.str_field("schema").unwrap_or("").to_string();
        if schema != INDEX_SCHEMA {
            return Err(CatalogError::Invalid(format!("unsupported schema '{schema}'")));
        }
        let revision = root
            .get("revision")
            .and_then(Value::as_u64)
            .ok_or_else(|| CatalogError::Invalid("missing revision".into()))?;
        if revision == 0 {
            return Err(CatalogError::Invalid("revision must be >= 1".into()));
        }
        let generated_at = root.str_field("generated_at").unwrap_or("").to_string();
        check_text("generated_at", &generated_at, 40, false)?;
        if !generated_at.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b':' | b'T' | b'Z' | b'.' | b'+')) {
            return Err(CatalogError::Invalid("generated_at must be ISO-8601".into()));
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
        let entries_val = root
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| CatalogError::Invalid("missing entries array".into()))?;
        if entries_val.is_empty() {
            return Err(CatalogError::Invalid("entries must not be empty".into()));
        }
        if entries_val.len() > 5000 {
            return Err(CatalogError::Invalid("too many entries".into()));
        }
        let mut entries = Vec::with_capacity(entries_val.len());
        for v in entries_val {
            let entry = parse_entry(v)?;
            validate_entry(&entry)?;
            entries.push(entry);
        }
        for pair in entries.windows(2) {
            if pair[0].id >= pair[1].id {
                return Err(CatalogError::Invalid(format!(
                    "entries must be sorted by id ascending and unique ('{}' before '{}')",
                    pair[0].id, pair[1].id
                )));
            }
        }
        Ok(Index { schema, revision, generated_at, signature, entries })
    }

    /// Canonical payload: schema/revision/timestamp header plus one compact JSON line per entry,
    /// sorted by id, joined by `\n`. Includes rollback-relevant header fields in the signature.
    pub fn canonical_payload(&self) -> String {
        let mut lines: Vec<String> = self.entries.iter().map(canonical_entry_line).collect();
        lines.sort();
        format!(
            "rastra.catalog.v1\nrevision={}\ngenerated_at={}\n{}",
            self.revision,
            self.generated_at,
            lines.join("\n")
        )
    }

    /// Canonical SHA-256 digest hex over [`Index::canonical_payload`].
    pub fn canonical_digest(&self) -> String {
        sha256_hex(self.canonical_payload().as_bytes())
    }

    /// Verify signature/digest, dedup invariants, and return a summary.
    pub fn verify(&self, verifier: Option<&dyn SignatureVerifier>) -> Result<VerifiedSummary, CatalogError> {
        for entry in &self.entries {
            validate_entry(entry)?;
        }
        let dhashes: Vec<u64> = self
            .entries
            .iter()
            .map(|e| u64::from_str_radix(&e.dhash64, 16).unwrap_or(0))
            .collect();
        for i in 0..self.entries.len() {
            let a = &self.entries[i];
            let a_bits = dhashes[i];
            for (offset, b) in self.entries[i + 1..].iter().enumerate() {
                if a.sha256 == b.sha256 {
                    return Err(CatalogError::Invalid(format!(
                        "duplicate sha256 for '{}' and '{}'",
                        a.id, b.id
                    )));
                }
                let dist = (a_bits ^ dhashes[i + 1 + offset]).count_ones();
                if dist <= 6 {
                    return Err(CatalogError::Invalid(format!(
                        "near-duplicate dHash ({} bits <= 6) for '{}' and '{}'",
                        dist, a.id, b.id
                    )));
                }
            }
        }
        let digest = self.canonical_digest();
        let sig = self
            .signature
            .as_ref()
            .ok_or_else(|| CatalogError::Signature("missing signature block".into()))?;
        match sig.alg.as_str() {
            "sha256-digest" => {
                if verifier.is_some() {
                    return Err(CatalogError::Signature(
                        "manifest signature algorithm downgrade rejected: verifier requires ed25519"
                            .into(),
                    ));
                }
                if !is_hex_lower(&sig.value_hex, 64) {
                    return Err(CatalogError::Signature(
                        "sha256-digest signature must be 64 lowercase hex chars".into(),
                    ));
                }
                if sig.value_hex != digest {
                    return Err(CatalogError::Signature(format!(
                        "digest mismatch: expected {}, computed {}",
                        sig.value_hex, digest
                    )));
                }
            }
            "ed25519" => {
                if !is_hex_lower(&sig.value_hex, 128) {
                    return Err(CatalogError::Signature(
                        "ed25519 signature must be 128 lowercase hex chars".into(),
                    ));
                }
                let v = verifier
                    .ok_or_else(|| CatalogError::Signature("ed25519 manifest requires a verifier".into()))?;
                let payload = self.canonical_payload();
                if !v.verify(&sig.key_id, payload.as_bytes(), &sig.value_hex) {
                    return Err(CatalogError::Signature("ed25519 signature invalid".into()));
                }
            }
            other => return Err(CatalogError::Signature(format!("unsupported alg '{other}'"))),
        }
        let mut collections: Vec<(String, usize)> =
            COLLECTIONS.iter().map(|c| ((*c).to_string(), 0usize)).collect();
        for e in &self.entries {
            if let Some(slot) = collections.iter_mut().find(|(c, _)| c == &e.collection) {
                slot.1 += 1;
            }
        }
        Ok(VerifiedSummary { entries: self.entries.len(), digest, collections })
    }

    /// Serialize to pretty JSON matching the published schema.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n  \"schema\": ");
        json::write_json_string(&self.schema, &mut out);
        let _ = write!(out, ",\n  \"revision\": {}", self.revision);
        out.push_str(",\n  \"generated_at\": ");
        json::write_json_string(&self.generated_at, &mut out);
        if let Some(sig) = &self.signature {
            out.push_str(",\n  \"signature\": {\"alg\": ");
            json::write_json_string(&sig.alg, &mut out);
            out.push_str(", \"key_id\": ");
            json::write_json_string(&sig.key_id, &mut out);
            out.push_str(", \"value_hex\": ");
            json::write_json_string(&sig.value_hex, &mut out);
            out.push('}');
        }
        out.push_str(",\n  \"entries\": [");
        for (i, e) in self.entries.iter().enumerate() {
            out.push_str(if i == 0 { "\n    " } else { ",\n    " });
            out.push_str(&entry_to_json(e));
        }
        out.push_str("\n  ]\n}\n");
        out
    }
}

/// Canonical compact JSON line for one entry (key order fixed).
pub fn canonical_entry_line(e: &Entry) -> String {
    let mut out = String::from("{");
    push_canonical_str(&mut out, "id", &e.id, true);
    push_canonical_str(&mut out, "title", &e.title, false);
    push_canonical_str(&mut out, "source", &e.source, false);
    push_canonical_str(&mut out, "collection", &e.collection, false);
    push_canonical_str(&mut out, "kind", &e.kind, false);
    push_canonical_str(&mut out, "master_url", &e.master_url, false);
    push_canonical_str(&mut out, "thumb_480_url", &e.thumb_480_url, false);
    push_canonical_str(&mut out, "lqip_b64", &e.lqip_b64, false);
    push_canonical_str(&mut out, "sha256", &e.sha256, false);
    push_canonical_str(&mut out, "dhash64", &e.dhash64, false);
    push_canonical_raw(&mut out, "width", &e.width.to_string());
    push_canonical_raw(&mut out, "height", &e.height.to_string());
    push_canonical_raw(&mut out, "luma", &format!("{:.4}", e.luma));
    push_canonical_str(&mut out, "license", &e.license, false);
    push_canonical_str(&mut out, "attribution", &e.attribution, false);
    push_canonical_str(&mut out, "default_fx", &e.default_fx, false);
    out.push('}');
    out
}

fn push_canonical_key(out: &mut String, name: &str, first: bool) {
    if !first {
        out.push(',');
    }
    json::write_json_string(name, out);
    out.push(':');
}

fn push_canonical_str(out: &mut String, name: &str, value: &str, first: bool) {
    push_canonical_key(out, name, first);
    json::write_json_string(value, out);
}

fn push_canonical_raw(out: &mut String, name: &str, raw: &str) {
    push_canonical_key(out, name, false);
    out.push_str(raw);
}

/// Pretty JSON object for one entry (schema order).
pub fn entry_to_json(e: &Entry) -> String {
    let mut out = String::new();
    let pairs: [(&str, Value); 16] = [
        ("id", Value::String(e.id.clone())),
        ("title", Value::String(e.title.clone())),
        ("source", Value::String(e.source.clone())),
        ("collection", Value::String(e.collection.clone())),
        ("kind", Value::String(e.kind.clone())),
        ("master_url", Value::String(e.master_url.clone())),
        ("thumb_480_url", Value::String(e.thumb_480_url.clone())),
        ("lqip_b64", Value::String(e.lqip_b64.clone())),
        ("sha256", Value::String(e.sha256.clone())),
        ("dhash64", Value::String(e.dhash64.clone())),
        ("width", Value::Number(e.width as f64)),
        ("height", Value::Number(e.height as f64)),
        ("luma", Value::Number(e.luma)),
        ("license", Value::String(e.license.clone())),
        ("attribution", Value::String(e.attribution.clone())),
        ("default_fx", Value::String(e.default_fx.clone())),
    ];
    out.push('{');
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        json::write_json_string(k, &mut out);
        out.push_str(": ");
        if *k == "luma" {
            let _ = write!(out, "{:.4}", e.luma);
        } else {
            out.push_str(&v.to_compact());
        }
    }
    out.push('}');
    out
}

/// Load the bundled offline catalog index.
pub fn builtin_index() -> Result<Index, CatalogError> {
    const BUILTIN: &str = include_str!("../../../catalog/v1/index.json");
    let index = Index::parse(BUILTIN.as_bytes())?;
    index.verify(None)?;
    Ok(index)
}

/// Fetch and verify a manifest over HTTP, falling back to the offline index.
/// `verifier` is required for `ed25519` manifests and ignored for `sha256-digest`.
/// Remote manifests with a lower `revision` than the offline index are rejected (rollback guard).
/// Returns the verified index and which source produced it.
pub fn load_manifest(
    fetcher: &mut dyn HttpFetcher,
    endpoints: &ManifestEndpoints,
    offline: &Index,
    verifier: Option<&dyn SignatureVerifier>,
) -> Result<(Index, ManifestSource), CatalogError> {
    let mut candidates: Vec<(ManifestSource, &str)> = Vec::new();
    if let Some(r2) = endpoints.r2.as_deref() {
        candidates.push((ManifestSource::R2, r2));
    }
    candidates.push((ManifestSource::GitHubRaw, endpoints.github_raw.as_str()));
    let mut last_err: Option<CatalogError> = None;
    for (source, url) in candidates {
        if crate::url::parse_https(url).is_none() {
            last_err = Some(CatalogError::Url(format!(
                "manifest endpoint rejected: {}",
                crate::url::redact_url_for_log(url)
            )));
            continue;
        }
        let req = FetchRequest::get(url, MAX_MANIFEST_BYTES);
        match fetcher.fetch(&req) {
            Ok(resp) if resp.status == 200 => match Index::parse(&resp.body) {
                Ok(index) => {
                    if index.revision < offline.revision {
                        last_err = Some(CatalogError::Signature(format!(
                            "manifest revision {} is older than bundled revision {}",
                            index.revision, offline.revision
                        )));
                        continue;
                    }
                    match index.verify(verifier) {
                        Ok(_) => return Ok((index, source)),
                        Err(e) => last_err = Some(e),
                    }
                }
                Err(e) => last_err = Some(e),
            },
            Ok(resp) => {
                last_err = Some(CatalogError::Fetch(format!(
                    "{}: HTTP {}",
                    crate::url::redact_url_for_log(url),
                    resp.status
                )))
            }
            Err(e) => last_err = Some(e),
        }
    }
    // Bundled offline fallback uses sha256-digest when compiled into the binary; enforce ed25519
    // verifier only when the offline manifest itself carries an ed25519 signature.
    let offline_verifier = match offline.signature.as_ref().map(|s| s.alg.as_str()) {
        Some("sha256-digest") => None,
        _ => verifier,
    };
    match offline.verify(offline_verifier) {
        Ok(_) => Ok((offline.clone(), ManifestSource::Offline)),
        Err(e) => Err(last_err.unwrap_or(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(id: &str) -> Entry {
        let sha_char = if id == "met-1" { 'a' } else { 'b' };
        let dhash = if id == "met-1" { "0123456789abcdef" } else { "fedcba9876543210" };
        Entry {
            id: id.to_string(),
            title: "Sample".into(),
            source: "The Met Open Access".into(),
            collection: "Museum CC0".into(),
            kind: "image".into(),
            master_url: "https://images.metmuseum.org/CRDImages/ep/original/DP-42549-001.jpg".into(),
            thumb_480_url: "https://images.metmuseum.org/CRDImages/ep/web-large/DP-42549-001.jpg".into(),
            lqip_b64: "YWJjZA==".into(),
            sha256: sha_char.to_string().repeat(64),
            dhash64: dhash.into(),
            width: 4000,
            height: 3184,
            luma: 0.4213,
            license: "CC0-1.0".into(),
            attribution: "The Metropolitan Museum of Art (CC0)".into(),
            default_fx: "halftone".into(),
        }
    }

    fn sample_index() -> Index {
        let entries = vec![sample_entry("met-1"), sample_entry("met-2")];
        let mut index = Index {
            schema: INDEX_SCHEMA.into(),
            revision: 1,
            generated_at: "2026-12-25T00:00:00Z".into(),
            signature: None,
            entries,
        };
        let digest = index.canonical_digest();
        index.signature = Some(Signature { alg: "sha256-digest".into(), key_id: "catalog-v1".into(), value_hex: digest });
        index
    }

    #[test]
    fn canonical_line_matches_contract() {
        let line = canonical_entry_line(&sample_entry("met-1"));
        assert!(line.starts_with("{\"id\":\"met-1\",\"title\":\"Sample\",\"source\":\"The Met Open Access\",\"collection\":\"Museum CC0\",\"kind\":\"image\""));
        assert!(line.contains("\"width\":4000,\"height\":3184,\"luma\":0.4213,\"license\":\"CC0-1.0\""));
        assert!(line.ends_with("\"default_fx\":\"halftone\"}"));
    }

    #[test]
    fn roundtrip_and_verify() {
        let idx = sample_index();
        let text = idx.to_json();
        let parsed = Index::parse(text.as_bytes()).unwrap();
        assert_eq!(parsed, idx);
        let summary = parsed.verify(None).unwrap();
        assert_eq!(summary.entries, 2);
        assert_eq!(summary.digest, idx.canonical_digest());
        assert_eq!(summary.collections.iter().find(|(c, _)| c == "Museum CC0").unwrap().1, 2);
    }

    #[test]
    fn tampering_breaks_digest() {
        let idx = sample_index();
        let mut tampered = idx.clone();
        tampered.entries[0].title = "Tampered".into();
        assert!(matches!(tampered.verify(None), Err(CatalogError::Signature(_))));
    }

    #[test]
    fn rejects_policy_violations() {
        let mut e = sample_entry("bad-1");
        e.license = "CC-BY-SA-4.0".into();
        assert!(matches!(validate_entry(&e), Err(CatalogError::License(_))));
        let mut e = sample_entry("bad-2");
        e.license = "CC BY-NC-SA 4.0".into();
        assert!(matches!(validate_entry(&e), Err(CatalogError::License(_))));
        let mut e = sample_entry("bad-3");
        e.master_url = "https://images.unsplash.com/photo-1.jpg".into();
        assert!(matches!(validate_entry(&e), Err(CatalogError::License(_))));
        let mut e = sample_entry("bad-4");
        e.width = 1920;
        assert!(matches!(validate_entry(&e), Err(CatalogError::Invalid(_))));
        let mut e = sample_entry("bad-5");
        e.license = "Pixabay Content License".into();
        assert!(matches!(validate_entry(&e), Err(CatalogError::License(_))));
    }

    #[test]
    fn rejects_unsorted_and_unknown_fields() {
        let mut idx = sample_index();
        idx.entries.reverse();
        let text = idx.to_json();
        assert!(matches!(Index::parse(text.as_bytes()), Err(CatalogError::Invalid(_))));
        let bad = r#"{"schema":"rastra.catalog.v1","revision":1,"generated_at":"2026-12-25T00:00:00Z","extra":1,"entries":[]}"#;
        assert!(Index::parse(bad.as_bytes()).is_err());
    }

    struct MockFetcher {
        responses: Vec<(u16, Vec<u8>)>,
    }
    impl HttpFetcher for MockFetcher {
        fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
            let (status, body) = self.responses.remove(0);
            Ok(crate::fetcher::FetchResponse { status, body, final_url: String::new() })
        }
    }

    #[test]
    fn manifest_falls_back_to_offline() {
        let offline = sample_index();
        let endpoints = ManifestEndpoints {
            r2: Some("https://catalog.example.org/v1/index.json".into()),
            github_raw: GITHUB_RAW_MANIFEST_URL.into(),
        };
        let mut fetcher = MockFetcher {
            responses: vec![(500, b"err".to_vec()), (200, b"{\"bad\":true}".to_vec())],
        };
        let (idx, source) = load_manifest(&mut fetcher, &endpoints, &offline, None).unwrap();
        assert_eq!(source, ManifestSource::Offline);
        assert_eq!(idx, offline);
    }

    #[test]
    fn manifest_rejects_revision_rollback() {
        let mut offline = sample_index();
        offline.revision = 5;
        let digest = offline.canonical_digest();
        offline.signature.as_mut().unwrap().value_hex = digest;
        let mut remote = sample_index();
        remote.revision = 3;
        let body = remote.to_json().into_bytes();
        let endpoints = ManifestEndpoints {
            r2: Some("https://catalog.example.org/v1/index.json".into()),
            github_raw: GITHUB_RAW_MANIFEST_URL.into(),
        };
        let mut fetcher = MockFetcher { responses: vec![(200, body.clone()), (200, body)] };
        let (loaded, source) = load_manifest(&mut fetcher, &endpoints, &offline, None).unwrap();
        assert_eq!(source, ManifestSource::Offline);
        assert_eq!(loaded.revision, 5);
    }

    #[test]
    fn manifest_prefers_r2_then_github() {
        let offline = sample_index();
        let endpoints = ManifestEndpoints {
            r2: Some("https://catalog.example.org/v1/index.json".into()),
            github_raw: GITHUB_RAW_MANIFEST_URL.into(),
        };
        let mut idx = sample_index();
        idx.revision = 7;
        let digest = idx.canonical_digest();
        idx.signature.as_mut().unwrap().value_hex = digest;
        let body = idx.to_json().into_bytes();
        let mut fetcher = MockFetcher { responses: vec![(503, b"down".to_vec()), (200, body)] };
        let (loaded, source) = load_manifest(&mut fetcher, &endpoints, &offline, None).unwrap();
        assert_eq!(source, ManifestSource::GitHubRaw);
        assert_eq!(loaded.revision, 7);
    }

    struct AlwaysReject;
    impl SignatureVerifier for AlwaysReject {
        fn verify(&self, _key_id: &str, _message: &[u8], _sig_hex: &str) -> bool {
            false
        }
    }

    #[test]
    fn manifest_rejects_algorithm_downgrade_when_verifier_present() {
        let idx = sample_index();
        assert!(idx.signature.as_ref().unwrap().alg == "sha256-digest");
        // A self-consistent sha256-digest manifest must never satisfy a caller-supplied verifier.
        assert!(matches!(
            idx.verify(Some(&AlwaysReject)),
            Err(CatalogError::Signature(_))
        ));
        assert!(idx.verify(None).is_ok());
    }

    #[test]
    fn manifest_signature_hex_length_is_bound_to_alg() {
        let mut ed_short = sample_index();
        ed_short.signature = Some(Signature {
            alg: "ed25519".into(),
            key_id: "catalog-v1".into(),
            value_hex: "a".repeat(64),
        });
        assert!(matches!(
            Index::parse(ed_short.to_json().as_bytes()),
            Err(CatalogError::Signature(_))
        ));

        let mut digest_long = sample_index();
        digest_long.signature = Some(Signature {
            alg: "sha256-digest".into(),
            key_id: "catalog-v1".into(),
            value_hex: "a".repeat(128),
        });
        assert!(matches!(
            Index::parse(digest_long.to_json().as_bytes()),
            Err(CatalogError::Signature(_))
        ));

        let mut ed_ok = sample_index();
        ed_ok.signature = Some(Signature {
            alg: "ed25519".into(),
            key_id: "catalog-v1".into(),
            value_hex: "a".repeat(128),
        });
        assert!(Index::parse(ed_ok.to_json().as_bytes()).is_ok());
    }
}
