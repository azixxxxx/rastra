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
pub mod effects;
pub mod ipc;
pub mod pkg;
pub mod project;
pub mod scene;
pub mod shader;
pub mod tex;
pub mod transition;
pub mod web;

pub const VERSION: &str = "1.0.0";

impl From<&config::PersistedFxConfig> for effects::FxConfig {
    fn from(p: &config::PersistedFxConfig) -> Self {
        Self {
            mode: effects::FxMode::from_label(&p.mode),
            density: p.density,
            scale: p.scale,
            bayer_size: p.bayer_size,
            palette: effects::FxPalette::from_label(&p.palette),
            crt: p.crt,
            chromatic: p.chromatic,
            grain: p.grain,
            bloom: p.bloom,
            glitch: p.glitch,
            split_enabled: p.split_enabled,
            split_pos: p.split_pos,
            color_mix: p.color_mix,
            contrast: p.contrast,
            tint_r: p.tint_r,
            tint_g: p.tint_g,
            tint_b: p.tint_b,
        }
    }
}

impl From<&effects::FxConfig> for config::PersistedFxConfig {
    fn from(fx: &effects::FxConfig) -> Self {
        Self {
            mode: fx.mode.as_str().to_string(),
            density: fx.density,
            scale: fx.scale,
            bayer_size: fx.bayer_size,
            palette: fx.palette.as_str().to_string(),
            crt: fx.crt,
            chromatic: fx.chromatic,
            grain: fx.grain,
            bloom: fx.bloom,
            glitch: fx.glitch,
            split_enabled: fx.split_enabled,
            split_pos: fx.split_pos,
            color_mix: fx.color_mix,
            contrast: fx.contrast,
            tint_r: fx.tint_r,
            tint_g: fx.tint_g,
            tint_b: fx.tint_b,
        }
    }
}

/// Return catalog items for all 16 built-in curated WGSL architectural shaders.
pub fn builtin_shader_items() -> Vec<project::WallpaperItem> {
    shader::builtin_shader_metas()
        .iter()
        .map(|meta| project::WallpaperItem {
            id: format!("shader:{}", meta.id),
            title: meta.name.to_string(),
            description: meta.about.to_string(),
            wallpaper_type: project::WallpaperType::Shader,
            root_dir: String::new(),
            entry_path: meta.id.to_string(),
            preview_path: String::new(),
            workshop_id: String::new(),
            param_count: meta.param_count as u64,
            is_builtin: true,
        })
        .collect()
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn persisted_fx_config_roundtrips_with_fx_config() {
        let fx = effects::FxConfig {
            mode: effects::FxMode::BrailleLed,
            density: 80.0,
            scale: 1.25,
            bayer_size: 8,
            palette: effects::FxPalette::C64,
            crt: 0.35,
            chromatic: 0.25,
            grain: 0.15,
            bloom: 0.4,
            glitch: 0.2,
            split_enabled: true,
            split_pos: 0.6,
            color_mix: 0.75,
            contrast: 1.2,
            tint_r: 0.9,
            tint_g: 0.95,
            tint_b: 1.0,
        };
        let persisted = config::PersistedFxConfig::from(&fx);
        let back = effects::FxConfig::from(&persisted);
        assert_eq!(back, fx);
    }

    #[test]
    fn builtin_shader_items_returns_16_entries() {
        let items = builtin_shader_items();
        assert_eq!(items.len(), 16);
        assert_eq!(items[0].id, "shader:aurora");
        assert!(items.iter().all(|it| it.is_builtin && it.wallpaper_type == project::WallpaperType::Shader));
    }
}
