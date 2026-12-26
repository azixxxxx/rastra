// School 7 — Kernel 27: Concrete Light Slits, Cathedral Haze & Shadow Louvers
// Crisp Tadao Ando board-formed concrete walls with architectural light apertures & beams.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.25;
    let p_unit = rs_coord(uv);
    let p = p_unit * sc;

    // Smooth board-formed architectural concrete with crisp joint seams (zero blotchy clouds!)
    let micro = (rs_hash12(floor(uv * rs_res() / max(frame.dpr, 1.0))) - 0.5) * 0.018;
    let soft_var = (rs_snoise(p * 2.8) * 0.5 + 0.5) * 0.025;
    var col = rs_mix_oklab(K_C0, K_C1, clamp(0.52 - p_unit.y * 0.55 + soft_var, 0.0, 1.0)) + vec3<f32>(micro);

    let seam_x = rs_aa_grid(p.x * 2.5, 0.65);
    let seam_y = rs_aa_grid(p.y * 1.8, 0.65);
    let seam_mul = select(0.84, 0.93, K_MODE == 2);
    col = mix(col, col * seam_mul, clamp(max(seam_x, seam_y) * 0.72, 0.0, 0.72));

    if (K_MODE == 1) {
        // Cathedral Volumetric Haze: 3 staggered diagonal sanctuary sun shafts
        let rot = rs_rot2(0.42 + 0.04 * sin(t * 0.12)) * p;
        let dust = rs_snoise(vec2<f32>(rot.x * 2.6, rot.y * 1.6 - t * 0.10)) * 0.5 + 0.5;
        var light_acc = 0.0;
        for (var i = 0; i < 3; i = i + 1) {
            let fi = f32(i) - 1.0;
            let cx = fi * 0.24 + 0.05 * sin(t * 0.15 + fi * 1.4);
            let w = 0.058 + 0.048 * uv.y;
            let beam = exp(-rs_pow_safe(abs(rot.x - cx) / w, 1.85));
            light_acc = light_acc + beam * (0.70 - abs(fi) * 0.16);
        }
        let haze = 0.78 + 0.22 * dust;
        col = col + K_C2 * light_acc * haze * 0.64 * min(inten, 1.5);
        col = col + K_CA * rs_pow_safe(light_acc, 1.8) * K_P1.x * min(inten, 1.5);
        col = rs_tonemap_aces(col * 1.12);
    } else if (K_MODE == 2) {
        // Shadow Louvers: calm horizontal Venetian architectural sun stripes on plaster wall
        let tilt = p.y * K_P0.y + p.x * 0.16 + 0.08 * sin(t * 0.18);
        let louver = rs_sstep(-0.22, 0.28, sin(tilt * RS_TAU));
        let window_mask = rs_sstep_inv(0.42, 0.56, abs(p_unit.x)) * rs_sstep_inv(0.38, 0.48, abs(p_unit.y));
        let light = louver * (0.28 + 0.72 * window_mask);
        col = rs_mix_oklab(col * 0.78, K_C2, clamp(light * 0.56 * min(inten, 1.4), 0.0, 0.78));
        col = col + K_CA * rs_sstep(0.75, 0.98, light) * K_P1.x * min(inten, 1.4);
    } else {
        // Concrete Light Slits: 3 crisp Tadao Ando vertical light apertures + soft floor bounce
        var slit_glow = 0.0;
        var slit_core = 0.0;
        for (var i = 0; i < 3; i = i + 1) {
            let fi = f32(i) - 1.0;
            let cx = fi * 0.22 + 0.015 * sin(t * 0.22 + fi);
            let sd = rs_sd_box(p - vec2<f32>(cx, -0.02), vec2<f32>(0.016, 0.34));
            let core = rs_aa_fill(sd);
            let glow = exp(-max(sd, 0.0) * 14.0);
            slit_core = max(slit_core, core);
            slit_glow = slit_glow + glow * (0.54 - abs(fi) * 0.10);
        }
        let bounce = exp(-abs(p_unit.y - 0.36) * 12.0) * slit_glow * 0.48;
        col = col + K_C2 * (slit_glow * 0.46 + bounce) * min(inten, 1.5);
        col = col + K_CA * slit_glow * K_P1.x * min(inten, 1.5);
        col = mix(col, K_C2, clamp(slit_core * 0.94, 0.0, 0.98));
        col = rs_tonemap_aces(col * 1.10);
    }

    return rs_finish(col, uv);
}
