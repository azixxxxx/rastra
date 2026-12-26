// School 10 — Kernel 40: Zen Sand Garden & Kyoto Stone Ripples (Karesansui)
// Peaceful raked gravel grooves curving smoothly around calm sculpted river stones.
fn k40_stone_sdf(p: vec2<f32>, c: vec2<f32>, rad: vec2<f32>, ang: f32) -> f32 {
    let q = rs_rot2(ang) * (p - c);
    return length(q / rad) * min(rad.x, rad.y) - min(rad.x, rad.y);
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord(uv) * sc;

    // Twin sculptural Zen river stones
    let s1_c = vec2<f32>(-0.20, 0.05);
    let s2_c = vec2<f32>(0.24, -0.09);
    let d1 = k40_stone_sdf(p, s1_c, vec2<f32>(0.105, 0.072), 0.32);
    let d2 = k40_stone_sdf(p, s2_c, vec2<f32>(0.078, 0.056), -0.45);
    let d_stones = min(d1, d2);

    // Smooth potential flow: parallel raked garden grooves bending into concentric stone rings
    let ring_blend = rs_sstep_inv(0.02, 0.24, d_stones);
    let linear_groove = p.y * K_P0.y + 0.14 * sin(p.x * 3.2 + t * 0.12);
    let ring_groove = d_stones * (K_P0.y * 1.12) - t * 0.18;
    let groove_coord = mix(linear_groove, ring_groove, ring_blend);

    // Band-limited raked sand ridge lighting (zero aliasing at 360p or high scale!)
    let gr_aa = clamp(1.0 - fwidth(groove_coord) * 0.25, 0.0, 1.0);
    let ridge = sin(groove_coord * RS_TAU) * gr_aa;
    let slope = cos(groove_coord * RS_TAU) * gr_aa;

    // Fine mineral sand grain (subtle & DPR-safe)
    let sand_g = (rs_vnoise(p * 72.0) - 0.5) * 0.03 * clamp(1.0 - fwidth(p.x * 72.0) * 0.18, 0.0, 1.0);
    let lit = clamp(0.5 + 0.34 * slope + 0.14 * ridge, 0.0, 1.0);

    var col = rs_mix_oklab(K_C0, K_C1, lit) + vec3<f32>(sand_g);

    // Soft cast shadow beside stones on raked sand
    let sh1 = k40_stone_sdf(p - vec2<f32>(0.028, 0.024), s1_c, vec2<f32>(0.105, 0.072), 0.32);
    let sh2 = k40_stone_sdf(p - vec2<f32>(0.024, 0.020), s2_c, vec2<f32>(0.078, 0.056), -0.45);
    let shadow = rs_sstep_inv(-0.01, 0.055, min(sh1, sh2));
    col = col * (1.0 - shadow * 0.32);

    // Sculpted river stone shading with subtle directional moss / mineral highlight
    let stone_m = rs_aa_fill(d_stones);
    let s_tex = rs_fbm3(p * 18.0);
    let s_light = clamp(0.45 - (p.x - select(s2_c.x, s1_c.x, d1 < d2)) * 3.5 - (p.y - select(s2_c.y, s1_c.y, d1 < d2)) * 4.0, 0.0, 1.0);
    let stone_col = rs_mix_oklab(K_C2 * 0.55, K_C2 * 1.08, clamp(s_light * 0.72 + s_tex * 0.28, 0.0, 1.0));
    let stone_rim = rs_aa_line(d_stones, 0.75) * rs_sstep(0.35, 0.85, s_light);
    col = mix(col, stone_col + K_CA * stone_rim * K_P1.x * min(inten, 1.4), clamp(stone_m, 0.0, 1.0));

    return rs_finish(col, uv);
}
