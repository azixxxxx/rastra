// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Aurora
// Twilight Slate ground with flowing glacial aurora curtains and subtle horizon haze.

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

fn au_hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn au_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = au_hash(i);
    let b = au_hash(i + vec2<f32>(1.0, 0.0));
    let c = au_hash(i + vec2<f32>(0.0, 1.0));
    let d = au_hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn au_fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 4; i = i + 1) {
        val = val + amp * au_noise(p);
        p = vec2<f32>(p.x * 1.9 + p.y * 0.6, -p.x * 0.6 + p.y * 1.9) + vec2<f32>(7.1, 3.7);
        amp = amp * 0.5;
    }
    return val;
}

fn au_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.05;
    let p = vec2<f32>((uv.x - 0.5) * aspect, 0.5 - uv.y) * sc + par;

    let sky_top = vec3<f32>(0.045, 0.062, 0.095);
    let sky_mid = vec3<f32>(0.095, 0.125, 0.165);
    let sky_low = vec3<f32>(0.145, 0.172, 0.202);
    var col = mix(sky_low, sky_mid, smoothstep(0.0, 0.55, 1.0 - uv.y));
    col = mix(col, sky_top, smoothstep(0.45, 1.0, 1.0 - uv.y));

    let s = frame.seed * 0.37;
    let drift = t * 0.18 + s;

    let w1 = au_fbm(vec2<f32>(p.x * 1.4 + drift, p.y * 0.9 - drift * 0.25));
    let w2 = au_fbm(vec2<f32>(p.x * 2.2 - drift * 0.6, p.y * 1.3 + w1 * 1.4));
    let band1_y = 0.08 + 0.16 * sin(p.x * 1.8 + t * 0.22 + w1 * 2.4);
    let curtain1 = exp(-pow(abs(p.y - band1_y) * 5.2, 1.5)) * smoothstep(0.18, 0.85, w2);

    let band2_y = 0.18 + 0.14 * cos(p.x * 1.35 - t * 0.16 + w2 * 2.1);
    let curtain2 = exp(-pow(abs(p.y - band2_y) * 4.4, 1.6)) * smoothstep(0.22, 0.82, w1);

    let rays = 0.65 + 0.35 * sin(p.x * 24.0 + w1 * 14.0 + t * 0.35);
    let jade = vec3<f32>(0.18, 0.78, 0.68);
    let slate_teal = vec3<f32>(0.24, 0.56, 0.74);
    let coral_edge = vec3<f32>(0.85, 0.37, 0.26);

    let glow = (jade * curtain1 * 0.95 + slate_teal * curtain2 * 0.75) * rays
        + coral_edge * pow(max(curtain1 * curtain2, 0.0), 1.35) * 0.55;
    let horizon = exp(-abs(uv.y - 0.82) * 8.0) * vec3<f32>(0.12, 0.18, 0.22);

    col = col + glow * (0.85 * inten) + horizon * 0.45;
    let vig = 1.0 - smoothstep(0.45, 1.25, length((uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.15, 1.0)));
    col = col * (0.78 + 0.22 * vig);
    if (abs(params.hue_shift) > 0.0001) {
        col = au_hue(col, params.hue_shift);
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
