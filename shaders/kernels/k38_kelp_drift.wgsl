// School 10 — Kernel 38: Bioluminescent Kelp & Sea Anemone Veil
// Gentle vertical swaying organic ribbons backlit by calm oceanic bioluminescence or pearl mist.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p = rs_coord_aspect(uv) * sc;

    // Deep water / luminous pearl vertical gradient
    var col = rs_mix_oklab(K_C0, K_C1 * 0.55, rs_sstep(0.0, 1.0, 1.0 - uv.y) * 0.65);

    // Soft underwater caustic light shafts with subtle high-frequency aquatic shimmer
    let shaft_n = rs_fbm4(vec2<f32>(p.x * 2.4 + t * 0.08, p.y * 0.55));
    let shaft = rs_sstep(0.38, 0.88, shaft_n);
    let shimmer = rs_micro_detail(p, 16.0) * 0.018;
    col = col + K_C2 * (shaft * (1.0 - uv.y) * 0.15 + max(shimmer, 0.0)) * min(inten, 1.4);

    // 7 layered swaying botanical kelp / frond ribbons from back to front with crisp AA silhouettes
    for (var i = 0; i < 7; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 7.0;
        let x0 = (fi - 3.0) * 0.25 + 0.08 * sin(fi * 2.7);
        let sway = sin(p.y * (2.6 + fi * 0.25) - t * (0.48 + fi * 0.05) + fi * 1.4) * (0.065 + 0.03 * depth);
        let flutter = cos(p.y * 6.2 + t * 0.35 + fi * 2.1) * 0.014;
        let half_w = (0.036 + 0.022 * depth) * (0.65 + 0.35 * sin(uv.y * RS_PI));

        let cx = p.x - (x0 + sway + flutter);
        let dx = abs(cx);
        let frond = rs_aa_fill(dx - half_w);
        let edge_line = rs_aa_line(dx - half_w * 0.88, 0.80);
        let midrib = rs_aa_line(cx, 0.55) * frond;
        let rim = clamp(edge_line * 0.72 + exp(-abs(dx - half_w * 0.82) * 84.0) * 0.55, 0.0, 1.15) * frond;
        let vein = rs_micro_detail(vec2<f32>(cx * 14.0, p.y * 4.5 + fi), 2.0) * 0.024 * frond;

        let f_col = rs_mix_oklab(K_C0 * 1.12, K_C1, 0.35 + 0.65 * depth) + vec3<f32>(vein);
        let glow_c = rs_mix_oklab(K_C2, K_CA, 0.35 + 0.45 * sin(uv.y * 4.0 - t * 0.4 + fi));

        col = mix(col, f_col, clamp(frond * (0.50 + 0.42 * depth), 0.0, 0.92));
        col = col + glow_c * (rim * (0.30 + 0.36 * depth) + midrib * 0.14 * depth) * K_P1.x * min(inten, 1.45);
    }

    if (K_MODE == 0) {
        col = rs_tonemap_aces(col * 1.12);
    }

    return rs_finish(col, uv);
}
