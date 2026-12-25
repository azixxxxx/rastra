// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Alpine Mist
// Layered alpine ridge silhouettes receding into pale Morning Mist fog.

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

fn am_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn am_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(am_hash(i), am_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(am_hash(i + vec2<f32>(0.0, 1.0)), am_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn am_ridge(x: f32, seed: f32) -> f32 {
    var h = 0.0;
    var amp = 0.5;
    var freq = 1.0;
    for (var i = 0; i < 4; i = i + 1) {
        let n = am_noise(vec2<f32>(x * freq + seed, seed * 0.7));
        h = h + (1.0 - abs(n * 2.0 - 1.0)) * amp;
        freq = freq * 2.05;
        amp = amp * 0.48;
    }
    return h;
}

fn am_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
    let ang = shift * 6.2831853;
    let k = vec3<f32>(0.57735027, 0.57735027, 0.57735027);
    let cs = cos(ang);
    return c * cs + cross(k, c) * sin(ang) + k * dot(k, c) * (1.0 - cs);
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);
    let par = (frame.pointer.x - 0.5) * 0.08;

    let sky_top = vec3<f32>(0.76, 0.81, 0.86);
    let sky_bot = vec3<f32>(0.93, 0.94, 0.95);
    var col = mix(sky_top, sky_bot, smoothstep(0.0, 0.8, uv.y));

    let sun_pos = vec2<f32>(0.68, 0.24);
    let sd = length((uv - sun_pos) * vec2<f32>(aspect, 1.0));
    col = col + vec3<f32>(0.99, 0.95, 0.88) * exp(-sd * 3.8) * 0.28 * inten;

    let s = frame.seed * 1.13;
    let fog_col = vec3<f32>(0.90, 0.92, 0.93);
    for (var i = 0; i < 5; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 5.0;
        let drift = t * 0.015 * (fi + 1.0) + par * (fi + 1.0) * 0.25;
        let x = (uv.x * aspect) * sc * (0.9 + fi * 0.35) + drift;
        let ridge_y = 0.28 + fi * 0.115 + (0.5 - am_ridge(x, s + fi * 7.3)) * (0.20 - fi * 0.02);
        let mask = smoothstep(ridge_y - 0.004, ridge_y + 0.004, uv.y);
        let layer_col = mix(vec3<f32>(0.62, 0.68, 0.74), vec3<f32>(0.15, 0.19, 0.23), depth * 0.82);
        let mist_band = exp(-abs(uv.y - ridge_y) * 18.0) * 0.22;
        let mist_noise = am_noise(vec2<f32>(uv.x * 4.0 * sc - t * 0.05 * (fi + 1.0), uv.y * 5.0 + fi));
        col = mix(col, layer_col, mask * (0.52 + 0.42 * depth));
        col = mix(col, fog_col, mist_band * (0.5 + 0.5 * mist_noise));
    }

    if (abs(params.hue_shift) > 0.0001) {
        col = am_hue(col, params.hue_shift);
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
