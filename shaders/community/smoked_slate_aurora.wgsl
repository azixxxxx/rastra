// smoked_slate_aurora.wgsl — Smoked Slate Aurora theme
// Soft aurora curtains over dark smoked slate.
// Vertical light veils with gentle horizontal undulation.

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;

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

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let t = frame.time * 0.08 * frame.speed;

    // Smoked slate ground: #1A1D22
    var col = vec3<f32>(0.102, 0.114, 0.133);

    // 4 aurora curtains with vertical falloff
    for (var i: i32 = 0; i < 4; i++) {
        let fi = f32(i);
        let x_center = 0.2 + fi * 0.2;

        // Horizontal undulation driven by noise
        let n = noise22(vec2<f32>(uv.y * 4.0 + t * 0.5, fi * 7.0));
        let x_offset = (n - 0.5) * 0.15;
        let x = uv.x + x_offset;

        // Vertical curtain shape: bright at top, fading down
        let d = abs(x - x_center);
        let width = 0.08 + 0.03 * sin(t * 0.4 + fi);
        let curtain = smoothstep(width, 0.0, d);

        // Vertical falloff: stronger at top of screen
        let vert_falloff = smoothstep(0.0, 0.6, uv.y) * smoothstep(1.0, 0.3, uv.y);

        // Aurora colors: cool teal, soft violet, pale green
        var aurora_col: vec3<f32>;
        if i == 0 {
            aurora_col = vec3<f32>(0.30, 0.65, 0.60); // teal
        } else if i == 1 {
            aurora_col = vec3<f32>(0.50, 0.40, 0.65); // violet
        } else if i == 2 {
            aurora_col = vec3<f32>(0.40, 0.70, 0.50); // green
        } else {
            aurora_col = vec3<f32>(0.55, 0.60, 0.70); // slate blue
        }

        let intensity = curtain * vert_falloff * (0.3 + 0.2 * sin(t * 0.3 + fi * 1.5));
        col = col + aurora_col * intensity * 0.5;
    }

    // Subtle star field
    let star = smoothstep(0.998, 1.0, hash21(floor(position.xy * 0.5)));
    col = col + vec3<f32>(0.8, 0.8, 0.85) * star * 0.4;

    return vec4<f32>(col, 1.0);
}
