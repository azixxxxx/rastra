// orbital_arc_sweep.wgsl — Orbital mechanics theme
// Sweeping orbital arcs with trailing light trails.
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

    var col = vec3<f32>(0.10, 0.11, 0.14);

    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc;

    for (var i: i32 = 0; i < 3; i++) {
        let fi = f32(i);
        let radius = (0.15 + fi * 0.12) * sc;
        let speed = 0.5 + fi * 0.3;
        let angle_offset = fi * 2.094;

        let d = length(p);
        let angle = atan2(p.y, p.x);

        let ring = 1.0 - smoothstep(0.0, 0.003, abs(d - radius));

        let sweep_angle = t * speed + angle_offset;
        var angle_diff = angle - sweep_angle;
        angle_diff = atan2(sin(angle_diff), cos(angle_diff));
        let arc = (1.0 - smoothstep(0.0, 0.8, abs(angle_diff))) * ring;

        let trail_angle = angle_diff + 0.5;
        let trail = (1.0 - smoothstep(0.0, 1.2, abs(trail_angle))) * ring * 0.4;

        let body_pos = vec2<f32>(cos(sweep_angle), sin(sweep_angle)) * radius;
        let body_d = length(p - body_pos);
        let body = 1.0 - smoothstep(0.0, 0.02, body_d);

        var orbit_col: vec3<f32>;
        if i == 0 {
            orbit_col = vec3<f32>(0.55, 0.62, 0.72);
        } else if i == 1 {
            orbit_col = vec3<f32>(0.82, 0.72, 0.55);
        } else {
            orbit_col = vec3<f32>(0.45, 0.65, 0.62);
        }

        col = col + orbit_col * (ring * 0.15 + arc * 0.6 + trail * 0.3 + body * 0.9) * inten;
    }

    let center_d = length(p);
    let center_glow = (1.0 - smoothstep(0.0, 0.08, center_d)) * 0.3;
    col = col + vec3<f32>(0.9, 0.85, 0.75) * center_glow;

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
