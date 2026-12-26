// School 4 — Kernel 16: Op-Art Moire, Rotating Prisms & Vesica Optics
// Band-limited fwidth-AA optical interference, faceted Bauhaus prisms, and geometric lenses.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.33;
    let p = rs_coord(uv) * sc;

    var col = K_C0;

    if (K_MODE == 1) {
        // Rotating Prisms: faceted isometric rhombic tiles catching studio raking light
        let q = p * (K_P0.y * 0.55);
        let a = vec2<f32>(q.x + q.y * 0.57735, q.y * 1.1547);
        let cid = floor(a);
        let f = fract(a) - vec2<f32>(0.5);
        let h = rs_hash12(cid);
        let rot_phase = t * 0.42 + (cid.x - cid.y) * 0.35 + h * RS_TAU;
        let tilt = sin(rot_phase);
        let facet_t = clamp(0.5 + 0.45 * tilt * sign(f.x + f.y + 1e-4), 0.0, 1.0);
        let edge = max(rs_aa_grid(a.x, 0.72), max(rs_aa_grid(a.y, 0.72), rs_aa_line(f.x + f.y, 0.65)));

        col = rs_mix_oklab(K_C0, K_C1, facet_t);
        col = rs_mix_oklab(col, K_C2, rs_sstep(0.68, 0.98, facet_t) * 0.55 * inten);
        col = mix(col, K_CA, clamp(step(0.92, h) * rs_sstep(0.45, 0.9, tilt) * 0.65 * inten, 0.0, 0.78));
        col = mix(col, K_C0 * 0.65, clamp(edge * 0.45, 0.0, 0.65));
    } else if (K_MODE == 2) {
        // Vesica Optics: intersecting architectural circles forming luminous geometric lenses
        let off = vec2<f32>(0.155 + 0.045 * sin(t * 0.28), 0.03 * cos(t * 0.22));
        let d1 = rs_sd_circle(p - off, 0.32);
        let d2 = rs_sd_circle(p + off, 0.32);
        let d3 = rs_sd_circle(p - vec2<f32>(0.0, 0.14 * cos(t * 0.24)), 0.24);

        let m1 = rs_aa_fill(d1);
        let m2 = rs_aa_fill(d2);
        let vesica = m1 * m2;
        let rings = max(
            rs_aa_grid(length(p - off) * 18.0 - t * 0.35, 0.72),
            rs_aa_grid(length(p + off) * 18.0 - t * 0.35, 0.72)
        );
        col = rs_mix_oklab(K_C0, K_C1, clamp((m1 + m2) * 0.34, 0.0, 0.72));
        col = rs_mix_oklab(col, K_C2, clamp(vesica * 0.68 * inten, 0.0, 0.85));
        col = mix(col, K_C2, clamp(rings * vesica * 0.42 * inten, 0.0, 0.65));

        let rim = max(rs_aa_line(d1, 0.95), max(rs_aa_line(d2, 0.95), rs_aa_line(d3, 0.78)));
        col = mix(col, K_CA, clamp(rim * K_P1.x, 0.0, 0.9));
    } else {
        // Op-Art Moire: serene concentric harmonic wave interference (strictly fwidth-AA!)
        let c1 = vec2<f32>(0.16 * sin(t * 0.25), 0.08 * cos(t * 0.19));
        let c2 = vec2<f32>(-0.16 * cos(t * 0.21), -0.08 * sin(t * 0.23));
        let r1 = length(p - c1) * K_P0.y;
        let r2 = length(p - c2) * (K_P0.y * 1.06);

        let l1 = rs_aa_grid(r1 - t * 0.25, 0.85);
        let l2 = rs_aa_grid(r2 - t * 0.22, 0.85);
        let band = clamp(l1 * 0.55 + l2 * 0.55 - l1 * l2 * 0.35, 0.0, 1.0);
        col = rs_mix_oklab(K_C0, K_C1, band * clamp(inten, 0.4, 1.35));

        let axis = rs_aa_line(p.y, 0.72) * rs_sstep_inv(0.38, 0.42, abs(p.x));
        col = mix(col, K_CA, clamp(axis * K_P1.x, 0.0, 0.88));
    }

    return rs_finish(col, uv);
}
