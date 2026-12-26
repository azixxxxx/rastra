// School 3 — Kernel 09: Volumetric Aurora Curtains (Aurora / Borealis / Zenith Solstice)
// Smooth twilight sky with glacial flowing aurora curtains, rays, and soft horizon haze.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.37;
    let p = vec2<f32>(rs_coord_aspect(uv).x, 0.5 - uv.y) * sc + (frame.pointer - vec2<f32>(0.5)) * 0.04;

    // Smooth twilight sky gradient
    let sky_top = K_C0 * 0.52;
    let sky_mid = K_C0 * 0.88;
    let sky_low = mix(K_C0, K_C2, 0.14);
    var col = rs_mix_oklab(sky_low, sky_mid, rs_sstep(0.0, 0.55, 1.0 - uv.y));
    col = rs_mix_oklab(col, sky_top, rs_sstep(0.45, 1.0, 1.0 - uv.y));

    let drift = t * 0.18;
    let w1 = rs_fbm4(vec2<f32>(p.x * 1.35 + drift, p.y * 0.85 - drift * 0.24));
    let w2 = rs_fbm3(vec2<f32>(p.x * 2.1 - drift * 0.55, p.y * 1.25 + w1 * 1.35));

    let band1_y = K_P1.z + 0.15 * sin(p.x * K_P0.y + t * 0.22 + w1 * 2.3);
    let curtain1 = exp(-rs_pow_safe(abs(p.y - band1_y) * K_P0.z, 1.5)) * rs_sstep(0.18, 0.85, w2);

    let band2_y = (K_P1.z + 0.12) + 0.13 * cos(p.x * (K_P0.y * 0.78) - t * 0.16 + w2 * 2.0);
    let curtain2 = exp(-rs_pow_safe(abs(p.y - band2_y) * (K_P0.z * 0.84), 1.6)) * rs_sstep(0.22, 0.82, w1);

    // Band-limited vertical magnetic curtains (attenuated by fwidth to avoid shimmer at high scale)
    let ray_coord = p.x * K_P1.y + w1 * 11.0 + t * 0.34;
    let ray_aa = clamp(1.0 - fwidth(ray_coord) * 0.18, 0.2, 1.0);
    let rays = mix(0.75, 0.65 + 0.35 * sin(ray_coord), ray_aa);

    var glow = (K_C1 * curtain1 * 0.92 + K_C2 * curtain2 * 0.72) * rays
        + K_CA * rs_pow_safe(curtain1 * curtain2, 1.35) * K_P1.x;

    if (K_MODE == 1) {
        // Vertical Borealis silk pillar accent
        let pillar = exp(-abs(p.x - 0.18 * sin(t * 0.12)) * 3.2) * rs_sstep(-0.15, 0.38, p.y);
        glow = glow + K_C1 * pillar * 0.26 * rays;
    }

    let horizon = exp(-abs(uv.y - 0.84) * 7.5) * mix(K_C0, K_C1, 0.28);
    col = col + glow * (0.86 * inten) + horizon * 0.42;
    col = col * (0.78 + 0.22 * rs_vignette(uv, 0.38, 1.15));
    col = rs_tonemap_aces(col * 1.15);

    return rs_finish(col, uv);
}
