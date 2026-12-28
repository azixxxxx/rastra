//! Bounded local inspection. Only explicit public fields enter a submission.
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

// Share the workspace's standalone streaming implementation without a new dependency.
#[path = "../../bp-catalog/src/sha256.rs"]
#[allow(dead_code)]
mod digest;

pub const MAX_VIDEO_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_LOCAL_LIBRARY_VIDEO_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const FAST_FINGERPRINT_WINDOW: u64 = 64 * 1024;

#[derive(Debug, Serialize)]
pub struct VideoInfo {
    pub container: String,
    pub file_size_bytes: u64,
    pub sha256: String,
    pub duration_ms: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn extension(path: &Path) -> io::Result<String> {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "m4v" | "webm" | "mkv" => Ok(ext),
        _ => Err(invalid("expected .mp4, .mov, .m4v, .webm or .mkv")),
    }
}

fn read_at<const N: usize>(file: &mut File, offset: u64) -> io::Result<[u8; N]> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().expect("fixed size field"))
}

// Walk only direct children of known containers. Never scan mdat for box names.
fn movie_boxes(
    file: &mut File,
    mut pos: u64,
    end: u64,
    parent: &[u8; 4],
    info: &mut VideoInfo,
    budget: &mut usize,
) -> io::Result<()> {
    while end - pos >= 8 {
        *budget = budget
            .checked_sub(1)
            .ok_or_else(|| invalid("too many MP4 boxes"))?;
        let header = read_at::<8>(file, pos)?;
        let (size, header_size) = match word(&header) {
            0 => (end - pos, 8),
            1 if end - pos >= 16 => (u64::from_be_bytes(read_at(file, pos + 8)?), 16),
            size => (u64::from(size), 8),
        };
        if size < header_size || size > end - pos {
            return Err(invalid("invalid MP4 box size"));
        }
        let start = pos + header_size;
        pos += size;
        let len = pos - start;
        match (parent, &header[4..]) {
            (b"root", b"moov") => movie_boxes(file, start, pos, b"moov", info, budget)?,
            (b"moov", b"trak") => movie_boxes(file, start, pos, b"trak", info, budget)?,
            (b"moov", b"mvhd") => {
                if len < 20 || info.duration_ms.is_some() {
                    return Err(invalid("invalid or duplicate mvhd"));
                }
                let fields = read_at::<20>(file, start)?;
                let (scale, ticks) = match fields[0] {
                    0 => (word(&fields[12..]), u64::from(word(&fields[16..]))),
                    1 if len >= 32 => (
                        word(&read_at::<4>(file, start + 20)?),
                        u64::from_be_bytes(read_at(file, start + 24)?),
                    ),
                    _ => return Err(invalid("invalid mvhd version or length")),
                };
                if scale == 0 {
                    return Err(invalid("zero mvhd timescale"));
                }
                // Round up so even a fractional tick beyond 60 seconds fails.
                info.duration_ms = Some(
                    ticks
                        .checked_mul(1000)
                        .ok_or_else(|| invalid("duration overflow"))?
                        .div_ceil(u64::from(scale)),
                );
            }
            (b"trak", b"tkhd") if len >= 84 => {
                let dimensions = read_at::<8>(file, pos - 8)?;
                let (w, h) = (word(&dimensions) >> 16, word(&dimensions[4..]) >> 16);
                if w > 0 && h > 0 {
                    info.width = Some(w);
                    info.height = Some(h);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Read an EBML variable-length integer (ID when `mask_marker == false`, data size when `true`).
fn read_ebml_vint(file: &mut File, pos: u64, end: u64, mask_marker: bool) -> Option<(u64, u64)> {
    if pos >= end {
        return None;
    }
    let first = read_at::<1>(file, pos).ok()?[0];
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || pos.checked_add(len as u64)? > end {
        return None;
    }
    let mut buf = [0u8; 8];
    file.seek(SeekFrom::Start(pos)).ok()?;
    file.read_exact(&mut buf[..len]).ok()?;
    let mut val = if mask_marker {
        u64::from(buf[0] & ((1u8 << (8 - len)) - 1))
    } else {
        u64::from(buf[0])
    };
    for &b in &buf[1..len] {
        val = (val << 8) | u64::from(b);
    }
    // Check all-ones unknown size sentinel when reading data sizes.
    if mask_marker {
        let all_ones = (1u64 << (7 * len)) - 1;
        if val == all_ones {
            return Some((end - (pos + len as u64), len as u64));
        }
    }
    Some((val, len as u64))
}

/// Best-effort bounded EBML/WebM/MKV duration parser (`Segment -> Info -> TimestampScale + Duration`).
/// Leaves `duration_ms` unchanged on minimal header-only fixtures that have no `Info` element.
fn parse_ebml_duration_ms(file: &mut File, size: u64) -> Option<u64> {
    const ID_SEGMENT: u64 = 0x1853_8067;
    const ID_INFO: u64 = 0x1549_A966;
    const ID_TIMESTAMP_SCALE: u64 = 0x2AD7B1;
    const ID_DURATION: u64 = 0x4489;

    let mut pos = 0u64;
    let mut budget = 4096usize;
    let mut seg_range = None;
    while pos < size && budget > 0 {
        budget -= 1;
        let (id, id_len) = read_ebml_vint(file, pos, size, false)?;
        let (len, sz_len) = read_ebml_vint(file, pos + id_len, size, true)?;
        let data_start = pos.checked_add(id_len)?.checked_add(sz_len)?;
        let data_end = data_start.saturating_add(len).min(size);
        if id == ID_SEGMENT {
            seg_range = Some((data_start, data_end));
            break;
        }
        if data_end <= pos {
            break;
        }
        pos = data_end;
    }
    let (mut spos, send) = seg_range?;
    let mut info_range = None;
    while spos < send && budget > 0 {
        budget -= 1;
        let (id, id_len) = read_ebml_vint(file, spos, send, false)?;
        let (len, sz_len) = read_ebml_vint(file, spos + id_len, send, true)?;
        let data_start = spos.checked_add(id_len)?.checked_add(sz_len)?;
        let data_end = data_start.saturating_add(len).min(send);
        if id == ID_INFO {
            info_range = Some((data_start, data_end));
            break;
        }
        if data_end <= spos {
            break;
        }
        spos = data_end;
    }
    let (mut ipos, iend) = info_range?;
    let mut scale_ns: u64 = 1_000_000;
    let mut raw_duration: Option<f64> = None;
    while ipos < iend && budget > 0 {
        budget -= 1;
        let (id, id_len) = read_ebml_vint(file, ipos, iend, false)?;
        let (len, sz_len) = read_ebml_vint(file, ipos + id_len, iend, true)?;
        let data_start = ipos.checked_add(id_len)?.checked_add(sz_len)?;
        let data_end = data_start.checked_add(len).filter(|&e| e <= iend)?;
        if id == ID_TIMESTAMP_SCALE && (1..=8).contains(&len) {
            let mut buf = [0u8; 8];
            file.seek(SeekFrom::Start(data_start)).ok()?;
            file.read_exact(&mut buf[8 - len as usize..]).ok()?;
            let v = u64::from_be_bytes(buf);
            if v > 0 {
                scale_ns = v;
            }
        } else if id == ID_DURATION {
            if len == 4 {
                let b = read_at::<4>(file, data_start).ok()?;
                raw_duration = Some(f64::from(f32::from_be_bytes(b)));
            } else if len == 8 {
                let b = read_at::<8>(file, data_start).ok()?;
                raw_duration = Some(f64::from_be_bytes(b));
            }
        }
        if data_end <= ipos {
            break;
        }
        ipos = data_end;
    }
    let dur = raw_duration?;
    if !dur.is_finite() || dur <= 0.0 {
        return None;
    }
    let ms = (dur * (scale_ns as f64) / 1_000_000.0).ceil();
    if !ms.is_finite() || ms < 0.0 || ms > (u64::MAX as f64) {
        return None;
    }
    Some(ms as u64)
}

fn stream_hash(reader: impl Read, expected: u64) -> io::Result<String> {
    let mut limited = reader.take(expected + 1);
    let mut hash = digest::Sha256::new();
    let mut total = 0;
    let mut buf = [0; 65536];
    loop {
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hash.update(&buf[..n]);
    }
    if total != expected {
        return Err(invalid("video size changed while reading"));
    }
    Ok(hash.finalize_hex())
}

fn fast_fingerprint(file: &mut File, size: u64) -> io::Result<String> {
    let mut hash = digest::Sha256::new();
    hash.update(b"rastra-local-video-v1");
    hash.update(&size.to_le_bytes());
    let head_len = size.min(FAST_FINGERPRINT_WINDOW) as usize;
    let mut buf = vec![0u8; head_len];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut buf)?;
    hash.update(&buf);
    if size > FAST_FINGERPRINT_WINDOW {
        let tail_start = size.saturating_sub(FAST_FINGERPRINT_WINDOW);
        let tail_len = (size - tail_start) as usize;
        buf.resize(tail_len, 0);
        file.seek(SeekFrom::Start(tail_start))?;
        file.read_exact(&mut buf)?;
        hash.update(&buf);
    }
    Ok(hash.finalize_hex())
}

fn inspect_video_impl(
    path: &Path,
    max_bytes: u64,
    full_hash: bool,
) -> io::Result<(PathBuf, VideoInfo)> {
    extension(path)?;
    let path = path.canonicalize()?;
    let container = extension(&path)?;
    if !path.metadata()?.is_file() {
        return Err(invalid("expected a regular video file"));
    }
    let mut file = File::open(&path)?;
    let meta = file.metadata()?;
    let size = meta.len();
    if !meta.is_file() || !(8..=max_bytes).contains(&size) {
        return Err(invalid(if max_bytes == MAX_VIDEO_BYTES {
            "expected a regular video file of at most 256 MiB with a container header"
        } else {
            "expected a regular video file of at most 4 GiB with a container header"
        }));
    }
    let mut info = VideoInfo {
        container,
        file_size_bytes: size,
        sha256: String::new(),
        duration_ms: None,
        width: None,
        height: None,
    };
    let magic = read_at::<8>(&mut file, 0)?;
    match info.container.as_str() {
        "webm" | "mkv" if magic.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => {
            info.duration_ms = parse_ebml_duration_ms(&mut file, size);
        }
        "mp4" | "mov" | "m4v" if &magic[4..] == b"ftyp" => {
            movie_boxes(&mut file, 0, size, b"root", &mut info, &mut 16384)?
        }
        _ => return Err(invalid("video magic does not match container")),
    }
    if full_hash {
        file.rewind()?;
        info.sha256 = stream_hash(&file, size)?;
    } else {
        info.sha256 = fast_fingerprint(&mut file, size)?;
    }
    if file.metadata()?.modified()? != meta.modified()? {
        return Err(invalid("video changed during inspection"));
    }
    Ok((path, info))
}

pub fn inspect_video(path: &Path) -> io::Result<(PathBuf, VideoInfo)> {
    inspect_video_impl(path, MAX_VIDEO_BYTES, true)
}

/// Fast local library inspection for GUI video import (up to 4 GiB, O(1) I/O fingerprint).
pub fn inspect_local_video_fast(path: &Path) -> io::Result<(PathBuf, VideoInfo)> {
    inspect_video_impl(path, MAX_LOCAL_LIBRARY_VIDEO_BYTES, false)
}

#[derive(Debug, Serialize)]
pub struct Submission {
    title: String,
    license: String,
    author: String,
    tags: Vec<String>,
    #[serde(flatten)]
    video: VideoInfo,
}

fn public_text(raw: &str, max: usize) -> io::Result<String> {
    let s = raw.trim();
    if s.len() > max
        || !s.chars().any(char::is_alphabetic)
        || raw
            .chars()
            .any(|c| !(c.is_alphanumeric() || " -_'&+(),!".contains(c)))
    {
        return Err(invalid(
            "use a short public title, alias or tag without paths, addresses or control characters",
        ));
    }
    for key in ["USER", "USERNAME", "LOGNAME", "HOSTNAME", "COMPUTERNAME"] {
        if let Ok(value) = std::env::var(key)
            && !value.is_empty()
            && s.split_whitespace().any(|w| w.eq_ignore_ascii_case(&value))
        {
            return Err(invalid(
                "use a public alias distinct from local account or host names",
            ));
        }
    }
    Ok(s.to_owned())
}

fn encoded(s: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            result.push(b as char);
        } else {
            write!(result, "%{b:02X}").expect("String write");
        }
    }
    result
}

impl Submission {
    pub fn validate(
        path: &Path,
        title: &str,
        license: &str,
        author: Option<&str>,
        tags: Option<&str>,
    ) -> io::Result<Self> {
        if !matches!(license, "cc0-1.0" | "cc-by-4.0") {
            return Err(invalid("license must be cc0-1.0 or cc-by-4.0"));
        }
        let author = match author {
            None if license == "cc-by-4.0" => {
                return Err(invalid("CC BY requires --author with a public attribution"));
            }
            _ => public_text(author.unwrap_or("Anonymous"), 80)?,
        };
        let title = public_text(title, 120)?;
        let tags = tags
            .unwrap_or("video")
            .split(',')
            .take(13)
            .map(|t| public_text(t, 32))
            .collect::<io::Result<Vec<_>>>()?;
        if tags.len() > 12 {
            return Err(invalid("at most 12 tags"));
        }
        let (_, video) = inspect_video(path)?;
        if video.file_size_bytes < 1024 {
            return Err(invalid("submission must be at least 1 KiB"));
        }
        if video.duration_ms.is_some_and(|ms| ms > 60000) {
            return Err(invalid("submission exceeds 60 seconds"));
        }
        Ok(Self {
            title,
            license: license.to_owned(),
            author,
            tags,
            video,
        })
    }

    pub fn write_to(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        crate::pkg::write_contained_file(dir, "submission.json", |file| {
            serde_json::to_writer_pretty(&mut *file, self)?;
            file.write_all(b"\n")?;
            file.sync_all()
        })
    }

    pub fn issue_url(&self) -> String {
        let mut url = String::from(
            "https://github.com/azixxxxx/rastra/issues/new?template=video-submission.yml",
        );
        for (key, value) in [
            ("title", format!("[Video] {}", self.title)),
            ("video-title", self.title.clone()),
            ("license", self.license.clone()),
            ("author", self.author.clone()),
            ("tags", self.tags.join(", ")),
            ("sha256", self.video.sha256.clone()),
        ] {
            url.push_str(&format!("&{key}={}", encoded(&value)));
        }
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = ((data.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(data);
        out
    }

    fn movie(version: u8, scale: u32, duration: u64) -> Vec<u8> {
        let mut header = vec![0; if version == 1 { 20 } else { 12 }];
        header[0] = version;
        header.extend(scale.to_be_bytes());
        if version == 1 {
            header.extend(duration.to_be_bytes());
        } else {
            header.extend((duration as u32).to_be_bytes());
        }
        [
            atom(b"ftyp", b"isom0000"),
            atom(b"mdat", &[0; 1024]),
            atom(b"moov", &atom(b"mvhd", &header)),
        ]
        .concat()
    }

    #[test]
    fn boxed_mvhd_v0_v1_caps_and_bad_headers() {
        let path = std::env::temp_dir().join(format!("rastra-movie-{}.mp4", std::process::id()));
        let mut f = File::create_new(&path).unwrap();
        for version in [0, 1] {
            for (scale, ticks, ok) in [
                (90000, 5400000, true),
                (90000, 5400001, false),
                (0, 600, false),
            ] {
                f.rewind().unwrap();
                f.set_len(0).unwrap();
                f.write_all(&movie(version, scale, ticks)).unwrap();
                let result = Submission::validate(&path, "Test", "cc0-1.0", None, None);
                assert_eq!(result.is_ok(), ok);
                if ok {
                    assert_eq!(result.unwrap().video.duration_ms, Some(60000));
                }
            }
        }
        f.rewind().unwrap();
        f.write_all(&0xffff_ffffu32.to_be_bytes()).unwrap();
        assert!(inspect_video(&path).is_err());
        drop(f);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn streaming_sha256_known_vector_and_growth() {
        assert_eq!(
            stream_hash(io::repeat(b'a').take(1_000_000), 1_000_000).unwrap(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        assert!(stream_hash(io::repeat(0), 100).is_err());
        assert!(stream_hash(io::empty(), 100).is_err());
    }

    #[test]
    fn rejects_private_text_and_restrictive_licenses_before_io() {
        for license in [
            "",
            "CC-BY-NC-SA",
            "CC-BY-SA",
            "cc-by-sa-4.0",
            "cc-by-nc-4.0",
            "proprietary",
        ] {
            let error = Submission::validate(Path::new("unused.mp4"), "Title", license, None, None)
                .unwrap_err();
            assert!(error.to_string().contains("license"));
        }
        for bad in [
            "",
            "  ",
            "../x",
            r"C:\Users\private",
            "name@example.com",
            "host.local",
            "bad\nname",
            "abc\u{202e}",
        ] {
            assert!(public_text(bad, 80).is_err());
        }
        assert_eq!(encoded("é &+?#"), "%C3%A9%20%26%2B%3F%23");
    }

    fn ebml_vint_size(len: usize) -> Vec<u8> {
        if len < 0x7f {
            vec![0x80 | (len as u8)]
        } else if len < 0x3fff {
            vec![0x40 | ((len >> 8) as u8), (len & 0xff) as u8]
        } else {
            panic!("test helper size too large");
        }
    }

    fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend(ebml_vint_size(payload.len()));
        out.extend(payload);
        out
    }

    fn synthetic_webm(duration_ms: f64) -> Vec<u8> {
        let ebml_hdr = ebml_elem(&[0x1a, 0x45, 0xdf, 0xa3], &[0x42, 0x86, 0x81, 0x01]);
        let ts_scale = ebml_elem(&[0x2a, 0xd7, 0xb1], &1_000_000u32.to_be_bytes());
        let dur = ebml_elem(&[0x44, 0x89], &duration_ms.to_be_bytes());
        let mut info_body = ts_scale;
        info_body.extend(dur);
        let info = ebml_elem(&[0x15, 0x49, 0xa9, 0x66], &info_body);
        let mut seg_body = info;
        seg_body.extend(vec![0u8; 1024]);
        let seg = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body);
        [ebml_hdr, seg].concat()
    }

    #[test]
    fn webm_ebml_duration_enforces_60s_submission_cap() {
        let path = std::env::temp_dir().join(format!("rastra-webm-dur-{}.webm", std::process::id()));
        let _ = fs::remove_file(&path);
        fs::write(&path, synthetic_webm(60_000.0)).unwrap();
        let ok = Submission::validate(&path, "WebM Sixty", "cc0-1.0", None, None).unwrap();
        assert_eq!(ok.video.duration_ms, Some(60_000));

        fs::write(&path, synthetic_webm(60_500.0)).unwrap();
        let err = Submission::validate(&path, "WebM Long", "cc0-1.0", None, None).unwrap_err();
        assert!(
            err.to_string().contains("60 seconds"),
            "unexpected error: {err}"
        );
        let _ = fs::remove_file(&path);
    }
}
