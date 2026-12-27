//! Naga-based WGSL validation and cross-compilation helpers.
//!
//! Every converter validates its generated WGSL through `naga::front::wgsl::parse_str`
//! before returning. Golden tests additionally compile to MSL and HLSL SM 5.0.
//!
//! P0.3 fix: uses `Capabilities::empty()` (not `Capabilities::all()`) so validation
//! matches the restricted capability set of the target runtime — no bindless, no
//! advanced features that the native backends don't guarantee.

use crate::errors::{ImportError, Result};

/// Maximum delimiter nesting accepted before recursive WGSL parsing.
pub const MAX_WGSL_NESTING_DEPTH: usize = 64;
/// Maximum consecutive unary operator chain accepted before recursive WGSL parsing.
pub const MAX_WGSL_UNARY_CHAIN: usize = 64;

/// Reject parser recursion bombs before `naga` sees untrusted WGSL.
///
/// WGSL block comments nest. Comments and quoted literals are skipped so their
/// contents cannot trigger false positives. The scan is byte-oriented and only
/// slices at ASCII delimiter boundaries, preserving UTF-8 safety.
pub fn prefilter_wgsl_structure(source: &str) -> Result<()> {
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut unary = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut nested = 1usize;
            while i < bytes.len() && nested > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    nested += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    nested -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            unary = 0;
            continue;
        }
        match bytes[i] {
            b'(' | b'{' | b'[' => {
                depth += 1;
                if depth > MAX_WGSL_NESTING_DEPTH {
                    return Err(ImportError::SafetyLimitExceeded(format!(
                        "WGSL nesting depth exceeds {MAX_WGSL_NESTING_DEPTH}"
                    )));
                }
                unary = 0;
            }
            b')' | b'}' | b']' => {
                depth = depth.saturating_sub(1);
                unary = 0;
            }
            b'!' | b'~' | b'-' | b'+' | b'*' | b'&' => {
                unary += 1;
                if unary > MAX_WGSL_UNARY_CHAIN {
                    return Err(ImportError::SafetyLimitExceeded(format!(
                        "WGSL unary operator chain exceeds {MAX_WGSL_UNARY_CHAIN}"
                    )));
                }
            }
            b if b.is_ascii_whitespace() => {}
            _ => unary = 0,
        }
        i += 1;
    }
    Ok(())
}

/// Parse and validate a WGSL source string with naga.
///
/// Uses `Capabilities::empty()` per P0.3 — the generated WGSL must be valid
/// under the minimal capability set, not the maximal one.
pub fn validate_wgsl(source: &str) -> Result<naga::Module> {
    if source.len() > crate::errors::MAX_SHADER_SOURCE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: source.len(),
            max: crate::errors::MAX_SHADER_SOURCE_BYTES,
        });
    }
    prefilter_wgsl_structure(source)?;
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|e| ImportError::WgslValidationFailed(format!("{e}")))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .map_err(|e| ImportError::WgslValidationFailed(format!("{e}")))?;
    Ok(module)
}

/// Validate a converted shader module and require both canonical `shader_vs` (Vertex)
/// and `shader_fs` (Fragment) entry points (`A14-P1-02`).
pub fn validate_shader_module(source: &str) -> Result<naga::Module> {
    let module = validate_wgsl(source)?;
    let has_vs = module
        .entry_points
        .iter()
        .any(|ep| ep.stage == naga::ShaderStage::Vertex && ep.name == "shader_vs");
    let has_fs = module
        .entry_points
        .iter()
        .any(|ep| ep.stage == naga::ShaderStage::Fragment && ep.name == "shader_fs");
    if !has_vs || !has_fs {
        return Err(ImportError::WgslValidationFailed(
            "converted shader missing required shader_vs/shader_fs entry points".into(),
        ));
    }
    Ok(module)
}

/// Validate WGSL source, returning only success/failure. Convenience wrapper.
pub fn check_wgsl(source: &str) -> Result<()> {
    validate_wgsl(source).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_prefilter_rejects_twenty_thousand_unary_and_bracket_bombs() {
        for op in ["!", "~", "("] {
            let source = format!(
                "@fragment fn shader_fs() -> @location(0) vec4<f32> {{ return vec4<f32>({}true); }}",
                op.repeat(20_000)
            );
            assert!(matches!(
                validate_wgsl(&source),
                Err(ImportError::SafetyLimitExceeded(_))
            ));
        }
    }

    #[test]
    fn structural_prefilter_skips_nested_comments_and_literals() {
        let source = "/* outer /* !!! ((( */\n@fragment fn shader_fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
        assert!(prefilter_wgsl_structure(source).is_ok());
    }
}
