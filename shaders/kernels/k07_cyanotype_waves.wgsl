// School 2 — Kernel 07: Cyanotype Standing Waves & Dipole Streamlines
// Crisp sun-print blue or archival vellum with harmonic wave/streamline traces.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.31;
    let p_unit = rs_coord(uv);
    let p = p_unit * (K_P0.y * sc);

    // Subtle paper fiber tone modulation
    let paper_var = (rs_snoise(p_unit * 4.5) * 0.5 + 0.5) * 0.08;
    var col = rs_mix_oklab(K_C0, K_C1, paper_var + rs_vignette(uv, 0.25, 1.15) * 0.16);

    // Background drafting rule grid
    let bg_grid = max(rs_aa_grid(p.x * 2.0, 0.50), rs_aa_grid(p.y * 2.0, 0.50));
    col = mix(col, K_C2, clamp(bg_grid * 0.10, 0.0, 0.22));

    if (K_MODE == 1) {
        // Dipole vector field streamlines (stream function psi = atan2(p-a) - atan2(p-b))
        let pole_a = vec2<f32>(-0.55 + 0.12 * sin(t * 0.24), 0.18 * cos(t * 0.19));
        let pole_b = vec2<f32>(0.55 + 0.12 * cos(t * 0.21), -0.18 * sin(t * 0.17));
        let pa = p - pole_a;
        let pb = p - pole_b;
        let psi = (rs_atan2_safe(pa.y, pa.x) - rs_atan2_safe(pb.y, pb.x)) / RS_TAU;
        let phi = 0.5 * log(max(dot(pa, pa), 1e-4) / max(dot(pb, pb), 1e-4));

        let stream = rs_aa_grid(psi * 16.0 + t * 0.08, 0.85);
        let equip = rs_aa_grid(phi * 2.2, 0.55);
        col = mix(col, K_C2, clamp(stream * 0.68 * inten, 0.0, 0.88));
        col = mix(col, K_C1, clamp(equip * 0.26 * inten, 0.0, 0.45));

        let pole_mark = max(
            rs_aa_line(length(pa) - 0.05, 0.9),
            rs_aa_line(length(pb) - 0.05, 0.9)
        );
        col = mix(col, K_CA, clamp(pole_mark * K_P1.x, 0.0, 0.9));
    } else {
        // Cyanotype harmonic standing wave ribbons
        var wave_acc = 0.0;
        for (var i = 0; i < 6; i = i + 1) {
            let fi = f32(i);
            let y0 = -0.62 + fi * 0.248;
            let amp = 0.11 + 0.035 * sin(t * 0.35 + fi * 1.1);
            let curve = y0
                + amp * sin(p.x * (2.4 + fi * 0.28) + t * (0.45 - fi * 0.04) + fi * 0.9)
                + 0.04 * cos(p.x * 5.2 - t * 0.3 + fi * 1.7);
            let line = rs_aa_line(p.y - curve, 0.88);
            let glow = exp(-abs(p.y - curve) * 26.0) * 0.24;
            wave_acc = max(wave_acc, line * 0.85 + glow);
        }
        col = mix(col, K_C2, clamp(wave_acc * inten, 0.0, 0.92));

        // Phase zero-crossing drafting datum line
        let datum = rs_aa_line(p.y, 0.70);
        col = mix(col, K_CA, clamp(datum * K_P1.x, 0.0, 0.72));
    }

    return rs_finish(col, uv);
}
