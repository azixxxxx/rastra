// travertine_caustics.wgsl — Travertine stone theme
// Soft caustic light patterns over warm travertine stone.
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

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var pp = p;
    for (var i: i32 = 0; i < 4; i++) {
        v = v + amp * noise22(pp);
        pp = pp * 2.0 + vec2<f32>(1.7, 9.2);
        amp = amp * 0.5;
    }
    return v;
}

fn shade(uv: vec2<f32>, t: f32) -> vec3<f32> {
    let res = max(frame.resolution, vec2<f32>(1.0, 1.0));
    let aspect = res.x / res.y;
    let sc = max(params.scale, 0.25);
    let inten = clamp(params.intensity, 0.0, 2.5);

    // Travertine warm base: #D4C9B8
    var col = vec3<f32>(0.831, 0.788, 0.722);

    // P2.8: resolution-independent — use normalized UV
    let p = vec2<f32>(uv.x * aspect, uv.y) * 4.0 * sc;

    let q = vec2<f32>(fbm(p + vec2<f32>(t, 0.0)), fbm(p + vec2<f32>(5.2, 1.3)));
    let r = vec2<f32>(fbm(p + 2.0 * q + vec2<f32>(1.7, 9.2) + t * 0.15), fbm(p + 2.0 * q + vec2<f32>(8.3, 2.8)));
    let f = fbm(p + 2.5 * r);

    let caustic = smoothstep(0.4, 0.7, f) * 0.4 * inten;
    col = mix(col, vec3<f32>(0.95, 0.92, 0.85), caustic);

    let vein = (1.0 - smoothstep(0.1, 0.3, f)) * 0.25;
    col = mix(col, vec3<f32>(0.55, 0.48, 0.40), vein);

    let strata = sin(uv.y * 40.0 + fbm(p * 0.5) * 3.0) * 0.02;
    col = col + strata;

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
