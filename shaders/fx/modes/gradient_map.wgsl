// MIT - Rastra v2.3.0 FX Mode 71: `gradient_map` (Perceptual 5-Stop Oklab Gradient Map)
// Studio-grade 5-stop Oklab LUT with adaptive shadow lift, local clarity, zero-banding dither,
// palette-responsive ramps, source hue nuance, and harmonic Oklab motion.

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
    if (t < 1.0) {
        return fx_mix_oklab(s0, s1, t);
    }
    if (t < 2.0) {
        return fx_mix_oklab(s1, s2, t - 1.0);
    }
    if (t < 3.0) {
        return fx_mix_oklab(s2, s3, t - 2.0);
    }
    return fx_mix_oklab(s3, s4, t - 3.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let lum = clamp(ctx.luma, 0.0, 1.0);

    // Adaptive perceptual luminance: sqrt shadow lift + subtle local clarity & highlight saliency.
    let lift_amt = clamp(0.46 + 0.34 * ctx.param_a, 0.25, 0.85);
    let lifted = mix(lum, sqrt(lum), lift_amt);
    let clarity_gain = 0.26 + 0.34 * ctx.param_b;
    let base_t = clamp(lifted + nb.local_contrast * clarity_gain + nb.saliency * 0.055, 0.0, 1.0);
    var tonal_t = mix(base_t, fx_sstep(0.03, 0.97, base_t), 0.25);

    // Purely spatial micro-dither for zero-banding smoothness across tonal gradients.
    let px = floor(ctx.uv * ctx.res);
    let dither = (fx_hash21(px + vec2<f32>(11.3, 27.9)) - 0.5) * (1.6 / 255.0);
    tonal_t = clamp(tonal_t + dither, 0.0, 1.0);

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0; harmonic Oklab hue glide +
    // tonal-curve wave shift when ctx.motion > 0.0.
    var hue_shift = 0.0;
    var mid_shift = 0.0;
    if (ctx.motion > 0.0001) {
        let m = clamp(ctx.motion, 0.0, 1.0);
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_arg = phase * 1.35 + tonal_t * FX_TAU * 0.65 + (ctx.uv.x * 0.6 + ctx.uv.y * 0.4) * FX_PI;
        let tonal_wave = sin(wave_arg) * (0.068 * m) + nb.local_contrast * sin(phase * 0.95) * (0.08 * m);
        tonal_t = clamp(tonal_t + tonal_wave, 0.0, 1.0);
        hue_shift = (phase * 0.55 + sin(phase * 0.85) * 0.48) * m;
        mid_shift = sin(phase * 0.62 + tonal_t * FX_PI) * (0.42 * m);
    }

    // Default curated 5-stop editorial ramp: twilight-indigo -> cobalt -> velvet magenta -> copper-amber -> ivory.
    var s0 = vec3<f32>(0.055, 0.065, 0.145);
    var s1 = vec3<f32>(0.140, 0.250, 0.540);
    var s2 = vec3<f32>(0.620, 0.190, 0.440);
    var s3 = vec3<f32>(0.910, 0.550, 0.230);
    var s4 = vec3<f32>(0.990, 0.940, 0.840);

    if (ctx.pal_id == 1) {
        // Silver-halide editorial monochrome with warm ivory highlights.
        s0 = vec3<f32>(0.045, 0.050, 0.065);
        s1 = vec3<f32>(0.180, 0.200, 0.235);
        s2 = vec3<f32>(0.480, 0.495, 0.520);
        s3 = vec3<f32>(0.800, 0.785, 0.750);
        s4 = vec3<f32>(0.985, 0.970, 0.940);
    } else if (ctx.pal_id == 2) {
        // Botanical viridian -> moss gold -> pale celadon.
        s0 = vec3<f32>(0.040, 0.095, 0.075);
        s1 = vec3<f32>(0.095, 0.290, 0.220);
        s2 = vec3<f32>(0.265, 0.530, 0.300);
        s3 = vec3<f32>(0.700, 0.740, 0.360);
        s4 = vec3<f32>(0.945, 0.965, 0.855);
    } else if (ctx.pal_id == 3) {
        // Nocturne cyan -> orchid magenta -> warm starlight.
        s0 = vec3<f32>(0.060, 0.045, 0.165);
        s1 = vec3<f32>(0.080, 0.440, 0.620);
        s2 = vec3<f32>(0.660, 0.200, 0.680);
        s3 = vec3<f32>(0.950, 0.450, 0.560);
        s4 = vec3<f32>(0.990, 0.945, 0.960);
    } else if (ctx.pal_id == 4) {
        // Infrared crimson -> vermilion -> saffron -> cream.
        s0 = vec3<f32>(0.090, 0.035, 0.115);
        s1 = vec3<f32>(0.420, 0.095, 0.220);
        s2 = vec3<f32>(0.820, 0.230, 0.200);
        s3 = vec3<f32>(0.950, 0.640, 0.220);
        s4 = vec3<f32>(0.995, 0.950, 0.850);
    } else if (ctx.pal_id == 5) {
        // Nordic fjord: abyssal navy -> petrol teal -> glacier blue -> snow.
        s0 = vec3<f32>(0.035, 0.065, 0.130);
        s1 = vec3<f32>(0.075, 0.260, 0.380);
        s2 = vec3<f32>(0.200, 0.530, 0.640);
        s3 = vec3<f32>(0.620, 0.810, 0.870);
        s4 = vec3<f32>(0.955, 0.975, 0.985);
    } else if (ctx.pal_id >= 6) {
        // Tint-anchored custom editorial gradient.
        s0 = clamp(ctx.tint * 0.12 + vec3<f32>(0.025, 0.025, 0.045), vec3<f32>(0.0), vec3<f32>(1.0));
        s1 = clamp(ctx.tint * 0.42 + vec3<f32>(0.040, 0.050, 0.080), vec3<f32>(0.0), vec3<f32>(1.0));
        s2 = clamp(ctx.tint * 0.82, vec3<f32>(0.0), vec3<f32>(1.0));
        s3 = clamp(mix(ctx.tint, vec3<f32>(0.96, 0.88, 0.72), 0.48), vec3<f32>(0.0), vec3<f32>(1.0));
        s4 = clamp(mix(ctx.tint, vec3<f32>(0.99, 0.97, 0.92), 0.82), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    var mapped = gm_eval_5stop(tonal_t, s0, s1, s2, s3, s4);
    if (ctx.motion > 0.0001) {
        mapped = gm_rotate_oklab_hue(mapped, hue_shift + mid_shift);
    }

    // Subtle source-hue nuance in Oklab chroma plane + param_c vibrance control.
    let map_lab = fx_srgb_to_oklab(mapped);
    let src_lab = fx_srgb_to_oklab(ctx.rgb);
    let mid_weight = 1.0 - abs(tonal_t * 2.0 - 1.0) * 0.45;
    let nuance = clamp(ctx.color_mix, 0.0, 1.0) * 0.22 * mid_weight;
    let chroma_boost = 0.82 + 0.36 * ctx.param_c;
    let final_ab = mix(map_lab.yz, src_lab.yz, nuance) * chroma_boost;
    let out_col = fx_soft_shoulder(fx_oklab_to_srgb(vec3<f32>(map_lab.x, final_ab.x, final_ab.y)));
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
