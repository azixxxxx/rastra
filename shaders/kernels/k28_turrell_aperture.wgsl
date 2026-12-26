// School 7 — Kernel 28: Turrell Skyspace & Bauhaus Oculus
// Minimalist architectural recessed skylight aperture shifting smoothly through twilight tones.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord(uv) * sc;

    // Slowly breathing atmospheric sky inside the aperture
    let sky_cycle = 0.5 + 0.5 * sin(t * 0.22);
    let sky_top = rs_mix_oklab(K_C1, K_C2, sky_cycle * 0.45);
    let sky_bot = rs_mix_oklab(K_C2, K_CA, 0.25 + 0.45 * (1.0 - sky_cycle));
    let sky_col = rs_mix_oklab(sky_top, sky_bot, rs_sstep(-0.32, 0.32, p.y));

    var sd_outer = 0.0;
    var sd_inner = 0.0;
    if (K_MODE == 1) {
        // Bauhaus Oculus: Pantheon circular ceiling aperture + drifting daylight halo
        sd_outer = rs_sd_circle(p, 0.30);
        sd_inner = rs_sd_circle(p - vec2<f32>(0.015 * sin(t * 0.16), 0.015 * cos(t * 0.14)), 0.24);
    } else {
        // Turrell Skyspace: architectural sharp 0px recessed square skylight
        sd_outer = rs_sd_box(p, vec2<f32>(0.31, 0.24));
        sd_inner = rs_sd_box(p, vec2<f32>(0.25, 0.185));
    }

    let in_aperture = rs_aa_fill(sd_inner);
    let in_bevel = rs_aa_fill(sd_outer) * (1.0 - in_aperture);

    // Matte architectural ceiling surround softly bathed by recessed bounce glow
    let bounce = exp(-max(sd_outer, 0.0) * 5.2) * 0.52 * min(inten, 1.4);
    let plaster = (rs_fbm3(p * 11.0) - 0.5) * 0.025;
    var col = K_C0 * (0.86 + 0.14 * rs_vignette(uv, 0.25, 1.05)) + vec3<f32>(plaster);
    col = col + rs_mix_oklab(sky_col, K_CA, 0.28) * bounce;

    // Angled soffit bevel catching soft directional light
    let bevel_grad = clamp(0.45 + 0.45 * (p.x * 1.4 - p.y * 1.8), 0.0, 1.0);
    let bevel_col = rs_mix_oklab(K_C0 * 0.85, mix(sky_col, K_C2, 0.35), 0.35 + 0.45 * bevel_grad);
    col = mix(col, bevel_col, clamp(in_bevel, 0.0, 1.0));
    col = mix(col, sky_col, clamp(in_aperture, 0.0, 1.0));

    // Razor-crisp architectural lip rim
    let lip = max(rs_aa_line(sd_inner, 0.85), rs_aa_line(sd_outer, 0.65) * 0.5);
    col = mix(col, K_C2, clamp(lip * 0.42 * min(inten, 1.4), 0.0, 0.65));

    return rs_finish(col, uv);
}
