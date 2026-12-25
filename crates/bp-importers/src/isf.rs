//! ISF (Interactive Shader Format) `.fs` -> WGSL converter.
//!
//! Parses the `/*{ ... }*/` JSON metadata block (INPUTS, PASSES, etc.) and
//! translates the GLSL fragment body to WGSL targeting Bloodpaper's canonical
//! `Frame`/`Params` uniform ABI (ADR-0006). Every output is validated through
//! naga with `Capabilities::empty()` before returning.
//!
//! P0.1: Emits canonical `shader_vs`/`shader_fs` entry points and the standard
//! 32-byte `Frame` + 16-byte `Params` uniform layout matching `bp_core::shader`.
//! P0.3: ISF `INPUTS` become fields in a generated `Params` struct; `bool`/`event`
//! map to `f32` (WGSL forbids `bool` in uniforms); `color` maps to `vec4<f32>`.
//! P1.6: Top-level helper functions outside `void main()` are preserved.
//! P2.8: Y-flip applied for ISF's bottom-left origin convention.

use crate::errors::{ImportError, Result};
use crate::glsl;
use crate::validate;

/// An ISF input parameter extracted from the metadata `INPUTS` array.
#[derive(Debug, Clone, PartialEq)]
pub struct IsfInput {
    /// Parameter name (becomes a WGSL uniform field).
    pub name: String,
    /// ISF type: `float`, `bool`, `color`, `point2D`, `event`, `long`.
    pub input_type: String,
    /// Default value as raw JSON.
    pub default: Option<serde_json::Value>,
    /// Optional min value.
    pub min: Option<f64>,
    /// Optional max value.
    pub max: Option<f64>,
}

/// Parsed ISF metadata.
#[derive(Debug, Clone)]
pub struct IsfMetadata {
    /// Shader description.
    pub description: Option<String>,
    /// Input parameters.
    pub inputs: Vec<IsfInput>,
    /// Number of passes (only single-pass supported).
    pub pass_count: usize,
}

/// Maximum number of ISF inputs accepted.
const MAX_ISF_INPUTS: usize = 16;

/// Canonical 32-byte Frame uniform + 16-byte Params + entry points.
/// Matches `crates/bp-core/src/shader.rs` and `host/native/*/bp_*_internal.h`.
pub const CANONICAL_FRAME_WGSL: &str = r#"struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dpr: f32,
    pointer: vec2<f32>,
    seed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;
"#;

pub const CANONICAL_PARAMS_WGSL: &str = r#"struct Params {
    speed: f32,
    intensity: f32,
    scale: f32,
    hue_shift: f32,
};

@group(0) @binding(1) var<uniform> params: Params;
"#;

pub const CANONICAL_ENTRY_POINTS_WGSL: &str = r#"
@vertex
fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Extract the `/*{ ... }*/` metadata block from an ISF source file.
/// Returns (json_string_including_braces, glsl_body_after_metadata).
fn extract_metadata_block(source: &str) -> Result<(&str, &str)> {
    let start_marker = "/*";
    let end_marker = "*/";

    let start = source
        .find(start_marker)
        .ok_or(ImportError::IsfMetadataMissing)?;
    let json_start = start + start_marker.len();
    let after_comment = &source[json_start..];
    let brace_offset = after_comment
        .find('{')
        .ok_or(ImportError::IsfMetadataMissing)?;
    let json_start = json_start + brace_offset;

    let end = source[json_start..]
        .find(end_marker)
        .ok_or(ImportError::IsfMetadataMissing)?
        + json_start;

    let json_str = source[json_start..end].trim();
    let body = source[end + end_marker.len()..].trim();

    Ok((json_str, body))
}

/// Parse ISF metadata JSON into a structured form.
fn parse_metadata(json_str: &str) -> Result<IsfMetadata> {
    let value: serde_json::Value = serde_json::from_str(json_str)
        .map_err(|e| ImportError::IsfMetadataInvalid(format!("{e}")))?;

    let obj = value
        .as_object()
        .ok_or_else(|| ImportError::IsfMetadataInvalid("expected JSON object".into()))?;

    let description = obj
        .get("DESCRIPTION")
        .and_then(|v| v.as_str())
        .map(String::from);

    let mut inputs = Vec::new();
    if let Some(inputs_val) = obj.get("INPUTS") {
        let inputs_arr = inputs_val
            .as_array()
            .ok_or_else(|| ImportError::IsfInputsInvalid("expected array".into()))?;

        if inputs_arr.len() > MAX_ISF_INPUTS {
            return Err(ImportError::IsfInputsInvalid(format!(
                "too many inputs: {} (max {MAX_ISF_INPUTS})",
                inputs_arr.len()
            )));
        }

        for entry in inputs_arr {
            let entry_obj = entry.as_object().ok_or_else(|| {
                ImportError::IsfInputsInvalid("entry is not an object".into())
            })?;

            let name = entry_obj
                .get("NAME")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ImportError::IsfInputsInvalid("missing NAME".into()))?
                .to_string();

            let input_type = entry_obj
                .get("TYPE")
                .and_then(|v| v.as_str())
                .unwrap_or("float")
                .to_string();

            if input_type == "image" || input_type == "audio" || input_type == "audioFFT" {
                return Err(ImportError::UnsupportedConstruct(format!(
                    "ISF input type {input_type:?} requires texture/audio infrastructure"
                )));
            }

            let default = entry_obj.get("DEFAULT").cloned();
            let min = entry_obj.get("MIN").and_then(|v| v.as_f64());
            let max = entry_obj.get("MAX").and_then(|v| v.as_f64());

            inputs.push(IsfInput {
                name,
                input_type,
                default,
                min,
                max,
            });
        }
    }

    let pass_count = obj
        .get("PASSES")
        .and_then(|v| v.as_array())
        .map_or(1, |p| p.len());

    if pass_count > 1 {
        return Err(ImportError::UnsupportedConstruct(format!(
            "multi-pass ISF ({pass_count} passes) not supported"
        )));
    }

    Ok(IsfMetadata {
        description,
        inputs,
        pass_count,
    })
}

/// Map an ISF input type to a WGSL uniform-compatible type.
///
/// P0.3: `bool`/`event` -> `f32` (WGSL forbids `bool` in uniform address space).
/// `color` -> `vec4<f32>` (RGBA, not RGB).
fn isf_input_to_wgsl_type(input_type: &str) -> Result<&'static str> {
    match input_type {
        "float" | "long" => Ok("f32"),
        "bool" | "event" => Ok("f32"),
        "color" => Ok("vec4<f32>"),
        "point2D" => Ok("vec2<f32>"),
        other => Err(ImportError::UnsupportedConstruct(format!(
            "ISF input type {other:?}"
        ))),
    }
}

/// Check if an ISF input type needs a `>= 0.5` comparison at usage site.
/// P0.3: `bool`/`event` inputs are stored as `f32` in the uniform.
fn isf_input_is_bool_like(input_type: &str) -> bool {
    matches!(input_type, "bool" | "event")
}

/// Generate the WGSL `Params` uniform struct from ISF inputs.
///
/// P0.3: Each ISF INPUT becomes a field. `bool`/`event` are `f32`,
/// `color` is `vec4<f32>`, `point2D` is `vec2<f32>`.
fn generate_params_struct(inputs: &[IsfInput]) -> Result<String> {
    if inputs.is_empty() {
        // No custom inputs — use the canonical 16-byte Params
        return Ok(CANONICAL_PARAMS_WGSL.to_string());
    }

    let mut out = String::from("struct Params {\n");
    for input in inputs {
        let wgsl_ty = isf_input_to_wgsl_type(&input.input_type)?;
        out.push_str(&format!("    {}: {},\n", sanitize_ident(&input.name), wgsl_ty));
    }
    out.push_str("};\n\n@group(0) @binding(1) var<uniform> params: Params;\n");
    Ok(out)
}

/// Sanitize an identifier for use in WGSL (replace invalid chars).
fn sanitize_ident(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Replace whole-word occurrences of `from` with `to` in `source`.
fn replace_word(source: &str, from: &str, to: &str) -> String {
    let mut result = String::with_capacity(source.len());
    let mut rest = source;

    while let Some(pos) = rest.find(from) {
        let before_ok = pos == 0
            || !rest[..pos]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let after_pos = pos + from.len();
        let after_ok = after_pos >= rest.len()
            || !rest[after_pos..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');

        if before_ok && after_ok {
            result.push_str(&rest[..pos]);
            result.push_str(to);
            rest = &rest[after_pos..];
        } else {
            result.push_str(&rest[..after_pos]);
            rest = &rest[after_pos..];
        }
    }
    result.push_str(rest);
    result
}

/// Replace ISF built-in variable references in GLSL source with WGSL equivalents.
///
/// P0.1: Uses canonical Frame field names (`pointer` not `mouse`, `seed` not `speed`).
fn replace_isf_builtins(body: &str) -> String {
    let mut out = body.to_string();

    out = replace_word(&out, "TIME", "frame.time");
    out = replace_word(&out, "RENDERSIZE", "frame.resolution");
    out = replace_word(&out, "isf_FragNormCoord", "frag_coord");
    out = replace_word(&out, "TT_TIME", "frame.time");
    out = replace_word(&out, "FRAMEINDEX", "u32(frame.time * 60.0)");

    out
}

/// P0.3: Rewrite ISF input names in the body to `params.<name>`.
///
/// For `bool`/`event` inputs (stored as `f32`), wraps usage as `(params.<name> >= 0.5)`.
fn rewrite_input_references(body: &str, inputs: &[IsfInput]) -> String {
    let mut out = body.to_string();
    for input in inputs {
        let sanitized = sanitize_ident(&input.name);
        if isf_input_is_bool_like(&input.input_type) {
            // bool/event: params.x >= 0.5 comparison at usage site
            out = replace_word(&out, &input.name, &format!("(params.{sanitized} >= 0.5)"));
        } else {
            out = replace_word(&out, &input.name, &format!("params.{sanitized}"));
        }
    }
    out
}

/// Find a function definition by name with word-boundary matching.
///
/// P1.6 fix: `void main` must NOT match `void mainImage` — requires that the
/// character after the name is NOT alphanumeric or underscore.
/// Returns (start_of_function, open_brace_pos, close_brace_pos).
fn find_function(source: &str, name: &str) -> Option<(usize, usize, usize)> {
    let mut search_from = 0;

    while let Some(pos) = source[search_from..].find(name) {
        let abs_pos = search_from + pos;
        let after_name = abs_pos + name.len();

        // Word boundary: next char must not be alphanumeric or underscore
        let boundary_ok = after_name >= source.len()
            || !source[after_name..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');

        // Also check the char before is not alphanumeric/underscore (word start)
        let before_ok = abs_pos == 0
            || !source[..abs_pos]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');

        if !boundary_ok || !before_ok {
            search_from = abs_pos + 1;
            continue;
        }

        // Find opening brace after the function name (skip params)
        let brace_start = source[abs_pos..].find('{')? + abs_pos;

        // Find the start of the line containing the function name
        let line_start = source[..abs_pos].rfind('\n').map_or(0, |p| p + 1);
        let func_start = line_start;

        // Find matching close brace (skip comments and strings)
        let mut depth = 0usize;
        let mut i = brace_start;
        let bytes = source.as_bytes();
        while i < bytes.len() {
            // Skip line comments
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            // Skip block comments
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            // Skip string literals
            if bytes[i] == b'"' {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((func_start, brace_start, i));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        return None;
    }
    None
}

/// Extract top-level code outside the main function (helper functions, constants).
///
/// P1.6 fix: preserves helper functions and constants defined before/after `void main()`.
fn extract_top_level_code(source: &str, main_name: &str) -> String {
    let Some((func_start, _, close_brace)) = find_function(source, main_name) else {
        return String::new();
    };

    let before = &source[..func_start];
    let after = &source[close_brace + 1..];

    let mut result = String::new();
    result.push_str(before);
    result.push_str(after);
    result
}

/// Extract the body of `void main() { ... }` from ISF GLSL source.
fn extract_main_body(source: &str) -> Result<String> {
    let Some((_, brace_start, close_brace)) = find_function(source, "main") else {
        return Err(ImportError::UnsupportedConstruct(
            "ISF missing void main()".into(),
        ));
    };

    let body = source[brace_start + 1..close_brace].trim();
    if body.is_empty() {
        return Err(ImportError::EmptySource);
    }

    Ok(body.to_string())
}

/// Convert an ISF `.fs` source string to a validated WGSL module source.
///
/// Returns the complete WGSL source including the canonical `Frame` uniform,
/// generated `Params` uniform from ISF INPUTS, helper prelude, preserved
/// top-level helper functions, and the canonical `shader_vs`/`shader_fs`
/// entry points.
pub fn convert_isf_to_wgsl(source: &str) -> Result<String> {
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: source.len(),
            max: crate::errors::MAX_SHADER_SOURCE_BYTES,
        });
    }

    let (json_str, body) = extract_metadata_block(source)?;
    let metadata = parse_metadata(json_str)?;

    // P1.6: Extract top-level helper functions/constants outside void main()
    let top_level = extract_top_level_code(body, "main");

    // Extract the void main() body
    let main_body = extract_main_body(body)?;

    // Replace ISF built-ins
    let main_body = replace_isf_builtins(&main_body);
    let main_body = replace_word(&main_body, "gl_FragColor", "frag_color");

    // P0.3: Rewrite ISF input references to params.<name>
    let main_body = rewrite_input_references(&main_body, &metadata.inputs);

    // Also rewrite input references in top-level helper functions
    let top_level = rewrite_input_references(&top_level, &metadata.inputs);
    let top_level = replace_isf_builtins(&top_level);

    // Transpile GLSL -> WGSL
    let wgsl_top_level = if top_level.trim().is_empty() {
        String::new()
    } else {
        // P1.6: convert function signatures first, then transpile body
        let sig_converted = glsl::convert_function_signatures(&top_level);
        let t = glsl::transpile_glsl_body(&sig_converted)?;
        glsl::expand_mod_calls(&t)
    };

    let wgsl_body = glsl::transpile_glsl_body(&main_body)?;
    let wgsl_body = glsl::expand_mod_calls(&wgsl_body);

    // Generate Params struct from ISF inputs
    let params_struct = generate_params_struct(&metadata.inputs)?;

    // Assemble the full WGSL module with canonical ABI (P0.1)
    let mut wgsl = String::new();
    wgsl.push_str("// Generated by bp-importers ISF->WGSL converter (ADR-0006)\n");
    if let Some(desc) = &metadata.description {
        wgsl.push_str(&format!("// ISF: {}\n", desc.replace('\n', " ")));
    }
    wgsl.push('\n');
    wgsl.push_str(CANONICAL_FRAME_WGSL);
    wgsl.push('\n');
    wgsl.push_str(&params_struct);
    wgsl.push('\n');
    wgsl.push_str(glsl::WGSL_HELPER_PRELUDE);
    wgsl.push('\n');

    // P1.6: preserved top-level helper functions
    if !wgsl_top_level.trim().is_empty() {
        wgsl.push_str(&wgsl_top_level);
        wgsl.push('\n');
    }

    // P0.1: canonical vertex entry point
    wgsl.push_str(CANONICAL_ENTRY_POINTS_WGSL);
    wgsl.push('\n');

    // P0.1 + P2.8: canonical fragment entry point with Y-flip for ISF
    wgsl.push_str("@fragment\n");
    wgsl.push_str("fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {\n");
    wgsl.push_str("    var frag_color: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);\n");
    // P2.8: Y-flip — ISF/GLSL uses bottom-left origin, WGSL uses top-left
    wgsl.push_str("    let frag_coord: vec2<f32> = vec2<f32>(pos.x, frame.resolution.y - pos.y) / max(frame.resolution, vec2<f32>(1.0, 1.0));\n");
    wgsl.push_str(&indent(&wgsl_body, "    "));
    wgsl.push_str("\n    return frag_color;\n}\n");

    // P0.3: validate with Capabilities::empty()
    validate::check_wgsl(&wgsl)?;

    Ok(wgsl)
}

/// Indent every line of `text` with `prefix`.
fn indent(text: &str, prefix: &str) -> String {
    text.lines()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE_ISF: &str = r#"/*{
        "DESCRIPTION": "Simple gradient",
        "INPUTS": [
            {"NAME": "speed", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.0, "MAX": 4.0}
        ]
    }*/
    void main() {
        vec2 uv = isf_FragNormCoord;
        gl_FragColor = vec4(uv.x, uv.y, 0.5, 1.0);
    }
    "#;

    const ISF_WITH_HELPER: &str = r#"/*{
        "DESCRIPTION": "Helper test"
    }*/
    float helper_fn(float x) {
        return x * 2.0;
    }
    void main() {
        gl_FragColor = vec4(helper_fn(0.5), 0.0, 0.0, 1.0);
    }
    "#;

    const ISF_WITH_BOOL_INPUT: &str = r#"/*{
        "DESCRIPTION": "Bool input test",
        "INPUTS": [
            {"NAME": "enabled", "TYPE": "bool", "DEFAULT": true}
        ]
    }*/
    void main() {
        if (enabled) {
            gl_FragColor = vec4(1.0, 0.0, 0.0, 1.0);
        } else {
            gl_FragColor = vec4(0.0, 0.0, 1.0, 1.0);
        }
    }
    "#;

    const ISF_WITH_COLOR_INPUT: &str = r#"/*{
        "DESCRIPTION": "Color input test",
        "INPUTS": [
            {"NAME": "tint", "TYPE": "color", "DEFAULT": [1.0, 0.5, 0.2, 1.0]}
        ]
    }*/
    void main() {
        gl_FragColor = vec4(tint.rgb, 1.0);
    }
    "#;

    #[test]
    fn extract_metadata_ok() {
        let (json, body) = extract_metadata_block(SIMPLE_ISF).unwrap();
        assert!(json.contains("DESCRIPTION"));
        assert!(body.contains("gl_FragColor"));
    }

    #[test]
    fn extract_metadata_missing() {
        let result = extract_metadata_block("void main() {}");
        assert!(matches!(result, Err(ImportError::IsfMetadataMissing)));
    }

    #[test]
    fn parse_metadata_simple() {
        let (json, _) = extract_metadata_block(SIMPLE_ISF).unwrap();
        let meta = parse_metadata(json).unwrap();
        assert_eq!(meta.description.as_deref(), Some("Simple gradient"));
        assert_eq!(meta.inputs.len(), 1);
        assert_eq!(meta.inputs[0].name, "speed");
        assert_eq!(meta.inputs[0].input_type, "float");
    }

    #[test]
    fn parse_metadata_rejects_image_input() {
        let json = r#"{"INPUTS": [{"NAME": "img", "TYPE": "image"}]}"#;
        let result = parse_metadata(json);
        assert!(matches!(result, Err(ImportError::UnsupportedConstruct(_))));
    }

    #[test]
    fn parse_metadata_rejects_multipass() {
        let json = r#"{"PASSES": [{}, {}]}"#;
        let result = parse_metadata(json);
        assert!(matches!(result, Err(ImportError::UnsupportedConstruct(_))));
    }

    #[test]
    fn isf_type_mapping() {
        // P0.3: bool/event -> f32, color -> vec4<f32>
        assert_eq!(isf_input_to_wgsl_type("float").unwrap(), "f32");
        assert_eq!(isf_input_to_wgsl_type("bool").unwrap(), "f32");
        assert_eq!(isf_input_to_wgsl_type("event").unwrap(), "f32");
        assert_eq!(isf_input_to_wgsl_type("color").unwrap(), "vec4<f32>");
        assert_eq!(isf_input_to_wgsl_type("point2D").unwrap(), "vec2<f32>");
        assert!(isf_input_to_wgsl_type("image").is_err());
    }

    #[test]
    fn isf_bool_like_detection() {
        assert!(isf_input_is_bool_like("bool"));
        assert!(isf_input_is_bool_like("event"));
        assert!(!isf_input_is_bool_like("float"));
        assert!(!isf_input_is_bool_like("color"));
    }

    #[test]
    fn replace_word_boundary() {
        assert_eq!(replace_word("TIME + MYTIME", "TIME", "t"), "t + MYTIME");
        assert_eq!(replace_word("RENDERSIZE.x", "RENDERSIZE", "res"), "res.x");
    }

    #[test]
    fn sanitize_ident_works() {
        assert_eq!(sanitize_ident("my-input"), "my_input");
        assert_eq!(sanitize_ident("speed"), "speed");
    }

    // P1.6 regression: find_function word boundary — "main" must not match "mainImage"
    #[test]
    fn find_function_word_boundary() {
        let src = "void mainImage(out vec4 c, in vec2 p) { }";
        assert!(find_function(src, "main").is_none(), "main must not match mainImage");
        assert!(find_function(src, "mainImage").is_some(), "mainImage should match");
    }

    // P1.6 regression: helper functions outside main are preserved
    #[test]
    fn extract_top_level_preserves_helpers() {
        let top = extract_top_level_code(ISF_WITH_HELPER, "main");
        assert!(top.contains("helper_fn"), "helper function preserved: {top}");
    }

    // P0.3 regression: bool input rewritten to params.x >= 0.5
    #[test]
    fn rewrite_bool_input_to_params() {
        let inputs = vec![IsfInput {
            name: "enabled".into(),
            input_type: "bool".into(),
            default: None,
            min: None,
            max: None,
        }];
        let body = "if (enabled) { return; }";
        let out = rewrite_input_references(body, &inputs);
        assert!(out.contains("params.enabled >= 0.5"), "got: {out}");
    }

    // P0.3 regression: float input rewritten to params.x
    #[test]
    fn rewrite_float_input_to_params() {
        let inputs = vec![IsfInput {
            name: "speed".into(),
            input_type: "float".into(),
            default: None,
            min: None,
            max: None,
        }];
        let body = "float s = speed * 2.0;";
        let out = rewrite_input_references(body, &inputs);
        assert!(out.contains("params.speed"), "got: {out}");
    }

    #[test]
    fn convert_simple_isf() {
        let result = convert_isf_to_wgsl(SIMPLE_ISF);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        // P0.1: canonical ABI checks
        assert!(wgsl.contains("struct Frame"), "Frame struct present");
        assert!(wgsl.contains("dpr: f32"), "canonical dpr field");
        assert!(wgsl.contains("pointer: vec2<f32>"), "canonical pointer field");
        assert!(wgsl.contains("seed: f32"), "canonical seed field");
        assert!(wgsl.contains("fn shader_vs"), "vertex entry point");
        assert!(wgsl.contains("fn shader_fs"), "fragment entry point");
        assert!(wgsl.contains("@group(0) @binding(0)"), "Frame binding");
        assert!(wgsl.contains("@group(0) @binding(1)"), "Params binding");
        // P0.3: input appears as Params struct field
        assert!(wgsl.contains("speed: f32"), "input as Params field: {wgsl}");
        // P2.8: Y-flip
        assert!(wgsl.contains("frame.resolution.y - pos.y"), "Y-flip present");
    }

    // P1.6 regression: helper functions preserved in output
    #[test]
    fn convert_isf_with_helper() {
        let result = convert_isf_to_wgsl(ISF_WITH_HELPER);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        assert!(wgsl.contains("helper_fn"), "helper preserved in WGSL output");
    }

    // P0.3 regression: bool input produces f32 field + >= 0.5 comparison
    #[test]
    fn convert_isf_with_bool_input() {
        let result = convert_isf_to_wgsl(ISF_WITH_BOOL_INPUT);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        assert!(wgsl.contains("enabled: f32"), "bool input as f32 field: {wgsl}");
        assert!(wgsl.contains("params.enabled >= 0.5"), "bool comparison: {wgsl}");
    }

    // P0.3 regression: color input produces vec4<f32> field
    #[test]
    fn convert_isf_with_color_input() {
        let result = convert_isf_to_wgsl(ISF_WITH_COLOR_INPUT);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        assert!(wgsl.contains("tint: vec4<f32>"), "color as vec4<f32>: {wgsl}");
    }

    #[test]
    fn convert_isf_source_too_large() {
        let big = format!("/*{{}}*/ {}", "x".repeat(crate::errors::MAX_SHADER_SOURCE_BYTES + 1));
        let result = convert_isf_to_wgsl(&big);
        assert!(matches!(result, Err(ImportError::SourceTooLarge { .. })));
    }

    #[test]
    fn convert_isf_missing_metadata() {
        let result = convert_isf_to_wgsl("void main() { gl_FragColor = vec4(1.0); }");
        assert!(matches!(result, Err(ImportError::IsfMetadataMissing)));
    }
}
