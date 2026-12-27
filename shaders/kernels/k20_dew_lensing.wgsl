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
    let fw_p = max(length(fwidth(p)), 1e-4);
    let w_aa = fw_p * 0.55;
    let w_rim = fw_p * (0.85 * rs_dpr_optical());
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

            let sd = d - rad;
            let inside = 1.0 - rs_sstep(-w_aa, w_aa, sd);
            let light_bias = 0.42 + 0.58 * rs_sstep(-rad, rad, -(delta.x + delta.y));
            let meniscus = (1.0 - rs_sstep(max(w_rim - w_aa, 0.0), w_rim + w_aa, abs(sd))) * light_bias;
            let rim = (exp(-abs(sd) * (K_P0.z * 1.45)) * 0.55 + meniscus * 0.72) * light_bias;
            let spec_pos = delta + vec2<f32>(rad * 0.36, rad * 0.36);
            let spec_core = (1.0 - rs_sstep(-w_aa, w_aa, length(spec_pos) - rad * 0.14)) * inside;
            let spec = (exp(-length(spec_pos) * (24.0 / max(rad, 0.08))) * 0.65 + spec_core * 0.52) * inside;
            let caustic_pos = delta - vec2<f32>(rad * 0.28, rad * 0.28);
            let caustic = exp(-length(caustic_pos) * (14.0 / max(rad, 0.08))) * inside * 0.28;
            let sh_d = length(delta - vec2<f32>(rad * 0.20, rad * 0.24));
            let sh = (1.0 - rs_sstep(rad * 0.68, rad * 1.18, sh_d)) * (1.0 - inside);

            rim_acc = rim_acc + rim + caustic;
            spec_acc = spec_acc + spec;
            shadow_acc = shadow_acc + sh;
            lens_acc = lens_acc + inside * 0.60;
            refr_vec = refr_vec + delta * inside * 0.82;
        }
    }

    let ceramic_micro = rs_micro_detail(p_unit, 26.0) * 0.016;
    col = col + vec3<f32>(ceramic_micro);

    if (K_MODE == 1) {
        // Frosted Morning Dew Lens: refracts cool slate-cobalt dawn light through crisp beads
        let refr_uv = clamp(uv + refr_vec * 0.14, vec2<f32>(0.0), vec2<f32>(1.0));
        let bg_refr = rs_mix_oklab(K_C0 * 1.04, K_C1 * 0.88, clamp(refr_uv.y * 0.95 + 0.12 * sin(refr_uv.x * 3.1 + t * 0.15), 0.0, 1.0));
        col = rs_mix_oklab(col, bg_refr, clamp(lens_acc * 1.15, 0.0, 0.88));
    } else {
        // Celadon Ceramic Glaze wash with fine stoneware micro-crackle
        let glaze = sin(p.x * 0.75 + p.y * 0.55 + t * 0.18) * 0.030;
        col = col + vec3<f32>(glaze, glaze * 1.1, glaze * 0.92);
        col = rs_mix_oklab(col, K_C1 * 0.88, clamp(lens_acc * 0.42, 0.0, 0.40));
    }

    col = col * (1.0 - clamp(shadow_acc * 0.18, 0.0, 0.25));
    col = col + K_C2 * clamp(rim_acc * 0.28 + spec_acc * 0.46, 0.0, 0.60) * min(inten, 1.45);
    col = col + K_CA * clamp(rim_acc * K_P1.x * 1.15, 0.0, 0.26) * min(inten, 1.45);

    return rs_finish(col, uv);
}
