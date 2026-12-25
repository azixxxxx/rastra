// swiss_horizon_dither.wgsl — Swiss International Style theme
// Horizontal horizon bands with ordered Bayer dithering.
// Precise Swiss grid aesthetic with calm tonal transitions.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;

fn bayer4(p: vec2<f32>) -> f32 {
    let x = i32(p.x) % 4;
    let y = i32(p.y) % 4;
    let idx = y * 4 + x;
    let matrix = array<f32, 16>(
        0.0,  8.0,  2.0, 10.0,
        12.0, 4.0, 14.0,  6.0,
        3.0, 11.0,  1.0,  9.0,
        15.0, 7.0, 13.0,  5.0
    );
    return matrix[idx] / 16.0;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let t = frame.time * 0.1 * frame.speed;

    // Swiss off-white ground
    var col = vec3<f32>(0.95, 0.95, 0.95);

    // Horizontal horizon bands with slow vertical drift
    let band_count = 8.0;
    let y_shift = uv.y + 0.02 * sin(t * 0.5);
    let band_idx = floor(y_shift * band_count);
    let band_f = fract(y_shift * band_count);

    // Tonal value per band (gradient from dark top to light bottom)
    let tone = 0.3 + 0.5 * (band_idx / band_count) + 0.05 * sin(t + band_idx);

    // Bayer 4x4 ordered dithering
    let pixel = floor(position.xy);
    let dither = bayer4(pixel);
    let dithered_tone = select(0.0, 1.0, tone > dither);

    // Mix between two neutral tones based on dithered value
    let dark_tone = vec3<f32>(0.20, 0.22, 0.25);
    let light_tone = vec3<f32>(0.88, 0.90, 0.92);
    col = mix(dark_tone, light_tone, dithered_tone * 0.7 + 0.15);

    // Swiss red accent hairline at horizon center (#FF0000 muted)
    let horizon_y = 0.5 + 0.01 * sin(t * 0.3);
    let accent = smoothstep(0.002, 0.0, abs(uv.y - horizon_y));
    col = mix(col, vec3<f32>(0.85, 0.15, 0.15), accent * 0.8);

    // Vertical hairline grid (Swiss grid system)
    let v_grid = smoothstep(0.001, 0.0, abs(fract(uv.x * 12.0) - 0.5) - 0.49);
    col = mix(col, vec3<f32>(0.3, 0.3, 0.3), v_grid * 0.1);

    return vec4<f32>(col, 1.0);
}
