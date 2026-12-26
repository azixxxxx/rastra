// School 4 — Kernel 13: Kinetic Bauhaus Lattice (Kinetic Grid / Modular Monolith / Checker)
// Crisp fwidth-AA modular lattice, smooth harmonic tiles, complete + ticks, smooth accent fade.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.5;
    let p_unit = rs_coord(uv);
    let p = (p_unit + (frame.pointer - vec2<f32>(0.5)) * 0.03) * (K_P0.y * sc);

    let cid = floor(p);
    let f = fract(p) - vec2<f32>(0.5);
    let h = rs_hash12(cid + vec2<f32>(7.3, 13.1));

    var phase = sin(t * 0.65 + cid.x * 0.48 + cid.y * 0.34 + h * RS_TAU);
    if (K_MODE == 1) {
        // Diagonal checker wave (Swiss Checker Pulse)
        let parity = (i32(cid.x) + i32(cid.y)) & 1;
        let p_off = select(0.0, RS_PI * 0.5, parity == 1);
        phase = sin(t * 0.55 + (cid.x + cid.y) * 0.52 + p_off);
    }

    let p01 = phase * 0.5 + 0.5;
    let box_half = 0.21 + 0.18 * p01;
    let d_box = rs_sd_box(f, vec2<f32>(box_half));
    let fill = rs_aa_fill(d_box);

    var col = K_C0;
    col = rs_mix_oklab(col, K_C1, clamp(fill * (0.55 + 0.45 * p01), 0.0, 1.0));

    // Smoothly fading architectural accent squares (3-5 crisp Bauhaus marks always alive, zero pop!)
    let acc_wave = sin(t * 0.22 + h * RS_TAU * 3.0) * 0.5 + 0.5;
    let is_acc_cell = step(K_P0.z, h);
    let acc_fade = rs_sstep(0.36, 0.80, acc_wave) * rs_sstep(0.18, 0.72, p01);
    let sq_acc = rs_aa_fill(rs_sd_box(f, vec2<f32>(0.115)));
    col = mix(col, K_CA, clamp(sq_acc * is_acc_cell * acc_fade * K_P1.x * min(inten, 1.5), 0.0, 0.96));

    // Crisp fwidth-AA structural hairline grid
    let hairline = max(rs_aa_grid(p.x, 0.72), rs_aa_grid(p.y, 0.72));
    col = mix(col, K_C2, clamp(hairline * K_P0.w, 0.0, 0.88));

    // Complete Bauhaus + corner registration ticks (both horizontal AND vertical arms!)
    let edge_d = abs(f) - vec2<f32>(0.5);
    let tx = rs_aa_line(edge_d.x, 0.78) * rs_sstep_inv(0.095, 0.115, abs(edge_d.y));
    let ty = rs_aa_line(edge_d.y, 0.78) * rs_sstep_inv(0.095, 0.115, abs(edge_d.x));
    let plus_tick = max(tx, ty);
    col = mix(col, mix(K_C2, vec3<f32>(0.92), 0.35), clamp(plus_tick * K_P1.y * min(inten, 1.4), 0.0, 0.55));

    col = col * (0.86 + 0.14 * rs_vignette(uv, 0.42, 1.25));
    return rs_finish(col, uv);
}
