//! Naga-based WGSL validation and cross-compilation helpers.
//!
//! Every converter validates its generated WGSL through `naga::front::wgsl::parse_str`
//! before returning. Golden tests additionally compile to MSL and HLSL SM 5.0.
//!
//! P0.3 fix: uses `Capabilities::empty()` (not `Capabilities::all()`) so validation
//! matches the restricted capability set of the target runtime — no bindless, no
//! advanced features that the native backends don't guarantee.

use crate::errors::{ImportError, Result};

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
