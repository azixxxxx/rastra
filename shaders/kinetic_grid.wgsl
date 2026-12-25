// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Kinetic Grid
// Swiss Bauhaus drafting lattice with slow harmonic phase squares and vermilion accents.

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

fn kg_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn kg_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.04;
    let p = (vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) + par) * (9.0 * sc);

    let ground = vec3<f32>(0.135, 0.150, 0.172);
    let panel = vec3<f32>(0.185, 0.205, 0.232);
    let line_col = vec3<f32>(0.275, 0.305, 0.350);
    let accent = vec3<f32>(0.851, 0.373, 0.263);
    let ink = vec3<f32>(0.90, 0.92, 0.94);

    let cid = floor(p);
    let f = fract(p) - vec2<f32>(0.5, 0.5);
    let h = kg_hash(cid + vec2<f32>(frame.seed * 0.5, 0.0));
    let phase = sin(t * 0.65 + cid.x * 0.48 + cid.y * 0.34 + h * 6.2831853);
    let box_half = 0.22 + 0.16 * (phase * 0.5 + 0.5);
    let d_box = max(abs(f.x), abs(f.y));
    let fill = 1.0 - smoothstep(box_half - 0.02, box_half + 0.02, d_box);

    var col = ground;
    col = mix(col, panel, fill * (0.55 + 0.45 * (phase * 0.5 + 0.5)));

    let is_accent = step(0.935, fract(h + floor(t * 0.12) * 0.17)) * step(0.35, phase);
    let sq = 1.0 - smoothstep(0.08, 0.11, d_box);
    col = mix(col, accent, sq * is_accent * inten);

    let hairline = smoothstep(0.475, 0.495, max(abs(f.x), abs(f.y)));
    col = mix(col, line_col, hairline * 0.85);

    let tick_x = (1.0 - smoothstep(0.0, 0.03, abs(abs(f.x) - 0.5))) * (1.0 - smoothstep(0.0, 0.09, abs(abs(f.y) - 0.5)));
    col = mix(col, ink, tick_x * 0.28 * inten);

    let vig = 1.0 - smoothstep(0.4, 1.3, length((uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.1, 1.0)));
    col = col * (0.82 + 0.18 * vig);

    if (abs(params.hue_shift) > 0.0001) {
        col = kg_hue(col, params.hue_shift);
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
