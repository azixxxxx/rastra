// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Nordic Fjord
// Still mirror-water fjord flanked by slate cliffs beneath cool polar twilight.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dpr: f32,
    pointer: vec2<f32>,
    seed: f32,
    pad: f32,
};

struct Params {
    speed: f32,
    intensity: f32,
    scale: f32,
    hue_shift: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> params: Params;

fn nf_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn nf_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(nf_hash(i), nf_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(nf_hash(i + vec2<f32>(0.0, 1.0)), nf_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn nf_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
    let ang = shift * 6.2831853;
    let k = vec3<f32>(0.57735027, 0.57735027, 0.57735027);
    let cs = cos(ang);
    return c * cs + cross(k, c) * sin(ang) + k * dot(k, c) * (1.0 - cs);
}

fn nf_scene(uv: vec2<f32>, t: f32, sc: f32, inten: f32) -> vec3<f32> {
    let s = frame.seed * 0.7;
    let horizon = 0.56;
    let is_water = uv.y > horizon;
    var wy = uv.y;
    var wx = uv.x;
    if (is_water) {
        let depth = (uv.y - horizon) / (1.0 - horizon);
        let ripple = sin(uv.x * 38.0 * sc + t * 0.9) * 0.002 + (nf_noise(vec2<f32>(uv.x * 16.0, depth * 28.0 - t * 0.35)) - 0.5) * 0.012 * depth;
        wx = uv.x + ripple;
        wy = horizon - (uv.y - horizon) * 0.85;
    }

    let sky_top = vec3<f32>(0.11, 0.16, 0.24);
    let sky_mid = vec3<f32>(0.26, 0.36, 0.46);
    let sky_glow = vec3<f32>(0.76, 0.74, 0.71);
    var col = mix(sky_glow, sky_mid, smoothstep(0.0, 0.48, max(horizon - wy, 0.0)));
    col = mix(col, sky_top, smoothstep(0.28, 0.72, max(horizon - wy, 0.0)));

    let cx = abs(wx - 0.5) * 2.0;
    let cliff_h = 0.08 + 0.32 * smoothstep(0.18, 0.95, cx) + 0.06 * nf_noise(vec2<f32>(wx * 7.0 * sc + s, 1.3));
    let cliff_edge = horizon - cliff_h;
    if (wy > cliff_edge) {
        let strata = nf_noise(vec2<f32>(wx * 22.0, wy * 44.0));
        let rock = mix(vec3<f32>(0.08, 0.11, 0.14), vec3<f32>(0.18, 0.23, 0.28), strata);
        col = mix(col, rock, smoothstep(cliff_edge, cliff_edge + 0.015, wy));
    }

    let far_h = 0.11 + 0.14 * nf_noise(vec2<f32>(wx * 5.0 * sc + s + 3.1, 4.2));
    let far_edge = horizon - far_h;
    if (wy > far_edge && cx < 0.55) {
        col = mix(col, vec3<f32>(0.36, 0.44, 0.51), 0.55 * smoothstep(far_edge, far_edge + 0.015, wy));
    }

    if (is_water) {
        let depth = (uv.y - horizon) / (1.0 - horizon);
        let shimmer = nf_noise(vec2<f32>(uv.x * 48.0 * sc, depth * 64.0 - t * 0.45));
        col = mix(col * 0.86, vec3<f32>(0.09, 0.14, 0.20), 0.28 + 0.42 * depth);
        col = col + vec3<f32>(0.68, 0.76, 0.82) * smoothstep(0.76, 0.98, shimmer) * (1.0 - depth) * 0.18 * inten;
    }

    let mist = exp(-abs(uv.y - horizon) * 20.0) * 0.25 * inten;
    col = mix(col, vec3<f32>(0.78, 0.82, 0.86), mist);
    return col;
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.025;
    var col = nf_scene(clamp(uv + par, vec2<f32>(0.0), vec2<f32>(1.0)), t, sc, inten);
    if (abs(params.hue_shift) > 0.0001) {
        col = nf_hue(col, params.hue_shift);
    }
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}

@vertex
fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(frame.resolution, vec2<f32>(1.0, 1.0));
    let t = frame.time * max(params.speed, 0.0);
    return vec4<f32>(shade(uv, t), 1.0);
}
