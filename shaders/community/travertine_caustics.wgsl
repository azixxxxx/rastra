// travertine_caustics.wgsl — Travertine stone theme
// Soft caustic light patterns over warm travertine stone.
// Organic cellular patterns with gentle temporal evolution.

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

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let aspect = frame.resolution.x / frame.resolution.y;
    let t = frame.time * 0.06 * frame.speed;

    // Travertine warm base: #D4C9B8
    var col = vec3<f32>(0.831, 0.788, 0.722);

    let p = vec2<f32>(uv.x * aspect, uv.y) * 4.0;

    // Domain-warped fbm for organic caustic patterns
    let q = vec2<f32>(fbm(p + vec2<f32>(t, 0.0)), fbm(p + vec2<f32>(5.2, 1.3)));
    let r = vec2<f32>(fbm(p + 2.0 * q + vec2<f32>(1.7, 9.2) + t * 0.15), fbm(p + 2.0 * q + vec2<f32>(8.3, 2.8)));
    let f = fbm(p + 2.5 * r);

    // Caustic highlights: bright ridges
    let caustic = smoothstep(0.4, 0.7, f) * 0.4;
    col = mix(col, vec3<f32>(0.95, 0.92, 0.85), caustic);

    // Stone vein shadows
    let vein = smoothstep(0.3, 0.1, f) * 0.25;
    col = mix(col, vec3<f32>(0.55, 0.48, 0.40), vein);

    // Subtle horizontal travertine strata
    let strata = sin(uv.y * 40.0 + fbm(p * 0.5) * 3.0) * 0.02;
    col = col + strata;

    return vec4<f32>(col, 1.0);
}
