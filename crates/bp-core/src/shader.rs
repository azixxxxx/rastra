//! Curated 95-shader gallery library across 10 schools (`ADR-0010`, `ADR-0011`), `naga` WGSL -> MSL/HLSL SM 5.0
//! compiler, LZ4-packed kernel bundle, and deterministic pure-Rust CPU renderer (`ADR-0006`).

#[path = "shader_catalog.rs"]
mod shader_catalog;
#[path = "shader_cpu.rs"]
mod shader_cpu;
#[path = "shader_pack.rs"]
mod shader_pack;

use std::collections::BTreeMap;
use std::fmt;

use naga::back::hlsl::{self, ShaderModel};
use naga::back::msl;
use naga::front::wgsl;
use naga::proc::{BoundsCheckPolicies, BoundsCheckPolicy, Layouter};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, ResourceBinding, ShaderStage, Statement};

pub use shader_catalog::{SHADER_SCHOOLS, ShaderSchool};
pub use shader_pack::{
    EMBEDDED_PACK_LZ4, KERNEL_FILES, embedded_kernel, embedded_prelude, encode_shader_pack,
};

/// Locked `Frame` uniform size in bytes (`vec2 res, f32 time, f32 dpr, vec2 pointer, f32 seed, f32 pad`).
pub const SHADER_FRAME_BYTES: usize = 32;

/// Locked shader `Params` uniform size in bytes (`speed, intensity, scale, hue_shift`).
pub const SHADER_PARAMS_BYTES: usize = 16;

/// Maximum source size accepted from untrusted custom WGSL.
pub const SHADER_MAX_SOURCE_BYTES: usize = 512 * 1024;
const SHADER_MAX_NESTING_DEPTH: usize = 64;
const SHADER_MAX_UNARY_CHAIN: usize = 64;
const SHADER_MAX_ELSE_IF_CHAIN: usize = 128;

/// Reject recursive-parser bombs before invoking `naga` on untrusted WGSL.
fn prefilter_wgsl_structure(source: &str) -> Result<(), ShaderError> {
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut angle_depth = 0usize;
    let mut unary = 0usize;
    let mut pending_else = false;
    let mut else_if_chain = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut nested = 1usize;
            while i < bytes.len() && nested > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    nested += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    nested -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            unary = 0;
            pending_else = false;
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &bytes[start..i];
            if word == b"else" {
                pending_else = true;
            } else if word == b"if" && pending_else {
                pending_else = false;
                else_if_chain += 1;
                if else_if_chain > SHADER_MAX_ELSE_IF_CHAIN {
                    return Err(ShaderError::InvalidArg(format!(
                        "WGSL else-if chain exceeds {SHADER_MAX_ELSE_IF_CHAIN}"
                    )));
                }
            } else {
                pending_else = false;
                if word == b"fn" {
                    else_if_chain = 0;
                }
            }
            unary = 0;
            continue;
        }
        // Skip two-character arrow/comparison/shift operators so they do not perturb `<`/`>` depth.
        if i + 1 < bytes.len()
            && matches!(
                (bytes[i], bytes[i + 1]),
                (b'-', b'>') | (b'<', b'=') | (b'>', b'=') | (b'<', b'<') | (b'>', b'>')
            )
        {
            unary = 0;
            pending_else = false;
            i += 2;
            continue;
        }
        match bytes[i] {
            b'(' | b'{' | b'[' => {
                depth += 1;
                if depth > SHADER_MAX_NESTING_DEPTH {
                    return Err(ShaderError::InvalidArg(format!(
                        "WGSL nesting depth exceeds {SHADER_MAX_NESTING_DEPTH}"
                    )));
                }
                if bytes[i] == b'{' {
                    angle_depth = 0;
                }
                unary = 0;
                pending_else = false;
            }
            b')' | b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if bytes[i] == b'}' {
                    angle_depth = 0;
                }
                unary = 0;
                pending_else = false;
            }
            b'<' => {
                angle_depth += 1;
                if angle_depth > SHADER_MAX_NESTING_DEPTH {
                    return Err(ShaderError::InvalidArg(format!(
                        "WGSL template nesting depth exceeds {SHADER_MAX_NESTING_DEPTH}"
                    )));
                }
                unary = 0;
                pending_else = false;
            }
            b'>' => {
                angle_depth = angle_depth.saturating_sub(1);
                unary = 0;
                pending_else = false;
            }
            b';' => {
                angle_depth = 0;
                unary = 0;
                pending_else = false;
            }
            b'!' | b'~' | b'-' | b'+' | b'*' | b'&' => {
                unary += 1;
                if unary > SHADER_MAX_UNARY_CHAIN {
                    return Err(ShaderError::InvalidArg(format!(
                        "WGSL unary operator chain exceeds {SHADER_MAX_UNARY_CHAIN}"
                    )));
                }
                pending_else = false;
            }
            b if b.is_ascii_whitespace() => {}
            _ => {
                unary = 0;
                pending_else = false;
            }
        }
        i += 1;
    }
    Ok(())
}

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
    pub school: &'static str,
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

/// Return metadata for all 95 curated built-in gallery shaders across 10 schools.
pub fn builtin_shader_metas() -> &'static [ShaderMeta] {
    &shader_catalog::BUILTIN_METAS
}

/// Return the ordered IDs of all 95 curated built-in gallery shaders.
pub fn library_ids() -> &'static [&'static str] {
    &shader_catalog::BUILTIN_IDS
}

/// Return the ordered list of all 10 gallery shader schools.
pub fn builtin_shader_schools() -> &'static [ShaderSchool] {
    &SHADER_SCHOOLS
}

/// Return all curated built-in shaders belonging to a specific visual school.
pub fn shaders_in_school(school: ShaderSchool) -> Vec<&'static ShaderMeta> {
    shader_catalog::SHADER_SPECS
        .iter()
        .filter(|s| s.school == school)
        .map(|s| &s.meta)
        .collect()
}

/// Resolve any built-in shader ID (including case-insensitive names and retired v1.1 aliases)
/// to its canonical gallery ID.
pub fn resolve_shader_id(id: &str) -> Option<&'static str> {
    let idx = shader_catalog::find_spec_index(id)?;
    Some(shader_catalog::SHADER_SPECS[idx].meta.id)
}

/// Return the assembled standalone WGSL source for a curated built-in shader ID (or legacy alias).
pub fn builtin_wgsl_source(id: &str) -> Option<&'static str> {
    let idx = shader_catalog::find_spec_index(id)?;
    Some(shader_pack::assembled_wgsl_by_index(idx))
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
    if source.len() > SHADER_MAX_SOURCE_BYTES {
        return Err(ShaderError::InvalidArg(format!(
            "WGSL source exceeds {SHADER_MAX_SOURCE_BYTES} bytes"
        )));
    }
    prefilter_wgsl_structure(source)?;
    let module =
        wgsl::parse_str(source).map_err(|err| ShaderError::Parse(err.emit_to_string(source)))?;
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
    compile_wgsl_to_msl_with_map_impl(source, entry_points, resources, false)
}

pub(crate) fn compile_wgsl_to_msl_with_map_impl(
    source: &str,
    entry_points: &[&str],
    resources: &[(u32, u32, msl::BindTarget)],
    force_loop_bounding: bool,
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

    let bounds_check_policies = if force_loop_bounding {
        BoundsCheckPolicies {
            index: BoundsCheckPolicy::Restrict,
            buffer: BoundsCheckPolicy::Restrict,
            image_load: BoundsCheckPolicy::Restrict,
            binding_array: BoundsCheckPolicy::Restrict,
        }
    } else {
        BoundsCheckPolicies::default()
    };

    let options = msl::Options {
        lang_version: (2, 4),
        per_entry_point_map,
        inline_samplers: Vec::new(),
        spirv_cross_compatibility: false,
        fake_missing_bindings: false,
        bounds_check_policies,
        zero_initialize_workgroup_memory: true,
        force_loop_bounding,
    };

    let (msl_src, _translation_info) =
        msl::write_string(&module, &info, &options, &msl::PipelineOptions::default())
            .map_err(|err| ShaderError::MslEmit(err.to_string()))?;

    Ok(msl_src)
}

/// Compile WGSL to HLSL SM 5.0 with explicit register bindings and optional `cbuffer Frame` guard.
pub(crate) fn compile_wgsl_to_hlsl_with_map(
    source: &str,
    bindings: &[(u32, u32, hlsl::BindTarget)],
    include_frame_guard: bool,
) -> Result<String, ShaderError> {
    compile_wgsl_to_hlsl_with_map_impl(source, bindings, include_frame_guard, false)
}

fn compile_wgsl_to_hlsl_with_map_impl(
    source: &str,
    bindings: &[(u32, u32, hlsl::BindTarget)],
    include_frame_guard: bool,
    restrict_indexing: bool,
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
        restrict_indexing,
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

fn compile_custom_wgsl_to_msl(wgsl: &str) -> Result<String, ShaderError> {
    let bindings = default_shader_msl_bindings();
    compile_wgsl_to_msl_with_map_impl(wgsl, &["shader_vs", "shader_fs"], &bindings, true)
}

fn compile_custom_wgsl_to_hlsl(wgsl: &str) -> Result<String, ShaderError> {
    let bindings = default_shader_hlsl_bindings();
    compile_wgsl_to_hlsl_with_map_impl(wgsl, &bindings, true, true)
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
            "shader must define vertex `shader_vs` and fragment `shader_fs` entry points"
                .to_owned(),
        ));
    }
    Ok(())
}

fn is_windows_tag(os_tag: &str) -> bool {
    let low = os_tag.trim().to_ascii_lowercase();
    low == "windows" || low == "win" || low == "win32" || low == "win64"
}

/// Compile a curated built-in shader (or legacy alias) to both MSL and HLSL SM 5.0.
pub fn compile_library_shader(id: &str, speed: f32) -> Result<ShaderPayload, ShaderError> {
    let idx =
        shader_catalog::find_spec_index(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    let meta = &shader_catalog::SHADER_SPECS[idx].meta;
    let wgsl = shader_pack::assembled_wgsl_by_index(idx);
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

/// Compile a curated built-in shader (or legacy alias) for a specific target OS tag (`"macos"` or `"windows"`).
pub fn compile_library_shader_for_os(
    id: &str,
    os_tag: &str,
    speed: f32,
) -> Result<ShaderPayload, ShaderError> {
    let idx =
        shader_catalog::find_spec_index(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    let meta = &shader_catalog::SHADER_SPECS[idx].meta;
    let wgsl = shader_pack::assembled_wgsl_by_index(idx);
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

fn block_can_exit_enclosing_loop(block: &naga::Block, allow_break: bool) -> bool {
    block.iter().any(|stmt| match stmt {
        Statement::Break => allow_break,
        Statement::Return { .. } | Statement::Kill => true,
        Statement::Block(inner) => block_can_exit_enclosing_loop(inner, allow_break),
        Statement::If { accept, reject, .. } => {
            block_can_exit_enclosing_loop(accept, allow_break)
                || block_can_exit_enclosing_loop(reject, allow_break)
        }
        Statement::Switch { cases, .. } => {
            // `break` inside a switch exits the switch, not the enclosing loop.
            cases
                .iter()
                .any(|c| block_can_exit_enclosing_loop(&c.body, false))
        }
        Statement::Loop {
            body, continuing, ..
        } => {
            // `break` inside a nested loop exits only the nested loop; `return`/`kill` exits all.
            block_can_exit_enclosing_loop(body, false)
                || block_can_exit_enclosing_loop(continuing, false)
        }
        _ => false,
    })
}

fn block_has_exitless_loop(block: &naga::Block) -> bool {
    block.iter().any(|stmt| match stmt {
        Statement::Block(inner) => block_has_exitless_loop(inner),
        Statement::If { accept, reject, .. } => {
            block_has_exitless_loop(accept) || block_has_exitless_loop(reject)
        }
        Statement::Switch { cases, .. } => cases.iter().any(|c| block_has_exitless_loop(&c.body)),
        Statement::Loop {
            body,
            continuing,
            break_if,
        } => {
            let has_exit = break_if.is_some()
                || block_can_exit_enclosing_loop(body, true)
                || block_can_exit_enclosing_loop(continuing, true);
            !has_exit || block_has_exitless_loop(body) || block_has_exitless_loop(continuing)
        }
        _ => false,
    })
}

/// Validate entry points, uniform resource ABI, and loop exits for untrusted custom shaders.
fn validate_custom_shader_module(wgsl: &str) -> Result<(), ShaderError> {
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
            "shader must define vertex `shader_vs` and fragment `shader_fs` entry points"
                .to_owned(),
        ));
    }

    let mut layouter = Layouter::default();
    layouter
        .update(module.to_ctx())
        .map_err(|err| ShaderError::Validation(format!("layout error: {err}")))?;

    for (_, gv) in module.global_variables.iter() {
        match gv.space {
            AddressSpace::Private => {}
            AddressSpace::Uniform => {
                let Some(ResourceBinding { group: 0, binding }) = gv.binding else {
                    return Err(ShaderError::Validation(
                        "custom shader uniforms must bind only to @group(0) @binding(0) or @binding(1)"
                            .to_owned(),
                    ));
                };
                let max_bytes = match binding {
                    0 => SHADER_FRAME_BYTES as u32,
                    1 => SHADER_PARAMS_BYTES as u32,
                    _ => {
                        return Err(ShaderError::Validation(format!(
                            "custom shader uniform @group(0) @binding({binding}) is not supported"
                        )));
                    }
                };
                let size = layouter[gv.ty].size;
                if size > max_bytes {
                    return Err(ShaderError::Validation(format!(
                        "custom shader uniform @binding({binding}) size {size} exceeds {max_bytes}-byte host ABI"
                    )));
                }
            }
            other => {
                return Err(ShaderError::Validation(format!(
                    "custom shader global address space {other:?} is not allowed"
                )));
            }
        }
    }

    for (_, func) in module.functions.iter() {
        if block_has_exitless_loop(&func.body) {
            return Err(ShaderError::Validation(
                "custom shader contains an unbounded loop with no break/return exit".to_owned(),
            ));
        }
    }
    for ep in &module.entry_points {
        if block_has_exitless_loop(&ep.function.body) {
            return Err(ShaderError::Validation(
                "custom shader contains an unbounded loop with no break/return exit".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Compile a user-supplied custom WGSL shader to both MSL and HLSL SM 5.0.
pub fn compile_custom_shader(
    id: &str,
    wgsl: &str,
    speed: f32,
) -> Result<ShaderPayload, ShaderError> {
    validate_custom_shader_module(wgsl)?;
    let msl = compile_custom_wgsl_to_msl(wgsl)?;
    let hlsl = compile_custom_wgsl_to_hlsl(wgsl)?;
    let clean_id = if id.trim().is_empty() {
        "custom"
    } else {
        id.trim()
    };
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
    validate_custom_shader_module(wgsl)?;
    let (msl, hlsl) = if is_windows_tag(os_tag) {
        (String::new(), compile_custom_wgsl_to_hlsl(wgsl)?)
    } else {
        (compile_custom_wgsl_to_msl(wgsl)?, String::new())
    };
    let clean_id = if id.trim().is_empty() {
        "custom"
    } else {
        id.trim()
    };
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

/// Deterministic pure-Rust RGBA8 CPU renderer for `--cpu` fallback and thumbnail previews.
pub fn render_shader_cpu(
    id: &str,
    width: u32,
    height: u32,
    time_sec: f32,
) -> Result<Vec<u8>, ShaderError> {
    let idx =
        shader_catalog::find_spec_index(id).ok_or_else(|| ShaderError::NotFound(id.to_owned()))?;
    if width == 0 || height == 0 {
        return Err(ShaderError::InvalidArg("dimensions must be > 0".to_owned()));
    }
    let pixels = (width as u64)
        .checked_mul(height as u64)
        .ok_or_else(|| ShaderError::InvalidArg("dimensions overflow".to_owned()))?;
    if pixels > 16_777_216 {
        return Err(ShaderError::InvalidArg(
            "render target exceeds 16M pixel CPU cap".to_owned(),
        ));
    }

    let spec = &shader_catalog::SHADER_SPECS[idx];
    let t = if time_sec.is_finite() { time_sec } else { 0.0 };
    let aspect = width as f32 / height as f32;
    let mut out = vec![0u8; (pixels as usize) * 4];
    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let rgb = shader_cpu::sample_cpu_spec(spec, u, v, aspect, t);
            let px_idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
            out[px_idx] = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[px_idx + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[px_idx + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[px_idx + 3] = 255;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_library_has_95_unique_shaders_across_10_schools() {
        let metas = builtin_shader_metas();
        let ids = library_ids();
        assert_eq!(metas.len(), 95);
        assert_eq!(ids.len(), 95);
        let uniq: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(uniq.len(), 95);
        for (meta, id) in metas.iter().zip(ids.iter()) {
            assert_eq!(meta.id, *id);
            assert!(builtin_wgsl_source(id).is_some(), "missing WGSL for {id}");
        }
        let mut total_by_school = 0usize;
        for school in builtin_shader_schools() {
            let expected = match school {
                ShaderSchool::SilkFabric => 7,
                ShaderSchool::LightMonoliths | ShaderSchool::MinimalistOrganic => 9,
                _ => 10,
            };
            let count = shaders_in_school(*school).len();
            assert_eq!(
                count,
                expected,
                "school {} must have exactly {expected} shaders",
                school.name()
            );
            total_by_school += count;
        }
        assert_eq!(total_by_school, 95);
    }

    #[test]
    fn all_builtin_shaders_compile_to_msl_and_hlsl_with_exact_abi() {
        for id in library_ids() {
            let payload = compile_library_shader(id, 1.25)
                .unwrap_or_else(|e| panic!("failed compiling {id}: {e}"));
            assert_eq!(payload.id, *id);
            assert_eq!(payload.params_bytes.len(), SHADER_PARAMS_BYTES);

            assert!(
                payload.msl.contains("shader_vs"),
                "{id} MSL missing shader_vs"
            );
            assert!(
                payload.msl.contains("shader_fs"),
                "{id} MSL missing shader_fs"
            );
            assert!(
                payload.msl.contains("buffer(0)"),
                "{id} MSL missing buffer(0)"
            );
            assert!(
                payload.msl.contains("buffer(1)"),
                "{id} MSL missing buffer(1)"
            );

            assert!(
                payload.hlsl.starts_with(HLSL_FRAME_GUARD_COMMENT),
                "{id} HLSL missing cbuffer Frame guard comment"
            );
            assert!(
                payload.hlsl.contains("cbuffer Frame"),
                "{id} HLSL missing cbuffer Frame marker"
            );
            assert!(
                payload.hlsl.contains("shader_vs"),
                "{id} HLSL missing shader_vs"
            );
            assert!(
                payload.hlsl.contains("shader_fs"),
                "{id} HLSL missing shader_fs"
            );
            assert!(
                payload.hlsl.contains("register(b0)"),
                "{id} HLSL missing register(b0)"
            );
            assert!(
                payload.hlsl.contains("register(b1)"),
                "{id} HLSL missing register(b1)"
            );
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
    fn untrusted_wgsl_prefilter_rejects_recursion_bombs_and_size_limit() {
        for op in ["!", "~", "("] {
            let source = format!(
                "@fragment fn shader_fs() -> @location(0) vec4<f32> {{ return vec4<f32>({}true); }}",
                op.repeat(20_000)
            );
            assert!(matches!(
                parse_and_validate_wgsl(&source),
                Err(ShaderError::InvalidArg(_))
            ));
        }
        let oversized = format!("// {}", "x".repeat(SHADER_MAX_SOURCE_BYTES));
        assert!(matches!(
            parse_and_validate_wgsl(&oversized),
            Err(ShaderError::InvalidArg(_))
        ));
        // Template `<`/`>` nesting bomb must be rejected before naga parsing.
        let template_bomb = format!(
            "alias T = {}f32{};",
            "array<".repeat(80),
            ", 1>".repeat(80)
        );
        assert!(matches!(
            parse_and_validate_wgsl(&template_bomb),
            Err(ShaderError::InvalidArg(_))
        ));
        // Deep `else if` chain bomb in one function must be rejected.
        let mut else_if_bomb = String::from(
            "@fragment fn shader_fs() -> @location(0) vec4<f32> { if (false) { return vec4<f32>(0.0); }",
        );
        for _ in 0..150 {
            else_if_bomb.push_str(" else if (false) { return vec4<f32>(0.0); }");
        }
        else_if_bomb.push_str(" return vec4<f32>(1.0); }");
        assert!(matches!(
            parse_and_validate_wgsl(&else_if_bomb),
            Err(ShaderError::InvalidArg(_))
        ));
    }

    #[test]
    fn custom_shader_rejects_bad_abi_storage_and_exitless_loops() {
        let storage_shader = r#"
@group(0) @binding(0) var<storage, read> evil: array<f32>;
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs() -> @location(0) vec4<f32> {
    return vec4<f32>(evil[0], 0.0, 0.0, 1.0);
}
"#;
        assert!(matches!(
            compile_custom_shader("evil_storage", storage_shader, 1.0),
            Err(ShaderError::Validation(_))
        ));

        let oversized_params = r#"
struct BigParams { a: vec4<f32>, b: vec4<f32> };
@group(0) @binding(1) var<uniform> params: BigParams;
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs() -> @location(0) vec4<f32> {
    return params.a + params.b;
}
"#;
        assert!(matches!(
            compile_custom_shader("big_params", oversized_params, 1.0),
            Err(ShaderError::Validation(_))
        ));

        let extra_binding = r#"
struct Params { v: vec4<f32> };
@group(1) @binding(0) var<uniform> p: Params;
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs() -> @location(0) vec4<f32> {
    return p.v;
}
"#;
        assert!(matches!(
            compile_custom_shader("extra_group", extra_binding, 1.0),
            Err(ShaderError::Validation(_))
        ));

        let infinite_loop = r#"
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs() -> @location(0) vec4<f32> {
    var x: f32 = 0.0;
    loop {
        x = x + 1.0;
    }
    return vec4<f32>(x, 0.0, 0.0, 1.0);
}
"#;
        assert!(matches!(
            compile_custom_shader("inf_loop", infinite_loop, 1.0),
            Err(ShaderError::Validation(_))
        ));
    }

    #[test]
    fn custom_shader_restricts_dynamic_array_indexing_in_msl_and_hlsl() {
        let wgsl = r#"
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var arr = array<f32, 4>(0.1, 0.3, 0.6, 0.9);
    let idx = u32(max(pos.x, 0.0));
    return vec4<f32>(arr[idx], 0.0, 0.0, 1.0);
}
"#;
        let payload = compile_custom_shader("indexed", wgsl, 1.0).unwrap();
        assert!(
            payload.msl.contains("metal::min(") || payload.msl.contains("min("),
            "custom MSL must clamp dynamic array indexing:\n{}",
            payload.msl
        );
        assert!(
            payload.hlsl.contains("min("),
            "custom HLSL must enable restrict_indexing clamping:\n{}",
            payload.hlsl
        );
    }

    #[test]
    fn cpu_renderer_handles_6h_time_extreme_t_and_portrait_ultrawide_aspects() {
        for id in ["aurora", "limestone_silk", "blueprint_flow", "zen_ink", "monolith_shaft"] {
            let t6h_a = render_shader_cpu(id, 32, 18, 21600.0).unwrap();
            let t6h_b = render_shader_cpu(id, 32, 18, 21602.5).unwrap();
            assert_ne!(t6h_a, t6h_b, "{id} CPU render stalled at 6h");

            // Wrapped 6h time matches GPU `rs_t(21600.0) = 1120.0`.
            let t_mod = render_shader_cpu(id, 32, 18, 1120.0).unwrap();
            assert_eq!(t6h_a, t_mod, "{id} CPU time wrap must match 4096s period");

            // Extreme finite time must not overflow to NaN/black.
            let huge = render_shader_cpu(id, 16, 16, 1e35).unwrap();
            assert!(huge.as_chunks::<4>().0.iter().all(|px| px[3] == 255));

            // Portrait (9:16) and ultrawide (21:9) aspects render cleanly and non-flat.
            for (w, h) in [(18, 32), (43, 18)] {
                let buf = render_shader_cpu(id, w, h, 2.5).unwrap();
                let first = &buf[0..4];
                assert!(
                    buf.as_chunks::<4>().0.iter().any(|px| {
                        px[0].abs_diff(first[0]) > 4
                            || px[1].abs_diff(first[1]) > 4
                            || px[2].abs_diff(first[2]) > 4
                    }),
                    "{id} CPU render flat at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn custom_msl_uses_force_loop_bounding() {
        let wgsl = r#"
@vertex fn shader_vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
@fragment fn shader_fs() -> @location(0) vec4<f32> {
    var i: u32 = 0u;
    loop {
        i = i + 1u;
        if (i == 0u) { break; }
    }
    return vec4<f32>(f32(i), 0.0, 0.0, 1.0);
}
"#;
        let bindings = default_shader_msl_bindings();
        let unbounded =
            compile_wgsl_to_msl_with_map(wgsl, &["shader_vs", "shader_fs"], &bindings).unwrap();
        let bounded_os = compile_custom_shader_for_os("bounded", wgsl, "macos", 1.0)
            .unwrap()
            .msl;
        let bounded_both = compile_custom_shader("bounded", wgsl, 1.0).unwrap().msl;
        assert_eq!(bounded_os, bounded_both);
        assert_ne!(bounded_os, unbounded, "custom MSL must enable loop bounding");
        assert!(
            bounded_os.contains("LOOP_IS_BOUNDED"),
            "custom MSL must inject naga LOOP_IS_BOUNDED guard:\n{bounded_os}"
        );
        assert!(
            !unbounded.contains("LOOP_IS_BOUNDED"),
            "unbounded helper must not inject LOOP_IS_BOUNDED"
        );
        let builtin = compile_library_shader_for_os("aurora", "macos", 1.0)
            .unwrap()
            .msl;
        assert!(
            !builtin.contains("LOOP_IS_BOUNDED"),
            "built-in library shaders must keep force_loop_bounding disabled"
        );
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
    fn cpu_renderer_produces_deterministic_rgba_for_all_builtin_shaders() {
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
    fn builtin_wgsl_source_trims_ignores_case_and_resolves_legacy_aliases() {
        assert!(builtin_wgsl_source("  AURORA ").is_some());
        assert!(builtin_wgsl_source("Zen_Ink").is_some());
        assert_eq!(
            resolve_shader_id("celadon_dew_ripples"),
            Some("celadon_dew")
        );
        assert!(builtin_wgsl_source("celadon_dew_ripples").is_some());
        assert_eq!(
            resolve_shader_id("warm_linen_folds"),
            Some("limestone_silk")
        );
        assert_eq!(resolve_shader_id("travertine_silk"), Some("limestone_silk"));
        assert_eq!(
            resolve_shader_id("parchment_pleats"),
            Some("alabaster_drape")
        );
        assert_eq!(
            resolve_shader_id("bauhaus_oculus"),
            Some("turrell_skyspace")
        );
        assert_eq!(
            resolve_shader_id("kyoto_stone_ripples"),
            Some("zen_sand_garden")
        );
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
        let only_fs =
            "@fragment fn shader_fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }";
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
    fn cpu_renderer_produces_non_flat_artwork_for_all_builtin_shaders() {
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
    fn all_builtin_wgsl_sources_contain_shade_and_uniform_abi() {
        for id in library_ids() {
            let src = builtin_wgsl_source(id).unwrap();
            assert!(
                src.contains("fn shade(uv: vec2<f32>,") && src.contains("-> vec3<f32>"),
                "{id} missing shade()"
            );
            assert!(
                src.contains("@group(0) @binding(0) var<uniform> frame: Frame;"),
                "{id} missing frame binding"
            );
            assert!(
                src.contains("@group(0) @binding(1) var<uniform> params: Params;"),
                "{id} missing params binding"
            );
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
            .args([
                "-sdk",
                "macosx",
                "metal",
                "-x",
                "metal",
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
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(payload.msl.as_bytes())
            .unwrap();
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
    fn metal_compiler_accepts_all_builtin_shaders_msl() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        for id in library_ids() {
            let payload = compile_library_shader(id, 1.0).unwrap();
            let mut child = Command::new("xcrun")
                .args([
                    "-sdk",
                    "macosx",
                    "metal",
                    "-x",
                    "metal",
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
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(payload.msl.as_bytes())
                .unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{id} MSL failed metal compile:\n{}\n",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
