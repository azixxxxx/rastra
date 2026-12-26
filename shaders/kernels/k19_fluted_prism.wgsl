// School 5 — Kernel 19: Fluted Architectural Glass Prism & Smoked Reeded Glass
// Rewritten from scratch: zero white clipping, aspect-invariant flutes, real spectral refraction.
fn k19_backdrop(q: vec2<f32>, t: f32) -> vec3<f32> {
    let diag = q.x * 0.68 + q.y * 0.44 + 0.16 * sin(t * 0.24);
    let band1 = exp(-abs(diag - 0.08 * sin(t * 0.18)) * 4.4);
    let band2 = exp(-abs(q.y - 0.18 * cos(q.x * 1.4 - t * 0.22)) * 5.2);
    let warm_core = rs_mix_oklab(K_C0, K_C1, clamp(band1 * 0.75 + 0.20, 0.0, 1.0));
    return warm_core + K_C2 * (band1 * 0.46 + band2 * 0.28) + K_CA * rs_pow_safe(band1, 2.2) * K_P1.x;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.35;
    let p = rs_coord(uv);

    // Aspect-invariant vertical architectural glass flutes (identical rib width on 16:9 and 32:9!)
    let flute_coord = p.x * K_P0.y * sc;
    let flute_f = fract(flute_coord) - 0.5;
    let rib_slope = sin(flute_f * RS_TAU);
    let rib_curve = cos(flute_f * RS_TAU);

    // Chromatic glass refraction through cylindrical fluted lenses
    let refract_amp = K_P0.z;
    let disp = K_P0.w * min(inten, 1.6);
    let q_r = p + vec2<f32>(rib_slope * (refract_amp + disp), rib_curve * 0.015);
    let q_g = p + vec2<f32>(rib_slope * refract_amp, rib_curve * 0.015);
    let q_b = p + vec2<f32>(rib_slope * (refract_amp - disp), rib_curve * 0.015);

    var col = vec3<f32>(
        k19_backdrop(q_r, t).r,
        k19_backdrop(q_g, t).g,
        k19_backdrop(q_b, t).b
    );

    // Crisp fwidth-AA glass flute seam shadow & specular bead
    let seam = rs_aa_grid(flute_coord, 0.78);
    let rib_spec = rs_pow_safe(max(rib_curve, 0.0), 10.0) * 0.14 * min(inten, 1.5);
    let seam_col = select(K_C0 * 0.76, K_C0 * 0.42, K_MODE == 1);

    col = mix(col, seam_col, clamp(seam * 0.38, 0.0, 0.55));
    col = col + mix(K_C2, vec3<f32>(0.96, 0.98, 1.0), 0.4) * rib_spec;

    if (K_MODE == 1) {
        // Smoked reeded glass: deep charcoal architectural tone curve
        col = rs_tonemap_aces(col * 1.15);
    }

    return rs_finish(col, uv);
}
