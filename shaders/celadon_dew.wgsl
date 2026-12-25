// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Celadon Dew
// Quiet Celadon Sage ceramic wash with refracted morning dew rings and brass glint.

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

fn cd_hash2(p: vec2<f32>) -> vec2<f32> {
    let n = vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)));
    return fract(sin(n) * 43758.5453);
}

fn cd_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (3.2 * sc) + par;

    let bg_a = vec3<f32>(0.84, 0.87, 0.84);
    let bg_b = vec3<f32>(0.70, 0.76, 0.71);
    let brass = vec3<f32>(0.72, 0.635, 0.212);
    var col = mix(bg_a, bg_b, clamp(uv.y * 0.85 + 0.1 * sin(p.x + t * 0.15), 0.0, 1.0));

    let cell = floor(p);
    let f = fract(p);
    var rim_acc = 0.0;
    var core_acc = 0.0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = cd_hash2(cell + g + vec2<f32>(frame.seed * 0.3, 0.0));
            let anim = 0.5 + 0.42 * sin(t * 0.35 + o * 6.2831853);
            let d = length(g + anim - f);
            let rad = 0.14 + 0.16 * fract(o.x * 7.13);
            rim_acc = rim_acc + exp(-abs(d - rad) * 28.0);
            core_acc = core_acc + (1.0 - smoothstep(rad * 0.25, rad, d)) * 0.35;
        }
    }

    let glaze = sin(p.x * 1.1 + p.y * 0.7 + t * 0.2) * 0.04;
    col = col + vec3<f32>(glaze, glaze * 1.1, glaze * 0.9);
    col = col + vec3<f32>(0.97, 0.99, 0.96) * clamp(rim_acc * 0.28, 0.0, 0.55) * inten;
    col = mix(col, bg_b * 0.88, clamp(core_acc * 0.45, 0.0, 0.45));
    col = col + brass * clamp(rim_acc * 0.08, 0.0, 0.22) * inten;

    if (abs(params.hue_shift) > 0.0001) {
        col = cd_hue(col, params.hue_shift);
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
