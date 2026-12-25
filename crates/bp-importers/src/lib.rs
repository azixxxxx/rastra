//! Bloodpaper importers: ISF/Shadertoy -> WGSL converters and retro palette importer.
//!
//! Part of the `v1.0.0` GA Rust workspace (ADR-0006). Zero `unsafe`, minimal deps
//! (`naga` for WGSL validation + `serde_json` for ISF metadata parsing).

#![forbid(unsafe_code)]

pub mod glsl;
pub mod isf;
pub mod palette;
pub mod shadertoy;
pub mod validate;

mod errors;

pub use errors::{ImportError, Result};
