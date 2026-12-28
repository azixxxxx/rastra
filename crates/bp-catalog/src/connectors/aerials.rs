//! Read-only macOS Apple Aerials local scanner.
//! Apple media is copyrighted: assets are referenced locally only, never redistributed or downloaded.

use std::path::{Path, PathBuf};

use crate::connectors::{strip_html, truncate_utf8};
use crate::error::CatalogError;
use crate::json;

/// Default macOS `idleassetsd` entries path.
pub const DEFAULT_ENTRIES_PATH: &str =
    "/Library/Application Support/com.apple.idleassetsd/Customer/entries.json";
/// Default macOS `idleassetsd` customer directory.
pub const DEFAULT_CUSTOMER_DIR: &str = "/Library/Application Support/com.apple.idleassetsd/Customer";

/// A locally available Apple aerial asset. Never part of the redistributable catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerialAsset {
    /// Asset identifier from `entries.json`.
    pub id: String,
    /// Accessibility label.
    pub label: String,
    /// Remote metadata URL recorded by macOS (never fetched or redistributed).
    pub remote_url: String,
    /// Local `.mov` path when already cached by macOS.
    pub local_path: Option<PathBuf>,
    /// Always `true`: local reference only, excluded from catalog index and uploads.
    pub local_only: bool,
}

/// Parse `entries.json` bytes into aerial assets, resolving local cached `.mov` files read-only.
pub fn parse_entries(bytes: &[u8], customer_dir: &Path) -> Result<Vec<AerialAsset>, CatalogError> {
    let root = json::parse(bytes)?;
    let arr = root
        .as_array()
        .ok_or_else(|| CatalogError::Invalid("entries.json must be a JSON array".into()))?;
    let mut out = Vec::new();
    for v in arr {
        let Some(id) = v.str_field("id") else { continue };
        if id.is_empty() || id.len() > 96 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            continue;
        }
        let raw_label = v
            .str_field("accessiblityLabel")
            .or_else(|| v.str_field("accessibilityLabel"))
            .unwrap_or(id);
        let clean_label = strip_html(raw_label);
        let label = if clean_label.is_empty() {
            id.to_string()
        } else {
            truncate_utf8(&clean_label, 160)
        };
        let remote_url = v.str_field("url").unwrap_or("").to_string();
        let local_path = find_local_mov(customer_dir, id);
        out.push(AerialAsset {
            id: id.to_string(),
            label,
            remote_url,
            local_path,
            local_only: true,
        });
    }
    Ok(out)
}

fn find_local_mov(customer_dir: &Path, id: &str) -> Option<PathBuf> {
    for rel in [format!("{id}.mov"), format!("4K/{id}.mov"), format!("1080/{id}.mov")] {
        let candidate = customer_dir.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Scan the default macOS location read-only. A missing `entries.json` yields an empty list;
/// real I/O or parse errors are returned to the caller.
pub fn scan_default() -> Result<Vec<AerialAsset>, CatalogError> {
    scan_at(Path::new(DEFAULT_ENTRIES_PATH), Path::new(DEFAULT_CUSTOMER_DIR))
}

/// Scan an explicit `entries.json` path read-only through a single bounded file handle.
/// Missing file yields `Ok(vec![])`.
pub fn scan_at(entries_path: &Path, customer_dir: &Path) -> Result<Vec<AerialAsset>, CatalogError> {
    use std::io::Read as _;
    let cap = json::MAX_JSON_BYTES as u64;
    let file = match std::fs::File::open(entries_path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(CatalogError::Io(format!("{}: {e}", entries_path.display()))),
    };
    let meta = file
        .metadata()
        .map_err(|e| CatalogError::Io(format!("{}: {e}", entries_path.display())))?;
    if !meta.file_type().is_file() {
        return Err(CatalogError::Io(format!(
            "{} is not a regular file",
            entries_path.display()
        )));
    }
    if meta.len() > cap {
        return Err(CatalogError::SizeCap { cap, got: meta.len() });
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| CatalogError::Io(format!("{}: {e}", entries_path.display())))?;
    if bytes.len() as u64 > cap {
        return Err(CatalogError::SizeCap { cap, got: bytes.len() as u64 });
    }
    parse_entries(&bytes, customer_dir)
}

/// Serialize an aerial asset to a non-redistributable local tag object.
pub fn local_tag_json(asset: &AerialAsset) -> String {
    let mut out = String::from("{\"license\":\"Apple-Local-Only\",\"redistributable\":false,\"id\":");
    json::write_json_string(&asset.id, &mut out);
    out.push_str(",\"label\":");
    json::write_json_string(&asset.label, &mut out);
    out.push_str(",\"local_only\":true}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_and_finds_local_file() {
        let dir = std::env::temp_dir().join(format!("bp-aerials-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("4K")).unwrap();
        std::fs::write(dir.join("4K/A-001.mov"), b"mov").unwrap();
        let entries = br#"[{"id":"A-001","accessiblityLabel":"Clouds over Alps","url":"https://sylvan.apple.com/x.mov"},{"id":"../bad","url":"x"},{"id":"A-002","accessiblityLabel":"Ocean","url":"https://sylvan.apple.com/y.mov"}]"#;
        let assets = parse_entries(entries, &dir).unwrap();
        assert_eq!(assets.len(), 2);
        assert!(assets[0].local_only);
        assert!(assets[0].local_path.is_some());
        assert!(assets[1].local_path.is_none());
        assert!(local_tag_json(&assets[0]).contains("\"redistributable\":false"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_path_scans_empty_and_bad_json_errors() {
        assert!(scan_at(Path::new("/nonexistent/entries.json"), Path::new("/nonexistent"))
            .unwrap()
            .is_empty());
        let bad = std::env::temp_dir().join(format!("bp-aerials-bad-{}.json", std::process::id()));
        std::fs::write(&bad, b"{not json").unwrap();
        assert!(scan_at(&bad, Path::new("/nonexistent")).is_err());
        let _ = std::fs::remove_file(&bad);
    }
}
