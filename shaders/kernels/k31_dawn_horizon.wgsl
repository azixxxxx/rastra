// School 8 — Kernel 31: Atmospheric Dawn, Twilight & Polar Dusk Horizons
// Ultra-serene Rothko-inspired horizontal light gradations with gentle drifting mist veils.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p = rs_coord_aspect(uv);

    let horizon = K_P0.z + 0.02 * sin(t * 0.12);
    let y_rel = uv.y - horizon;

    // 3-stop perceptual Oklab sky-to-horizon-to-ground gradient
    let upper = rs_mix_oklab(K_C0, K_C1, rs_sstep(0.0, max(horizon, 0.05), uv.y));
    let lower = rs_mix_oklab(K_C1, K_C2, rs_sstep(0.0, max(1.0 - horizon, 0.05), max(y_rel, 0.0)));
    var col = mix(upper, lower, rs_sstep(-0.08, 0.08, y_rel));

    // Luminous atmospheric horizon ribbon (dawn gold / sunset terracotta / polar frost)
    let band_w = K_P0.w;
    let hband = exp(-abs(y_rel) * band_w);
    let mist_wisp = rs_fbm3(vec2<f32>(p.x * 1.4 * sc + t * 0.035, p.y * 5.2 - t * 0.015));
    let mist_env = exp(-abs(y_rel - 0.04) * 5.5) * rs_sstep(0.25, 0.85, mist_wisp);

    col = col + K_CA * hband * K_P1.x * min(inten, 1.45);
    col = rs_mix_oklab(col, mix(K_C1, K_CA, 0.35), clamp(mist_env * 0.34 * min(inten, 1.4), 0.0, 0.55));

    // Subtle crisp architectural horizon thread in Polar Dusk mode
    if (K_MODE == 1) {
        let hline = rs_aa_line(y_rel, 0.72);
        col = mix(col, K_CA, clamp(hline * 0.48, 0.0, 0.65));
    }

    col = col * (0.90 + 0.10 * rs_vignette(uv, 0.35, 1.25));
    return rs_finish(col, uv);
}
