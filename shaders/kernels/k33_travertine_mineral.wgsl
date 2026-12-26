// School 9 — Kernel 33: Tactile Cut Minerals (Travertine Drift / Carrara Veins / Malachite)
// Horizontal travertine micro-pores (fixed!), veined Carrara marble, or concentric malachite.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.45;
    let p = rs_coord_aspect(uv) * (K_P0.y * sc);

    var col = K_C0;

    if (K_MODE == 1) {
        // Carrara Veins: honed luminous white marble with delicate drifting graphite mineral veins
        let w = rs_domain_warp(p * 1.15, t * 0.18, 0.55);
        let f = rs_fbm4(w + vec2<f32>(t * 0.015, -t * 0.01));
        let v_main = 1.0 - rs_sstep(0.0, 0.14, abs(sin((w.x * 1.3 + w.y * 0.85 + f * 2.8) * RS_PI)));
        let v_fine = 1.0 - rs_sstep(0.0, 0.06, abs(sin((w.x * 2.6 - w.y * 1.5 + f * 4.2) * RS_PI)));
        let cloud = rs_sstep(0.25, 0.85, f);
        col = rs_mix_oklab(K_C0, K_C1, clamp(cloud * 0.28 + v_main * 0.42 * min(inten, 1.4), 0.0, 0.85));
        col = rs_mix_oklab(col, K_C2, clamp(v_fine * 0.48 * min(inten, 1.4), 0.0, 0.78));
        col = mix(col, K_CA, clamp(v_main * v_fine * K_P1.x * min(inten, 1.4), 0.0, 0.45));
    } else if (K_MODE == 2) {
        // Malachite Bands: concentric polished banded emerald mineral rings
        let q = rs_domain_warp(p * 1.05, t * 0.16, 0.48);
        let d1 = length(q - vec2<f32>(-0.42, 0.12));
        let d2 = length(q - vec2<f32>(0.48, -0.18));
        let field = min(d1, d2) * 5.2 + rs_fbm3(q * 1.8) * 1.4 - t * 0.08;
        let b1 = 0.5 + 0.5 * sin(field * RS_TAU);
        let b2 = 0.5 + 0.5 * sin(field * RS_TAU * 2.3 + 1.1);
        let ring_t = clamp(b1 * 0.65 + b2 * 0.35, 0.0, 1.0);
        col = rs_mix_oklab(K_C0, K_C1, ring_t);
        col = rs_mix_oklab(col, K_C2, rs_sstep(0.66, 0.96, b1) * 0.52 * min(inten, 1.4));
        let gloss = rs_sstep(0.45, 0.95, 1.0 - abs(uv.x - 0.5 + uv.y * 0.3)) * 0.09;
        col = col + K_CA * gloss * min(inten, 1.4);
    } else {
        // Travertine Drift (FIXED horizontal sedimentary pores — zero vertical streaks!)
        let warp = rs_fbm4(vec2<f32>(p.x * 0.85 + t * 0.025, p.y * 2.4));
        let band = sin(p.y * 11.5 + warp * 4.8 + t * 0.08) * 0.5 + 0.5;
        let sub = sin(p.y * 24.0 - warp * 3.1 + p.x * 1.2) * 0.5 + 0.5;

        // Horizontal elongated travertine micro-pores (x freq SMALLER than y freq -> horizontal!)
        let pore_aa = clamp(1.0 - fwidth(p.y * 36.0) * 0.12, 0.0, 1.0);
        let pores = rs_sstep(0.68, 0.92, rs_vnoise(vec2<f32>(p.x * 9.0 + warp * 1.6, p.y * 38.0))) * pore_aa;

        col = rs_mix_oklab(K_C0, K_C1, clamp(band * 0.68 + sub * 0.32, 0.0, 1.0));
        col = rs_mix_oklab(col, K_C2, clamp(rs_sstep(0.62, 0.95, band * sub) * 0.38 * inten, 0.0, 0.55));
        col = mix(col, K_C0 * 0.72, clamp(pores * 0.32 * min(inten, 1.4), 0.0, 0.45));
        let vein = rs_aa_grid(p.y * 2.2 + warp * 1.1, 0.80);
        col = mix(col, K_CA, clamp(vein * K_P1.x * min(inten, 1.4), 0.0, 0.55));
    }

    return rs_finish(col, uv);
}
