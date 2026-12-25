// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Zen Ink
// Sumi-e ink wash diffusing slowly across textured handmade rice paper.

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

fn zi_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn zi_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(zi_hash(i), zi_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(zi_hash(i + vec2<f32>(0.0, 1.0)), zi_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn zi_fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 4; i = i + 1) {
        v = v + a * zi_noise(p);
        p = vec2<f32>(p.x * 1.9 + p.y * 0.4, -p.x * 0.4 + p.y * 1.9) + vec2<f32>(2.3, 6.1);
        a = a * 0.5;
    }
    return v;
}

fn zi_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (2.0 * sc) + par;

    let paper_grain = zi_noise(uv * 220.0) * 0.025 + zi_noise(uv * vec2<f32>(40.0, 180.0)) * 0.02;
    let paper = vec3<f32>(0.925, 0.918, 0.896) - vec3<f32>(paper_grain);
    let sumi = vec3<f32>(0.11, 0.12, 0.13);
    let seal = vec3<f32>(0.76, 0.24, 0.19);

    let s = frame.seed * 0.6;
    let warp = zi_fbm(p * 1.4 + vec2<f32>(t * 0.05 + s, -t * 0.03));
    let wash = zi_fbm(p * 2.1 + vec2<f32>(warp * 1.35, -warp * 0.9) + vec2<f32>(t * 0.02));
    let bloom1 = 1.0 - smoothstep(0.22, 0.62, length(p - vec2<f32>(-0.22, -0.05)) - warp * 0.42);
    let bloom2 = 1.0 - smoothstep(0.18, 0.48, length(p - vec2<f32>(0.28, 0.14)) - wash * 0.36);

    let ink_density = clamp((bloom1 * 0.72 + bloom2 * 0.58) * (0.55 + 0.55 * wash) * inten, 0.0, 0.92);
    let edge_ring = (1.0 - smoothstep(0.0, 0.06, abs(ink_density - 0.42))) * 0.16;

    var col = mix(paper, sumi, ink_density + edge_ring);

    let stamp_p = abs(uv - vec2<f32>(0.88, 0.84));
    let stamp = (1.0 - smoothstep(0.015, 0.017, stamp_p.x * aspect))
        * (1.0 - smoothstep(0.015, 0.017, stamp_p.y));
    col = mix(col, seal, stamp * 0.82);

    if (abs(params.hue_shift) > 0.0001) {
        col = zi_hue(col, params.hue_shift);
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
