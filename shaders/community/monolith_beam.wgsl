// monolith_beam.wgsl — Twilight Slate theme
// A monolithic architectural beam of calm light over a dark slate ground.
// Museum-grade Bauhaus minimalism: single vertical mass, soft edge falloff.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let aspect = frame.resolution.x / frame.resolution.y;
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);
    let t = frame.time * 0.15 * frame.speed;

    // Twilight Slate ground: #262A30
    var col = vec3<f32>(0.149, 0.165, 0.188);

    // Monolithic beam: centered vertical slab with soft horizontal falloff
    let beam_width = 0.18 + 0.02 * sin(t * 0.7);
    let beam_x = abs(p.x);
    let beam = smoothstep(beam_width, beam_width * 0.6, beam_x);

    // Vertical gradient within the beam (lighter at top)
    let vert_grad = smoothstep(-0.5, 0.5, p.y + 0.1 * sin(t * 0.3));
    let beam_col = mix(
        vec3<f32>(0.35, 0.38, 0.44),
        vec3<f32>(0.82, 0.85, 0.90),
        vert_grad
    );

    // Coral-vermilion accent line at beam edge (#D95F43)
    let accent = smoothstep(0.008, 0.0, abs(beam_x - beam_width)) * 0.6;
    let accent_col = vec3<f32>(0.851, 0.373, 0.263);

    col = mix(col, beam_col, beam * 0.85);
    col = mix(col, accent_col, accent * beam);

    // Subtle film grain
    let grain = hash21(position.xy + fract(t) * 100.0) * 0.025;
    col = col + (grain - 0.0125);

    return vec4<f32>(col, 1.0);
}
