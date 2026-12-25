// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Obsidian Caustics
// Dark volcanic stone basin laced with quiet refracted silver-teal water caustics.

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

fn oc_hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)));
    return fract(sin(q) * 43758.5453);
}

fn oc_voronoi_edge(p: vec2<f32>, t: f32) -> f32 {
    let n = floor(p);
    let f = fract(p);
    var md1 = 8.0;
    var md2 = 8.0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = oc_hash2(n + g);
            let pt = g + 0.5 + 0.42 * sin(t * 0.45 + 6.2831853 * o) - f;
            let d = dot(pt, pt);
            if (d < md1) {
                md2 = md1;
                md1 = d;
            } else if (d < md2) {
                md2 = d;
            }
        }
    }
    return sqrt(md2) - sqrt(md1);
}

fn oc_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let par = (frame.pointer - vec2<f32>(0.5, 0.5)) * 0.05;
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (4.0 * sc) + par + vec2<f32>(frame.seed * 0.4, 0.0);

    let e1 = oc_voronoi_edge(p, t);
    let e2 = oc_voronoi_edge(p * 1.45 + vec2<f32>(2.7, -1.9), t * 1.15);
    let web1 = exp(-e1 * 12.0);
    let web2 = exp(-e2 * 16.0);

    let base = vec3<f32>(0.045, 0.052, 0.064);
    let teal = vec3<f32>(0.22, 0.52, 0.60);
    let silver = vec3<f32>(0.76, 0.85, 0.90);

    let focus = 1.0 - smoothstep(0.25, 1.35, length((uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect * 0.7, 1.0)));
    var col = base + teal * (web1 * 0.42 + web2 * 0.22) * inten;
    col = col + silver * pow(max(web1 * web2, 0.0), 0.75) * 0.65 * inten;
    col = col * (0.62 + 0.38 * focus);

    if (abs(params.hue_shift) > 0.0001) {
        col = oc_hue(col, params.hue_shift);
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
