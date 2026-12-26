// School 8 — Kernel 29: Layered Alpine Ridges & Highland Mist (Alpine Mist lineage)
// Fast 3-octave sin-free ridged silhouettes, fwidth-AA crests, valley fog veils, zero banding.
fn k29_ridge(x: f32, seed: f32) -> f32 {
    var h = 0.0;
    var amp = 0.54;
    var freq = 1.0;
    for (var i = 0; i < 3; i = i + 1) {
        let n = rs_snoise(vec2<f32>(x * freq + seed, seed * 0.63));
        h = h + (1.0 - abs(n)) * amp;
        freq = freq * 2.04;
        amp = amp * 0.48;
    }
    return clamp(h, 0.0, 1.0);
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 1.13;
    let p_asp = rs_coord_aspect(uv);
    let par_x = (frame.pointer.x - 0.5) * 0.07;

    // Smooth atmospheric sky gradient
    var col = rs_mix_oklab(K_C0, K_C2, rs_sstep(0.0, 0.78, uv.y));

    // Soft sun / highland glow orb (aspect-correct!)
    let sun_p = p_asp - vec2<f32>(K_P1.z, K_P1.w);
    col = col + K_CA * exp(-length(sun_p) * 3.8) * K_P1.x * min(inten, 1.4);

    let fog_col = mix(K_C2, K_C0, 0.25);

    // 5 atmospheric mountain ridge layers with valley mist ribbons
    for (var i = 0; i < 5; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 5.0;
        let drift = t * 0.015 * (fi + 1.0) + par_x * (fi + 1.0) * 0.22;
        let x = p_asp.x * sc * (0.95 + fi * 0.34) + drift;
        let ridge_y = 0.27 + fi * 0.115 + (0.48 - k29_ridge(x, 3.7 + fi * 7.3)) * (0.19 - fi * 0.02);

        let dy = uv.y - ridge_y;
        let mask = rs_aa_step(0.0, dy);
        let layer_col = rs_mix_oklab(mix(K_C2, K_C1, 0.35), K_C1, depth * 0.88);

        let mist_band = exp(-abs(dy) * 18.0) * K_P0.w;
        let mist_n = rs_snoise(vec2<f32>(p_asp.x * 2.8 * sc - t * 0.04 * (fi + 1.0), uv.y * 4.5 + fi)) * 0.5 + 0.5;

        col = mix(col, layer_col, clamp(mask * (0.54 + 0.42 * depth), 0.0, 0.98));
        col = mix(col, fog_col, clamp(mist_band * (0.45 + 0.55 * mist_n) * min(inten, 1.4), 0.0, 0.65));
    }

    if (K_MODE == 1) {
        col = rs_tonemap_aces(col * 1.12);
    }

    return rs_finish(col, uv);
}
