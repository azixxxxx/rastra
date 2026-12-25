// paper_grain_field.wgsl — Paper texture theme
// Fine paper grain fiber field with subtle tonal variation.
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

fn noise22(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let sc = max(params.scale, 0.25);

    // Warm paper base: #F5F0E8
    var col = vec3<f32>(0.961, 0.941, 0.910);

    // P2.8: resolution-independent — use normalized UV scaled by resolution
    let p = uv * res * 0.5 * sc;

    let grain1 = noise22(p * 0.8 + vec2<f32>(t * 2.0, 0.0)) * 0.5;
    let grain2 = noise22(p * 2.3 + vec2<f32>(0.0, t * 1.5)) * 0.3;
    let grain3 = hash21(floor(p * 1.5)) * 0.2;
    let fiber = grain1 + grain2 + grain3;

    col = col * (0.92 + fiber * 0.16);

    let cloud = noise22(uv * 3.0 * sc + vec2<f32>(t * 0.3, t * 0.2));
    col = col * (0.96 + cloud * 0.08);

    let fleck = smoothstep(0.85, 0.95, hash21(floor(p * 0.3)));
    col = mix(col, vec3<f32>(0.75, 0.70, 0.60), fleck * 0.15);

    // Deckled edge darkening at borders
    let edge_x = smoothstep(0.0, 0.03, uv.x) * (1.0 - smoothstep(0.97, 1.0, uv.x));
    let edge_y = smoothstep(0.0, 0.03, uv.y) * (1.0 - smoothstep(0.97, 1.0, uv.y));
    let edge = edge_x * edge_y;
    col = mix(col * 0.85, col, edge);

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
