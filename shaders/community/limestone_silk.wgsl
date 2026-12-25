// limestone_silk.wgsl — Limestone Braun theme
// Flowing silk-like limestone waves in warm pastel tones.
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

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    // Limestone Braun ground: #E8E3DA
    var col = vec3<f32>(0.910, 0.890, 0.855);

    // Layered silk waves — 4 horizontal strata
    for (var i: i32 = 0; i < 4; i++) {
        let fi = f32(i);
        let y_base = 0.2 + fi * 0.2;
        let wave = sin(uv.x * 6.0 * sc + t * (0.5 + fi * 0.15) + fi * 1.7) * 0.04;
        let wave2 = sin(uv.x * 13.0 * sc - t * 0.3 + fi * 2.3) * 0.015;
        let d = abs(uv.y - (y_base + wave + wave2));
        // P2.8 fix: 1.0 - smoothstep(low, high, x)
        let band = 1.0 - smoothstep(0.0, 0.06, d);

        let tone = mix(
            vec3<f32>(0.78, 0.72, 0.62),
            vec3<f32>(0.95, 0.92, 0.85),
            0.5 + 0.5 * sin(fi * 2.1 + t * 0.2)
        );
        col = mix(col, tone, band * 0.55 * inten);
    }

    // Burnt ochre accent hairline (#C86428)
    let accent_y = 0.5 + 0.08 * sin(uv.x * 3.0 + t * 0.4);
    let accent = 1.0 - smoothstep(0.0, 0.003, abs(uv.y - accent_y));
    col = mix(col, vec3<f32>(0.784, 0.392, 0.157), accent * 0.7);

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
    let t = frame.time * max(params.speed, 0.0) * 0.1 + frame.seed;
    return vec4<f32>(shade(uv, t), 1.0);
}
