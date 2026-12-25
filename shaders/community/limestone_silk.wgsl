// limestone_silk.wgsl — Limestone Braun theme
// Flowing silk-like limestone waves in warm pastel tones.
// Calm horizontal strata with gentle sinusoidal drift.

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
    let t = frame.time * 0.1 * frame.speed;

    // Limestone Braun ground: #E8E3DA
    var col = vec3<f32>(0.910, 0.890, 0.855);

    // Layered silk waves — 4 horizontal strata
    for (var i: i32 = 0; i < 4; i++) {
        let fi = f32(i);
        let y_base = 0.2 + fi * 0.2;
        let wave = sin(uv.x * 6.0 + t * (0.5 + fi * 0.15) + fi * 1.7) * 0.04;
        let wave2 = sin(uv.x * 13.0 - t * 0.3 + fi * 2.3) * 0.015;
        let d = abs(uv.y - (y_base + wave + wave2));
        let band = smoothstep(0.06, 0.0, d);

        // Warm limestone tones, alternating light/dark
        let tone = mix(
            vec3<f32>(0.78, 0.72, 0.62),
            vec3<f32>(0.95, 0.92, 0.85),
            0.5 + 0.5 * sin(fi * 2.1 + t * 0.2)
        );
        col = mix(col, tone, band * 0.55);
    }

    // Burnt ochre accent hairline (#C86428)
    let accent_y = 0.5 + 0.08 * sin(uv.x * 3.0 + t * 0.4);
    let accent = smoothstep(0.003, 0.0, abs(uv.y - accent_y));
    col = mix(col, vec3<f32>(0.784, 0.392, 0.157), accent * 0.7);

    return vec4<f32>(col, 1.0);
}
