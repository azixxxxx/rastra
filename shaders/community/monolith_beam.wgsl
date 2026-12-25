// monolith_beam.wgsl — Twilight Slate theme
// A monolithic architectural beam of calm light over a dark slate ground.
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
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc;

    // Twilight Slate ground: #262A30
    var col = vec3<f32>(0.149, 0.165, 0.188);

    // Monolithic beam: centered vertical slab with soft horizontal falloff
    let beam_width = (0.18 + 0.02 * sin(t * 0.7)) * sc;
    let beam_x = abs(p.x);
    // P2.8 fix: 1.0 - smoothstep(low, high, x) instead of smoothstep(high, low, x)
    let beam = 1.0 - smoothstep(beam_width * 0.6, beam_width, beam_x);

    // Vertical gradient within the beam (lighter at top)
    let vert_grad = smoothstep(-0.5, 0.5, p.y + 0.1 * sin(t * 0.3));
    let beam_col = mix(
        vec3<f32>(0.35, 0.38, 0.44),
        vec3<f32>(0.82, 0.85, 0.90),
        vert_grad
    );

    // Coral-vermilion accent line at beam edge (#D95F43)
    let accent = (1.0 - smoothstep(0.0, 0.008, abs(beam_x - beam_width))) * 0.6;
    let accent_col = vec3<f32>(0.851, 0.373, 0.263);

    col = mix(col, beam_col, beam * 0.85 * inten);
    col = mix(col, accent_col, accent * beam);

    // Subtle film grain
    let grain = hash21(uv * res + fract(t) * 100.0) * 0.025;
    col = col + (grain - 0.0125);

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
    let t = frame.time * max(params.speed, 0.0) * 0.15 + frame.seed;
    return vec4<f32>(shade(uv, t), 1.0);
}
