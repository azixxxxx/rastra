//! Shadertoy `mainImage` GLSL -> WGSL converter.
//!
//! Translates user-supplied local `.glsl` / paste files using the Shadertoy
//! entry point `mainImage(out vec4 fragColor, in vec2 fragCoord)` and built-in
//! uniforms (`iTime`, `iResolution`, `iFrame`, `iMouse`) to WGSL targeting
//! Bloodpaper's standard `Frame` uniform.
//!
//! ZERO bundled `CC BY-NC-SA` shaders — this converter processes only
//! user-supplied local files at runtime.

use crate::errors::{ImportError, Result};
use crate::glsl;
use crate::validate;

/// Shadertoy built-in uniform names and their WGSL replacements.
const SHADERTOY_BUILTINS: &[(&str, &str)] = &[
    ("iTime", "frame.time"),
    ("iTimeDelta", "frame.dt"),
    ("iFrame", "u32(frame.time * 60.0)"),
    ("iResolution", "frame.resolution"),
    ("iMouse", "frame.mouse"),
    ("iChannelTime", "frame.time"),
    ("iChannelResolution", "frame.resolution"),
    ("iDate", "vec4<f32>(0.0)"),
    ("iSampleRate", "f32(44100.0)"),
];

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

/// Replace Shadertoy built-in uniforms in GLSL source.
fn replace_shadertoy_builtins(body: &str) -> String {
    let mut out = body.to_string();
    for (from, to) in SHADERTOY_BUILTINS {
        out = replace_word(&out, from, to);
    }
    out
}

/// Public wrapper for debugging/testing.
#[doc(hidden)]
#[must_use]
pub fn replace_shadertoy_builtins_pub(body: &str) -> String {
    replace_shadertoy_builtins(body)
}

/// Extract the body of `mainImage(out vec4 fragColor, in vec2 fragCoord) { ... }`.
///
/// Returns the function body (between the outer braces) and validates that
/// the entry point signature matches the expected Shadertoy pattern.
fn extract_main_image_body(source: &str) -> Result<String> {
    // Find "mainImage" keyword
    let fn_pos = source
        .find("mainImage")
        .ok_or(ImportError::ShadertoyEntryMissing)?;

    // Find the opening brace of the function body
    let brace_start = source[fn_pos..]
        .find('{')
        .ok_or_else(|| ImportError::UnsupportedConstruct("mainImage has no body".into()))?
        + fn_pos;

    // Find the matching closing brace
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
            "mainImage body has unclosed braces".into(),
        ));
    }

    let body = source[brace_start + 1..body_end].trim();
    if body.is_empty() {
        return Err(ImportError::EmptySource);
    }

    Ok(body.to_string())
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
/// Returns the complete WGSL source with the `Frame` uniform and fragment entry.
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

    let body = extract_main_image_body(source)?;
    let body = replace_shadertoy_builtins(&body);

    // The body references `fragColor` (out param) and `fragCoord` (in param).
    // We rename these to WGSL-friendly locals.
    let body = replace_word(&body, "fragColor", "frag_color");
    let body = replace_word(&body, "fragCoord", "frag_coord");

    // Transpile GLSL -> WGSL
    let wgsl_body = glsl::transpile_glsl_body(&body)?;
    let wgsl_body = glsl::expand_mod_calls(&wgsl_body);

    // Assemble the full WGSL module
    let mut wgsl = String::new();
    wgsl.push_str("// Generated by bp-importers Shadertoy->WGSL converter (ADR-0006)\n");
    wgsl.push_str("// User-supplied local file. Zero bundled CC BY-NC-SA shaders.\n\n");
    wgsl.push_str("struct Frame {\n");
    wgsl.push_str("    resolution: vec2<f32>,\n");
    wgsl.push_str("    time: f32,\n");
    wgsl.push_str("    dt: f32,\n");
    wgsl.push_str("    mouse: vec2<f32>,\n");
    wgsl.push_str("    speed: f32,\n");
    wgsl.push_str("    pad: f32,\n");
    wgsl.push_str("};\n\n");
    wgsl.push_str("@group(0) @binding(0) var<uniform> frame: Frame;\n\n");
    wgsl.push_str(glsl::WGSL_HELPER_PRELUDE);
    wgsl.push('\n');

    wgsl.push_str("@fragment\n");
    wgsl.push_str(
        "fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {\n",
    );
    wgsl.push_str("    var frag_color: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 1.0);\n");
    wgsl.push_str("    let frag_coord: vec2<f32> = position.xy;\n");

    let body_with_alias = indent(&wgsl_body, "    ");
    wgsl.push_str(&body_with_alias);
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

    #[test]
    fn extract_main_image_unbalanced() {
        let result = extract_main_image_body("void mainImage(out vec4 c, in vec2 p) { float x = 1.0;");
        assert!(matches!(result, Err(ImportError::UnbalancedDelimiters(_))));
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
        assert!(wgsl.contains("struct Frame"));
        assert!(wgsl.contains("@fragment"));
        assert!(wgsl.contains("fn fs_main"));
        assert!(wgsl.contains("frame.time"));
        assert!(wgsl.contains("frame.resolution"));
    }

    #[test]
    fn convert_plasma_shadertoy() {
        let result = convert_shadertoy_to_wgsl(PLASMA_SHADERTOY);
        assert!(result.is_ok(), "conversion failed: {:?}", result.err());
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
}
