// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Glass Prism
// Fluted architectural glass ribs casting gentle spectral dispersion across pale mist.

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

fn gp_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
    let ang = shift * 6.2831853;
    let k = vec3<f32>(0.57735027, 0.57735027, 0.57735027);
    let cs = cos(ang);
    return c * cs + cross(k, c) * sin(ang) + k * dot(k, c) * (1.0 - cs);
}

fn gp_band(u: f32, t: f32) -> f32 {
    let w1 = exp(-pow(abs(u - (0.38 + 0.14 * sin(t * 0.25))) * 5.2, 1.8));
    let w2 = exp(-pow(abs(u - (0.64 + 0.12 * cos(t * 0.19))) * 4.5, 1.8));
    return w1 + w2 * 0.75;
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.06;

    let flutes = 18.0 * sc;
    let fx = fract(uv.x * flutes + par.x * 4.0) - 0.5;
    let refract = sin(fx * 3.1415926) * 0.055;
    let base_u = uv.x * aspect * 0.65 + refract + par.x;
    let diag = base_u * 0.72 + uv.y * 0.42 + frame.seed * 0.1;

    let r = gp_band(diag - 0.022 * inten, t);
    let g = gp_band(diag, t);
    let b = gp_band(diag + 0.022 * inten, t);

    let glass_bg = mix(vec3<f32>(0.88, 0.90, 0.92), vec3<f32>(0.76, 0.80, 0.85), uv.y);
    let edge_spec = smoothstep(0.38, 0.5, abs(fx)) * 0.12;
    let shadow = smoothstep(-0.5, 0.0, fx) * 0.06;

    let spec_tint = vec3<f32>(r * 0.95, g * 0.92, b * 1.02) * 0.34 * inten;
    var col = glass_bg - vec3<f32>(shadow) + vec3<f32>(edge_spec) + spec_tint;

    let sheen = exp(-pow(abs(uv.y - (0.32 + 0.1 * sin(t * 0.18))) * 6.0, 1.8)) * 0.14;
    col = col + vec3<f32>(0.98, 0.99, 1.0) * sheen;

    if (abs(params.hue_shift) > 0.0001) {
        col = gp_hue(col, params.hue_shift);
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
