//! ISF (Interactive Shader Format) `.fs` -> WGSL converter.
//!
//! Parses the `/*{ ... }*/` JSON metadata block (INPUTS, PASSES, etc.) and
//! translates the GLSL fragment body to WGSL targeting Bloodpaper's standard
//! `Frame` uniform. Every output is validated through naga before returning.

use crate::errors::{ImportError, Result};
use crate::glsl;
use crate::validate;

/// An ISF input parameter extracted from the metadata `INPUTS` array.
#[derive(Debug, Clone, PartialEq)]
pub struct IsfInput {
    /// Parameter name (becomes a WGSL uniform field).
    pub name: String,
    /// ISF type: `float`, `bool`, `color`, `point2D`, `event`, `image`, etc.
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

/// Extract the `/*{ ... }*/` metadata block from an ISF source file.
/// Returns (json_string_including_braces, glsl_body).
fn extract_metadata_block(source: &str) -> Result<(&str, &str)> {
    let start_marker = "/*";
    let end_marker = "*/";

    let start = source
        .find(start_marker)
        .ok_or(ImportError::IsfMetadataMissing)?;
    // The JSON object starts at the `{` after `/*`
    let json_start = start + start_marker.len();
    // Skip whitespace to find `{`
    let after_comment = &source[json_start..];
    let brace_offset = after_comment
        .find('{')
        .ok_or(ImportError::IsfMetadataMissing)?;
    let json_start = json_start + brace_offset;

    let end = source[json_start..]
        .find(end_marker)
        .ok_or(ImportError::IsfMetadataMissing)?
        + json_start;

    // The JSON includes the opening `{` and the closing `}` before `*/`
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

            // Reject image inputs (require texture sampling infrastructure)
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

/// Map an ISF input type to a WGSL type.
fn isf_input_to_wgsl_type(input_type: &str) -> Result<&'static str> {
    match input_type {
        "float" => Ok("f32"),
        "bool" | "event" => Ok("bool"),
        "color" => Ok("vec3<f32>"),
        "point2D" => Ok("vec2<f32>"),
        "long" => Ok("f32"),
        other => Err(ImportError::UnsupportedConstruct(format!(
            "ISF input type {other:?}"
        ))),
    }
}

/// Generate the WGSL `Params` uniform struct from ISF inputs.
fn generate_params_struct(inputs: &[IsfInput]) -> Result<String> {
    if inputs.is_empty() {
        return Ok(String::new());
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

/// Replace ISF built-in variable references in GLSL source with WGSL equivalents.
fn replace_isf_builtins(body: &str) -> String {
    let mut out = body.to_string();

    // TIME -> frame.time
    out = replace_word(&out, "TIME", "frame.time");
    // RENDERSIZE -> frame.resolution
    out = replace_word(&out, "RENDERSIZE", "frame.resolution");
    // isf_FragNormCoord -> frag_coord (caller provides)
    out = replace_word(&out, "isf_FragNormCoord", "frag_coord");
    // TT_TIME -> frame.time (triangle wave, approximated as time)
    out = replace_word(&out, "TT_TIME", "frame.time");
    // FRAMEINDEX -> u32(frame.time * 60.0)
    out = replace_word(&out, "FRAMEINDEX", "u32(frame.time * 60.0)");
    // BACKGROUND -> handled by caller (not supported in single-pass)
    // IMG_THIS, IMG_NORM -> not supported (rejected at metadata level)

    out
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

/// Extract the body of `void main() { ... }` from ISF GLSL source.
///
/// ISF fragment shaders wrap their code in `void main() { ... }` with
/// `gl_FragColor` as the output. We extract the inner body and rename
/// `gl_FragColor` to a WGSL-friendly local.
fn extract_main_body(source: &str) -> Result<String> {
    let fn_pos = source
        .find("void main")
        .or_else(|| source.find("void  main"))
        .ok_or_else(|| ImportError::UnsupportedConstruct("ISF missing void main()".into()))?;

    let brace_start = source[fn_pos..]
        .find('{')
        .ok_or_else(|| ImportError::UnsupportedConstruct("main() has no body".into()))?
        + fn_pos;

    let mut depth = 0usize;
    let mut body_end = brace_start;
    for (offset, c) in source[brace_start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    body_end = brace_start + offset;
                    break;
                }
            }
            _ => {}
        }
    }

    if depth != 0 {
        return Err(ImportError::UnbalancedDelimiters(
            "main() body has unclosed braces".into(),
        ));
    }

    let body = source[brace_start + 1..body_end].trim();
    if body.is_empty() {
        return Err(ImportError::EmptySource);
    }

    Ok(body.to_string())
}

/// Convert an ISF `.fs` source string to a validated WGSL module source.
///
/// Returns the complete WGSL source including the `Frame` uniform, optional
/// `Params` uniform, helper prelude, and the translated fragment entry point.
pub fn convert_isf_to_wgsl(source: &str) -> Result<String> {
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: source.len(),
            max: crate::errors::MAX_SHADER_SOURCE_BYTES,
        });
    }

    let (json_str, body) = extract_metadata_block(source)?;
    let metadata = parse_metadata(json_str)?;

    // Extract the void main() body and replace ISF built-ins
    let body = extract_main_body(body)?;
    let body = replace_isf_builtins(&body);
    let body = replace_word(&body, "gl_FragColor", "frag_color");

    // Transpile GLSL body to WGSL
    let wgsl_body = glsl::transpile_glsl_body(&body)?;
    let wgsl_body = glsl::expand_mod_calls(&wgsl_body);

    // Generate Params struct
    let params_struct = generate_params_struct(&metadata.inputs)?;

    // Assemble the full WGSL module
    let mut wgsl = String::new();
    wgsl.push_str("// Generated by bp-importers ISF->WGSL converter (ADR-0006)\n");
    if let Some(desc) = &metadata.description {
        wgsl.push_str(&format!("// ISF: {}\n", desc.replace('\n', " ")));
    }
    wgsl.push_str("\nstruct Frame {\n");
    wgsl.push_str("    resolution: vec2<f32>,\n");
    wgsl.push_str("    time: f32,\n");
    wgsl.push_str("    dt: f32,\n");
    wgsl.push_str("    mouse: vec2<f32>,\n");
    wgsl.push_str("    speed: f32,\n");
    wgsl.push_str("    pad: f32,\n");
    wgsl.push_str("};\n\n");
    wgsl.push_str("@group(0) @binding(0) var<uniform> frame: Frame;\n\n");

    if !params_struct.is_empty() {
        wgsl.push_str(&params_struct);
        wgsl.push('\n');
    }

    wgsl.push_str(glsl::WGSL_HELPER_PRELUDE);
    wgsl.push('\n');

    // Fragment entry point
    wgsl.push_str("@fragment\n");
    wgsl.push_str("fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {\n");
    wgsl.push_str("    var frag_color: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);\n");
    wgsl.push_str("    let frag_coord: vec2<f32> = position.xy / frame.resolution;\n");
    wgsl.push_str(&indent(&wgsl_body, "    "));
    wgsl.push_str("\n    return frag_color;\n}\n");

    // Validate through naga before returning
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
    fn parse_metadata_too_many_inputs() {
        let mut inputs = String::new();
        for i in 0..20 {
            if i > 0 {
                inputs.push(',');
            }
            inputs.push_str(&format!(r#"{{"NAME": "in{}", "TYPE": "float"}}"#, i));
        }
        let json = format!(r#"{{"INPUTS": [{}]}}"#, inputs);
        let result = parse_metadata(&json);
        assert!(matches!(result, Err(ImportError::IsfInputsInvalid(_))));
    }

    #[test]
    fn isf_type_mapping() {
        assert_eq!(isf_input_to_wgsl_type("float").unwrap(), "f32");
        assert_eq!(isf_input_to_wgsl_type("bool").unwrap(), "bool");
        assert_eq!(isf_input_to_wgsl_type("color").unwrap(), "vec3<f32>");
        assert_eq!(isf_input_to_wgsl_type("point2D").unwrap(), "vec2<f32>");
        assert!(isf_input_to_wgsl_type("image").is_err());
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

    #[test]
    fn convert_simple_isf() {
        let result = convert_isf_to_wgsl(SIMPLE_ISF);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        assert!(wgsl.contains("struct Frame"));
        assert!(wgsl.contains("@fragment"));
        assert!(wgsl.contains("fn fs_main"));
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
