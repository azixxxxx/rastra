//! Golden tests: all 12 `shaders/community/*.wgsl` files must compile cleanly
//! through naga to both MSL (macOS Metal) and HLSL SM 5.0 (Windows D3D11).
//!
//! P0.3: Uses `Capabilities::empty()` (not `Capabilities::all()`) and
//! `fake_missing_bindings: false` (not `true`) — validation must match the
//! restricted capability set of the target runtime.

use std::path::PathBuf;

/// Returns the path to the `shaders/community/` directory relative to this crate.
fn community_shaders_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("crate should be at repo-root/crates/bp-importers")
        .join("shaders")
        .join("community")
}

/// The 12 curated architectural WGSL shaders.
const COMMUNITY_SHADERS: &[&str] = &[
    "monolith_beam.wgsl",
    "limestone_silk.wgsl",
    "alpine_mist_layers.wgsl",
    "blueprint_iso_grid.wgsl",
    "celadon_dew_ripples.wgsl",
    "bauhaus_kinetic_planes.wgsl",
    "swiss_horizon_dither.wgsl",
    "travertine_caustics.wgsl",
    "mineral_strata.wgsl",
    "paper_grain_field.wgsl",
    "orbital_arc_sweep.wgsl",
    "smoked_slate_aurora.wgsl",
];

/// Parse, validate, and return (module, module_info) for a WGSL shader.
///
/// P0.3: Uses `Capabilities::empty()` — the minimal capability set.
fn parse_and_validate(name: &str, source: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("{name}: WGSL parse failed: {e}"));

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    let info = validator
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: WGSL validation failed: {e}"));

    (module, info)
}

/// Compile a naga module to MSL and assert the output is non-empty.
///
/// P0.3: `fake_missing_bindings: false` — bindings must be explicitly mapped.
fn compile_to_msl(name: &str, module: &naga::Module, info: &naga::valid::ModuleInfo) {
    let options = naga::back::msl::Options {
        lang_version: (2, 0),
        per_entry_point_map: Default::default(),
        inline_samplers: Vec::new(),
        spirv_cross_compatibility: false,
        fake_missing_bindings: false,
        bounds_check_policies: naga::proc::BoundsCheckPolicies::default(),
        zero_initialize_workgroup_memory: true,
        force_loop_bounding: true,
    };
    let pipeline_options = naga::back::msl::PipelineOptions {
        allow_and_force_point_size: false,
        vertex_pulling_transform: false,
        vertex_buffer_mappings: Vec::new(),
    };

    let (output, _) = naga::back::msl::write_string(module, info, &options, &pipeline_options)
        .unwrap_or_else(|e| panic!("{name}: MSL compilation failed: {e:?}"));

    assert!(!output.is_empty(), "{name}: MSL output is empty");
    assert!(
        output.contains("metal") || output.contains("#include"),
        "{name}: MSL output missing metal header"
    );
}

/// Compile a naga module to HLSL SM 5.0 and assert the output is non-empty.
///
/// P0.3: `fake_missing_bindings: false` — bindings must be explicitly mapped.
fn compile_to_hlsl(name: &str, module: &naga::Module, info: &naga::valid::ModuleInfo) {
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V5_0,
        binding_map: Default::default(),
        fake_missing_bindings: false,
        special_constants_binding: None,
        push_constants_target: None,
        zero_initialize_workgroup_memory: true,
        restrict_indexing: false,
    };

    let mut output = String::new();
    let mut writer = naga::back::hlsl::Writer::new(&mut output, &options);
    writer
        .write(module, info, None)
        .unwrap_or_else(|e| panic!("{name}: HLSL compilation failed: {e:?}"));

    assert!(!output.is_empty(), "{name}: HLSL output is empty");
}

#[test]
fn all_community_shaders_exist() {
    let dir = community_shaders_dir();
    assert!(
        dir.is_dir(),
        "shaders/community/ directory not found at {dir:?}"
    );
    for name in COMMUNITY_SHADERS {
        let path = dir.join(name);
        assert!(path.is_file(), "missing shader: {path:?}");
    }
}

#[test]
fn community_shaders_count_is_12() {
    assert_eq!(COMMUNITY_SHADERS.len(), 12);
}

/// P0.1 regression: every community shader must have canonical Frame ABI,
/// Params struct, and both shader_vs + shader_fs entry points.
#[test]
fn all_shaders_have_canonical_abi() {
    let dir = community_shaders_dir();
    for name in COMMUNITY_SHADERS {
        let source = std::fs::read_to_string(dir.join(name))
            .unwrap_or_else(|e| panic!("{name}: read failed: {e}"));

        // Canonical Frame fields (P0.1)
        assert!(source.contains("resolution: vec2<f32>"), "{name}: missing resolution");
        assert!(source.contains("time: f32"), "{name}: missing time");
        assert!(source.contains("dpr: f32"), "{name}: missing dpr (canonical)");
        assert!(source.contains("pointer: vec2<f32>"), "{name}: missing pointer (canonical)");
        assert!(source.contains("seed: f32"), "{name}: missing seed (canonical)");
        assert!(source.contains("pad: f32"), "{name}: missing pad");

        // Canonical Params fields (P0.1)
        assert!(source.contains("struct Params"), "{name}: missing Params struct");
        assert!(source.contains("speed: f32"), "{name}: missing Params.speed");
        assert!(source.contains("intensity: f32"), "{name}: missing Params.intensity");
        assert!(source.contains("scale: f32"), "{name}: missing Params.scale");
        assert!(source.contains("hue_shift: f32"), "{name}: missing Params.hue_shift");

        // Canonical bindings (P0.1)
        assert!(source.contains("@group(0) @binding(0)"), "{name}: missing Frame binding");
        assert!(source.contains("@group(0) @binding(1)"), "{name}: missing Params binding");

        // Canonical entry points (P0.1)
        assert!(source.contains("fn shader_vs"), "{name}: missing shader_vs");
        assert!(source.contains("fn shader_fs"), "{name}: missing shader_fs");
        assert!(source.contains("@vertex"), "{name}: missing @vertex");
        assert!(source.contains("@fragment"), "{name}: missing @fragment");

        // Must NOT use old field names (P0.1)
        assert!(!source.contains("dt: f32"), "{name}: uses old dt field");
        assert!(!source.contains("mouse: vec2<f32>"), "{name}: uses old mouse field");
        assert!(!source.contains("fn fs_main"), "{name}: uses old fs_main entry point");
    }
}

#[test]
fn monolith_beam_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("monolith_beam.wgsl")).unwrap();
    let (module, info) = parse_and_validate("monolith_beam", &source);
    compile_to_msl("monolith_beam", &module, &info);
    compile_to_hlsl("monolith_beam", &module, &info);
}

#[test]
fn limestone_silk_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("limestone_silk.wgsl")).unwrap();
    let (module, info) = parse_and_validate("limestone_silk", &source);
    compile_to_msl("limestone_silk", &module, &info);
    compile_to_hlsl("limestone_silk", &module, &info);
}

#[test]
fn alpine_mist_layers_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("alpine_mist_layers.wgsl")).unwrap();
    let (module, info) = parse_and_validate("alpine_mist_layers", &source);
    compile_to_msl("alpine_mist_layers", &module, &info);
    compile_to_hlsl("alpine_mist_layers", &module, &info);
}

#[test]
fn blueprint_iso_grid_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("blueprint_iso_grid.wgsl")).unwrap();
    let (module, info) = parse_and_validate("blueprint_iso_grid", &source);
    compile_to_msl("blueprint_iso_grid", &module, &info);
    compile_to_hlsl("blueprint_iso_grid", &module, &info);
}

#[test]
fn celadon_dew_ripples_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("celadon_dew_ripples.wgsl")).unwrap();
    let (module, info) = parse_and_validate("celadon_dew_ripples", &source);
    compile_to_msl("celadon_dew_ripples", &module, &info);
    compile_to_hlsl("celadon_dew_ripples", &module, &info);
}

#[test]
fn bauhaus_kinetic_planes_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("bauhaus_kinetic_planes.wgsl")).unwrap();
    let (module, info) = parse_and_validate("bauhaus_kinetic_planes", &source);
    compile_to_msl("bauhaus_kinetic_planes", &module, &info);
    compile_to_hlsl("bauhaus_kinetic_planes", &module, &info);
}

#[test]
fn swiss_horizon_dither_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("swiss_horizon_dither.wgsl")).unwrap();
    let (module, info) = parse_and_validate("swiss_horizon_dither", &source);
    compile_to_msl("swiss_horizon_dither", &module, &info);
    compile_to_hlsl("swiss_horizon_dither", &module, &info);
}

#[test]
fn travertine_caustics_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("travertine_caustics.wgsl")).unwrap();
    let (module, info) = parse_and_validate("travertine_caustics", &source);
    compile_to_msl("travertine_caustics", &module, &info);
    compile_to_hlsl("travertine_caustics", &module, &info);
}

#[test]
fn mineral_strata_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("mineral_strata.wgsl")).unwrap();
    let (module, info) = parse_and_validate("mineral_strata", &source);
    compile_to_msl("mineral_strata", &module, &info);
    compile_to_hlsl("mineral_strata", &module, &info);
}

#[test]
fn paper_grain_field_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("paper_grain_field.wgsl")).unwrap();
    let (module, info) = parse_and_validate("paper_grain_field", &source);
    compile_to_msl("paper_grain_field", &module, &info);
    compile_to_hlsl("paper_grain_field", &module, &info);
}

#[test]
fn orbital_arc_sweep_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("orbital_arc_sweep.wgsl")).unwrap();
    let (module, info) = parse_and_validate("orbital_arc_sweep", &source);
    compile_to_msl("orbital_arc_sweep", &module, &info);
    compile_to_hlsl("orbital_arc_sweep", &module, &info);
}

#[test]
fn smoked_slate_aurora_compiles_msl_hlsl() {
    let dir = community_shaders_dir();
    let source = std::fs::read_to_string(dir.join("smoked_slate_aurora.wgsl")).unwrap();
    let (module, info) = parse_and_validate("smoked_slate_aurora", &source);
    compile_to_msl("smoked_slate_aurora", &module, &info);
    compile_to_hlsl("smoked_slate_aurora", &module, &info);
}

#[test]
fn all_community_shaders_batch_msl_hlsl() {
    let dir = community_shaders_dir();
    for name in COMMUNITY_SHADERS {
        let source = std::fs::read_to_string(dir.join(name))
            .unwrap_or_else(|e| panic!("{name}: read failed: {e}"));
        let (module, info) = parse_and_validate(name, &source);
        compile_to_msl(name, &module, &info);
        compile_to_hlsl(name, &module, &info);
    }
}
