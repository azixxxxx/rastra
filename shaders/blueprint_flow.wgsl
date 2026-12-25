// MITNC-1.0 — Bloodpaper Curated Architectural Shader: Blueprint Flow
// Technical drafting sheet with cobalt streamlines, hairline grid, and contour isolines.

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

fn bf_field(p: vec2<f32>, t: f32) -> f32 {
    let s = frame.seed * 0.41;
    let a = sin(p.x * 1.6 + t * 0.25 + s) * cos(p.y * 1.4 - t * 0.18);
    let b = sin(length(p - vec2<f32>(0.35 * sin(t * 0.15), 0.22 * cos(t * 0.12))) * 3.8 - t * 0.35);
    return a * 0.65 + b * 0.35;
}

fn bf_hue(c: vec3<f32>, shift: f32) -> vec3<f32> {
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
    let p = vec2<f32>((uv.x - 0.5) * aspect, uv.y - 0.5) * (2.2 * sc) + par;

    let paper = vec3<f32>(0.865, 0.895, 0.928);
    let cobalt = vec3<f32>(0.149, 0.325, 0.722);
    let ink = vec3<f32>(0.078, 0.114, 0.157);
    let grid_col = vec3<f32>(0.70, 0.76, 0.83);

    var col = paper;
    let g_fine = max(
        smoothstep(0.955, 0.995, abs(cos(p.x * 3.1415926 * 4.0))),
        smoothstep(0.955, 0.995, abs(cos(p.y * 3.1415926 * 4.0)))
    );
    let g_major = max(
        smoothstep(0.982, 0.998, abs(cos(p.x * 3.1415926))),
        smoothstep(0.982, 0.998, abs(cos(p.y * 3.1415926)))
    );
    col = mix(col, grid_col, g_fine * 0.28);
    col = mix(col, ink, g_major * 0.14);

    let fval = bf_field(p, t);
    let iso = abs(fract(fval * 5.0) - 0.5);
    let contour = 1.0 - smoothstep(0.02, 0.07, iso);
    let accent_iso = abs(fract(fval * 2.5) - 0.5);
    let bold_line = 1.0 - smoothstep(0.015, 0.045, accent_iso);

    col = mix(col, cobalt, contour * 0.42 * inten);
    col = mix(col, cobalt * 0.78, bold_line * 0.65 * inten);

    let cross_x = (1.0 - smoothstep(0.0, 0.008, abs(p.x))) * (1.0 - smoothstep(0.0, 0.18, abs(p.y)));
    let cross_y = (1.0 - smoothstep(0.0, 0.008, abs(p.y))) * (1.0 - smoothstep(0.0, 0.18, abs(p.x)));
    col = mix(col, ink, max(cross_x, cross_y) * 0.32);

    let wash = smoothstep(-0.3, 0.7, fval) * 0.06;
    col = col - vec3<f32>(wash * 0.5, wash * 0.25, -wash * 0.2);

    if (abs(params.hue_shift) > 0.0001) {
        col = bf_hue(col, params.hue_shift);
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
