// MIT - Rastra v2.3.0 FX Mode 88: `lofi` (Moody 35mm Analog Darkroom Film)
// 4-5 tap YIQ chroma smear, deep warm plum toe (0.044), punchy Kodak S-curve,
// positive-difference crimson/amber halation via `fx_bright_pass`, and restrained light leak.

fn lofi_rgb_to_yiq(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        0.299 * c.r + 0.587 * c.g + 0.114 * c.b,
        0.595716 * c.r - 0.274453 * c.g - 0.321263 * c.b,
        0.211456 * c.r - 0.522591 * c.g + 0.311135 * c.b
    );
}

fn lofi_yiq_to_rgb(yiq: vec3<f32>) -> vec3<f32> {
    return clamp(
        vec3<f32>(
            yiq.x + 0.9563 * yiq.y + 0.6210 * yiq.z,
            yiq.x - 0.2721 * yiq.y - 0.6474 * yiq.z,
            yiq.x - 1.1070 * yiq.y + 1.7046 * yiq.z
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let is_moving = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_moving);
    let frame_24 = select(0.0, fx_step_wrap(floor(phase * 24.0)), is_moving);

    let fade_amt = 0.65 + 0.70 * ctx.param_a;
    let analog_amt = 0.55 + 0.90 * ctx.param_b;
    let texture_amt = 0.55 + 0.90 * ctx.param_c;

    // 1. Subtle 24fps analog gate weave when motion > 0 (bit-exact static at motion == 0).
    var uv = ctx.uv;
    var base_rgb = ctx.rgb;
    if (is_moving) {
        let weave_x = (fx_hash21(vec2<f32>(frame_24 * 0.73, 19.1)) - 0.5) * 1.45 + sin(phase * 1.85) * 0.95;
        let weave_y = (fx_hash21(vec2<f32>(frame_24 * 1.17, 41.7)) - 0.5) * 1.20 + cos(phase * 1.25) * 0.65;
        let weave_off = vec2<f32>(weave_x, weave_y) * (ctx.px_scale * ctx.motion) / ctx.res;
        uv = clamp(ctx.uv + weave_off, vec2<f32>(0.0), vec2<f32>(1.0));
        base_rgb = fx_sample_rgb(uv, ctx.chroma);
    }

    // 2. 4-tap horizontal YIQ chroma smear reusing base_rgb as center (4 taps static, 5 max moving).
    let base_yiq = lofi_rgb_to_yiq(base_rgb);
    let step_inner = (1.25 * analog_amt * ctx.px_scale) / ctx.res.x;
    let step_outer = (2.75 * analog_amt * ctx.px_scale) / ctx.res.x;
    let drift_lag = select(0.0, sin(phase * 1.6 + uv.y * 5.0) * 0.85 * ctx.px_scale * ctx.motion / ctx.res.x, is_moving);
    let c_x = clamp(uv.x + drift_lag, 0.0, 1.0);

    let s_m2 = fx_sample(vec2<f32>(c_x - step_outer, uv.y));
    let s_m1 = fx_sample(vec2<f32>(c_x - step_inner, uv.y));
    let s_p1 = fx_sample(vec2<f32>(c_x + step_inner, uv.y));
    let s_p2 = fx_sample(vec2<f32>(c_x + step_outer, uv.y));

    let iq_m2 = lofi_rgb_to_yiq(s_m2);
    let iq_m1 = lofi_rgb_to_yiq(s_m1);
    let iq_p1 = lofi_rgb_to_yiq(s_p1);
    let iq_p2 = lofi_rgb_to_yiq(s_p2);

    let iq_blur = (iq_m2.yz + iq_p2.yz) * 0.13 + (iq_m1.yz + iq_p1.yz) * 0.23 + base_yiq.yz * 0.28;
    let y_soft = base_yiq.x * 0.90 + (iq_m1.x + iq_p1.x) * 0.05;
    var col = lofi_yiq_to_rgb(vec3<f32>(y_soft, mix(base_yiq.yz, iq_blur, clamp(0.76 * analog_amt, 0.0, 1.0))));

    // True positive-difference crimson/amber halation via fx_bright_pass (no milky haze).
    let hi_c = fx_bright_pass(base_rgb, 0.56);
    let hi_outer = (fx_bright_pass(s_m2, 0.56) + fx_bright_pass(s_p2, 0.56)) * 0.5;
    let hal_diff = max(hi_outer - hi_c, vec3<f32>(0.0));
    col = col + hal_diff * vec3<f32>(1.0, 0.38, 0.16) * (0.48 * analog_amt);

    // 3. Deep warm plum toe (0.044) & punchy Kodak darkroom S-curve.
    let pre_lum = fx_luma(col);
    col = mix(col, vec3<f32>(pre_lum), 0.14);

    let t = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    let s_curve = t * t * (vec3<f32>(3.0) - 2.0 * t);
    let shaped = mix(t, s_curve, 0.42);

    let toe_rgb = vec3<f32>(0.044, 0.024, 0.052) * clamp(fade_amt, 0.5, 1.35);
    let ceil_rgb = mix(vec3<f32>(1.0), vec3<f32>(0.96, 0.90, 0.82), clamp(fade_amt * 0.82, 0.0, 1.0));
    col = toe_rgb + shaped * (ceil_rgb - toe_rgb);

    // Moody analog split toning: deep aubergine shadows, burnt-amber mids, warm peach highlights.
    let lum = fx_luma(col);
    let sh_mask = 1.0 - fx_sstep(0.05, 0.48, lum);
    let mid_mask = fx_sstep(0.14, 0.52, lum) * (1.0 - fx_sstep(0.56, 0.92, lum));
    let hi_mask = fx_sstep(0.54, 0.94, lum);
    col = col + vec3<f32>(0.022, 0.005, 0.028) * (sh_mask * fade_amt);
    col = col + vec3<f32>(0.036, 0.016, -0.018) * (mid_mask * fade_amt);
    col = col + vec3<f32>(0.030, 0.012, -0.020) * (hi_mask * fade_amt);

    // 4. Restrained subtle corner light-leak blush (never overbearing or milky).
    let leak_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 0.72) * 0.18, cos(phase * 0.54) * 0.14) * ctx.motion,
        is_moving
    );
    let leak_breath = select(
        1.0,
        1.0 + (sin(phase * 1.45 + 0.6) * 0.42 + cos(phase * 0.90) * 0.20) * ctx.motion,
        is_moving
    );
    let leak_dist = length((uv - (vec2<f32>(0.04, 0.08) + leak_drift)) * vec2<f32>(1.18, 0.96));
    let leak_veil = fx_vnoise2(uv * vec2<f32>(2.4, 1.8) + leak_drift * 2.2 + vec2<f32>(1.7, 3.1));
    let leak_falloff = (1.0 - fx_sstep(0.02, 0.56, leak_dist)) * (0.55 + 0.45 * leak_veil);
    let leak_col = mix(vec3<f32>(1.0, 0.48, 0.20), vec3<f32>(0.92, 0.28, 0.34), fx_sstep(0.14, 0.54, leak_dist));

    let total_leak = leak_col * (leak_falloff * 0.085 * analog_amt * leak_breath);
    col = col + total_leak * (vec3<f32>(1.0) - clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)) * 0.55);

    // 5. Warm organic projector flicker when motion is active.
    if (is_moving) {
        let bulb_wave = sin(phase * 2.35) * 0.045 + sin(phase * 5.20 + 1.1) * 0.024;
        let shutter_jit = (fx_hash21(vec2<f32>(frame_24 * 1.37, 91.3)) - 0.5) * 0.048;
        let flicker = (bulb_wave + shutter_jit) * ctx.motion;
        col = col * (1.0 + flicker) + vec3<f32>(max(flicker, 0.0) * 0.24, max(flicker, 0.0) * 0.12, 0.0);
    }

    // 6. Refined organic 35mm film grain (24fps living grain when moving, static when motion == 0).
    let grain_cell = floor(uv * ctx.res / max(1.0, ctx.px_scale * 1.15));
    let grain_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(frame_24 * 17.3, frame_24 * 31.7), is_moving);
    let g_fine = fx_hash21(grain_cell + grain_seed) - 0.5;
    let g_chroma = fx_hash21(grain_cell + grain_seed + vec2<f32>(113.7, 71.3)) - 0.5;
    let grain_env = 0.45 + 0.55 * (1.0 - abs(clamp(lum, 0.0, 1.0) * 2.0 - 1.0));
    let grain_str = 0.046 * texture_amt * grain_env;
    col = col + vec3<f32>(g_fine + g_chroma * 0.18, g_fine, g_fine - g_chroma * 0.16) * grain_str;

    // 7. Moody darkroom vignette pulling corners toward deep warm plum-obsidian.
    let vc = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.08, 0.96);
    let vig_t = fx_sstep(0.16, 0.80, dot(vc, vc)) * clamp(0.42 * texture_amt, 0.0, 0.62);
    col = mix(col, max(col * 0.34, vec3<f32>(0.032, 0.018, 0.038)), vig_t);

    // Optional warm monochrome print blend via ctx.color_mix.
    let out_lum = fx_luma(col);
    let sepia_mono = vec3<f32>(out_lum * 1.04 + 0.018, out_lum * 0.95 + 0.008, out_lum * 0.85 + 0.014);
    col = mix(sepia_mono, col, ctx.color_mix);

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
