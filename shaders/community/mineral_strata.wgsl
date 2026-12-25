// mineral_strata.wgsl — Mineral geological theme
// Horizontal geological strata layers in muted mineral tones.
// Precise sedimentary bands with slow tectonic drift.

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

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = position.xy / frame.resolution;
    let t = frame.time * 0.03 * frame.speed;

    // Deep mineral base
    var col = vec3<f32>(0.25, 0.24, 0.22);

    // 12 geological strata with varying mineral colors
    for (var i: i32 = 0; i < 12; i++) {
        let fi = f32(i);
        let y_base = fi / 12.0;
        let thickness = 0.04 + 0.03 * hash21(vec2<f32>(fi, 1.0));

        // Tectonic drift: slow horizontal displacement per layer
        let drift = sin(t * 0.2 + fi * 0.5) * 0.01;
        let y = uv.y + drift;

        let d = abs(y - y_base);
        let band = smoothstep(thickness, thickness * 0.5, d);

        // Mineral palette: ochres, umbers, slates, rusts
        let hue = hash21(vec2<f32>(fi, 7.0));
        var mineral: vec3<f32>;
        if hue < 0.25 {
            mineral = vec3<f32>(0.55, 0.40, 0.25); // ochre
        } else if hue < 0.5 {
            mineral = vec3<f32>(0.35, 0.30, 0.28); // umber
        } else if hue < 0.75 {
            mineral = vec3<f32>(0.40, 0.42, 0.45); // slate
        } else {
            mineral = vec3<f32>(0.50, 0.30, 0.22); // rust
        }

        // Intra-layer noise for granular texture
        let grain = hash21(floor(position.xy * 0.5) + fi * 17.0) * 0.08;
        mineral = mineral + (grain - 0.04);

        col = mix(col, mineral, band * 0.8);
    }

    // Thin bright seam lines between strata
    let seam_y = fract(uv.y * 12.0 + t * 0.05);
    let seam = smoothstep(0.02, 0.0, abs(seam_y - 0.5) - 0.48);
    col = mix(col, vec3<f32>(0.70, 0.65, 0.55), seam * 0.3);

    return vec4<f32>(col, 1.0);
}
