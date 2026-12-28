//! Steam Workshop `431960` local scanner. Read-only: never redistributes third-party assets.
//! SceneScript items are tagged `SCRIPTED/UNSUPPORTED` (v1.0 ships no SceneScript/QuickJS runtime).

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::CatalogError;
use crate::json::{self, Value};

/// Wallpaper Engine app id.
pub const WORKSHOP_APP_ID: &str = "431960";
/// Tag for items that require the unsupported SceneScript runtime.
pub const TAG_SCRIPTED: &str = "SCRIPTED/UNSUPPORTED";
const MAX_PROJECT_JSON: u64 = 1024 * 1024;

/// Support status of a local Workshop item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkshopStatus {
    /// Supported basic image/video/scene item.
    Supported,
    /// Requires SceneScript or a native application executable; tagged and skipped by the runtime.
    ScriptedUnsupported,
}

/// One scanned Workshop item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkshopItem {
    /// Numeric Workshop id (directory name).
    pub id: u64,
    /// Title from `project.json`.
    pub title: String,
    /// Wallpaper Engine type (`scene`, `video`, `web`, `application`).
    pub kind: String,
    /// Local item directory.
    pub path: PathBuf,
    /// Support status.
    pub status: WorkshopStatus,
    /// UI tags.
    pub tags: Vec<String>,
}

/// Parse a Steam `libraryfolders.vdf` document and return Steam library roots.
pub fn parse_library_folders(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let trimmed = line.trim();
        // Modern format: "path" "D:\\SteamLibrary" ; legacy format: "1" "D:\\SteamLibrary"
        let Some((key, value)) = split_vdf_pair(trimmed) else { continue };
        if key == "path" || key.chars().all(|c| c.is_ascii_digit()) {
            let unescaped = value.replace("\\\\", "\\");
            if !unescaped.is_empty() && !out.iter().any(|p: &PathBuf| p == Path::new(&unescaped)) {
                out.push(PathBuf::from(unescaped));
            }
        }
    }
    out
}

fn split_vdf_pair(line: &str) -> Option<(String, String)> {
    let mut parts = line.split('"').skip(1).step_by(2);
    let key = parts.next()?.to_string();
    let value = parts.next()?.to_string();
    Some((key, value))
}

/// Candidate workshop content directories (`steamapps/workshop/content/431960`) under library roots.
pub fn workshop_dirs(libraries: &[PathBuf]) -> Vec<PathBuf> {
    libraries
        .iter()
        .map(|root| root.join("steamapps").join("workshop").join("content").join(WORKSHOP_APP_ID))
        .filter(|p| p.is_dir())
        .collect()
}

/// Scan a `steamapps/workshop/content/431960` directory for local items.
pub fn scan_workshop_dir(root: &Path) -> Vec<WorkshopItem> {
    let Ok(rd) = fs::read_dir(root) else { return Vec::new() };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Ok(id) = name.parse::<u64>() else { continue };
        if let Some(item) = scan_item(id, &path) {
            items.push(item);
        }
    }
    items.sort_by_key(|i| i.id);
    items
}

fn read_bounded_json(path: &Path, cap: u64) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() > cap {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(cap + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > cap {
        return None;
    }
    Some(bytes)
}

fn scan_item(id: u64, dir: &Path) -> Option<WorkshopItem> {
    let project_path = dir.join("project.json");
    let bytes = read_bounded_json(&project_path, MAX_PROJECT_JSON)?;
    let root = json::parse(&bytes).ok()?;
    let title = sanitize_field(root.str_field("title").unwrap_or("Untitled Workshop Item"), 160);
    let kind = sanitize_field(root.str_field("type").unwrap_or("scene"), 32);
    let mut tags = Vec::new();
    let scripted = detect_scripted(dir, &root, &kind);
    if scripted {
        tags.push(TAG_SCRIPTED.to_string());
    }
    if kind == "web" {
        tags.push("WEB".to_string());
    }
    if kind == "application" {
        tags.push("APPLICATION/UNSUPPORTED".to_string());
    }
    let status = if scripted || kind == "application" {
        WorkshopStatus::ScriptedUnsupported
    } else {
        WorkshopStatus::Supported
    };
    Some(WorkshopItem {
        id,
        title,
        kind,
        path: dir.to_path_buf(),
        status,
        tags,
    })
}

fn sanitize_field(raw: &str, max: usize) -> String {
    let cleaned = crate::connectors::strip_html(raw);
    crate::connectors::truncate_utf8(&cleaned, max)
}

fn detect_scripted(dir: &Path, project: &Value, kind: &str) -> bool {
    if project.get("scripts").is_some() || project.get("script").is_some() {
        return true;
    }
    if kind == "application" {
        return true;
    }
    if let Some(scene_file) = project.str_field("file") {
        if scene_file.ends_with(".json") && !scene_file.contains("..") && !scene_file.contains('/') && !scene_file.contains('\\') {
            let scene_path = dir.join(scene_file);
            if let Some(bytes) = read_bounded_json(&scene_path, MAX_PROJECT_JSON) {
                if let Ok(scene) = json::parse(&bytes) {
                    if scene.get("scripts").is_some()
                        || scene
                            .get("objects")
                            .and_then(Value::as_array)
                            .is_some_and(|objs| objs.iter().any(|o| o.get("scripts").is_some()))
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Scan all library folders found in a `libraryfolders.vdf` file (read-only).
pub fn scan_from_vdf(vdf_path: &Path) -> Result<Vec<WorkshopItem>, CatalogError> {
    let text = fs::read_to_string(vdf_path)?;
    let libs = parse_library_folders(&text);
    let mut items = Vec::new();
    for dir in workshop_dirs(&libs) {
        items.extend(scan_workshop_dir(&dir));
    }
    items.sort_by_key(|i| i.id);
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("bp-workshop-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_vdf_paths() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        let libs = parse_library_folders(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0], PathBuf::from("C:\\Program Files (x86)\\Steam"));
        assert_eq!(libs[1], PathBuf::from("D:\\SteamLibrary"));
    }

    #[test]
    fn scans_items_and_tags_scenescript() {
        let root = temp_root("scan");
        let basic = root.join("431960/1001");
        fs::create_dir_all(&basic).unwrap();
        fs::write(basic.join("project.json"), br#"{"title":"Basic Scene","type":"scene","file":"scene.json"}"#).unwrap();
        fs::write(basic.join("scene.json"), br#"{"objects":[]}"#).unwrap();

        let scripted = root.join("431960/1002");
        fs::create_dir_all(&scripted).unwrap();
        fs::write(scripted.join("project.json"), br#"{"title":"Clock","type":"scene","file":"scene.json"}"#).unwrap();
        fs::write(scripted.join("scene.json"), br#"{"objects":[{"scripts":[{"name":"clock.js"}]}]}"#).unwrap();

        let video = root.join("431960/1003");
        fs::create_dir_all(&video).unwrap();
        fs::write(video.join("project.json"), br#"{"title":"Loop","type":"video","file":"loop.mp4"}"#).unwrap();

        let items = scan_workshop_dir(&root.join("431960"));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].status, WorkshopStatus::Supported);
        assert_eq!(items[1].status, WorkshopStatus::ScriptedUnsupported);
        assert!(items[1].tags.iter().any(|t| t == TAG_SCRIPTED));
        assert_eq!(items[2].kind, "video");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_non_numeric_and_oversized() {
        let root = temp_root("skip");
        fs::create_dir_all(root.join("431960/not-an-id")).unwrap();
        let big = root.join("431960/1004");
        fs::create_dir_all(&big).unwrap();
        fs::write(big.join("project.json"), vec![b' '; 1024 * 1024 + 1]).unwrap();
        assert!(scan_workshop_dir(&root.join("431960")).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
