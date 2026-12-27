// MIT - Rastra v2.3.0 FX Mode 88: `lofi` (Nostalgic 35mm Film / Analog Cassette Aesthetic)
// Cross-backend safe: zero raw pow(), zero raw smoothstep(), zero textureSample(), zero sin-dot hashes.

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
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let frame_24 = select(0.0, floor(phase * 24.0), is_moving);

    let fade_amt = 0.65 + 0.70 * ctx.param_a;
    let analog_amt = 0.55 + 0.90 * ctx.param_b;
    let texture_amt = 0.55 + 0.90 * ctx.param_c;

    // 1. Subtle 24fps analog gate weave & tape wow when motion is active (bit-exact static at motion == 0).
    var uv = ctx.uv;
    if (is_moving) {
        let weave_x = (fx_hash21(vec2<f32>(frame_24 * 0.73, 19.1)) - 0.5) * 1.35 + sin(phase * 1.85) * 0.85;
        let weave_y = (fx_hash21(vec2<f32>(frame_24 * 1.17, 41.7)) - 0.5) * 1.15 + cos(phase * 1.25) * 0.55;
        let weave_off = vec2<f32>(weave_x, weave_y) * (ctx.px_scale * ctx.motion) / ctx.res;
        uv = clamp(ctx.uv + weave_off, vec2<f32>(0.0), vec2<f32>(1.0));
    }

    // 2. Soft horizontal analog chroma subsampling bleed (preserves crisp luma, softens & delays chroma).
    let base_rgb = select(ctx.rgb, fx_sample_rgb(uv, ctx.chroma), is_moving);
    let base_yiq = lofi_rgb_to_yiq(base_rgb);

    let chroma_step = (2.6 * analog_amt * ctx.px_scale) / ctx.res.x;
    let chroma_lag = (0.85 * analog_amt * ctx.px_scale) / ctx.res.x;
    let drift_lag = select(0.0, sin(phase * 1.6 + uv.y * 5.0) * 0.75 * ctx.px_scale * ctx.motion / ctx.res.x, is_moving);
    let c_uv = vec2<f32>(clamp(uv.x + chroma_lag + drift_lag, 0.0, 1.0), uv.y);

    let s_m2 = fx_sample(vec2<f32>(c_uv.x - chroma_step * 2.2, c_uv.y));
    let s_m1 = fx_sample(vec2<f32>(c_uv.x - chroma_step * 1.1, c_uv.y));
    let s_0  = fx_sample(c_uv);
    let s_p1 = fx_sample(vec2<f32>(c_uv.x + chroma_step * 1.1, c_uv.y));
    let s_p2 = fx_sample(vec2<f32>(c_uv.x + chroma_step * 2.2, c_uv.y));

    let iq_m2 = lofi_rgb_to_yiq(s_m2);
    let iq_m1 = lofi_rgb_to_yiq(s_m1);
    let iq_0  = lofi_rgb_to_yiq(s_0);
    let iq_p1 = lofi_rgb_to_yiq(s_p1);
    let iq_p2 = lofi_rgb_to_yiq(s_p2);

    let iq_blur = (iq_m2.yz + iq_p2.yz) * 0.12 + (iq_m1.yz + iq_p1.yz) * 0.24 + iq_0.yz * 0.28;
    let y_soft = base_yiq.x * 0.88 + (iq_m1.x + iq_p1.x) * 0.06;
    var col = lofi_yiq_to_rgb(vec3<f32>(y_soft, mix(base_yiq.yz, iq_blur, clamp(0.78 * analog_amt, 0.0, 1.0))));

    // Subtle warm 35mm highlight halation from horizontal neighborhood peaks.
    let hi_acc = max(iq_m2.x - 0.62, 0.0) * 0.18
        + max(iq_m1.x - 0.62, 0.0) * 0.30
        + max(iq_p1.x - 0.62, 0.0) * 0.30
        + max(iq_p2.x - 0.62, 0.0) * 0.18;
    col = col + vec3<f32>(1.0, 0.58, 0.34) * (hi_acc * 0.22 * analog_amt);

    // 3. Soulful lifted-toe / compressed-highlight 35mm film curve.
    let pre_lum = fx_luma(col);
    col = mix(col, vec3<f32>(pre_lum), 0.16);

    let t = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    let s_curve = t * t * (vec3<f32>(3.0) - 2.0 * t);
    let shaped = mix(t, s_curve, 0.22);

    // Lifted warm espresso/plum charcoal toe + gently compressed warm peach-ivory highlight ceiling.
    let toe_rgb = vec3<f32>(0.098, 0.072, 0.092) * clamp(fade_amt, 0.5, 1.35);
    let ceil_rgb = mix(vec3<f32>(1.0), vec3<f32>(0.955, 0.908, 0.835), clamp(fade_amt * 0.88, 0.0, 1.0));
    col = toe_rgb + shaped * (ceil_rgb - toe_rgb);

    // Image-aware analog split toning: cozy plum-espresso shadows, golden midtones, warm peach highlights.
    let lum = fx_luma(col);
    let sh_mask = 1.0 - fx_sstep(0.06, 0.52, lum);
    let mid_mask = fx_sstep(0.14, 0.54, lum) * (1.0 - fx_sstep(0.56, 0.92, lum));
    let hi_mask = fx_sstep(0.52, 0.94, lum);
    col = col + vec3<f32>(0.028, 0.010, 0.036) * (sh_mask * fade_amt);
    col = col + vec3<f32>(0.038, 0.020, -0.016) * (mid_mask * fade_amt);
    col = col + vec3<f32>(0.034, 0.014, -0.022) * (hi_mask * fade_amt);

    // 4. Warm sunlight corner light-leak blush (drifting organic veil when motion > 0).
    let leak_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 0.68) * 0.16, cos(phase * 0.52) * 0.12) * ctx.motion,
        is_moving
    );
    let leak_breath = select(
        1.0,
        1.0 + (sin(phase * 1.35 + 0.6) * 0.36 + cos(phase * 0.85) * 0.18) * ctx.motion,
        is_moving
    );
    let leak_origin = vec2<f32>(0.06, 0.10) + leak_drift;
    let leak_dist = length((uv - leak_origin) * vec2<f32>(1.05, 0.88));
    let leak_veil = fx_fbm(uv * vec2<f32>(2.3, 1.7) + leak_drift * 2.4 + vec2<f32>(1.7, 3.1));
    let leak_falloff = (1.0 - fx_sstep(0.04, 0.72, leak_dist)) * (0.55 + 0.65 * leak_veil);
    let leak_col_a = mix(vec3<f32>(1.0, 0.54, 0.24), vec3<f32>(0.96, 0.36, 0.38), fx_sstep(0.18, 0.68, leak_dist));

    let leak2_origin = vec2<f32>(0.95, 0.86) - leak_drift * 0.75;
    let leak2_dist = length((uv - leak2_origin) * vec2<f32>(1.15, 0.92));
    let leak2_falloff = (1.0 - fx_sstep(0.02, 0.52, leak2_dist)) * (0.45 + 0.55 * leak_veil);
    let leak_col_b = vec3<f32>(0.98, 0.70, 0.32);

    let total_leak = (leak_col_a * leak_falloff * 0.26 + leak_col_b * leak2_falloff * 0.13) * (analog_amt * leak_breath);
    col = col + total_leak * (vec3<f32>(1.0) - clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)) * 0.52);

    // 5. Warm organic projector flicker when motion is active.
    if (is_moving) {
        let bulb_wave = sin(phase * 2.15) * 0.036 + sin(phase * 5.25 + 1.2) * 0.020;
        let shutter_jit = (fx_hash21(vec2<f32>(frame_24 * 1.37, 91.3)) - 0.5) * 0.042;
        let flicker = (bulb_wave + shutter_jit) * ctx.motion;
        col = col * (1.0 + flicker) + vec3<f32>(max(flicker, 0.0) * 0.28, max(flicker, 0.0) * 0.14, 0.0);
    }

    // 6. Tactile organic 35mm film grain (24fps living grain when motion > 0, static when motion == 0).
    let grain_cell = floor(uv * ctx.res / max(1.0, ctx.px_scale * 1.15));
    let grain_clump = floor(grain_cell * 0.5);
    let grain_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(frame_24 * 17.3, frame_24 * 31.7), is_moving);
    let g_fine = fx_hash21(grain_cell + grain_seed) - 0.5;
    let g_coarse = fx_hash21(grain_clump + grain_seed * 0.61 + vec2<f32>(53.1, 17.9)) - 0.5;
    let g_chroma = fx_hash21(grain_cell + grain_seed + vec2<f32>(113.7, 71.3)) - 0.5;
    let g_luma = g_fine * 0.68 + g_coarse * 0.32;
    let grain_env = 0.48 + 0.52 * (1.0 - abs(clamp(lum, 0.0, 1.0) * 2.0 - 1.0));
    let grain_str = 0.072 * texture_amt * grain_env;
    let grain_rgb = vec3<f32>(
        g_luma + g_chroma * 0.20,
        g_luma,
        g_luma - g_chroma * 0.18
    ) * grain_str;
    col = col + grain_rgb;

    // 7. Soft optical vintage vignette (tints corners toward cozy warm charcoal instead of dead black).
    let vc = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.08, 0.96);
    let r2 = dot(vc, vc);
    let vig_t = fx_sstep(0.14, 0.78, r2) * clamp(0.38 * texture_amt, 0.0, 0.58);
    let vig_floor = vec3<f32>(0.062, 0.046, 0.058);
    col = mix(col, max(col * 0.42, vig_floor), vig_t);

    // Optional warm monochrome print blend via `ctx.color_mix`.
    let out_lum = fx_luma(col);
    let sepia_mono = vec3<f32>(out_lum * 1.04 + 0.025, out_lum * 0.96 + 0.012, out_lum * 0.86 + 0.018);
    col = mix(sepia_mono, col, ctx.color_mix);

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
