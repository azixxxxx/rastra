//! `350ms` zero-allocation GPU desktop transition shaders (`ADR-0006`).
//!
//! Supports four host-compatible transition codes:
//! - `None` (`0`): no transition
//! - `Dew` (`1`): organic radial Morning-Dew ripple dissolve
//! - `Wipe` (`2`): angled directional soft architectural wipe
//! - `Bayer` (`3`): exact `8x8` ordered Bayer pixel dissolve

use naga::back::hlsl;
use naga::back::msl;
use serde::{Deserialize, Serialize};

use crate::shader::{ShaderError, compile_wgsl_to_hlsl_with_map, compile_wgsl_to_msl_with_map};

/// Locked desktop wallpaper transition duration in milliseconds (`ADR-0006`).
pub const TRANSITION_DURATION_MS: u32 = 350;

/// Locked pause flywheel ease duration in milliseconds (`ADR-0006`).
pub const PAUSE_FLYWHEEL_MS: u32 = 200;

/// Locked `TransitionParams` uniform byte size (`8 x f32`).
pub const TRANSITION_PARAMS_BYTES: usize = 32;

/// Transition style code packed into `TransitionParams.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    None = 0,
    Dew = 1,
    Wipe = 2,
    Bayer = 3,
}

impl TransitionKind {
    pub const fn code(self) -> u32 {
        self as u32
    }

    pub fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Dew,
            2 => Self::Wipe,
            3 => Self::Bayer,
            _ => Self::None,
        }
    }
}

/// Uniform payload for `trans_vs` / `trans_fs` (32 bytes LE).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionParams {
    pub progress: f32,
    pub kind: TransitionKind,
    pub angle: f32,
    pub softness: f32,
    pub res_x: f32,
    pub res_y: f32,
    pub seed: f32,
    pub pad: f32,
}

impl Default for TransitionParams {
    fn default() -> Self {
        Self {
            progress: 0.0,
            kind: TransitionKind::Dew,
            angle: 0.0,
            softness: 0.12,
            res_x: 1920.0,
            res_y: 1080.0,
            seed: 0.0,
            pad: 0.0,
        }
    }
}

/// Pack `TransitionParams` into 32 little-endian bytes.
pub fn pack_transition_params(params: &TransitionParams) -> Vec<u8> {
    let mut out = Vec::with_capacity(TRANSITION_PARAMS_BYTES);
    let safe = |v: f32, def: f32| if v.is_finite() { v } else { def };
    out.extend_from_slice(&safe(params.progress, 0.0).clamp(0.0, 1.0).to_le_bytes());
    out.extend_from_slice(&(params.kind.code() as f32).to_le_bytes());
    out.extend_from_slice(&safe(params.angle, 0.0).to_le_bytes());
    out.extend_from_slice(&safe(params.softness, 0.12).clamp(0.001, 1.0).to_le_bytes());
    out.extend_from_slice(&safe(params.res_x, 1920.0).max(1.0).to_le_bytes());
    out.extend_from_slice(&safe(params.res_y, 1080.0).max(1.0).to_le_bytes());
    out.extend_from_slice(&safe(params.seed, 0.0).to_le_bytes());
    out.extend_from_slice(&0.0f32.to_le_bytes());
    out
}

/// Return the canonical WGSL source for the `350ms` transition pass (`trans_vs` / `trans_fs`).
pub fn generate_transition_wgsl() -> String {
    r#"// MIT — Rastra 350ms Transition Pass (ADR-0006)
// Bindings: buffer(0)/b0 params, texture(0)/t0 from_tex, texture(1)/t1 to_tex, sampler(0)/s0 trans_samp.

struct TransitionParams {
    progress: f32,
    kind: f32,
    angle: f32,
    softness: f32,
    res_x: f32,
    res_y: f32,
    seed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> trans: TransitionParams;
@group(0) @binding(1) var from_tex: texture_2d<f32>;
@group(0) @binding(2) var to_tex: texture_2d<f32>;
@group(0) @binding(3) var trans_samp: sampler;

// Closed-form exact 8x8 Bayer threshold (bit-interleaved, zero local arrays for FXC SM 5.0).
fn tr_bayer8(x: u32, y: u32) -> f32 {
    let xc = x ^ y;
    let v = ((xc & 1u) << 5u)
        | ((y & 1u) << 4u)
        | ((xc & 2u) << 2u)
        | ((y & 2u) << 1u)
        | ((xc & 4u) >> 1u)
        | ((y & 4u) >> 2u);
    return (f32(v) + 0.5) / 64.0;
}

@vertex
fn trans_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn trans_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = max(vec2<f32>(trans.res_x, trans.res_y), vec2<f32>(1.0, 1.0));
    let uv = clamp(pos.xy / res, vec2<f32>(0.0), vec2<f32>(1.0));
    let p = clamp(trans.progress, 0.0, 1.0);
    let soft = max(trans.softness, 0.005);
    let kind = i32(floor(trans.kind + 0.5));

    let c_from = textureSample(from_tex, trans_samp, uv);
    let c_to = textureSample(to_tex, trans_samp, uv);
    if (p <= 0.0) {
        return c_from;
    }
    if (p >= 1.0) {
        return c_to;
    }

    var mask = p;
    if (kind == 0) {
        return c_from;
    }
    if (kind == 1) {
        // Morning-Dew radial organic dissolve (normalized to [0, 1], atan2(0,0)-safe).
        let aspect = res.x / res.y;
        let dv = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
        let r = length(dv) / max(length(vec2<f32>(aspect * 0.5, 0.5)), 0.001);
        let zero_dv = dot(dv, dv) < 1e-12;
        let ang = select(atan2(dv.y, select(dv.x, 1.0, zero_dv)), 0.0, zero_dv);
        let organic = 0.055 * sin(ang * 5.0 + trans.seed) + 0.03 * cos(ang * 9.0 - trans.seed * 0.7);
        let norm_r = clamp((r + organic + 0.085) / 1.17, 0.0, 1.0);
        let edge = p * (1.0 + soft * 2.2) - soft;
        mask = 1.0 - smoothstep(edge - soft, edge + soft, norm_r);
    } else if (kind == 2) {
        // Directional architectural soft wipe (normalized over full aspect diagonal).
        let dir = vec2<f32>(cos(trans.angle), sin(trans.angle));
        let span = max(abs(dir.x) + abs(dir.y), 1e-4);
        let proj = clamp(dot(uv - vec2<f32>(0.5, 0.5), dir) / span + 0.5, 0.0, 1.0);
        let edge = p * (1.0 + soft * 2.0) - soft;
        mask = 1.0 - smoothstep(edge - soft, edge + soft, proj);
    } else {
        // 8x8 ordered Bayer pixel dissolve (clamped before float-to-u32 cast to prevent UB).
        let px = vec2<u32>(
            u32(clamp(floor(pos.x), 0.0, 65535.0)),
            u32(clamp(floor(pos.y), 0.0, 65535.0))
        );
        let thr = tr_bayer8(px.x / 2u, px.y / 2u);
        mask = step(thr, p);
    }

    return mix(c_from, c_to, clamp(mask, 0.0, 1.0));
}
"#
    .to_owned()
}

/// Compile the transition shader via `naga` into Metal Shading Language 2.4.
pub fn generate_transition_msl() -> Result<String, ShaderError> {
    let wgsl = generate_transition_wgsl();
    let resources = [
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
                texture: Some(0),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            2,
            msl::BindTarget {
                texture: Some(1),
                ..msl::BindTarget::default()
            },
        ),
        (
            0,
            3,
            msl::BindTarget {
                sampler: Some(msl::BindSamplerTarget::Resource(0)),
                ..msl::BindTarget::default()
            },
        ),
    ];
    compile_wgsl_to_msl_with_map(&wgsl, &["trans_vs", "trans_fs"], &resources)
}

/// Compile the transition shader via `naga` into D3D11 HLSL SM 5.0.
pub fn generate_transition_hlsl() -> Result<String, ShaderError> {
    let wgsl = generate_transition_wgsl();
    let bindings = [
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
                register: 0,
                binding_array_size: None,
            },
        ),
        (
            0,
            2,
            hlsl::BindTarget {
                space: 0,
                register: 1,
                binding_array_size: None,
            },
        ),
        (
            0,
            3,
            hlsl::BindTarget {
                space: 0,
                register: 0,
                binding_array_size: None,
            },
        ),
    ];
    compile_wgsl_to_hlsl_with_map(&wgsl, &bindings, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_constants_match_adr_0006() {
        assert_eq!(TRANSITION_DURATION_MS, 350);
        assert_eq!(PAUSE_FLYWHEEL_MS, 200);
        assert_eq!(TRANSITION_PARAMS_BYTES, 32);
    }

    #[test]
    fn transition_kind_code_roundtrip_and_fallback() {
        assert_eq!(TransitionKind::None.code(), 0);
        assert_eq!(TransitionKind::Dew.code(), 1);
        assert_eq!(TransitionKind::Wipe.code(), 2);
        assert_eq!(TransitionKind::Bayer.code(), 3);
        for kind in [
            TransitionKind::None,
            TransitionKind::Dew,
            TransitionKind::Wipe,
            TransitionKind::Bayer,
        ] {
            assert_eq!(TransitionKind::from_code(kind.code()), kind);
        }
        assert_eq!(TransitionKind::from_code(99), TransitionKind::None);
    }

    #[test]
    fn transition_kind_serde_roundtrip() {
        for kind in [
            TransitionKind::None,
            TransitionKind::Dew,
            TransitionKind::Wipe,
            TransitionKind::Bayer,
        ] {
            let js = serde_json::to_string(&kind).unwrap();
            let back: TransitionKind = serde_json::from_str(&js).unwrap();
            assert_eq!(back, kind);
        }
    }

    #[test]
    fn transition_params_clamp_extremes_and_nan() {
        let p = TransitionParams {
            progress: 2.5,
            kind: TransitionKind::Wipe,
            angle: f32::NAN,
            softness: 0.0,
            res_x: -10.0,
            res_y: f32::NAN,
            seed: f32::INFINITY,
            pad: 1.0,
        };
        let b = pack_transition_params(&p);
        let read_f = |off: usize| f32::from_le_bytes(b[off..off + 4].try_into().unwrap());
        assert_eq!(read_f(0), 1.0);
        assert_eq!(read_f(4), 2.0);
        assert_eq!(read_f(8), 0.0);
        assert_eq!(read_f(12), 0.001);
        assert_eq!(read_f(16), 1.0);
        assert_eq!(read_f(20), 1080.0);
        assert_eq!(read_f(24), 0.0);
        assert_eq!(read_f(28), 0.0);
    }

    #[test]
    fn transition_params_default_matches_1080p_dew() {
        let d = TransitionParams::default();
        assert_eq!(d.progress, 0.0);
        assert_eq!(d.kind, TransitionKind::Dew);
        assert_eq!(d.res_x, 1920.0);
        assert_eq!(d.res_y, 1080.0);
        assert!((d.softness - 0.12).abs() < 1e-6);
    }

    #[test]
    fn transition_wgsl_defines_dew_wipe_and_bayer_dissolves() {
        let wgsl = generate_transition_wgsl();
        assert!(wgsl.contains("tr_bayer8"));
        assert!(wgsl.contains("from_tex"));
        assert!(wgsl.contains("to_tex"));
        assert!(wgsl.contains("trans_samp"));
        assert!(wgsl.contains("kind == 1"));
        assert!(wgsl.contains("kind == 2"));
        assert!(wgsl.contains("if (kind == 0)"));
    }

    #[test]
    fn transition_params_pack_32_bytes_le() {
        let p = TransitionParams {
            progress: 0.42,
            kind: TransitionKind::Bayer,
            angle: 1.57,
            softness: 0.08,
            res_x: 2560.0,
            res_y: 1440.0,
            seed: 7.0,
            pad: 99.0,
        };
        let b = pack_transition_params(&p);
        assert_eq!(b.len(), 32);
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 0.42);
        assert_eq!(f32::from_le_bytes(b[4..8].try_into().unwrap()), 3.0);
        assert_eq!(f32::from_le_bytes(b[8..12].try_into().unwrap()), 1.57);
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 0.08);
        assert_eq!(f32::from_le_bytes(b[16..20].try_into().unwrap()), 2560.0);
        assert_eq!(f32::from_le_bytes(b[20..24].try_into().unwrap()), 1440.0);
        assert_eq!(f32::from_le_bytes(b[24..28].try_into().unwrap()), 7.0);
        assert_eq!(f32::from_le_bytes(b[28..32].try_into().unwrap()), 0.0);
    }

    #[test]
    fn transition_shader_compiles_to_msl_and_hlsl() {
        let msl = generate_transition_msl().unwrap();
        assert!(msl.contains("trans_vs"));
        assert!(msl.contains("trans_fs"));
        assert!(msl.contains("buffer(0)"));
        assert!(msl.contains("texture(0)"));
        assert!(msl.contains("texture(1)"));
        assert!(msl.contains("sampler(0)"));

        let hlsl = generate_transition_hlsl().unwrap();
        assert!(hlsl.contains("trans_vs"));
        assert!(hlsl.contains("trans_fs"));
        assert!(hlsl.contains("register(b0)"));
        assert!(hlsl.contains("register(t0)"));
        assert!(hlsl.contains("register(t1)"));
        assert!(hlsl.contains("register(s0)"));
        assert!(!hlsl.contains("cbuffer Frame"));
        assert!(
            !hlsl.contains("Constructarray"),
            "transition HLSL must avoid local array dynamic indexing for FXC SM 5.0"
        );
    }

    #[test]
    fn bayer8_bit_interleave_matches_canonical_64_table() {
        #[rustfmt::skip]
        const EXPECTED: [u32; 64] = [
             0, 32,  8, 40,  2, 34, 10, 42,
            48, 16, 56, 24, 50, 18, 58, 26,
            12, 44,  4, 36, 14, 46,  6, 38,
            60, 28, 52, 20, 62, 30, 54, 22,
             3, 35, 11, 43,  1, 33,  9, 41,
            51, 19, 59, 27, 49, 17, 57, 25,
            15, 47,  7, 39, 13, 45,  5, 37,
            63, 31, 55, 23, 61, 29, 53, 21,
        ];
        for y in 0u32..8 {
            for x in 0u32..8 {
                let xc = x ^ y;
                let v = ((xc & 1) << 5)
                    | ((y & 1) << 4)
                    | ((xc & 2) << 2)
                    | ((y & 2) << 1)
                    | ((xc & 4) >> 1)
                    | ((y & 4) >> 2);
                assert_eq!(v, EXPECTED[(y * 8 + x) as usize], "mismatch at ({x}, {y})");
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn metal_compiler_accepts_transition_msl() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let msl = generate_transition_msl().unwrap();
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
            .write_all(msl.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "transition MSL failed metal compile:\n{}\n---MSL---\n{}",
            String::from_utf8_lossy(&out.stderr),
            msl
        );
    }
}
