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
        "webm" | "mkv" if magic.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => {}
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
}
