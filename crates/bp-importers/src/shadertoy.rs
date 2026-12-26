//! Shadertoy `mainImage` GLSL -> WGSL converter.
//!
//! Translates user-supplied local `.glsl` / paste files using the Shadertoy
//! entry point `mainImage(out vec4 fragColor, in vec2 fragCoord)` and built-in
//! uniforms (`iTime`, `iResolution`, `iFrame`, `iMouse`) to WGSL targeting
//! Rastra's canonical `Frame`/`Params` uniform ABI (ADR-0006).
//!
//! ZERO bundled `CC BY-NC-SA` shaders — this converter processes only
//! user-supplied local files at runtime.
//!
//! P0.1: Emits canonical `shader_vs`/`shader_fs` entry points and the standard
//! 32-byte `Frame` + 16-byte `Params` uniform layout.
//! P1.6: Top-level helper functions outside `mainImage` are preserved.
//! P2.8: Y-flip applied for Shadertoy's bottom-left origin convention.

use crate::errors::{ImportError, Result};
use crate::glsl;
use crate::isf::{
    CANONICAL_ENTRY_POINTS_WGSL, CANONICAL_FRAME_WGSL, CANONICAL_PARAMS_WGSL,
};
use crate::validate;

/// Shadertoy built-in uniform names and their WGSL replacements.
/// P0.1: Uses canonical Frame field names (`pointer` not `mouse`).
const SHADERTOY_BUILTINS: &[(&str, &str)] = &[
    ("iTime", "frame.time"),
    ("iTimeDelta", "frame.dpr"),
    ("iFrame", "u32(frame.time * 60.0)"),
    ("iResolution", "frame.resolution"),
    ("iMouse", "frame.pointer"),
    ("iChannelTime", "frame.time"),
    ("iChannelResolution", "frame.resolution"),
    ("iDate", "vec4<f32>(0.0)"),
    ("iSampleRate", "f32(44100.0)"),
];

/// Replace whole-word occurrences of `from` with `to` (safe on empty `from`, comments, `.member`).
#[cfg(test)]
fn replace_word(source: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return source.to_string();
    }
    let mut map = std::collections::HashMap::new();
    map.insert(from, to.to_string());
    glsl::rewrite_identifiers(source, &map)
}

/// Replace Shadertoy built-in uniforms in GLSL source in a single pass.
fn replace_shadertoy_builtins(body: &str) -> String {
    let mut map = std::collections::HashMap::new();
    for (from, to) in SHADERTOY_BUILTINS {
        map.insert(*from, (*to).to_string());
    }
    glsl::rewrite_identifiers(body, &map)
}

fn rewrite_shadertoy_all(body: &str, out_name: &str, in_name: &str) -> String {
    let mut map = std::collections::HashMap::new();
    for (from, to) in SHADERTOY_BUILTINS {
        map.insert(*from, (*to).to_string());
    }
    if !out_name.is_empty() {
        map.insert(out_name, "frag_color".to_string());
    }
    if !in_name.is_empty() {
        map.insert(in_name, "frag_coord".to_string());
    }
    glsl::rewrite_identifiers(body, &map)
}

/// Public wrapper for debugging/testing.
#[doc(hidden)]
#[must_use]
pub fn replace_shadertoy_builtins_pub(body: &str) -> String {
    replace_shadertoy_builtins(body)
}

/// Find a function definition by name with word-boundary matching.
///
/// P1.6 fix: `void main` must NOT match `void mainImage`.
/// Returns (start_of_function, open_brace_pos, close_brace_pos).
fn find_function(source: &str, name: &str) -> Option<(usize, usize, usize)> {
    let mut search_from = 0;

    while let Some(pos) = source[search_from..].find(name) {
        let abs_pos = search_from + pos;
        let after_name = abs_pos + name.len();

        let boundary_ok = after_name >= source.len()
            || !source[after_name..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');

        let before_ok = abs_pos == 0
            || !source[..abs_pos]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');

        if !boundary_ok || !before_ok {
            search_from = abs_pos + 1;
            continue;
        }

        let brace_start = source[abs_pos..].find('{')? + abs_pos;
        let line_start = source[..abs_pos].rfind('\n').map_or(0, |p| p + 1);
        let func_start = line_start;

        let mut depth = 0usize;
        let mut i = brace_start;
        let bytes = source.as_bytes();
        while i < bytes.len() {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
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

/// Extract top-level code outside the mainImage function (helper functions, constants).
///
/// P1.6 fix: preserves helper functions and constants defined before/after `mainImage`.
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

/// Extract `(out_name, in_name, body)` from `mainImage(out vec4 O, in vec2 U) { ... }` (`A14-P1-07`).
fn extract_main_image_parts(source: &str) -> Result<(String, String, String)> {
    let Some((func_start, brace_start, close_brace)) = find_function(source, "mainImage") else {
        return Err(ImportError::ShadertoyEntryMissing);
    };
    let header = &source[func_start..brace_start];
    let (out_name, in_name) = if let (Some(lp), Some(rp)) = (header.find('('), header.rfind(')')) {
        if rp > lp {
            let mut names: Vec<String> = Vec::new();
            for part in header[lp + 1..rp].split(',') {
                if let Some(last) = part.split_whitespace().last() {
                    let clean = last.trim_matches(|c: char| !(c.is_alphanumeric() || c == '_'));
                    if !clean.is_empty() {
                        names.push(clean.to_string());
                    }
                }
            }
            if names.len() == 2 {
                (names.remove(0), names.remove(0))
            } else {
                ("fragColor".to_string(), "fragCoord".to_string())
            }
        } else {
            ("fragColor".to_string(), "fragCoord".to_string())
        }
    } else {
        ("fragColor".to_string(), "fragCoord".to_string())
    };
    let body = source[brace_start + 1..close_brace].trim();
    if body.is_empty() {
        return Err(ImportError::EmptySource);
    }
    Ok((out_name, in_name, body.to_string()))
}

#[cfg(test)]
fn extract_main_image_body(source: &str) -> Result<String> {
    extract_main_image_parts(source).map(|(_, _, b)| b)
}

/// Check for unsupported Shadertoy constructs in the source.
fn check_unsupported(source: &str) -> Result<()> {
    let unsupported = [
        ("iChannel0", "texture channel iChannel0 requires sampler infrastructure"),
        ("iChannel1", "texture channel iChannel1 requires sampler infrastructure"),
        ("iChannel2", "texture channel iChannel2 requires sampler infrastructure"),
        ("iChannel3", "texture channel iChannel3 requires sampler infrastructure"),
        ("texture2D(", "texture2D() requires sampler infrastructure"),
        ("texture(", "texture() requires sampler infrastructure"),
        ("mainVR(", "mainVR() is not supported"),
        ("mainCubemap(", "mainCubemap() is not supported"),
        ("mainSound(", "mainSound() audio is not supported"),
    ];

    for (pattern, msg) in &unsupported {
        if source.contains(pattern) {
            return Err(ImportError::UnsupportedConstruct((*msg).into()));
        }
    }
    Ok(())
}

/// Convert a Shadertoy GLSL source string to a validated WGSL module source.
///
/// The input must contain `mainImage(out vec4 fragColor, in vec2 fragCoord)`.
/// Returns the complete WGSL source with the canonical `Frame`/`Params` uniforms,
/// preserved helper functions, and `shader_vs`/`shader_fs` entry points.
pub fn convert_shadertoy_to_wgsl(source: &str) -> Result<String> {
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: source.len(),
            max: crate::errors::MAX_SHADER_SOURCE_BYTES,
        });
    }
    if source.trim().is_empty() {
        return Err(ImportError::EmptySource);
    }

    check_unsupported(source)?;

    // P1.6: Extract top-level helper functions/constants outside mainImage
    let top_level = extract_top_level_code(source, "mainImage");

    let (out_name, in_name, body) = extract_main_image_parts(source)?;
    let body = rewrite_shadertoy_all(&body, &out_name, &in_name);

    // Also process top-level code
    let top_level = replace_shadertoy_builtins(&top_level);

    // Transpile GLSL -> WGSL
    let wgsl_top_level = if top_level.trim().is_empty() {
        String::new()
    } else {
        // P1.6: convert function signatures first, then transpile body
        let sig_converted = glsl::convert_function_signatures(&top_level);
        let t = glsl::transpile_glsl_body(&sig_converted)?;
        glsl::expand_mod_calls(&t)
    };

    let wgsl_body = glsl::transpile_glsl_body(&body)?;
    let wgsl_body = glsl::expand_mod_calls(&wgsl_body);

    // Assemble the full WGSL module with canonical ABI (P0.1)
    let mut wgsl = String::new();
    wgsl.push_str("// Generated by bp-importers Shadertoy->WGSL converter (ADR-0006)\n");
    wgsl.push_str("// User-supplied local file. Zero bundled CC BY-NC-SA shaders.\n\n");
    wgsl.push_str(CANONICAL_FRAME_WGSL);
    wgsl.push('\n');
    wgsl.push_str(CANONICAL_PARAMS_WGSL);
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

    // P0.1 + P2.8: canonical fragment entry point with Y-flip for Shadertoy
    wgsl.push_str("@fragment\n");
    wgsl.push_str("fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {\n");
    wgsl.push_str("    var frag_color: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);\n");
    // P2.8: Y-flip — Shadertoy fragCoord uses bottom-left origin, WGSL uses top-left
    wgsl.push_str("    let frag_coord: vec2<f32> = vec2<f32>(pos.x, frame.resolution.y - pos.y);\n");
    wgsl.push_str(&indent(&wgsl_body, "    "));
    wgsl.push_str("\n    return frag_color;\n}\n");

    // Validate entry points (`shader_vs` + `shader_fs`) with Capabilities::empty() (`A14-P1-02`).
    validate::validate_shader_module(&wgsl)?;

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

    const SIMPLE_SHADERTOY: &str = r#"
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    vec3 col = 0.5 + 0.5 * cos(iTime + uv.xyx + vec3(0.0, 2.0, 4.0));
    fragColor = vec4(col, 1.0);
}
"#;

    const PLASMA_SHADERTOY: &str = r#"
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float t = iTime * 0.5;
    float v = sin(uv.x * 10.0 + t) + sin(uv.y * 10.0 + t);
    v += sin((uv.x + uv.y) * 10.0 + t);
    vec3 col = vec3(0.5 + 0.5 * sin(v * 3.14159));
    fragColor = vec4(col, 1.0);
}
"#;

    const SHADERTOY_WITH_HELPER: &str = r#"
float hash(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float h = hash(uv * 100.0);
    fragColor = vec4(vec3(h), 1.0);
}
"#;

    #[test]
    fn extract_main_image_ok() {
        let body = extract_main_image_body(SIMPLE_SHADERTOY).unwrap();
        assert!(body.contains("fragColor"));
        assert!(body.contains("iResolution"));
    }

    #[test]
    fn extract_main_image_missing() {
        let result = extract_main_image_body("void foo() {}");
        assert!(matches!(result, Err(ImportError::ShadertoyEntryMissing)));
    }

    // P1.6 regression: find_function word boundary
    #[test]
    fn find_function_word_boundary() {
        let src = "void mainImage(out vec4 c, in vec2 p) { }";
        assert!(find_function(src, "main").is_none(), "main must not match mainImage");
        assert!(find_function(src, "mainImage").is_some());
    }

    // P1.6 regression: helper functions outside mainImage are preserved
    #[test]
    fn extract_top_level_preserves_helpers() {
        let top = extract_top_level_code(SHADERTOY_WITH_HELPER, "mainImage");
        assert!(top.contains("hash"), "helper function preserved: {top}");
    }

    #[test]
    fn replace_builtin_i_time() {
        let out = replace_shadertoy_builtins("float t = iTime;");
        assert!(out.contains("frame.time"));
        assert!(!out.contains("iTime;"));
    }

    #[test]
    fn replace_builtin_i_resolution() {
        let out = replace_shadertoy_builtins("vec2 r = iResolution.xy;");
        assert!(out.contains("frame.resolution.xy"));
    }

    #[test]
    fn replace_builtin_preserves_prefix() {
        let out = replace_shadertoy_builtins("float my_iTime_val = 1.0;");
        assert!(out.contains("my_iTime_val"));
    }

    // P0.1 regression: iMouse maps to frame.pointer (canonical name)
    #[test]
    fn replace_builtin_i_mouse_to_pointer() {
        let out = replace_shadertoy_builtins("vec4 m = iMouse;");
        assert!(out.contains("frame.pointer"), "got: {out}");
    }

    #[test]
    fn check_unsupported_rejects_i_channel() {
        let src = "void mainImage(out vec4 c, in vec2 p) { vec4 c0 = texture(iChannel0, p); }";
        let result = check_unsupported(src);
        assert!(matches!(result, Err(ImportError::UnsupportedConstruct(_))));
    }

    #[test]
    fn check_unsupported_rejects_main_vr() {
        let src = "void mainVR(out vec4 c, in vec2 p, in vec3 ro, in vec3 rd) {}";
        let result = check_unsupported(src);
        assert!(matches!(result, Err(ImportError::UnsupportedConstruct(_))));
    }

    #[test]
    fn check_unsupported_ok() {
        assert!(check_unsupported(SIMPLE_SHADERTOY).is_ok());
    }

    #[test]
    fn convert_simple_shadertoy() {
        let result = convert_shadertoy_to_wgsl(SIMPLE_SHADERTOY);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        // P0.1: canonical ABI checks
        assert!(wgsl.contains("struct Frame"), "Frame struct");
        assert!(wgsl.contains("dpr: f32"), "canonical dpr field");
        assert!(wgsl.contains("pointer: vec2<f32>"), "canonical pointer field");
        assert!(wgsl.contains("seed: f32"), "canonical seed field");
        assert!(wgsl.contains("struct Params"), "Params struct");
        assert!(wgsl.contains("fn shader_vs"), "vertex entry point");
        assert!(wgsl.contains("fn shader_fs"), "fragment entry point");
        assert!(wgsl.contains("frame.time"), "iTime mapped");
        assert!(wgsl.contains("frame.resolution"), "iResolution mapped");
        // P2.8: Y-flip
        assert!(wgsl.contains("frame.resolution.y - pos.y"), "Y-flip present");
    }

    #[test]
    fn convert_plasma_shadertoy() {
        let result = convert_shadertoy_to_wgsl(PLASMA_SHADERTOY);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
    }

    // P1.6 regression: helper functions preserved in output
    #[test]
    fn convert_shadertoy_with_helper() {
        let result = convert_shadertoy_to_wgsl(SHADERTOY_WITH_HELPER);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
        let wgsl = result.unwrap();
        assert!(wgsl.contains("hash"), "helper preserved in WGSL output");
    }

    #[test]
    fn convert_shadertoy_too_large() {
        let big = "x".repeat(crate::errors::MAX_SHADER_SOURCE_BYTES + 1);
        let result = convert_shadertoy_to_wgsl(&big);
        assert!(matches!(result, Err(ImportError::SourceTooLarge { .. })));
    }

    #[test]
    fn convert_shadertoy_empty() {
        let result = convert_shadertoy_to_wgsl("   ");
        assert!(matches!(result, Err(ImportError::EmptySource)));
    }

    #[test]
    fn convert_shadertoy_missing_entry() {
        let result = convert_shadertoy_to_wgsl("void foo() { }");
        assert!(matches!(result, Err(ImportError::ShadertoyEntryMissing)));
    }

    #[test]
    fn shadertoy_custom_param_names_and_void_helper_work() {
        let src = r#"
void helper_noop(float v) {
    float x = v;
}
void mainImage(out vec4 O, in vec2 U) {
    vec2 uv = U / iResolution.xy;
    helper_noop(uv.x);
    O = vec4(uv, 0.5, 1.0);
}
"#;
        let wgsl = convert_shadertoy_to_wgsl(src).expect("custom O/U params + void helper");
        assert!(wgsl.contains("fn helper_noop"));
        assert!(wgsl.contains("fn shader_fs"));
        assert_eq!(replace_word("vec4(1.0)", "", "x"), "vec4(1.0)");
    }

    #[test]
    fn shadertoy_unclosed_block_comment_and_cross_nesting_rejected() {
        let bad_comment = r#"/* unclosed
        void mainImage(out vec4 c, in vec2 u) { c = vec4(1.0); }"#;
        assert!(convert_shadertoy_to_wgsl(bad_comment).is_err());

        let bad_nesting = r#"void mainImage(out vec4 c, in vec2 u) { float x = (1.0]; c = vec4(x); }"#;
        assert!(convert_shadertoy_to_wgsl(bad_nesting).is_err());
    }
}
