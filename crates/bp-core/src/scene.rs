//! 2D scene loader/exporter/compositor (`ADR-0007`).
//! Loads Wallpaper Engine `scene.pkg`, loose `scene.json` trees, and `scene.bp-scene.json` bundles.

use std::io::Cursor;

use serde::Serialize;
use serde_json::Value;

use crate::binary::{
    MAX_IMAGE_FILE_BYTES, MAX_JSON_FILE_BYTES, MAX_PKG_FILE_BYTES, MAX_TEX_FILE_BYTES, ascii_lower,
    join_path_style, read_file_capped, read_to_string_capped, read_u32_le,
};
use crate::pkg::{parse_pkg_index, pkg_index_read, sanitize_entry_path};
use crate::tex::{
    DecodedTex, FIF_MP4, FIF_UNKNOWN, decode_tex_primary_with_budget,
    decompress_bc_to_rgba_with_budget, parse_tex_with_budget,
};

/// Maximum cumulative decoded RGBA bytes across all layers of one scene (256 MiB).
pub const SCENE_MAX_TEX_BYTES: u64 = 268_435_456;

/// Maximum number of visible image layers accepted in one scene.
pub const SCENE_MAX_LAYERS: usize = 64;

/// Maximum number of object records resolved in one scene.
pub const SCENE_MAX_OBJECTS: usize = SCENE_MAX_LAYERS * 4;

/// Maximum accepted layer width or height.
const SCENE_MAX_DIM: u32 = 16384;

/// One decoded visible 2D scene layer shared by CPU, Metal, and D3D11 renderers.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneLayer {
    pub name: String,
    pub image_path: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub origin_x: f64,
    pub origin_y: f64,
    pub size_w: f64,
    pub size_h: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub alpha: f64,
    pub color_r: f64,
    pub color_g: f64,
    pub color_b: f64,
    pub parallax_x: f64,
    pub parallax_y: f64,
    pub blend: String,
}

/// Parsed 2D scene document with decoded layers and cumulative texture accounting.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDocument {
    pub clear_r: f64,
    pub clear_g: f64,
    pub clear_b: f64,
    pub ortho_w: f64,
    pub ortho_h: f64,
    pub parallax_enabled: bool,
    pub parallax_amount: f64,
    pub layers: Vec<SceneLayer>,
    pub total_tex_bytes: u64,
}

struct ParsedScene {
    clear_r: f64,
    clear_g: f64,
    clear_b: f64,
    ortho_w: f64,
    ortho_h: f64,
    parallax_enabled: bool,
    parallax_amount: f64,
    objects: Vec<RawObject>,
}

struct RawObject {
    name: String,
    image: String,
    origin_x: f64,
    origin_y: f64,
    size_w: f64,
    size_h: f64,
    scale_x: f64,
    scale_y: f64,
    alpha: f64,
    color_r: f64,
    color_g: f64,
    color_b: f64,
    parallax_x: f64,
    parallax_y: f64,
    blend: String,
}

struct ResolvedTexture {
    path: String,
    blend: String,
}

fn scene_path_parent(path: &str) -> String {
    let bytes = path.as_bytes();
    let windows_style = path.contains('\\') || (bytes.len() >= 2 && bytes.get(1) == Some(&b':'));
    let mut sep_idx = None;
    for i in (0..bytes.len()).rev() {
        if bytes[i] == b'/' || bytes[i] == b'\\' {
            sep_idx = Some(i);
            break;
        }
    }
    match sep_idx {
        None => String::new(),
        Some(0) => "/".to_string(),
        Some(i) => {
            if windows_style && i == 2 && bytes.get(1) == Some(&b':') {
                path[..3].to_string()
            } else {
                path[..i].to_string()
            }
        }
    }
}

fn parse_json_value(text: &str, label: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|_| format!("invalid JSON in {label}"))
}

fn val_f64(v: &Value, def: f64) -> f64 {
    if let Some(n) = v.as_f64() {
        return if n.is_finite() { n } else { def };
    }
    if let Some(s) = v.as_str() {
        return s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(def);
    }
    def
}

fn val_bool(v: &Value, def: bool) -> bool {
    if let Some(b) = v.as_bool() {
        return b;
    }
    if let Some(s) = v.as_str() {
        let low = ascii_lower(s.trim());
        if low == "true" || low == "1" {
            return true;
        }
        if low == "false" || low == "0" {
            return false;
        }
    }
    def
}

fn parse_pair_str(s: &str, dx: f64, dy: f64) -> (f64, f64) {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 2 {
        return (dx, dy);
    }
    let x = parts[0]
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(dx);
    let y = parts[1]
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(dy);
    (x, y)
}

fn parse_triple_str(s: &str, dr: f64, dg: f64, db: f64) -> (f64, f64, f64) {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 3 {
        return (dr, dg, db);
    }
    let r = parts[0]
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(dr);
    let g = parts[1]
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(dg);
    let b = parts[2]
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(db);
    (r, g, b)
}

fn val_pair(v: &Value, dx: f64, dy: f64) -> (f64, f64) {
    if let Some(s) = v.as_str() {
        return parse_pair_str(s, dx, dy);
    }
    if let Some(arr) = v.as_array() {
        let x = arr.first().map(|a| val_f64(a, dx)).unwrap_or(dx);
        let y = arr.get(1).map(|a| val_f64(a, dy)).unwrap_or(dy);
        return (x, y);
    }
    (dx, dy)
}

fn val_triple(v: &Value, dr: f64, dg: f64, db: f64) -> (f64, f64, f64) {
    if let Some(s) = v.as_str() {
        return parse_triple_str(s, dr, dg, db);
    }
    if let Some(arr) = v.as_array() {
        let r = arr.first().map(|a| val_f64(a, dr)).unwrap_or(dr);
        let g = arr.get(1).map(|a| val_f64(a, dg)).unwrap_or(dg);
        let b = arr.get(2).map(|a| val_f64(a, db)).unwrap_or(db);
        return (r, g, b);
    }
    (dr, dg, db)
}

fn normalize_blend_tolerant(s: &str) -> String {
    let low = ascii_lower(s.trim());
    if low == "additive" {
        "additive".to_string()
    } else {
        "normal".to_string()
    }
}

fn normalize_blend_strict(s: &str) -> Result<String, String> {
    let low = ascii_lower(s.trim());
    if low == "normal" {
        return Ok("normal".to_string());
    }
    if low == "additive" {
        return Ok("additive".to_string());
    }
    Err(format!("unsupported scene blend mode: {s}"))
}

fn parse_scene_doc(text: &str) -> Result<ParsedScene, String> {
    let root = parse_json_value(text, "scene.json")?;
    if !root.is_object() {
        return Err("scene.json root must be a JSON object".to_string());
    }

    let mut clear_r: f64 = 0.06;
    let mut clear_g: f64 = 0.07;
    let mut clear_b: f64 = 0.11;
    let mut ortho_w: f64 = 1920.0;
    let mut ortho_h: f64 = 1080.0;
    let mut parallax_enabled = true;
    let mut parallax_amount: f64 = 0.5;

    if let Some(general) = root.get("general").and_then(Value::as_object) {
        if let Some(cc) = general.get("clearcolor") {
            let (r, g, b) = val_triple(cc, clear_r, clear_g, clear_b);
            clear_r = r;
            clear_g = g;
            clear_b = b;
        }
        if let Some(op) = general
            .get("orthogonalprojection")
            .and_then(Value::as_object)
        {
            if let Some(wv) = op.get("width") {
                let w = val_f64(wv, ortho_w);
                if w > 0.0 {
                    ortho_w = w;
                }
            }
            if let Some(hv) = op.get("height") {
                let h = val_f64(hv, ortho_h);
                if h > 0.0 {
                    ortho_h = h;
                }
            }
        }
        if let Some(pv) = general.get("parallax").and_then(Value::as_object) {
            if let Some(ev) = pv.get("enabled") {
                parallax_enabled = val_bool(ev, parallax_enabled);
            }
            if let Some(av) = pv.get("amount") {
                let a = val_f64(av, parallax_amount);
                if a >= 0.0 {
                    parallax_amount = a;
                }
            }
        }
    }

    let mut objects: Vec<RawObject> = Vec::new();
    if let Some(objs) = root.get("objects").and_then(Value::as_array) {
        if objs.len() > SCENE_MAX_OBJECTS {
            return Err(format!(
                "scene object count {} exceeds limit {SCENE_MAX_OBJECTS}",
                objs.len()
            ));
        }
        for (i, obj) in objs.iter().enumerate() {
            let Some(map) = obj.as_object() else {
                continue;
            };
            let visible = map
                .get("visible")
                .map(|v| val_bool(v, true))
                .unwrap_or(true);
            if !visible {
                continue;
            }
            let name = map
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("object_{i}"));
            let image = map
                .get("image")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if image.trim().is_empty() {
                continue;
            }
            let (ox, oy) = map
                .get("origin")
                .map(|v| val_pair(v, ortho_w * 0.5, ortho_h * 0.5))
                .unwrap_or((ortho_w * 0.5, ortho_h * 0.5));
            let (size_w, size_h) = map
                .get("size")
                .map(|v| val_pair(v, 0.0, 0.0))
                .unwrap_or((0.0, 0.0));
            let (scale_x, scale_y) = map
                .get("scale")
                .map(|v| val_pair(v, 1.0, 1.0))
                .unwrap_or((1.0, 1.0));
            let alpha = map.get("alpha").map(|v| val_f64(v, 1.0)).unwrap_or(1.0);
            let (color_r, color_g, color_b) = map
                .get("color")
                .map(|v| val_triple(v, 1.0, 1.0, 1.0))
                .unwrap_or((1.0, 1.0, 1.0));
            let (parallax_x, parallax_y) = map
                .get("parallaxDepth")
                .map(|v| val_pair(v, 0.0, 0.0))
                .unwrap_or((0.0, 0.0));
            let blend = match map.get("blending").and_then(Value::as_str) {
                Some(s) => normalize_blend_tolerant(s),
                None => String::new(),
            };
            objects.push(RawObject {
                name,
                image,
                origin_x: ox,
                origin_y: oy,
                size_w,
                size_h,
                scale_x,
                scale_y,
                alpha,
                color_r,
                color_g,
                color_b,
                parallax_x,
                parallax_y,
                blend,
            });
        }
    }
    Ok(ParsedScene {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        objects,
    })
}

fn sanitize_scene_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("empty scene asset path".to_string());
    }
    sanitize_entry_path(raw).map_err(|e| format!("unsafe scene asset path: {}", e.msg))
}

fn pkg_read_text(
    idx: &crate::pkg::PkgIndex,
    data: &[u8],
    raw_path: &str,
) -> Result<String, String> {
    let path = sanitize_scene_path(raw_path)?;
    let payload = pkg_index_read(idx, data, &path)
        .ok_or_else(|| format!("scene.pkg missing entry: {path}"))?;
    if payload.len() as u64 > MAX_JSON_FILE_BYTES {
        return Err(format!(
            "scene.pkg entry exceeds size cap ({MAX_JSON_FILE_BYTES} bytes): {path}"
        ));
    }
    let text = std::str::from_utf8(payload)
        .map_err(|_| format!("scene.pkg entry is not valid UTF-8: {path}"))?;
    Ok(text.to_string())
}

fn resolve_contained_path(base_dir: &str, rel_path: &str) -> Result<String, String> {
    let path = sanitize_scene_path(rel_path)?;
    let eff_base = if base_dir.is_empty() { "." } else { base_dir };
    let full = if base_dir.is_empty() {
        path.clone()
    } else {
        join_path_style(base_dir, &path)
    };
    let canon_base = std::fs::canonicalize(eff_base)
        .map_err(|_| format!("scene base directory unreadable: {eff_base}"))?;
    let canon_full = std::fs::canonicalize(&full)
        .map_err(|_| format!("scene file missing or unreadable: {path}"))?;
    if !canon_full.starts_with(&canon_base) {
        return Err(format!("scene path escapes base directory: {path}"));
    }
    Ok(crate::binary::strip_win_verbatim(&canon_full))
}

fn dir_read_text(base_dir: &str, raw_path: &str) -> Result<String, String> {
    let full = resolve_contained_path(base_dir, raw_path)?;
    read_to_string_capped(&full, MAX_JSON_FILE_BYTES)
        .map_err(|e| format!("scene file unreadable ({raw_path}): {e}"))
}

fn texture_field(root: &Value) -> String {
    if let Some(s) = root.get("texture").and_then(Value::as_str) {
        return s.to_string();
    }
    if let Some(arr) = root.get("textures").and_then(Value::as_array)
        && let Some(s) = arr.first().and_then(Value::as_str)
    {
            return s.to_string();
        }
    String::new()
}

fn extract_model_refs(text: &str, label: &str) -> Result<(String, String), String> {
    let root = parse_json_value(text, label)?;
    if !root.is_object() {
        return Err(format!("scene model must be a JSON object: {label}"));
    }
    let material = root
        .get("material")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let tex = texture_field(&root);
    Ok((material, tex))
}

fn extract_material_refs(text: &str, label: &str) -> Result<(String, String), String> {
    let root = parse_json_value(text, label)?;
    if !root.is_object() {
        return Err(format!("scene material must be a JSON object: {label}"));
    }
    let mut tex = texture_field(&root);
    let mut blend = String::new();
    if let Some(passes) = root.get("passes").and_then(Value::as_array) {
        for pass in passes {
            if !pass.is_object() {
                continue;
            }
            let ptex = texture_field(pass);
            if !ptex.is_empty() {
                tex = ptex;
                blend = pass
                    .get("blending")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                break;
            }
        }
    }
    Ok((tex, blend))
}

fn resolve_pkg_object(
    idx: &crate::pkg::PkgIndex,
    data: &[u8],
    obj: &RawObject,
) -> Result<ResolvedTexture, String> {
    let raw_img = obj.image.trim();
    if raw_img.is_empty() {
        return Ok(ResolvedTexture {
            path: String::new(),
            blend: normalize_blend_tolerant(&obj.blend),
        });
    }
    let img_path = sanitize_scene_path(raw_img)?;
    let low = ascii_lower(&img_path);
    let mut tex_path = String::new();
    let mut mat_blend = String::new();
    if low.ends_with(".json") {
        let model_text = pkg_read_text(idx, data, &img_path)?;
        let (mat_raw, direct_tex) = extract_model_refs(&model_text, &img_path)?;
        if !direct_tex.is_empty() {
            tex_path = sanitize_scene_path(&direct_tex)?;
        }
        if tex_path.is_empty() && !mat_raw.is_empty() {
            let mat_path = sanitize_scene_path(&mat_raw)?;
            let mat_text = pkg_read_text(idx, data, &mat_path)?;
            let (mat_tex, b) = extract_material_refs(&mat_text, &mat_path)?;
            if !mat_tex.is_empty() {
                tex_path = sanitize_scene_path(&mat_tex)?;
            }
            mat_blend = b;
        }
    } else {
        tex_path = img_path;
    }
    let blend = if !obj.blend.is_empty() {
        normalize_blend_tolerant(&obj.blend)
    } else if !mat_blend.is_empty() {
        normalize_blend_tolerant(&mat_blend)
    } else {
        "normal".to_string()
    };
    Ok(ResolvedTexture {
        path: tex_path,
        blend,
    })
}

fn resolve_dir_object(base_dir: &str, obj: &RawObject) -> Result<ResolvedTexture, String> {
    let raw_img = obj.image.trim();
    if raw_img.is_empty() {
        return Ok(ResolvedTexture {
            path: String::new(),
            blend: normalize_blend_tolerant(&obj.blend),
        });
    }
    let img_path = sanitize_scene_path(raw_img)?;
    let low = ascii_lower(&img_path);
    let mut tex_path = String::new();
    let mut mat_blend = String::new();
    if low.ends_with(".json") {
        let model_text = dir_read_text(base_dir, &img_path)?;
        let (mat_raw, direct_tex) = extract_model_refs(&model_text, &img_path)?;
        if !direct_tex.is_empty() {
            tex_path = sanitize_scene_path(&direct_tex)?;
        }
        if tex_path.is_empty() && !mat_raw.is_empty() {
            let mat_path = sanitize_scene_path(&mat_raw)?;
            let mat_text = dir_read_text(base_dir, &mat_path)?;
            let (mat_tex, b) = extract_material_refs(&mat_text, &mat_path)?;
            if !mat_tex.is_empty() {
                tex_path = sanitize_scene_path(&mat_tex)?;
            }
            mat_blend = b;
        }
    } else {
        tex_path = img_path;
    }
    let blend = if !obj.blend.is_empty() {
        normalize_blend_tolerant(&obj.blend)
    } else if !mat_blend.is_empty() {
        normalize_blend_tolerant(&mat_blend)
    } else {
        "normal".to_string()
    };
    Ok(ResolvedTexture {
        path: tex_path,
        blend,
    })
}

fn read_u32_be_at(data: &[u8], pos: usize) -> u32 {
    if pos + 4 > data.len() {
        return 0;
    }
    u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]])
}

fn read_u16_be_at(data: &[u8], pos: usize) -> u16 {
    if pos + 2 > data.len() {
        return 0;
    }
    u16::from_be_bytes([data[pos], data[pos + 1]])
}

fn precheck_tex_dims(bytes: &[u8], path: &str) -> Result<(u32, u32), String> {
    if bytes.len() < 46 {
        return Err(format!("truncated tex header: {path}"));
    }
    let w = read_u32_le(bytes, 26).map_err(|_| format!("truncated tex header: {path}"))?;
    let h = read_u32_le(bytes, 30).map_err(|_| format!("truncated tex header: {path}"))?;
    Ok((w, h))
}

fn precheck_png_dims(bytes: &[u8], path: &str) -> Result<(u32, u32), String> {
    if bytes.len() < 24 {
        return Err(format!("truncated PNG header: {path}"));
    }
    const PNG_SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes[..8] != PNG_SIG {
        return Err(format!("invalid PNG signature: {path}"));
    }
    if &bytes[12..16] != b"IHDR" {
        return Err(format!("PNG missing IHDR chunk: {path}"));
    }
    let w = read_u32_be_at(bytes, 16);
    let h = read_u32_be_at(bytes, 20);
    Ok((w, h))
}

fn precheck_jpeg_dims(bytes: &[u8], path: &str) -> Result<(u32, u32), String> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err(format!("invalid JPEG header: {path}"));
    }
    let mut pos: usize = 2;
    while pos + 1 < bytes.len() {
        if bytes[pos] != 0xFF {
            pos += 1;
            continue;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if pos + 2 > bytes.len() {
            break;
        }
        let seg_len = read_u16_be_at(bytes, pos) as usize;
        if seg_len < 2 {
            break;
        }
        let is_sof =
            (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC;
        if is_sof {
            if pos + 7 > bytes.len() {
                break;
            }
            let h = read_u16_be_at(bytes, pos + 3) as u32;
            let w = read_u16_be_at(bytes, pos + 5) as u32;
            return Ok((w, h));
        }
        if pos + seg_len > bytes.len() {
            break;
        }
        pos += seg_len;
    }
    Err(format!("JPEG SOF marker not found: {path}"))
}

fn check_tex_budget(w: u32, h: u32, total_so_far: u64, path: &str) -> Result<u64, String> {
    if w == 0 || h == 0 {
        return Err(format!("invalid texture dimensions {w}x{h}: {path}"));
    }
    if w > SCENE_MAX_DIM || h > SCENE_MAX_DIM {
        return Err(format!(
            "texture dimensions {w}x{h} exceed limit {SCENE_MAX_DIM}: {path}"
        ));
    }
    let wu = w as u64;
    let hu = h as u64;
    if wu > SCENE_MAX_TEX_BYTES / 4 / hu {
        return Err(format!(
            "texture dimensions {w}x{h} exceed scene byte budget: {path}"
        ));
    }
    let need = wu * hu * 4;
    if total_so_far > SCENE_MAX_TEX_BYTES {
        return Err(format!(
            "scene texture budget exceeded at {path}: need {need}, remaining 0"
        ));
    }
    let remaining = SCENE_MAX_TEX_BYTES - total_so_far;
    if need > remaining {
        return Err(format!(
            "scene texture budget exceeded at {path}: need {need}, remaining {remaining}"
        ));
    }
    Ok(need)
}

fn decode_encoded_bytes(
    bytes: &[u8],
    path: &str,
    total_so_far: u64,
) -> Result<(u32, u32, Vec<u8>), String> {
    let low = ascii_lower(path);
    let dims = if low.ends_with(".png") {
        precheck_png_dims(bytes, path)?
    } else if low.ends_with(".jpg") || low.ends_with(".jpeg") {
        precheck_jpeg_dims(bytes, path)?
    } else if bytes.len() >= 8 && bytes[..4] == [0x89, 0x50, 0x4E, 0x47] {
        precheck_png_dims(bytes, path)?
    } else if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        precheck_jpeg_dims(bytes, path)?
    } else {
        return Err(format!("unsupported encoded scene texture format: {path}"));
    };
    let (w, h) = dims;
    let need = check_tex_budget(w, h, total_so_far, path)?;
    let remaining = SCENE_MAX_TEX_BYTES.saturating_sub(total_so_far);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| format!("invalid encoded scene texture format: {path}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(SCENE_MAX_DIM);
    limits.max_image_height = Some(SCENE_MAX_DIM);
    limits.max_alloc = Some(remaining);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| match e {
        image::ImageError::Unsupported(_) => {
            format!("unsupported encoded scene texture: {path}")
        }
        _ => format!("invalid encoded scene texture: {path}"),
    })?;
    let rgba = img.into_rgba8();
    if rgba.width() != w || rgba.height() != h {
        return Err(format!("decoded scene texture dimensions mismatch: {path}"));
    }
    let pixels = rgba.into_raw();
    if pixels.len() as u64 != need {
        return Err(format!("decoded scene texture byte size mismatch: {path}"));
    }
    Ok((w, h, pixels))
}

fn decode_scene_texture(
    bytes: &[u8],
    path: &str,
    total_so_far: u64,
) -> Result<(u32, u32, Vec<u8>), String> {
    let low = ascii_lower(path);
    if low.ends_with(".tex") {
        let (tw, th) = precheck_tex_dims(bytes, path)?;
        // Fast reject on non-zero header dims before LZ4 decompression; real mipmap dimensions
        // are always re-validated below before any RGBA decode allocation.
        if tw != 0 && th != 0 {
            let _pre = check_tex_budget(tw, th, total_so_far, path)?;
        }
        let remaining_u64 = SCENE_MAX_TEX_BYTES.saturating_sub(total_so_far);
        let remaining = usize::try_from(remaining_u64).unwrap_or(usize::MAX);
        let tex = parse_tex_with_budget(bytes, remaining)
            .map_err(|e| format!("invalid tex {path}: {}", e.msg))?;
        let mip = tex
            .images
            .first()
            .and_then(|img| img.mipmaps.first())
            .ok_or_else(|| format!("tex decode failed {path}: tex file has no mipmaps"))?;
        if tex.image_format == FIF_MP4 {
            return Err(format!("video texture unsupported in scene layer: {path}"));
        }
        if tex.image_format != FIF_UNKNOWN {
            // Decode directly from the parsed mip slice without cloning up to 64 MiB.
            return decode_encoded_bytes(&mip.bytes, path, total_so_far);
        }
        // Enforce the cumulative 256 MiB RGBA budget against real mip dims BEFORE decoding.
        let expected_need = check_tex_budget(mip.width, mip.height, total_so_far, path)?;
        let decoded = decode_tex_primary_with_budget(&tex, remaining_u64)
            .map_err(|e| format!("tex decode failed {path}: {}", e.msg))?;
        match decoded {
            DecodedTex::Rgba {
                width,
                height,
                pixels,
            } => {
                if pixels.len() as u64 != expected_need {
                    return Err(format!("tex RGBA byte size mismatch: {path}"));
                }
                Ok((width, height, pixels))
            }
            DecodedTex::EncodedImage { bytes: enc, .. } => {
                decode_encoded_bytes(&enc, path, total_so_far)
            }
            DecodedTex::VideoMp4 { .. } => {
                Err(format!("video texture unsupported in scene layer: {path}"))
            }
            DecodedTex::CompressedBc {
                format,
                width,
                height,
                blocks,
            } => {
                let need = check_tex_budget(width, height, total_so_far, path)?;
                let pixels =
                    decompress_bc_to_rgba_with_budget(format, width, height, &blocks, remaining_u64)
                        .map_err(|e| format!("tex decode failed {path}: {}", e.msg))?;
                if pixels.len() as u64 != need {
                    return Err(format!("tex RGBA byte size mismatch: {path}"));
                }
                Ok((width, height, pixels))
            }
        }
    } else if low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") {
        decode_encoded_bytes(bytes, path, total_so_far)
    } else {
        Err(format!("unsupported scene texture format: {path}"))
    }
}

fn build_layer(
    obj: &RawObject,
    path: &str,
    blend: &str,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
) -> SceneLayer {
    SceneLayer {
        name: obj.name.clone(),
        image_path: path.to_string(),
        width: w,
        height: h,
        rgba,
        origin_x: obj.origin_x,
        origin_y: obj.origin_y,
        size_w: obj.size_w,
        size_h: obj.size_h,
        scale_x: obj.scale_x,
        scale_y: obj.scale_y,
        alpha: obj.alpha,
        color_r: obj.color_r,
        color_g: obj.color_g,
        color_b: obj.color_b,
        parallax_x: obj.parallax_x,
        parallax_y: obj.parallax_y,
        blend: blend.to_string(),
    }
}

/// Load a 2D scene from a Wallpaper Engine `.pkg` buffer using zero-copy index reads.
pub fn load_scene_from_pkg(pkg_bytes: &[u8]) -> Result<SceneDocument, String> {
    let idx = parse_pkg_index(pkg_bytes).map_err(|e| format!("invalid scene pkg: {}", e.msg))?;
    let scene_payload = pkg_index_read(&idx, pkg_bytes, "scene.json")
        .ok_or_else(|| "scene.pkg has no scene.json".to_string())?;
    let scene_text = std::str::from_utf8(scene_payload)
        .map_err(|_| "scene.json is not valid UTF-8".to_string())?;
    let parsed = parse_scene_doc(scene_text)?;
    let ParsedScene {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        objects,
    } = parsed;
    let mut layers: Vec<SceneLayer> = Vec::new();
    let mut total: u64 = 0;
    if objects.len() > SCENE_MAX_OBJECTS {
        return Err(format!(
            "scene object count exceeds limit {SCENE_MAX_OBJECTS}"
        ));
    }
    for obj in objects {
        let res = resolve_pkg_object(&idx, pkg_bytes, &obj)?;
        if res.path.is_empty() {
            continue;
        }
        if layers.len() >= SCENE_MAX_LAYERS {
            return Err(format!(
                "scene layer count exceeds limit {SCENE_MAX_LAYERS}"
            ));
        }
        let tex_bytes = pkg_index_read(&idx, pkg_bytes, &res.path)
            .ok_or_else(|| format!("scene.pkg missing texture: {}", res.path))?;
        let (w, h, rgba) = decode_scene_texture(tex_bytes, &res.path, total)?;
        let need = w as u64 * h as u64 * 4;
        total += need;
        layers.push(build_layer(&obj, &res.path, &res.blend, w, h, rgba));
    }
    Ok(SceneDocument {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        layers,
        total_tex_bytes: total,
    })
}

fn load_scene_from_dir_text(scene_text: &str, base_dir: &str) -> Result<SceneDocument, String> {
    let parsed = parse_scene_doc(scene_text)?;
    let ParsedScene {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        objects,
    } = parsed;
    let mut layers: Vec<SceneLayer> = Vec::new();
    let mut total: u64 = 0;
    if objects.len() > SCENE_MAX_OBJECTS {
        return Err(format!(
            "scene object count exceeds limit {SCENE_MAX_OBJECTS}"
        ));
    }
    for obj in objects {
        let res = resolve_dir_object(base_dir, &obj)?;
        if res.path.is_empty() {
            continue;
        }
        if layers.len() >= SCENE_MAX_LAYERS {
            return Err(format!(
                "scene layer count exceeds limit {SCENE_MAX_LAYERS}"
            ));
        }
        let full = resolve_contained_path(base_dir, &res.path)?;
        let low_path = ascii_lower(&res.path);
        let read_cap = if low_path.ends_with(".png")
            || low_path.ends_with(".jpg")
            || low_path.ends_with(".jpeg")
        {
            MAX_IMAGE_FILE_BYTES
        } else {
            MAX_TEX_FILE_BYTES
        };
        let tex_bytes = read_file_capped(&full, read_cap)
            .map_err(|e| format!("scene texture missing or unreadable ({}): {e}", res.path))?;
        let (w, h, rgba) = decode_scene_texture(&tex_bytes, &res.path, total)?;
        let need = w as u64 * h as u64 * 4;
        total += need;
        layers.push(build_layer(&obj, &res.path, &res.blend, w, h, rgba));
    }
    Ok(SceneDocument {
        clear_r,
        clear_g,
        clear_b,
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        layers,
        total_tex_bytes: total,
    })
}

fn layer_file_name(index: usize) -> String {
    if index < 10 {
        format!("layer_0{index}.png")
    } else {
        format!("layer_{index}.png")
    }
}

fn validate_bundle_layer_file(file: &str) -> Result<String, String> {
    if file.as_bytes().contains(&0) {
        return Err("NUL byte in scene bundle layer file".to_string());
    }
    if !file.starts_with("layer_") || !file.ends_with(".png") {
        return Err(format!("invalid scene bundle layer file: {file}"));
    }
    if file.len() <= 10 {
        return Err(format!("invalid scene bundle layer file: {file}"));
    }
    let mid_len = file.len() - 10;
    for i in 0..mid_len {
        let ch = file.as_bytes()[6 + i];
        if !ch.is_ascii_digit() {
            return Err(format!("invalid scene bundle layer file: {file}"));
        }
    }
    Ok(file.to_string())
}

#[derive(Serialize)]
struct BundleLayerOut<'a> {
    file: String,
    width: u32,
    height: u32,
    origin: [f64; 2],
    size: [f64; 2],
    scale: [f64; 2],
    alpha: f64,
    color: [f64; 3],
    parallax: [f64; 2],
    blend: &'a str,
}

#[derive(Serialize)]
struct BundleOut<'a> {
    v: u32,
    clear: [f64; 3],
    ortho: [f64; 2],
    parallax_enabled: bool,
    parallax_amount: f64,
    layers: Vec<BundleLayerOut<'a>>,
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Serialize a scene into the `scene.bp-scene.json` v1 bundle schema.
pub fn serialize_scene_bundle_json(scene: &SceneDocument) -> String {
    let mut layers = Vec::with_capacity(scene.layers.len());
    for (i, layer) in scene.layers.iter().enumerate() {
        layers.push(BundleLayerOut {
            file: layer_file_name(i),
            width: layer.width,
            height: layer.height,
            origin: [finite(layer.origin_x), finite(layer.origin_y)],
            size: [finite(layer.size_w), finite(layer.size_h)],
            scale: [finite(layer.scale_x), finite(layer.scale_y)],
            alpha: finite(layer.alpha),
            color: [
                finite(layer.color_r),
                finite(layer.color_g),
                finite(layer.color_b),
            ],
            parallax: [finite(layer.parallax_x), finite(layer.parallax_y)],
            blend: if layer.blend.is_empty() {
                "normal"
            } else {
                layer.blend.as_str()
            },
        });
    }
    let bundle = BundleOut {
        v: 1,
        clear: [
            finite(scene.clear_r),
            finite(scene.clear_g),
            finite(scene.clear_b),
        ],
        ortho: [finite(scene.ortho_w), finite(scene.ortho_h)],
        parallax_enabled: scene.parallax_enabled,
        parallax_amount: finite(scene.parallax_amount),
        layers,
    };
    serde_json::to_string(&bundle).unwrap_or_else(|_| String::from("{}"))
}

/// Parse and validate a `scene.bp-scene.json` v1 bundle (metadata only; pixels load separately).
pub fn parse_scene_bundle_json(json: &str) -> Result<SceneDocument, String> {
    if json.len() > 1_048_576 {
        return Err("scene bundle JSON exceeds 1 MiB".to_string());
    }
    let root = parse_json_value(json, "scene.bp-scene.json")?;
    if !root.is_object() {
        return Err("scene bundle root must be a JSON object".to_string());
    }

    let version_ok = match root.get("v") {
        Some(v) => v.as_u64() == Some(1) || v.as_f64() == Some(1.0),
        None => false,
    };
    if !version_ok {
        return Err("unsupported scene bundle version (expected v=1)".to_string());
    }

    let clear_arr = root
        .get("clear")
        .and_then(Value::as_array)
        .ok_or_else(|| "scene bundle missing clear color array".to_string())?;
    let mut clear = [0.0f64; 3];
    for (i, slot) in clear.iter_mut().enumerate() {
        if let Some(v) = clear_arr.get(i) {
            *slot = val_f64(v, 0.0);
        }
    }

    let ortho_arr = root
        .get("ortho")
        .and_then(Value::as_array)
        .ok_or_else(|| "scene bundle missing ortho array".to_string())?;
    let mut ortho_w: f64 = 1920.0;
    let mut ortho_h: f64 = 1080.0;
    if let Some(v) = ortho_arr.first() {
        ortho_w = val_f64(v, ortho_w);
    }
    if let Some(v) = ortho_arr.get(1) {
        ortho_h = val_f64(v, ortho_h);
    }
    if ortho_w.is_nan() || ortho_w <= 0.0 || ortho_h.is_nan() || ortho_h <= 0.0 {
        return Err("scene bundle ortho dimensions must be positive".to_string());
    }

    let parallax_enabled = match root.get("parallax_enabled") {
        Some(v) => v
            .as_bool()
            .ok_or_else(|| "scene bundle parallax_enabled must be a boolean".to_string())?,
        None => true,
    };
    let parallax_amount = match root.get("parallax_amount") {
        Some(v) => v
            .as_f64()
            .ok_or_else(|| "scene bundle parallax_amount must be a number".to_string())?,
        None => 0.5,
    };

    let layers_arr = root
        .get("layers")
        .and_then(Value::as_array)
        .ok_or_else(|| "scene bundle missing layers array".to_string())?;
    if layers_arr.len() > SCENE_MAX_LAYERS {
        return Err(format!(
            "scene layer count {} exceeds limit {SCENE_MAX_LAYERS}",
            layers_arr.len()
        ));
    }
    let mut layers: Vec<SceneLayer> = Vec::with_capacity(layers_arr.len());
    let mut total: u64 = 0;
    for (i, layer_val) in layers_arr.iter().enumerate() {
        let Some(layer) = layer_val.as_object() else {
            return Err(format!("scene bundle layer {i} must be a JSON object"));
        };
        let file = layer
            .get("file")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let file_ok = validate_bundle_layer_file(&file)?;
        let wf = layer.get("width").map(|v| val_f64(v, 0.0)).unwrap_or(0.0);
        let hf = layer.get("height").map(|v| val_f64(v, 0.0)).unwrap_or(0.0);
        if wf.is_nan()
            || hf.is_nan()
            || wf <= 0.0
            || hf <= 0.0
            || wf != wf.floor()
            || hf != hf.floor()
        {
            return Err(format!(
                "scene bundle layer has invalid dimensions: {file_ok}"
            ));
        }
        if wf > 4_294_967_295.0 || hf > 4_294_967_295.0 {
            return Err(format!("scene bundle layer dimensions overflow: {file_ok}"));
        }
        let w = wf as u32;
        let h = hf as u32;
        let need = check_tex_budget(w, h, total, &file_ok)?;
        total += need;
        let (ox, oy) = layer
            .get("origin")
            .map(|v| val_pair(v, ortho_w * 0.5, ortho_h * 0.5))
            .unwrap_or((ortho_w * 0.5, ortho_h * 0.5));
        let (size_w, size_h) = layer
            .get("size")
            .map(|v| val_pair(v, 0.0, 0.0))
            .unwrap_or((0.0, 0.0));
        let (scale_x, scale_y) = layer
            .get("scale")
            .map(|v| val_pair(v, 1.0, 1.0))
            .unwrap_or((1.0, 1.0));
        let alpha = layer.get("alpha").map(|v| val_f64(v, 1.0)).unwrap_or(1.0);
        let (color_r, color_g, color_b) = layer
            .get("color")
            .map(|v| val_triple(v, 1.0, 1.0, 1.0))
            .unwrap_or((1.0, 1.0, 1.0));
        let (parallax_x, parallax_y) = layer
            .get("parallax")
            .map(|v| val_pair(v, 0.0, 0.0))
            .unwrap_or((0.0, 0.0));
        let mut blend = "normal".to_string();
        if let Some(s) = layer.get("blend").and_then(Value::as_str) {
            blend = normalize_blend_strict(s)?;
        }
        layers.push(SceneLayer {
            name: file_ok.clone(),
            image_path: file_ok,
            width: w,
            height: h,
            rgba: Vec::new(),
            origin_x: ox,
            origin_y: oy,
            size_w,
            size_h,
            scale_x,
            scale_y,
            alpha,
            color_r,
            color_g,
            color_b,
            parallax_x,
            parallax_y,
            blend,
        });
    }

    Ok(SceneDocument {
        clear_r: clear[0],
        clear_g: clear[1],
        clear_b: clear[2],
        ortho_w,
        ortho_h,
        parallax_enabled,
        parallax_amount,
        layers,
        total_tex_bytes: total,
    })
}

#[cfg(unix)]
fn create_dir_0700(dir: &str) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn create_dir_0700(dir: &str) -> std::io::Result<()> {
    std::fs::create_dir(dir)
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8], file: &str) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| format!("failed to encode scene layer PNG: {file}"))?;
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|_| format!("failed to encode scene layer PNG: {file}"))?;
    Ok(cursor.into_inner())
}

/// Write flat `layer_NN.png` files plus `scene.bp-scene.json` into `cache_dir` (0700 when created).
pub fn export_scene_bundle(scene: &SceneDocument, cache_dir: &str) -> Result<String, String> {
    let dir = cache_dir.trim();
    if dir.is_empty() {
        return Err("empty scene bundle cache dir".to_string());
    }
    if scene.layers.len() > SCENE_MAX_LAYERS {
        return Err(format!(
            "scene layer count exceeds limit {SCENE_MAX_LAYERS}"
        ));
    }
    let exists = match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.is_dir() {
                return Err(format!(
                    "scene cache path is not a regular directory: {dir}"
                ));
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err(format!("scene cache path unreadable: {dir}")),
    };
    if !exists {
        let parent = scene_path_parent(dir);
        if !parent.is_empty() {
            std::fs::create_dir_all(&parent)
                .map_err(|_| format!("failed to create scene cache parent: {parent}"))?;
        }
        create_dir_0700(dir)
            .map_err(|_| format!("failed to create 0700 scene cache dir: {dir}"))?;
    }
    let dir_path = std::path::Path::new(dir);

    for (i, layer) in scene.layers.iter().enumerate() {
        let file = layer_file_name(i);
        let need = (layer.width as u64)
            .checked_mul(layer.height as u64)
            .and_then(|v| v.checked_mul(4));
        if need != Some(layer.rgba.len() as u64) {
            return Err(format!("scene layer pixel buffer size mismatch: {file}"));
        }
        let png = encode_rgba_png(layer.width, layer.height, &layer.rgba, &file)?;
        crate::pkg::write_contained_file(dir_path, &file, |f| {
            use std::io::Write;
            f.write_all(&png)
        })
        .map_err(|_| format!("failed to write scene layer PNG: {file}"))?;
    }
    let json = serialize_scene_bundle_json(scene);
    let json_path = join_path_style(dir, "scene.bp-scene.json");
    crate::pkg::write_contained_file(dir_path, "scene.bp-scene.json", |f| {
        use std::io::Write;
        f.write_all(json.as_bytes())
    })
    .map_err(|_| format!("failed to write scene bundle JSON: {json_path}"))?;
    Ok(json_path)
}

fn load_scene_bundle_from_path(path: &str) -> Result<SceneDocument, String> {
    let text = read_to_string_capped(path, MAX_JSON_FILE_BYTES)
        .map_err(|e| format!("failed to read scene bundle {path}: {e}"))?;
    let mut scene = parse_scene_bundle_json(&text)?;
    let base = scene_path_parent(path);
    let mut layers: Vec<SceneLayer> = Vec::with_capacity(scene.layers.len());
    let mut total: u64 = 0;
    for layer in scene.layers {
        let file = sanitize_scene_path(&layer.image_path)?;
        let full = resolve_contained_path(&base, &file)?;
        let bytes = read_file_capped(&full, MAX_IMAGE_FILE_BYTES)
            .map_err(|e| format!("scene bundle layer missing ({full}): {e}"))?;
        let (w, h, rgba) = decode_scene_texture(&bytes, &file, total)?;
        if w != layer.width || h != layer.height {
            return Err(format!("scene bundle layer dimensions mismatch: {file}"));
        }
        total += w as u64 * h as u64 * 4;
        layers.push(SceneLayer {
            name: layer.name,
            image_path: file,
            width: w,
            height: h,
            rgba,
            origin_x: layer.origin_x,
            origin_y: layer.origin_y,
            size_w: layer.size_w,
            size_h: layer.size_h,
            scale_x: layer.scale_x,
            scale_y: layer.scale_y,
            alpha: layer.alpha,
            color_r: layer.color_r,
            color_g: layer.color_g,
            color_b: layer.color_b,
            parallax_x: layer.parallax_x,
            parallax_y: layer.parallax_y,
            blend: layer.blend,
        });
    }
    scene.layers = layers;
    scene.total_tex_bytes = total;
    Ok(scene)
}

/// Load a 2D scene from a `.pkg` file, directory, loose `scene.json`, or bundle path.
pub fn load_scene_from_path(path: &str) -> Result<SceneDocument, String> {
    let p = path.trim();
    if p.is_empty() {
        return Err("empty scene path".to_string());
    }
    let low = ascii_lower(p);
    if low.ends_with(".bp-scene.json") {
        return load_scene_bundle_from_path(p);
    }
    if low.ends_with(".pkg") {
        let bytes = read_file_capped(p, MAX_PKG_FILE_BYTES)
            .map_err(|e| format!("failed to read scene pkg {p}: {e}"))?;
        return load_scene_from_pkg(&bytes);
    }
    if low.ends_with(".json") {
        let text = read_to_string_capped(p, MAX_JSON_FILE_BYTES)
            .map_err(|e| format!("failed to read scene json {p}: {e}"))?;
        let base = scene_path_parent(p);
        return load_scene_from_dir_text(&text, &base);
    }
    let pkg_path = join_path_style(p, "scene.pkg");
    if std::fs::metadata(&pkg_path).is_ok() {
        let bytes = read_file_capped(&pkg_path, MAX_PKG_FILE_BYTES)
            .map_err(|e| format!("failed to read scene pkg {pkg_path}: {e}"))?;
        return load_scene_from_pkg(&bytes);
    }
    let json_path = join_path_style(p, "scene.json");
    if std::fs::metadata(&json_path).is_ok() {
        let text = read_to_string_capped(&json_path, MAX_JSON_FILE_BYTES)
            .map_err(|e| format!("failed to read scene json {json_path}: {e}"))?;
        return load_scene_from_dir_text(&text, p);
    }
    let bundle_path = join_path_style(p, "scene.bp-scene.json");
    if std::fs::metadata(&bundle_path).is_ok() {
        return load_scene_bundle_from_path(&bundle_path);
    }
    Err(format!("scene path not found or unsupported: {p}"))
}

fn clamp01(v: f64) -> f64 {
    if v.is_nan() || v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

fn clamp_range(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_nan() || v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Deterministic CPU compositor with the shared parallax math used by Metal and D3D11.
pub fn composite_scene_rgba_at(
    scene: &SceneDocument,
    canvas_w: u32,
    canvas_h: u32,
    time_sec: f64,
) -> Vec<u8> {
    let cw = canvas_w as u64;
    let ch = canvas_h as u64;
    if cw == 0 || ch == 0 || canvas_w > SCENE_MAX_DIM || canvas_h > SCENE_MAX_DIM {
        return Vec::new();
    }
    let Some(total) = cw.checked_mul(ch).and_then(|v| v.checked_mul(4)) else {
        return Vec::new();
    };
    let total_usize = match usize::try_from(total) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<u8> = Vec::with_capacity(total_usize);
    let cr = (clamp01(scene.clear_r) * 255.0) as u8;
    let cg = (clamp01(scene.clear_g) * 255.0) as u8;
    let cb = (clamp01(scene.clear_b) * 255.0) as u8;
    for _ in 0..(cw * ch) {
        out.push(cr);
        out.push(cg);
        out.push(cb);
        out.push(255);
    }
    let ow = if scene.ortho_w > 0.0 {
        scene.ortho_w
    } else {
        1.0
    };
    let oh = if scene.ortho_h > 0.0 {
        scene.ortho_h
    } else {
        1.0
    };
    let sx = cw as f64 / ow;
    let sy = ch as f64 / oh;
    let px = if scene.parallax_enabled {
        (time_sec * 0.65).sin() * 0.035 * ow * scene.parallax_amount
    } else {
        0.0
    };
    let py = if scene.parallax_enabled {
        (time_sec * 0.45).cos() * 0.025 * oh * scene.parallax_amount
    } else {
        0.0
    };
    for layer in &scene.layers {
        if layer.width == 0 || layer.height == 0 {
            continue;
        }
        let tw = layer.width as u64;
        let th = layer.height as u64;
        let Some(src_bytes) = tw.checked_mul(th).and_then(|v| v.checked_mul(4)) else {
            continue;
        };
        if (layer.rgba.len() as u64) < src_bytes {
            continue;
        }
        let base_w = if layer.size_w > 0.0 {
            layer.size_w
        } else {
            layer.width as f64
        };
        let base_h = if layer.size_h > 0.0 {
            layer.size_h
        } else {
            layer.height as f64
        };
        let qw = base_w * layer.scale_x * sx;
        let qh = base_h * layer.scale_y * sy;
        if qw.is_nan() || qw <= 0.0 || qh.is_nan() || qh <= 0.0 {
            continue;
        }
        let cx = (layer.origin_x + px * layer.parallax_x) * sx;
        let cy = (oh - (layer.origin_y + py * layer.parallax_y)) * sy;
        let x0 = cx - qw * 0.5;
        let y0 = cy - qh * 0.5;
        let x1 = cx + qw * 0.5;
        let y1 = cy + qh * 0.5;
        if x1 <= 0.0 || y1 <= 0.0 || x0 >= cw as f64 || y0 >= ch as f64 {
            continue;
        }
        let ix0: u64 = if x0 > 0.0 {
            let f = x0.floor();
            if f >= cw as f64 { cw } else { f as u64 }
        } else {
            0
        };
        let iy0: u64 = if y0 > 0.0 {
            let f = y0.floor();
            if f >= ch as f64 { ch } else { f as u64 }
        } else {
            0
        };
        let ix1: u64 = if x1 > 0.0 {
            let f = x1.ceil();
            if f >= cw as f64 {
                cw
            } else if f > 0.0 {
                f as u64
            } else {
                0
            }
        } else {
            0
        };
        let iy1: u64 = if y1 > 0.0 {
            let f = y1.ceil();
            if f >= ch as f64 {
                ch
            } else if f > 0.0 {
                f as u64
            } else {
                0
            }
        } else {
            0
        };
        let additive = layer.blend == "additive";
        for y in iy0..iy1 {
            let fy = y as f64 + 0.5;
            if fy < y0 || fy >= y1 {
                continue;
            }
            let v = (fy - y0) / qh;
            let mut syi = (v * th as f64) as u64;
            if syi >= th {
                syi = th - 1;
            }
            for x in ix0..ix1 {
                let fx = x as f64 + 0.5;
                if fx < x0 || fx >= x1 {
                    continue;
                }
                let u = (fx - x0) / qw;
                let mut sxi = (u * tw as f64) as u64;
                if sxi >= tw {
                    sxi = tw - 1;
                }
                let soff = ((syi * tw + sxi) * 4) as usize;
                let tr = layer.rgba[soff] as f64 / 255.0 * layer.color_r;
                let tg = layer.rgba[soff + 1] as f64 / 255.0 * layer.color_g;
                let tb = layer.rgba[soff + 2] as f64 / 255.0 * layer.color_b;
                let sa = layer.rgba[soff + 3] as f64 / 255.0 * layer.alpha;
                if sa <= 0.0 {
                    continue;
                }
                let doff = ((y * cw + x) * 4) as usize;
                let dr = out[doff] as f64 / 255.0;
                let dg = out[doff + 1] as f64 / 255.0;
                let db = out[doff + 2] as f64 / 255.0;
                let (nr, ng, nb) = if additive {
                    (dr + tr * sa, dg + tg * sa, db + tb * sa)
                } else {
                    let sa_c = clamp_range(sa, 0.0, 1.0);
                    let inv = 1.0 - sa_c;
                    (
                        tr * sa_c + dr * inv,
                        tg * sa_c + dg * inv,
                        tb * sa_c + db * inv,
                    )
                };
                out[doff] = (clamp_range(nr, 0.0, 1.0) * 255.0) as u8;
                out[doff + 1] = (clamp_range(ng, 0.0, 1.0) * 255.0) as u8;
                out[doff + 2] = (clamp_range(nb, 0.0, 1.0) * 255.0) as u8;
                out[doff + 3] = 255;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::join_path_style;
    use crate::pkg::{PkgInput, build_pkg};
    use crate::tex::{TexFormat, build_tex_v2};

    fn solid_rgba(w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) -> Vec<u8> {
        let mut out = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for _ in 0..(w as usize * h as usize) {
            out.push(r);
            out.push(g);
            out.push(b);
            out.push(a);
        }
        out
    }

    fn px_at(buf: &[u8], w: u64, x: u64, y: u64) -> (u8, u8, u8, u8) {
        let o = ((y * w + x) * 4) as usize;
        (buf[o], buf[o + 1], buf[o + 2], buf[o + 3])
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.0001
    }

    fn motion_scene(enabled: bool) -> SceneDocument {
        let layer = SceneLayer {
            name: "mover".to_string(),
            image_path: "mover.tex".to_string(),
            width: 4,
            height: 4,
            rgba: solid_rgba(4, 4, 255, 255, 255, 255),
            origin_x: 50.0,
            origin_y: 25.0,
            size_w: 0.0,
            size_h: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            alpha: 1.0,
            color_r: 1.0,
            color_g: 1.0,
            color_b: 1.0,
            parallax_x: 1.0,
            parallax_y: 1.0,
            blend: "normal".to_string(),
        };
        SceneDocument {
            clear_r: 0.0,
            clear_g: 0.0,
            clear_b: 0.0,
            ortho_w: 100.0,
            ortho_h: 50.0,
            parallax_enabled: enabled,
            parallax_amount: 0.5,
            layers: vec![layer],
            total_tex_bytes: 64,
        }
    }

    fn blend_scene(
        blend: &str,
        clear_b: f64,
        tex_rgba: [u8; 4],
        color_r: f64,
        color_g: f64,
        color_b: f64,
    ) -> SceneDocument {
        SceneDocument {
            clear_r: 0.0,
            clear_g: 0.0,
            clear_b,
            ortho_w: 2.0,
            ortho_h: 2.0,
            parallax_enabled: false,
            parallax_amount: 0.0,
            layers: vec![SceneLayer {
                name: "pixel".to_string(),
                image_path: "pixel.tex".to_string(),
                width: 1,
                height: 1,
                rgba: tex_rgba.to_vec(),
                origin_x: 1.0,
                origin_y: 1.0,
                size_w: 2.0,
                size_h: 2.0,
                scale_x: 1.0,
                scale_y: 1.0,
                alpha: 1.0,
                color_r,
                color_g,
                color_b,
                parallax_x: 0.0,
                parallax_y: 0.0,
                blend: blend.to_string(),
            }],
            total_tex_bytes: 4,
        }
    }

    fn encode_png(w: u32, h: u32, pixels: &[u8]) -> Vec<u8> {
        let img = image::RgbaImage::from_raw(w, h, pixels.to_vec()).expect("image");
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("png");
        cursor.into_inner()
    }

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!("bp_core_scene_{tag}_{}", std::process::id()));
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
                && let Err(e) = std::fs::remove_dir_all(&self.0)
            {
                    eprintln!("temp cleanup failed: {e}");
                }
        }
    }

    #[test]
    fn scene_pkg_loads_model_material_tex_and_direct_png_layers() {
        let sky_tex = build_tex_v2(
            TexFormat::Rgba8888,
            2,
            2,
            &solid_rgba(2, 2, 0, 0, 255, 255),
            true,
        );
        let sun_tex = build_tex_v2(
            TexFormat::Rgba8888,
            2,
            2,
            &solid_rgba(2, 2, 255, 0, 0, 255),
            false,
        );
        let icon_png = encode_png(2, 2, &solid_rgba(2, 2, 0, 255, 0, 255));
        let scene_json = r#"
{
  "general": {
    "clearcolor": "0.1 0.2 0.3",
    "orthogonalprojection": { "width": 100, "height": 50 },
    "parallax": { "enabled": true, "amount": 0.5 }
  },
  "objects": [
    { "name": "Sky", "image": "models/sky.json", "origin": "50 25 0", "size": "100 50 0",
      "scale": "1 1 1", "alpha": 1.0, "color": "1 1 1", "parallaxDepth": "0.5 0.5" },
    { "name": "Sun", "image": "textures/sun.tex", "origin": "50 25 0", "scale": "2 2 1",
      "alpha": 0.5, "color": "1 0.5 0.25", "parallaxDepth": "1.0 0.5", "blending": "additive" },
    { "name": "Icon", "image": "textures/icon.png", "origin": "10 20", "scale": "1 1",
      "alpha": 1.0, "color": "1 1 1", "parallaxDepth": "0 0" },
    { "name": "Hidden", "image": "../nope.tex", "visible": false },
    { "name": "Empty", "image": "", "visible": true }
  ]
}
"#;
        let model_json = "{\"material\":\"materials/sky.json\",\"width\":2,\"height\":2}";
        let material_json =
            "{\"passes\":[{\"textures\":[\"textures/sky.tex\"],\"blending\":\"normal\"}]}";
        let inputs = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: scene_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "models/sky.json".to_string(),
                data: model_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "materials/sky.json".to_string(),
                data: material_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/sky.tex".to_string(),
                data: sky_tex,
            },
            PkgInput {
                path: "textures/sun.tex".to_string(),
                data: sun_tex,
            },
            PkgInput {
                path: "textures/icon.png".to_string(),
                data: icon_png,
            },
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let scene = load_scene_from_pkg(&bin).expect("load scene");
        assert!(approx(scene.clear_r, 0.1));
        assert!(approx(scene.clear_g, 0.2));
        assert!(approx(scene.clear_b, 0.3));
        assert!(approx(scene.ortho_w, 100.0));
        assert!(approx(scene.ortho_h, 50.0));
        assert!(scene.parallax_enabled);
        assert!(approx(scene.parallax_amount, 0.5));
        assert_eq!(scene.layers.len(), 3);
        assert_eq!(scene.total_tex_bytes, 48);

        let l0 = &scene.layers[0];
        assert_eq!(l0.name, "Sky");
        assert_eq!(l0.image_path, "textures/sky.tex");
        assert_eq!(l0.width, 2);
        assert_eq!(l0.height, 2);
        assert_eq!(l0.blend, "normal");
        assert!(approx(l0.origin_x, 50.0) && approx(l0.origin_y, 25.0));
        assert!(approx(l0.size_w, 100.0) && approx(l0.size_h, 50.0));
        assert!(approx(l0.scale_x, 1.0) && approx(l0.scale_y, 1.0));
        assert!(approx(l0.parallax_x, 0.5) && approx(l0.parallax_y, 0.5));
        assert_eq!(l0.rgba.len(), 16);
        assert_eq!(l0.rgba[0], 0);
        assert_eq!(l0.rgba[2], 255);

        let l1 = &scene.layers[1];
        assert_eq!(l1.name, "Sun");
        assert_eq!(l1.image_path, "textures/sun.tex");
        assert_eq!(l1.blend, "additive");
        assert!(approx(l1.alpha, 0.5));
        assert!(approx(l1.color_r, 1.0) && approx(l1.color_g, 0.5) && approx(l1.color_b, 0.25));
        assert!(approx(l1.scale_x, 2.0) && approx(l1.scale_y, 2.0));
        assert!(approx(l1.parallax_x, 1.0) && approx(l1.parallax_y, 0.5));
        assert_eq!(l1.rgba[0], 255);
        assert_eq!(l1.rgba[1], 0);

        let l2 = &scene.layers[2];
        assert_eq!(l2.name, "Icon");
        assert_eq!(l2.image_path, "textures/icon.png");
        assert_eq!(l2.blend, "normal");
        assert_eq!(&l2.rgba[..3], &[0, 255, 0]);
    }

    #[test]
    fn scene_parallax_moves_layers_between_times_and_disables_cleanly() {
        let scene = motion_scene(true);
        let f0 = composite_scene_rgba_at(&scene, 100, 50, 0.0);
        let f1 = composite_scene_rgba_at(&scene, 100, 50, 2.5);
        assert_eq!(f0.len(), 20000);
        assert_eq!(f1.len(), 20000);

        assert_eq!(px_at(&f0, 100, 49, 24), (255, 255, 255, 255));
        assert_eq!(px_at(&f1, 100, 49, 24), (0, 0, 0, 255));
        assert_eq!(px_at(&f1, 100, 53, 26), (255, 255, 255, 255));
        assert_eq!(px_at(&f0, 100, 53, 26), (0, 0, 0, 255));

        assert_ne!(f0, f1);

        let still = motion_scene(false);
        let s0 = composite_scene_rgba_at(&still, 100, 50, 0.0);
        let s1 = composite_scene_rgba_at(&still, 100, 50, 2.5);
        assert_eq!(s0, s1);
        assert!(composite_scene_rgba_at(&still, 0, 50, 0.0).is_empty());
    }

    #[test]
    fn scene_normal_and_additive_blend_with_color_tint() {
        let normal = blend_scene("normal", 1.0, [255, 0, 0, 128], 1.0, 1.0, 1.0);
        let n = composite_scene_rgba_at(&normal, 2, 2, 0.0);
        let (nr, ng, nb, na) = px_at(&n, 2, 0, 0);
        assert!(nr > 120 && nr < 135);
        assert_eq!(ng, 0);
        assert!(nb > 120 && nb < 135);
        assert_eq!(na, 255);

        let add = blend_scene("additive", 1.0, [255, 0, 0, 128], 1.0, 1.0, 1.0);
        let a = composite_scene_rgba_at(&add, 2, 2, 0.0);
        let (ar, ag, ab, aa) = px_at(&a, 2, 1, 1);
        assert!(ar > 120 && ar < 135);
        assert_eq!(ag, 0);
        assert_eq!(ab, 255);
        assert_eq!(aa, 255);

        let tinted = blend_scene("normal", 0.0, [255, 255, 255, 255], 0.5, 1.0, 0.0);
        let t = composite_scene_rgba_at(&tinted, 2, 2, 0.0);
        assert_eq!(px_at(&t, 2, 0, 0), (127, 255, 0, 255));
    }

    #[test]
    fn scene_rejects_more_than_64_layers() {
        let mut json = String::from(
            "{\"general\":{\"orthogonalprojection\":{\"width\":10,\"height\":10}},\"objects\":[",
        );
        for i in 0..65usize {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"name\":\"L{i}\",\"image\":\"textures/px.tex\",\"origin\":\"5 5\",\"scale\":\"1 1\"}}"
            ));
        }
        json.push_str("]}");
        let tex = build_tex_v2(
            TexFormat::Rgba8888,
            1,
            1,
            &solid_rgba(1, 1, 255, 255, 255, 255),
            false,
        );
        let inputs = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: json.into_bytes(),
            },
            PkgInput {
                path: "textures/px.tex".to_string(),
                data: tex,
            },
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let msg = load_scene_from_pkg(&bin).expect_err("65 layers rejected");
        assert!(msg.contains("64"));
    }

    #[test]
    fn scene_rejects_oversized_texture_budget_before_decoding() {
        let mut huge: Vec<u8> = Vec::new();
        crate::binary::push_nul_str(&mut huge, "TEXV0005");
        crate::binary::push_nul_str(&mut huge, "TEXI0001");
        crate::binary::push_i32_le(&mut huge, 0);
        crate::binary::push_u32_le(&mut huge, 0);
        crate::binary::push_u32_le(&mut huge, 16384);
        crate::binary::push_u32_le(&mut huge, 16384);
        crate::binary::push_u32_le(&mut huge, 16384);
        crate::binary::push_u32_le(&mut huge, 16384);
        crate::binary::push_u32_le(&mut huge, 0);
        assert_eq!(huge.len(), 46);
        let json = "{\"general\":{\"orthogonalprojection\":{\"width\":10,\"height\":10}},\"objects\":[{\"name\":\"Huge\",\"image\":\"textures/huge.tex\",\"origin\":\"5 5\",\"scale\":\"1 1\"}]}";
        let inputs = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/huge.tex".to_string(),
                data: huge,
            },
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let msg = load_scene_from_pkg(&bin).expect_err("huge");
        assert!(msg.contains("budget"));

        let two_big = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[{\"file\":\"layer_00.png\",\"width\":8192,\"height\":8192},{\"file\":\"layer_01.png\",\"width\":8192,\"height\":8192}]}";
        let msg2 = parse_scene_bundle_json(two_big).expect_err("bundle budget");
        assert!(msg2.contains("budget"));
        let one_big = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[{\"file\":\"layer_00.png\",\"width\":8192,\"height\":8192}]}";
        let one = parse_scene_bundle_json(one_big).expect("single big layer");
        assert_eq!(one.total_tex_bytes, SCENE_MAX_TEX_BYTES);
    }

    #[test]
    fn scene_rejects_path_traversal_nul_and_unsafe_model_material_paths() {
        let tex = build_tex_v2(
            TexFormat::Rgba8888,
            1,
            1,
            &solid_rgba(1, 1, 255, 0, 0, 255),
            false,
        );
        let direct_json = "{\"objects\":[{\"name\":\"Bad\",\"image\":\"../secret.tex\"}]}";
        let inputs1 = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: direct_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/px.tex".to_string(),
                data: tex.clone(),
            },
        ];
        let bin1 = build_pkg("PKGV0002", &inputs1).expect("build");
        let msg1 = load_scene_from_pkg(&bin1).expect_err("traversal");
        assert!(msg1.contains("unsafe"));

        let model_json = "{\"material\":\"../secret.json\"}";
        let scene_json = "{\"objects\":[{\"name\":\"M\",\"image\":\"models/m.json\"}]}";
        let inputs2 = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: scene_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "models/m.json".to_string(),
                data: model_json.as_bytes().to_vec(),
            },
        ];
        let bin2 = build_pkg("PKGV0002", &inputs2).expect("build");
        let msg2 = load_scene_from_pkg(&bin2).expect_err("model traversal");
        assert!(msg2.contains("unsafe"));

        let mat_json = "{\"passes\":[{\"textures\":[\"../secret.tex\"]}]}";
        let model_ok = "{\"material\":\"materials/m.json\"}";
        let inputs3 = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: scene_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "models/m.json".to_string(),
                data: model_ok.as_bytes().to_vec(),
            },
            PkgInput {
                path: "materials/m.json".to_string(),
                data: mat_json.as_bytes().to_vec(),
            },
        ];
        let bin3 = build_pkg("PKGV0002", &inputs3).expect("build");
        let msg3 = load_scene_from_pkg(&bin3).expect_err("material traversal");
        assert!(msg3.contains("unsafe"));

        let nul_json = "{\"objects\":[{\"name\":\"N\",\"image\":\"textures/\\u0000sky.tex\"}]}";
        let inputs4 = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: nul_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/px.tex".to_string(),
                data: tex,
            },
        ];
        let bin4 = build_pkg("PKGV0002", &inputs4).expect("build");
        let msg4 = load_scene_from_pkg(&bin4).expect_err("NUL");
        assert!(msg4.contains("unsafe"));
    }

    #[test]
    fn scene_bundle_serializes_parses_exports_and_reloads_roundtrip() {
        let layers = vec![
            SceneLayer {
                name: "bg".to_string(),
                image_path: "bg.tex".to_string(),
                width: 2,
                height: 2,
                rgba: solid_rgba(2, 2, 10, 20, 30, 255),
                origin_x: 32.0,
                origin_y: 16.0,
                size_w: 64.0,
                size_h: 32.0,
                scale_x: 1.0,
                scale_y: 1.0,
                alpha: 1.0,
                color_r: 1.0,
                color_g: 1.0,
                color_b: 1.0,
                parallax_x: 0.5,
                parallax_y: 0.25,
                blend: "normal".to_string(),
            },
            SceneLayer {
                name: "glow".to_string(),
                image_path: "glow.tex".to_string(),
                width: 1,
                height: 2,
                rgba: solid_rgba(1, 2, 200, 100, 50, 128),
                origin_x: 10.0,
                origin_y: 8.0,
                size_w: 0.0,
                size_h: 0.0,
                scale_x: 2.0,
                scale_y: 2.0,
                alpha: 0.5,
                color_r: 1.0,
                color_g: 0.5,
                color_b: 0.25,
                parallax_x: 1.0,
                parallax_y: 0.0,
                blend: "additive".to_string(),
            },
        ];
        let scene = SceneDocument {
            clear_r: 0.25,
            clear_g: 0.5,
            clear_b: 0.75,
            ortho_w: 64.0,
            ortho_h: 32.0,
            parallax_enabled: true,
            parallax_amount: 0.4,
            layers,
            total_tex_bytes: 24,
        };
        let json = serialize_scene_bundle_json(&scene);
        assert!(json.contains("\"v\":1"));
        assert!(json.contains("\"file\":\"layer_00.png\""));
        assert!(json.contains("\"file\":\"layer_01.png\""));
        assert!(json.contains("\"blend\":\"additive\""));
        assert!(json.contains("\"parallax_enabled\":true"));

        let parsed = parse_scene_bundle_json(&json).expect("parse bundle");
        assert_eq!(parsed.layers.len(), 2);
        assert_eq!(parsed.total_tex_bytes, 24);
        assert!(parsed.parallax_enabled);
        assert!(approx(parsed.clear_r, 0.25) && approx(parsed.clear_b, 0.75));
        assert!(approx(parsed.ortho_w, 64.0) && approx(parsed.ortho_h, 32.0));
        let p0 = &parsed.layers[0];
        assert_eq!(p0.image_path, "layer_00.png");
        assert_eq!(p0.width, 2);
        assert_eq!(p0.height, 2);
        assert!(approx(p0.origin_x, 32.0) && approx(p0.origin_y, 16.0));
        assert!(approx(p0.size_w, 64.0) && approx(p0.size_h, 32.0));
        assert!(approx(p0.scale_x, 1.0) && approx(p0.scale_y, 1.0));
        assert!(approx(p0.alpha, 1.0));
        assert!(approx(p0.parallax_x, 0.5) && approx(p0.parallax_y, 0.25));
        assert_eq!(p0.blend, "normal");
        assert!(p0.rgba.is_empty());
        let p1 = &parsed.layers[1];
        assert_eq!(p1.image_path, "layer_01.png");
        assert_eq!(p1.width, 1);
        assert_eq!(p1.height, 2);
        assert!(approx(p1.scale_x, 2.0) && approx(p1.scale_y, 2.0));
        assert!(approx(p1.alpha, 0.5));
        assert!(approx(p1.color_g, 0.5) && approx(p1.color_b, 0.25));
        assert_eq!(p1.blend, "additive");

        let tmp = TempDir::new("bundle");
        let cache_dir = tmp.join("cache/scene1");
        let path = export_scene_bundle(&scene, &cache_dir).expect("export");
        assert_eq!(path, join_path_style(&cache_dir, "scene.bp-scene.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&cache_dir)
                .expect("cache meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }
        assert!(std::path::Path::new(&join_path_style(&cache_dir, "layer_00.png")).exists());
        assert!(std::path::Path::new(&join_path_style(&cache_dir, "layer_01.png")).exists());
        let written_json = std::fs::read_to_string(&path).expect("read json");
        assert_eq!(written_json, json);
        let png_bytes =
            std::fs::read(join_path_style(&cache_dir, "layer_00.png")).expect("read png");
        let img = image::load_from_memory(&png_bytes)
            .expect("decode png")
            .to_rgba8();
        assert_eq!(img.width(), 2);
        assert_eq!(img.height(), 2);
        assert_eq!(img.as_raw().len(), 16);
        assert_eq!(&img.as_raw()[..3], &[10, 20, 30]);

        let reloaded = load_scene_from_path(&path).expect("reload bundle");
        assert_eq!(reloaded.layers.len(), 2);
        assert_eq!(reloaded.total_tex_bytes, 24);
        assert_eq!(reloaded.layers[0].rgba.len(), 16);
        assert_eq!(reloaded.layers[0].rgba[0], 10);
        assert_eq!(reloaded.layers[1].rgba.len(), 8);
        assert_eq!(reloaded.layers[1].rgba[3], 128);
        assert_eq!(reloaded.layers[1].blend, "additive");

        let dir_loaded = load_scene_from_path(&cache_dir).expect("reload dir");
        assert_eq!(dir_loaded.layers.len(), 2);
        assert_eq!(
            load_scene_from_path(&tmp.join("missing")).expect_err("missing"),
            format!(
                "scene path not found or unsupported: {}",
                tmp.join("missing")
            )
        );
        assert!(load_scene_from_path("  ").is_err());
    }

    #[test]
    fn scene_bundle_validation_rejects_bad_version_paths_layers_and_blends() {
        let bad_v = "{\"v\":2,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[]}";
        assert!(
            parse_scene_bundle_json(bad_v)
                .expect_err("version")
                .contains("version")
        );

        let bad_paths = [
            "../layer_00.png",
            "layer_00.PNG",
            "layer_aa.png",
            "layer_00.png/evil",
            "layer_.png",
            "sub/layer_00.png",
            "layer_00.png\0",
        ];
        for bp in bad_paths {
            let j = format!(
                "{{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[{{\"file\":\"{bp}\",\"width\":1,\"height\":1}}]}}"
            );
            assert!(parse_scene_bundle_json(&j).is_err(), "bad path {bp}");
        }

        let bad_blend = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[{\"file\":\"layer_00.png\",\"width\":1,\"height\":1,\"blend\":\"multiply\"}]}";
        assert!(
            parse_scene_bundle_json(bad_blend)
            .expect_err("blend")
                .contains("blend")
        );

        let zero_w = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[{\"file\":\"layer_00.png\",\"width\":0,\"height\":1}]}";
        assert!(
            parse_scene_bundle_json(zero_w)
            .expect_err("dims")
                .contains("dimensions")
        );

        assert!(parse_scene_bundle_json("{\"v\":1").is_err());
        let bad_parallax = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"parallax_enabled\":\"yes\",\"layers\":[]}";
        assert!(parse_scene_bundle_json(bad_parallax).is_err());
        let bad_amount =
            "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"parallax_amount\":\"x\",\"layers\":[]}";
        assert!(parse_scene_bundle_json(bad_amount).is_err());
        let bad_ortho = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[0,10],\"layers\":[]}";
        assert!(
            parse_scene_bundle_json(bad_ortho)
            .expect_err("ortho")
                .contains("positive")
        );
        let missing_clear = "{\"v\":1,\"ortho\":[10,10],\"layers\":[]}";
        assert!(parse_scene_bundle_json(missing_clear).is_err());
        let missing_layers = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10]}";
        assert!(parse_scene_bundle_json(missing_layers).is_err());

        let mut many = String::from("{\"v\":1,\"clear\":[0,0,0],\"ortho\":[10,10],\"layers\":[");
        for i in 0..65usize {
            if i > 0 {
                many.push(',');
            }
            let fname = if i < 10 {
                format!("layer_0{i}.png")
            } else {
                format!("layer_{i}.png")
            };
            many.push_str(&format!(
                "{{\"file\":\"{fname}\",\"width\":1,\"height\":1}}"
            ));
        }
        many.push_str("]}");
        assert!(
            parse_scene_bundle_json(&many)
                .expect_err("many")
                .contains("64")
        );

        let minimal = "{\"v\":1,\"clear\":[0,0,0],\"ortho\":[100,50],\"parallax_enabled\":false,\"parallax_amount\":0.0,\"layers\":[]}";
        let min_scene = parse_scene_bundle_json(minimal).expect("minimal");
        assert!(min_scene.layers.is_empty());
        assert!(!min_scene.parallax_enabled);
        assert!(approx(min_scene.ortho_w, 100.0));
        let oversized = format!(
            "{{\"v\":1,\"clear\":[0,0,0],\"ortho\":[1,1],\"layers\":[],\"pad\":\"{}\"}}",
            "x".repeat(1_048_576)
        );
        assert!(
            parse_scene_bundle_json(&oversized)
            .expect_err("oversized")
                .contains("1 MiB")
        );
    }

    #[test]
    fn json_size_cap_applies_to_loose_and_packed_scene_metadata() {
        let oversized = vec![b' '; MAX_JSON_FILE_BYTES as usize + 1];
        for name in ["scene.json", "nested/PROJECT.JSON"] {
            let pkg = build_pkg(
                "PKGV0001",
                &[PkgInput {
                path: name.into(),
                data: oversized.clone(),
                }],
            )
            .unwrap();
            assert!(load_scene_from_pkg(&pkg).unwrap_err().contains("size cap"));
            assert!(
                crate::project::parse_scene_pkg(&pkg)
                    .unwrap_err()
                    .to_string()
                    .contains("size cap")
            );
        }
        let pkg = build_pkg(
            "PKGV0001",
            &[PkgInput {
            path: "model.json".into(),
            data: oversized.clone(),
            }],
        )
        .unwrap();
        let idx = parse_pkg_index(&pkg).unwrap();
        assert!(
            pkg_read_text(&idx, &pkg, "model.json")
                .unwrap_err()
                .contains("size cap")
        );
        let path = std::env::temp_dir().join(format!("bp_scene_cap_{}.json", std::process::id()));
        std::fs::write(&path, oversized).unwrap();
        let result = load_scene_from_path(path.to_str().unwrap());
        std::fs::remove_file(path).unwrap();
        assert!(result.unwrap_err().contains("size cap"));
    }

    #[test]
    fn load_scene_from_path_reads_pkg_files_loose_dirs_and_scene_json() {
        let tex = build_tex_v2(
            TexFormat::Rgba8888,
            1,
            1,
            &solid_rgba(1, 1, 9, 8, 7, 255),
            false,
        );
        let scene_json = "{\"general\":{\"orthogonalprojection\":{\"width\":10,\"height\":10}},\"objects\":[{\"name\":\"Sky\",\"image\":\"models/sky.json\",\"origin\":\"5 5\",\"scale\":\"1 1\"}]}";
        let model_json = "{\"material\":\"materials/sky.json\"}";
        let material_json = "{\"passes\":[{\"textures\":[\"textures/sky.tex\"]}]}";
        let inputs = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: scene_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "models/sky.json".to_string(),
                data: model_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "materials/sky.json".to_string(),
                data: material_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/sky.tex".to_string(),
                data: tex.clone(),
            },
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let tmp = TempDir::new("paths");
        let pkgdir = tmp.join("pkgdir");
        std::fs::create_dir_all(&pkgdir).expect("dir");
        let pkg_path = join_path_style(&pkgdir, "scene.pkg");
        std::fs::write(&pkg_path, &bin).expect("write pkg");
        let from_pkg = load_scene_from_path(&pkg_path).expect("pkg path");
        assert_eq!(from_pkg.layers.len(), 1);
        assert_eq!(from_pkg.layers[0].rgba[0], 9);

        let pkgdir2 = tmp.join("pkgdir2");
        std::fs::create_dir_all(&pkgdir2).expect("dir2");
        std::fs::write(join_path_style(&pkgdir2, "scene.pkg"), &bin).expect("write pkg2");
        let from_dir_pkg = load_scene_from_path(&pkgdir2).expect("dir pkg");
        assert_eq!(from_dir_pkg.layers.len(), 1);

        let loose = tmp.join("loose");
        std::fs::create_dir_all(join_path_style(&loose, "models")).expect("models");
        std::fs::create_dir_all(join_path_style(&loose, "materials")).expect("materials");
        std::fs::create_dir_all(join_path_style(&loose, "textures")).expect("textures");
        std::fs::write(join_path_style(&loose, "scene.json"), scene_json).expect("scene json");
        std::fs::write(join_path_style(&loose, "models/sky.json"), model_json).expect("model json");
        std::fs::write(join_path_style(&loose, "materials/sky.json"), material_json)
            .expect("material json");
        std::fs::write(join_path_style(&loose, "textures/sky.tex"), &tex).expect("tex");
        let from_loose_dir = load_scene_from_path(&loose).expect("loose dir");
        assert_eq!(from_loose_dir.layers.len(), 1);
        assert_eq!(from_loose_dir.layers[0].rgba[2], 7);
        let from_scene_json =
            load_scene_from_path(&join_path_style(&loose, "scene.json")).expect("scene json path");
        assert_eq!(from_scene_json.layers.len(), 1);
    }

    #[test]
    fn scene_pkg_loads_dxt1_and_encoded_png_tex_layers() {
        let dxt1 = vec![0x00u8, 0xF8, 0x00, 0x00, 0, 0, 0, 0];
        let dxt_tex = build_tex_v2(TexFormat::Dxt1, 4, 4, &dxt1, false);
        let png = encode_png(2, 2, &solid_rgba(2, 2, 0, 0, 255, 255));
        let mut texb3: Vec<u8> = Vec::new();
        crate::binary::push_nul_str(&mut texb3, "TEXV0005");
        crate::binary::push_nul_str(&mut texb3, "TEXI0001");
        crate::binary::push_i32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_nul_str(&mut texb3, "TEXB0003");
        crate::binary::push_i32_le(&mut texb3, 1);
        crate::binary::push_i32_le(&mut texb3, crate::tex::FIF_PNG);
        crate::binary::push_i32_le(&mut texb3, 1);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_u32_le(&mut texb3, 0);
        crate::binary::push_i32_le(&mut texb3, 0);
        crate::binary::push_i32_le(&mut texb3, png.len() as i32);
        crate::binary::push_i32_le(&mut texb3, png.len() as i32);
        texb3.extend_from_slice(&png);

        let scene_json = "{\"general\":{\"orthogonalprojection\":{\"width\":10,\"height\":10}},\"objects\":[{\"name\":\"Dxt\",\"image\":\"textures/red.tex\",\"origin\":\"5 5\",\"scale\":\"1 1\"},{\"name\":\"Png\",\"image\":\"textures/blue.tex\",\"origin\":\"5 5\",\"scale\":\"1 1\"}]}";
        let inputs = vec![
            PkgInput {
                path: "scene.json".to_string(),
                data: scene_json.as_bytes().to_vec(),
            },
            PkgInput {
                path: "textures/red.tex".to_string(),
                data: dxt_tex,
            },
            PkgInput {
                path: "textures/blue.tex".to_string(),
                data: texb3,
            },
        ];
        let bin = build_pkg("PKGV0002", &inputs).expect("build");
        let scene = load_scene_from_pkg(&bin).expect("scene dxt/png");
        assert_eq!(scene.layers.len(), 2);
        assert_eq!(&scene.layers[0].rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&scene.layers[1].rgba[..4], &[0, 0, 255, 255]);
        assert_eq!(scene.total_tex_bytes, 4 * 4 * 4 + 2 * 2 * 4);
    }

    #[test]
    fn scene_object_cap_and_empty_image_skip_are_enforced() {
        let object = r#"{"image":" "}"#;
        let at_limit = format!(
            "{{\"objects\":[{}]}}",
            vec![object; SCENE_MAX_OBJECTS].join(",")
        );
        let parsed = parse_scene_doc(&at_limit).expect("at limit");
        assert!(parsed.objects.is_empty(), "empty images must be skipped");
        let over_limit = format!(
            "{{\"objects\":[{}]}}",
            vec![object; SCENE_MAX_OBJECTS + 1].join(",")
        );
        assert!(
            parse_scene_doc(&over_limit)
                .err()
                .expect("scene must fail")
                .contains("object count")
        );
    }

    #[test]
    fn scene_numeric_strings_reject_non_finite_values() {
        for value in ["NaN", "inf", "-inf", "1e999"] {
            assert_eq!(val_f64(&Value::String(value.into()), 7.0), 7.0);
            assert_eq!(
                parse_pair_str(&format!("{value} 2"), 7.0, 8.0),
                (7.0, 2.0)
            );
            assert_eq!(
                parse_triple_str(&format!("1 {value} 3"), 7.0, 8.0, 9.0),
                (1.0, 8.0, 3.0)
            );
        }
    }

    #[test]
    fn scene_prechecks_png_jpeg_and_tex_headers_before_decode() {
        let png = encode_png(3, 2, &solid_rgba(3, 2, 1, 2, 3, 255));
        assert_eq!(precheck_png_dims(&png, "a.png").expect("png dims"), (3, 2));
        assert!(precheck_png_dims(&png[..10], "a.png").is_err());
        let mut bad_sig = png.clone();
        bad_sig[0] = 0;
        assert!(precheck_png_dims(&bad_sig, "a.png").is_err());
        let mut bad_ihdr = png;
        bad_ihdr[12] = b'X';
        assert!(precheck_png_dims(&bad_ihdr, "a.png").is_err());

        let img = image::RgbaImage::from_raw(3, 2, solid_rgba(3, 2, 200, 100, 50, 255))
            .expect("jpeg source");
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Jpeg)
            .expect("encode jpeg");
        let jpg = cursor.into_inner();
        assert_eq!(
            precheck_jpeg_dims(&jpg, "a.jpg").expect("jpeg dims"),
            (3, 2)
        );
        assert!(precheck_jpeg_dims(&[0, 0, 0, 0], "a.jpg").is_err());
        assert!(precheck_jpeg_dims(&[0xFF, 0xD8, 0xFF, 0xD9], "a.jpg").is_err());

        let huge_png = {
            let mut b = vec![0u8; 24];
            b[..8].copy_from_slice(&[0x89, 0x50, 0x4E, 0x47, 13, 10, 26, 10]);
            b[12..16].copy_from_slice(b"IHDR");
            b[16..20].copy_from_slice(&16384u32.to_be_bytes());
            b[20..24].copy_from_slice(&16384u32.to_be_bytes());
            b
        };
        let err = decode_encoded_bytes(&huge_png, "huge.png", 0).expect_err("budget first");
        assert!(err.contains("budget"));

        let good = build_tex_v2(
            TexFormat::Rgba8888,
            2,
            2,
            &solid_rgba(2, 2, 0, 0, 0, 255),
            false,
        );
        assert_eq!(precheck_tex_dims(&good, "t.tex").expect("tex dims"), (2, 2));
        assert!(precheck_tex_dims(&good[..20], "t.tex").is_err());
        assert!(check_tex_budget(0, 2, 0, "t.tex").is_err());
        assert!(
            check_tex_budget(SCENE_MAX_DIM + 1, 2, 0, "t.tex")
            .expect_err("too wide")
                .contains("limit")
        );
        assert_eq!(check_tex_budget(2, 2, 0, "t.tex").expect("budget"), 16);
        assert!(
            check_tex_budget(2, 2, SCENE_MAX_TEX_BYTES, "t.tex")
        .expect_err("exhausted")
                .contains("budget")
        );
    }

    #[test]
    fn scene_export_rejects_bad_buffers_and_cache_paths() {
        let tmp = TempDir::new("export_bad");
        let mut scene = blend_scene("normal", 0.0, [1, 2, 3, 4], 1.0, 1.0, 1.0);
        scene.layers[0].rgba = vec![1, 2, 3];
        let err = export_scene_bundle(&scene, &tmp.join("cache")).expect_err("bad rgba");
        assert!(err.contains("mismatch"));
        assert!(export_scene_bundle(&scene, "   ").is_err());

        let mut many = blend_scene("normal", 0.0, [1, 2, 3, 4], 1.0, 1.0, 1.0);
        let layer = many.layers[0].clone();
        many.layers = vec![layer; SCENE_MAX_LAYERS + 1];
        assert!(
            export_scene_bundle(&many, &tmp.join("cache2"))
            .expect_err("too many")
                .contains("64")
        );

        let file_as_dir = tmp.join("file.txt");
        std::fs::write(&file_as_dir, b"x").expect("write file");
        let good = blend_scene("normal", 0.0, [1, 2, 3, 255], 1.0, 1.0, 1.0);
        assert!(export_scene_bundle(&good, &file_as_dir).is_err());

        let bad_png = tmp.join("cache3");
        std::fs::create_dir_all(&bad_png).expect("dir");
        std::fs::write(join_path_style(&bad_png, "layer_00.png"), b"not png").expect("write");
        let json = serialize_scene_bundle_json(&good);
        std::fs::write(join_path_style(&bad_png, "scene.bp-scene.json"), json).expect("write json");
        assert!(load_scene_from_path(&bad_png).is_err());
    }

    #[test]
    fn scene_sanitize_rejects_win32_trailing_space_and_dot_traversal() {
        assert!(sanitize_scene_path(".. ").is_err());
        assert!(sanitize_scene_path(".. .").is_err());
        assert!(sanitize_scene_path("materials/.. /bg.json").is_err());
        assert!(sanitize_scene_path("materials/.. ./bg.json").is_err());
        assert!(sanitize_scene_path("textures/sky.tex.").is_err());
        assert!(sanitize_scene_path("textures/sky.tex ").is_err());
        assert_eq!(
            sanitize_scene_path("materials/bg.json").expect("valid"),
            "materials/bg.json"
        );
    }

    #[test]
    fn scene_tex_enforces_budget_before_rgba_expansion_even_with_spoofed_header_dims() {
        // Build a valid R8 64x64 .tex (4 KiB raw payload, 16 KiB decoded RGBA), then spoof
        // header texture_width/texture_height (offsets 26..34) to 1x1 so only mip dims reflect 64x64.
        let mut tex = build_tex_v2(TexFormat::R8, 64, 64, &vec![42u8; 64 * 64], false);
        tex[26..30].copy_from_slice(&1u32.to_le_bytes());
        tex[30..34].copy_from_slice(&1u32.to_le_bytes());
        // Leave 8 KiB remaining: enough for 4 KiB R8 parse, NOT enough for 16 KiB RGBA decode.
        let near_cap = SCENE_MAX_TEX_BYTES - 8192;
        let err = decode_scene_texture(&tex, "spoofed_r8.tex", near_cap)
            .expect_err("spoofed header dims must not bypass cumulative RGBA budget");
        assert!(err.contains("budget"), "unexpected error: {err}");
    }
}
