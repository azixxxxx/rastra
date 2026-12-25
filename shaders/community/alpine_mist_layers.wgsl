// alpine_mist_layers.wgsl — Morning Mist theme
// Layered alpine mist drifting across cool morning tones.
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
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    // Morning Mist ground: #ECEEF0
    var col = vec3<f32>(0.925, 0.933, 0.941);

    // 5 drifting mist layers with parallax
    for (var i: i32 = 0; i < 5; i++) {
        let fi = f32(i);
        let depth = fi / 5.0;
        let drift = t * (0.3 + depth * 0.7);
        let y_center = 0.15 + depth * 0.7;

        let n = noise22(vec2<f32>(uv.x * 3.0 * sc + drift, fi * 10.0 + t * 0.1));
        let y_offset = (n - 0.5) * 0.12;
        let d = abs(uv.y - (y_center + y_offset));
        let band = (1.0 - smoothstep(0.0, 0.18, d)) * (0.3 + depth * 0.4);

        let mist_col = mix(
            vec3<f32>(0.82, 0.85, 0.88),
            vec3<f32>(0.97, 0.98, 0.99),
            n
        );
        col = mix(col, mist_col, band * inten);
    }

    // Bauhaus vermilion accent dot (#E04A2F)
    let aspect = frame.resolution.x / max(frame.resolution.y, 1.0);
    let accent_pos = vec2<f32>(0.85 + 0.02 * sin(t), 0.15);
    let accent_d = length((uv - accent_pos) * vec2<f32>(aspect, 1.0));
    let accent = 1.0 - smoothstep(0.008, 0.012, accent_d);
    col = mix(col, vec3<f32>(0.878, 0.290, 0.184), accent);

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
