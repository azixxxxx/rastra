//! Curated architectural WGSL shader library, `naga` WGSL -> MSL/HLSL SM 5.0 compiler,
//! and deterministic pure-Rust CPU renderer (`ADR-0006`).

use std::collections::BTreeMap;
use std::fmt;

use naga::back::hlsl::{self, ShaderModel};
use naga::back::msl;
use naga::front::wgsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{ResourceBinding, ShaderStage};

/// Locked `Frame` uniform size in bytes (`vec2 res, f32 time, f32 dpr, vec2 pointer, f32 seed, f32 pad`).
pub const SHADER_FRAME_BYTES: usize = 32;

/// Locked shader `Params` uniform size in bytes (`speed, intensity, scale, hue_shift`).
pub const SHADER_PARAMS_BYTES: usize = 16;

/// Header comment prepended to generated HLSL so `bp_win_d3d11.c`'s `bp_win_has_frame()`
/// detects the existing `cbuffer Frame` declaration and skips duplicate injection.
pub const HLSL_FRAME_GUARD_COMMENT: &str = "// cbuffer Frame provided by naga at register(b0)\n";

/// Errors returned by shader lookup, validation, compilation, and CPU rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShaderError {
    /// Requested shader ID is not in the curated library.
    NotFound(String),
    /// Invalid argument (empty source, zero/oversized dimensions, unknown OS tag).
    InvalidArg(String),
    /// WGSL parsing error from `naga`.
    Parse(String),
    /// WGSL validation error from `naga`.
    Validation(String),
    /// MSL backend emission error from `naga`.
    MslEmit(String),
    /// HLSL backend emission error from `naga`.
    HlslEmit(String),
    /// Structural error while fusing source WGSL with the GPU FX pass.
    Fuse(String),
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "shader not found: {id}"),
            Self::InvalidArg(msg) => write!(f, "invalid shader argument: {msg}"),
            Self::Parse(msg) => write!(f, "WGSL parse error: {msg}"),
            Self::Validation(msg) => write!(f, "WGSL validation error: {msg}"),
            Self::MslEmit(msg) => write!(f, "MSL emit error: {msg}"),
            Self::HlslEmit(msg) => write!(f, "HLSL emit error: {msg}"),
            Self::Fuse(msg) => write!(f, "shader fusion error: {msg}"),
        }
    }
}

impl std::error::Error for ShaderError {}

/// Static metadata describing a curated built-in architectural shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub param_count: usize,
}

/// Compiled shader payload ready for macOS Metal and Windows 11 D3D11 hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderPayload {
    pub id: String,
    pub name: String,
    pub about: String,
    pub param_count: usize,
    pub msl: String,
    pub hlsl: String,
    pub params_bytes: Vec<u8>,
}

const BUILTIN_METAS: [ShaderMeta; 28] = [
    ShaderMeta {
        id: "aurora",
        name: "Aurora",
        about: "Twilight slate sky with flowing glacial aurora curtains",
        param_count: 4,
    },
    ShaderMeta {
        id: "monolith_shaft",
        name: "Monolith Shaft",
        about: "Brutalist concrete atrium pierced by drifting daylight",
        param_count: 4,
    },
    ShaderMeta {
        id: "limestone_silk_wave",
        name: "Limestone Silk Wave",
        about: "Sculptural limestone plaster folds in raking morning light",
        param_count: 4,
    },
    ShaderMeta {
        id: "alpine_mist",
        name: "Alpine Mist",
        about: "Layered alpine ridge silhouettes receding into pale fog",
        param_count: 4,
    },
    ShaderMeta {
        id: "blueprint_flow",
        name: "Blueprint Flow",
        about: "Architectural drafting sheet with cobalt streamlines and grid",
        param_count: 4,
    },
    ShaderMeta {
        id: "celadon_dew",
        name: "Celadon Dew",
        about: "Celadon sage ceramic wash with refracted morning dew rings",
        param_count: 4,
    },
    ShaderMeta {
        id: "nebula",
        name: "Nebula",
        about: "Cosmic dust veil in slate-indigo, copper, and quiet stars",
        param_count: 4,
    },
    ShaderMeta {
        id: "obsidian_caustics",
        name: "Obsidian Caustics",
        about: "Volcanic stone basin laced with refracted silver-teal caustics",
        param_count: 4,
    },
    ShaderMeta {
        id: "travertine_drift",
        name: "Travertine Drift",
        about: "Sedimentary cut-stone bands drifting in warm sand and umber",
        param_count: 4,
    },
    ShaderMeta {
        id: "kinetic_grid",
        name: "Kinetic Grid",
        about: "Bauhaus drafting lattice with harmonic squares and vermilion ticks",
        param_count: 4,
    },
    ShaderMeta {
        id: "nordic_fjord",
        name: "Nordic Fjord",
        about: "Mirror-water fjord flanked by slate cliffs under polar twilight",
        param_count: 4,
    },
    ShaderMeta {
        id: "solar_corona",
        name: "Solar Corona",
        about: "Eclipse-lit architectural halo with vermilion-gold plumes",
        param_count: 4,
    },
    ShaderMeta {
        id: "cobalt_ripple",
        name: "Cobalt Ripple",
        about: "Concentric Bauhaus cobalt interference ripples over slate water",
        param_count: 4,
    },
    ShaderMeta {
        id: "terracotta_dunes",
        name: "Terracotta Dunes",
        about: "Wind-sculpted desert ridges in warm terracotta and dusk shadow",
        param_count: 4,
    },
    ShaderMeta {
        id: "glass_prism",
        name: "Glass Prism",
        about: "Fluted architectural glass ribs casting gentle spectral dispersion",
        param_count: 4,
    },
    ShaderMeta {
        id: "zen_ink",
        name: "Zen Ink",
        about: "Sumi-e ink wash diffusing slowly across handmade rice paper",
        param_count: 4,
    },
    ShaderMeta {
        id: "monolith_beam",
        name: "Monolith Beam",
        about: "Twilight slate architectural beam of calm raking light",
        param_count: 4,
    },
    ShaderMeta {
        id: "limestone_silk",
        name: "Limestone Silk",
        about: "Flowing silk-like limestone waves in warm pastel tones",
        param_count: 4,
    },
    ShaderMeta {
        id: "alpine_mist_layers",
        name: "Alpine Mist Layers",
        about: "Layered alpine mist drifting across cool morning tones",
        param_count: 4,
    },
    ShaderMeta {
        id: "blueprint_iso_grid",
        name: "Blueprint Iso Grid",
        about: "Isometric architectural blueprint grid on cool fog ground",
        param_count: 4,
    },
    ShaderMeta {
        id: "celadon_dew_ripples",
        name: "Celadon Dew Ripples",
        about: "Concentric dew ripples spreading across a celadon sage surface",
        param_count: 4,
    },
    ShaderMeta {
        id: "bauhaus_kinetic_planes",
        name: "Bauhaus Kinetic Planes",
        about: "Kinetic geometric planes in primary Bauhaus architectural colors",
        param_count: 4,
    },
    ShaderMeta {
        id: "swiss_horizon_dither",
        name: "Swiss Horizon Dither",
        about: "Horizontal Swiss horizon bands with ordered Bayer dithering",
        param_count: 4,
    },
    ShaderMeta {
        id: "travertine_caustics",
        name: "Travertine Caustics",
        about: "Soft caustic light patterns over warm travertine stone",
        param_count: 4,
    },
    ShaderMeta {
        id: "mineral_strata",
        name: "Mineral Strata",
        about: "Horizontal geological strata layers in muted mineral tones",
        param_count: 4,
    },
    ShaderMeta {
        id: "paper_grain_field",
        name: "Paper Grain Field",
        about: "Fine paper grain fiber field with subtle tonal variation",
        param_count: 4,
    },
    ShaderMeta {
        id: "orbital_arc_sweep",
        name: "Orbital Arc Sweep",
        about: "Sweeping orbital arcs with calm architectural light trails",
        param_count: 4,
    },
    ShaderMeta {
        id: "smoked_slate_aurora",
        name: "Smoked Slate Aurora",
        about: "Soft aurora curtains drifting over dark smoked slate",
        param_count: 4,
    },
];

const BUILTIN_IDS: [&str; 28] = [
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

/// Return metadata for all 28 curated built-in architectural shaders (16 core + 12 community).
pub fn builtin_shader_metas() -> &'static [ShaderMeta] {
    &BUILTIN_METAS
}

/// Return the ordered IDs of all 28 curated built-in architectural shaders.
pub fn library_ids() -> &'static [&'static str] {
    &BUILTIN_IDS
}

/// Return the embedded WGSL source for a curated built-in shader ID.
pub fn builtin_wgsl_source(id: &str) -> Option<&'static str> {
    match id.trim().to_ascii_lowercase().as_str() {
        "aurora" => Some(include_str!("../../../shaders/aurora.wgsl")),
        "monolith_shaft" => Some(include_str!("../../../shaders/monolith_shaft.wgsl")),
        "limestone_silk_wave" => Some(include_str!("../../../shaders/limestone_silk_wave.wgsl")),
        "alpine_mist" => Some(include_str!("../../../shaders/alpine_mist.wgsl")),
        "blueprint_flow" => Some(include_str!("../../../shaders/blueprint_flow.wgsl")),
        "celadon_dew" => Some(include_str!("../../../shaders/celadon_dew.wgsl")),
        "nebula" => Some(include_str!("../../../shaders/nebula.wgsl")),
        "obsidian_caustics" => Some(include_str!("../../../shaders/obsidian_caustics.wgsl")),
        "travertine_drift" => Some(include_str!("../../../shaders/travertine_drift.wgsl")),
        "kinetic_grid" => Some(include_str!("../../../shaders/kinetic_grid.wgsl")),
        "nordic_fjord" => Some(include_str!("../../../shaders/nordic_fjord.wgsl")),
        "solar_corona" => Some(include_str!("../../../shaders/solar_corona.wgsl")),
        "cobalt_ripple" => Some(include_str!("../../../shaders/cobalt_ripple.wgsl")),
        "terracotta_dunes" => Some(include_str!("../../../shaders/terracotta_dunes.wgsl")),
        "glass_prism" => Some(include_str!("../../../shaders/glass_prism.wgsl")),
        "zen_ink" => Some(include_str!("../../../shaders/zen_ink.wgsl")),
        "monolith_beam" => Some(include_str!("../../../shaders/community/monolith_beam.wgsl")),
        "limestone_silk" => Some(include_str!("../../../shaders/community/limestone_silk.wgsl")),
        "alpine_mist_layers" => Some(include_str!("../../../shaders/community/alpine_mist_layers.wgsl")),
        "blueprint_iso_grid" => Some(include_str!("../../../shaders/community/blueprint_iso_grid.wgsl")),
        "celadon_dew_ripples" => Some(include_str!("../../../shaders/community/celadon_dew_ripples.wgsl")),
        "bauhaus_kinetic_planes" => Some(include_str!("../../../shaders/community/bauhaus_kinetic_planes.wgsl")),
        "swiss_horizon_dither" => Some(include_str!("../../../shaders/community/swiss_horizon_dither.wgsl")),
        "travertine_caustics" => Some(include_str!("../../../shaders/community/travertine_caustics.wgsl")),
        "mineral_strata" => Some(include_str!("../../../shaders/community/mineral_strata.wgsl")),
        "paper_grain_field" => Some(include_str!("../../../shaders/community/paper_grain_field.wgsl")),
        "orbital_arc_sweep" => Some(include_str!("../../../shaders/community/orbital_arc_sweep.wgsl")),
        "smoked_slate_aurora" => Some(include_str!("../../../shaders/community/smoked_slate_aurora.wgsl")),
        _ => None,
    }
}

/// Pack shader parameters into the locked 16-byte little-endian `Params` uniform.
pub fn pack_shader_params(speed: f32, intensity: f32, scale: f32, hue_shift: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(SHADER_PARAMS_BYTES);
    let safe = |v: f32, def: f32, lo: f32, hi: f32| -> f32 {
        if v.is_finite() { v.clamp(lo, hi) } else { def }
    };
    out.extend_from_slice(&safe(speed, 1.0, 0.0, 8.0).to_le_bytes());
    out.extend_from_slice(&safe(intensity, 1.0, 0.0, 2.5).to_le_bytes());
    out.extend_from_slice(&safe(scale, 1.0, 0.25, 4.0).to_le_bytes());
    out.extend_from_slice(&safe(hue_shift, 0.0, -1.0, 1.0).to_le_bytes());
    out
}

/// Parse and validate WGSL source using `naga`.
pub(crate) fn parse_and_validate_wgsl(
    source: &str,
) -> Result<(naga::Module, naga::valid::ModuleInfo), ShaderError> {
    if source.trim().is_empty() {
        return Err(ShaderError::InvalidArg("WGSL source is empty".to_owned()));
    }
    let module = wgsl::parse_str(source).map_err(|err| ShaderError::Parse(err.emit_to_string(source)))?;
    let mut validator = Validator::new(ValidationFlags::all(), Capabilities::empty());
    let info = validator
        .validate(&module)
        .map_err(|err| ShaderError::Validation(err.emit_to_string(source)))?;
    Ok((module, info))
}

/// Compile WGSL to MSL with explicit entry point resource bindings.
pub(crate) fn compile_wgsl_to_msl_with_map(
    source: &str,
    entry_points: &[&str],
    resources: &[(u32, u32, msl::BindTarget)],
) -> Result<String, ShaderError> {
    let (module, info) = parse_and_validate_wgsl(source)?;

    let mut per_entry_point_map = msl::EntryPointResourceMap::new();
    for ep in entry_points {
        let mut ep_res = msl::EntryPointResources::default();
        for (group, binding, target) in resources {
            ep_res.resources.insert(
                ResourceBinding {
                    group: *group,
                    binding: *binding,
                },
                target.clone(),
            );
        }
        per_entry_point_map.insert((*ep).to_owned(), ep_res);
    }

    let options = msl::Options {
        lang_version: (2, 4),
        per_entry_point_map,
        inline_samplers: Vec::new(),
        spirv_cross_compatibility: false,
        fake_missing_bindings: false,
        bounds_check_policies: naga::proc::BoundsCheckPolicies::default(),
        zero_initialize_workgroup_memory: true,
        force_loop_bounding: false,
    };

    let (msl_src, _translation_info) = msl::write_string(
        &module,
        &info,
        &options,
        &msl::PipelineOptions::default(),
    )
    .map_err(|err| ShaderError::MslEmit(err.to_string()))?;

    Ok(msl_src)
}

/// Compile WGSL to HLSL SM 5.0 with explicit register bindings and optional `cbuffer Frame` guard.
pub(crate) fn compile_wgsl_to_hlsl_with_map(
    source: &str,
    bindings: &[(u32, u32, hlsl::BindTarget)],
    include_frame_guard: bool,
) -> Result<String, ShaderError> {
    let (module, info) = parse_and_validate_wgsl(source)?;

    let mut binding_map: hlsl::BindingMap = BTreeMap::new();
    for (group, binding, target) in bindings {
        binding_map.insert(
            ResourceBinding {
                group: *group,
                binding: *binding,
            },
            target.clone(),
        );
    }

    let options = hlsl::Options {
        shader_model: ShaderModel::V5_0,
        binding_map,
        fake_missing_bindings: false,
        special_constants_binding: None,
        push_constants_target: None,
        zero_initialize_workgroup_memory: true,
        restrict_indexing: false,
    };

    let mut body = String::new();
    let mut writer = hlsl::Writer::new(&mut body, &options);
    writer
        .write(&module, &info, None)
        .map_err(|err| ShaderError::HlslEmit(err.to_string()))?;

    if include_frame_guard {
        let mut out = String::with_capacity(HLSL_FRAME_GUARD_COMMENT.len() + body.len());
        out.push_str(HLSL_FRAME_GUARD_COMMENT);
        out.push_str(&body);
        Ok(out)
    } else {
        Ok(body)
    }
}

fn default_shader_msl_bindings() -> [(u32, u32, msl::BindTarget); 2] {
    [
        (
            0,
            0,
            msl::BindTarget {
                buffer: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            1,
            msl::BindTarget {
                buffer: Some(1),
                ..msl::BindTarget::default()
            },
        ),
    ]
}

fn default_shader_hlsl_bindings() -> [(u32, u32, hlsl::BindTarget); 2] {
    [
        (
            0,
            0,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            1,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
    ]
}

/// Compile a WGSL shader into Metal Shading Language 2.4 with `Frame -> buffer(0)` and `Params -> buffer(1)`.
pub fn compile_wgsl_to_msl(wgsl: &str) -> Result<String, ShaderError> {
    let bindings = default_shader_msl_bindings();
    compile_wgsl_to_msl_with_map(wgsl, &["shader_vs", "shader_fs"], &bindings)
}

/// Compile a WGSL shader into HLSL SM 5.0 with `Frame -> b0` and `Params -> b1`.
pub fn compile_wgsl_to_hlsl(wgsl: &str) -> Result<String, ShaderError> {
    let bindings = default_shader_hlsl_bindings();
    compile_wgsl_to_hlsl_with_map(wgsl, &bindings, true)
}

/// Validate that both `shader_vs` (vertex) and `shader_fs` (fragment) entry points exist.
pub fn validate_shader_entry_points(wgsl: &str) -> Result<(), ShaderError> {
    let (module, _) = parse_and_validate_wgsl(wgsl)?;
    let has_vs = module
        .entry_points
        .iter()
        .any(|ep| ep.stage == ShaderStage::Vertex && ep.name == "shader_vs");
    let has_fs = module
        .entry_points
        .iter()
        .any(|ep| ep.stage == ShaderStage::Fragment && ep.name == "shader_fs");
    if !has_vs || !has_fs {
        return Err(ShaderError::Validation(
            "shader must define vertex `shader_vs` and fragment `shader_fs` entry points".to_owned(),
        ));
    }
    Ok(())
}

fn find_meta(id: &str) -> Option<&'static ShaderMeta> {
    let norm = id.trim().to_ascii_lowercase();
    BUILTIN_METAS.iter().find(|m| m.id == norm)
}

fn is_windows_tag(os_tag: &str) -> bool {
    let low = os_tag.trim().to_ascii_lowercase();
    low == "windows" || low == "win" || low == "win32" || low == "win64"
}

/// Compile a curated built-in shader to both MSL and HLSL SM 5.0.
pub fn compile_library_shader(id: &str, speed: f32) -> Result<ShaderPayload, ShaderError> {
    let meta = find_meta(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    let wgsl = builtin_wgsl_source(meta.id)
        .ok_or_else(|| ShaderError::NotFound(meta.id.to_owned()))?;
    let msl = compile_wgsl_to_msl(wgsl)?;
    let hlsl = compile_wgsl_to_hlsl(wgsl)?;
    Ok(ShaderPayload {
        id: meta.id.to_owned(),
        name: meta.name.to_owned(),
        about: meta.about.to_owned(),
        param_count: meta.param_count,
        msl,
        hlsl,
        params_bytes: pack_shader_params(speed, 1.0, 1.0, 0.0),
    })
}

/// Compile a curated built-in shader for a specific target OS tag (`"macos"` or `"windows"`).
pub fn compile_library_shader_for_os(
    id: &str,
    os_tag: &str,
    speed: f32,
) -> Result<ShaderPayload, ShaderError> {
    let meta = find_meta(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    let wgsl = builtin_wgsl_source(meta.id)
        .ok_or_else(|| ShaderError::NotFound(meta.id.to_owned()))?;
    let (msl, hlsl) = if is_windows_tag(os_tag) {
        (String::new(), compile_wgsl_to_hlsl(wgsl)?)
    } else {
        (compile_wgsl_to_msl(wgsl)?, String::new())
    };
    Ok(ShaderPayload {
        id: meta.id.to_owned(),
        name: meta.name.to_owned(),
        about: meta.about.to_owned(),
        param_count: meta.param_count,
        msl,
        hlsl,
        params_bytes: pack_shader_params(speed, 1.0, 1.0, 0.0),
    })
}

/// Compile a user-supplied custom WGSL shader to both MSL and HLSL SM 5.0.
pub fn compile_custom_shader(
    id: &str,
    wgsl: &str,
    speed: f32,
) -> Result<ShaderPayload, ShaderError> {
    validate_shader_entry_points(wgsl)?;
    let msl = compile_wgsl_to_msl(wgsl)?;
    let hlsl = compile_wgsl_to_hlsl(wgsl)?;
    let clean_id = if id.trim().is_empty() { "custom" } else { id.trim() };
    Ok(ShaderPayload {
        id: clean_id.to_owned(),
        name: clean_id.to_owned(),
        about: "Custom WGSL shader".to_owned(),
        param_count: 4,
        msl,
        hlsl,
        params_bytes: pack_shader_params(speed, 1.0, 1.0, 0.0),
    })
}

/// Compile a user-supplied custom WGSL shader for a specific target OS tag (`"macos"` or `"windows"`).
pub fn compile_custom_shader_for_os(
    id: &str,
    wgsl: &str,
    os_tag: &str,
    speed: f32,
) -> Result<ShaderPayload, ShaderError> {
    validate_shader_entry_points(wgsl)?;
    let (msl, hlsl) = if is_windows_tag(os_tag) {
        (String::new(), compile_wgsl_to_hlsl(wgsl)?)
    } else {
        (compile_wgsl_to_msl(wgsl)?, String::new())
    };
    let clean_id = if id.trim().is_empty() { "custom" } else { id.trim() };
    Ok(ShaderPayload {
        id: clean_id.to_owned(),
        name: clean_id.to_owned(),
        about: "Custom WGSL shader".to_owned(),
        param_count: 4,
        msl,
        hlsl,
        params_bytes: pack_shader_params(speed, 1.0, 1.0, 0.0),
    })
}

/// Select the OS-appropriate compiled shader source from a `ShaderPayload`.
pub fn shader_source_for_os<'a>(os_tag: &str, payload: &'a ShaderPayload) -> &'a str {
    if is_windows_tag(os_tag) {
        if !payload.hlsl.is_empty() {
            &payload.hlsl
        } else {
            &payload.msl
        }
    } else if !payload.msl.is_empty() {
        &payload.msl
    } else {
        &payload.hlsl
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash21(x: f32, y: f32) -> f32 {
    ((x * 127.1 + y * 311.7).sin() * 43_758.547).fract().abs()
}

fn value_noise(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash21(ix, iy);
    let b = hash21(ix + 1.0, iy);
    let c = hash21(ix, iy + 1.0);
    let d = hash21(ix + 1.0, iy + 1.0);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

fn sample_cpu_shader(id: &str, u: f32, v: f32, aspect: f32, t: f32) -> [f32; 3] {
    let px = (u - 0.5) * aspect;
    let py = v - 0.5;
    match id {
        "aurora" => {
            let mut col = lerp3([0.045, 0.062, 0.095], [0.145, 0.172, 0.202], v);
            let w = value_noise(px * 1.6 + t * 0.18, py * 1.1);
            let band = (-(py + 0.06 - 0.14 * (px * 1.8 + t * 0.22 + w * 2.1).sin()).abs() * 5.2).exp();
            let rays = 0.65 + 0.35 * (px * 20.0 + w * 12.0 + t * 0.35).sin();
            let g = band * rays * smoothstep(0.15, 0.85, w);
            col = [col[0] + 0.18 * g, col[1] + 0.72 * g, col[2] + 0.66 * g];
            col
        }
        "monolith_shaft" => {
            let wall = lerp3([0.115, 0.125, 0.142], [0.195, 0.208, 0.228], 1.0 - v);
            let ang = 0.46 + 0.07 * (t * 0.14).sin();
            let rx = px * ang.cos() - py * ang.sin();
            let shaft = 1.0 - smoothstep(0.14, 0.28, rx.abs());
            [wall[0] + 0.72 * shaft, wall[1] + 0.68 * shaft, wall[2] + 0.58 * shaft]
        }
        "limestone_silk_wave" => {
            let h = (px * 3.8 + py * 1.8 + t * 0.32).sin() * 0.6
                + (px * 2.2 - py * 4.1 - t * 0.24).cos() * 0.4;
            let k = h * 0.5 + 0.5;
            lerp3([0.68, 0.64, 0.57], [0.92, 0.90, 0.86], k)
        }
        "alpine_mist" => {
            let mut col = lerp3([0.76, 0.81, 0.86], [0.93, 0.94, 0.95], v);
            for i in 0..4 {
                let fi = i as f32;
                let depth = (fi + 1.0) / 4.0;
                let ridge = 0.30 + fi * 0.13 + (0.5 - value_noise(u * aspect * (1.5 + fi * 0.5) + t * 0.02, fi * 3.7)) * 0.18;
                if v > ridge {
                    let lc = lerp3([0.62, 0.68, 0.74], [0.15, 0.19, 0.23], depth * 0.85);
                    col = lerp3(col, lc, 0.55 + 0.4 * depth);
                }
            }
            col
        }
        "blueprint_flow" => {
            let paper = [0.865, 0.895, 0.928];
            let fval = (px * 3.4 + t * 0.25).sin() * (py * 3.0 - t * 0.18).cos();
            let iso = ((fval * 5.0).fract().abs() - 0.5).abs();
            let line = 1.0 - smoothstep(0.02, 0.07, iso);
            lerp3(paper, [0.149, 0.325, 0.722], line * 0.6)
        }
        "celadon_dew" => {
            let bg = lerp3([0.84, 0.87, 0.84], [0.70, 0.76, 0.71], v);
            let ring = (-(px * px + py * py).sqrt().fract().sub_abs(0.35) * 20.0).exp();
            [bg[0] + 0.14 * ring, bg[1] + 0.16 * ring, bg[2] + 0.12 * ring]
        }
        "nebula" => {
            let f = value_noise(px * 2.4 + t * 0.05, py * 2.4 - t * 0.03);
            let core = (-(px * px + py * py).sqrt() * 1.4).exp();
            [
                0.032 + 0.16 * f + 0.52 * core * f,
                0.038 + 0.24 * f + 0.22 * core,
                0.056 + 0.42 * f + 0.20 * core,
            ]
        }
        "obsidian_caustics" => {
            let c1 = ((px * 9.0 + t * 0.4).sin() * (py * 9.0 - t * 0.3).cos()).abs();
            let web = (-(1.0 - c1) * 6.0).exp();
            [0.045 + 0.45 * web, 0.052 + 0.62 * web, 0.064 + 0.68 * web]
        }
        "travertine_drift" => {
            let w = value_noise(px * 2.2 + t * 0.03, py * 5.0);
            let s = (py * 24.0 + w * 4.0 + t * 0.08).sin() * 0.5 + 0.5;
            lerp3([0.78, 0.72, 0.63], [0.91, 0.88, 0.82], s)
        }
        "kinetic_grid" => {
            let gx = (px * 8.0).fract().abs() - 0.5;
            let gy = (py * 8.0).fract().abs() - 0.5;
            let edge = smoothstep(0.46, 0.495, gx.abs().max(gy.abs()));
            let phase = (t * 0.65 + (px * 8.0).floor() * 0.5 + (py * 8.0).floor() * 0.4).sin() * 0.5 + 0.5;
            let base = lerp3([0.135, 0.150, 0.172], [0.185, 0.205, 0.232], phase);
            lerp3(base, [0.275, 0.305, 0.350], edge)
        }
        "nordic_fjord" => {
            let horizon = 0.56;
            if v < horizon {
                lerp3([0.11, 0.16, 0.24], [0.76, 0.74, 0.71], v / horizon)
            } else {
                let d = (v - horizon) / (1.0 - horizon);
                lerp3([0.36, 0.44, 0.51], [0.09, 0.14, 0.20], d)
            }
        }
        "solar_corona" => {
            let r = (px * px + py * py).sqrt();
            let rad = 0.24;
            let corona = (-(r - rad).max(0.0) * 5.2).exp() * smoothstep(rad - 0.01, rad + 0.02, r);
            let disc = 1.0 - smoothstep(rad - 0.005, rad + 0.005, r);
            let c = [0.055 + 0.88 * corona, 0.060 + 0.54 * corona, 0.072 + 0.28 * corona];
            lerp3(c, [0.025, 0.028, 0.036], disc * 0.96)
        }
        "cobalt_ripple" => {
            let d1 = ((px + 0.3).powi(2) + py.powi(2)).sqrt();
            let d2 = ((px - 0.3).powi(2) + py.powi(2)).sqrt();
            let h = ((d1 * 22.0 - t * 1.45).sin() + (d2 * 19.0 - t * 1.25).sin()) * 0.25 + 0.5;
            lerp3([0.06, 0.12, 0.26], [0.15, 0.33, 0.72], h)
        }
        "terracotta_dunes" => {
            let mut col = lerp3([0.88, 0.74, 0.62], [0.95, 0.88, 0.79], v);
            for i in 0..5 {
                let fi = i as f32;
                let ridge = 0.36 + fi * 0.11 + (u * aspect * (1.2 + fi * 0.2) * 2.0 + t * 0.02 + fi).sin() * 0.05;
                if v > ridge {
                    let shade = lerp3([0.42, 0.22, 0.16], [0.87, 0.59, 0.43], 1.0 - (fi / 6.0));
                    col = shade;
                }
            }
            col
        }
        "glass_prism" => {
            let flutes = (u * 18.0).fract() - 0.5;
            let diag = u * 0.7 + v * 0.3 + (flutes * std::f32::consts::PI).sin() * 0.04;
            let r = (-(diag - 0.42).abs() * 6.0).exp();
            let g = (-(diag - 0.45).abs() * 6.0).exp();
            let b = (-(diag - 0.48).abs() * 6.0).exp();
            [0.84 + 0.14 * r, 0.86 + 0.12 * g, 0.89 + 0.11 * b]
        }
        "zen_ink" => {
            let w = value_noise(px * 2.5 + t * 0.05, py * 2.5);
            let d = ((px + 0.2).powi(2) + (py + 0.04).powi(2)).sqrt() - w * 0.35;
            let ink = 1.0 - smoothstep(0.18, 0.56, d);
            lerp3([0.925, 0.918, 0.896], [0.11, 0.12, 0.13], ink * 0.82)
        }
        "monolith_beam" => {
            let beam = (-(px - 0.1 * (t * 0.2).sin()).abs() * 6.0).exp();
            [0.14 + 0.52 * beam, 0.16 + 0.48 * beam, 0.19 + 0.42 * beam]
        }
        "limestone_silk" => {
            let k = ((px * 4.2 + py * 1.5 + t * 0.25).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            lerp3([0.74, 0.70, 0.64], [0.93, 0.90, 0.85], k)
        }
        "alpine_mist_layers" => {
            let n = value_noise(u * 4.0 + t * 0.05, v * 3.0);
            lerp3([0.78, 0.82, 0.86], [0.92, 0.94, 0.96], (v * 0.6 + n * 0.4).clamp(0.0, 1.0))
        }
        "blueprint_iso_grid" => {
            let gx = ((px * 10.0 + py * 6.0).fract().abs() - 0.5).abs();
            let gy = ((px * 10.0 - py * 6.0).fract().abs() - 0.5).abs();
            let line = 1.0 - smoothstep(0.02, 0.05, gx.min(gy));
            lerp3([0.867, 0.894, 0.925], [0.149, 0.325, 0.722], line * 0.45)
        }
        "celadon_dew_ripples" => {
            let r = (px * px + py * py).sqrt();
            let rip = ((r * 18.0 - t * 1.2).sin() * 0.5 + 0.5) * (-r * 2.5).exp();
            lerp3([0.82, 0.86, 0.82], [0.64, 0.72, 0.66], rip)
        }
        "bauhaus_kinetic_planes" => {
            if u < 0.34 { [0.85, 0.37, 0.26] } else if u < 0.67 { [0.15, 0.33, 0.72] } else { [0.88, 0.78, 0.35] }
        }
        "swiss_horizon_dither" => {
            let band = (v * 6.0 + t * 0.05).floor() / 6.0;
            lerp3([0.16, 0.18, 0.21], [0.86, 0.87, 0.89], band.clamp(0.0, 1.0))
        }
        "travertine_caustics" => {
            let c = ((px * 8.0 + t * 0.3).sin() * (py * 8.0 - t * 0.25).cos()).abs();
            lerp3([0.78, 0.73, 0.65], [0.95, 0.91, 0.84], c)
        }
        "mineral_strata" => {
            let s = (v * 14.0 + value_noise(u * 3.0, v * 8.0) * 1.5).sin() * 0.5 + 0.5;
            lerp3([0.38, 0.41, 0.44], [0.76, 0.74, 0.70], s)
        }
        "paper_grain_field" => {
            let g = value_noise(u * 32.0, v * 32.0);
            lerp3([0.88, 0.86, 0.82], [0.94, 0.93, 0.90], g)
        }
        "orbital_arc_sweep" => {
            let r = (px * px + py * py).sqrt();
            let arc = (-(r - 0.32).abs() * 35.0).exp();
            [0.10 + 0.65 * arc, 0.12 + 0.62 * arc, 0.16 + 0.58 * arc]
        }
        "smoked_slate_aurora" => {
            let n = value_noise(v * 4.0 + t * 0.25, u * 3.0);
            let glow = (-(u - 0.5 - (n - 0.5) * 0.2).abs() * 6.0).exp();
            [0.10 + 0.22 * glow, 0.11 + 0.42 * glow, 0.13 + 0.40 * glow]
        }
        _ => [u, v, 0.5],
    }
}

trait SubAbs {
    fn sub_abs(self, other: f32) -> f32;
}

impl SubAbs for f32 {
    #[inline]
    fn sub_abs(self, other: f32) -> f32 {
        (self - other).abs()
    }
}

/// Deterministic pure-Rust RGBA8 CPU renderer for `--cpu` fallback and thumbnail previews.
pub fn render_shader_cpu(
    id: &str,
    width: u32,
    height: u32,
    time_sec: f32,
) -> Result<Vec<u8>, ShaderError> {
    let meta = find_meta(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    if width == 0 || height == 0 {
        return Err(ShaderError::InvalidArg("dimensions must be > 0".to_owned()));
    }
    let pixels = (width as u64)
        .checked_mul(height as u64)
        .ok_or_else(|| ShaderError::InvalidArg("dimensions overflow".to_owned()))?;
    if pixels > 16_777_216 {
        return Err(ShaderError::InvalidArg("render target exceeds 16M pixel CPU cap".to_owned()));
    }

    let t = if time_sec.is_finite() { time_sec } else { 0.0 };
    let aspect = width as f32 / height as f32;
    let mut out = vec![0u8; (pixels as usize) * 4];
    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let rgb = sample_cpu_shader(meta.id, u, v, aspect, t);
            let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
            out[idx] = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 3] = 255;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_library_has_28_unique_shaders() {
        let metas = builtin_shader_metas();
        let ids = library_ids();
        assert_eq!(metas.len(), 28);
        assert_eq!(ids.len(), 28);
        let uniq: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(uniq.len(), 28);
        for (meta, id) in metas.iter().zip(ids.iter()) {
            assert_eq!(meta.id, *id);
            assert!(builtin_wgsl_source(id).is_some(), "missing WGSL for {id}");
        }
    }

    #[test]
    fn all_16_shaders_compile_to_msl_and_hlsl_with_exact_abi() {
        for id in library_ids() {
            let payload = compile_library_shader(id, 1.25)
                .unwrap_or_else(|e| panic!("failed compiling {id}: {e}"));
            assert_eq!(payload.id, *id);
            assert_eq!(payload.params_bytes.len(), SHADER_PARAMS_BYTES);

            assert!(payload.msl.contains("shader_vs"), "{id} MSL missing shader_vs");
            assert!(payload.msl.contains("shader_fs"), "{id} MSL missing shader_fs");
            assert!(payload.msl.contains("buffer(0)"), "{id} MSL missing buffer(0)");
            assert!(payload.msl.contains("buffer(1)"), "{id} MSL missing buffer(1)");

            assert!(
                payload.hlsl.starts_with(HLSL_FRAME_GUARD_COMMENT),
                "{id} HLSL missing cbuffer Frame guard comment"
            );
            assert!(payload.hlsl.contains("cbuffer Frame"), "{id} HLSL missing cbuffer Frame marker");
            assert!(payload.hlsl.contains("shader_vs"), "{id} HLSL missing shader_vs");
            assert!(payload.hlsl.contains("shader_fs"), "{id} HLSL missing shader_fs");
            assert!(payload.hlsl.contains("register(b0)"), "{id} HLSL missing register(b0)");
            assert!(payload.hlsl.contains("register(b1)"), "{id} HLSL missing register(b1)");
        }
    }

    #[test]
    fn compile_for_os_populates_only_requested_target() {
        let mac = compile_library_shader_for_os("aurora", "macos", 1.0).unwrap();
        assert!(!mac.msl.is_empty());
        assert!(mac.hlsl.is_empty());
        assert!(shader_source_for_os("macos", &mac).contains("shader_fs"));

        let win = compile_library_shader_for_os("aurora", "windows", 1.0).unwrap();
        assert!(win.msl.is_empty());
        assert!(!win.hlsl.is_empty());
        assert!(shader_source_for_os("windows", &win).contains("cbuffer Frame"));
    }

    #[test]
    fn custom_shader_validates_and_compiles() {
        let wgsl = builtin_wgsl_source("zen_ink").unwrap();
        let payload = compile_custom_shader("my_ink", wgsl, 0.75).unwrap();
        assert_eq!(payload.id, "my_ink");
        assert!(payload.msl.contains("shader_vs"));
        assert!(payload.hlsl.contains("shader_fs"));

        let bad = compile_custom_shader("broken", "fn oops() {}", 1.0);
        assert!(bad.is_err());

        let win = compile_custom_shader_for_os("win_ink", wgsl, "windows", 1.5).unwrap();
        assert!(win.msl.is_empty());
        assert!(!win.hlsl.is_empty());
    }

    #[test]
    fn pack_shader_params_is_16_bytes_le_and_clamped() {
        let b = pack_shader_params(1.5, 0.8, 2.0, -0.25);
        assert_eq!(b.len(), 16);
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 1.5);
        assert_eq!(f32::from_le_bytes(b[4..8].try_into().unwrap()), 0.8);
        assert_eq!(f32::from_le_bytes(b[8..12].try_into().unwrap()), 2.0);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), -0.25);

        let c = pack_shader_params(f32::NAN, 9.0, 0.01, -4.0);
        assert_eq!(f32::from_le_bytes(c[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(c[4..8].try_into().unwrap()), 2.5);
        assert_eq!(f32::from_le_bytes(c[8..12].try_into().unwrap()), 0.25);
        assert_eq!(f32::from_le_bytes(c[12..16].try_into().unwrap()), -1.0);
    }

    #[test]
    fn cpu_renderer_produces_deterministic_rgba_for_all_16_shaders() {
        for id in library_ids() {
            let a = render_shader_cpu(id, 32, 18, 1.5).unwrap();
            let b = render_shader_cpu(id, 32, 18, 1.5).unwrap();
            assert_eq!(a.len(), 32 * 18 * 4);
            assert_eq!(a, b);
            assert!(a.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        }
        assert!(render_shader_cpu("aurora", 0, 16, 0.0).is_err());
        assert!(render_shader_cpu("nonexistent", 16, 16, 0.0).is_err());
    }

    #[test]
    fn builtin_wgsl_source_trims_and_ignores_ascii_case() {
        assert!(builtin_wgsl_source("  AURORA ").is_some());
        assert!(builtin_wgsl_source("Zen_Ink").is_some());
        assert!(builtin_wgsl_source("unknown_shader").is_none());
    }

    #[test]
    fn custom_shader_rejects_empty_and_missing_entry_points() {
        assert!(matches!(
            compile_custom_shader("empty", "   ", 1.0),
            Err(ShaderError::InvalidArg(_))
        ));
        let only_vs = "@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }";
        assert!(matches!(
            compile_custom_shader("only_vs", only_vs, 1.0),
            Err(ShaderError::Validation(_))
        ));
        let only_fs = "@fragment fn shader_fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
        assert!(matches!(
            compile_custom_shader("only_fs", only_fs, 1.0),
            Err(ShaderError::Validation(_))
        ));
    }

    #[test]
    fn shader_source_for_os_falls_back_when_only_one_backend_present() {
        let mac = compile_library_shader_for_os("aurora", "macos", 1.0).unwrap();
        assert_eq!(shader_source_for_os("windows", &mac), mac.msl);

        let win = compile_library_shader_for_os("aurora", "windows", 1.0).unwrap();
        assert_eq!(shader_source_for_os("macos", &win), win.hlsl);
    }

    #[test]
    fn cpu_renderer_produces_non_flat_artwork_for_all_16_shaders() {
        for id in library_ids() {
            let buf = render_shader_cpu(id, 48, 27, 2.0).unwrap();
            let first = &buf[0..4];
            let differs = buf.as_chunks::<4>().0.iter().any(|px| {
                px[0].abs_diff(first[0]) > 4
                    || px[1].abs_diff(first[1]) > 4
                    || px[2].abs_diff(first[2]) > 4
            });
            assert!(differs, "CPU render for {id} appears completely flat");
        }
    }

    #[test]
    fn cpu_renderer_animates_over_time() {
        let t0 = render_shader_cpu("aurora", 32, 18, 0.0).unwrap();
        let t1 = render_shader_cpu("aurora", 32, 18, 3.25).unwrap();
        assert_ne!(t0, t1);
    }

    #[test]
    fn cpu_renderer_validates_bounds_and_nan_time() {
        assert!(matches!(
            render_shader_cpu("aurora", 5000, 5000, 0.0),
            Err(ShaderError::InvalidArg(_))
        ));
        assert!(matches!(
            render_shader_cpu("aurora", 16, 0, 0.0),
            Err(ShaderError::InvalidArg(_))
        ));
        let nan_ok = render_shader_cpu("aurora", 8, 8, f32::NAN).unwrap();
        let zero = render_shader_cpu("aurora", 8, 8, 0.0).unwrap();
        assert_eq!(nan_ok, zero);
    }

    #[test]
    fn pack_shader_params_handles_infinities() {
        let p = pack_shader_params(f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::INFINITY);
        assert_eq!(f32::from_le_bytes(p[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(p[4..8].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(p[8..12].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(p[12..16].try_into().unwrap()), 0.0);
    }

    #[test]
    fn unknown_shader_returns_not_found() {
        assert!(matches!(
            compile_library_shader("does_not_exist", 1.0),
            Err(ShaderError::NotFound(_))
        ));
        assert!(matches!(
            compile_library_shader_for_os("does_not_exist", "macos", 1.0),
            Err(ShaderError::NotFound(_))
        ));
    }

    #[test]
    fn all_16_wgsl_sources_contain_shade_and_uniform_abi() {
        for id in library_ids() {
            let src = builtin_wgsl_source(id).unwrap();
            assert!(src.contains("fn shade(uv: vec2<f32>, t: f32) -> vec3<f32>"), "{id} missing shade()");
            assert!(src.contains("@group(0) @binding(0) var<uniform> frame: Frame;"), "{id} missing frame binding");
            assert!(src.contains("@group(0) @binding(1) var<uniform> params: Params;"), "{id} missing params binding");
            assert!(src.contains("fn shader_vs("), "{id} missing shader_vs");
            assert!(src.contains("fn shader_fs("), "{id} missing shader_fs");
        }
    }

    #[test]
    fn hlsl_output_uses_register_b0_and_b1_without_duplicate_frame_guard_miss() {
        for id in library_ids() {
            let payload = compile_library_shader(id, 1.0).unwrap();
            assert!(payload.hlsl.contains("cbuffer Frame"));
            assert!(payload.hlsl.contains("register(b0)"));
            assert!(payload.hlsl.contains("register(b1)"));
        }
    }

    #[test]
    fn msl_output_preserves_exact_entry_point_names() {
        for id in library_ids() {
            let payload = compile_library_shader(id, 1.0).unwrap();
            assert!(payload.msl.contains("vertex ") && payload.msl.contains("shader_vs("));
            assert!(payload.msl.contains("fragment ") && payload.msl.contains("shader_fs("));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn metal_compiler_accepts_aurora_msl() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let payload = compile_library_shader("aurora", 1.0).unwrap();
        let mut child = Command::new("xcrun")
            .args(["-sdk", "macosx", "metal", "-x", "metal", "-c", "-", "-o", "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xcrun metal");
        child.stdin.as_mut().unwrap().write_all(payload.msl.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "aurora MSL failed metal compile:\n{}\n---MSL---\n{}",
            String::from_utf8_lossy(&out.stderr),
            payload.msl
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn metal_compiler_accepts_all_16_shaders_msl() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        for id in library_ids() {
            let payload = compile_library_shader(id, 1.0).unwrap();
            let mut child = Command::new("xcrun")
                .args(["-sdk", "macosx", "metal", "-x", "metal", "-c", "-", "-o", "/dev/null"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn xcrun metal");
            child.stdin.as_mut().unwrap().write_all(payload.msl.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{id} MSL failed metal compile:\n{}\n",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
