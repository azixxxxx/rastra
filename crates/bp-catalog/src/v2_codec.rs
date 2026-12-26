//! Binary codecs for `rastra.catalog.v2` index and details shards.
//!
//! All multi-byte integers are little-endian. Both containers are strict: exact length,
//! magic, version, UTF-8 string tables, bounds-checked offsets, and policy validation.

use crate::error::CatalogError;
use crate::index::DEFAULT_FX;
use crate::license::is_license_allowed;
use crate::url::{is_catalog_asset_url, is_catalog_url, parse_https};

use super::{
    Aspect, DetailsEntry, ShardRef, V2Details, V2Entry, V2Index, DETAILS_HEADER_SIZE,
    DETAILS_MAGIC, DETAILS_RECORD_SIZE, INDEX_HEADER_SIZE, INDEX_MAGIC, INDEX_RECORD_SIZE,
    MAX_DETAILS_RAW_BYTES, MAX_ENTRIES, MAX_INDEX_RAW_BYTES, MAX_SHARDS, MAX_TAGS_PER_ENTRY,
    MAX_DIM, MIN_HEIGHT, MIN_WIDTH,
};

/// Hard cap for an LZ4-compressed index block.
pub const MAX_INDEX_LZ4_BYTES: u64 = 2 * 1024 * 1024;
/// Hard cap for one LZ4-compressed details shard.
pub const MAX_DETAILS_LZ4_BYTES: u64 = 4 * 1024 * 1024;

fn read_u16(b: &[u8], off: usize) -> Result<u16, CatalogError> {
    let end = off.checked_add(2).ok_or_else(|| CatalogError::Invalid("offset overflow".into()))?;
    let s = b.get(off..end).ok_or_else(|| CatalogError::Invalid("truncated u16".into()))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, CatalogError> {
    let end = off.checked_add(4).ok_or_else(|| CatalogError::Invalid("offset overflow".into()))?;
    let s = b.get(off..end).ok_or_else(|| CatalogError::Invalid("truncated u32".into()))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(b: &[u8], off: usize) -> Result<u64, CatalogError> {
    let end = off.checked_add(8).ok_or_else(|| CatalogError::Invalid("offset overflow".into()))?;
    let s = b.get(off..end).ok_or_else(|| CatalogError::Invalid("truncated u64".into()))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn table_str<'a>(blob: &'a str, off: u32, len: u16, field: &str) -> Result<&'a str, CatalogError> {
    let start = off as usize;
    let end = start.checked_add(len as usize).ok_or_else(|| CatalogError::Invalid("string offset overflow".into()))?;
    let s = blob
        .get(start..end)
        .ok_or_else(|| CatalogError::Invalid(format!("{field} reference outside string table")))?;
    if s.is_empty() {
        return Err(CatalogError::Invalid(format!("{field} must not be empty")));
    }
    if s.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(CatalogError::Invalid(format!("{field} contains control characters")));
    }
    Ok(s)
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

/// Decompress an LZ4 block into an exactly `raw_len` buffer, enforcing `raw_cap`.
/// Never panics on attacker-controlled sizes.
pub fn decompress_lz4(compressed: &[u8], raw_len: usize, raw_cap: usize) -> Result<Vec<u8>, CatalogError> {
    if raw_len == 0 || raw_len > raw_cap {
        return Err(CatalogError::SizeCap { cap: raw_cap as u64, got: raw_len as u64 });
    }
    let mut out = vec![0u8; raw_len];
    let written = lz4_flex::block::decompress_into(compressed, &mut out)
        .map_err(|e| CatalogError::Invalid(format!("lz4 decode failed: {e:?}")))?;
    if written != raw_len {
        return Err(CatalogError::Invalid(format!(
            "lz4 decoded {written} bytes, manifest declares {raw_len}"
        )));
    }
    Ok(out)
}

/// Compress raw bytes as an LZ4 block (used by tests and offline tooling).
pub fn compress_lz4(raw: &[u8]) -> Vec<u8> {
    lz4_flex::block::compress(raw)
}

/// Decoded index header counts shared by parser and encoder.
struct IndexLayout {
    entry_count: usize,
    shard_count: usize,
    tag_count: usize,
    license_count: usize,
    source_count: usize,
    blob_len: usize,
    blob_off: usize,
}

fn index_layout(raw: &[u8]) -> Result<IndexLayout, CatalogError> {
    if raw.len() > MAX_INDEX_RAW_BYTES {
        return Err(CatalogError::SizeCap { cap: MAX_INDEX_RAW_BYTES as u64, got: raw.len() as u64 });
    }
    if raw.len() < INDEX_HEADER_SIZE || &raw[..8] != INDEX_MAGIC {
        return Err(CatalogError::Invalid("index magic mismatch".into()));
    }
    let version = read_u16(raw, 8)?;
    if version != 1 {
        return Err(CatalogError::Invalid(format!("unsupported index version {version}")));
    }
    let flags = read_u16(raw, 10)?;
    if flags != 0 {
        return Err(CatalogError::Invalid("index flags must be zero".into()));
    }
    let entry_count = read_u32(raw, 12)? as usize;
    if entry_count == 0 || entry_count > MAX_ENTRIES {
        return Err(CatalogError::Invalid(format!("entry_count {entry_count} outside 1..={MAX_ENTRIES}")));
    }
    let shard_count = read_u16(raw, 16)? as usize;
    if shard_count == 0 || shard_count > MAX_SHARDS {
        return Err(CatalogError::Invalid(format!("shard_count {shard_count} outside 1..={MAX_SHARDS}")));
    }
    let tag_count = read_u16(raw, 18)? as usize;
    let license_count = read_u16(raw, 20)? as usize;
    let source_count = read_u16(raw, 22)? as usize;
    if tag_count > 4096 || license_count == 0 || license_count > 64 || source_count == 0 || source_count > 256 {
        return Err(CatalogError::Invalid("string table counts out of range".into()));
    }
    let blob_len = read_u32(raw, 24)? as usize;
    let tables = tag_count
        .checked_add(license_count)
        .and_then(|v| v.checked_add(source_count))
        .and_then(|v| v.checked_mul(6))
        .ok_or_else(|| CatalogError::Invalid("table size overflow".into()))?;
    let entries_bytes = entry_count
        .checked_mul(INDEX_RECORD_SIZE)
        .ok_or_else(|| CatalogError::Invalid("entry table overflow".into()))?;
    let blob_off = INDEX_HEADER_SIZE
        .checked_add(tables)
        .and_then(|v| v.checked_add(entries_bytes))
        .ok_or_else(|| CatalogError::Invalid("index layout overflow".into()))?;
    let total = blob_off
        .checked_add(blob_len)
        .ok_or_else(|| CatalogError::Invalid("index size overflow".into()))?;
    if total != raw.len() {
        return Err(CatalogError::Invalid(format!(
            "index length {} does not match declared layout {total}",
            raw.len()
        )));
    }
    Ok(IndexLayout { entry_count, shard_count, tag_count, license_count, source_count, blob_len, blob_off })
}

/// Parse and validate an uncompressed `rastra.catalog.v2` index.
pub fn parse_index_raw(raw: &[u8], expected_entries: u32) -> Result<V2Index, CatalogError> {
    let l = index_layout(raw)?;
    if l.entry_count != expected_entries as usize {
        return Err(CatalogError::Invalid(format!(
            "index entry_count {} != manifest entry_count {expected_entries}",
            l.entry_count
        )));
    }
    let blob_bytes = &raw[l.blob_off..l.blob_off + l.blob_len];
    let blob = std::str::from_utf8(blob_bytes).map_err(|e| CatalogError::Invalid(format!("string table utf-8: {e}")))?;
    let mut cursor = INDEX_HEADER_SIZE;
    let read_table = |cursor: &mut usize, count: usize, label: &str| -> Result<Vec<String>, CatalogError> {
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let off = read_u32(raw, *cursor)?;
            let len = read_u16(raw, *cursor + 4)?;
            *cursor += 6;
            let s = table_str(blob, off, len, label)?;
            if s.len() > 96 {
                return Err(CatalogError::Invalid(format!("{label} string exceeds 96 bytes")));
            }
            out.push(s.to_string());
        }
        Ok(out)
    };
    let tags = read_table(&mut cursor, l.tag_count, "tag")?;
    let licenses = read_table(&mut cursor, l.license_count, "license")?;
    let sources = read_table(&mut cursor, l.source_count, "source")?;
    for lic in &licenses {
        if !is_license_allowed(lic) {
            return Err(CatalogError::License(format!("v2 index license '{lic}' is not whitelisted")));
        }
    }
    for src in &sources {
        if crate::license::is_tos_excluded_source(src) {
            return Err(CatalogError::License(format!("v2 index source '{src}' is excluded")));
        }
    }
    let mut entries = Vec::with_capacity(l.entry_count);
    let mut prev_id: Option<String> = None;
    for _ in 0..l.entry_count {
        let id_off = read_u32(raw, cursor)?;
        let title_off = read_u32(raw, cursor + 4)?;
        let width = read_u32(raw, cursor + 8)?;
        let height = read_u32(raw, cursor + 12)?;
        let id_len = read_u16(raw, cursor + 16)?;
        let title_len = read_u16(raw, cursor + 18)?;
        let luma_u16 = read_u16(raw, cursor + 20)?;
        let detail_index = read_u16(raw, cursor + 22)?;
        let shard_id = read_u16(raw, cursor + 24)?;
        let mut tag_ids = [0u16; MAX_TAGS_PER_ENTRY];
        for (i, slot) in tag_ids.iter_mut().enumerate() {
            *slot = read_u16(raw, cursor + 26 + i * 2)?;
        }
        let color = [raw[cursor + 34], raw[cursor + 35], raw[cursor + 36]];
        let aspect_code = raw[cursor + 37];
        let source_code = raw[cursor + 38];
        let license_code = raw[cursor + 39];
        let tag_count = raw[cursor + 40];
        cursor += INDEX_RECORD_SIZE;

        let id = table_str(blob, id_off, id_len, "id")?.to_string();
        if id.len() > 96
            || id.starts_with('-')
            || id.ends_with('-')
            || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(CatalogError::Invalid(format!("invalid v2 entry id '{id}'")));
        }
        if let Some(prev) = &prev_id {
            if *prev >= id {
                return Err(CatalogError::Invalid(format!("v2 entries not sorted/unique: '{prev}' before '{id}'")));
            }
        }
        prev_id = Some(id.clone());
        let title = table_str(blob, title_off, title_len, "title")?.to_string();
        check_text("title", &title, 200)?;
        if crate::license::is_tos_excluded_source(&title) {
            return Err(CatalogError::License(format!("v2 entry {id}: excluded source in title")));
        }
        if width < MIN_WIDTH || height < MIN_HEIGHT {
            return Err(CatalogError::Invalid(format!("entry {id}: {}x{} below {MIN_WIDTH}x{MIN_HEIGHT}", width, height)));
        }
        if width > MAX_DIM || height > MAX_DIM {
            return Err(CatalogError::Invalid(format!("entry {id}: dimension exceeds cap")));
        }
        let aspect = Aspect::from_code(aspect_code)?;
        let computed = Aspect::from_dimensions(width, height);
        if aspect != computed {
            return Err(CatalogError::Invalid(format!(
                "entry {id}: aspect code {} does not match dimensions {width}x{height} ({})",
                aspect.as_str(),
                computed.as_str()
            )));
        }
        if shard_id as usize >= l.shard_count {
            return Err(CatalogError::Invalid(format!("entry {id}: shard {shard_id} out of range")));
        }
        if tag_count as usize > MAX_TAGS_PER_ENTRY {
            return Err(CatalogError::Invalid(format!("entry {id}: tag_count {tag_count} exceeds {MAX_TAGS_PER_ENTRY}")));
        }
        for &t in &tag_ids[..tag_count as usize] {
            if t as usize >= l.tag_count {
                return Err(CatalogError::Invalid(format!("entry {id}: tag id {t} out of range")));
            }
        }
        if source_code as usize >= l.source_count {
            return Err(CatalogError::Invalid(format!("entry {id}: source code {source_code} out of range")));
        }
        if license_code as usize >= l.license_count {
            return Err(CatalogError::Invalid(format!("entry {id}: license code {license_code} out of range")));
        }
        entries.push(V2Entry {
            id,
            title,
            width,
            height,
            luma_u16,
            detail_index,
            shard_id,
            tag_ids,
            tag_count,
            color,
            aspect,
            source_code,
            license_code,
        });
    }
    if cursor != l.blob_off {
        return Err(CatalogError::Invalid("index entry table overruns string blob".into()));
    }
    Ok(V2Index { shard_count: l.shard_count, tags, licenses, sources, entries })
}

/// Encode an index to the uncompressed `rastra.catalog.v2` binary layout (used by tests/tools).
pub fn encode_index_raw(index: &V2Index) -> Vec<u8> {
    let mut blob = String::new();
    let mut intern = |s: &str| -> (u32, u16) {
        let off = blob.len() as u32;
        blob.push_str(s);
        (off, s.len() as u16)
    };
    let mut tag_refs = Vec::with_capacity(index.tags.len());
    for t in &index.tags {
        tag_refs.push(intern(t));
    }
    let mut license_refs = Vec::with_capacity(index.licenses.len());
    for s in &index.licenses {
        license_refs.push(intern(s));
    }
    let mut source_refs = Vec::with_capacity(index.sources.len());
    for s in &index.sources {
        source_refs.push(intern(s));
    }
    let mut entry_refs = Vec::with_capacity(index.entries.len());
    for e in &index.entries {
        entry_refs.push((intern(&e.id), intern(&e.title)));
    }
    let mut out = Vec::with_capacity(INDEX_HEADER_SIZE + blob.len() + index.entries.len() * INDEX_RECORD_SIZE);
    out.extend_from_slice(INDEX_MAGIC);
    push_u16(&mut out, 1);
    push_u16(&mut out, 0);
    push_u32(&mut out, index.entries.len() as u32);
    push_u16(&mut out, index.shard_count as u16);
    push_u16(&mut out, index.tags.len() as u16);
    push_u16(&mut out, index.licenses.len() as u16);
    push_u16(&mut out, index.sources.len() as u16);
    push_u32(&mut out, blob.len() as u32);
    push_u32(&mut out, 0);
    for (off, len) in tag_refs.iter().chain(license_refs.iter()).chain(source_refs.iter()) {
        push_u32(&mut out, *off);
        push_u16(&mut out, *len);
    }
    for (e, (id_ref, title_ref)) in index.entries.iter().zip(entry_refs.iter()) {
        push_u32(&mut out, id_ref.0);
        push_u32(&mut out, title_ref.0);
        push_u32(&mut out, e.width);
        push_u32(&mut out, e.height);
        push_u16(&mut out, id_ref.1);
        push_u16(&mut out, title_ref.1);
        push_u16(&mut out, e.luma_u16);
        push_u16(&mut out, e.detail_index);
        push_u16(&mut out, e.shard_id);
        for &t in &e.tag_ids {
            push_u16(&mut out, t);
        }
        out.extend_from_slice(&e.color);
        out.push(e.aspect.code());
        out.push(e.source_code);
        out.push(e.license_code);
        out.push(e.tag_count);
        out.push(0);
    }
    out.extend_from_slice(blob.as_bytes());
    out
}

fn decode_sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn encode_sha256_hex(hex: &str) -> Result<[u8; 32], CatalogError> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return Err(CatalogError::Invalid("sha256 must be 64 lowercase hex".into()));
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| CatalogError::Invalid("invalid sha256 hex".into()))?;
    }
    Ok(out)
}

/// Parse and validate an uncompressed details shard against its manifest reference.
pub fn parse_details_raw(raw: &[u8], shard: &ShardRef) -> Result<V2Details, CatalogError> {
    if raw.len() > MAX_DETAILS_RAW_BYTES {
        return Err(CatalogError::SizeCap { cap: MAX_DETAILS_RAW_BYTES as u64, got: raw.len() as u64 });
    }
    if raw.len() < DETAILS_HEADER_SIZE || &raw[..8] != DETAILS_MAGIC {
        return Err(CatalogError::Invalid("details magic mismatch".into()));
    }
    let version = read_u16(raw, 8)?;
    if version != 1 {
        return Err(CatalogError::Invalid(format!("unsupported details version {version}")));
    }
    let flags = read_u16(raw, 10)?;
    if flags != 0 {
        return Err(CatalogError::Invalid("details flags must be zero".into()));
    }
    let entry_count = read_u32(raw, 12)?;
    let shard_id = read_u16(raw, 16)?;
    if entry_count != shard.entry_count {
        return Err(CatalogError::Invalid(format!(
            "details entry_count {entry_count} != shard ref {}",
            shard.entry_count
        )));
    }
    if shard_id != shard.shard {
        return Err(CatalogError::Invalid(format!("details shard id {shard_id} != shard ref {}", shard.shard)));
    }
    let blob_len = read_u32(raw, 20)? as usize;
    let records_end = DETAILS_HEADER_SIZE
        .checked_add((entry_count as usize).checked_mul(DETAILS_RECORD_SIZE).ok_or_else(|| CatalogError::Invalid("details table overflow".into()))?)
        .ok_or_else(|| CatalogError::Invalid("details size overflow".into()))?;
    let total = records_end.checked_add(blob_len).ok_or_else(|| CatalogError::Invalid("details size overflow".into()))?;
    if total != raw.len() {
        return Err(CatalogError::Invalid(format!("details length {} does not match layout {total}", raw.len())));
    }
    let blob = std::str::from_utf8(&raw[records_end..]).map_err(|e| CatalogError::Invalid(format!("details utf-8: {e}")))?;
    let mut entries = Vec::with_capacity(entry_count as usize);
    let mut cursor = DETAILS_HEADER_SIZE;
    for i in 0..entry_count as usize {
        let master_off = read_u32(raw, cursor)?;
        let master_len = read_u16(raw, cursor + 4)?;
        let thumb_off = read_u32(raw, cursor + 6)?;
        let thumb_len = read_u16(raw, cursor + 10)?;
        let attrib_off = read_u32(raw, cursor + 12)?;
        let attrib_len = read_u16(raw, cursor + 16)?;
        let lic_url_off = read_u32(raw, cursor + 18)?;
        let lic_url_len = read_u16(raw, cursor + 22)?;
        let sha = decode_sha256_hex(&raw[cursor + 24..cursor + 56]);
        let dhash64 = read_u64(raw, cursor + 56)?;
        let fx_code = raw[cursor + 64];
        cursor += DETAILS_RECORD_SIZE;

        let master_url = table_str(blob, master_off, master_len, "master_url")?;
        let thumb_url = table_str(blob, thumb_off, thumb_len, "thumb_url")?;
        let attribution = table_str(blob, attrib_off, attrib_len, "attribution")?;
        let license_url = table_str(blob, lic_url_off, lic_url_len, "license_url")?;
        check_text("master_url", master_url, 2048)?;
        check_text("thumb_url", thumb_url, 2048)?;
        check_text("attribution", attribution, 512)?;
        if crate::license::is_tos_excluded_source(attribution) {
            return Err(CatalogError::License(format!("details[{i}]: excluded source in attribution")));
        }
        check_text("license_url", license_url, 512)?;
        if !is_catalog_asset_url(master_url) || !is_catalog_url(master_url) {
            return Err(CatalogError::Url(format!("details[{i}]: master_url not on catalog allowlist: {master_url}")));
        }
        if !is_catalog_asset_url(thumb_url) {
            return Err(CatalogError::Url(format!("details[{i}]: thumb_url not on catalog allowlist: {thumb_url}")));
        }
        if parse_https(license_url).is_none() {
            return Err(CatalogError::Url(format!("details[{i}]: license_url must be https")));
        }
        if sha.bytes().all(|b| b == b'0') {
            return Err(CatalogError::Invalid(format!("details[{i}]: zero master sha256")));
        }
        let fx = DEFAULT_FX.get(fx_code as usize).ok_or_else(|| CatalogError::Invalid(format!("details[{i}]: fx code {fx_code} out of range")))?;
        entries.push(DetailsEntry {
            master_url: master_url.to_string(),
            thumb_url: thumb_url.to_string(),
            attribution: attribution.to_string(),
            license_url: license_url.to_string(),
            sha256: sha,
            dhash64,
            default_fx: (*fx).to_string(),
        });
    }
    Ok(V2Details { shard_id, entries })
}

/// Encode a details shard to the uncompressed `rastra.catalog.v2` layout (used by tests/tools).
pub fn encode_details_raw(details: &V2Details) -> Result<Vec<u8>, CatalogError> {
    let mut blob = String::new();
    let mut intern = |s: &str| -> (u32, u16) {
        let off = blob.len() as u32;
        blob.push_str(s);
        (off, s.len() as u16)
    };
    let mut refs = Vec::with_capacity(details.entries.len());
    for e in &details.entries {
        let m = intern(&e.master_url);
        let t = intern(&e.thumb_url);
        let a = intern(&e.attribution);
        let l = intern(&e.license_url);
        let sha = encode_sha256_hex(&e.sha256)?;
        let fx = DEFAULT_FX
            .iter()
            .position(|f| *f == e.default_fx)
            .ok_or_else(|| CatalogError::Invalid(format!("unknown default_fx '{}'", e.default_fx)))?;
        refs.push((m, t, a, l, sha, fx as u8));
    }
    let mut out = Vec::with_capacity(DETAILS_HEADER_SIZE + details.entries.len() * DETAILS_RECORD_SIZE + blob.len());
    out.extend_from_slice(DETAILS_MAGIC);
    push_u16(&mut out, 1);
    push_u16(&mut out, 0);
    push_u32(&mut out, details.entries.len() as u32);
    push_u16(&mut out, details.shard_id);
    push_u16(&mut out, 0);
    push_u32(&mut out, blob.len() as u32);
    push_u64(&mut out, 0);
    for (e, (m, t, a, l, sha, fx)) in details.entries.iter().zip(refs.iter()) {
        push_u32(&mut out, m.0);
        push_u16(&mut out, m.1);
        push_u32(&mut out, t.0);
        push_u16(&mut out, t.1);
        push_u32(&mut out, a.0);
        push_u16(&mut out, a.1);
        push_u32(&mut out, l.0);
        push_u16(&mut out, l.1);
        out.extend_from_slice(sha);
        push_u64(&mut out, e.dhash64);
        out.push(*fx);
        out.extend_from_slice(&[0, 0, 0]);
    }
    out.extend_from_slice(blob.as_bytes());
    Ok(out)
}
