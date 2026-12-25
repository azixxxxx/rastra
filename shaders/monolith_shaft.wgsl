// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Monolith Shaft
// Brutalist concrete atrium pierced by a drifting architectural shaft of daylight.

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

fn ms_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn ms_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(ms_hash(i), ms_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(ms_hash(i + vec2<f32>(0.0, 1.0)), ms_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn ms_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
    let ang = shift * 6.2831853;
    let k = vec3<f32>(0.57735027, 0.57735027, 0.57735027);
    let cs = cos(ang);
    return c * cs + cross(k, c) * sin(ang) + k * dot(k, c) * (1.0 - cs);
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.06;
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * sc + par;

    let wall_dark = vec3<f32>(0.115, 0.125, 0.142);
    let wall_mid = vec3<f32>(0.195, 0.208, 0.228);
    let stone_grain = ms_noise(p * 18.0 + vec2<f32>(frame.seed, 0.0)) * 0.55
        + ms_noise(p * 52.0) * 0.45;
    let seam_x = smoothstep(0.985, 1.0, abs(cos(p.x * 6.2831853)));
    let seam_y = smoothstep(0.992, 1.0, abs(cos(p.y * 4.7123889)));

    var col = mix(wall_dark, wall_mid, clamp(0.55 - p.y * 0.65, 0.0, 1.0));
    col = col + (stone_grain - 0.5) * 0.032;
    col = col * (1.0 - 0.22 * max(seam_x, seam_y));

    let beam_angle = 0.46 + 0.07 * sin(t * 0.14 + frame.seed);
    let ca = cos(beam_angle);
    let sa = sin(beam_angle);
    let rot = vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
    let beam_center = 0.12 * sin(t * 0.11 + frame.seed * 0.5);
    let half_w = 0.19 + 0.09 * (uv.y);
    let shaft = 1.0 - smoothstep(half_w - 0.03, half_w + 0.08, abs(rot.x - beam_center));
    let shaft_core = exp(-abs(rot.x - beam_center) * 5.0);
    let dust = ms_noise(vec2<f32>(rot.x * 16.0, rot.y * 9.0 - t * 0.22));
    let haze = smoothstep(0.35, 0.95, dust) * 0.25 + 0.75;

    let slit_mask = smoothstep(-0.34, -0.32, p.x) * (1.0 - smoothstep(0.32, 0.34, p.x));
    let warm_light = vec3<f32>(0.93, 0.88, 0.79);
    let amber_rim = vec3<f32>(0.85, 0.42, 0.28);

    col = col + warm_light * (shaft * 0.42 + shaft_core * 0.38) * haze * inten;
    col = col + amber_rim * pow(max(shaft_core * (1.0 - uv.y), 0.0), 1.8) * 0.22 * inten;
    col = col * (0.68 + 0.32 * slit_mask);

    let monolith_edge = 1.0 - smoothstep(0.0, 0.012, abs(abs(p.x) - 0.33));
    col = mix(col, warm_light * 0.55, monolith_edge * 0.35);

    if (abs(params.hue_shift) > 0.0001) {
        col = ms_hue(col, params.hue_shift);
    }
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
    let t = frame.time * max(params.speed, 0.0);
    return vec4<f32>(shade(uv, t), 1.0);
}
