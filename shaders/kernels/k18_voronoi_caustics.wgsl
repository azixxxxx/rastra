// School 5 — Kernel 18: Refracted Voronoi Caustics (Obsidian / Shallow Pool / Chromatic)
// Sin-free dual-layer Voronoi caustic webs with optional subtle prismatic RGB dispersion.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p = rs_coord(uv) * (K_P0.y * sc) + (frame.pointer - vec2<f32>(0.5)) * 0.05;

    let warp = rs_snoise(p * 0.45 + vec2<f32>(t * 0.06, -t * 0.05)) * K_P0.w;
    let pw = p + vec2<f32>(warp, -warp * 0.7);

    let v1 = rs_voronoi(pw, t, 0.42);
    let v2 = rs_voronoi(pw * 1.48 + vec2<f32>(2.7, -1.9), t * 1.12, 0.42);
    let fw1 = max(length(fwidth(pw)), 1e-4) * rs_dpr_optical();
    let core1 = 1.0 - rs_sstep(0.0, fw1 * 2.1, v1.y);
    let core2 = 1.0 - rs_sstep(0.0, fw1 * 2.5, v2.y);
    let web1 = clamp(exp(-v1.y * (K_P0.z * 1.24)) * 0.82 + core1 * 0.46, 0.0, 1.25);
    let web2 = clamp(exp(-v2.y * (K_P0.z * 1.60)) * 0.72 + core2 * 0.34, 0.0, 1.10);
    let glint = max(rs_micro_detail(pw + vec2<f32>(t * 0.12, -t * 0.09), 3.4), 0.0) * (web1 + web2) * 0.18;
    let focus = 0.66 + 0.34 * rs_vignette(uv, 0.22, 1.15);

    var col = K_C0;

    if (K_MODE == 1) {
        // Chromatic Dispersion Caustics: crisp optical RGB filament dispersion
        let vr = rs_voronoi(pw + vec2<f32>(0.026, 0.011), t, 0.42);
        let vb = rs_voronoi(pw - vec2<f32>(0.026, 0.011), t, 0.42);
        let cr = clamp(exp(-vr.y * (K_P0.z * 1.24)) * 0.82 + (1.0 - rs_sstep(0.0, fw1 * 2.1, vr.y)) * 0.44, 0.0, 1.25);
        let cg = web1;
        let cb = clamp(exp(-vb.y * (K_P0.z * 1.24)) * 0.82 + (1.0 - rs_sstep(0.0, fw1 * 2.1, vb.y)) * 0.44, 0.0, 1.25);
        let disp = vec3<f32>(cr, cg, cb);
        col = col + (K_C1 * 0.55 + disp * 0.62) * (0.44 + 0.35 * web2) * inten;
        col = col + K_CA * (rs_pow_safe(web1 * web2, 0.90) + glint) * K_P1.x * inten;
        col = rs_tonemap_aces(col * focus * 1.16);
    } else if (K_MODE == 2) {
        // Bright Sunlit Shallow Pool Caustics (light travertine/azure water)
        let pool_bg = rs_mix_oklab(K_C0, K_C1, rs_sstep(0.0, 1.0, uv.y) * 0.55 + v1.x * 0.16);
        let bright = clamp((web1 * 0.58 + web2 * 0.34 + rs_pow_safe(web1 * web2, 0.85) * 0.48 + glint) * inten, 0.0, 1.15);
        col = rs_mix_oklab(pool_bg, K_C2, clamp(bright * 0.64, 0.0, 0.85));
        col = col + K_CA * (rs_pow_safe(web1 * web2, 1.1) + core1 * core2 * 0.5) * K_P1.x * inten;
    } else {
        // Obsidian Caustics (deep volcanic stone + crisp silver-teal caustic filaments)
        let stone_grain = rs_micro_detail(p, 5.5) * 0.012;
        col = K_C0 + vec3<f32>(stone_grain) + K_C1 * (web1 * 0.44 + web2 * 0.25) * inten;
        col = col + K_C2 * (rs_pow_safe(web1 * web2, 0.82) * 0.66 + glint) * inten;
        col = col + K_CA * (rs_pow_safe(web1, 2.2) + core1 * 0.22) * K_P1.x * inten;
        col = rs_tonemap_aces(col * focus * 1.14);
    }

    return rs_finish(col, uv);
}
