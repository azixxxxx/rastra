// School 9 — Kernel 34: Architectural Terrazzo Stone (Venetian Terrazzo / Noir Terrazzo)
// Calm honed stone matrix embedded with crisp fwidth-AA faceted mineral aggregate chips.
fn k34_chip(p: vec2<f32>, cell_scale: f32, t: f32, seed_off: f32) -> vec2<f32> {
    let g = p * cell_scale;
    let cid = floor(g);
    let f = fract(g) - vec2<f32>(0.5);
    let h = rs_hash22(cid + vec2<f32>(seed_off, 13.7));
    let h2 = rs_hash22(cid + vec2<f32>(seed_off * 2.3 + 5.1, 29.3));

    let off = (h - vec2<f32>(0.5)) * 0.44;
    let ang = h2.x * RS_TAU + sin(t * 0.08 + h.y * RS_TAU) * 0.04;
    let q = rs_rot2(ang) * (f - off);

    // Asymmetric polygonal mineral chip via angled box/hex intersection
    let half_sz = vec2<f32>(0.09 + 0.13 * h2.x, 0.07 + 0.11 * h2.y);
    let sd1 = rs_sd_box(q, half_sz);
    let sd2 = rs_sd_hex(q * vec2<f32>(1.15, 0.92), min(half_sz.x, half_sz.y) * 1.18);
    let sd = max(sd1, sd2 * 0.85);

    let exists = step(0.46, h.x);
    let mask = rs_aa_fill(sd) * exists;
    return vec2<f32>(mask, h2.y);
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p_unit = rs_coord(uv);
    let p = (p_unit + vec2<f32>(t * 0.008, -t * 0.005)) * sc;

    // Subtle honed plaster / basalt stone matrix
    let stone_var = (rs_fbm3(p * 5.2) - 0.5) * 0.045;
    var col = K_C0 + vec3<f32>(stone_var);

    // Layer 1: Larger primary mineral chips
    let c1 = k34_chip(p, K_P0.y, t, 1.0);
    let chip1_col = select(K_C1, K_C2, c1.y > 0.52);
    col = mix(col, chip1_col, clamp(c1.x * 0.86 * min(inten, 1.25), 0.0, 0.94));

    // Layer 2: Medium secondary flecks (terracotta / brass / quartz accent)
    let c2 = k34_chip(p + vec2<f32>(0.37, 0.21), K_P0.y * 1.65, t, 17.0);
    let chip2_col = select(K_C2, K_CA, c2.y > 0.62);
    col = mix(col, chip2_col, clamp(c2.x * 0.84 * min(inten, 1.25), 0.0, 0.92));

    // Layer 3: Fine mineral dust aggregate
    let c3 = k34_chip(p - vec2<f32>(0.19, 0.43), K_P0.y * 2.8, t, 43.0);
    let chip3_col = rs_mix_oklab(K_C1, K_C2, c3.y);
    col = mix(col, chip3_col, clamp(c3.x * 0.62 * min(inten, 1.25), 0.0, 0.78));

    // Soft gallery raking sunlight across the honed slab
    let light = rs_sstep(-0.65, 0.65, -p_unit.x * 0.6 - p_unit.y * 0.45);
    col = col * (0.93 + 0.09 * light);

    return rs_finish(col, uv);
}
