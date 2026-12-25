// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Cobalt Ripple
// Concentric Bauhaus cobalt water interference rings across a serene slate pool.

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

fn cr_wave(p: vec2<f32>, t: f32) -> f32 {
    let s = frame.seed * 0.4;
    let c1 = vec2<f32>(-0.32 + 0.08 * sin(t * 0.21 + s), 0.14 * cos(t * 0.17));
    let c2 = vec2<f32>(0.34 + 0.08 * cos(t * 0.19), -0.16 * sin(t * 0.15 + s));
    let c3 = (frame.pointer - vec2<f32>(0.5, 0.5)) * 1.2;
    let d1 = length(p - c1);
    let d2 = length(p - c2);
    let d3 = length(p - c3);
    let w1 = sin(d1 * 22.0 - t * 1.45) * exp(-d1 * 1.4);
    let w2 = sin(d2 * 19.0 - t * 1.25) * exp(-d2 * 1.3);
    let w3 = sin(d3 * 26.0 - t * 1.75) * exp(-d3 * 2.2) * 0.5;
    return w1 + w2 + w3;
}

fn cr_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (1.6 * sc);

    let eps = 0.008;
    let h = cr_wave(p, t);
    let hx = cr_wave(p + vec2<f32>(eps, 0.0), t);
    let hy = cr_wave(p + vec2<f32>(0.0, eps), t);
    let n = normalize(vec3<f32>((h - hx) * 18.0 * inten, (h - hy) * 18.0 * inten, 1.0));

    let ldir = normalize(vec3<f32>(0.42, -0.58, 0.70));
    let diff = clamp(dot(n, ldir), 0.0, 1.0);
    let spec = pow(max(dot(n, normalize(ldir + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 32.0);

    let deep = vec3<f32>(0.06, 0.12, 0.26);
    let cobalt = vec3<f32>(0.15, 0.33, 0.72);
    let crest = vec3<f32>(0.76, 0.87, 0.96);

    var col = mix(deep, cobalt, diff * 0.75 + 0.15);
    col = col + crest * (smoothstep(0.42, 0.95, h * 0.5 + 0.5) * 0.22 + spec * 0.65) * inten;

    if (abs(params.hue_shift) > 0.0001) {
        col = cr_hue(col, params.hue_shift);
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
