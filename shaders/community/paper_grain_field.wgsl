// paper_grain_field.wgsl — Paper texture theme
// Fine paper grain fiber field with subtle tonal variation.
// Tactile analog texture with very slow ambient drift.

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

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let t = frame.time * 0.02 * frame.speed;

    // Warm paper base: #F5F0E8
    var col = vec3<f32>(0.961, 0.941, 0.910);

    let p = position.xy;

    // Multi-scale paper fiber grain
    let grain1 = noise22(p * 0.8 + vec2<f32>(t * 2.0, 0.0)) * 0.5;
    let grain2 = noise22(p * 2.3 + vec2<f32>(0.0, t * 1.5)) * 0.3;
    let grain3 = hash21(floor(p * 1.5)) * 0.2;
    let fiber = grain1 + grain2 + grain3;

    // Apply grain as subtle luminance variation
    col = col * (0.92 + fiber * 0.16);

    // Large-scale tonal clouds (paper formation)
    let cloud = noise22(uv * 3.0 + vec2<f32>(t * 0.3, t * 0.2));
    col = col * (0.96 + cloud * 0.08);

    // Occasional darker fiber flecks
    let fleck = smoothstep(0.85, 0.95, hash21(floor(p * 0.3)));
    col = mix(col, vec3<f32>(0.75, 0.70, 0.60), fleck * 0.15);

    // Deckled edge darkening at borders
    let edge_x = smoothstep(0.0, 0.03, uv.x) * smoothstep(1.0, 0.97, uv.x);
    let edge_y = smoothstep(0.0, 0.03, uv.y) * smoothstep(1.0, 0.97, uv.y);
    let edge = edge_x * edge_y;
    col = mix(col * 0.85, col, edge);

    return vec4<f32>(col, 1.0);
}
