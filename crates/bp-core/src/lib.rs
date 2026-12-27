//! Rastra core library (Rust `v2.1.0`, `ADR-0006`, `ADR-0009`, `ADR-0010`, `ADR-0011`).
//!
//! Pure-Rust parsers for Wallpaper Engine `.pkg`/`.tex`/`project.json`/`scene.json`,
//! `WallpaperConfig` & `FxConfig` persistence, `bp-ipc` v1 wire protocol, `autostart`,
//! Web sandbox props escaping, `naga` WGSL -> MSL/HLSL SM 5.0 compiler, full `ADR-0004`
//! GPU FX generator, and `350ms` transition shaders.

pub mod autostart;
pub mod binary;
pub mod catalog_builtin;
pub mod config;
pub mod depth_engine;
pub mod effects;
pub mod fx_pack;
pub mod ipc;
pub mod pkg;
pub mod project;
pub mod scene;
pub mod shader;
pub mod tex;
pub mod transition;
pub mod video_submission;
pub mod web;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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

fn sanitize_finite(v: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}

impl From<&effects::FxConfig> for config::PersistedFxConfig {
    fn from(fx: &effects::FxConfig) -> Self {
        let d = config::PersistedFxConfig::default();
        Self {
            mode: fx.mode.as_str().to_string(),
            density: sanitize_finite(fx.density, d.density, 16.0, 128.0),
            scale: sanitize_finite(fx.scale, d.scale, 0.25, 2.0),
            bayer_size: if fx.bayer_size <= 2 {
                2
            } else if fx.bayer_size <= 4 {
                4
            } else {
                8
            },
            palette: fx.palette.as_str().to_string(),
            crt: sanitize_finite(fx.crt, d.crt, 0.0, 1.0),
            chromatic: sanitize_finite(fx.chromatic, d.chromatic, 0.0, 1.0),
            grain: sanitize_finite(fx.grain, d.grain, 0.0, 1.0),
            bloom: sanitize_finite(fx.bloom, d.bloom, 0.0, 1.0),
            glitch: sanitize_finite(fx.glitch, d.glitch, 0.0, 1.0),
            split_enabled: fx.split_enabled,
            split_pos: sanitize_finite(fx.split_pos, d.split_pos, 0.0, 1.0),
            color_mix: sanitize_finite(fx.color_mix, d.color_mix, 0.0, 1.0),
            contrast: sanitize_finite(fx.contrast, d.contrast, 0.5, 2.0),
            tint_r: sanitize_finite(fx.tint_r, d.tint_r, 0.0, 1.0),
            tint_g: sanitize_finite(fx.tint_g, d.tint_g, 0.0, 1.0),
            tint_b: sanitize_finite(fx.tint_b, d.tint_b, 0.0, 1.0),
            motion: fx.mode.default_motion(),
            param_a: d.param_a,
            param_b: d.param_b,
            param_c: d.param_c,
        }
    }
}

impl From<&config::PersistedFxConfig> for effects::FxConfigV2 {
    fn from(p: &config::PersistedFxConfig) -> Self {
        let base = effects::FxConfig::from(p);
        let mut v2 = Self::from(&base);
        v2.motion = sanitize_finite(p.motion, base.mode.default_motion(), 0.0, 1.0);
        v2.param_a = sanitize_finite(p.param_a, 0.5, 0.0, 1.0);
        v2.param_b = sanitize_finite(p.param_b, 0.5, 0.0, 1.0);
        v2.param_c = sanitize_finite(p.param_c, 0.5, 0.0, 1.0);
        v2
    }
}

impl From<&effects::FxConfigV2> for config::PersistedFxConfig {
    fn from(v2: &effects::FxConfigV2) -> Self {
        let mut out = Self::from(&v2.base);
        out.motion = sanitize_finite(v2.motion, v2.base.mode.default_motion(), 0.0, 1.0);
        out.param_a = sanitize_finite(v2.param_a, 0.5, 0.0, 1.0);
        out.param_b = sanitize_finite(v2.param_b, 0.5, 0.0, 1.0);
        out.param_c = sanitize_finite(v2.param_c, 0.5, 0.0, 1.0);
        out
    }
}

/// Return catalog items for all 95 built-in curated WGSL architectural shaders.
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
    fn builtin_shader_items_returns_95_entries() {
        let items = builtin_shader_items();
        assert_eq!(items.len(), 95);
        assert_eq!(items[0].id, "shader:aurora");
        assert!(items.iter().any(|it| it.id == "shader:blueprint_iso_grid"));
        assert!(shader::resolve_shader_id("smoked_slate_aurora").is_some());
        assert!(items.iter().all(|it| it.is_builtin && it.wallpaper_type == project::WallpaperType::Shader));
    }
}
