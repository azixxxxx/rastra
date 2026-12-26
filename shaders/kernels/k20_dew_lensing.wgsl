// School 5 — Kernel 20: Morning Dew Lensing & Celadon Ceramic Wash (Celadon Dew lineage)
// Physical condensation water beads with directional specular glint, soft shadow, and lensing.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p_unit = rs_coord(uv);
    let p = p_unit * (K_P0.y * sc) + (frame.pointer - vec2<f32>(0.5)) * 0.04;

    let grad_t = clamp(uv.y * 0.82 + 0.12 * sin(p_unit.x * 1.8 + t * 0.16), 0.0, 1.0);
    var col = rs_mix_oklab(K_C0, K_C1, grad_t);

    let cell = floor(p);
    let f = fract(p);
    var rim_acc = 0.0;
    var spec_acc = 0.0;
    var shadow_acc = 0.0;
    var lens_acc = 0.0;
    var refr_vec = vec2<f32>(0.0);

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = rs_hash22(cell + g + vec2<f32>(frame.seed * 0.3, 11.7));
            let center = g + vec2<f32>(0.5) + 0.34 * sin(vec2<f32>(t * 0.28) + o * RS_TAU);
            let delta = f - center;
            let d = length(delta);
            let rad = 0.12 + 0.14 * fract(o.x * 7.13);

            let inside = 1.0 - rs_sstep(rad * 0.72, rad, d);
            let rim = exp(-abs(d - rad) * K_P0.z) * (0.45 + 0.55 * rs_sstep(-rad, rad, -(delta.x + delta.y)));
            let spec_pos = delta + vec2<f32>(rad * 0.36, rad * 0.36);
            let spec = exp(-length(spec_pos) * (16.0 / max(rad, 0.08))) * inside;
            let sh_d = length(delta - vec2<f32>(rad * 0.22, rad * 0.26));
            let sh = (1.0 - rs_sstep(rad * 0.55, rad * 1.25, sh_d)) * (1.0 - inside);

            rim_acc = rim_acc + rim;
            spec_acc = spec_acc + spec;
            shadow_acc = shadow_acc + sh;
            lens_acc = lens_acc + inside * 0.55;
            refr_vec = refr_vec + delta * inside * 0.75;
        }
    }

    if (K_MODE == 1) {
        // Frosted Morning Dew Lens: subtly refracts cool slate-cobalt dawn light through beads
        let refr_uv = clamp(uv + refr_vec * 0.14, vec2<f32>(0.0), vec2<f32>(1.0));
        let bg_refr = rs_mix_oklab(K_C0 * 1.04, K_C1 * 0.88, clamp(refr_uv.y * 0.95 + 0.12 * sin(refr_uv.x * 3.1 + t * 0.15), 0.0, 1.0));
        col = rs_mix_oklab(col, bg_refr, clamp(lens_acc * 1.15, 0.0, 0.85));
    } else {
        // Celadon Ceramic Glaze wash
        let glaze = sin(p.x * 0.75 + p.y * 0.55 + t * 0.18) * 0.032;
        col = col + vec3<f32>(glaze, glaze * 1.1, glaze * 0.92);
        col = rs_mix_oklab(col, K_C1 * 0.88, clamp(lens_acc * 0.38, 0.0, 0.36));
    }

    col = col * (1.0 - clamp(shadow_acc * 0.16, 0.0, 0.22));
    col = col + K_C2 * clamp(rim_acc * 0.24 + spec_acc * 0.38, 0.0, 0.52) * min(inten, 1.45);
    col = col + K_CA * clamp(rim_acc * K_P1.x, 0.0, 0.22) * min(inten, 1.45);

    return rs_finish(col, uv);
}
