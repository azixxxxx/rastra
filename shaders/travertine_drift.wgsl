// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Travertine Drift
// Sedimentary cut-stone bands drifting softly in warm sand and umber tones.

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

fn td_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn td_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(td_hash(i), td_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(td_hash(i + vec2<f32>(0.0, 1.0)), td_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn td_fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 4; i = i + 1) {
        v = v + a * td_noise(p);
        p = p * 2.03 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return v;
}

fn td_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (1.8 * sc) + par;

    let warp = td_fbm(vec2<f32>(p.x * 1.4 + t * 0.03 + frame.seed * 0.5, p.y * 3.8));
    let strata = sin((p.y * 14.0 + warp * 4.2 + t * 0.08)) * 0.5 + 0.5;
    let pores = td_noise(vec2<f32>(p.x * 46.0, p.y * 12.0 + warp * 2.0));
    let vein = smoothstep(0.72, 0.96, sin(p.y * 28.0 + warp * 7.5)) * 0.35;

    let cream = vec3<f32>(0.91, 0.88, 0.82);
    let sand = vec3<f32>(0.78, 0.72, 0.63);
    let umber = vec3<f32>(0.53, 0.46, 0.38);

    var col = mix(sand, cream, strata);
    col = mix(col, umber, vein * inten);
    col = col - vec3<f32>(0.045, 0.04, 0.035) * smoothstep(0.72, 0.96, pores) * inten;

    let light = 0.88 + 0.14 * (1.0 - uv.y) + 0.06 * sin(p.x * 2.0);
    col = col * light;

    if (abs(params.hue_shift) > 0.0001) {
        col = td_hue(col, params.hue_shift);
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
