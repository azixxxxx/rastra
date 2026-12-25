// bauhaus_kinetic_planes.wgsl — Bauhaus primary theme
// Kinetic geometric planes in primary Bauhaus colors.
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

fn rect_sd(p: vec2<f32>, center: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let d = abs(p - center) - half_size;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

fn circle_sd(p: vec2<f32>, center: vec2<f32>, radius: f32) -> f32 {
    return length(p - center) - radius;
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    var col = vec3<f32>(0.96, 0.94, 0.90);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc;

    // Rotating red rectangle (Bauhaus vermilion #E04A2F)
    let angle1 = t * 0.3;
    let cos1 = cos(angle1);
    let sin1 = sin(angle1);
    let rp = vec2<f32>(p.x * cos1 - p.y * sin1, p.x * sin1 + p.y * cos1);
    let d_rect = rect_sd(rp, vec2<f32>(-0.15, 0.0), vec2<f32>(0.2, 0.3));
    let rect_mask = 1.0 - smoothstep(-0.005, 0.005, d_rect);
    col = mix(col, vec3<f32>(0.878, 0.290, 0.184), rect_mask * 0.85 * inten);

    // Blue circle (Bauhaus cobalt #2653B8)
    let circle_center = vec2<f32>(0.2 + 0.05 * sin(t * 0.5), 0.1 * cos(t * 0.4));
    let d_circle = circle_sd(p, circle_center, 0.18);
    let circle_mask = 1.0 - smoothstep(-0.005, 0.005, d_circle);
    col = mix(col, vec3<f32>(0.149, 0.325, 0.722), circle_mask * 0.85 * inten);

    // Yellow bar (Bauhaus yellow #E8B931)
    let bar_y = -0.3 + 0.03 * sin(t * 0.6);
    let d_bar = rect_sd(p, vec2<f32>(0.0, bar_y), vec2<f32>(0.35, 0.04));
    let bar_mask = 1.0 - smoothstep(-0.005, 0.005, d_bar);
    col = mix(col, vec3<f32>(0.910, 0.725, 0.192), bar_mask * 0.85 * inten);

    // Black hairline grid overlay
    let grid_x = 1.0 - smoothstep(0.48, 0.5, abs(fract(p.x * 8.0) - 0.5));
    let grid_y = 1.0 - smoothstep(0.48, 0.5, abs(fract(p.y * 8.0) - 0.5));
    col = mix(col, vec3<f32>(0.1, 0.1, 0.1), (grid_x + grid_y) * 0.08);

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
