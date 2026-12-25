//! Naga-based WGSL validation and cross-compilation helpers.
//!
//! Every converter validates its generated WGSL through `naga::front::wgsl::parse_str`
//! before returning. Golden tests additionally compile to MSL and HLSL SM 5.0.

use crate::errors::{ImportError, Result};

/// Parse and validate a WGSL source string with naga.
///
/// Returns the parsed module on success, or a typed error with naga's message.
pub fn validate_wgsl(source: &str) -> Result<naga::Module> {
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|e| ImportError::WgslValidationFailed(format!("{e}")))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator
        .validate(&module)
        .map_err(|e| ImportError::WgslValidationFailed(format!("{e}")))?;
    Ok(module)
}

/// Validate WGSL source, returning only success/failure. Convenience wrapper.
pub fn check_wgsl(source: &str) -> Result<()> {
    validate_wgsl(source).map(|_| ())
}
