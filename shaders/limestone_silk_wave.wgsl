// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Limestone Silk Wave
// Warm Limestone Braun sculptural plaster folds catching raking morning light.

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

fn lw_height(p: vec2<f32>, t: f32) -> f32 {
    let s = frame.seed * 0.5;
    let w1 = sin(p.x * 2.4 + p.y * 1.1 + t * 0.32 + s);
    let w2 = cos(p.x * 1.5 - p.y * 2.7 - t * 0.24 + w1 * 0.7);
    let w3 = sin((p.x + p.y) * 3.8 + t * 0.18 + w2 * 0.5);
    return w1 * 0.45 + w2 * 0.35 + w3 * 0.20;
}

fn lw_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (1.65 * sc) + par;

    let eps = 0.015;
    let h = lw_height(p, t);
    let hx = lw_height(p + vec2<f32>(eps, 0.0), t);
    let hy = lw_height(p + vec2<f32>(0.0, eps), t);
    let n = normalize(vec3<f32>((h - hx) * 14.0 * inten, (h - hy) * 14.0 * inten, 1.0));

    let ldir = normalize(vec3<f32>(-0.62, -0.45, 0.64));
    let vdir = vec3<f32>(0.0, 0.0, 1.0);
    let hdir = normalize(ldir + vdir);
    let diff = clamp(dot(n, ldir), 0.0, 1.0);
    let spec = pow(max(dot(n, hdir), 0.0), 18.0);
    let ao = 0.72 + 0.28 * (h * 0.5 + 0.5);

    let shadow_col = vec3<f32>(0.68, 0.64, 0.57);
    let base_col = vec3<f32>(0.91, 0.89, 0.85);
    let ochre_warm = vec3<f32>(0.79, 0.43, 0.22);

    var col = mix(shadow_col, base_col, diff * 0.85 + 0.15) * ao;
    col = col + vec3<f32>(1.0, 0.98, 0.94) * spec * 0.18 * inten;
    col = mix(col, ochre_warm, smoothstep(0.68, 0.98, abs(h)) * 0.08 * inten);

    let ridge = smoothstep(0.92, 0.99, abs(sin(h * 12.0)));
    col = mix(col, base_col * 0.94, ridge * 0.08);

    if (abs(params.hue_shift) > 0.0001) {
        col = lw_hue(col, params.hue_shift);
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
