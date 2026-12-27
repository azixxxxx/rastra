// MIT - Rastra v2.3.0 FX Mode 91: `motion_blur`
// High-speed cinema panning shutter motion blur: 13-tap bidirectional tent-weighted
// directional integration with IGN anti-banding dither, specular streak shoulder,
// and smart image-aware camera pan/velocity surges when `ctx.motion > 0.0`.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let is_anim = ctx.motion > 0.0001;

    // Default sleek cinema diagonal-horizontal pan (-12 deg), user-adjustable via param_b.
    let base_angle = -0.21 + (ctx.param_b - 0.5) * FX_PI;
    let angle_sweep = select(
        0.0,
        (sin(phase * 1.15) * 0.72 + cos(phase * 0.55) * 0.22) * ctx.motion,
        is_anim
    );
    let angle = base_angle + angle_sweep;

    // Shutter velocity & length scaled cleanly by scale, px_scale, and param_a.
    let vel_surge = select(
        1.0,
        1.0 + (0.55 * sin(phase * 1.55 + 0.65) + 0.25 * cos(phase * 2.35)) * ctx.motion,
        is_anim
    );
    let strength = clamp(ctx.scale * (0.65 + 0.95 * ctx.param_a), 0.15, 3.0);
    let blur_px = 68.0 * ctx.px_scale * strength * max(vel_surge, 0.35);

    let dir_vec = vec2<f32>(cos(angle), sin(angle));
    let dir_uv = (dir_vec * blur_px) / ctx.res;

    // Subtle camera-pan shutter center drift during active motion (zero when static).
    let pan_drift = select(0.0, sin(phase * 1.25 + 0.4) * 0.52 * ctx.motion, is_anim);

    // Purely spatial per-pixel IGN dither eliminates ghosting step bands on wide smears.
    let dither = fx_ign(ctx.uv * ctx.res) - 0.5;

    var acc_base = vec3<f32>(0.0, 0.0, 0.0);
    var w_base_sum = 0.0;
    var acc_streak = vec3<f32>(0.0, 0.0, 0.0);
    var w_streak_sum = 0.0;

    // 13-tap bidirectional triangular/tent-weighted directional shutter integration.
    for (var i = -6; i <= 6; i = i + 1) {
        let t_j = (f32(i) + dither) / 6.5;
        let tap_uv = ctx.uv + dir_uv * (t_j + pan_drift);
        let s = fx_sample(tap_uv);

        let w_tent = max(1.0 - abs(t_j) * 0.85, 0.15);
        acc_base = acc_base + s * w_tent;
        w_base_sum = w_base_sum + w_tent;

        // Specular light-streak energy along motion axis (dark tones stay untouched).
        let s_lum = fx_luma(s);
        let s_peak = max(s.r, max(s.g, s.b));
        let s_min = min(s.r, min(s.g, s.b));
        let hi = fx_sstep(0.54, 0.92, max(s_lum, s_peak * 0.92));
        let vivid = clamp(s_peak - s_min, 0.0, 1.0);
        let w_axis = 0.38 + 0.62 * w_tent;
        acc_streak = acc_streak + s * (w_axis * hi * (1.0 + 0.35 * vivid));
        w_streak_sum = w_streak_sum + w_axis;
    }

    var blur_col = acc_base / max(w_base_sum, 1e-5);

    if (ctx.chroma > 0.0001) {
        let ch_off = dir_uv * (0.22 * ctx.chroma);
        blur_col = vec3<f32>(
            mix(blur_col.r, fx_sample(ctx.uv + ch_off).r, 0.35 * ctx.chroma),
            blur_col.g,
            mix(blur_col.b, fx_sample(ctx.uv - ch_off).b, 0.35 * ctx.chroma)
        );
    }

    let streak_col = acc_streak / max(w_streak_sum, 1e-5);
    let streak_gain = (0.36 + 0.48 * ctx.param_c) * (1.0 + 0.25 * ctx.motion);
    var out_col = fx_soft_shoulder(blur_col + streak_col * streak_gain);

    if (ctx.color_mix < 0.999) {
        let mono = vec3<f32>(fx_luma(out_col));
        out_col = mix(mono, out_col, ctx.color_mix);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
