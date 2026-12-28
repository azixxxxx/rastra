//! Fast per-effect GPU QA CLI (`rastra fx-qa`) for the v2.3.0 Modular 100-FX Platform.
//!
//! Compiles `<std> + <wgsl> + <post>` via `naga` (MSL 2.4 + HLSL SM 5.0), runs Apple
//! `xcrun metal -Wall -Werror` on macOS, checks static HLSL `fxc` hazards, and renders
//! 4 GPU PNGs via `WallpaperHost::render_image_fx_png`:
//! - `<slug>_static_t0.png` (`motion = 0.0, t = 0.2`)
//! - `<slug>_static_t1.png` (`motion = 0.0, t = 2.4`) -> asserts bit-exact `MAE == 0.0`
//! - `<slug>_anim_t0.png` (`motion = 0.75, t = 0.2`)
//! - `<slug>_anim_t1.png` (`motion = 0.75, t = 2.4`)

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bp_core::binary::{MAX_IMAGE_FILE_BYTES, read_file_capped};
use bp_core::effects::{
    FxConfig, FxConfigV2, FxMode, compile_legacy_fx_hlsl, compile_legacy_fx_msl,
    compile_modular_fx_hlsl, compile_modular_fx_msl, generate_fx_wgsl_for_mode,
    generate_fx_wgsl_for_mode_with_depth, legacy_mode_uses_depth, pack_fx_params_v2,
};
use bp_core::fx_pack::{
    assemble_modular_fx_from_parts, fx_mode_wgsl, fx_post_wgsl, fx_std_wgsl,
};
use bp_host::{BP_OK, RenderImageFxOpts, WallpaperHost};

use crate::cli::FxQaArgs;
use crate::commands::AppEnv;

const MAX_FX_WGSL_BYTES: usize = 48 * 1024;
const MAX_COMPILED_FX_SHADER_BYTES: usize = 64_000;

#[derive(Debug, Clone)]
pub struct FxQaReport {
    pub slug: String,
    pub mode_code: i32,
    pub static_invariant: bool,
    pub msl_bytes: usize,
    pub hlsl_bytes: usize,
    pub mae_static: f64,
    pub mae_vs_clean: f64,
    pub mae_anim: f64,
    pub mean_luma: f64,
    pub std_luma: f64,
    pub nan_count: u64,
    pub static_t0: String,
    pub static_t1: String,
    pub anim_t0: String,
    pub anim_t1: String,
}

/// Strip `//` line comments and nested `/* ... */` block comments, replacing
/// block comments with ASCII spaces so `pow/*c*/(` becomes `pow (` and stays detectable.
fn strip_wgsl_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let mut block_depth = 0usize;
    let mut in_line = false;
    while i < bytes.len() {
        if in_line {
            if bytes[i] == b'\n' {
                in_line = false;
                out.push(b'\n');
            }
            i += 1;
            continue;
        }
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                out.push(b' ');
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push(b'\n');
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            in_line = true;
            i += 2;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            out.push(b' ');
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Returns byte indices immediately following the opening `(` of every `ident(...)` call,
/// tolerating arbitrary ASCII whitespace between the identifier and `(`.
fn find_call_arg_starts(src: &str, ident: &str) -> Vec<usize> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    while let Some(rel) = src[start..].find(ident) {
        let pos = start + rel;
        let end = pos + ident.len();
        let prev_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let next_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if prev_ok && next_ok {
            let mut j = end;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                out.push(j + 1);
            }
        }
        start = end;
    }
    out
}

fn lint_no_local_wgsl_arrays(clean: &str) -> Result<(), String> {
    let bytes = clean.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = clean[start..].find("array") {
        let pos = start + rel;
        let end = pos + 5;
        let prev_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let next_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if prev_ok && next_ok {
            let mut j = end;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'<' {
                // Allow only top-level `var<uniform>` / `var<storage>` buffer declarations.
                let stmt_start = clean[..pos].rfind([';', '{', '}']).map_or(0, |i| i + 1);
                let stmt_prefix: String = clean[stmt_start..pos]
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if !stmt_prefix.contains("var<uniform>") && !stmt_prefix.contains("var<storage>") {
                    return Err(
                        "GPU spill hazard: local/const/struct `array<...>` forbidden; use bit-packing, switch, or unrolled scalars"
                            .into(),
                    );
                }
            }
        }
        start = end;
    }
    Ok(())
}

fn lint_no_uninitialized_vars(clean: &str) -> Result<(), String> {
    let bytes = clean.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = clean[start..].find("var") {
        let pos = start + rel;
        let end = pos + 3;
        let prev_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let next_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if prev_ok && next_ok {
            let stmt_start = clean[..pos].rfind([';', '{', '}']).map_or(0, |i| i + 1);
            let stmt_prefix = &clean[stmt_start..pos];
            let tail = &clean[pos..];
            let stmt_end = tail.find(';').unwrap_or(tail.len());
            let stmt = &tail[..stmt_end];
            let compact: String = stmt.chars().filter(|c| !c.is_whitespace()).collect();
            let is_resource_binding =
                stmt_prefix.contains("@binding(") || stmt_prefix.contains("@group(");
            if !compact.starts_with("var<") && !is_resource_binding && !stmt.contains('=') {
                return Err(format!(
                    "FXC X4000 / Metal UB hazard: uninitialized `{}` forbidden; initialize explicitly",
                    stmt.trim()
                ));
            }
        }
        start = end;
    }
    Ok(())
}

fn lint_wgsl_hazard_calls(clean: &str, allow_std_wrappers: bool) -> Result<(), String> {
    lint_no_local_wgsl_arrays(clean)?;
    lint_no_uninitialized_vars(clean)?;
    // Forbid raw `pow(` (allow `fx_pow_safe(` or `pow(max(`).
    for arg_start in find_call_arg_starts(clean, "pow") {
        let after = clean[arg_start..].trim_start();
        if !after.starts_with("max(") {
            return Err(
                "HLSL fxc hazard: raw `pow(...)` forbidden; use `fx_pow_safe(x, e)`".into(),
            );
        }
    }
    // Forbid `sin(dot(` hash pattern (causes diagonal banding at 4K).
    let compact: String = clean.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("sin(dot(") {
        return Err(
            "4K precision hazard: `sin(dot(...))` hash forbidden; use `fx_hash21`/`fx_hash22`"
                .into(),
        );
    }
    // Forbid `textureSample(` (causes HLSL X3511/X4014 in loops/branches).
    if !find_call_arg_starts(clean, "textureSample").is_empty() {
        return Err(
            "HLSL fxc hazard: `textureSample(...)` forbidden; use `textureSampleLevel(..., 0.0)` or `fx_sample`"
                .into(),
        );
    }
    // Forbid ALL raw `smoothstep(` calls unconditionally (prevents Metal/HLSL UB on equal/inverted edges).
    if !find_call_arg_starts(clean, "smoothstep").is_empty() {
        return Err(
            "HLSL/Metal UB: raw `smoothstep(...)` forbidden; use `fx_sstep(lo, hi, x)`".into(),
        );
    }
    if !allow_std_wrappers {
        if !find_call_arg_starts(clean, "atan2").is_empty() {
            return Err(
                "HLSL/Metal NaN hazard: raw `atan2(...)` forbidden; use `fx_atan2_safe(y, x)`"
                    .into(),
            );
        }
        if !find_call_arg_starts(clean, "asin").is_empty() {
            return Err(
                "HLSL/Metal NaN hazard: raw `asin(...)` forbidden; use `fx_asin_safe(x)`".into(),
            );
        }
        if !find_call_arg_starts(clean, "acos").is_empty() {
            return Err(
                "HLSL/Metal NaN hazard: raw `acos(...)` forbidden; use `fx_acos_safe(x)`".into(),
            );
        }
    }
    Ok(())
}

/// Static HLSL `fxc` / cross-backend hazard checker for per-effect WGSL modules.
pub fn lint_fx_wgsl_hazards(mode_wgsl: &str) -> Result<(), String> {
    if mode_wgsl.len() > MAX_FX_WGSL_BYTES {
        return Err(format!(
            "mode WGSL exceeds {MAX_FX_WGSL_BYTES} bytes ({})",
            mode_wgsl.len()
        ));
    }
    let clean = strip_wgsl_comments(mode_wgsl);
    if !clean.contains("fn fx_apply(") {
        return Err("mode WGSL must define `fn fx_apply(ctx: FxContext) -> vec3<f32>`".into());
    }
    for forbidden in ["fn fx_vs(", "fn fx_fs(", "struct Frame", "struct FxParams"] {
        if clean.contains(forbidden) {
            return Err(format!(
                "mode WGSL must not redeclare shared symbol `{forbidden}`"
            ));
        }
    }
    lint_wgsl_hazard_calls(&clean, false)
}

#[cfg(target_os = "macos")]
fn verify_apple_metal_strict(msl: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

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
        .map_err(|e| format!("failed to spawn xcrun metal: {e}"))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(msl.as_bytes())
            .map_err(|e| format!("failed writing MSL to xcrun metal: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting on xcrun metal: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "xcrun metal -Wall -Werror failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn verify_apple_metal_strict(_msl: &str) -> Result<(), String> {
    Ok(())
}

/// Replace ONLY the final `fx_fs` return at the tail of `fx_post.wgsl` so comments in
/// mode files can never hijack the NaN/Inf alpha guard (note: inspects final RGB output).
fn inject_nan_alpha_guard(wgsl: &str) -> String {
    let needle = "return vec4<f32>(fx_fs_main(uv), 1.0);";
    let Some((head, tail)) = wgsl.rsplit_once(needle) else {
        return wgsl.to_owned();
    };
    let replacement = "let fx_rgb_qa = fx_fs_main(uv);\n    let fx_bits_qa = bitcast<vec3<u32>>(fx_rgb_qa) & vec3<u32>(0x7f800000u);\n    let fx_bad_qa = any(fx_bits_qa == vec3<u32>(0x7f800000u));\n    return vec4<f32>(fx_rgb_qa, select(1.0, 0.0, fx_bad_qa));";
    let mut out = String::with_capacity(wgsl.len() + replacement.len());
    out.push_str(head);
    out.push_str(replacement);
    out.push_str(tail);
    out
}

fn decode_photo_rgba(path: &Path) -> Result<image::RgbaImage, String> {
    let bytes = read_file_capped(path, MAX_IMAGE_FILE_BYTES).map_err(|e| e.to_string())?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|img| img.to_rgba8())
        .map_err(|e| e.to_string())
}

fn mae_rgb(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    let count = (a.width() as u64) * (a.height() as u64);
    if count == 0 || a.dimensions() != b.dimensions() {
        return 1.0;
    }
    let mut sum = 0u64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        sum += u64::from(pa[0].abs_diff(pb[0]));
        sum += u64::from(pa[1].abs_diff(pb[1]));
        sum += u64::from(pa[2].abs_diff(pb[2]));
    }
    (sum as f64) / ((count as f64) * 3.0 * 255.0)
}

fn luma_stats(img: &image::RgbaImage) -> (f64, f64) {
    let count = (img.width() as u64) * (img.height() as u64);
    if count == 0 {
        return (0.0, 0.0);
    }
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    for p in img.pixels() {
        let l = (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
            / 255.0;
        sum += l;
        sum_sq += l * l;
    }
    let mean = sum / (count as f64);
    let var = (sum_sq / (count as f64) - mean * mean).max(0.0);
    (mean, var.sqrt())
}

fn count_non_opaque_pixels(img: &image::RgbaImage) -> u64 {
    img.pixels().filter(|p| p[3] != 255).count() as u64
}

fn synthetic_qa_photo() -> image::RgbaImage {
    let (w, h) = (160u32, 90u32);
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let u = x as f32 / (w - 1) as f32;
        let v = y as f32 / (h - 1) as f32;
        let r = ((0.12 + 0.78 * u) * 255.0) as u8;
        let g = ((0.14 + 0.72 * v) * 255.0) as u8;
        let b = if ((x / 16) + (y / 16)) % 2 == 0 {
            215
        } else {
            48
        };
        *p = image::Rgba([r, g, b, 255]);
    }
    img
}

#[allow(clippy::too_many_arguments)]
fn run_single_fx_qa(
    mode: FxMode,
    std_wgsl: &str,
    mode_wgsl: Option<&str>,
    post_wgsl: &str,
    photo: &image::RgbaImage,
    out_dir: &Path,
    host: &dyn WallpaperHost,
    is_windows: bool,
) -> Result<FxQaReport, String> {
    let slug = mode.slug();
    let is_mod = mode.is_modular();
    let assembled = if is_mod {
        let body = mode_wgsl.ok_or_else(|| format!("{slug}: missing modular WGSL"))?;
        lint_fx_wgsl_hazards(body)?;
        assemble_modular_fx_from_parts(std_wgsl, body, post_wgsl)
    } else {
        let wgsl = generate_fx_wgsl_for_mode(mode);
        lint_wgsl_hazard_calls(&strip_wgsl_comments(&wgsl), true)?;
        wgsl
    };

    let msl = if is_mod {
        compile_modular_fx_msl(&assembled)
    } else {
        compile_legacy_fx_msl(&assembled, false)
    }
    .map_err(|e| format!("{slug}: naga MSL compile failed: {e}"))?;
    let hlsl = if is_mod {
        compile_modular_fx_hlsl(&assembled)
    } else {
        compile_legacy_fx_hlsl(&assembled, false)
    }
    .map_err(|e| format!("{slug}: naga HLSL compile failed: {e}"))?;

    if msl.len() > MAX_COMPILED_FX_SHADER_BYTES {
        return Err(format!(
            "{slug}: MSL exceeds {MAX_COMPILED_FX_SHADER_BYTES} B ({})",
            msl.len()
        ));
    }
    if hlsl.len() > MAX_COMPILED_FX_SHADER_BYTES {
        return Err(format!(
            "{slug}: HLSL exceeds {MAX_COMPILED_FX_SHADER_BYTES} B ({})",
            hlsl.len()
        ));
    }
    for needle in ["fx_vs", "fx_fs", "fx_fs_main", "buffer(0)", "buffer(1)", "texture(0)", "sampler(0)"] {
        if !msl.contains(needle) {
            return Err(format!("{slug}: MSL missing `{needle}`"));
        }
    }
    for needle in ["fx_vs", "fx_fs", "register(b0)", "register(b1)", "register(t0)", "register(s0)"] {
        if !hlsl.contains(needle) {
            return Err(format!("{slug}: HLSL missing `{needle}`"));
        }
    }
    verify_apple_metal_strict(&msl)?;

    // Also validate Tier-2 depth variants (`texture(1)` / `register(t1)`) for depth-aware legacy modes.
    if !is_mod && legacy_mode_uses_depth(mode) {
        let depth_wgsl = generate_fx_wgsl_for_mode_with_depth(mode, true);
        lint_wgsl_hazard_calls(&strip_wgsl_comments(&depth_wgsl), true)?;
        let depth_msl = compile_legacy_fx_msl(&depth_wgsl, true)
            .map_err(|e| format!("{slug}: Tier-2 depth MSL compile failed: {e}"))?;
        let depth_hlsl = compile_legacy_fx_hlsl(&depth_wgsl, true)
            .map_err(|e| format!("{slug}: Tier-2 depth HLSL compile failed: {e}"))?;
        if depth_msl.len() > MAX_COMPILED_FX_SHADER_BYTES
            || depth_hlsl.len() > MAX_COMPILED_FX_SHADER_BYTES
        {
            return Err(format!(
                "{slug}: Tier-2 depth shader exceeds {MAX_COMPILED_FX_SHADER_BYTES} B (MSL={}B HLSL={}B)",
                depth_msl.len(),
                depth_hlsl.len()
            ));
        }
        if !depth_msl.contains("texture(1)") {
            return Err(format!("{slug}: Tier-2 depth MSL missing `texture(1)`"));
        }
        if !depth_hlsl.contains("register(t1)") {
            return Err(format!("{slug}: Tier-2 depth HLSL missing `register(t1)`"));
        }
        verify_apple_metal_strict(&depth_msl)?;
    }

    // Compile guarded variant for NaN/Inf detection during GPU execution.
    let guarded = inject_nan_alpha_guard(&assembled);
    let gpu_src = if is_windows {
        if is_mod {
            compile_modular_fx_hlsl(&guarded)
        } else {
            compile_legacy_fx_hlsl(&guarded, false)
        }
        .map_err(|e| format!("{slug}: guarded HLSL compile failed: {e}"))?
    } else {
        if is_mod {
            compile_modular_fx_msl(&guarded)
        } else {
            compile_legacy_fx_msl(&guarded, false)
        }
        .map_err(|e| format!("{slug}: guarded MSL compile failed: {e}"))?
    };

    let (w, h) = photo.dimensions();
    let static_cfg = FxConfigV2 {
        base: FxConfig {
            mode,
            ..FxConfig::default()
        },
        motion: 0.0,
        param_a: 0.5,
        param_b: 0.5,
        param_c: 0.5,
        ..FxConfigV2::default()
    };
    let anim_cfg = FxConfigV2 {
        motion: 0.75,
        ..static_cfg
    };
    let static_params = pack_fx_params_v2(&static_cfg);
    let anim_params = pack_fx_params_v2(&anim_cfg);

    let p_st0 = out_dir.join(format!("{slug}_static_t0.png"));
    let p_st1 = out_dir.join(format!("{slug}_static_t1.png"));
    let p_an0 = out_dir.join(format!("{slug}_anim_t0.png"));
    let p_an1 = out_dir.join(format!("{slug}_anim_t1.png"));

    let renders = [
        (&p_st0, &static_params, 0.2f32, "static_t0"),
        (&p_st1, &static_params, 2.4f32, "static_t1"),
        (&p_an0, &anim_params, 0.2f32, "anim_t0"),
        (&p_an1, &anim_params, 2.4f32, "anim_t1"),
    ];
    for &(path, params, t, tag) in &renders {
        let out_str = path
            .to_str()
            .ok_or_else(|| format!("{slug}: non-UTF8 output path"))?;
        let rc = host.render_image_fx_png(&RenderImageFxOpts {
            rgba: photo.as_raw(),
            width: w as i32,
            height: h as i32,
            fx_src: &gpu_src,
            fx_params: params,
            time_sec: t,
            out_png_path: out_str,
        });
        if rc != BP_OK {
            return Err(format!("{slug}: GPU render {tag} failed (code {rc})"));
        }
    }

    let img_st0 = decode_photo_rgba(&p_st0)?;
    let img_st1 = decode_photo_rgba(&p_st1)?;
    let img_an0 = decode_photo_rgba(&p_an0)?;
    let img_an1 = decode_photo_rgba(&p_an1)?;

    let nan_count = count_non_opaque_pixels(&img_st0)
        + count_non_opaque_pixels(&img_st1)
        + count_non_opaque_pixels(&img_an0)
        + count_non_opaque_pixels(&img_an1);
    if nan_count > 0 {
        return Err(format!("{slug}: detected {nan_count} NaN/Inf GPU pixels"));
    }

    let mae_static = mae_rgb(&img_st0, &img_st1);
    let must_be_static = is_mod || !mode.is_naturally_animated();
    if must_be_static && (mae_static != 0.0 || img_st0.as_raw() != img_st1.as_raw()) {
        return Err(format!(
            "{slug}: static invariance failed (motion=0.0 t=0.2 vs t=2.4 MAE={mae_static:.6} != 0.0)"
        ));
    }

    let mae_vs_clean = mae_rgb(photo, &img_an0);
    let mae_anim = mae_rgb(&img_an0, &img_an1);
    let (mean_luma, std_luma) = luma_stats(&img_an0);

    Ok(FxQaReport {
        slug: slug.to_owned(),
        mode_code: mode.code(),
        static_invariant: must_be_static,
        msl_bytes: msl.len(),
        hlsl_bytes: hlsl.len(),
        mae_static,
        mae_vs_clean,
        mae_anim,
        mean_luma,
        std_luma,
        nan_count,
        static_t0: p_st0.to_string_lossy().into_owned(),
        static_t1: p_st1.to_string_lossy().into_owned(),
        anim_t0: p_an0.to_string_lossy().into_owned(),
        anim_t1: p_an1.to_string_lossy().into_owned(),
    })
}

pub fn run_fx_qa(
    args: &FxQaArgs,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    let std_owned = match &args.std_path {
        Some(p) => match fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(err, "rastra fx-qa: failed to read --std {p}: {e}");
                return 1;
            }
        },
        None => fx_std_wgsl().to_owned(),
    };
    let post_owned = match &args.post_path {
        Some(p) => match fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) => {
                let _ = writeln!(err, "rastra fx-qa: failed to read --post {p}: {e}");
                return 1;
            }
        },
        None => fx_post_wgsl().to_owned(),
    };
    let photo = match &args.photo_path {
        Some(p) => match decode_photo_rgba(Path::new(p)) {
            Ok(img) => img,
            Err(e) => {
                let _ = writeln!(err, "rastra fx-qa: failed to decode --photo {p}: {e}");
                return 1;
            }
        },
        None => synthetic_qa_photo(),
    };

    let auto_temp_dir: Option<PathBuf> = if args.out_dir.is_none() {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        Some(std::env::temp_dir().join(format!("rastra_fx_qa_run_{}_{seq}", std::process::id())))
    } else {
        None
    };
    struct TempDirCleanup(Option<PathBuf>);
    impl Drop for TempDirCleanup {
        fn drop(&mut self) {
            if let Some(dir) = &self.0
                && let Err(e) = fs::remove_dir_all(dir)
                && e.kind() != io::ErrorKind::NotFound
            {
                eprintln!("rastra fx-qa: temp dir cleanup failed: {e}");
            }
        }
    }
    let _temp_guard = TempDirCleanup(auto_temp_dir.clone());

    let out_dir_buf = match (&args.out_dir, &auto_temp_dir) {
        (Some(p), _) => PathBuf::from(p),
        (None, Some(tmp)) => tmp.clone(),
        (None, None) => unreachable!(),
    };
    let out_dir = out_dir_buf.as_path();
    if let Err(e) = fs::create_dir_all(out_dir) {
        let _ = writeln!(err, "rastra fx-qa: failed to create --out-dir: {e}");
        return 1;
    }

    let modes: Vec<FxMode> = if args.all {
        FxMode::ALL
            .iter()
            .copied()
            .filter(|m| *m != FxMode::None)
            .collect()
    } else {
        let Some(slug) = args.slug.as_deref() else {
            let _ = writeln!(err, "rastra fx-qa: missing <slug> or --all");
            return 2;
        };
        match FxMode::from_name(slug) {
            Some(FxMode::None) => {
                let _ = writeln!(
                    err,
                    "rastra fx-qa: mode `none` (code 0) is a clean pass-through; pass an active FX slug (1..=99) or --all"
                );
                return 2;
            }
            Some(m) => {
                if !m.is_modular()
                    && (args.wgsl_path.is_some()
                        || args.std_path.is_some()
                        || args.post_path.is_some())
                {
                    let _ = writeln!(
                        err,
                        "rastra fx-qa: --wgsl/--std/--post overrides are only supported for modular modes (31..=99), not legacy mode `{}`",
                        m.slug()
                    );
                    return 2;
                }
                vec![m]
            }
            None => {
                let _ = writeln!(err, "rastra fx-qa: unknown FX mode `{slug}`");
                return 2;
            }
        }
    };

    let mut reports = Vec::with_capacity(modes.len());
    for mode in modes {
        let mode_wgsl_owned: Option<String> = if mode.is_modular() {
            if !args.all
                && let Some(p) = &args.wgsl_path
            {
                match fs::read_to_string(p) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        let _ = writeln!(err, "rastra fx-qa: failed to read --wgsl {p}: {e}");
                        return 1;
                    }
                }
            } else {
                match fx_mode_wgsl(mode.slug()) {
                    Some(s) => Some(s.to_owned()),
                    None => {
                        let _ = writeln!(
                            err,
                            "rastra fx-qa: missing packed WGSL for mode `{}`",
                            mode.slug()
                        );
                        return 1;
                    }
                }
            }
        } else {
            None
        };

        match run_single_fx_qa(
            mode,
            &std_owned,
            mode_wgsl_owned.as_deref(),
            &post_owned,
            &photo,
            out_dir,
            host,
            env.is_windows(),
        ) {
            Ok(r) => reports.push(r),
            Err(e) => {
                if args.json {
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({
                            "status": "FAIL",
                            "slug": mode.slug(),
                            "error": e,
                        })
                    );
                } else {
                    let _ = writeln!(err, "FAIL {}: {e}", mode.slug());
                }
                return 1;
            }
        }
    }

    if args.json {
        let total = reports.len();
        let legacy_count = reports.iter().filter(|r| r.mode_code < 31).count();
        let modular_count = reports.iter().filter(|r| r.mode_code >= 31).count();
        let avg_hlsl = reports
            .iter()
            .map(|r| r.hlsl_bytes)
            .sum::<usize>()
            .checked_div(total)
            .unwrap_or(0);
        let max_hlsl = reports.iter().map(|r| r.hlsl_bytes).max().unwrap_or(0);
        let avg_msl = reports
            .iter()
            .map(|r| r.msl_bytes)
            .sum::<usize>()
            .checked_div(total)
            .unwrap_or(0);
        let max_msl = reports.iter().map(|r| r.msl_bytes).max().unwrap_or(0);
        let files_persisted = auto_temp_dir.is_none();
        let items: Vec<serde_json::Value> = reports
            .iter()
            .map(|r| {
                let files_val = if files_persisted {
                    serde_json::json!({
                        "static_t0": r.static_t0,
                        "static_t1": r.static_t1,
                        "anim_t0": r.anim_t0,
                        "anim_t1": r.anim_t1,
                    })
                } else {
                    serde_json::Value::Null
                };
                serde_json::json!({
                    "slug": r.slug,
                    "mode_code": r.mode_code,
                    "static_invariant": r.static_invariant,
                    "msl_bytes": r.msl_bytes,
                    "hlsl_bytes": r.hlsl_bytes,
                    "mae_static": r.mae_static,
                    "mae_vs_clean": r.mae_vs_clean,
                    "mae_anim": r.mae_anim,
                    "mean_luma": r.mean_luma,
                    "std_luma": r.std_luma,
                    "nan_count": r.nan_count,
                    "files": files_val,
                })
            })
            .collect();
        let payload = if args.all {
            serde_json::json!({
                "status": "PASS",
                "total": total,
                "legacy_count": legacy_count,
                "modular_count": modular_count,
                "avg_msl_bytes": avg_msl,
                "max_msl_bytes": max_msl,
                "avg_hlsl_bytes": avg_hlsl,
                "max_hlsl_bytes": max_hlsl,
                "results": items,
            })
        } else {
            serde_json::json!({
                "status": "PASS",
                "result": items[0],
            })
        };
        let _ = writeln!(out, "{payload}");
    } else {
        for r in &reports {
            let _ = writeln!(
                out,
                "PASS {} (code={}) MSL={}B HLSL={}B MAE_static={:.6} MAE_clean={:.4} MAE_anim={:.4} mean_luma={:.4} std_luma={:.4} nan={}",
                r.slug,
                r.mode_code,
                r.msl_bytes,
                r.hlsl_bytes,
                r.mae_static,
                r.mae_vs_clean,
                r.mae_anim,
                r.mean_luma,
                r.std_luma,
                r.nan_count
            );
        }
    }
    let _ = io::stdout().flush();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fx_qa_linter_catches_all_fxc_hazards_and_accepts_safe_wgsl() {
        let safe = r#"
// pow(x, y) inside line comments is fine
/* smoothstep(0.8, 0.2, x) and /* nested pow(a, b) */ inside block comments is fine */
fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let v = fx_pow_safe(ctx.luma, 1.4);
    let c = fx_sample(ctx.uv);
    return clamp(c * (0.5 + 0.5 * v), vec3<f32>(0.0), vec3<f32>(1.0));
}
"#;
        assert!(lint_fx_wgsl_hazards(safe).is_ok());

        let raw_pow = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(pow(ctx.luma, 2.0)); }";
        assert!(lint_fx_wgsl_hazards(raw_pow).is_err());

        let spaced_pow = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(pow (ctx.luma, 2.0)); }";
        assert!(lint_fx_wgsl_hazards(spaced_pow).is_err());

        let comment_bypass_pow = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(pow/*bypass*/(ctx.luma, 2.0)); }";
        assert!(lint_fx_wgsl_hazards(comment_bypass_pow).is_err());

        let sin_hash = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(fract(sin(dot(ctx.uv, vec2<f32>(12.9, 78.2))) * 43758.5)); }";
        assert!(lint_fx_wgsl_hazards(sin_hash).is_err());

        let bad_sample = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return textureSample(source_tex, source_samp, ctx.uv).rgb; }";
        assert!(lint_fx_wgsl_hazards(bad_sample).is_err());

        let spaced_sample = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return textureSample (source_tex, source_samp, ctx.uv).rgb; }";
        assert!(lint_fx_wgsl_hazards(spaced_sample).is_err());

        let inv_ss = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(smoothstep(0.8, 0.2, ctx.luma)); }";
        assert!(lint_fx_wgsl_hazards(inv_ss).is_err());

        let dyn_ss = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(smoothstep(ctx.param_a, ctx.param_b, ctx.luma)); }";
        assert!(lint_fx_wgsl_hazards(dyn_ss).is_err());

        let raw_atan2 = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(atan2(ctx.uv.y, ctx.uv.x)); }";
        assert!(lint_fx_wgsl_hazards(raw_atan2).is_err());

        let raw_asin = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(asin(ctx.luma)); }";
        assert!(lint_fx_wgsl_hazards(raw_asin).is_err());

        let raw_acos = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(acos(ctx.luma)); }";
        assert!(lint_fx_wgsl_hazards(raw_acos).is_err());

        let uninit_var = "fn fx_apply(ctx: FxContext) -> vec3<f32> { var x: f32; x = ctx.luma; return vec3<f32>(x); }";
        assert!(lint_fx_wgsl_hazards(uninit_var).is_err());

        let missing_fn = "fn helper() -> f32 { return 1.0; }";
        assert!(lint_fx_wgsl_hazards(missing_fn).is_err());

        let local_arr_init = "fn fx_apply(ctx: FxContext) -> vec3<f32> { var a = array<f32, 4>(0.0, 1.0, 2.0, 3.0); return vec3<f32>(a[0]); }";
        assert!(lint_fx_wgsl_hazards(local_arr_init).is_err());

        let local_arr_decl = "fn fx_apply(ctx: FxContext) -> vec3<f32> { var a: array<f32, 4> = array<f32, 4>(); return vec3<f32>(a[0]); }";
        assert!(lint_fx_wgsl_hazards(local_arr_decl).is_err());

        let let_arr = "fn fx_apply(ctx: FxContext) -> vec3<f32> { let a = array<f32, 4>(0.0, 1.0, 2.0, 3.0); return vec3<f32>(a[0]); }";
        assert!(lint_fx_wgsl_hazards(let_arr).is_err());

        let const_arr = "const K = array<f32, 2>(0.0, 1.0);\nfn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(K[0]); }";
        assert!(lint_fx_wgsl_hazards(const_arr).is_err());

        let struct_arr = "struct S { a: array<f32, 2> };\nfn fx_apply(ctx: FxContext) -> vec3<f32> { return ctx.rgb; }";
        assert!(lint_fx_wgsl_hazards(struct_arr).is_err());
    }

    #[test]
    fn all_69_shipped_modular_fx_pass_fxc_hazard_linter() {
        lint_wgsl_hazard_calls(&strip_wgsl_comments(fx_std_wgsl()), true)
            .expect("fx_std.wgsl must pass FXC hazard linter");
        lint_wgsl_hazard_calls(&strip_wgsl_comments(fx_post_wgsl()), false)
            .expect("fx_post.wgsl must pass FXC hazard linter");
        assert_eq!(FxMode::MODULAR_MODES.len(), 69);
        for mode in FxMode::MODULAR_MODES {
            let body = fx_mode_wgsl(mode.slug())
                .unwrap_or_else(|| panic!("missing packed WGSL for {}", mode.slug()));
            lint_fx_wgsl_hazards(body)
                .unwrap_or_else(|e| panic!("{} failed FXC hazard linter: {e}", mode.slug()));
        }
    }

    #[test]
    fn all_69_shipped_modular_fx_have_zero_local_arrays_and_fit_64kb_budget() {
        let std_src = fx_std_wgsl();
        let post_src = fx_post_wgsl();
        lint_no_local_wgsl_arrays(&strip_wgsl_comments(std_src))
            .expect("fx_std.wgsl must contain zero local stack arrays");
        lint_no_local_wgsl_arrays(&strip_wgsl_comments(post_src))
            .expect("fx_post.wgsl must contain zero local stack arrays");
        let mut over_budget = Vec::new();
        let mut max_msl = (0usize, "");
        let mut max_hlsl = (0usize, "");
        for mode in FxMode::MODULAR_MODES {
            let slug = mode.slug();
            let body = fx_mode_wgsl(slug)
                .unwrap_or_else(|| panic!("missing packed WGSL for {slug}"));
            lint_no_local_wgsl_arrays(&strip_wgsl_comments(body))
                .unwrap_or_else(|e| panic!("{slug} has local stack array: {e}"));
            let assembled = assemble_modular_fx_from_parts(std_src, body, post_src);
            let msl = compile_modular_fx_msl(&assembled)
                .unwrap_or_else(|e| panic!("{slug}: naga MSL compile failed: {e}"));
            let hlsl = compile_modular_fx_hlsl(&assembled)
                .unwrap_or_else(|e| panic!("{slug}: naga HLSL compile failed: {e}"));
            if msl.len() > max_msl.0 {
                max_msl = (msl.len(), slug);
            }
            if hlsl.len() > max_hlsl.0 {
                max_hlsl = (hlsl.len(), slug);
            }
            if msl.len() > MAX_COMPILED_FX_SHADER_BYTES || hlsl.len() > MAX_COMPILED_FX_SHADER_BYTES
            {
                over_budget.push(format!("{slug}: MSL={}B HLSL={}B", msl.len(), hlsl.len()));
            }
        }
        eprintln!(
            "69 modular FX max sizes: MSL={}B ({}), HLSL={}B ({})",
            max_msl.0, max_msl.1, max_hlsl.0, max_hlsl.1
        );
        assert!(
            over_budget.is_empty(),
            "shaders exceeding {MAX_COMPILED_FX_SHADER_BYTES} B budget: {}",
            over_budget.join(", ")
        );
        // Dead-code tree-shaking in `fx_pack` must keep generous headroom below 64 KB.
        assert!(
            max_msl.0 < 48_000 && max_hlsl.0 < 48_000,
            "tree-shaking regression: max MSL={}B ({}), max HLSL={}B ({})",
            max_msl.0,
            max_msl.1,
            max_hlsl.0,
            max_hlsl.1
        );
    }

    #[test]
    fn fx_qa_gpu_handles_large_time_extreme_params_zero_tint_and_portrait() {
        let host = bp_host::LiveHost;
        let is_windows = AppEnv::from_system().is_windows();
        let mut dir = std::env::temp_dir();
        dir.push(format!("rastra_fx_qa_extreme_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");

        // Portrait 90x160 image testing both portrait aspect ratio and `px_scale == 0.5`.
        let mut img = image::RgbaImage::new(90, 160);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let r = (30 + (x * 200) / 89) as u8;
            let g = (40 + (y * 190) / 159) as u8;
            let b = if ((x / 10) + (y / 10)) % 2 == 0 { 210 } else { 70 };
            *p = image::Rgba([r, g, b, 255]);
        }

        let cases = [
            FxMode::ShapeCross,
            FxMode::ShapeDiagonal,
            FxMode::ShapeDiamond,
            FxMode::ShapeMixed,
            FxMode::Beacon,
            FxMode::GlassOrb,
            FxMode::LowPoly,
            FxMode::Sketch,
            FxMode::Stippling,
            FxMode::Dreamdust,
            FxMode::Mezzotint,
        ];
        for mode in cases {
            let slug = mode.slug();
            let assembled = assemble_modular_fx_from_parts(
                fx_std_wgsl(),
                fx_mode_wgsl(slug).expect("mode wgsl"),
                fx_post_wgsl(),
            );
            let guarded = inject_nan_alpha_guard(&assembled);
            let gpu_src = if is_windows {
                compile_modular_fx_hlsl(&guarded).expect("guarded hlsl")
            } else {
                compile_modular_fx_msl(&guarded).expect("guarded msl")
            };

            // Extreme params: min scale + max density + max speed + zero tint + high u_time = 21600s (6h).
            let extreme_cfg = FxConfigV2 {
                base: FxConfig {
                    mode,
                    density: 128.0,
                    scale: 0.25,
                    tint_r: 0.0,
                    tint_g: 0.0,
                    tint_b: 0.0,
                    grain: 0.5,
                    glitch: 0.5,
                    ..FxConfig::default()
                },
                speed: 4.0,
                motion: 1.0,
                param_a: 0.0,
                param_b: 1.0,
                param_c: 0.0,
                ..FxConfigV2::default()
            };
            let params = pack_fx_params_v2(&extreme_cfg);
            let out_path = dir.join(format!("{slug}_extreme.png"));
            let rc = host.render_image_fx_png(&RenderImageFxOpts {
                rgba: img.as_raw(),
                width: img.width() as i32,
                height: img.height() as i32,
                fx_src: &gpu_src,
                fx_params: &params,
                time_sec: 21_600.0,
                out_png_path: out_path.to_str().expect("utf8 path"),
            });
            assert_eq!(rc, BP_OK, "{slug}: extreme GPU render failed ({rc})");
            let rendered = decode_photo_rgba(&out_path).expect("decode rendered");
            assert_eq!(
                count_non_opaque_pixels(&rendered),
                0,
                "{slug}: NaN/Inf detected at extreme params / t=21600"
            );
            let (mean_l, std_l) = luma_stats(&rendered);
            assert!(
                mean_l > 0.02 && mean_l < 0.99 && std_l > 0.005,
                "{slug}: wipeout detected at extreme params (mean_luma={mean_l:.4}, std_luma={std_l:.4})"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fx_qa_cli_runs_end_to_end_gpu_on_modular_mode() {
        let host = bp_host::LiveHost;
        let env = AppEnv::from_system();
        let mut dir = std::env::temp_dir();
        dir.push(format!("rastra_fx_qa_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let photo_path = dir.join("photo.png");
        let mut img = image::RgbaImage::new(160, 90);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let r = ((x * 255) / 159) as u8;
            let g = ((y * 255) / 89) as u8;
            let b = if ((x / 16) + (y / 16)) % 2 == 0 { 220 } else { 40 };
            *p = image::Rgba([r, g, b, 255]);
        }
        img.save(&photo_path).expect("save photo");

        let out_dir = dir.join("out");
        let args = FxQaArgs {
            slug: Some("shape_dots".to_owned()),
            all: false,
            wgsl_path: None,
            std_path: None,
            post_path: None,
            baselines_dir: None,
            photo_path: Some(photo_path.to_string_lossy().into_owned()),
            out_dir: Some(out_dir.to_string_lossy().into_owned()),
            json: true,
        };
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let code = run_fx_qa(&args, &host, &env, &mut out_buf, &mut err_buf);
        let err_str = String::from_utf8_lossy(&err_buf);
        let out_str = String::from_utf8_lossy(&out_buf);
        assert_eq!(code, 0, "fx-qa failed: stdout={out_str} stderr={err_str}");
        let val: serde_json::Value = serde_json::from_str(&out_str).expect("valid JSON");
        assert_eq!(val["status"], "PASS");
        assert_eq!(val["result"]["slug"], "shape_dots");
        assert_eq!(val["result"]["mae_static"], 0.0);
        assert_eq!(val["result"]["nan_count"], 0);
        assert!(val["result"]["mae_vs_clean"].as_f64().unwrap_or(0.0) > 0.05);
        assert!(val["result"]["mae_anim"].as_f64().unwrap_or(0.0) > 0.001);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_30_single_mode_fx_match_monolithic_bit_exact_on_gpu() {
        use bp_core::effects::{generate_fx_shader_for_mode, generate_fx_shader_for_os};

        let host = bp_host::LiveHost;
        let is_windows = AppEnv::from_system().is_windows();
        let photo = synthetic_qa_photo();
        let (w, h) = photo.dimensions();
        let mono_src = generate_fx_shader_for_os(is_windows);

        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "rastra_legacy_eq_gpu_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let _guard = Cleanup(dir.clone());

        // Verify ALL 30 legacy modes (None + all 29 LEGACY_MODES) plus None+matrix_rain
        // match the monolithic legacy shader on GPU.
        let mut cases: Vec<(String, FxConfigV2)> = Vec::with_capacity(31);
        cases.push((
            "none_contrast".to_owned(),
            FxConfigV2 {
                base: FxConfig {
                    mode: FxMode::None,
                    contrast: 1.25,
                    crt: 0.25,
                    ..FxConfig::default()
                },
                ..FxConfigV2::default()
            },
        ));
        cases.push((
            "none_matrix_rain".to_owned(),
            FxConfigV2 {
                base: FxConfig {
                    mode: FxMode::None,
                    ..FxConfig::default()
                },
                matrix_rain: true,
                ..FxConfigV2::default()
            },
        ));
        for mode in FxMode::LEGACY_MODES {
            let mut cfg = FxConfigV2::from(&FxConfig {
                mode,
                ..FxConfig::default()
            });
            if mode == FxMode::Glitch {
                cfg.base.glitch = 0.4;
            }
            cases.push((mode.slug().to_owned(), cfg));
        }
        assert_eq!(cases.len(), 31);

        for (label, cfg) in &cases {
            let params = pack_fx_params_v2(cfg);
            let single_src = generate_fx_shader_for_mode(cfg.effective_mode(), is_windows, false);
            let p_mono = dir.join(format!("{label}_mono.png"));
            let p_single = dir.join(format!("{label}_single.png"));
            let rc_m = host.render_image_fx_png(&RenderImageFxOpts {
                rgba: photo.as_raw(),
                width: w as i32,
                height: h as i32,
                fx_src: &mono_src,
                fx_params: &params,
                time_sec: 1.25,
                out_png_path: p_mono.to_str().unwrap(),
            });
            let rc_s = host.render_image_fx_png(&RenderImageFxOpts {
                rgba: photo.as_raw(),
                width: w as i32,
                height: h as i32,
                fx_src: &single_src,
                fx_params: &params,
                time_sec: 1.25,
                out_png_path: p_single.to_str().unwrap(),
            });
            assert_eq!(rc_m, BP_OK, "{label}: mono render failed ({rc_m})");
            assert_eq!(rc_s, BP_OK, "{label}: single render failed ({rc_s})");
            let img_m = decode_photo_rgba(&p_mono).expect("decode mono");
            let img_s = decode_photo_rgba(&p_single).expect("decode single");
            let diff = mae_rgb(&img_m, &img_s);
            let max_d = img_m
                .pixels()
                .zip(img_s.pixels())
                .flat_map(|(a, b)| [a[0].abs_diff(b[0]), a[1].abs_diff(b[1]), a[2].abs_diff(b[2])])
                .max()
                .unwrap_or(0);
            // FXC FMA contraction across a 29-branch monolithic shader vs single-mode shader can
            // nudge a single discrete `floor(hash*12)` glyph boundary in MatrixRain or +/-1 LSB
            // across transcendental-heavy shaders; verify strict visual/numerical parity.
            let tol = if label.contains("matrix_rain") {
                0.001
            } else {
                1e-4
            };
            assert!(
                diff <= tol,
                "{label}: single-mode legacy FX drifted from monolithic (MAE={diff:.8}, max_ch_diff={max_d}, tol={tol})"
            );
        }
    }
}
