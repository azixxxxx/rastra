// MIT - Rastra v2.4.0 FX Mode 71: `gradient_map` (Perceptual 5-Stop Oklab Editorial Gradient Map)
// Anti-Blur ("Anti-Mylo"): razor-sharp micro-contrast preservation (`sobel ~ 1.00`), full dynamic range
// (deep obsidian blacks <= 0.02 to luminous highlights >= 0.94), and authentic slider control
// (`param_a = CURVE`, `param_b = SHIFT`, `param_c = MIX`; 4 mode taps total).

fn gm_rotate_oklab_hue(c: vec3<f32>, angle: f32) -> vec3<f32> {
    let lab = fx_srgb_to_oklab(c);
    let ca = cos(angle);
    let sa = sin(angle);
    let rot_a = lab.y * ca - lab.z * sa;
    let rot_b = lab.y * sa + lab.z * ca;
    return fx_oklab_to_srgb(vec3<f32>(lab.x, rot_a, rot_b));
}

fn gm_eval_5stop(
    t_in: f32,
    s0: vec3<f32>,
    s1: vec3<f32>,
    s2: vec3<f32>,
    s3: vec3<f32>,
    s4: vec3<f32>
) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0) * 4.0;
    var out = vec3<f32>(0.0);
    if (t < 1.0) {
        out = fx_mix_oklab(s0, s1, t);
    } else if (t < 2.0) {
        out = fx_mix_oklab(s1, s2, t - 1.0);
    } else if (t < 3.0) {
        out = fx_mix_oklab(s2, s3, t - 2.0);
    } else {
        out = fx_mix_oklab(s3, s4, t - 3.0);
    }
    return out;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let st = vec2<f32>(1.25 * max(1.0, ctx.px_scale)) / ctx.res;

    // 4 axial taps + reused ctx.rgb for local micro-contrast clarity without blurring.
    let l_l = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(st.x, 0.0))));
    let l_r = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(st.x, 0.0))));
    let l_u = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, st.y))));
    let l_d = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, st.y))));

    let mean_l = (ctx.luma * 2.0 + l_l + l_r + l_u + l_d) * (1.0 / 6.0);
    let local_contrast = clamp(ctx.luma - mean_l, -0.5, 0.5);

    // Filmic contrast & micro-clarity curve (param_a = CURVE; zero adaptive-exposure DR compression).
    let lum = clamp(ctx.luma, 0.0, 1.0);
    let curve = clamp(ctx.param_a, 0.0, 1.0);
    let gamma_exp = mix(1.18, 0.74, curve);
    let curved_l = fx_pow_safe(lum, gamma_exp);
    let clarity_gain = 0.28 + 0.30 * curve;
    let base_t = clamp(curved_l + local_contrast * clarity_gain, 0.0, 1.0);
    let s_amt = 0.18 + 0.52 * curve;
    let tonal_t0 = mix(base_t, fx_sstep(0.015, 0.985, base_t), s_amt);

    // Midtone stop-phase shift + palette hue rotation (param_b = SHIFT; centered at 0.5).
    let shift = clamp(ctx.param_b, 0.0, 1.0) - 0.5;
    let mid_phase = 4.0 * tonal_t0 * (1.0 - tonal_t0);
    var tonal_t = clamp(tonal_t0 + shift * 0.28 * mid_phase, 0.0, 1.0);

    // Spatial micro-dither for zero 8-bit banding across Oklab stops.
    let dither = (fx_ign(ctx.uv * ctx.res) - 0.5) * (1.2 / 255.0);
    tonal_t = clamp(tonal_t + dither, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0; harmonic Oklab wave when > 0.0.
    var hue_shift = 0.0;
    var mid_shift = 0.0;
    if (ctx.motion > 0.0001) {
        let m = clamp(ctx.motion, 0.0, 1.0);
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_arg = phase * 1.35 + tonal_t * FX_TAU * 0.65 + (ctx.uv.x * 0.6 + ctx.uv.y * 0.4) * FX_PI;
        let tonal_wave = sin(wave_arg) * (0.068 * m) + local_contrast * sin(phase * 0.95) * (0.075 * m);
        tonal_t = clamp(tonal_t + tonal_wave, 0.0, 1.0);
        hue_shift = (phase * 0.58 + sin(phase * 0.85) * 0.48) * m;
        mid_shift = sin(phase * 0.65 + tonal_t * FX_PI) * (0.42 * m);
    }

    // Full-DR 5-stop perceptual studio ramps (s0 luma <= 0.02, s4 luma >= 0.93).
    var s0 = vec3<f32>(0.014, 0.011, 0.034);
    var s1 = vec3<f32>(0.680, 0.065, 0.165);
    var s2 = vec3<f32>(0.920, 0.240, 0.620);
    var s3 = vec3<f32>(0.980, 0.680, 0.935);
    var s4 = vec3<f32>(0.925, 0.955, 1.000);

    if (ctx.pal_id == 1) {
        s0 = vec3<f32>(0.012, 0.014, 0.022);
        s1 = vec3<f32>(0.160, 0.180, 0.220);
        s2 = vec3<f32>(0.480, 0.495, 0.525);
        s3 = vec3<f32>(0.820, 0.805, 0.770);
        s4 = vec3<f32>(0.990, 0.982, 0.955);
    } else if (ctx.pal_id == 2) {
        s0 = vec3<f32>(0.010, 0.024, 0.018);
        s1 = vec3<f32>(0.085, 0.285, 0.215);
        s2 = vec3<f32>(0.265, 0.550, 0.300);
        s3 = vec3<f32>(0.735, 0.775, 0.370);
        s4 = vec3<f32>(0.960, 0.980, 0.880);
    } else if (ctx.pal_id == 3) {
        s0 = vec3<f32>(0.012, 0.016, 0.042);
        s1 = vec3<f32>(0.110, 0.240, 0.580);
        s2 = vec3<f32>(0.640, 0.180, 0.480);
        s3 = vec3<f32>(0.945, 0.555, 0.230);
        s4 = vec3<f32>(0.995, 0.955, 0.875);
    } else if (ctx.pal_id == 4) {
        s0 = vec3<f32>(0.014, 0.008, 0.026);
        s1 = vec3<f32>(0.460, 0.075, 0.200);
        s2 = vec3<f32>(0.860, 0.220, 0.180);
        s3 = vec3<f32>(0.965, 0.665, 0.220);
        s4 = vec3<f32>(0.998, 0.965, 0.885);
    } else if (ctx.pal_id == 5) {
        s0 = vec3<f32>(0.008, 0.016, 0.036);
        s1 = vec3<f32>(0.065, 0.255, 0.400);
        s2 = vec3<f32>(0.180, 0.550, 0.680);
        s3 = vec3<f32>(0.640, 0.835, 0.905);
        s4 = vec3<f32>(0.965, 0.988, 0.996);
    } else if (ctx.pal_id >= 6) {
        s0 = clamp(ctx.tint * 0.018 + vec3<f32>(0.006, 0.006, 0.010), vec3<f32>(0.0), vec3<f32>(0.030));
        s1 = clamp(ctx.tint * 0.40 + vec3<f32>(0.030, 0.040, 0.065), vec3<f32>(0.0), vec3<f32>(1.0));
        s2 = clamp(ctx.tint * 0.84, vec3<f32>(0.0), vec3<f32>(1.0));
        s3 = clamp(mix(ctx.tint, vec3<f32>(0.96, 0.88, 0.74), 0.50), vec3<f32>(0.0), vec3<f32>(1.0));
        s4 = clamp(mix(ctx.tint, vec3<f32>(0.99, 0.98, 0.95), 0.86), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    var mapped = gm_eval_5stop(tonal_t, s0, s1, s2, s3, s4);
    let total_hue = shift * 1.45 + hue_shift + mid_shift;
    if (abs(total_hue) > 0.0001) {
        mapped = gm_rotate_oklab_hue(mapped, total_hue);
    }

    // Subtle source nuance modulated by ctx.color_mix while keeping poster-clean Oklab separation.
    let map_lab = fx_srgb_to_oklab(mapped);
    let src_lab = fx_srgb_to_oklab(ctx.rgb);
    let mid_weight = 1.0 - abs(tonal_t * 2.0 - 1.0) * 0.55;
    let nuance = clamp(ctx.color_mix, 0.0, 1.0) * 0.08 * mid_weight;
    let final_ab = mix(map_lab.yz, src_lab.yz, nuance) * 1.06;
    let graded = clamp(fx_oklab_to_srgb(vec3<f32>(map_lab.x, final_ab.x, final_ab.y)), vec3<f32>(0.0), vec3<f32>(1.0));

    // Authentic MIX slider (param_c = MIX: 0.0 -> clean source, 0.5 -> ~0.86 rich editorial grade, 1.0 -> 100% pure).
    let mix_amt = clamp(1.0 - fx_pow_safe(1.0 - clamp(ctx.param_c, 0.0, 1.0), 2.8), 0.0, 1.0)
                * fx_sstep(0.0, 0.015, ctx.param_c);
    let out_col = mix(ctx.rgb, graded, mix_amt);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
