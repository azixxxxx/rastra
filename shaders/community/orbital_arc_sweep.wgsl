// orbital_arc_sweep.wgsl — Orbital mechanics theme
// Sweeping orbital arcs with trailing light trails.
// Precise elliptical orbits with calm rotational motion.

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
    let t = frame.time * 0.25 * frame.speed;

    // Deep space slate ground
    var col = vec3<f32>(0.10, 0.11, 0.14);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5);

    // Three orbital arcs at different radii and speeds
    for (var i: i32 = 0; i < 3; i++) {
        let fi = f32(i);
        let radius = 0.15 + fi * 0.12;
        let speed = 0.5 + fi * 0.3;
        let angle_offset = fi * 2.094; // 120 degrees apart

        let d = length(p);
        let angle = atan2(p.y, p.x);

        // Orbital ring
        let ring = smoothstep(0.003, 0.0, abs(d - radius));

        // Sweeping arc: bright segment rotating around the ring
        let sweep_angle = t * speed + angle_offset;
        var angle_diff = angle - sweep_angle;
        // Normalize to [-PI, PI]
        angle_diff = atan2(sin(angle_diff), cos(angle_diff));
        let arc = smoothstep(0.8, 0.0, abs(angle_diff)) * ring;

        // Trail: fading tail behind the sweep
        let trail_angle = angle_diff + 0.5;
        let trail = smoothstep(1.2, 0.0, abs(trail_angle)) * ring * 0.4;

        // Orbital body: bright dot at the sweep position
        let body_pos = vec2<f32>(cos(sweep_angle), sin(sweep_angle)) * radius;
        let body_d = length(p - body_pos);
        let body = smoothstep(0.02, 0.0, body_d);

        // Color per orbit: cool slate, warm sand, muted teal
        var orbit_col: vec3<f32>;
        if i == 0 {
            orbit_col = vec3<f32>(0.55, 0.62, 0.72);
        } else if i == 1 {
            orbit_col = vec3<f32>(0.82, 0.72, 0.55);
        } else {
            orbit_col = vec3<f32>(0.45, 0.65, 0.62);
        }

        col = col + orbit_col * (ring * 0.15 + arc * 0.6 + trail * 0.3 + body * 0.9);
    }

    // Central mass: soft radial gradient
    let center_d = length(p);
    let center_glow = smoothstep(0.08, 0.0, center_d) * 0.3;
    col = col + vec3<f32>(0.9, 0.85, 0.75) * center_glow;

    return vec4<f32>(col, 1.0);
}
