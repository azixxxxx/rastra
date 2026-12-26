//! Typed error types for all importer operations. Zero swallowed errors.

use std::fmt;

/// Maximum shader source size accepted by any converter (512 KiB).
pub const MAX_SHADER_SOURCE_BYTES: usize = 512 * 1024;
/// Maximum palette file size (64 KiB).
pub const MAX_PALETTE_BYTES: usize = 64 * 1024;
/// Minimum palette color count.
pub const MIN_PALETTE_COLORS: usize = 2;
/// Maximum palette color count.
pub const MAX_PALETTE_COLORS: usize = 64;

/// Errors returned by every importer. All variants carry actionable context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// Input exceeds the strict size budget.
    SourceTooLarge { size: usize, max: usize },
    /// Input is empty or whitespace-only.
    EmptySource,
    /// ISF metadata block (`/*{ ... }*/`) is missing or malformed.
    IsfMetadataMissing,
    /// ISF metadata JSON failed to parse.
    IsfMetadataInvalid(String),
    /// ISF `INPUTS` array is malformed.
    IsfInputsInvalid(String),
    /// GLSL source uses an unsupported construct.
    UnsupportedConstruct(String),
    /// GLSL source has unbalanced braces or parens.
    UnbalancedDelimiters(String),
    /// Generated WGSL failed naga validation.
    WgslValidationFailed(String),
    /// Shadertoy `mainImage` entry point not found.
    ShadertoyEntryMissing,
    /// Palette file format not recognized.
    PaletteFormatUnknown,
    /// Palette has too few or too many colors.
    PaletteColorCountOutOfRange { count: usize, min: usize, max: usize },
    /// Palette entry is malformed.
    PaletteEntryInvalid { line: usize, detail: String },
    /// Recursion or loop safety limit exceeded during translation.
    SafetyLimitExceeded(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTooLarge { size, max } => {
                write!(f, "source too large: {size} bytes (max {max})")
            }
            Self::EmptySource => write!(f, "empty source"),
            Self::IsfMetadataMissing => write!(f, "ISF metadata block /*{{ ... }}*/ not found"),
            Self::IsfMetadataInvalid(msg) => write!(f, "ISF metadata invalid: {msg}"),
            Self::IsfInputsInvalid(msg) => write!(f, "ISF INPUTS invalid: {msg}"),
            Self::UnsupportedConstruct(msg) => write!(f, "unsupported GLSL construct: {msg}"),
            Self::UnbalancedDelimiters(msg) => write!(f, "unbalanced delimiters: {msg}"),
            Self::WgslValidationFailed(msg) => write!(f, "WGSL validation failed: {msg}"),
            Self::ShadertoyEntryMissing => {
                write!(f, "Shadertoy mainImage entry point not found")
            }
            Self::PaletteFormatUnknown => write!(f, "palette format not recognized"),
            Self::PaletteColorCountOutOfRange { count, min, max } => {
                write!(f, "palette color count {count} outside [{min}, {max}]")
            }
            Self::PaletteEntryInvalid { line, detail } => {
                write!(f, "palette entry line {line}: {detail}")
            }
            Self::SafetyLimitExceeded(msg) => write!(f, "safety limit exceeded: {msg}"),
        }
    }
}

impl std::error::Error for ImportError {}

/// Convenience result alias.
pub type Result<T> = std::result::Result<T, ImportError>;
