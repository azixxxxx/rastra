//! Wallpaper Engine `.pkg` archive parser (`PKGV0001`/`PKGV0002`) with zero-copy index reads.

use std::fmt;

use crate::binary::{
    ParseError, ascii_lower, push_i32_le, push_i32_str, read_i32_le, read_i32_str,
};

/// Maximum allowed entry count inside a single Wallpaper Engine `.pkg` archive.
pub const PKG_MAX_ENTRIES: usize = 65536;

/// Maximum total payload bytes copied by `parse_pkg` (512 MiB).
pub const PKG_MAX_TOTAL_BYTES: u64 = 536_870_912;

/// Maximum allowed magic header string length.
const PKG_MAX_MAGIC_LEN: u64 = 32;

/// Maximum allowed entry path length.
const PKG_MAX_PATH_LEN: u64 = 255;

/// Error returned when parsing or extracting a Wallpaper Engine `.pkg` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgError {
    pub msg: String,
    pub offset: u64,
}

impl PkgError {
    pub fn new(msg: impl Into<String>, offset: u64) -> Self {
        Self {
            msg: msg.into(),
            offset,
        }
    }
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at offset {}", self.msg, self.offset)
    }
}

impl std::error::Error for PkgError {}

impl From<ParseError> for PkgError {
    fn from(e: ParseError) -> Self {
        Self {
            msg: e.msg,
            offset: e.offset,
        }
    }
}

fn pkg_err(msg: impl Into<String>, offset: u64) -> PkgError {
    PkgError::new(msg, offset)
}

/// One extracted entry inside a Wallpaper Engine `.pkg` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgEntry {
    pub path: String,
    pub offset: u32,
    pub length: u32,
    pub data: Vec<u8>,
}

/// Zero-copy view of one entry payload inside a `.pkg` buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgEntrySpan {
    pub path: String,
    pub abs_offset: u64,
    pub length: u64,
}

/// Zero-copy `.pkg` index over the caller-owned backing buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgIndex {
    pub magic: String,
    pub header_size: u64,
    pub entries: Vec<PkgEntrySpan>,
}

/// Input entry used by `build_pkg` for roundtrip testing and archive creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgInput {
    pub path: String,
    pub data: Vec<u8>,
}

/// Parsed Wallpaper Engine `.pkg` archive (`PKGV0001` or `PKGV0002`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkgArchive {
    pub magic: String,
    pub header_size: u64,
    pub entries: Vec<PkgEntry>,
}

/// Validate and normalize an archive entry path against directory traversal and NUL bytes.
pub fn sanitize_entry_path(raw: &str) -> Result<String, PkgError> {
    if raw.is_empty() {
        return Err(pkg_err("empty archive entry path", 0));
    }
    let bytes = raw.as_bytes();
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return Err(pkg_err(format!("absolute path rejected: {raw}"), 0));
    }
    if bytes.len() >= 2 && bytes[1] == b':' {
        return Err(pkg_err(format!("drive-qualified path rejected: {raw}"), 0));
    }
    let mut normalized = Vec::with_capacity(bytes.len());
    for (i, &ch) in bytes.iter().enumerate() {
        if ch == 0 {
            return Err(pkg_err("NUL byte in archive path", i as u64));
        }
        if ch == b'\\' {
            normalized.push(b'/');
        } else {
            normalized.push(ch);
        }
    }
    let clean = String::from_utf8(normalized)
        .map_err(|_| pkg_err("invalid UTF-8 in path", 0))?;
    let mut out_parts: Vec<&str> = Vec::new();
    for part in clean.split('/') {
        if part.is_empty() || part == "." {
            // Skip redundant empty or exact current-dir segments.
        } else if part == ".." {
            return Err(pkg_err(format!("path traversal segment rejected: {raw}"), 0));
        } else {
            // Win32 silently strips trailing ASCII spaces and dots; reject any segment that
            // ends with them or collapses to empty / "." / ".." after stripping.
            let trimmed = part.trim_end_matches([' ', '.']);
            if trimmed.is_empty()
                || trimmed == "."
                || trimmed == ".."
                || trimmed.len() != part.len()
            {
                return Err(pkg_err(
                    format!("path traversal or trailing dot/space segment rejected: {raw}"),
                    0,
                ));
            }
            if part.len() > 255 {
                return Err(pkg_err(format!("segment exceeds 255 bytes: {raw}"), 0));
            }
            if part.bytes().any(|b| b < 0x20 || b == 0x7f || matches!(b, b'*' | b'?' | b'"' | b'<' | b'>' | b'|' | b':')) {
                return Err(pkg_err(format!("unsafe or reserved character in segment: {raw}"), 0));
            }
            let stem = part.split('.').next().unwrap_or(part);
            if matches!(
                stem.to_ascii_uppercase().as_str(),
                "CON" | "PRN" | "AUX" | "NUL"
                    | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
                    | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
            ) {
                return Err(pkg_err(format!("Win32 reserved device name rejected: {raw}"), 0));
            }
            out_parts.push(part);
        }
    }
    if out_parts.is_empty() {
        return Err(pkg_err("empty normalized archive path", 0));
    }
    Ok(out_parts.join("/"))
}

/// Parse only the `.pkg` entry table, retaining spans into `data` without copying payloads.
pub fn parse_pkg_index(data: &[u8]) -> Result<PkgIndex, PkgError> {
    let mut pos = 0u64;
    let magic = read_i32_str(data, &mut pos, PKG_MAX_MAGIC_LEN)?;
    if magic != "PKGV0001" && magic != "PKGV0002" {
        return Err(pkg_err(format!("unsupported pkg magic: {magic}"), 0));
    }
    let count_pos = pos;
    let count_i = read_i32_le(data, pos)?;
    pos += 4;
    if count_i < 0 {
        return Err(pkg_err("negative entry count", count_pos));
    }
    let count = count_i as usize;
    if count > PKG_MAX_ENTRIES {
        return Err(pkg_err(
            format!("entry count {count} exceeds limit {PKG_MAX_ENTRIES}"),
            count_pos,
        ));
    }

    let mut paths: Vec<String> = Vec::with_capacity(count);
    let mut offsets: Vec<u64> = Vec::with_capacity(count);
    let mut lengths: Vec<u64> = Vec::with_capacity(count);
    for _ in 0..count {
        let entry_path = read_i32_str(data, &mut pos, PKG_MAX_PATH_LEN)?;
        let off_pos = pos;
        let off_i = read_i32_le(data, pos)?;
        pos += 4;
        let len_pos = pos;
        let len_i = read_i32_le(data, pos)?;
        pos += 4;
        if off_i < 0 {
            return Err(pkg_err(
                format!("negative entry offset for {entry_path}"),
                off_pos,
            ));
        }
        if len_i < 0 {
            return Err(pkg_err(
                format!("negative entry length for {entry_path}"),
                len_pos,
            ));
        }
        paths.push(sanitize_entry_path(&entry_path)?);
        offsets.push(off_i as u64);
        lengths.push(len_i as u64);
    }

    let data_start = pos;
    let total_len = data.len() as u64;
    let mut entries: Vec<PkgEntrySpan> = Vec::with_capacity(count);
    for i in 0..count {
        let off = offsets[i];
        let len = lengths[i];
        if off > total_len || data_start > total_len - off {
            return Err(pkg_err(
                format!("entry offset out of bounds: {}", paths[i]),
                data_start,
            ));
        }
        let abs_start = data_start + off;
        if len > total_len - abs_start {
            return Err(pkg_err(
                format!("entry length out of bounds: {}", paths[i]),
                abs_start,
            ));
        }
        entries.push(PkgEntrySpan {
            path: paths[i].clone(),
            abs_offset: abs_start,
            length: len,
        });
    }
    Ok(PkgIndex {
        magic,
        header_size: data_start,
        entries,
    })
}

/// Find a zero-copy entry span by normalized path, case-insensitive for ASCII.
pub fn pkg_index_find<'a>(idx: &'a PkgIndex, path: &str) -> Option<&'a PkgEntrySpan> {
    let want = ascii_lower(path);
    idx.entries
        .iter()
        .find(|span| ascii_lower(&span.path) == want)
}

/// Return a read-only payload slice for `path` without copying it.
pub fn pkg_index_read<'a>(idx: &PkgIndex, data: &'a [u8], path: &str) -> Option<&'a [u8]> {
    let want = ascii_lower(path);
    let span = idx
        .entries
        .iter()
        .find(|span| ascii_lower(&span.path) == want)?;
    let start = usize::try_from(span.abs_offset).ok()?;
    let len = usize::try_from(span.length).ok()?;
    let end = start.checked_add(len)?;
    data.get(start..end)
}

/// Parse a Wallpaper Engine `.pkg` binary buffer (`PKGV0001` or `PKGV0002`).
pub fn parse_pkg(data: &[u8]) -> Result<PkgArchive, PkgError> {
    let idx = parse_pkg_index(data)?;
    let mut entries: Vec<PkgEntry> = Vec::with_capacity(idx.entries.len());
    let mut total_bytes: u64 = 0;
    for span in &idx.entries {
        if span.length > PKG_MAX_TOTAL_BYTES - total_bytes {
            return Err(pkg_err(
                format!("total pkg payload exceeds limit {PKG_MAX_TOTAL_BYTES}"),
                span.abs_offset,
            ));
        }
        total_bytes += span.length;
        let start = usize::try_from(span.abs_offset)
            .map_err(|_| pkg_err("entry offset overflow", span.abs_offset))?;
        let len = usize::try_from(span.length)
            .map_err(|_| pkg_err("entry length overflow", span.abs_offset))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| pkg_err("entry span overflow", span.abs_offset))?;
        let payload = data
            .get(start..end)
            .ok_or_else(|| pkg_err("entry payload out of bounds", span.abs_offset))?;
        let offset = u32::try_from(span.abs_offset - idx.header_size)
            .map_err(|_| pkg_err("entry offset exceeds u32", span.abs_offset))?;
        let length = u32::try_from(span.length)
            .map_err(|_| pkg_err("entry length exceeds u32", span.abs_offset))?;
        entries.push(PkgEntry {
            path: span.path.clone(),
            offset,
            length,
            data: payload.to_vec(),
        });
    }
    Ok(PkgArchive {
        magic: idx.magic,
        header_size: idx.header_size,
        entries,
    })
}

/// Find an entry inside a parsed archive by normalized path (case-insensitive ASCII match).
pub fn find_entry<'a>(pkg: &'a PkgArchive, path: &str) -> Option<&'a PkgEntry> {
    let want = ascii_lower(path);
    pkg.entries
        .iter()
        .find(|entry| ascii_lower(&entry.path) == want)
}

/// Build a valid `.pkg` archive buffer (used by tests and tooling).
pub fn build_pkg(magic: &str, inputs: &[PkgInput]) -> Result<Vec<u8>, PkgError> {
    if magic != "PKGV0001" && magic != "PKGV0002" {
        return Err(pkg_err(format!("invalid magic for build_pkg: {magic}"), 0));
    }
    if inputs.len() > PKG_MAX_ENTRIES {
        return Err(pkg_err(
            format!("entry count {} exceeds limit {PKG_MAX_ENTRIES}", inputs.len()),
            0,
        ));
    }
    let mut out: Vec<u8> = Vec::new();
    push_i32_str(&mut out, magic);
    push_i32_le(&mut out, inputs.len() as i32);

    let mut cursor: u64 = 0;
    for input in inputs {
        let path = sanitize_entry_path(&input.path)?;
        let len = input.data.len() as u64;
        if len > i32::MAX as u64 || cursor + len > i32::MAX as u64 {
            return Err(pkg_err("pkg payload exceeds 32-bit entry limits", 0));
        }
        if cursor + len > PKG_MAX_TOTAL_BYTES {
            return Err(pkg_err(
                format!("total pkg payload exceeds limit {PKG_MAX_TOTAL_BYTES}"),
                0,
            ));
        }
        push_i32_str(&mut out, &path);
        push_i32_le(&mut out, cursor as i32);
        push_i32_le(&mut out, len as i32);
        cursor += len;
    }
    for input in inputs {
        out.extend_from_slice(&input.data);
    }
    Ok(out)
}

/// Extract all entries of a `.pkg` binary buffer into `out_dir`, creating subdirectories safely.
/// Enforces `PKG_MAX_TOTAL_BYTES` across cumulative extracted spans (preventing overlapping-span zip-bomb attacks).
/// Returns the number of extracted files.
pub fn extract_pkg(data: &[u8], out_dir: &str) -> Result<u64, PkgError> {
    let idx = parse_pkg_index(data)?;
    let mut total_bytes: u64 = 0;
    for span in &idx.entries {
        if span.length > PKG_MAX_TOTAL_BYTES - total_bytes {
            return Err(pkg_err(
                format!("total pkg payload exceeds limit {PKG_MAX_TOTAL_BYTES}"),
                span.abs_offset,
            ));
        }
        total_bytes += span.length;
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| pkg_err(format!("failed to create output directory {out_dir}: {e}"), 0))?;
    let canon_root = std::fs::canonicalize(out_dir).map_err(|e| {
        pkg_err(
            format!("failed to canonicalize output directory {out_dir}: {e}"),
            0,
        )
    })?;
    let mut written: u64 = 0;
    for span in &idx.entries {
        let rel = sanitize_entry_path(&span.path)?;
        let dest = canon_root.join(&rel);
        let parent = dest
            .parent()
            .ok_or_else(|| pkg_err(format!("invalid output path for {rel}"), span.abs_offset))?;
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                pkg_err(
                    format!("failed to create directory {}: {e}", parent.display()),
                    span.abs_offset,
                )
            })?;
        }
        let canon_parent = std::fs::canonicalize(parent).map_err(|e| {
            pkg_err(
                format!("failed to canonicalize directory {}: {e}", parent.display()),
                span.abs_offset,
            )
        })?;
        if !canon_parent.starts_with(&canon_root) {
            return Err(pkg_err(
                format!("extracted entry escapes output directory: {rel}"),
                span.abs_offset,
            ));
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dest)
            && meta.file_type().is_symlink()
        {
            return Err(pkg_err(
                format!("refusing to overwrite symlink during unpack: {rel}"),
                span.abs_offset,
            ));
        }
        let start = usize::try_from(span.abs_offset)
            .map_err(|_| pkg_err("entry offset overflow", span.abs_offset))?;
        let len = usize::try_from(span.length)
            .map_err(|_| pkg_err("entry length overflow", span.abs_offset))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| pkg_err("entry span overflow", span.abs_offset))?;
        let payload = data
            .get(start..end)
            .ok_or_else(|| pkg_err("entry payload out of bounds", span.abs_offset))?;
        std::fs::write(&dest, payload).map_err(|e| {
            pkg_err(
                format!("failed to write extracted entry {}: {e}", dest.display()),
                span.abs_offset,
            )
        })?;
        written += 1;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{push_i32_str, push_nul_str};

    fn input(path: &str, data: &[u8]) -> PkgInput {
        PkgInput {
            path: path.to_string(),
            data: data.to_vec(),
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("bp_core_pkg_{tag}_{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("clean stale temp dir");
        }
        dir
    }

    #[test]
    fn pkg_roundtrip_pkgv0001_and_pkgv0002() {
        let inputs = vec![
            input("scene.json", b"{\"objects\":[]}"),
            input("materials/bg.json", b"{\"passes\":[]}"),
        ];
        let bin1 = build_pkg("PKGV0001", &inputs).expect("build v1");
        let p1 = parse_pkg(&bin1).expect("parse v1");
        assert_eq!(p1.magic, "PKGV0001");
        assert_eq!(p1.entries.len(), 2);
        assert!(find_entry(&p1, "SCENE.JSON").is_some());
        let mat = find_entry(&p1, "materials/bg.json").expect("material entry");
        assert_eq!(mat.data, b"{\"passes\":[]}");

        let inputs2 = vec![input("shaders\\glow.frag", &[1, 2, 3, 4])];
        let bin2 = build_pkg("PKGV0002", &inputs2).expect("build v2");
        let p2 = parse_pkg(&bin2).expect("parse v2");
        assert_eq!(p2.magic, "PKGV0002");
        assert_eq!(p2.entries[0].path, "shaders/glow.frag");
        assert_eq!(p2.entries[0].data.len(), 4);
    }

    #[test]
    fn pkg_sanitize_rejects_traversal_and_absolute_paths() {
        assert!(sanitize_entry_path("../secret").is_err());
        assert!(sanitize_entry_path("a/../../b").is_err());
        assert!(sanitize_entry_path("/etc/passwd").is_err());
        assert!(sanitize_entry_path("C:\\Windows\\system.ini").is_err());
        assert!(sanitize_entry_path("").is_err());
        assert!(sanitize_entry_path("a/b:c").is_err());
        assert!(sanitize_entry_path("a\0b").is_err());
        assert!(sanitize_entry_path("///").is_err());
        // Win32 trailing space/dot traversal variants (G6 P1-1).
        assert!(sanitize_entry_path(".. ").is_err());
        assert!(sanitize_entry_path(".. .").is_err());
        assert!(sanitize_entry_path("a/.. /b").is_err());
        assert!(sanitize_entry_path("a/.. ./b").is_err());
        assert!(sanitize_entry_path("a/..   /b").is_err());
        assert!(sanitize_entry_path("a/. /b").is_err());
        assert!(sanitize_entry_path("a/file. ").is_err());
        assert!(sanitize_entry_path("a/file.").is_err());
        assert!(sanitize_entry_path("a/.../b").is_err());
        assert_eq!(
            sanitize_entry_path("textures\\sky.tex").expect("normalized"),
            "textures/sky.tex"
        );
        assert_eq!(
            sanitize_entry_path("./a//./b.bin").expect("normalized"),
            "a/b.bin"
        );
    }

    #[test]
    fn pkg_rejects_corrupt_magic_and_out_of_bounds_entry() {
        let mut bad_magic: Vec<u8> = Vec::new();
        push_i32_str(&mut bad_magic, "NOTAPKG1");
        push_i32_le(&mut bad_magic, 0);
        assert!(parse_pkg(&bad_magic).is_err());

        let mut oob: Vec<u8> = Vec::new();
        push_i32_str(&mut oob, "PKGV0002");
        push_i32_le(&mut oob, 1);
        push_i32_str(&mut oob, "a.bin");
        push_i32_le(&mut oob, 0);
        push_i32_le(&mut oob, 999);
        assert!(parse_pkg(&oob).is_err());
    }

    #[test]
    fn pkg_index_retains_zero_copy_spans_and_reads_payloads() {
        let inputs = vec![
            input("scene.json", b"{\"objects\":[]}"),
            input("textures/sky.tex", &[1, 2, 3, 4]),
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let idx = parse_pkg_index(&bin).expect("index");
        assert_eq!(idx.magic, "PKGV0002");
        assert_eq!(idx.entries.len(), 2);
        let scene = pkg_index_find(&idx, "SCENE.JSON").expect("scene span");
        assert!(scene.abs_offset >= idx.header_size);
        assert_eq!(scene.length, b"{\"objects\":[]}".len() as u64);
        let payload = pkg_index_read(&idx, &bin, "textures/sky.tex").expect("payload");
        assert_eq!(payload.len(), 4);
        assert_eq!(payload[3], 4);
        // Payload slice is zero-copy into the backing buffer.
        let sky = pkg_index_find(&idx, "textures/sky.tex").expect("sky span");
        let expected_ptr = bin.as_ptr().wrapping_add(sky.abs_offset as usize);
        assert_eq!(payload.as_ptr(), expected_ptr);
    }

    #[test]
    fn pkg_index_normalizes_lookup_paths_and_reports_missing_entries() {
        let inputs = vec![input("textures\\sky.tex", &[9])];
        let bin = build_pkg("PKGV0001", &inputs).expect("build");
        let idx = parse_pkg_index(&bin).expect("index");
        assert!(pkg_index_find(&idx, "TEXTURES/SKY.TEX").is_some());
        assert!(pkg_index_find(&idx, "missing.tex").is_none());
        assert!(pkg_index_read(&idx, &bin, "missing.tex").is_none());
        // Wrong backing buffer length must not panic.
        assert!(pkg_index_read(&idx, &bin[..1], "textures/sky.tex").is_none());
    }

    #[test]
    fn pkg_index_rejects_out_of_bounds_spans() {
        let mut bad: Vec<u8> = Vec::new();
        push_i32_str(&mut bad, "PKGV0002");
        push_i32_le(&mut bad, 1);
        push_i32_str(&mut bad, "a.bin");
        push_i32_le(&mut bad, 0);
        push_i32_le(&mut bad, 99);
        assert!(parse_pkg_index(&bad).is_err());
    }

    #[test]
    fn pkg_index_rejects_negative_counts_offsets_and_lengths() {
        let mut neg_count: Vec<u8> = Vec::new();
        push_i32_str(&mut neg_count, "PKGV0002");
        push_i32_le(&mut neg_count, -1);
        assert!(parse_pkg_index(&neg_count).is_err());

        let mut neg_off: Vec<u8> = Vec::new();
        push_i32_str(&mut neg_off, "PKGV0002");
        push_i32_le(&mut neg_off, 1);
        push_i32_str(&mut neg_off, "a.bin");
        push_i32_le(&mut neg_off, -5);
        push_i32_le(&mut neg_off, 1);
        assert!(parse_pkg_index(&neg_off).is_err());

        let mut neg_len: Vec<u8> = Vec::new();
        push_i32_str(&mut neg_len, "PKGV0002");
        push_i32_le(&mut neg_len, 1);
        push_i32_str(&mut neg_len, "a.bin");
        push_i32_le(&mut neg_len, 0);
        push_i32_le(&mut neg_len, -1);
        assert!(parse_pkg_index(&neg_len).is_err());
    }

    #[test]
    fn pkg_index_enforces_entry_and_magic_limits() {
        let mut huge_magic: Vec<u8> = Vec::new();
        push_i32_str(&mut huge_magic, &"A".repeat(64));
        push_i32_le(&mut huge_magic, 0);
        assert!(parse_pkg_index(&huge_magic).is_err());

        let mut huge_count: Vec<u8> = Vec::new();
        push_i32_str(&mut huge_count, "PKGV0002");
        push_i32_le(&mut huge_count, (PKG_MAX_ENTRIES + 1) as i32);
        assert!(parse_pkg_index(&huge_count).is_err());
    }

    #[test]
    fn pkg_copies_payloads_with_offsets_relative_to_header() {
        let inputs = vec![
            input("a.bin", &[1, 2, 3]),
            input("nested/b.bin", &[7, 8, 9]),
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let pkg = parse_pkg(&bin).expect("parse");
        assert_eq!(pkg.entries[0].offset, 0);
        assert_eq!(pkg.entries[0].length, 3);
        assert_eq!(pkg.entries[1].offset, 3);
        assert_eq!(pkg.entries[1].length, 3);
        assert_eq!(pkg.entries[1].data, vec![7, 8, 9]);
    }

    #[test]
    fn pkg_build_rejects_invalid_magic_and_unsafe_paths() {
        assert!(build_pkg("BADMAGIC", &[]).is_err());
        let bad = vec![input("../evil", &[1])];
        assert!(build_pkg("PKGV0002", &bad).is_err());
    }

    #[test]
    fn pkg_extracts_into_directory() {
        let inputs = vec![
            input("scene.json", b"{\"ok\":true}"),
            input("nested/dir/data.bin", &[7, 8, 9]),
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let dir = temp_dir("extract");
        let dir_str = dir.to_string_lossy().into_owned();
        let count = extract_pkg(&bin, &dir_str).expect("extract");
        assert_eq!(count, 2);
        let scene = std::fs::read_to_string(dir.join("scene.json")).expect("read scene");
        assert_eq!(scene, "{\"ok\":true}");
        let raw = std::fs::read(dir.join("nested/dir/data.bin")).expect("read nested");
        assert_eq!(raw, vec![7, 8, 9]);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn pkg_extract_rejects_invalid_archive_without_writing() {
        let dir = temp_dir("extract_bad");
        let dir_str = dir.to_string_lossy().into_owned();
        let bad = b"NOTPKG".to_vec();
        assert!(extract_pkg(&bad, &dir_str).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn pkg_parse_rejects_duplicate_and_unterminated_header_strings() {
        let mut short = Vec::new();
        push_nul_str(&mut short, "PKGV0002");
        // Missing length-prefixed magic string.
        assert!(parse_pkg_index(&short).is_err());
    }

    #[test]
    fn pkg_extract_rejects_overlapping_spans_exceeding_total_budget() {
        // 513 entries each pointing to the same 1 MiB payload -> 513 MiB > 512 MiB cap.
        let chunk_len: u32 = 1024 * 1024;
        let entry_count: u32 = 513;
        let mut buf = Vec::new();
        push_i32_str(&mut buf, "PKGV0002");
        crate::binary::push_i32_le(&mut buf, entry_count as i32);
        for i in 0..entry_count {
            push_i32_str(&mut buf, &format!("dup_{i}.bin"));
            crate::binary::push_i32_le(&mut buf, 0);
            crate::binary::push_i32_le(&mut buf, chunk_len as i32);
        }
        buf.resize(buf.len() + chunk_len as usize, 0xAA);
        let dir = temp_dir("extract_bomb");
        let dir_str = dir.to_string_lossy().into_owned();
        let err = extract_pkg(&buf, &dir_str).expect_err("must reject overlapping 513 MiB archive");
        assert!(err.msg.contains("exceeds limit"));
        assert!(!dir.exists());
    }

    #[test]
    fn sanitize_entry_path_rejects_win32_reserved_and_control_chars() {
        for bad in [
            "CON",
            "dir/nul.txt",
            "dir/COM1.png",
            "dir/lpt9",
            "dir/bad*name.png",
            "dir/bad?name.png",
            "dir/ctrl\x07.png",
        ] {
            assert!(sanitize_entry_path(bad).is_err(), "expected err for {bad:?}");
        }
        assert_eq!(sanitize_entry_path("dir/console.png").unwrap(), "dir/console.png");
    }
}
