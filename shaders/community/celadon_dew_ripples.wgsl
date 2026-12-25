// celadon_dew_ripples.wgsl — Celadon Sage theme
// Concentric dew ripples spreading across a celadon sage surface.
// Calm radial waves with soft interference patterns.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let aspect = frame.resolution.x / frame.resolution.y;
    let t = frame.time * 0.3 * frame.speed;

    // Celadon Sage ground: #DFE5DF
    var col = vec3<f32>(0.875, 0.898, 0.875);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);

    // Three ripple sources at fixed architectural positions
    var ripple: f32 = 0.0;
    let sources = array<vec2<f32>, 3>(
        vec2<f32>(-0.3, -0.2),
        vec2<f32>(0.25, 0.15),
        vec2<f32>(0.0, 0.35)
    );

    for (var i: i32 = 0; i < 3; i++) {
        let d = length(p - sources[i]);
        let phase = d * 20.0 - t * (1.0 + f32(i) * 0.3);
        let wave = sin(phase) * exp(-d * 3.0);
        ripple = ripple + wave * 0.3;
    }

    // Dew highlight: brighten ripple peaks
    let dew = smoothstep(0.1, 0.4, ripple);
    let dew_col = vec3<f32>(0.95, 0.97, 0.95);
    col = mix(col, dew_col, dew * 0.6);

    // Shadow troughs
    let trough = smoothstep(-0.1, -0.3, ripple);
    col = mix(col, vec3<f32>(0.72, 0.76, 0.72), trough * 0.3);

    // Muted brass accent ring (#B8A236)
    let ring_d = abs(length(p) - 0.35 - 0.02 * sin(t * 0.5));
    let ring = smoothstep(0.005, 0.0, ring_d);
    col = mix(col, vec3<f32>(0.722, 0.635, 0.212), ring * 0.5);

    return vec4<f32>(col, 1.0);
}
