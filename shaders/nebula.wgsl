// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Nebula
// Deep cosmic dust veil with restrained slate-indigo, rose-copper, and soft starfield.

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

fn nb_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453123);
}

fn nb_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(nb_hash(i), nb_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(nb_hash(i + vec2<f32>(0.0, 1.0)), nb_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn nb_fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 5; i = i + 1) {
        v = v + a * nb_noise(p);
        p = vec2<f32>(p.x * 1.85 - p.y * 0.65, p.x * 0.65 + p.y * 1.85) + vec2<f32>(5.2, 1.3);
        a = a * 0.5;
    }
    return v;
}

fn nb_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (2.1 * sc) + par;

    let s = frame.seed * 0.61;
    let drift = vec2<f32>(t * 0.04, -t * 0.025);
    let q = vec2<f32>(nb_fbm(p + drift + vec2<f32>(s, 0.0)), nb_fbm(p - drift + vec2<f32>(3.1, 1.7)));
    let f = nb_fbm(p + q * 1.45 + vec2<f32>(0.0, t * 0.02));
    let dust = smoothstep(0.28, 0.88, f);
    let core = exp(-length(p * vec2<f32>(0.85, 1.25)) * 1.15);

    let void_col = vec3<f32>(0.032, 0.038, 0.056);
    let indigo = vec3<f32>(0.15, 0.21, 0.36);
    let slate_blue = vec3<f32>(0.24, 0.42, 0.58);
    let copper = vec3<f32>(0.76, 0.34, 0.26);

    var col = mix(void_col, indigo, dust * 0.9);
    col = col + slate_blue * pow(max(f, 0.0), 2.1) * 0.52 * inten;
    col = col + copper * smoothstep(0.45, 0.85, q.x) * core * 0.48 * inten;

    let star_cell = floor(uv * vec2<f32>(180.0 * aspect, 180.0));
    let star_h = nb_hash(star_cell);
    let star_f = fract(uv * vec2<f32>(180.0 * aspect, 180.0)) - vec2<f32>(0.5, 0.5);
    let twinkle = 0.65 + 0.35 * sin(t * 1.5 + star_h * 40.0);
    let star = step(0.992, star_h) * (1.0 - smoothstep(0.0, 0.26, length(star_f))) * twinkle;
    col = col + vec3<f32>(0.92, 0.94, 0.98) * star * 0.85;

    if (abs(params.hue_shift) > 0.0001) {
        col = nb_hue(col, params.hue_shift);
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
