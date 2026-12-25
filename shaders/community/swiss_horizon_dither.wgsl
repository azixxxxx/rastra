// swiss_horizon_dither.wgsl — Swiss International Style theme
// Horizontal horizon bands with ordered Bayer dithering.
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

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    let band_count = 8.0;
    let y_shift = uv.y + 0.02 * sin(t * 0.5);
    let band_idx = floor(y_shift * band_count);

    let tone = 0.3 + 0.5 * (band_idx / band_count) + 0.05 * sin(t + band_idx);

    // P2.8: resolution-independent dithering using normalized UV
    let dither = bayer4(uv * res * 0.5 * sc);
    let dithered_tone = select(0.0, 1.0, tone > dither);

    let dark_tone = vec3<f32>(0.20, 0.22, 0.25);
    let light_tone = vec3<f32>(0.88, 0.90, 0.92);
    var col = mix(dark_tone, light_tone, dithered_tone * 0.7 * inten + 0.15);

    // Swiss red accent hairline at horizon center
    let horizon_y = 0.5 + 0.01 * sin(t * 0.3);
    let accent = 1.0 - smoothstep(0.0, 0.002, abs(uv.y - horizon_y));
    col = mix(col, vec3<f32>(0.85, 0.15, 0.15), accent * 0.8);

    // Vertical hairline grid
    let v_grid = 1.0 - smoothstep(0.49, 0.5, abs(fract(uv.x * 12.0 * sc) - 0.5));
    col = mix(col, vec3<f32>(0.3, 0.3, 0.3), v_grid * 0.1);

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
