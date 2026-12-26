// School 3 — Kernel 12: Orbital Astrometry & Starlight Parallax (Orbital Arc Sweep lineage)
// Aspect-invariant fwidth-AA orbital rings, glowing trailing satellites, and fine pinpoint stars.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p_unit = rs_coord(uv);
    let p = p_unit * sc;

    let d = length(p);
    let ang = rs_atan2_safe(p.y, p.x);

    var col = rs_mix_oklab(K_C0 * 0.78, K_C0 * 1.15, rs_vignette(uv, 0.15, 1.05));

    // Soft atmospheric nebula backdrop wash
    let wash = rs_fbm3(p * 1.35 + vec2<f32>(t * 0.03, -t * 0.02));
    col = col + K_C1 * rs_sstep(0.32, 0.85, wash) * K_P0.w * inten;

    // 4 concentric fwidth-AA orbital rings (scale scales cleanly!)
    for (var i = 0; i < 4; i = i + 1) {
        let fi = f32(i);
        let radius = 0.11 + fi * 0.088;
        let ring = rs_aa_line(d - radius, 0.82);

        let dir = select(-1.0, 1.0, (i % 2) == 0);
        let orb_ang = t * (0.28 + fi * 0.08) * dir + fi * 1.95;
        let diff = abs(sin((ang - orb_ang) * 0.5));
        let trail = exp(-diff * 5.2);

        let ring_col = rs_mix_oklab(K_C1, K_C2, 0.45 + 0.55 * trail);
        col = mix(col, ring_col, clamp(ring * (0.34 + 0.56 * trail) * inten, 0.0, 0.92));

        let body_pos = vec2<f32>(cos(orb_ang), sin(orb_ang)) * radius;
        let bd = length(p - body_pos);
        let core = rs_aa_fill(bd - 0.0085);
        let halo = exp(-bd * 38.0) * 0.42;
        let bcol = select(K_C2, K_CA, i == 1);
        col = col + bcol * (core * 0.85 + halo) * min(inten, 1.5);
    }

    // Astrometric cross meridians & crisp pinpoint parallax stars in Mode 1
    if (K_MODE == 1) {
        let merid = max(rs_aa_line(p.x, 0.52), rs_aa_line(p.y, 0.52));
        col = mix(col, K_C1, clamp(merid * 0.24, 0.0, 0.4));

        for (var l = 0; l < 2; l = l + 1) {
            let fl = f32(l);
            let sg = (p_unit + vec2<f32>(t * (0.003 + fl * 0.002), -t * 0.0012)) * (22.0 + fl * 16.0);
            let scell = floor(sg);
            let sf = fract(sg) - vec2<f32>(0.5);
            let sh = rs_hash22(scell + vec2<f32>(fl * 13.7, 3.1));
            let sdist = length(sf - (sh - vec2<f32>(0.5)) * 0.62);
            let svis = step(0.958, rs_hash12(scell + vec2<f32>(fl * 29.0, 1.7)));
            let tw = 0.70 + 0.30 * sin(t * 1.4 + sh.x * RS_TAU);
            let sdot = exp(-sdist * (24.0 + fl * 10.0)) * tw;
            col = col + K_C2 * svis * sdot * (0.90 - fl * 0.28);
        }
    }

    // Center focal point
    let ctr = rs_aa_fill(d - 0.0085);
    col = mix(col, K_CA, clamp(ctr * K_P1.x, 0.0, 0.95));

    col = rs_tonemap_aces(col * 1.12);
    return rs_finish(col, uv);
}
