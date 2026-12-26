// School 6 — Kernel 21: Sculptural Desert Dunes & Red Mesa Dusk (Terracotta Dunes lineage)
// Multi-layer wind-carved sand ridges, fwidth-AA crisp crests, sunlit/shadow slopes, soft sun.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.9;
    let p_asp = rs_coord_aspect(uv);
    let par = (frame.pointer - vec2<f32>(0.5)) * 0.035;

    // Sky gradient in Oklab (smooth, zero banding)
    let sky_top = K_C0;
    let sky_low = K_C2;
    var col = rs_mix_oklab(sky_top, sky_low, rs_sstep(0.0, 0.56, uv.y));

    // Soft sun / moon orb with atmospheric halo (aspect-correct!)
    let sun_p = p_asp - vec2<f32>(K_P1.z, K_P1.w);
    let sun_d = length(sun_p);
    let sun_halo = exp(-sun_d * 4.4) * 0.34 * min(inten, 1.35);
    let sun_core = exp(-sun_d * 18.0) * 0.18 * min(inten, 1.25);
    col = col + K_CA * (sun_halo + sun_core);

    // 6 receding architectural dune / mesa silhouettes
    for (var i = 0; i < 6; i = i + 1) {
        let fi = f32(i);
        let depth = (fi + 1.0) / 6.0;
        let x = p_asp.x * sc * (1.25 + fi * 0.24) + t * 0.016 * (fi + 1.0) + par.x * (fi + 1.0) * 0.25;

        var w = sin(x * 1.9 + fi * 2.1) * 0.055 + cos(x * 0.85 - fi * 1.4) * 0.035;
        if (K_MODE == 1) {
            // Red Mesa Dusk: gently terraced plateau ridges
            let raw_w = sin(x * 1.45 + fi * 2.3) * 0.065 + cos(x * 0.72 - fi * 1.1) * 0.04;
            let flat_cap = clamp(raw_w * 2.2, -0.052, 0.052);
            w = mix(raw_w, flat_cap, 0.65);
        }

        let ridge = 0.33 + fi * 0.105 + w + par.y * 0.20;
        let dy = uv.y - ridge;
        let below = rs_aa_step(0.0, dy);

        let slope = cos(x * 1.9 + fi * 2.1);
        let lit_col = K_C1 * (1.04 - depth * 0.22);
        let sh_col = rs_mix_oklab(K_C1 * 0.42, K_C0 * 0.35, 0.35) * (0.98 - depth * 0.24);
        let slope_t = rs_sstep(-0.62, 0.82, slope);

        // Band-limited fine wind sand ripples (zero shimmer at 360p)
        let rip_c = uv.y * 135.0 + x * 5.2;
        let rip_aa = clamp(1.0 - fwidth(rip_c) * 0.16, 0.0, 1.0);
        let ripples = sin(rip_c) * 0.013 * depth * rip_aa * min(inten, 1.5);

        let dune_col = rs_mix_oklab(sh_col, lit_col, slope_t) + vec3<f32>(ripples);
        let crest_hi = exp(-abs(dy) * 85.0) * 0.16 * min(inten, 1.4);
        let haze_col = rs_mix_oklab(dune_col + K_CA * crest_hi, sky_low, (1.0 - depth) * K_P0.w);
        col = mix(col, haze_col, below);
    }

    if (K_MODE == 2) {
        // Moonlit nocturnal desert tone control
        col = rs_tonemap_aces(col * 1.14);
    }

    return rs_finish(col, uv);
}
