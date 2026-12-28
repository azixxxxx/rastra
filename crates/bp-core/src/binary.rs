//! Shared little-endian binary helpers and bounded file readers for `.pkg`, `.tex`, and scene parsers.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Strict pre-read file caps (ADR-0006, G6 P2-1) to prevent untrusted OOM before allocation.
pub const MAX_PKG_FILE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_TEX_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_SCENE_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_IMAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_JSON_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Read a file after checking `fs::metadata(path)?.len() <= max_bytes` and bounding the stream.
pub fn read_file_capped(path: impl AsRef<Path>, max_bytes: u64) -> Result<Vec<u8>, String> {
    let p = path.as_ref();
    let meta = std::fs::metadata(p).map_err(|e| format!("failed to stat {}: {e}", p.display()))?;
    if !meta.is_file() {
        return Err(format!("not a regular file: {}", p.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "file {} exceeds size cap ({} > {max_bytes} bytes)",
            p.display(),
            meta.len()
        ));
    }
    let file = File::open(p).map_err(|e| format!("failed to open {}: {e}", p.display()))?;
    let mut buf = Vec::with_capacity(meta.len().min(1024 * 1024) as usize);
    let cap_plus_one = max_bytes.saturating_add(1);
    file.take(cap_plus_one)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", p.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "file {} exceeded size cap while reading (> {max_bytes} bytes)",
            p.display()
        ));
    }
    Ok(buf)
}

/// Read a UTF-8 text file after enforcing `max_bytes` before allocation.
pub fn read_to_string_capped(path: impl AsRef<Path>, max_bytes: u64) -> Result<String, String> {
    let p = path.as_ref();
    let bytes = read_file_capped(p, max_bytes)?;
    String::from_utf8(bytes).map_err(|_| format!("file is not valid UTF-8: {}", p.display()))
}

/// Error returned for binary parsing failures in `.pkg` and `.tex` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub msg: String,
    pub offset: u64,
}

impl ParseError {
    pub fn new(msg: impl Into<String>, offset: u64) -> Self {
        Self {
            msg: msg.into(),
            offset,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at offset {}", self.msg, self.offset)
    }
}

impl std::error::Error for ParseError {}

pub fn parse_err(msg: impl Into<String>, offset: u64) -> ParseError {
    ParseError::new(msg, offset)
}

fn slice_at<'a>(data: &'a [u8], pos: u64, len: u64, label: &str) -> Result<&'a [u8], ParseError> {
    let start = usize::try_from(pos)
        .map_err(|_| parse_err(format!("offset overflow reading {label}"), pos))?;
    let count = usize::try_from(len)
        .map_err(|_| parse_err(format!("length overflow reading {label}"), pos))?;
    let end = start
        .checked_add(count)
        .ok_or_else(|| parse_err(format!("unexpected EOF reading {label}"), pos))?;
    data.get(start..end)
        .ok_or_else(|| parse_err(format!("unexpected EOF reading {label}"), pos))
}

/// Read an unsigned 16-bit little-endian integer at `pos`.
pub fn read_u16_le(data: &[u8], pos: u64) -> Result<u16, ParseError> {
    let bytes = slice_at(data, pos, 2, "u16")?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Read an unsigned 32-bit little-endian integer at `pos`.
pub fn read_u32_le(data: &[u8], pos: u64) -> Result<u32, ParseError> {
    let bytes = slice_at(data, pos, 4, "u32")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Read a signed 32-bit little-endian integer at `pos`.
pub fn read_i32_le(data: &[u8], pos: u64) -> Result<i32, ParseError> {
    Ok(read_u32_le(data, pos)? as i32)
}

/// Read a length-prefixed (`i32` LE byte length) UTF-8 string, advancing `pos`.
pub fn read_i32_str(data: &[u8], pos: &mut u64, max_len: u64) -> Result<String, ParseError> {
    let n_i = read_i32_le(data, *pos)?;
    *pos += 4;
    if n_i < 0 {
        return Err(parse_err("negative string length", *pos - 4));
    }
    let n = n_i as u64;
    if n > max_len {
        return Err(parse_err(
            format!("string length {n} exceeds limit {max_len}"),
            *pos - 4,
        ));
    }
    let bytes = slice_at(data, *pos, n, "string")?;
    let s = std::str::from_utf8(bytes)
        .map_err(|_| parse_err("invalid UTF-8 string", *pos))?
        .to_string();
    *pos += n;
    Ok(s)
}

/// Read a NUL-terminated UTF-8 string (up to `max_len` bytes), advancing `pos` past NUL.
pub fn read_nul_str(data: &[u8], pos: &mut u64, max_len: u64) -> Result<String, ParseError> {
    let start = *pos;
    let mut i: u64 = 0;
    while start + i < data.len() as u64 && i <= max_len {
        let idx = (start + i) as usize;
        if data[idx] == 0 {
            let bytes = slice_at(data, start, i, "NUL string")?;
            let s = std::str::from_utf8(bytes)
                .map_err(|_| parse_err("invalid UTF-8 NUL string", start))?
                .to_string();
            *pos = start + i + 1;
            return Ok(s);
        }
        i += 1;
    }
    if i > max_len {
        return Err(parse_err(
            format!("NUL string exceeds limit {max_len}"),
            start,
        ));
    }
    Err(parse_err("unterminated NUL string", start))
}

/// Append a 32-bit unsigned integer in little-endian byte order.
pub fn push_u32_le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Append a 32-bit signed integer in little-endian byte order.
pub fn push_i32_le(out: &mut Vec<u8>, v: i32) {
    push_u32_le(out, v as u32);
}

/// Append a length-prefixed (`i32` LE) UTF-8 string.
pub fn push_i32_str(out: &mut Vec<u8>, s: &str) {
    push_i32_le(out, s.len() as i32);
    out.extend_from_slice(s.as_bytes());
}

/// Append a NUL-terminated UTF-8 string.
pub fn push_nul_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

/// Lowercase ASCII characters in `s`, preserving all other bytes.
pub fn ascii_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_uppercase() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Join a relative path onto `base`, preserving POSIX or Windows separator style.
pub fn join_path_style(base: &str, rel: &str) -> String {
    let windows_style = base.contains('\\')
        || (base.len() >= 2 && base.as_bytes().get(1) == Some(&b':'));
    if base.is_empty() {
        return rel.to_string();
    }
    let sep = if windows_style { '\\' } else { '/' };
    let trimmed = base.trim_end_matches(['/', '\\']);
    let rel_norm = if windows_style {
        rel.replace('/', "\\")
    } else {
        rel.replace('\\', "/")
    };
    if trimmed.is_empty() {
        return format!("{sep}{rel_norm}");
    }
    format!("{trimmed}{sep}{rel_norm}")
}

/// True if `err` is a transient Windows sharing/lock/access error (`ERROR_ACCESS_DENIED = 5`,
/// `ERROR_SHARING_VIOLATION = 32`, `ERROR_LOCK_VIOLATION = 33`) that may clear on retry.
#[cfg(windows)]
pub(crate) fn is_win_transient_lock_err(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

/// Retry a fallible filesystem operation on transient Windows sharing/lock/access errors
/// (`ERROR_ACCESS_DENIED = 5`, `ERROR_SHARING_VIOLATION = 32`, `ERROR_LOCK_VIOLATION = 33`).
pub(crate) fn win_retry<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    #[cfg(windows)]
    {
        for attempt in 0..8u64 {
            match op() {
                Ok(v) => return Ok(v),
                Err(e) if is_win_transient_lock_err(&e) && attempt < 7 => {
                    std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("retry loop returns on Ok or final Err")
    }
    #[cfg(not(windows))]
    {
        op()
    }
}

/// Atomic same-directory rename replacing `dest`, retrying transient Windows sharing/lock
/// violations (e.g. concurrent reader, Defender scan, or Explorer indexer).
pub(crate) fn rename_replace_retry(src: &Path, dest: &Path) -> std::io::Result<()> {
    win_retry(|| std::fs::rename(src, dest))
}

fn is_win_reserved_device_stem(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches([' ', '.']);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Normalize a canonicalized path string by stripping the Windows verbatim prefix (`\\?\` /
/// `\\?\UNC\`) ONLY when safe:
/// - `\\?\UNC\<server>\<share>...` (case-insensitive `UNC`) -> `\\<server>\<share>...`
/// - `\\?\<A-Z>:\...` -> `<A-Z>:\...`
/// - Volume GUIDs (`\\?\Volume{...}\`) and other device namespaces are left untouched.
/// - Preserves `\\?\` when UTF-16 length `>= 248`, or any segment has trailing `.`/` ` or a
///   Win32 reserved device stem (`CON`, `NUL`, `COM1`, ...).
pub(crate) fn strip_win_verbatim(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let Some(after_prefix) = raw.strip_prefix(r"\\?\") else {
        return raw.into_owned();
    };
    let candidate = if after_prefix
        .as_bytes()
        .get(..4)
        .is_some_and(|b| b.eq_ignore_ascii_case(br"UNC\"))
    {
        let unc_tail = &after_prefix[4..];
        let mut parts = unc_tail.split('\\');
        let (Some(server), Some(share)) = (parts.next(), parts.next()) else {
            return raw.into_owned();
        };
        if server.is_empty() || share.is_empty() {
            return raw.into_owned();
        }
        format!(r"\\{unc_tail}")
    } else if matches!(
        after_prefix.as_bytes(),
        [b'A'..=b'Z' | b'a'..=b'z', b':', b'\\', ..]
    ) {
        after_prefix.to_string()
    } else {
        return raw.into_owned();
    };
    let safe_segments = candidate
        .split(['\\', '/'])
        .filter(|seg| !seg.is_empty())
        .all(|seg| !seg.ends_with(['.', ' ']) && !is_win_reserved_device_stem(seg));
    if candidate.encode_utf16().count() < 248 && safe_segments {
        candidate
    } else {
        raw.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_push_integers_roundtrip() {
        let mut buf = Vec::new();
        push_u32_le(&mut buf, 0xDEAD_BEEF);
        push_i32_le(&mut buf, -42);
        assert_eq!(buf.len(), 8);
        assert_eq!(read_u32_le(&buf, 0).expect("u32"), 0xDEAD_BEEF);
        assert_eq!(read_i32_le(&buf, 4).expect("i32"), -42);
        assert_eq!(read_u16_le(&buf, 0).expect("u16"), 0xBEEF);
        assert!(read_u32_le(&buf, 5).is_err());
        assert!(read_u16_le(&buf, 7).is_err());
    }

    #[test]
    fn i32_and_nul_strings_roundtrip_and_bounds() {
        let mut buf = Vec::new();
        push_i32_str(&mut buf, "scene.json");
        push_nul_str(&mut buf, "TEXV0005");
        let mut pos = 0u64;
        assert_eq!(read_i32_str(&buf, &mut pos, 32).expect("str"), "scene.json");
        assert_eq!(read_nul_str(&buf, &mut pos, 16).expect("nul"), "TEXV0005");
        assert_eq!(pos, buf.len() as u64);

        let mut short = Vec::new();
        push_i32_le(&mut short, -1);
        let mut p = 0u64;
        assert!(read_i32_str(&short, &mut p, 32).is_err());
        let mut p2 = 0u64;
        assert!(read_i32_str(&buf, &mut p2, 4).is_err());

        let unterminated = b"abc";
        let mut p3 = 0u64;
        assert!(read_nul_str(unterminated, &mut p3, 8).is_err());
    }

    #[test]
    fn utf8_strings_are_validated() {
        let mut buf = Vec::new();
        push_i32_le(&mut buf, 2);
        buf.extend_from_slice(&[0xFF, 0xFE]);
        let mut pos = 0u64;
        let err = read_i32_str(&buf, &mut pos, 16).expect_err("invalid utf8");
        assert!(err.msg.contains("UTF-8"));
        assert_eq!(err.offset, 4);
    }

    #[test]
    fn ascii_lower_only_touches_ascii_uppercase() {
        assert_eq!(ascii_lower("SCENE.JSON/ÄÖ"), "scene.json/ÄÖ");
        assert_eq!(ascii_lower("MiXeD"), "mixed");
    }

    #[test]
    fn parse_error_display_includes_offset() {
        let e = parse_err("bad", 12);
        assert_eq!(e.to_string(), "bad at offset 12");
        let boxed: Box<dyn std::error::Error> = Box::new(e);
        assert!(boxed.to_string().contains("bad"));
    }

    #[test]
    fn join_path_preserves_separator_style() {
        assert_eq!(join_path_style("/Users/demo", "Pictures/Rastra"), "/Users/demo/Pictures/Rastra");
        assert_eq!(join_path_style("C:\\Users\\demo", "Pictures/Rastra"), "C:\\Users\\demo\\Pictures\\Rastra");
        assert_eq!(join_path_style("/base/", "file"), "/base/file");
    }

    #[test]
    fn strip_win_verbatim_handles_drive_unc_volume_guid_reserved_and_utf16_limits() {
        assert_eq!(
            strip_win_verbatim(Path::new(r"\\?\C:\Users\Demo\scene.json")),
            r"C:\Users\Demo\scene.json"
        );
        assert_eq!(
            strip_win_verbatim(Path::new(r"\\?\UNC\filesrv\share\wp.png")),
            r"\\filesrv\share\wp.png"
        );
        assert_eq!(
            strip_win_verbatim(Path::new(r"\\?\unc\filesrv\share\wp.png")),
            r"\\filesrv\share\wp.png"
        );
        // Volume GUIDs and incomplete UNC must stay verbatim.
        let vol = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\wp\scene.json";
        assert_eq!(strip_win_verbatim(Path::new(vol)), vol);
        let bad_unc = r"\\?\UNC\onlyserver";
        assert_eq!(strip_win_verbatim(Path::new(bad_unc)), bad_unc);
        // Reserved device names and trailing dots/spaces stay verbatim.
        let reserved = r"\\?\C:\dir\CON.txt";
        assert_eq!(strip_win_verbatim(Path::new(reserved)), reserved);
        let trailing_dot = r"\\?\C:\dir\weird.\file.png";
        assert_eq!(strip_win_verbatim(Path::new(trailing_dot)), trailing_dot);
        // UTF-16 length boundary: 247 UTF-16 code units strips; 248 stays verbatim.
        let p247 = format!(r"\\?\C:\{}", "a".repeat(244));
        assert_eq!(strip_win_verbatim(Path::new(&p247)), format!(r"C:\{}", "a".repeat(244)));
        let p248 = format!(r"\\?\C:\{}", "a".repeat(245));
        assert_eq!(strip_win_verbatim(Path::new(&p248)), p248);
        // Non-ASCII UTF-8 (>248 bytes, <248 UTF-16 code units) still strips cleanly.
        let cjk = format!(r"\\?\C:\{}", "漢".repeat(100));
        assert_eq!(strip_win_verbatim(Path::new(&cjk)), format!(r"C:\{}", "漢".repeat(100)));
    }
}
