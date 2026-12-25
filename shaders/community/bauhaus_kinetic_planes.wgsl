// bauhaus_kinetic_planes.wgsl — Bauhaus primary theme
// Kinetic geometric planes in primary Bauhaus colors.
// Rectangles and circles in slow rotational motion.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;

fn rect_sd(p: vec2<f32>, center: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let d = abs(p - center) - half_size;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

fn circle_sd(p: vec2<f32>, center: vec2<f32>, radius: f32) -> f32 {
    return length(p - center) - radius;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let aspect = frame.resolution.x / frame.resolution.y;
    let t = frame.time * 0.2 * frame.speed;

    // Warm off-white ground
    var col = vec3<f32>(0.96, 0.94, 0.90);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);

    // Rotating red rectangle (Bauhaus vermilion #E04A2F)
    let angle1 = t * 0.3;
    let cos1 = cos(angle1);
    let sin1 = sin(angle1);
    let rp = vec2<f32>(p.x * cos1 - p.y * sin1, p.x * sin1 + p.y * cos1);
    let d_rect = rect_sd(rp, vec2<f32>(-0.15, 0.0), vec2<f32>(0.2, 0.3));
    let rect_mask = smoothstep(0.005, -0.005, d_rect);
    col = mix(col, vec3<f32>(0.878, 0.290, 0.184), rect_mask * 0.85);

    // Blue circle (Bauhaus cobalt #2653B8)
    let circle_center = vec2<f32>(0.2 + 0.05 * sin(t * 0.5), 0.1 * cos(t * 0.4));
    let d_circle = circle_sd(p, circle_center, 0.18);
    let circle_mask = smoothstep(0.005, -0.005, d_circle);
    col = mix(col, vec3<f32>(0.149, 0.325, 0.722), circle_mask * 0.85);

    // Yellow bar (Bauhaus yellow #E8B931)
    let bar_y = -0.3 + 0.03 * sin(t * 0.6);
    let d_bar = rect_sd(p, vec2<f32>(0.0, bar_y), vec2<f32>(0.35, 0.04));
    let bar_mask = smoothstep(0.005, -0.005, d_bar);
    col = mix(col, vec3<f32>(0.910, 0.725, 0.192), bar_mask * 0.85);

    // Black hairline grid overlay
    let grid_x = smoothstep(0.002, 0.0, abs(fract(p.x * 8.0) - 0.5) - 0.48);
    let grid_y = smoothstep(0.002, 0.0, abs(fract(p.y * 8.0) - 0.5) - 0.48);
    col = mix(col, vec3<f32>(0.1, 0.1, 0.1), (grid_x + grid_y) * 0.08);

    return vec4<f32>(col, 1.0);
}
