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

/// Validate WGSL source, returning only success/failure. Convenience wrapper.
pub fn check_wgsl(source: &str) -> Result<()> {
    validate_wgsl(source).map(|_| ())
}
