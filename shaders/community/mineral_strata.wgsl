// mineral_strata.wgsl — Mineral geological theme
// Horizontal geological strata layers in muted mineral tones.
// MITNC-1.0 — Bloodpaper Curated Community Shader.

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

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let inten = clamp(params.intensity, 0.0, 2.5);

    var col = vec3<f32>(0.25, 0.24, 0.22);

    for (var i: i32 = 0; i < 12; i++) {
        let fi = f32(i);
        let y_base = fi / 12.0;
        let thickness = 0.04 + 0.03 * hash21(vec2<f32>(fi, 1.0));

        let drift = sin(t * 0.2 + fi * 0.5) * 0.01;
        let y = uv.y + drift;

        let d = abs(y - y_base);
        let band = 1.0 - smoothstep(thickness * 0.5, thickness, d);

        let hue = hash21(vec2<f32>(fi, 7.0));
        var mineral: vec3<f32>;
        if hue < 0.25 {
            mineral = vec3<f32>(0.55, 0.40, 0.25);
        } else if hue < 0.5 {
            mineral = vec3<f32>(0.35, 0.30, 0.28);
        } else if hue < 0.75 {
            mineral = vec3<f32>(0.40, 0.42, 0.45);
        } else {
            mineral = vec3<f32>(0.50, 0.30, 0.22);
        }

        // P2.8: resolution-independent grain using UV
        let grain = hash21(floor(uv * res * 0.5) + fi * 17.0) * 0.08;
        mineral = mineral + (grain - 0.04);

        col = mix(col, mineral, band * 0.8 * inten);
    }

    let seam_y = fract(uv.y * 12.0 + t * 0.05);
    let seam = 1.0 - smoothstep(0.48, 0.5, abs(seam_y - 0.5));
    col = mix(col, vec3<f32>(0.70, 0.65, 0.55), seam * 0.3);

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
    let t = frame.time * max(params.speed, 0.0) + frame.seed;
    return vec4<f32>(shade(uv, t), 1.0);
}
