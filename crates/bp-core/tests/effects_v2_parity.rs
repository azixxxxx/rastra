//! Parity and ABI contract tests for Rastra v2.1 `FxParams` (`256 B`, `16 x float4`),
//! Adaptive Matrix Rain, tombstoned CMYK, and all 6 Living-Photo FX (`mode 25..=30`,
//! Tier 1 pure WGSL + Tier 2 `depth_tex` hook) (`ADR-0010 D4`, `ADR-0011`).

use std::mem::{align_of, offset_of, size_of};

use bp_core::effects::{
    FX_C3W_ANIMATED_BIT, FX_PARAMS_BYTES, FX_PARAMS_SCHEMA, FX_PARAMS_V1_BYTES, FxConfig,
    FxConfigV2, FxMode, FxPalette, FxParams, compile_fx_hlsl, compile_fx_hlsl_with_depth,
    compile_fx_msl, compile_fx_msl_with_depth, fx_config_from_json, fx_config_to_json,
    fx_is_active, fx_v2_is_active, fx_v2_is_animated, generate_fx_hlsl,
    generate_fx_hlsl_for_mode, generate_fx_hlsl_with_depth, generate_fx_msl,
    generate_fx_msl_for_mode, generate_fx_msl_with_depth, generate_fx_shader_for_os_with_depth,
    generate_fx_wgsl, generate_fx_wgsl_for_mode, generate_fx_wgsl_with_depth, is_animated,
    is_animated_v2, pack_fx_params, pack_fx_params_compat_v2, pack_fx_params_v2,
};

#[test]
fn fx_params_v2_layout_is_256_bytes_16_vec4s() {
    assert_eq!(FX_PARAMS_BYTES, 256);
    assert_eq!(FX_PARAMS_V1_BYTES, 64);
    assert_eq!(size_of::<FxParams>(), 256);
    assert_eq!(align_of::<FxParams>(), 4);

    let offsets = [
        offset_of!(FxParams, c0),
        offset_of!(FxParams, c1),
        offset_of!(FxParams, c2),
        offset_of!(FxParams, c3),
        offset_of!(FxParams, c4),
        offset_of!(FxParams, c5),
        offset_of!(FxParams, c6),
        offset_of!(FxParams, c7),
        offset_of!(FxParams, c8),
        offset_of!(FxParams, c9),
        offset_of!(FxParams, c10),
        offset_of!(FxParams, c11),
        offset_of!(FxParams, c12),
        offset_of!(FxParams, c13),
        offset_of!(FxParams, c14),
        offset_of!(FxParams, c15),
    ];
    for (i, (&off, &(_, schema_off))) in offsets.iter().zip(FX_PARAMS_SCHEMA.iter()).enumerate() {
        assert_eq!(off, i * 16, "c{i} offset mismatch");
        assert_eq!(schema_off, off, "schema c{i} offset mismatch");
    }

    let wgsl = generate_fx_wgsl();
    for (field, _) in FX_PARAMS_SCHEMA {
        assert!(
            wgsl.contains(&format!("{field}: vec4<f32>,")),
            "WGSL FxParams missing vec4<f32> field {field}"
        );
    }
    assert!(
        !wgsl.contains("fx_cmyk_dot"),
        "removed CMYK helper must not remain in WGSL"
    );
}

#[test]
fn all_active_fx_modes_pack_roundtrip_and_classify_animation() {
    // 98 active FX modes + Clean = 99 entries in FxMode::ALL (code 6 tombstoned to Halftone).
    assert_eq!(FxMode::ALL.len(), 99);
    assert_eq!(FxMode::MODULAR_MODES.len(), 69);
    assert_eq!(FxMode::ALL.iter().filter(|m| **m != FxMode::None).count(), 98);

    // CMYK tombstone compatibility
    assert_eq!(FxMode::from_code(6), FxMode::Halftone);
    assert_eq!(FxMode::from_label("cmyk"), FxMode::Halftone);
    assert_eq!(FxMode::from_label("halftone_cmyk"), FxMode::Halftone);
    assert_eq!(FxMode::from_label("cmyk_halftone"), FxMode::Halftone);
    let legacy_cmyk = fx_config_from_json("{\"mode\":\"halftone_cmyk\"}").unwrap();
    assert_eq!(legacy_cmyk.mode, FxMode::Halftone);

    // Matrix Rain defaults to auto-adaptive palette ([0, 0, 0])
    assert_eq!(FxConfigV2::default().matrix_color, [0.0, 0.0, 0.0]);

    let expected_animated = [
        FxMode::MatrixRain,
        FxMode::LiquidRefraction,
        FxMode::Kaleidoscope,
        FxMode::Vhs,
        FxMode::Glitch,
        FxMode::LivingScene,
        FxMode::WaterFlow,
        FxMode::Sunbeams,
        FxMode::Breeze,
        FxMode::Particles,
        FxMode::Twinkle,
        FxMode::Disco,
        FxMode::AnimatedAscii,
        FxMode::Droste,
        FxMode::FlowField,
        FxMode::NeonGrid,
        FxMode::Dreamdust,
        FxMode::LightWind,
        FxMode::Warpbloom,
        FxMode::MoltenMetal,
        FxMode::ThinFilm,
        FxMode::Waves,
        FxMode::Beacon,
        FxMode::Datamosh,
        FxMode::DigitalDistortion,
        FxMode::Ripple,
    ];

    for &mode in &FxMode::ALL {
        let cfg = FxConfig {
            mode,
            ..FxConfig::default()
        };
        let bytes = pack_fx_params(&cfg);
        assert_eq!(bytes.len(), 256);
        let parsed = FxParams::from_bytes(&bytes).expect("256B decode");
        assert_eq!(parsed.c0[0], mode.code() as f32);
        assert_eq!(parsed.c8[3], 1.0, "v2 flag must be set");

        // Legacy 64B compat prefix decodes cleanly into FxParams with zeroed c4..c15.
        let legacy = pack_fx_params_compat_v2(&cfg);
        assert_eq!(legacy.len(), 64);
        let legacy_parsed = FxParams::from_bytes(&legacy).expect("64B decode");
        assert_eq!(legacy_parsed.c0[0], mode.code() as f32);
        assert_eq!(legacy_parsed.c8[3], 0.0);

        let want_anim = expected_animated.contains(&mode);
        assert_eq!(
            is_animated(&cfg),
            want_anim,
            "unexpected is_animated for {mode:?}"
        );
        let v2_cfg = FxConfigV2::from(&cfg);
        assert_eq!(
            is_animated_v2(&v2_cfg),
            want_anim,
            "unexpected is_animated_v2 for {mode:?}"
        );
        assert_eq!(fx_is_active(&cfg), mode != FxMode::None);
        assert_eq!(fx_v2_is_active(&v2_cfg), mode != FxMode::None);

        // Label & code roundtrip
        assert_eq!(FxMode::from_code(mode.code()), mode);
        assert_eq!(FxMode::from_label(mode.as_str()), mode);

        // JSON roundtrip preserves mode string cleanly.
        let js = fx_config_to_json(&cfg).expect("to_json");
        let back = fx_config_from_json(&js).expect("from_json");
        assert_eq!(back, cfg);
    }

    // Living-Photo c13..c15 parameter packing & Tier 2 depth_mode flag
    let living_v2 = FxConfigV2 {
        base: FxConfig {
            mode: FxMode::LivingScene,
            ..FxConfig::default()
        },
        living_parallax: 0.72,
        living_water: 0.44,
        living_sunbeams: 0.55,
        living_breeze: 0.38,
        living_particles: 0.62,
        living_twinkle: 0.48,
        living_horizon: 0.58,
        living_particle_kind: 2.0,
        living_light_sweep: 0.40,
        living_depth_strength: 0.85,
        living_focus_plane: 0.45,
        depth_mode: 1.0,
        ..FxConfigV2::default()
    };
    assert!(is_animated_v2(&living_v2));
    assert!(fx_v2_is_active(&living_v2));
    let lp = FxParams::from_v2(&living_v2);
    assert_eq!(lp.c0[0], 25.0);
    assert_eq!(lp.c13, [0.72, 0.44, 0.55, 0.38]);
    assert_eq!(lp.c14, [0.62, 0.48, 0.58, 2.0]);
    assert_eq!(lp.c15, [0.40, 0.85, 0.45, 1.0]);

    // Label aliases for all 6 Living-Photo FX
    assert_eq!(FxMode::from_label("living"), FxMode::LivingScene);
    assert_eq!(FxMode::from_label("water"), FxMode::WaterFlow);
    assert_eq!(FxMode::from_label("godrays"), FxMode::Sunbeams);
    assert_eq!(FxMode::from_label("wind"), FxMode::Breeze);
    assert_eq!(FxMode::from_label("embers"), FxMode::Particles);
    assert_eq!(FxMode::from_label("stars"), FxMode::Twinkle);

    // Composable post modifiers: CRT, Chroma, Split, Vignette are static (0.00% static CPU);
    // Grain & Glitch are animated.
    let crt = FxConfig { crt: 0.4, ..FxConfig::default() };
    let chroma = FxConfig { chromatic: 0.3, ..FxConfig::default() };
    let split = FxConfig { split_enabled: true, split_pos: 0.5, ..FxConfig::default() };
    let grain = FxConfig { grain: 0.25, ..FxConfig::default() };
    let glitch = FxConfig { glitch: 0.35, ..FxConfig::default() };
    let vignette = FxConfigV2 { vignette: 0.5, ..FxConfigV2::default() };

    assert!(fx_is_active(&crt) && !is_animated(&crt));
    assert!(fx_is_active(&chroma) && !is_animated(&chroma));
    assert!(!fx_is_active(&split) && !is_animated(&split));
    assert!(fx_is_active(&grain) && is_animated(&grain));
    assert!(fx_is_active(&glitch) && is_animated(&glitch));
    // Sub-1/255 glitch (> 0.0001) still marks animation in c4.y AND sets c3.w anim bit for 64B parity.
    let fine_glitch = FxConfig { glitch: 0.001, ..FxConfig::default() };
    assert!(fx_is_active(&fine_glitch) && is_animated(&fine_glitch));
    let fine_p = FxParams::from_config(&fine_glitch);
    assert!(fine_p.c4[1] > 0.0001 && fine_p.c8[3] >= 0.5 && fine_p.c3[3] >= 256.0);
    assert!(fx_v2_is_active(&vignette) && !is_animated_v2(&vignette));
    assert_eq!(pack_fx_params_v2(&vignette).len(), 256);

    // Every palette maps cleanly.
    for &pal in &FxPalette::ALL {
        let cfg = FxConfig { palette: pal, ..FxConfig::default() };
        let p = FxParams::from_config(&cfg);
        assert_eq!(p.c1[0], pal.code() as f32);
    }
}

#[test]
fn canonical_fx_wgsl_compiles_via_naga_to_msl_and_hlsl_with_exact_bindings() {
    let msl = compile_fx_msl().expect("naga WGSL -> MSL 2.4");
    let hlsl = compile_fx_hlsl().expect("naga WGSL -> HLSL SM 5.0");

    assert_eq!(msl, generate_fx_msl());
    assert_eq!(hlsl, generate_fx_hlsl());

    // MSL 2.4 bindings + fx_fs_main preserved for bp_mac_util.h static check.
    for needle in [
        "fx_vs",
        "fx_fs",
        "fx_fs_main",
        "buffer(0)",
        "buffer(1)",
        "texture(0)",
        "sampler(0)",
        "c15",
    ] {
        assert!(msl.contains(needle), "MSL missing {needle}");
    }
    assert!(!msl.contains("texture(1)"), "Tier-1 FX MSL must stay 1-texture compatible");

    // HLSL SM 5.0 bindings.
    for needle in [
        "fx_vs",
        "fx_fs",
        "register(b0)",
        "register(b1)",
        "register(t0)",
        "register(s0)",
        "c15",
    ] {
        assert!(hlsl.contains(needle), "HLSL missing {needle}");
    }
    assert!(!hlsl.contains("register(t1)"), "Tier-1 FX HLSL must stay 1-texture compatible");
}

#[test]
fn depth_enabled_fx_wgsl_compiles_via_naga_to_msl_texture1_and_hlsl_t1() {
    let wgsl = generate_fx_wgsl_with_depth();
    assert!(wgsl.contains("@group(0) @binding(4) var depth_tex: texture_2d<f32>;"));

    let msl = compile_fx_msl_with_depth().expect("naga depth WGSL -> MSL 2.4");
    let hlsl = compile_fx_hlsl_with_depth().expect("naga depth WGSL -> HLSL SM 5.0");

    assert_eq!(msl, generate_fx_msl_with_depth());
    assert_eq!(hlsl, generate_fx_hlsl_with_depth());
    assert_eq!(generate_fx_shader_for_os_with_depth(false), msl);
    assert_eq!(generate_fx_shader_for_os_with_depth(true), hlsl);

    for needle in [
        "fx_vs",
        "fx_fs",
        "fx_fs_main",
        "buffer(0)",
        "buffer(1)",
        "texture(0)",
        "texture(1)",
        "sampler(0)",
        "c15",
    ] {
        assert!(msl.contains(needle), "depth MSL missing {needle}");
    }

    for needle in [
        "fx_vs",
        "fx_fs",
        "register(b0)",
        "register(b1)",
        "register(t0)",
        "register(t1)",
        "register(s0)",
        "c15",
    ] {
        assert!(hlsl.contains(needle), "depth HLSL missing {needle}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn apple_metal_compiler_validates_naga_fx_msl_tier1_and_tier2_depth() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    for (label, msl) in [
        ("tier1", generate_fx_msl()),
        ("tier2_depth", generate_fx_msl_with_depth()),
    ] {
        let mut child = Command::new("xcrun")
            .args(["-sdk", "macosx", "metal", "-x", "metal", "-c", "-", "-o", "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xcrun metal");
        child.stdin.as_mut().unwrap().write_all(msl.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "xcrun metal rejected {label} FX MSL:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn modular_fx_pack_compiles_all_69_modes_and_honors_motion_animated_bit() {
    assert_eq!(bp_core::fx_pack::fx_mode_count(), 69);

    // Verify FX_C3W_ANIMATED_BIT + motion toggle on both naturally static and naturally animated modular modes.
    let lego_static = FxConfigV2 {
        base: FxConfig { mode: FxMode::Lego, ..FxConfig::default() },
        motion: 0.0,
        param_a: 0.25,
        param_b: 0.65,
        param_c: 0.85,
        ..FxConfigV2::default()
    };
    assert!(!fx_v2_is_animated(&lego_static));
    let p_static = FxParams::from_v2(&lego_static);
    assert!(p_static.c3[3] < FX_C3W_ANIMATED_BIT);
    assert_eq!(p_static.c14[2], 0.0);
    assert_eq!(p_static.c14[3], 0.25);
    assert_eq!(p_static.c15[0], 0.65);
    assert_eq!(p_static.c15[1], 0.85);

    let lego_anim = FxConfigV2 { motion: 0.75, ..lego_static };
    assert!(fx_v2_is_animated(&lego_anim));
    let p_anim = FxParams::from_v2(&lego_anim);
    assert!(p_anim.c3[3] >= FX_C3W_ANIMATED_BIT);
    assert_eq!(p_anim.c14[2], 0.75);

    let disco_frozen = FxConfigV2 {
        base: FxConfig { mode: FxMode::Disco, ..FxConfig::default() },
        motion: 0.0,
        ..FxConfigV2::default()
    };
    assert!(!fx_v2_is_animated(&disco_frozen), "motion=0.0 must freeze even naturally animated modular modes");
    assert!(FxParams::from_v2(&disco_frozen).c3[3] < FX_C3W_ANIMATED_BIT);

    for &mode in &FxMode::MODULAR_MODES {
        let wgsl = generate_fx_wgsl_for_mode(mode);
        assert!(wgsl.contains("fn fx_apply("), "missing fx_apply for {}", mode.slug());
        assert!(wgsl.contains("fn fx_fs_main("), "missing fx_fs_main for {}", mode.slug());
        let msl = generate_fx_msl_for_mode(mode);
        let hlsl = generate_fx_hlsl_for_mode(mode);
        for needle in ["fx_vs", "fx_fs", "fx_fs_main", "buffer(0)", "buffer(1)", "texture(0)", "sampler(0)"] {
            assert!(msl.contains(needle), "modular MSL {} missing {needle}", mode.slug());
        }
        for needle in ["fx_vs", "fx_fs", "register(b0)", "register(b1)", "register(t0)", "register(s0)"] {
            assert!(hlsl.contains(needle), "modular HLSL {} missing {needle}", mode.slug());
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn apple_metal_compiler_validates_modular_fx_msl_strict() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    for mode in [FxMode::Lego, FxMode::ShapeDots, FxMode::ShapeMixed, FxMode::OilPaint] {
        let msl = generate_fx_msl_for_mode(mode);
        let mut child = Command::new("xcrun")
            .args(["-sdk", "macosx", "metal", "-x", "metal", "-Wall", "-Werror", "-c", "-", "-o", "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xcrun metal");
        child.stdin.as_mut().unwrap().write_all(msl.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "xcrun metal -Wall -Werror rejected modular MSL for {}:\n{}",
            mode.slug(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
