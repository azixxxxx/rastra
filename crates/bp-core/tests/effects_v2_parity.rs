//! Parity and ABI contract tests for Rastra v2.0 `FxParams` (`256 B`, `16 x float4`)
//! and all 28 Studio & Desktop effects (`ADR-0010 D4`).

use std::mem::{align_of, offset_of, size_of};

use bp_core::effects::{
    FX_PARAMS_BYTES, FX_PARAMS_SCHEMA, FX_PARAMS_V1_BYTES, FxConfig, FxConfigV2, FxMode,
    FxPalette, FxParams, compile_fx_hlsl, compile_fx_msl, fx_config_from_json, fx_config_to_json,
    fx_is_active, fx_v2_is_active, generate_fx_hlsl, generate_fx_msl, generate_fx_wgsl,
    is_animated, is_animated_v2, pack_fx_params, pack_fx_params_compat_v2, pack_fx_params_v2,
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
}

#[test]
fn all_28_studio_fx_pack_roundtrip_and_classify_animation() {
    // 24 active modes (CMYK tombstoned to Halftone) plus 5 composable post modifiers.
    assert_eq!(FxMode::ALL.len(), 24);
    assert_eq!(FxMode::from_code(6), FxMode::Halftone);
    assert_eq!(FxMode::from_label("cmyk"), FxMode::Halftone);
    assert_eq!(FxMode::from_label("halftone_cmyk"), FxMode::Halftone);

    let expected_animated = [
        FxMode::MatrixRain,
        FxMode::LiquidRefraction,
        FxMode::Kaleidoscope,
        FxMode::Vhs,
        FxMode::Glitch,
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
        assert_eq!(fx_is_active(&cfg), mode != FxMode::None);

        // JSON roundtrip preserves mode string cleanly.
        let js = fx_config_to_json(&cfg).expect("to_json");
        let back = fx_config_from_json(&js).expect("from_json");
        assert_eq!(back, cfg);
    }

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
}

#[cfg(target_os = "macos")]
#[test]
fn apple_metal_compiler_validates_naga_fx_msl() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let msl = generate_fx_msl();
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
        "xcrun metal rejected FX MSL:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
