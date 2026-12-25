// blueprint_iso_grid.wgsl — Blueprint Fog theme
// Isometric architectural blueprint grid on cool fog ground.
// Precise drafting lines with slow rotational drift.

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
    let t = frame.time * 0.05 * frame.speed;

    // Blueprint Fog ground: #DDE4EC
    var col = vec3<f32>(0.867, 0.894, 0.925);

    // Isometric projection
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);
    let angle = 0.5236 + t * 0.02; // 30 degrees + slow drift
    let cos_a = cos(angle);
    let sin_a = sin(angle);
    let rot = vec2<f32>(
        p.x * cos_a - p.y * sin_a,
        p.x * sin_a + p.y * cos_a
    );

    // Isometric grid: two sets of parallel lines at 30° and 150°
    let grid_scale = 24.0;
    let g1 = abs(fract(rot.x * grid_scale) - 0.5);
    let g2 = abs(fract(rot.y * grid_scale) - 0.5);
    let line1 = smoothstep(0.48, 0.5, g1);
    let line2 = smoothstep(0.48, 0.5, g2);
    let grid = max(line1, line2) * 0.15;

    // Major grid lines every 4 cells
    let major1 = smoothstep(0.49, 0.5, abs(fract(rot.x * grid_scale * 0.25) - 0.5));
    let major2 = smoothstep(0.49, 0.5, abs(fract(rot.y * grid_scale * 0.25) - 0.5));
    let major = max(major1, major2) * 0.25;

    // Blueprint cobalt lines (#2653B8)
    let line_col = vec3<f32>(0.149, 0.325, 0.722);
    col = mix(col, line_col, grid + major);

    // Center registration crosshair
    let cross_h = smoothstep(0.002, 0.0, abs(p.y)) * smoothstep(0.1, 0.08, abs(p.x));
    let cross_v = smoothstep(0.002, 0.0, abs(p.x)) * smoothstep(0.1, 0.08, abs(p.y));
    col = mix(col, line_col, (cross_h + cross_v) * 0.5);

    return vec4<f32>(col, 1.0);
}
