// School 2 — Kernel 06: Isometric CAD & Rotated Blueprint Grid (Blueprint Iso Grid lineage)
// Zero-moire fwidth-AA drafting grid (30-deg ortho, true 60-deg isometric, or midnight CAD).
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.25;
    let p_unit = rs_coord(uv);
    let p = p_unit * sc;

    var col = K_C0;
    let grid_scale = K_P0.y;

    if (K_MODE == 1) {
        // True 60-degree / 120-degree isometric triangular CAD mesh + axonometric shading
        let a60 = RS_PI / 3.0;
        let q = p + vec2<f32>(t * 0.015, -t * 0.009);
        let u0 = q.x * grid_scale;
        let u1 = (q.x * cos(a60) + q.y * sin(a60)) * grid_scale;
        let u2 = (q.x * cos(a60) - q.y * sin(a60)) * grid_scale;

        let minor = max(rs_aa_grid(u0, 0.58), max(rs_aa_grid(u1, 0.58), rs_aa_grid(u2, 0.58)));
        let major = max(
            rs_aa_grid(u0 * 0.25, 0.92),
            max(rs_aa_grid(u1 * 0.25, 0.92), rs_aa_grid(u2 * 0.25, 0.92))
        );

        // Subtle animated axonometric facet tone modulation
        let cell = floor(vec2<f32>(u1 * 0.25, u2 * 0.25));
        let h = rs_hash12(cell);
        let facet = rs_sstep(0.58, 0.94, 0.5 + 0.5 * sin(t * 0.45 + h * RS_TAU));
        col = mix(col, K_C1, clamp(facet * 0.14 * inten, 0.0, 0.25));
        col = mix(col, K_C2, clamp((minor * 0.26 + major * 0.44) * inten, 0.0, 0.85));
    } else {
        // Favorite Anchor Blueprint Iso Grid / Midnight Schematic: crisp fwidth-AA rotated grid
        let angle = K_P0.w + sin(t * 0.18) * K_P0.z;
        let rot = rs_rot2(angle) * p + vec2<f32>(t * 0.012, 0.0);

        let minor = max(rs_aa_grid(rot.x * grid_scale, 0.62), rs_aa_grid(rot.y * grid_scale, 0.62));
        let major = max(
            rs_aa_grid(rot.x * grid_scale * 0.25, 0.95),
            rs_aa_grid(rot.y * grid_scale * 0.25, 0.95)
        );
        col = mix(col, K_C1, clamp(minor * 0.26 * inten, 0.0, 0.55));
        col = mix(col, K_C2, clamp(major * 0.46 * inten, 0.0, 0.82));

        // Subtle focal glow behind center reticle in dark schematic mode
        if (K_MODE == 2) {
            let glow = exp(-length(p_unit) * 3.8) * 0.22 * inten;
            col = col + K_CA * glow;
        }
    }

    // Center architectural registration crosshair + subtle corner ticks
    let ch_h = rs_aa_line(p_unit.y, 0.85) * rs_sstep_inv(0.082, 0.088, abs(p_unit.x));
    let ch_v = rs_aa_line(p_unit.x, 0.85) * rs_sstep_inv(0.082, 0.088, abs(p_unit.y));
    let ret_ring = rs_aa_line(length(p_unit) - 0.048, 0.72);
    let ret = max(max(ch_h, ch_v), ret_ring * K_P1.y);
    col = mix(col, K_CA, clamp(ret * K_P1.x, 0.0, 0.88));

    return rs_finish(col, uv);
}
