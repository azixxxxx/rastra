// blueprint_iso_grid.wgsl — Blueprint Fog theme
// Isometric architectural blueprint grid on cool fog ground.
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

    // Blueprint Fog ground: #DDE4EC
    var col = vec3<f32>(0.867, 0.894, 0.925);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc;
    let angle = 0.5236 + t * 0.02;
    let cos_a = cos(angle);
    let sin_a = sin(angle);
    let rot = vec2<f32>(
        p.x * cos_a - p.y * sin_a,
        p.x * sin_a + p.y * cos_a
    );

    let grid_scale = 24.0;
    let g1 = abs(fract(rot.x * grid_scale) - 0.5);
    let g2 = abs(fract(rot.y * grid_scale) - 0.5);
    let line1 = smoothstep(0.48, 0.5, g1);
    let line2 = smoothstep(0.48, 0.5, g2);
    let grid = max(line1, line2) * 0.15;

    let major1 = smoothstep(0.49, 0.5, abs(fract(rot.x * grid_scale * 0.25) - 0.5));
    let major2 = smoothstep(0.49, 0.5, abs(fract(rot.y * grid_scale * 0.25) - 0.5));
    let major = max(major1, major2) * 0.25;

    let line_col = vec3<f32>(0.149, 0.325, 0.722);
    col = mix(col, line_col, (grid + major) * inten);

    // Center registration crosshair
    let cross_h = (1.0 - smoothstep(0.0, 0.002, abs(p.y))) * (1.0 - smoothstep(0.08, 0.1, abs(p.x)));
    let cross_v = (1.0 - smoothstep(0.0, 0.002, abs(p.x))) * (1.0 - smoothstep(0.08, 0.1, abs(p.y)));
    col = mix(col, line_col, (cross_h + cross_v) * 0.5);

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
