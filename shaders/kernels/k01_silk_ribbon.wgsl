// School 1 — Kernel 01: Silk Ribbon (Limestone Silk lineage)
// Serene layered horizontal silk waves with crisp fwidth-AA architectural hairline.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.37;
    let p = rs_coord_aspect(uv);
    let par = (frame.pointer - vec2<f32>(0.5)) * 0.03;
    let q = p + par;

    // Gentle vertical silk ground sheen
    var col = rs_mix_oklab(K_C0, K_C2, rs_sstep(-0.55, 0.55, -q.y) * 0.38);

    // 5 smooth silk wave ribbons with subtle tonal overlap
    let freq = K_P0.y * sc;
    for (var i = 0; i < 5; i = i + 1) {
        let fi = f32(i);
        let y_base = -0.34 + fi * 0.17;
        let drift = t * (0.45 + fi * 0.11);
        let w1 = sin(q.x * freq * 2.6 + drift + fi * 1.65) * 0.042;
        let w2 = sin(q.x * freq * 5.2 - drift * 0.55 + fi * 2.4) * 0.014;
        let w3 = rs_snoise(vec2<f32>(q.x * 1.3 * sc + t * 0.12, fi * 2.1)) * 0.022 * K_P0.w;
        let dy = q.y - (y_base + w1 + w2 + w3);
        let band = exp(-rs_pow_safe(abs(dy) / (0.068 + 0.012 * sin(fi + t * 0.2)), 1.65));
        let shadow = rs_sstep(0.0, 0.095, dy) * rs_sstep_inv(0.0, 0.14, dy);

        let sheen = 0.5 + 0.5 * sin(fi * 1.9 + q.x * 1.1 + t * 0.18);
        let tone = rs_mix_oklab(K_C1, K_C2, sheen);
        col = mix(col, tone, clamp(band * (0.46 + 0.12 * K_P0.z) * inten, 0.0, 0.85));
        col = mix(col, K_C1 * 0.88, clamp(shadow * 0.24 * inten, 0.0, 0.45));
    }

    // Crisp fwidth-AA architectural hairline thread (burnt ochre / cobalt / umber)
    let arc_y = K_P1.z + 0.055 * sin(q.x * 1.95 * sc + t * 0.36 + K_P1.w);
    let line_mask = rs_aa_line(q.y - arc_y, 0.85);
    col = mix(col, K_CA, clamp(line_mask * K_P1.x * min(inten, 1.4), 0.0, 0.92));

    if (K_MODE == 1) {
        let arc_y2 = -arc_y * 0.72 + 0.14;
        let line2 = rs_aa_line(q.y - arc_y2, 0.65);
        col = mix(col, K_CA, clamp(line2 * K_P1.x * 0.45, 0.0, 0.65));
    }

    return rs_finish(col, uv);
}
