// School 10 — Kernel 38: Bioluminescent Kelp & Sea Anemone Veil
// Gentle vertical swaying organic ribbons backlit by calm oceanic bioluminescence or pearl mist.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p = rs_coord_aspect(uv) * sc;

    // Deep water / luminous pearl vertical gradient
    var col = rs_mix_oklab(K_C0, K_C1 * 0.55, rs_sstep(0.0, 1.0, 1.0 - uv.y) * 0.65);

    // Soft underwater caustic light shafts from above
    let shaft = rs_sstep(0.35, 0.92, rs_snoise(vec2<f32>(p.x * 2.2 + t * 0.08, p.y * 0.45)) * 0.5 + 0.5);
    col = col + K_C2 * shaft * (1.0 - uv.y) * 0.14 * min(inten, 1.4);

    // 7 layered swaying botanical kelp / frond ribbons from back to front
    for (var i = 0; i < 7; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 7.0;
        let x0 = (fi - 3.0) * 0.25 + 0.08 * sin(fi * 2.7);
        let sway = sin(p.y * (2.6 + fi * 0.25) - t * (0.48 + fi * 0.05) + fi * 1.4) * (0.065 + 0.03 * depth);
        let flutter = cos(p.y * 6.2 + t * 0.35 + fi * 2.1) * 0.014;
        let half_w = (0.036 + 0.022 * depth) * (0.65 + 0.35 * sin(uv.y * RS_PI));

        let dx = abs(p.x - (x0 + sway + flutter));
        let frond = rs_sstep_inv(half_w * 0.35, half_w, dx);
        let rim = exp(-abs(dx - half_w * 0.72) * 58.0) * rs_sstep_inv(half_w * 1.4, half_w * 1.6, dx);

        let f_col = rs_mix_oklab(K_C0 * 1.15, K_C1, 0.35 + 0.65 * depth);
        let glow_c = rs_mix_oklab(K_C2, K_CA, 0.35 + 0.45 * sin(uv.y * 4.0 - t * 0.4 + fi));

        col = mix(col, f_col, clamp(frond * (0.45 + 0.42 * depth), 0.0, 0.88));
        col = col + glow_c * rim * (0.28 + 0.34 * depth) * K_P1.x * min(inten, 1.45);
    }

    if (K_MODE == 0) {
        col = rs_tonemap_aces(col * 1.12);
    }

    return rs_finish(col, uv);
}
