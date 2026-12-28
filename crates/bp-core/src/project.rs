//! Wallpaper Engine `project.json`/`scene.json` tolerant parsers and Workshop folder scanner.

use std::fmt;

use serde_json::Value;

use crate::binary::{
    MAX_JSON_FILE_BYTES, ParseError, ascii_lower, join_path_style, parse_err, read_file_capped,
};
use crate::pkg::{PkgError, parse_pkg_index, pkg_index_read, sanitize_entry_path};

const MAX_PROJECT_TAGS: usize = 256;
const MAX_PROJECT_PROPERTIES: usize = 512;
const MAX_SCENE_JSON_OBJECTS: usize = 4096;
const MAX_SCAN_DIR_ENTRIES: usize = 16_384;

/// Supported wallpaper media/project kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperType {
    Scene,
    Video,
    Web,
    Application,
    Shader,
    Image,
}

impl WallpaperType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Video => "Video",
            Self::Web => "Web",
            Self::Application => "App",
            Self::Shader => "Shader",
            Self::Image => "Image",
        }
    }
}

pub fn wallpaper_type_from_str(s: &str) -> WallpaperType {
    match ascii_lower(s.trim()).as_str() {
        "scene" => WallpaperType::Scene,
        "video" => WallpaperType::Video,
        "web" => WallpaperType::Web,
        "application" => WallpaperType::Application,
        "shader" => WallpaperType::Shader,
        "image" => WallpaperType::Image,
        _ => WallpaperType::Scene,
    }
}

/// A configurable property from Wallpaper Engine `project.json` (`general.properties`).
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectProperty {
    pub name: String,
    pub text: String,
    pub prop_type: String,
    pub value: String,
    pub min: f64,
    pub max: f64,
}

/// Parsed metadata from a Wallpaper Engine `project.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectMeta {
    pub title: String,
    pub description: String,
    pub file: String,
    pub wallpaper_type: WallpaperType,
    pub preview: String,
    pub workshop_id: String,
    pub tags: Vec<String>,
    pub properties: Vec<ProjectProperty>,
}

/// A single layer/object inside a Wallpaper Engine `scene.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneObject {
    pub name: String,
    pub image: String,
    pub origin_x: f32,
    pub origin_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub alpha: f32,
    pub visible: bool,
    pub parallax_x: f32,
    pub parallax_y: f32,
}

/// Parsed Wallpaper Engine `scene.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneData {
    pub clear_r: f32,
    pub clear_g: f32,
    pub clear_b: f32,
    pub ortho_w: f32,
    pub ortho_h: f32,
    pub objects: Vec<SceneObject>,
}

/// Catalog entry discovered from Steam Workshop, local folders, or built-in shaders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperItem {
    pub id: String,
    pub title: String,
    pub description: String,
    pub wallpaper_type: WallpaperType,
    pub root_dir: String,
    pub entry_path: String,
    pub preview_path: String,
    pub workshop_id: String,
    pub param_count: u64,
    pub is_builtin: bool,
}

/// Combined error for `parse_scene_pkg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectError {
    Pkg(PkgError),
    Parse(ParseError),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pkg(e) => write!(f, "{e}"),
            Self::Parse(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<PkgError> for ProjectError {
    fn from(e: PkgError) -> Self {
        Self::Pkg(e)
    }
}

impl From<ParseError> for ProjectError {
    fn from(e: ParseError) -> Self {
        Self::Parse(e)
    }
}

fn parse_f64_or(s: &str, def: f32) -> f32 {
    s.trim().parse::<f64>().map(|v| v as f32).unwrap_or(def)
}

fn parse_vec2_str(s: &str, def_x: f32, def_y: f32) -> (f32, f32) {
    let mut parts = s.split_whitespace();
    let (Some(p0), Some(p1)) = (parts.next(), parts.next()) else {
        return (def_x, def_y);
    };
    let x = parse_f64_or(p0, def_x);
    let y = parse_f64_or(p1, def_y);
    (x, y)
}

fn parse_vec3_str(s: &str, def_r: f32, def_g: f32, def_b: f32) -> (f32, f32, f32) {
    let mut parts = s.split_whitespace();
    let (Some(p0), Some(p1), Some(p2)) = (parts.next(), parts.next(), parts.next()) else {
        return (def_r, def_g, def_b);
    };
    let r = parse_f64_or(p0, def_r);
    let g = parse_f64_or(p1, def_g);
    let b = parse_f64_or(p2, def_b);
    (r, g, b)
}

fn json_value_to_str(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(b) = v.as_bool() {
        return if b { "true" } else { "false" }.to_string();
    }
    if let Some(n) = v.as_f64() {
        return n.to_string();
    }
    String::new()
}

/// Parse a Wallpaper Engine `project.json` string tolerantly (ignoring unknown fields).
pub fn parse_project_json(text: &str) -> Result<ProjectMeta, ParseError> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| parse_err(format!("invalid project.json: {e}"), 0))?;
    let title = root
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Untitled")
        .to_string();
    let description = root
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let file = root
        .get("file")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let type_s = root
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("scene");
    let preview = root
        .get("preview")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let workshop_id = root
        .get("workshopid")
        .map(json_value_to_str)
        .unwrap_or_default();

    let mut tags: Vec<String> = Vec::new();
    if let Some(tv) = root.get("tags").and_then(Value::as_array) {
        for item in tv.iter().take(MAX_PROJECT_TAGS) {
            if let Some(ts) = item.as_str() {
                tags.push(ts.to_string());
            }
        }
    }

    let mut properties: Vec<ProjectProperty> = Vec::new();
    if let Some(props_val) = root
        .get("general")
        .and_then(|g| g.get("properties"))
        .and_then(Value::as_object)
    {
        for (prop_name, pobj) in props_val.iter().take(MAX_PROJECT_PROPERTIES) {
            if let Some(obj) = pobj.as_object() {
                let text_v = obj
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or(prop_name.as_str())
                    .to_string();
                let ptype = obj
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("text")
                    .to_string();
                let val_s = obj
                    .get("value")
                    .map(json_value_to_str)
                    .unwrap_or_default();
                let min_v = obj
                    .get("min")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let max_v = obj
                    .get("max")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0);
                properties.push(ProjectProperty {
                    name: prop_name.clone(),
                    text: text_v,
                    prop_type: ptype,
                    value: val_s,
                    min: min_v,
                    max: max_v,
                });
            }
        }
    }

    Ok(ProjectMeta {
        title,
        description,
        file,
        wallpaper_type: wallpaper_type_from_str(type_s),
        preview,
        workshop_id,
        tags,
        properties,
    })
}

/// Parse a Wallpaper Engine `scene.json` string tolerantly.
pub fn parse_scene_json(text: &str) -> Result<SceneData, ParseError> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| parse_err(format!("invalid scene.json: {e}"), 0))?;

    let mut clear_r: f32 = 0.06;
    let mut clear_g: f32 = 0.07;
    let mut clear_b: f32 = 0.11;
    let mut ortho_w: f32 = 1920.0;
    let mut ortho_h: f32 = 1080.0;

    if let Some(general) = root.get("general") {
        if let Some(cs) = general.get("clearcolor").and_then(Value::as_str) {
            let (r, g, b) = parse_vec3_str(cs, clear_r, clear_g, clear_b);
            clear_r = r;
            clear_g = g;
            clear_b = b;
        }
        if let Some(op) = general.get("orthogonalprojection") {
            if let Some(wn) = op.get("width").and_then(Value::as_f64)
                && wn > 0.0 {
                    ortho_w = wn as f32;
                }
            if let Some(hn) = op.get("height").and_then(Value::as_f64)
                && hn > 0.0 {
                    ortho_h = hn as f32;
                }
        }
    }

    let mut objects: Vec<SceneObject> = Vec::new();
    if let Some(objs) = root.get("objects").and_then(Value::as_array) {
        for (i, obj) in objs.iter().take(MAX_SCENE_JSON_OBJECTS).enumerate() {
            if !obj.is_object() {
                continue;
            }
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("object_{i}"));
            let image = obj
                .get("image")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let (ox, oy) = if let Some(s) = obj.get("origin").and_then(Value::as_str) {
                parse_vec2_str(s, ortho_w * 0.5, ortho_h * 0.5)
            } else {
                (ortho_w * 0.5, ortho_h * 0.5)
            };
            let (sx, sy) = if let Some(s) = obj.get("scale").and_then(Value::as_str) {
                parse_vec2_str(s, 1.0, 1.0)
            } else {
                (1.0, 1.0)
            };
            let alpha = obj
                .get("alpha")
                .and_then(Value::as_f64)
                .map(|a| a as f32)
                .unwrap_or(1.0);
            let visible = obj
                .get("visible")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let (px, py) = if let Some(s) = obj.get("parallaxDepth").and_then(Value::as_str) {
                parse_vec2_str(s, 0.0, 0.0)
            } else {
                (0.0, 0.0)
            };
            objects.push(SceneObject {
                name,
                image,
                origin_x: ox,
                origin_y: oy,
                scale_x: sx,
                scale_y: sy,
                alpha,
                visible,
                parallax_x: px,
                parallax_y: py,
            });
        }
    }

    Ok(SceneData {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        objects,
    })
}

/// Parse `scene.json` directly from a `scene.pkg` buffer without extracting the archive.
pub fn parse_scene_pkg(data: &[u8]) -> Result<SceneData, ProjectError> {
    let idx = parse_pkg_index(data)?;
    let payload = pkg_index_read(&idx, data, "scene.json")
        .ok_or_else(|| PkgError::new("scene.pkg has no scene.json", 0))?;
    let text = std::str::from_utf8(payload)
        .map_err(|_| parse_err("scene.json inside scene.pkg is not valid UTF-8", 0))?;
    Ok(parse_scene_json(text)?)
}

/// Default Steam Workshop (app 431960) and local wallpaper folders for an OS tag
/// (`0 = Linux`, `1 = MacOs`, `2 = Windows`).
pub fn default_workshop_roots(os_tag: u8, home: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if os_tag == 1 {
        if !home.is_empty() {
            out.push(join_path_style(
                home,
                "Library/Application Support/Steam/steamapps/workshop/content/431960",
            ));
            out.push(join_path_style(home, "Pictures/Rastra"));
        }
    } else if os_tag == 2 {
        out.push("C:\\Program Files (x86)\\Steam\\steamapps\\workshop\\content\\431960".to_string());
        if !home.is_empty() {
            out.push(join_path_style(home, "Pictures\\Rastra"));
        }
    } else if !home.is_empty() {
        out.push(join_path_style(
            home,
            ".steam/steam/steamapps/workshop/content/431960",
        ));
        out.push(join_path_style(home, "Pictures/Rastra"));
    }
    out
}

fn vdf_read_quoted(vdf: &str, pos: usize) -> Option<(String, usize)> {
    let bytes = vdf.as_bytes();
    if pos >= bytes.len() || bytes[pos] != b'"' {
        return None;
    }
    let mut p = pos + 1;
    let mut out: Vec<u8> = Vec::with_capacity(32);
    while p < bytes.len() {
        let ch = bytes[p];
        if ch == b'"' {
            let value = String::from_utf8_lossy(&out).into_owned();
            return Some((value, p + 1));
        }
        if ch == b'\\' && p + 1 < bytes.len() {
            let next = bytes[p + 1];
            if next == b'\\' || next == b'"' {
                out.push(next);
                p += 2;
                continue;
            }
        }
        out.push(ch);
        p += 1;
    }
    None
}

fn steam_workshop_root(lib: &str) -> String {
    let bytes = lib.as_bytes();
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1] == b'/' || bytes[end - 1] == b'\\') {
        end -= 1;
    }
    let clean = &lib[..end];
    let windows_style = clean.contains('\\')
        || (clean.len() >= 2 && clean.as_bytes().get(1) == Some(&b':'));
    let sep = if windows_style { "\\" } else { "/" };
    let suffix = if windows_style {
        "steamapps\\workshop\\content\\431960"
    } else {
        "steamapps/workshop/content/431960"
    };
    format!("{clean}{sep}{suffix}")
}

/// Parse every `"path" "..."` value from Steam `libraryfolders.vdf`.
pub fn parse_steam_library_folders_vdf(vdf_text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = vdf_text.as_bytes();
    let mut pos: usize = 0;
    while pos < bytes.len() {
        if bytes[pos] != b'"' {
            pos += 1;
            continue;
        }
        let Some((token, next)) = vdf_read_quoted(vdf_text, pos) else {
            break;
        };
        pos = next;
        if ascii_lower(token.trim()) != "path" {
            continue;
        }
        while pos < bytes.len()
            && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            pos += 1;
        }
        let Some((lib, after_value)) = vdf_read_quoted(vdf_text, pos) else {
            continue;
        };
        pos = after_value;
        let lib = lib.trim();
        if lib.is_empty() {
            continue;
        }
        let root = steam_workshop_root(lib);
        if !out.contains(&root) {
            out.push(root);
        }
    }
    out
}

/// Discover default Workshop roots plus every Steam library folder.
pub fn discover_workshop_roots(os_tag: u8, home: &str) -> Vec<String> {
    let mut out = default_workshop_roots(os_tag, home);
    let vdf_path = if os_tag == 1 {
        if home.is_empty() {
            String::new()
        } else {
            join_path_style(
                home,
                "Library/Application Support/Steam/steamapps/libraryfolders.vdf",
            )
        }
    } else if os_tag == 2 {
        "C:\\Program Files (x86)\\Steam\\steamapps\\libraryfolders.vdf".to_string()
    } else if home.is_empty() {
        String::new()
    } else {
        join_path_style(home, ".steam/steam/steamapps/libraryfolders.vdf")
    };
    if !vdf_path.is_empty() {
        let text = match read_file_capped(&vdf_path, MAX_JSON_FILE_BYTES) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => String::new(),
        };
        for root in parse_steam_library_folders_vdf(&text) {
            if !out.contains(&root) {
                out.push(root);
            }
        }
    }
    out
}

/// Classify a standalone media/asset file by extension.
pub fn classify_file_ext(path: &str) -> Option<WallpaperType> {
    let low = ascii_lower(path);
    if low.ends_with(".mp4")
        || low.ends_with(".mov")
        || low.ends_with(".m4v")
        || low.ends_with(".webm")
        || low.ends_with(".mkv")
    {
        return Some(WallpaperType::Video);
    }
    if low.ends_with(".wgsl") {
        return Some(WallpaperType::Shader);
    }
    if low.ends_with(".html") || low.ends_with(".htm") {
        return Some(WallpaperType::Web);
    }
    if low.ends_with(".png")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".tex")
    {
        return Some(WallpaperType::Image);
    }
    if low.ends_with(".pkg")
        || low == "scene.json"
        || low.ends_with("/scene.json")
        || low.ends_with("\\scene.json")
        || low.ends_with(".bp-scene.json")
    {
        return Some(WallpaperType::Scene);
    }
    None
}

fn file_stem(name: &str) -> String {
    match name.rfind('.') {
        Some(idx) => name[..idx].to_string(),
        None => name.to_string(),
    }
}

fn exists(path: &str) -> bool {
    std::fs::metadata(path).is_ok()
}

/// Resolve an untrusted `project.json` relative `file`/`preview` path strictly inside `root_dir`.
/// Rejects traversal (`..`), absolute paths, schemes, Win32 reserved devices, and symlink escapes.
pub fn resolve_project_subpath(root_dir: &str, raw_rel: &str) -> Option<String> {
    let trimmed = raw_rel.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return None;
    }
    let clean_rel = sanitize_entry_path(trimmed).ok()?;
    let canon_root = std::fs::canonicalize(root_dir).ok()?;
    let joined = join_path_style(root_dir, &clean_rel);
    if let Ok(meta) = std::fs::symlink_metadata(&joined) {
        if meta.file_type().is_symlink() {
            let canon = std::fs::canonicalize(&joined).ok()?;
            if !canon.starts_with(&canon_root) {
                return None;
            }
            return Some(crate::binary::strip_win_verbatim(&canon));
        }
        let canon = std::fs::canonicalize(&joined).ok()?;
        if !canon.starts_with(&canon_root) {
            return None;
        }
        return Some(crate::binary::strip_win_verbatim(&canon));
    }
    // File does not exist yet: still ensure no existing parent segment escapes via symlink.
    let mut probe = std::path::PathBuf::from(root_dir);
    for part in clean_rel.split('/') {
        probe.push(part);
        if std::fs::symlink_metadata(&probe).is_ok() {
            let canon = std::fs::canonicalize(&probe).ok()?;
            if !canon.starts_with(&canon_root) {
                return None;
            }
        } else {
            break;
        }
    }
    Some(joined)
}

fn scan_project_folder(dir: &str, out: &mut Vec<WallpaperItem>) {
    let pj = join_path_style(dir, "project.json");
    if !exists(&pj) {
        return;
    }
    let bytes = match read_file_capped(&pj, MAX_JSON_FILE_BYTES) {
        Ok(b) => b,
        Err(_) => return,
    };
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => return,
    };
    let meta = match parse_project_json(&text) {
        Ok(m) => m,
        Err(_) => return,
    };
    let mut entry = resolve_project_subpath(dir, &meta.file)
        .unwrap_or_else(|| dir.to_string());
    if (entry == dir || !exists(&entry))
        && meta.wallpaper_type == WallpaperType::Scene
        && let Some(scene_pkg) = resolve_project_subpath(dir, "scene.pkg")
        && exists(&scene_pkg)
    {
        entry = scene_pkg;
    }
    let prev = resolve_project_subpath(dir, &meta.preview).unwrap_or_default();
    let id = if !meta.workshop_id.is_empty() {
        format!("workshop:{}", meta.workshop_id)
    } else {
        format!("dir:{dir}")
    };
    out.push(WallpaperItem {
        id,
        title: meta.title,
        description: meta.description,
        wallpaper_type: meta.wallpaper_type,
        root_dir: dir.to_string(),
        entry_path: entry,
        preview_path: prev,
        workshop_id: meta.workshop_id,
        param_count: meta.properties.len() as u64,
        is_builtin: false,
    });
}

/// Scan a directory (1 level of subdirectories plus standalone files) for wallpapers.
pub fn scan_directory(dir: &str) -> Vec<WallpaperItem> {
    let mut out: Vec<WallpaperItem> = Vec::new();
    if !exists(dir) {
        return out;
    }
    scan_project_folder(dir, &mut out);
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return out,
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        if names.len() >= MAX_SCAN_DIR_ENTRIES {
            break;
        }
        if let Some(name) = entry.file_name().to_str()
            && !name.starts_with('.')
        {
            names.push(name.to_string());
        }
    }
    names.sort();
    for name in names {
        let full = join_path_style(dir, &name);
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scan_project_folder(&full, &mut out);
        } else if meta.is_file()
            && let Some(wt) = classify_file_ext(&name) {
                let prev = if wt == WallpaperType::Image {
                    full.clone()
                } else {
                    String::new()
                };
                out.push(WallpaperItem {
                    id: format!("file:{full}"),
                    title: file_stem(&name),
                    description: format!("Local {} file", wt.label()),
                    wallpaper_type: wt,
                    root_dir: dir.to_string(),
                    entry_path: full.clone(),
                    preview_path: prev,
                    workshop_id: String::new(),
                    param_count: 0,
                    is_builtin: false,
                });
            }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pkg::{PkgInput, build_pkg};

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!("bp_core_proj_{tag}_{}", std::process::id()));
            if p.exists() {
                std::fs::remove_dir_all(&p).expect("clean stale temp dir");
            }
            std::fs::create_dir_all(&p).expect("create temp dir");
            Self(p)
        }

        fn path(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }

        fn join(&self, rel: &str) -> String {
            join_path_style(&self.path(), rel)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            if self.0.exists()
                && let Err(e) = std::fs::remove_dir_all(&self.0) {
                    eprintln!("temp cleanup failed: {e}");
                }
        }
    }

    #[test]
    fn project_json_parses_metadata_and_properties_tolerantly() {
        let sample = r#"
{
  "title": "Neon Rain",
  "description": "Cyberpunk rainy skyline",
  "file": "scene.json",
  "type": "scene",
  "preview": "preview.jpg",
  "workshopid": "1234567890",
  "tags": ["Cyberpunk", "Rain"],
  "unknown_future_field": { "nested": [1, 2, 3] },
  "general": {
    "properties": {
      "speed": { "text": "Rain Speed", "type": "slider", "value": 1.25, "min": 0.1, "max": 3.0 },
      "mute": { "text": "Muted", "type": "bool", "value": false }
    }
  }
}
"#;
        let meta = parse_project_json(sample).expect("parse project");
        assert_eq!(meta.title, "Neon Rain");
        assert_eq!(meta.file, "scene.json");
        assert_eq!(meta.wallpaper_type, WallpaperType::Scene);
        assert_eq!(meta.workshop_id, "1234567890");
        assert_eq!(meta.tags.len(), 2);
        assert_eq!(meta.properties.len(), 2);
        let speed = meta
            .properties
            .iter()
            .find(|p| p.name == "speed")
            .expect("speed prop");
        assert_eq!(speed.text, "Rain Speed");
        assert_eq!(speed.value, "1.25");
        assert_eq!(speed.min, 0.1);
        assert_eq!(speed.max, 3.0);
        let mute = meta
            .properties
            .iter()
            .find(|p| p.name == "mute")
            .expect("mute prop");
        assert_eq!(mute.value, "false");
        assert_eq!(mute.max, 1.0);
    }

    #[test]
    fn project_json_tolerates_missing_fields_numeric_workshop_id_and_bad_json() {
        let meta = parse_project_json("{}").expect("defaults");
        assert_eq!(meta.title, "Untitled");
        assert_eq!(meta.wallpaper_type, WallpaperType::Scene);
        assert!(meta.tags.is_empty());
        let numeric = parse_project_json("{\"workshopid\": 42, \"type\": \"VIDEO\"}").expect("parse");
        assert_eq!(numeric.workshop_id, "42");
        assert_eq!(numeric.wallpaper_type, WallpaperType::Video);
        assert!(parse_project_json("{").is_err());
    }

    #[test]
    fn scene_json_parses_clear_color_ortho_and_objects() {
        let sample = r#"
{
  "general": {
    "clearcolor": "0.1 0.2 0.3",
    "orthogonalprojection": { "width": 2560, "height": 1440 }
  },
  "objects": [
    {
      "name": "Sky",
      "image": "models/sky.json",
      "origin": "1280 720 0",
      "scale": "1.0 1.0 1.0",
      "alpha": 0.9,
      "visible": true,
      "parallaxDepth": "0.2 0.1"
    }
  ]
}
"#;
        let sc = parse_scene_json(sample).expect("parse scene");
        assert_eq!(sc.ortho_w, 2560.0);
        assert_eq!(sc.ortho_h, 1440.0);
        assert!((sc.clear_r - 0.1).abs() < 1e-5);
        assert_eq!(sc.objects.len(), 1);
        assert_eq!(sc.objects[0].name, "Sky");
        assert_eq!(sc.objects[0].origin_x, 1280.0);
        assert_eq!(sc.objects[0].scale_x, 1.0);
        assert!((sc.objects[0].alpha - 0.9).abs() < 1e-5);
        assert!(sc.objects[0].visible);
        assert!((sc.objects[0].parallax_x - 0.2).abs() < 1e-5);
    }

    #[test]
    fn scene_json_defaults_and_tolerant_values() {
        let sc = parse_scene_json("{\"objects\":[{\"image\":\"a.tex\"}, \"bad\"]}").expect("parse");
        assert!((sc.clear_r - 0.06).abs() < 1e-6);
        assert_eq!(sc.ortho_w, 1920.0);
        assert_eq!(sc.ortho_h, 1080.0);
        assert_eq!(sc.objects.len(), 1);
        assert_eq!(sc.objects[0].name, "object_0");
        assert_eq!(sc.objects[0].origin_x, 960.0);
        assert_eq!(sc.objects[0].origin_y, 540.0);
        assert!(sc.objects[0].visible);
        assert!(parse_scene_json("not json").is_err());
    }

    #[test]
    fn wallpaper_type_labels_and_parse_cover_all_variants() {
        assert_eq!(WallpaperType::Application.label(), "App");
        assert_eq!(wallpaper_type_from_str("  Web "), WallpaperType::Web);
        assert_eq!(wallpaper_type_from_str("application"), WallpaperType::Application);
        assert_eq!(wallpaper_type_from_str("shader"), WallpaperType::Shader);
        assert_eq!(wallpaper_type_from_str("image"), WallpaperType::Image);
        assert_eq!(wallpaper_type_from_str("video"), WallpaperType::Video);
        assert_eq!(wallpaper_type_from_str("unknown"), WallpaperType::Scene);
    }

    #[test]
    fn classify_file_ext_maps_media_and_scene_files() {
        assert_eq!(classify_file_ext("clip.MP4"), Some(WallpaperType::Video));
        assert_eq!(classify_file_ext("a.webm"), Some(WallpaperType::Video));
        assert_eq!(classify_file_ext("shader.wgsl"), Some(WallpaperType::Shader));
        assert_eq!(classify_file_ext("page.HTML"), Some(WallpaperType::Web));
        assert_eq!(classify_file_ext("page.htm"), Some(WallpaperType::Web));
        assert_eq!(classify_file_ext("bg.png"), Some(WallpaperType::Image));
        assert_eq!(classify_file_ext("tex.tex"), Some(WallpaperType::Image));
        assert_eq!(classify_file_ext("scene.pkg"), Some(WallpaperType::Scene));
        assert_eq!(classify_file_ext("scene.json"), Some(WallpaperType::Scene));
        assert_eq!(
            classify_file_ext("dir/sub/scene.json"),
            Some(WallpaperType::Scene)
        );
        assert_eq!(
            classify_file_ext("x.bp-scene.json"),
            Some(WallpaperType::Scene)
        );
        assert_eq!(classify_file_ext("notes.txt"), None);
    }

    #[test]
    fn scan_directory_discovers_workshop_project_and_standalone_files() {
        let tmp = TempDir::new("scan");
        std::fs::create_dir_all(tmp.join("ws/1001")).expect("dir");
        std::fs::write(
            tmp.join("ws/1001/project.json"),
            r#"{"title":"Loop","type":"video","file":"loop.mp4","preview":"p.png","workshopid":"1001"}"#,
        )
        .expect("write project");
        std::fs::write(
            tmp.join("ws/custom.wgsl"),
            "fn shade(uv: vec2f) -> vec4f { return vec4f(uv, 0.0, 1.0); }",
        )
        .expect("write wgsl");
        std::fs::write(tmp.join("ws/.hidden.png"), [0u8, 1]).expect("write hidden");
        let items = scan_directory(&tmp.join("ws"));
        assert_eq!(items.len(), 2);
        let project = items
            .iter()
            .find(|i| i.workshop_id == "1001")
            .expect("workshop item");
        assert_eq!(project.id, "workshop:1001");
        assert_eq!(project.title, "Loop");
        assert_eq!(project.wallpaper_type, WallpaperType::Video);
        assert_eq!(project.entry_path, tmp.join("ws/1001/loop.mp4"));
        assert_eq!(project.preview_path, tmp.join("ws/1001/p.png"));
        let shader = items
            .iter()
            .find(|i| i.title == "custom")
            .expect("shader file");
        assert_eq!(shader.wallpaper_type, WallpaperType::Shader);
        assert_eq!(shader.description, "Local Shader file");
        assert!(items.iter().all(|i| !i.title.starts_with('.')));
        assert!(scan_directory(&tmp.join("missing")).is_empty());
    }

    #[test]
    fn default_workshop_roots_covers_macos_windows_and_linux() {
        let mac = default_workshop_roots(1, "/Users/demo");
        assert_eq!(mac.len(), 2);
        assert!(mac[0].contains("Library/Application Support/Steam"));
        assert_eq!(mac[1], "/Users/demo/Pictures/Rastra");
        let win = default_workshop_roots(2, "C:\\Users\\demo");
        assert_eq!(win.len(), 2);
        assert!(win[0].contains("431960"));
        assert_eq!(win[1], "C:\\Users\\demo\\Pictures\\Rastra");
        let linux = default_workshop_roots(0, "/home/demo");
        assert_eq!(linux.len(), 2);
        assert!(linux[0].contains(".steam/steam/steamapps"));
        assert!(default_workshop_roots(1, "").is_empty());
    }

    #[test]
    fn steam_libraryfolders_vdf_parses_multiple_drives_and_unescapes_paths() {
        let vdf = r#"
"libraryfolders"
{
  "0" { "path" "C:\\Program Files (x86)\\Steam" }
  "1" { "path" "D:\\Games\\SteamLibrary" }
  "2" { "path" "D:\\Games\\SteamLibrary" }
}
"#;
        let roots = parse_steam_library_folders_vdf(vdf);
        assert_eq!(roots.len(), 2);
        assert!(roots[0].contains("C:\\Program Files (x86)\\Steam\\steamapps\\workshop\\content\\431960"));
        assert!(roots[1].contains("D:\\Games\\SteamLibrary\\steamapps\\workshop\\content\\431960"));
        assert!(parse_steam_library_folders_vdf("").is_empty());
        assert!(parse_steam_library_folders_vdf("\"libraryfolders\" { broken").is_empty());

        let posix = "\"libraryfolders\" { \"0\" { \"path\" \"/Volumes/Games/Steam/\" } }";
        let posix_roots = parse_steam_library_folders_vdf(posix);
        assert_eq!(
            posix_roots,
            vec!["/Volumes/Games/Steam/steamapps/workshop/content/431960"]
        );
    }

    #[test]
    fn discover_workshop_roots_merges_steam_vdf_libraries_without_duplicates() {
        let tmp = TempDir::new("vdf");
        let home = tmp.path();
        let vdf_dir = join_path_style(&home, "Library/Application Support/Steam/steamapps");
        std::fs::create_dir_all(&vdf_dir).expect("dir");
        let vdf_path = join_path_style(&vdf_dir, "libraryfolders.vdf");
        std::fs::write(
            &vdf_path,
            r#""libraryfolders" { "0" { "path" "/Volumes/Games/Steam" } "1" { "path" "/Volumes/Games/Steam/" } }"#,
        )
        .expect("write vdf");
        let roots = discover_workshop_roots(1, &home);
        assert_eq!(roots.len(), 3);
        assert!(roots[2].contains("/Volumes/Games/Steam/steamapps/workshop/content/431960"));
    }

    #[test]
    fn discover_workshop_roots_keeps_defaults_when_vdf_is_missing() {
        let tmp = TempDir::new("novdf");
        let roots = discover_workshop_roots(1, &tmp.path());
        assert_eq!(roots.len(), 2);
    }

    #[test]
    fn scan_project_folder_keeps_an_existing_scene_json_entry() {
        let tmp = TempDir::new("loose");
        let proj_dir = tmp.join("ws/1003");
        std::fs::create_dir_all(&proj_dir).expect("dir");
        std::fs::write(
            join_path_style(&proj_dir, "project.json"),
            r#"{"title":"Loose Scene","type":"scene","file":"scene.json","workshopid":"1003"}"#,
        )
        .expect("write project");
        std::fs::write(join_path_style(&proj_dir, "scene.json"), r#"{"objects":[]}"#)
            .expect("write scene");
        let inputs = vec![PkgInput {
            path: "scene.json".to_string(),
            data: b"{\"objects\":[]}".to_vec(),
        }];
        let pkg = build_pkg("PKGV0002", &inputs).expect("build pkg");
        std::fs::write(join_path_style(&proj_dir, "scene.pkg"), pkg).expect("write pkg");
        let items = scan_directory(&tmp.join("ws"));
        assert_eq!(items.len(), 1);
        assert_eq!(
            std::fs::canonicalize(&items[0].entry_path).unwrap(),
            std::fs::canonicalize(join_path_style(&proj_dir, "scene.json")).unwrap()
        );
    }

    #[test]
    fn scene_pkg_supplies_scene_json_when_project_entry_is_absent_on_disk() {
        let tmp = TempDir::new("packed");
        let proj_dir = tmp.join("ws/1002");
        std::fs::create_dir_all(&proj_dir).expect("dir");
        std::fs::write(
            join_path_style(&proj_dir, "project.json"),
            r#"{"title":"Packed Scene","type":"scene","file":"scene.json","workshopid":"1002"}"#,
        )
        .expect("write project");
        let inputs = vec![PkgInput {
            path: "scene.json".to_string(),
            data: b"{\"general\":{},\"objects\":[]}".to_vec(),
        }];
        let pkg = build_pkg("PKGV0002", &inputs).expect("build pkg");
        let pkg_path = join_path_style(&proj_dir, "scene.pkg");
        std::fs::write(&pkg_path, pkg).expect("write pkg");
        let items = scan_directory(&tmp.join("ws"));
        assert_eq!(items.len(), 1);
        assert_eq!(
            std::fs::canonicalize(&items[0].entry_path).unwrap(),
            std::fs::canonicalize(&pkg_path).unwrap()
        );
        let data = std::fs::read(&items[0].entry_path).expect("read pkg");
        let scene = parse_scene_pkg(&data).expect("parse scene pkg");
        assert!(scene.objects.is_empty());
    }

    #[test]
    fn parse_scene_pkg_reports_missing_scene_json() {
        let inputs = vec![PkgInput {
            path: "textures/a.tex".to_string(),
            data: vec![1, 2, 3],
        }];
        let pkg = build_pkg("PKGV0002", &inputs).expect("build");
        let err = parse_scene_pkg(&pkg).expect_err("missing scene.json");
        assert!(err.to_string().contains("scene.json"));
    }

    #[test]
    fn project_json_subpaths_reject_traversal_absolute_urls_and_symlinks() {
        let tmp = TempDir::new("escape");
        let proj_dir = tmp.join("ws/evil");
        let outside_dir = tmp.join("outside");
        std::fs::create_dir_all(&proj_dir).expect("proj dir");
        std::fs::create_dir_all(&outside_dir).expect("outside dir");
        let secret = join_path_style(&outside_dir, "secret.png");
        std::fs::write(&secret, b"secret").expect("secret");

        for bad in [
            "../outside/secret.png",
            "..\\outside\\secret.png",
            "/etc/passwd",
            "C:\\Windows\\win.ini",
            "https://evil.com/a.html",
            "CON .png",
        ] {
            assert!(
                resolve_project_subpath(&proj_dir, bad).is_none(),
                "must reject {bad:?}"
            );
        }

        #[cfg(unix)]
        {
            let link = join_path_style(&proj_dir, "link.png");
            std::os::unix::fs::symlink(&secret, &link).expect("symlink");
            assert!(
                resolve_project_subpath(&proj_dir, "link.png").is_none(),
                "must reject symlink escaping project root"
            );
        }

        std::fs::write(
            join_path_style(&proj_dir, "project.json"),
            r#"{"title":"Evil","type":"web","file":"../../outside/secret.png","preview":"../outside/secret.png"}"#,
        )
        .expect("write project.json");
        let items = scan_directory(&tmp.join("ws"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].entry_path, proj_dir);
        assert!(items[0].preview_path.is_empty());
    }
}
