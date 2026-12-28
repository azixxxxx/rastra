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

const LEGACY_29_MODES: [FxMode; 29] = [
    FxMode::Ascii,
    FxMode::Halftone,
    FxMode::BayerDither,
    FxMode::RetroQuantize,
    FxMode::BrailleLed,
    FxMode::BlueNoiseDither,
    FxMode::PixelArt,
    FxMode::MatrixRain,
    FxMode::Duotone,
    FxMode::Posterize,
    FxMode::InkSobel,
    FxMode::Thermal,
    FxMode::GaussianBlur,
    FxMode::FrostedGlass,
    FxMode::TiltShift,
    FxMode::RadialBlur,
    FxMode::Bloom,
    FxMode::Halation,
    FxMode::OrtonGlow,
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
];

#[test]
fn legacy_29_fx_smart_adaptive_wgsl_msl_hlsl_contract() {
    assert_eq!(LEGACY_29_MODES.len(), 29);
    for mode in LEGACY_29_MODES {
        assert!(!mode.is_modular(), "{} must stay a legacy mode (<= 30)", mode.slug());
        assert!((1..=30).contains(&mode.code()) && mode.code() != 6);
        let packed = pack_fx_params(&FxConfig {
            mode,
            ..FxConfig::default()
        });
        assert_eq!(packed.len(), FX_PARAMS_BYTES);
        let decoded = FxParams::from_bytes(&packed).expect("finite 256B FxParams");
        assert_eq!(decoded.c0[0], mode.code() as f32);
    }

    for (label, wgsl) in [
        ("tier1", generate_fx_wgsl()),
        ("tier2_depth", generate_fx_wgsl_with_depth()),
    ] {
        for helper in [
            "fn fx_scene_stats(",
            "fn fx_local_adapt(",
            "fn fx_soft_shoulder(",
            "fn fx_lift_color(",
            "fn fx_tone_fwd(",
            "fn fx_tone_inv(",
            "fn fx_smart_dither(",
        ] {
            assert!(wgsl.contains(helper), "{label} WGSL missing {helper}");
        }
        assert!(
            !wgsl.contains("textureSample("),
            "{label} WGSL must use textureSampleLevel for cross-backend safety"
        );
        assert!(
            !wgsl.contains("pow("),
            "{label} WGSL must avoid raw pow() to prevent FXC/Metal NaN on negative bases"
        );
    }

    let msl = compile_fx_msl().expect("naga Tier-1 MSL compile");
    let hlsl = compile_fx_hlsl().expect("naga Tier-1 HLSL compile");
    let msl_d = compile_fx_msl_with_depth().expect("naga Tier-2 MSL compile");
    let hlsl_d = compile_fx_hlsl_with_depth().expect("naga Tier-2 HLSL compile");
    for (label, src) in [
        ("tier1_msl", &msl),
        ("tier1_hlsl", &hlsl),
        ("tier2_msl", &msl_d),
        ("tier2_hlsl", &hlsl_d),
    ] {
        assert!(
            src.len() <= 256 * 1024,
            "{label} exceeded 256 KiB budget ({} B)",
            src.len()
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn legacy_29_fx_zero_black_crush_and_zero_nan_on_dark_and_bright_gpu() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    // 1. Verify strict Apple Metal compiler validation (-Wall -Werror) on Tier 1/2 monolithic
    // and ALL 30 single-mode legacy MSL shaders (+ Tier-2 depth variants for LivingScene & Breeze).
    let mut msl_targets: Vec<(String, String)> = vec![
        ("tier1_mono".to_owned(), generate_fx_msl()),
        ("tier2_depth_mono".to_owned(), generate_fx_msl_with_depth()),
    ];
    msl_targets.push(("single_none".to_owned(), generate_fx_msl_for_mode(FxMode::None)));
    for mode in LEGACY_29_MODES {
        msl_targets.push((format!("single_{}", mode.slug()), generate_fx_msl_for_mode(mode)));
    }
    for mode in [FxMode::LivingScene, FxMode::Breeze] {
        msl_targets.push((
            format!("single_depth_{}", mode.slug()),
            bp_core::effects::generate_fx_msl_for_mode_with_depth(mode, true),
        ));
    }
    for (label, msl) in &msl_targets {
        let mut child = Command::new("xcrun")
            .args([
                "-sdk",
                "macosx",
                "metal",
                "-x",
                "metal",
                "-Wall",
                "-Werror",
                "-c",
                "-",
                "-o",
                "/dev/null",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xcrun metal");
        child.stdin.as_mut().unwrap().write_all(msl.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "xcrun metal -Wall -Werror rejected {label} legacy FX MSL:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 2. Compile NaN/Inf-guarded Tier-1 legacy FX WGSL -> MSL via naga.
    let raw_wgsl = generate_fx_wgsl();
    let needle = "return vec4<f32>(fx_fs_main(uv), 1.0);";
    assert!(raw_wgsl.contains(needle), "missing fx_fs return needle");
    let guarded_wgsl = raw_wgsl.replacen(
        needle,
        "let fx_rgb_qa = fx_fs_main(uv);\n    \
         let fx_bits_qa = bitcast<vec3<u32>>(fx_rgb_qa) & vec3<u32>(0x7f800000u);\n    \
         let fx_bad_qa = any(fx_bits_qa == vec3<u32>(0x7f800000u));\n    \
         return vec4<f32>(fx_rgb_qa, select(1.0, 0.0, fx_bad_qa));",
        1,
    );
    let guarded_msl = bp_core::effects::compile_modular_fx_msl(&guarded_wgsl)
        .expect("compile guarded legacy FX MSL");

    struct TempCleanup(std::path::PathBuf);
    impl Drop for TempCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let tmp_dir = std::env::temp_dir().join(format!(
        "rastra_legacy29_gpu_qa_{}",
        std::process::id()
    ));
    let _guard = TempCleanup(tmp_dir.clone());
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    let msl_path = tmp_dir.join("legacy_fx_guarded.metal");
    let runner_m = tmp_dir.join("runner.m");
    let runner_bin = tmp_dir.join("runner");
    let dark_raw = tmp_dir.join("dark.rgba");
    let bright_raw = tmp_dir.join("bright.rgba");
    let params_raw = tmp_dir.join("params.bin");

    std::fs::write(&msl_path, guarded_msl.as_bytes()).expect("write guarded msl");

    let w: usize = 160;
    let h: usize = 90;
    let make_scene = |bright: bool| -> Vec<u8> {
        let mut rgba = vec![255u8; w * h * 4];
        let aspect = w as f32 / h as f32;
        for y in 0..h {
            let v = y as f32 / h as f32;
            for x in 0..w {
                let u = x as f32 / w as f32;
                let (r, g, b) = if !bright {
                    // Dark moody skyline + nebula + moon (mean_luma ~ 0.10)
                    let mut r = 0.03 + 0.055 * (1.0 - v);
                    let mut g = 0.038 + 0.068 * (1.0 - v);
                    let mut b = 0.070 + 0.115 * (1.0 - v);
                    let neb = (-((u - 0.36).powi(2) / 0.07 + (v - 0.32).powi(2) / 0.04)).exp();
                    r += neb * 0.08;
                    g += neb * 0.12;
                    b += neb * 0.18;
                    if u > 0.14 && u < 0.28 && v > 0.35 && v < 0.78 {
                        r = 0.042;
                        g = 0.048;
                        b = 0.078;
                        if (x % 8) >= 3 && (x % 8) <= 5 && (y % 9) >= 3 && (y % 9) <= 5 {
                            r = 0.78;
                            g = 0.48;
                            b = 0.18;
                        }
                    }
                    let sd = (((u - 0.54) * aspect).powi(2) + (v - 0.54).powi(2)).sqrt();
                    if sd < 0.14 {
                        let nz = (1.0 - (sd / 0.14).powi(2)).max(0.0).sqrt();
                        r = 0.05 + 0.18 * nz;
                        g = 0.07 + 0.18 * nz;
                        b = 0.12 + 0.26 * nz;
                    }
                    let md = (((u - 0.74) * aspect).powi(2) + (v - 0.24).powi(2)).sqrt();
                    if md < 0.055 {
                        r = 0.92;
                        g = 0.94;
                        b = 0.98;
                    }
                    (r, g, b)
                } else {
                    // High-key sunlit architecture & sky (mean_luma ~ 0.88)
                    let mut r = 0.78 + 0.16 * v;
                    let mut g = 0.87 + 0.08 * v;
                    let mut b = 0.95 - 0.04 * v;
                    if u > 0.16 && u < 0.42 && v > 0.30 && v < 0.85 {
                        r = 0.94;
                        g = 0.92;
                        b = 0.89;
                        if (x % 12) >= 4 && (x % 12) <= 8 && (y % 12) >= 4 && (y % 12) <= 8 {
                            r = 0.60;
                            g = 0.70;
                            b = 0.82;
                        }
                    } else if u > 0.56 && u < 0.82 && v > 0.38 && v < 0.85 {
                        r = 0.95;
                        g = 0.91;
                        b = 0.86;
                        if (((u - 0.69) / 0.07).powi(2) + ((v - 0.70) / 0.14).powi(2)) < 1.0 {
                            r = 0.56;
                            g = 0.64;
                            b = 0.74;
                        }
                    }
                    (r, g, b)
                };
                let i = (y * w + x) * 4;
                rgba[i] = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                rgba[i + 1] = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                rgba[i + 2] = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                rgba[i + 3] = 255;
            }
        }
        rgba
    };

    std::fs::write(&dark_raw, make_scene(false)).expect("write dark scene");
    std::fs::write(&bright_raw, make_scene(true)).expect("write bright scene");

    let mut all_params = Vec::with_capacity(LEGACY_29_MODES.len() * FX_PARAMS_BYTES);
    for mode in LEGACY_29_MODES {
        let cfg = FxConfig {
            mode,
            ..FxConfig::default()
        };
        all_params.extend_from_slice(&pack_fx_params(&cfg));
    }
    std::fs::write(&params_raw, &all_params).expect("write params");

    let objc_src = r#"
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct {
    float res_x, res_y, time_s, dt, mouse_x, mouse_y, speed, pad;
} FrameU;

static id<MTLTexture> uploadRGBA(id<MTLDevice> dev, const char *path, int w, int h) {
    NSData *d = [NSData dataWithContentsOfFile:[NSString stringWithUTF8String:path]];
    if (!d || (int)d.length != w * h * 4) return nil;
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                                  width:(NSUInteger)w
                                                                                 height:(NSUInteger)h
                                                                              mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead;
    id<MTLTexture> tex = [dev newTextureWithDescriptor:td];
    [tex replaceRegion:MTLRegionMake2D(0, 0, (NSUInteger)w, (NSUInteger)h)
           mipmapLevel:0
             withBytes:d.bytes
           bytesPerRow:(NSUInteger)(w * 4)];
    return tex;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc < 7) return 2;
        const char *mslPath = argv[1];
        const char *darkPath = argv[2];
        const char *brightPath = argv[3];
        const char *paramsPath = argv[4];
        int w = atoi(argv[5]);
        int h = atoi(argv[6]);

        id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
        if (!dev) {
            printf("NO_METAL_DEVICE\n");
            return 0;
        }
        NSError *err = nil;
        NSString *src = [NSString stringWithContentsOfFile:[NSString stringWithUTF8String:mslPath]
                                                  encoding:NSUTF8StringEncoding
                                                     error:&err];
        if (!src) { fprintf(stderr, "read msl failed\n"); return 3; }
        id<MTLLibrary> lib = [dev newLibraryWithSource:src options:nil error:&err];
        if (!lib) { fprintf(stderr, "metal compile failed: %s\n", err.localizedDescription.UTF8String); return 4; }
        id<MTLFunction> vs = [lib newFunctionWithName:@"fx_vs"];
        id<MTLFunction> fs = [lib newFunctionWithName:@"fx_fs"];
        MTLRenderPipelineDescriptor *pd = [[MTLRenderPipelineDescriptor alloc] init];
        pd.vertexFunction = vs;
        pd.fragmentFunction = fs;
        pd.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
        id<MTLRenderPipelineState> pso = [dev newRenderPipelineStateWithDescriptor:pd error:&err];
        if (!pso) { fprintf(stderr, "pso failed: %s\n", err.localizedDescription.UTF8String); return 5; }

        MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
        sd.minFilter = MTLSamplerMinMagFilterLinear;
        sd.magFilter = MTLSamplerMinMagFilterLinear;
        sd.sAddressMode = MTLSamplerAddressModeClampToEdge;
        sd.tAddressMode = MTLSamplerAddressModeClampToEdge;
        id<MTLSamplerState> samp = [dev newSamplerStateWithDescriptor:sd];

        id<MTLTexture> scenes[2] = {
            uploadRGBA(dev, darkPath, w, h),
            uploadRGBA(dev, brightPath, w, h)
        };
        if (!scenes[0] || !scenes[1]) { fprintf(stderr, "scene upload failed\n"); return 6; }

        MTLTextureDescriptor *outDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                                           width:(NSUInteger)w
                                                                                          height:(NSUInteger)h
                                                                                       mipmapped:NO];
        outDesc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        outDesc.storageMode = MTLStorageModeManaged;
        id<MTLTexture> outTex = [dev newTextureWithDescriptor:outDesc];

        NSData *paramsData = [NSData dataWithContentsOfFile:[NSString stringWithUTF8String:paramsPath]];
        if (!paramsData || paramsData.length % 256 != 0) { fprintf(stderr, "params load failed\n"); return 7; }
        int modeCount = (int)(paramsData.length / 256);

        id<MTLCommandQueue> q = [dev newCommandQueue];
        uint8_t *buf = (uint8_t *)malloc((size_t)(w * h * 4));
        FrameU fu = { (float)w, (float)h, 1.6f, 0.016f, 0.0f, 0.0f, 1.0f, 0.0f };

        for (int s = 0; s < 2; s++) {
            for (int m = 0; m < modeCount; m++) {
                const uint8_t *pptr = ((const uint8_t *)paramsData.bytes) + m * 256;
                id<MTLCommandBuffer> cb = [q commandBuffer];
                MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
                rpd.colorAttachments[0].texture = outTex;
                rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
                rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
                id<MTLRenderCommandEncoder> enc = [cb renderCommandEncoderWithDescriptor:rpd];
                [enc setRenderPipelineState:pso];
                [enc setFragmentBytes:&fu length:sizeof(FrameU) atIndex:0];
                [enc setFragmentBytes:pptr length:256 atIndex:1];
                [enc setFragmentTexture:scenes[s] atIndex:0];
                [enc setFragmentSamplerState:samp atIndex:0];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
                [enc endEncoding];
                id<MTLBlitCommandEncoder> blit = [cb blitCommandEncoder];
                [blit synchronizeResource:outTex];
                [blit endEncoding];
                [cb commit];
                [cb waitUntilCompleted];

                [outTex getBytes:buf
                     bytesPerRow:(NSUInteger)(w * 4)
                      fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)w, (NSUInteger)h)
                     mipmapLevel:0];

                int n = w * h;
                int blk = 0, wht = 0, nans = 0;
                double sum = 0.0, sum2 = 0.0;
                for (int i = 0; i < n; i++) {
                    double r = buf[i * 4 + 0] / 255.0;
                    double g = buf[i * 4 + 1] / 255.0;
                    double b = buf[i * 4 + 2] / 255.0;
                    uint8_t a = buf[i * 4 + 3];
                    if (a != 255) nans++;
                    double l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    if (l < 0.02) blk++;
                    if (l > 0.98) wht++;
                    sum += l;
                    sum2 += l * l;
                }
                double mean = sum / n;
                double var = sum2 / n - mean * mean;
                double std = sqrt(var > 0.0 ? var : 0.0);
                printf("%d %d %d %.2f %.2f %.4f %.4f\n",
                       s, m, nans, blk * 100.0 / n, wht * 100.0 / n, mean, std);
            }
        }
        free(buf);
    }
    return 0;
}
"#;
    std::fs::write(&runner_m, objc_src.as_bytes()).expect("write metal runner");

    let cc = Command::new("xcrun")
        .args([
            "clang",
            "-fobjc-arc",
            "-O2",
            "-framework",
            "Foundation",
            "-framework",
            "Metal",
            runner_m.to_str().unwrap(),
            "-o",
            runner_bin.to_str().unwrap(),
        ])
        .output()
        .expect("compile metal test runner");
    assert!(
        cc.status.success(),
        "failed to compile metal QA runner:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let run = Command::new(&runner_bin)
        .args([
            msl_path.to_str().unwrap(),
            dark_raw.to_str().unwrap(),
            bright_raw.to_str().unwrap(),
            params_raw.to_str().unwrap(),
            &w.to_string(),
            &h.to_string(),
        ])
        .output()
        .expect("run metal QA runner");
    assert!(
        run.status.success(),
        "metal QA runner failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let stdout = String::from_utf8_lossy(&run.stdout);
    if stdout.trim() == "NO_METAL_DEVICE" {
        return;
    }

    let mut checked = 0usize;
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(parts.len(), 7, "unexpected runner output line: {line}");
        let scene_idx: usize = parts[0].parse().unwrap();
        let mode_idx: usize = parts[1].parse().unwrap();
        let nan_count: usize = parts[2].parse().unwrap();
        let black_pct: f64 = parts[3].parse().unwrap();
        let white_pct: f64 = parts[4].parse().unwrap();
        let mean_luma: f64 = parts[5].parse().unwrap();
        let std_luma: f64 = parts[6].parse().unwrap();
        let mode = LEGACY_29_MODES[mode_idx];
        let scene_name = if scene_idx == 0 { "dark" } else { "bright" };

        assert_eq!(
            nan_count, 0,
            "NaN/Inf detected in legacy mode {} on {scene_name} scene",
            mode.slug()
        );
        if scene_idx == 0 {
            assert!(
                black_pct < 5.0,
                "black-crush regression in {} on dark scene: black_pct={black_pct:.2}% (mean={mean_luma:.4}, std={std_luma:.4})",
                mode.slug()
            );
            assert!(
                mean_luma >= 0.06,
                "dark scene too dark in {}: mean_luma={mean_luma:.4}",
                mode.slug()
            );
        } else {
            assert!(
                white_pct < 5.0,
                "white-blowout regression in {} on bright scene: white_pct={white_pct:.2}% (mean={mean_luma:.4}, std={std_luma:.4})",
                mode.slug()
            );
            assert!(
                mean_luma >= 0.45,
                "bright scene crushed dark in {}: mean_luma={mean_luma:.4}",
                mode.slug()
            );
        }
        assert!(
            std_luma > 0.025,
            "flat tone collapse in {} on {scene_name} scene: std_luma={std_luma:.4}",
            mode.slug()
        );
        checked += 1;
    }
    assert_eq!(
        checked,
        LEGACY_29_MODES.len() * 2,
        "expected 58 GPU legacy QA checks (29 modes x 2 scenes)"
    );
}
