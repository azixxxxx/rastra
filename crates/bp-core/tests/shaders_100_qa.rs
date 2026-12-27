//! Comprehensive QA gate for Rastra v2.1 95 gallery-grade procedural WGSL shaders (`ADR-0010`, `ADR-0011`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use bp_core::effects::compile_fused_shader_fx;
use bp_core::shader::{
    EMBEDDED_PACK_LZ4, HLSL_FRAME_GUARD_COMMENT, KERNEL_FILES, SHADER_PARAMS_BYTES, ShaderSchool,
    builtin_shader_metas, builtin_shader_schools, builtin_wgsl_source, compile_library_shader,
    embedded_kernel, embedded_prelude, encode_shader_pack, library_ids, render_shader_cpu,
    resolve_shader_id, shaders_in_school,
};

fn repo_shaders_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("bp-core lives at repo/crates/bp-core")
        .join("shaders")
}

/// One-shot deterministic builder for `shaders/pack.lz4` and synced standalone legacy/community WGSL.
/// Run with: `cargo test -p bp-core --test shaders_100_qa rebuild_pack_and_sync_standalone_files -- --ignored --nocapture`
#[test]
#[ignore]
fn rebuild_pack_and_sync_standalone_files() {
    let dir = repo_shaders_dir();
    let prelude = fs::read_to_string(dir.join("rastra_std.wgsl")).expect("read rastra_std.wgsl");
    let kernel_strings: Vec<String> = KERNEL_FILES
        .iter()
        .map(|name| {
            fs::read_to_string(dir.join("kernels").join(name))
                .unwrap_or_else(|e| panic!("read kernels/{name}: {e}"))
        })
        .collect();
    let kernel_refs: Vec<&str> = kernel_strings.iter().map(String::as_str).collect();
    let packed = encode_shader_pack(&prelude, &kernel_refs);
    fs::write(dir.join("pack.lz4"), &packed).expect("write shaders/pack.lz4");
    println!(
        "Wrote shaders/pack.lz4: {} bytes (raw {} bytes)",
        packed.len(),
        prelude.len() + kernel_strings.iter().map(String::len).sum::<usize>()
    );
}

const CORE_16_STANDALONE: [&str; 16] = [
    "aurora",
    "monolith_shaft",
    "limestone_silk_wave",
    "alpine_mist",
    "blueprint_flow",
    "celadon_dew",
    "nebula",
    "obsidian_caustics",
    "travertine_drift",
    "kinetic_grid",
    "nordic_fjord",
    "solar_corona",
    "cobalt_ripple",
    "terracotta_dunes",
    "glass_prism",
    "zen_ink",
];

const COMMUNITY_12_STANDALONE: [&str; 12] = [
    "monolith_beam",
    "limestone_silk",
    "alpine_mist_layers",
    "blueprint_iso_grid",
    "celadon_dew_ripples",
    "bauhaus_kinetic_planes",
    "swiss_horizon_dither",
    "travertine_caustics",
    "mineral_strata",
    "paper_grain_field",
    "orbital_arc_sweep",
    "smoked_slate_aurora",
];

/// Sync all 16 legacy `shaders/*.wgsl` and 12 `shaders/community/*.wgsl` files on disk
/// from our verified gallery-grade assembled shaders so zero P0/P1 bugs remain on disk.
/// Run AFTER `rebuild_pack_and_sync_standalone_files` (once compiled with the new `pack.lz4`):
/// `cargo test -p bp-core --test shaders_100_qa sync_standalone_legacy_wgsl_files -- --ignored --nocapture`
#[test]
#[ignore]
fn sync_standalone_legacy_wgsl_files() {
    let dir = repo_shaders_dir();
    for id in CORE_16_STANDALONE {
        let src = builtin_wgsl_source(id).unwrap_or_else(|| panic!("missing WGSL for {id}"));
        fs::write(dir.join(format!("{id}.wgsl")), src)
            .unwrap_or_else(|e| panic!("write {id}.wgsl: {e}"));
    }
    for id in COMMUNITY_12_STANDALONE {
        let src = builtin_wgsl_source(id).unwrap_or_else(|| panic!("missing WGSL for {id}"));
        fs::write(dir.join("community").join(format!("{id}.wgsl")), src)
            .unwrap_or_else(|e| panic!("write community/{id}.wgsl: {e}"));
    }
    println!("Synced 16 core + 12 community standalone WGSL files.");
}

#[test]
fn standalone_wgsl_files_are_byte_identical_with_no_orphans() {
    let dir = repo_shaders_dir();
    let mut expected_root: BTreeSet<String> = CORE_16_STANDALONE
        .iter()
        .map(|id| format!("{id}.wgsl"))
        .collect();
    expected_root.insert("rastra_std.wgsl".to_owned());

    for id in CORE_16_STANDALONE {
        let path = dir.join(format!("{id}.wgsl"));
        let disk = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let expected = builtin_wgsl_source(id).unwrap_or_else(|| panic!("missing WGSL for {id}"));
        assert_eq!(
            disk.as_slice(),
            expected.as_bytes(),
            "root standalone {} is out of sync with builtin_wgsl_source({id})",
            path.display()
        );
    }

    let mut actual_root = BTreeSet::new();
    for entry in fs::read_dir(&dir).expect("read shaders/") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|s| s.to_str()) == Some("wgsl") {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("utf-8 filename")
                .to_owned();
            actual_root.insert(name);
        }
    }
    assert_eq!(
        actual_root, expected_root,
        "unexpected or missing .wgsl files in shaders/"
    );

    let community_dir = dir.join("community");
    let expected_community: BTreeSet<String> = COMMUNITY_12_STANDALONE
        .iter()
        .map(|id| format!("{id}.wgsl"))
        .collect();

    for id in COMMUNITY_12_STANDALONE {
        let path = community_dir.join(format!("{id}.wgsl"));
        let disk = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let expected = builtin_wgsl_source(id).unwrap_or_else(|| panic!("missing WGSL for {id}"));
        assert_eq!(
            disk.as_slice(),
            expected.as_bytes(),
            "community standalone {} is out of sync with builtin_wgsl_source({id})",
            path.display()
        );
    }

    let mut actual_community = BTreeSet::new();
    for entry in fs::read_dir(&community_dir).expect("read shaders/community/") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|s| s.to_str()) == Some("wgsl") {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("utf-8 filename")
                .to_owned();
            actual_community.insert(name);
        }
    }
    assert_eq!(
        actual_community, expected_community,
        "unexpected or missing .wgsl files in shaders/community/"
    );

    let kernels_dir = dir.join("kernels");
    let expected_kernels: BTreeSet<String> =
        KERNEL_FILES.iter().map(|name| (*name).to_owned()).collect();
    let mut actual_kernels = BTreeSet::new();
    for entry in fs::read_dir(&kernels_dir).expect("read shaders/kernels/") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|s| s.to_str()) == Some("wgsl") {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("utf-8 filename")
                .to_owned();
            actual_kernels.insert(name);
        }
    }
    assert_eq!(
        actual_kernels, expected_kernels,
        "unexpected or missing .wgsl files in shaders/kernels/"
    );
}

#[test]
fn gallery_has_exact_95_unique_shaders_across_10_schools() {
    let metas = builtin_shader_metas();
    let ids = library_ids();
    let schools = builtin_shader_schools();

    assert_eq!(metas.len(), 95, "must expose exactly 95 built-in shaders");
    assert_eq!(ids.len(), 95, "library_ids must expose exactly 95 IDs");
    assert_eq!(schools.len(), 10, "must have exactly 10 visual schools");
    assert_eq!(KERNEL_FILES.len(), 39, "must have 39 active WGSL kernels (k04 pruned)");

    // Preserve flagship ordering expected by existing CLI next/default tests.
    assert_eq!(ids[0], "aurora");
    assert_eq!(ids[1], "monolith_shaft");

    let mut uniq_ids = BTreeSet::new();
    let mut uniq_names = BTreeSet::new();
    let mut per_school: BTreeMap<&str, usize> = BTreeMap::new();

    for (meta, id) in metas.iter().zip(ids.iter()) {
        assert_eq!(meta.id, *id);
        assert!(uniq_ids.insert(meta.id), "duplicate shader id: {}", meta.id);
        assert!(uniq_names.insert(meta.name), "duplicate shader name: {}", meta.name);
        assert!(!meta.about.trim().is_empty(), "empty description for {}", meta.id);
        assert!(!meta.school.trim().is_empty(), "empty school for {}", meta.id);
        assert_eq!(meta.param_count, 4);
        *per_school.entry(meta.school).or_insert(0) += 1;
    }

    assert_eq!(per_school.len(), 10);
    for school in schools {
        let expected = match school {
            ShaderSchool::SilkFabric => 7,
            ShaderSchool::LightMonoliths | ShaderSchool::MinimalistOrganic => 9,
            _ => 10,
        };
        let list = shaders_in_school(*school);
        assert_eq!(
            list.len(),
            expected,
            "school '{}' must contain exactly {expected} shaders, found {}",
            school.name(),
            list.len()
        );
        assert_eq!(per_school.get(school.name()).copied(), Some(expected));
    }
}

#[test]
fn backward_compatibility_for_all_28_legacy_presets_and_8_user_favorites() {
    let favorites_and_core = [
        // 8 user favorites
        "limestone_silk",
        "blueprint_flow",
        "nebula",
        "kinetic_grid",
        "cobalt_ripple",
        "terracotta_dunes",
        "monolith_beam",
        "blueprint_iso_grid",
        // Core & polished presets
        "aurora",
        "monolith_shaft",
        "limestone_silk_wave",
        "alpine_mist",
        "celadon_dew",
        "obsidian_caustics",
        "travertine_drift",
        "nordic_fjord",
        "solar_corona",
        "glass_prism",
        "zen_ink",
        "bauhaus_kinetic_planes",
        "swiss_horizon_dither",
        "orbital_arc_sweep",
    ];
    for id in favorites_and_core {
        assert_eq!(resolve_shader_id(id), Some(id), "missing primary preset {id}");
        assert!(library_ids().contains(&id), "{id} must be in library_ids()");
        assert!(builtin_wgsl_source(id).is_some(), "missing WGSL for {id}");
    }

    let retired_aliases = [
        ("alpine_mist_layers", "alpine_mist"),
        ("celadon_dew_ripples", "celadon_dew"),
        ("travertine_caustics", "travertine_drift"),
        ("mineral_strata", "basalt_strata"),
        ("paper_grain_field", "washi_fiber_wash"),
        ("smoked_slate_aurora", "aurora"),
        ("warm_linen_folds", "limestone_silk"),
        ("travertine_silk", "limestone_silk"),
        ("parchment_pleats", "alabaster_drape"),
        ("bauhaus_oculus", "turrell_skyspace"),
        ("kyoto_stone_ripples", "zen_sand_garden"),
    ];
    for (old, expected) in retired_aliases {
        assert_eq!(
            resolve_shader_id(old),
            Some(expected),
            "retired alias {old} must resolve cleanly to {expected}"
        );
        assert!(
            builtin_wgsl_source(old).is_some(),
            "builtin_wgsl_source({old}) must remain backward compatible"
        );
        let payload = compile_library_shader(old, 1.0)
            .unwrap_or_else(|e| panic!("alias {old} compile failed: {e}"));
        assert_eq!(payload.id, expected);
        assert!(!library_ids().contains(&old), "cut weak shader {old} must not pollute the 95 gallery");
    }
}

#[test]
fn lz4_shader_pack_is_in_sync_with_disk_and_under_size_budget() {
    let dir = repo_shaders_dir();
    let disk_prelude = fs::read_to_string(dir.join("rastra_std.wgsl")).expect("read rastra_std.wgsl");
    assert_eq!(
        embedded_prelude(),
        disk_prelude,
        "shaders/pack.lz4 prelude out of sync with shaders/rastra_std.wgsl"
    );

    let mut kernel_strings = Vec::with_capacity(KERNEL_FILES.len());
    for (idx, name) in KERNEL_FILES.iter().enumerate() {
        let disk_k = fs::read_to_string(dir.join("kernels").join(name))
            .unwrap_or_else(|e| panic!("read kernels/{name}: {e}"));
        assert_eq!(
            embedded_kernel(idx),
            Some(disk_k.as_str()),
            "shaders/pack.lz4 kernel {idx} ({name}) out of sync with disk"
        );
        kernel_strings.push(disk_k);
    }

    let kernel_refs: Vec<&str> = kernel_strings.iter().map(String::as_str).collect();
    let re_encoded = encode_shader_pack(&disk_prelude, &kernel_refs);
    assert_eq!(
        EMBEDDED_PACK_LZ4,
        re_encoded.as_slice(),
        "shaders/pack.lz4 must match deterministic LZ4 re-encoding"
    );
    assert!(
        EMBEDDED_PACK_LZ4.len() <= 100 * 1024,
        "compressed shader pack {} bytes exceeds 100 KiB budget",
        EMBEDDED_PACK_LZ4.len()
    );
}

/// Static lint detecting any literal `smoothstep(a, b, ...)` where `a >= b`.
fn check_no_inverted_smoothstep(label: &str, src: &str) {
    let mut rest = src;
    while let Some(pos) = rest.find("smoothstep(") {
        let after = &rest[pos + "smoothstep(".len()..];
        let mut depth = 0i32;
        let mut args = Vec::new();
        let mut start = 0usize;
        for (i, ch) in after.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    if depth == 0 {
                        args.push(after[start..i].trim());
                        break;
                    }
                    depth -= 1;
                }
                ',' if depth == 0 => {
                    args.push(after[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
        if args.len() >= 2
            && let (Ok(e0), Ok(e1)) = (args[0].parse::<f64>(), args[1].parse::<f64>())
        {
            assert!(
                e0 < e1,
                "{label}: inverted smoothstep({e0}, {e1}, ...) triggers WGSL/MSL UB!"
            );
        }
        rest = after;
    }
}

fn contains_raw_pow(src: &str) -> bool {
    let bytes = src.as_bytes();
    let mut off = 0usize;
    while let Some(rel) = src[off..].find("pow(") {
        let pos = off + rel;
        let prev_is_ident = pos > 0
            && (bytes[pos - 1].is_ascii_alphanumeric() || bytes[pos - 1] == b'_');
        if !prev_is_ident {
            return true;
        }
        off = pos + 4;
    }
    false
}

#[test]
fn static_wgsl_quality_invariants_hold_across_all_sources() {
    let dir = repo_shaders_dir();
    let prelude = fs::read_to_string(dir.join("rastra_std.wgsl")).expect("read prelude");
    assert!(prelude.contains("rs_dither_tri"), "prelude missing triangular dither");
    assert!(prelude.contains("rs_fbm5"), "prelude missing 5-octave high-res FBM");
    assert!(prelude.contains("rs_micro_detail"), "prelude missing band-limited micro-detail");
    assert!(prelude.contains("rs_dpr_optical"), "prelude missing optical DPR AA helper");
    assert!(
        !prelude.contains("rs_res() / max(frame.dpr"),
        "rs_dither_tri must dither in native physical pixels"
    );
    assert!(prelude.contains("rs_mix_oklab"), "prelude missing Oklab color mixing");
    assert!(prelude.contains("rs_tonemap_aces"), "prelude missing ACES tonemapping");
    assert!(prelude.contains("rs_sstep"), "prelude missing safe smoothstep");
    assert!(prelude.contains("fwidth("), "prelude missing fwidth AA");
    assert!(prelude.contains("min(res.x, res.y)"), "prelude missing min(res) aspect framing");
    assert!(!prelude.contains("sin(dot("), "prelude must use sin-free hashes only");
    assert!(!prelude.contains("smoothstep("), "prelude must not use raw WGSL smoothstep");

    for name in KERNEL_FILES {
        let src = fs::read_to_string(dir.join("kernels").join(name)).unwrap();
        assert!(!src.contains("smoothstep("), "kernels/{name} must use rs_sstep instead of raw smoothstep");
        assert!(!contains_raw_pow(&src), "kernels/{name} must use rs_pow_safe or x*x instead of raw pow()");
        assert!(!src.contains("sin(dot("), "kernels/{name} must not use sin-based hashes");
        assert!(src.contains("rs_finish("), "kernels/{name} must finish through rs_finish (dither + hue)");
        assert!(
            src.contains("fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32>")
                || src.contains("fn shade(uv: vec2<f32>, t: f32) -> vec3<f32>"),
            "kernels/{name} missing canonical shade signature"
        );
    }

    // Verify zero inverted smoothsteps across every standalone .wgsl file in shaders/ and shaders/community/.
    for sub in [dir.clone(), dir.join("community")] {
        for entry in fs::read_dir(&sub).expect("read shaders dir") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) == Some("wgsl") {
                let src = fs::read_to_string(&path).unwrap();
                check_no_inverted_smoothstep(&path.display().to_string(), &src);
            }
        }
    }
}

#[test]
fn all_95_shaders_compile_to_msl_hlsl_and_fused_fx() {
    for id in library_ids() {
        let src = builtin_wgsl_source(id).unwrap_or_else(|| panic!("missing WGSL for {id}"));
        check_no_inverted_smoothstep(id, src);

        let payload = compile_library_shader(id, 1.0)
            .unwrap_or_else(|e| panic!("naga compile failed for {id}: {e}"));
        assert_eq!(payload.id, *id);
        assert_eq!(payload.params_bytes.len(), SHADER_PARAMS_BYTES);

        // MSL ABI invariants
        assert!(payload.msl.contains("shader_vs"), "{id} MSL missing shader_vs");
        assert!(payload.msl.contains("shader_fs"), "{id} MSL missing shader_fs");
        assert!(payload.msl.contains("buffer(0)"), "{id} MSL missing buffer(0)");
        assert!(payload.msl.contains("buffer(1)"), "{id} MSL missing buffer(1)");

        // HLSL SM 5.0 ABI invariants
        assert!(payload.hlsl.starts_with(HLSL_FRAME_GUARD_COMMENT), "{id} HLSL missing Frame guard");
        assert!(payload.hlsl.contains("shader_vs"), "{id} HLSL missing shader_vs");
        assert!(payload.hlsl.contains("shader_fs"), "{id} HLSL missing shader_fs");
        assert!(payload.hlsl.contains("register(b0)"), "{id} HLSL missing register(b0)");
        assert!(payload.hlsl.contains("register(b1)"), "{id} HLSL missing register(b1)");

        // Single-pass FX fusion compatibility (keeps effects.rs tests green)
        let (f_msl, f_hlsl) = compile_fused_shader_fx(src)
            .unwrap_or_else(|e| panic!("fused FX compile failed for {id}: {e}"));
        assert!(f_msl.contains("buffer(2)"), "{id} fused MSL missing buffer(2)");
        assert!(f_hlsl.contains("register(b2)"), "{id} fused HLSL missing register(b2)");
    }
}

#[test]
fn all_95_shaders_render_distinct_non_black_animated_cpu_frames() {
    let mut fingerprints: BTreeSet<Vec<u8>> = BTreeSet::new();

    for id in library_ids() {
        let frame_a = render_shader_cpu(id, 32, 18, 0.5)
            .unwrap_or_else(|e| panic!("CPU render t=0.5 failed for {id}: {e}"));
        let frame_b = render_shader_cpu(id, 32, 18, 3.75)
            .unwrap_or_else(|e| panic!("CPU render t=3.75 failed for {id}: {e}"));

        assert_eq!(frame_a.len(), 32 * 18 * 4);
        assert_ne!(frame_a, frame_b, "{id} CPU render did not animate between t=0.5 and t=3.75");

        let mut sum_luma = 0u64;
        let mut min_c = 255u8;
        let mut max_c = 0u8;
        for px in frame_a.as_chunks::<4>().0 {
            assert_eq!(px[3], 255, "{id} alpha must be opaque 255");
            let l = ((px[0] as u32 * 54 + px[1] as u32 * 183 + px[2] as u32 * 19) >> 8) as u8;
            sum_luma += l as u64;
            min_c = min_c.min(l);
            max_c = max_c.max(l);
        }
        let mean_luma = sum_luma / (32 * 18);
        assert!(
            (4..=252).contains(&mean_luma),
            "{id} mean luma out of bounds: {mean_luma}"
        );
        assert!(max_c.saturating_sub(min_c) >= 6, "{id} CPU frame appears flat (range {min_c}..{max_c})");

        assert!(
            fingerprints.insert(frame_a),
            "duplicate CPU frame fingerprint detected for {id}"
        );
    }
    assert_eq!(fingerprints.len(), 95);
}
