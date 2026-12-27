// School 8 — Kernel 32: Marine Layer & Amber Marsh Fog
// Serene sunlit rolling cloud-sea / low valley fog drifting gently with raking solar depth.
fn k32_cloud(p: vec2<f32>, t: f32) -> f32 {
    let q = rs_domain_warp(p * 0.75 + vec2<f32>(t * 0.04, 0.0), t * 0.35, 0.42);
    let f1 = rs_fbm5(q + vec2<f32>(t * 0.028, -t * 0.012));
    let f2 = rs_fbm4(q * 2.05 - vec2<f32>(t * 0.02, t * 0.015));
    return clamp(f1 * 0.66 + f2 * 0.34, 0.0, 1.0);
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.47;
    let p = rs_coord_aspect(uv) * (K_P0.y * sc);

    let eps = 0.011;
    let d = k32_cloud(p, t);
    let dx = k32_cloud(p + vec2<f32>(eps, -eps * 0.5), t);
    let lit = clamp(0.5 + (d - dx) * (K_P0.z * 2.2), 0.0, 1.0);
    let wisp = rs_micro_detail(p + vec2<f32>(t * 0.03, 0.0), 6.5) * 0.035;

    // Vertical atmospheric depth perspective (clearer overhead, denser low fog)
    let persp = rs_sstep(0.0, 1.0, uv.y);
    let base_fog = rs_mix_oklab(K_C0, K_C1, clamp(d * 0.82 + persp * 0.20 + wisp, 0.0, 1.0));
    var col = rs_mix_oklab(base_fog, K_C2, clamp((lit * d * 0.74 + max(lit - 0.68, 0.0) * 0.42) * min(inten, 1.4), 0.0, 0.90));

    // Low grazing solar scatter through cloud crests
    let sun_p = rs_coord_aspect(uv) - vec2<f32>(K_P1.z, K_P1.w);
    let scatter = exp(-length(sun_p) * 2.6) * (0.45 + 0.55 * d);
    col = col + K_CA * scatter * K_P1.x * min(inten, 1.4);

    if (K_MODE == 1) {
        col = rs_tonemap_aces(col * 1.08);
    }

    return rs_finish(col, uv);
}
