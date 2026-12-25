//! Bloodpaper core library (Rust `v1.0.0`, `ADR-0006`).
//!
//! Pure-Rust parsers for Wallpaper Engine `.pkg`/`.tex`/`project.json`/`scene.json`,
//! `WallpaperConfig` & `FxConfig` persistence, `bp-ipc` v1 wire protocol, `autostart`,
//! Web sandbox props escaping, `naga` WGSL -> MSL/HLSL SM 5.0 compiler, full `ADR-0004`
//! GPU FX generator, and `350ms` transition shaders.

pub mod autostart;
pub mod binary;
pub mod catalog_builtin;
pub mod config;
pub mod ipc;
pub mod pkg;
pub mod project;
pub mod scene;
pub mod tex;
pub mod web;

pub const VERSION: &str = "1.0.0";
