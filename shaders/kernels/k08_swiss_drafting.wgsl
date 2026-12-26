// School 2 — Kernel 08: Swiss Drafting Sheet & Polar Astrolabe
// Modular golden-ratio architectural rules, geometric compass arcs, and vernier ticks.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.19;
    let p_unit = rs_coord(uv);
    let p = p_unit * sc;

    var col = K_C0;
    let r = length(p);
    let ang = rs_atan2_safe(p.y, p.x);

    if (K_MODE == 1) {
        // Polar Astrolabe: concentric azimuth circles, radial meridians, drifting vernier arcs
        let rings = rs_aa_grid(r * K_P0.y, 0.75);
        let spokes = rs_aa_grid((ang / RS_TAU) * 24.0 + t * 0.008, 0.55) * rs_sstep(0.08, 0.12, r);
        col = mix(col, K_C1, clamp((rings * 0.42 + spokes * 0.24) * inten, 0.0, 0.75));

        for (var i = 0; i < 3; i = i + 1) {
            let fi = f32(i);
            let rad = 0.16 + fi * 0.125;
            let ring_l = rs_aa_line(r - rad, 1.0);
            let sweep = sin(ang - t * (0.28 - fi * 0.08) + fi * 2.1);
            let arc_mask = rs_sstep(0.25, 0.35, sweep);
            col = mix(col, K_C2, clamp(ring_l * (0.30 + 0.55 * arc_mask) * inten, 0.0, 0.90));
        }

        // Accent astronomical pointer tick
        let ptr_ang = t * 0.14;
        let ptr_d = rs_sd_segment(p, vec2<f32>(0.0), vec2<f32>(cos(ptr_ang), sin(ptr_ang)) * 0.41);
        let needle = rs_aa_line(ptr_d, 0.85);
        col = mix(col, K_CA, clamp(needle * K_P1.x, 0.0, 0.88));
    } else {
        // Swiss Architectural Drafting Sheet: modular grid + compass construction circles + ticks
        let g_sub = max(rs_aa_grid(p.x * 16.0, 0.52), rs_aa_grid(p.y * 16.0, 0.52));
        let g_mod = max(rs_aa_grid(p.x * 4.0, 0.85), rs_aa_grid(p.y * 4.0, 0.85));
        col = mix(col, K_C1, clamp(g_sub * 0.22 + g_mod * 0.36, 0.0, 0.65));

        let c1 = rs_aa_line(rs_sd_circle(p - vec2<f32>(-0.14, 0.04 * sin(t * 0.2)), 0.28), 0.95);
        let c2 = rs_aa_line(rs_sd_circle(p - vec2<f32>(0.16, -0.04 * cos(t * 0.2)), 0.22), 0.85);
        let diag = rs_aa_line(p.x * 0.618 - p.y, 0.72);
        let box_d = rs_aa_line(rs_sd_box(p, vec2<f32>(0.36, 0.24)), 0.90);

        col = mix(col, K_C2, clamp(max(max(c1, c2), max(diag * 0.55, box_d)) * 0.72 * inten, 0.0, 0.9));

        // Surgical vermilion registration + ticks at construction corners
        let corner = abs(p) - vec2<f32>(0.36, 0.24);
        let tick_h = rs_aa_line(corner.y, 0.95) * rs_sstep_inv(0.022, 0.026, abs(corner.x));
        let tick_v = rs_aa_line(corner.x, 0.95) * rs_sstep_inv(0.022, 0.026, abs(corner.y));
        col = mix(col, K_CA, clamp(max(tick_h, tick_v) * K_P1.x, 0.0, 0.92));
    }

    return rs_finish(col, uv);
}
