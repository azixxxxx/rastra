// MIT - Rastra v2.3.0 FX Mode 71: `gradient_map` (Electric Studio 5-Stop Oklab Gradient Map)
// 5-tap local clarity + adaptive exposure + high-impact obsidian-to-electric-orchid studio ramp
// with true velvety obsidian shadows, sharp S-curve punch, and harmonic Oklab motion.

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
    let st = vec2<f32>(1.5 * ctx.px_scale) / ctx.res;

    // 4-tap axial cross + reused ctx.rgb (4 mode taps) for local mean & micro-clarity.
    let l_l = fx_luma(fx_sample(ctx.uv - vec2<f32>(st.x, 0.0)));
    let l_r = fx_luma(fx_sample(ctx.uv + vec2<f32>(st.x, 0.0)));
    let l_u = fx_luma(fx_sample(ctx.uv - vec2<f32>(0.0, st.y)));
    let l_d = fx_luma(fx_sample(ctx.uv + vec2<f32>(0.0, st.y)));

    let mean_luma = (ctx.luma * 2.0 + l_l + l_r + l_u + l_d) * 0.16666667;
    let local_contrast = clamp(ctx.luma - mean_luma, -0.5, 0.5);

    // Balanced adaptive tonal ramp preserving true deep obsidian blacks and graphic editorial contrast.
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let lum = clamp(fx_luma(adapted), 0.0, 1.0);
    let lift_amt = clamp(0.18 + 0.28 * ctx.param_a, 0.12, 0.55);
    let lifted = mix(lum, sqrt(lum), lift_amt);
    let clarity_gain = 0.28 + 0.34 * ctx.param_b;
    let base_t = clamp(lifted + local_contrast * clarity_gain, 0.0, 1.0);
    var tonal_t = mix(base_t, fx_sstep(0.04, 0.96, base_t), 0.45);

    // Spatial micro-dither for zero-banding smoothness across Oklab stops.
    let dither = (fx_ign(ctx.uv * ctx.res) - 0.5) * (1.5 / 255.0);
    tonal_t = clamp(tonal_t + dither, 0.0, 1.0);

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0.
    var hue_shift = 0.0;
    var mid_shift = 0.0;
    if (ctx.motion > 0.0001) {
        let m = clamp(ctx.motion, 0.0, 1.0);
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_arg = phase * 1.35 + tonal_t * FX_TAU * 0.65 + (ctx.uv.x * 0.6 + ctx.uv.y * 0.4) * FX_PI;
        let tonal_wave = sin(wave_arg) * (0.072 * m) + local_contrast * sin(phase * 0.95) * (0.08 * m);
        tonal_t = clamp(tonal_t + tonal_wave, 0.0, 1.0);
        hue_shift = (phase * 0.60 + sin(phase * 0.85) * 0.52) * m;
        mid_shift = sin(phase * 0.65 + tonal_t * FX_PI) * (0.45 * m);
    }

    // Default Ref #40 electric studio 5-stop ramp:
    // true obsidian -> electric crimson -> vivid magenta-orchid -> luminous pastel pink -> ice-lavender.
    var s0 = vec3<f32>(0.020, 0.016, 0.048);
    var s1 = vec3<f32>(0.680, 0.065, 0.165);
    var s2 = vec3<f32>(0.920, 0.240, 0.620);
    var s3 = vec3<f32>(0.975, 0.640, 0.920);
    var s4 = vec3<f32>(0.840, 0.910, 1.000);

    if (ctx.pal_id == 1) {
        s0 = vec3<f32>(0.022, 0.025, 0.036);
        s1 = vec3<f32>(0.160, 0.180, 0.220);
        s2 = vec3<f32>(0.480, 0.495, 0.525);
        s3 = vec3<f32>(0.810, 0.795, 0.760);
        s4 = vec3<f32>(0.985, 0.975, 0.945);
    } else if (ctx.pal_id == 2) {
        s0 = vec3<f32>(0.020, 0.055, 0.045);
        s1 = vec3<f32>(0.085, 0.285, 0.215);
        s2 = vec3<f32>(0.265, 0.550, 0.300);
        s3 = vec3<f32>(0.720, 0.760, 0.360);
        s4 = vec3<f32>(0.950, 0.970, 0.860);
    } else if (ctx.pal_id == 3) {
        s0 = vec3<f32>(0.024, 0.030, 0.095);
        s1 = vec3<f32>(0.110, 0.240, 0.580);
        s2 = vec3<f32>(0.640, 0.180, 0.480);
        s3 = vec3<f32>(0.940, 0.540, 0.220);
        s4 = vec3<f32>(0.990, 0.945, 0.850);
    } else if (ctx.pal_id == 4) {
        s0 = vec3<f32>(0.028, 0.014, 0.055);
        s1 = vec3<f32>(0.460, 0.075, 0.200);
        s2 = vec3<f32>(0.860, 0.220, 0.180);
        s3 = vec3<f32>(0.960, 0.650, 0.210);
        s4 = vec3<f32>(0.995, 0.955, 0.860);
    } else if (ctx.pal_id == 5) {
        s0 = vec3<f32>(0.018, 0.038, 0.088);
        s1 = vec3<f32>(0.065, 0.255, 0.400);
        s2 = vec3<f32>(0.180, 0.550, 0.680);
        s3 = vec3<f32>(0.620, 0.820, 0.890);
        s4 = vec3<f32>(0.955, 0.980, 0.990);
    } else if (ctx.pal_id >= 6) {
        s0 = clamp(ctx.tint * 0.08 + vec3<f32>(0.015, 0.015, 0.028), vec3<f32>(0.0), vec3<f32>(1.0));
        s1 = clamp(ctx.tint * 0.40 + vec3<f32>(0.030, 0.040, 0.065), vec3<f32>(0.0), vec3<f32>(1.0));
        s2 = clamp(ctx.tint * 0.84, vec3<f32>(0.0), vec3<f32>(1.0));
        s3 = clamp(mix(ctx.tint, vec3<f32>(0.96, 0.88, 0.74), 0.48), vec3<f32>(0.0), vec3<f32>(1.0));
        s4 = clamp(mix(ctx.tint, vec3<f32>(0.99, 0.97, 0.93), 0.82), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    var mapped = gm_eval_5stop(tonal_t, s0, s1, s2, s3, s4);
    if (ctx.motion > 0.0001) {
        mapped = gm_rotate_oklab_hue(mapped, hue_shift + mid_shift);
    }

    // Crisp poster-clean Oklab chroma with restrained source nuance (0.10 max).
    let map_lab = fx_srgb_to_oklab(mapped);
    let src_lab = fx_srgb_to_oklab(ctx.rgb);
    let mid_weight = 1.0 - abs(tonal_t * 2.0 - 1.0) * 0.50;
    let nuance = clamp(ctx.color_mix, 0.0, 1.0) * 0.10 * mid_weight;
    let chroma_boost = 0.88 + 0.32 * ctx.param_c;
    let final_ab = mix(map_lab.yz, src_lab.yz, nuance) * chroma_boost;
    let out_col = fx_soft_shoulder(fx_oklab_to_srgb(vec3<f32>(map_lab.x, final_ab.x, final_ab.y)));
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
