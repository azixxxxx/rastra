// School 9 — Kernel 36: Swiss Risograph, Ordered Horizon Dither & Indigo Woodblock
// FIXED polarity & refined DPR-aware Bayer dithering / crisp duotone halftone / woodblock grain.
fn k36_bayer4(bx: u32, by: u32) -> f32 {
    let m = array<u32, 16>(
        0u, 8u, 2u, 10u,
        12u, 4u, 14u, 6u,
        3u, 11u, 1u, 9u,
        15u, 7u, 13u, 5u
    );
    return (f32(m[(by & 3u) * 4u + (bx & 3u)]) + 0.5) / 16.0;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p_unit = rs_coord(uv);
    let res = rs_res();

    var col = K_C0;

    if (K_MODE == 1) {
        // Risograph Halftone Poster: crisp fwidth-AA duotone dot screen waves
        let q = rs_rot2(0.28) * p_unit * (K_P0.y * sc);
        let cell = fract(q) - vec2<f32>(0.5);
        let wave1 = 0.5 + 0.5 * sin(p_unit.x * 4.2 + p_unit.y * 2.4 + t * 0.25);
        let wave2 = 0.5 + 0.5 * cos(p_unit.x * 3.1 - p_unit.y * 3.8 - t * 0.20);

        let r1 = 0.14 + 0.29 * wave1;
        let dot1 = rs_aa_fill(length(cell) - r1);

        let q2 = rs_rot2(-0.42) * p_unit * (K_P0.y * sc);
        let cell2 = fract(q2) - vec2<f32>(0.5);
        let r2 = 0.10 + 0.26 * wave2;
        let dot2 = rs_aa_fill(length(cell2) - r2);

        col = mix(col, K_C1, clamp(dot1 * 0.72 * min(inten, 1.3), 0.0, 0.85));
        col = mix(col, K_CA, clamp(dot2 * 0.62 * min(inten, 1.3), 0.0, 0.82));
        col = mix(col, K_C2, clamp(dot1 * dot2 * 0.55, 0.0, 0.75));
    } else if (K_MODE == 2) {
        // Indigo Woodblock: layered Japanese ukiyo-e bands with subtle horizontal cedar woodgrain
        let grain = (rs_snoise(vec2<f32>(p_unit.x * 2.5, p_unit.y * 28.0 * sc)) * 0.5 + 0.5) * 0.08;
        let wave = sin(p_unit.x * 3.2 * sc + t * 0.16) * 0.025;
        let y_band = (uv.y + wave) * 6.0;
        let idx = floor(y_band);
        let band_t = clamp((idx + 0.5) / 6.0, 0.0, 1.0);
        let step_c = rs_mix_oklab(K_C0, K_C1, band_t);
        let edge = rs_aa_grid(y_band, 0.80);
        col = step_c + vec3<f32>((grain - 0.04) * min(inten, 1.4));
        col = mix(col, K_C2, clamp(edge * 0.45, 0.0, 0.65));
        let seal_line = rs_aa_line(uv.y - 0.72 - wave * 0.5, 0.90);
        col = mix(col, K_CA, clamp(seal_line * K_P1.x, 0.0, 0.85));
    } else {
        // Swiss Horizon Dither (FIXED v_grid polarity + smooth multi-level DPR-aware Bayer!)
        let wave = sin(p_unit.x * 2.4 * sc + t * 0.22) * 0.032 + sin(p_unit.x * 5.2 * sc - t * 0.14) * 0.012;
        let y = clamp(uv.y + wave, 0.0, 1.0);

        let dpr = max(frame.dpr, 1.0);
        let px = floor(uv * res / (2.0 * dpr));
        let thr = k36_bayer4(u32(max(px.x, 0.0)), u32(max(px.y, 0.0)));
        let levels = 6.0;
        let q_band = clamp(floor(y * levels + thr) / levels, 0.0, 1.0);
        let smooth_band = mix(y, q_band, 0.68 * min(inten, 1.35));

        col = rs_mix_oklab(K_C0, K_C1, smooth_band);

        // FIXED vertical Swiss editorial guide rules (thin lines ON grid borders, never 98% darken!)
        let v_rule = rs_aa_grid(p_unit.x * 6.0 * sc, 0.62);
        col = mix(col, K_C2, clamp(v_rule * 0.24, 0.0, 0.45));

        // Signature crisp Bauhaus vermilion horizon rule
        let horizon = rs_aa_line(uv.y - 0.5 - wave * 0.65, 1.0);
        col = mix(col, K_CA, clamp(horizon * K_P1.x, 0.0, 0.92));
    }

    return rs_finish(col, uv);
}
