// celadon_dew_ripples.wgsl — Celadon Sage theme
// Concentric dew ripples spreading across a celadon sage surface.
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
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    // Celadon Sage ground: #DFE5DF
    var col = vec3<f32>(0.875, 0.898, 0.875);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc;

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

    let dew = smoothstep(0.1, 0.4, ripple);
    let dew_col = vec3<f32>(0.95, 0.97, 0.95);
    col = mix(col, dew_col, dew * 0.6 * inten);

    let trough = smoothstep(-0.1, -0.3, ripple);
    col = mix(col, vec3<f32>(0.72, 0.76, 0.72), trough * 0.3);

    // Muted brass accent ring (#B8A236)
    let ring_d = abs(length(p) - 0.35 - 0.02 * sin(t * 0.5));
    let ring = 1.0 - smoothstep(0.0, 0.005, ring_d);
    col = mix(col, vec3<f32>(0.722, 0.635, 0.212), ring * 0.5);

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
