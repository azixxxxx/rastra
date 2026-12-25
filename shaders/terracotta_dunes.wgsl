// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Terracotta Dunes
// Wind-sculpted desert ridges lit in warm terracotta, sand, and dusk shadow.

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

fn tcd_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let s = frame.seed * 0.9;

    let sky_top = vec3<f32>(0.88, 0.74, 0.62);
    let sky_low = vec3<f32>(0.95, 0.88, 0.79);
    var col = mix(sky_top, sky_low, smoothstep(0.0, 0.55, uv.y));

    let sun_d = length((uv - vec2<f32>(0.26, 0.24)) * vec2<f32>(aspect, 1.0));
    col = col + vec3<f32>(1.0, 0.92, 0.78) * exp(-sun_d * 4.5) * 0.35 * inten;

    for (var i = 0; i < 6; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 6.0;
        let x = uv.x * aspect * sc * (1.2 + fi * 0.22) + t * 0.015 * (fi + 1.0) + par.x * (fi + 1.0) * 0.3;
        let w = sin(x * 1.9 + s + fi * 2.1) * 0.055 + cos(x * 0.85 - fi * 1.4) * 0.035;
        let ridge = 0.34 + fi * 0.105 + w + par.y * 0.25;
        let below = smoothstep(ridge - 0.003, ridge + 0.003, uv.y);

        let lit = vec3<f32>(0.87, 0.59, 0.43) * (1.0 - depth * 0.18);
        let shadow = vec3<f32>(0.42, 0.22, 0.16) * (0.95 - depth * 0.22);
        let slope = cos(x * 1.9 + s + fi * 2.1);
        let sand_ripples = sin(uv.y * 160.0 + x * 6.0) * 0.015 * depth * inten;
        let dune_col = mix(shadow, lit, smoothstep(-0.6, 0.8, slope)) + sand_ripples;

        let crest_hi = exp(-abs(uv.y - ridge) * 90.0) * 0.18 * inten;
        col = mix(col, dune_col + vec3<f32>(0.96, 0.82, 0.66) * crest_hi, below);
    }

    if (abs(params.hue_shift) > 0.0001) {
        col = tcd_hue(col, params.hue_shift);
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
