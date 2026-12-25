// alpine_mist_layers.wgsl — Morning Mist theme
// Layered alpine mist drifting across cool morning tones.
// Soft horizontal bands with slow parallax drift.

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
    let t = frame.time * 0.08 * frame.speed;

    // Morning Mist ground: #ECEEF0
    var col = vec3<f32>(0.925, 0.933, 0.941);

    // 5 drifting mist layers with parallax
    for (var i: i32 = 0; i < 5; i++) {
        let fi = f32(i);
        let depth = fi / 5.0;
        let drift = t * (0.3 + depth * 0.7);
        let y_center = 0.15 + depth * 0.7;

        let n = noise22(vec2<f32>(uv.x * 3.0 + drift, fi * 10.0 + t * 0.1));
        let y_offset = (n - 0.5) * 0.12;
        let d = abs(uv.y - (y_center + y_offset));
        let band = smoothstep(0.18, 0.0, d) * (0.3 + depth * 0.4);

        let mist_col = mix(
            vec3<f32>(0.82, 0.85, 0.88),
            vec3<f32>(0.97, 0.98, 0.99),
            n
        );
        col = mix(col, mist_col, band);
    }

    // Bauhaus vermilion accent dot (#E04A2F) — single small square
    let accent_pos = vec2<f32>(0.85 + 0.02 * sin(t), 0.15);
    let accent_d = length((uv - accent_pos) * vec2<f32>(frame.resolution.x / frame.resolution.y, 1.0));
    let accent = smoothstep(0.012, 0.008, accent_d);
    col = mix(col, vec3<f32>(0.878, 0.290, 0.184), accent);

    return vec4<f32>(col, 1.0);
}
