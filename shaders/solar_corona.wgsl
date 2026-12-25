// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Solar Corona
// Eclipse-lit architectural halo with restrained vermilion-gold corona plumes.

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

fn sc_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn sc_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(sc_hash(i), sc_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(sc_hash(i + vec2<f32>(0.0, 1.0)), sc_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn sc_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.04;
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc + par;

    let r = length(p);
    let ang = atan2(p.y, p.x);
    let s = frame.seed * 0.5;
    let radius = 0.24;

    let rays = sc_noise(vec2<f32>(cos(ang) * 3.5 + t * 0.14 + s, sin(ang) * 3.5 - t * 0.11)) * 0.65
        + sc_noise(vec2<f32>(cos(ang) * 7.0 - t * 0.22, sin(ang) * 7.0 + r * 4.0)) * 0.35;

    let corona = exp(-max(r - radius, 0.0) * (5.2 - rays * 1.8)) * smoothstep(radius - 0.012, radius + 0.02, r);
    let inner_rim = exp(-abs(r - radius) * 58.0);
    let disc = 1.0 - smoothstep(radius - 0.005, radius + 0.005, r);

    let space_bg = vec3<f32>(0.055, 0.060, 0.072);
    let gold = vec3<f32>(0.97, 0.84, 0.58);
    let vermilion = vec3<f32>(0.86, 0.36, 0.22);

    var col = space_bg + vermilion * pow(max(corona, 0.0), 1.35) * 0.85 * inten;
    col = col + gold * (inner_rim * 1.05 + pow(max(corona, 0.0), 2.4) * 0.55) * inten;
    col = mix(col, vec3<f32>(0.025, 0.028, 0.036), disc * 0.96);

    let ring = exp(-abs(r - (radius + 0.19)) * 95.0) * 0.14;
    col = col + vec3<f32>(0.82, 0.84, 0.88) * ring * inten;

    if (abs(params.hue_shift) > 0.0001) {
        col = sc_hue(col, params.hue_shift);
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
