// School 10 — Kernel 37: Organic Voronoi Cellular Silk (Cellular Silk / Obsidian Honeycomb / Amber)
// Smooth backlit cellular membranes with soft subsurface relief and crisp recessed seams.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.35;
    let p_unit = rs_coord(uv);
    let p = p_unit * (K_P0.y * sc);

    let warp = rs_curl(p * 0.35 + vec2<f32>(t * 0.05, -t * 0.04)) * K_P0.w;
    let v = rs_voronoi(p + warp, t, 0.44);

    // Smooth dome profile inside each organic cell + soft membrane edge
    let cell_dome = rs_sstep(0.0, 0.68, v.y);
    let seam = exp(-v.y * K_P0.z);
    let tint_var = 0.85 + 0.30 * v.z;

    var col = rs_mix_oklab(K_C0, K_C1 * clamp(tint_var, 0.78, 1.12), cell_dome);

    if (K_MODE == 1) {
        // Obsidian Honeycomb: matte dark cellular relief with recessed silver-gold seams
        col = col + K_C2 * seam * 0.42 * min(inten, 1.5);
        col = col + K_CA * rs_pow_safe(seam, 2.2) * K_P1.x * min(inten, 1.5);
        col = col * (0.76 + 0.24 * rs_vignette(uv, 0.28, 1.15));
        col = rs_tonemap_aces(col * 1.14);
    } else if (K_MODE == 2) {
        // Amber Ambergris Cells: translucent backlit subsurface honey-alabaster glow
        let backlight = exp(-length(p_unit) * 1.75);
        let subsurf = (1.0 - v.x * 0.85) * (0.45 + 0.55 * backlight);
        col = rs_mix_oklab(K_C0, K_C2, clamp(subsurf * 0.78 * min(inten, 1.4), 0.0, 0.92));
        col = mix(col, K_CA, clamp(seam * 0.45 * min(inten, 1.4), 0.0, 0.65));
    } else {
        // Pearl-Limestone Cellular Silk: gentle museum daylight across organic membranes
        let spec = rs_pow_safe(1.0 - min(v.x, 1.0), 3.0) * 0.24 * min(inten, 1.4);
        col = rs_mix_oklab(col, K_C2, clamp(spec + cell_dome * 0.22, 0.0, 0.65));
        col = mix(col, K_CA, clamp(seam * K_P1.x * min(inten, 1.4), 0.0, 0.45));
    }

    return rs_finish(col, uv);
}
