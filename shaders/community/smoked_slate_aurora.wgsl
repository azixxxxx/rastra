// smoked_slate_aurora.wgsl — Smoked Slate Aurora theme
// Soft aurora curtains over dark smoked slate.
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

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn noise22(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    // Smoked slate ground: #1A1D22
    var col = vec3<f32>(0.102, 0.114, 0.133);

    for (var i: i32 = 0; i < 4; i++) {
        let fi = f32(i);
        let x_center = 0.2 + fi * 0.2;

        // P2.8: resolution-independent noise using normalized UV
        let n = noise22(vec2<f32>(uv.y * 4.0 * sc + t * 0.5, fi * 7.0));
        let x_offset = (n - 0.5) * 0.15;
        let x = uv.x + x_offset;

        let d = abs(x - x_center);
        let width = 0.08 + 0.03 * sin(t * 0.4 + fi);
        let curtain = 1.0 - smoothstep(0.0, width, d);

        let vert_falloff = smoothstep(0.0, 0.6, uv.y) * (1.0 - smoothstep(0.3, 1.0, uv.y));

        var aurora_col: vec3<f32>;
        if i == 0 {
            aurora_col = vec3<f32>(0.30, 0.65, 0.60);
        } else if i == 1 {
            aurora_col = vec3<f32>(0.50, 0.40, 0.65);
        } else if i == 2 {
            aurora_col = vec3<f32>(0.40, 0.70, 0.50);
        } else {
            aurora_col = vec3<f32>(0.55, 0.60, 0.70);
        }

        let intensity = curtain * vert_falloff * (0.3 + 0.2 * sin(t * 0.3 + fi * 1.5));
        col = col + aurora_col * intensity * 0.5 * inten;
    }

    // P2.8: resolution-independent star field
    let star = smoothstep(0.998, 1.0, hash21(floor(uv * res * 0.5)));
    col = col + vec3<f32>(0.8, 0.8, 0.85) * star * 0.4;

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
