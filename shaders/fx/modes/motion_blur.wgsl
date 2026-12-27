// MIT - Rastra v2.3.0 FX Mode 91: `motion_blur` (Silky 0-deg Horizontal Cinema Shutter Pan)
// Cut 13 -> 9 mode taps: 9-tap bidirectional cosine-tent kernel with IGN dither, zero-cost
// chroma from taps -2/+2, `fx_bright_pass` highlight trails, and `fx_adaptive_exposure`.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let is_anim = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);

    // Default 0-deg horizontal cinema shutter pan (steerable via param_b).
    let base_angle = (ctx.param_b - 0.5) * FX_PI;
    let angle_sweep = select(
        0.0,
        (sin(phase * 1.15) * 0.55 + cos(phase * 0.58) * 0.18) * ctx.motion,
        is_anim
    );
    let angle = base_angle + angle_sweep;

    // Silky shutter span scaled cleanly by px_scale, scale, and param_a.
    let vel_surge = select(
        1.0,
        1.0 + (0.52 * sin(phase * 1.55 + 0.65) + 0.22 * cos(phase * 2.35)) * ctx.motion,
        is_anim
    );
    let strength = clamp(ctx.scale * (0.65 + 0.90 * ctx.param_a), 0.15, 2.8);
    let blur_px = 46.0 * ctx.px_scale * strength * max(vel_surge, 0.35);

    let dir_vec = vec2<f32>(cos(angle), sin(angle));
    let dir_uv = (dir_vec * blur_px) / ctx.res;
    let pan_drift = select(0.0, sin(phase * 1.25 + 0.4) * 0.52 * ctx.motion, is_anim);

    // Purely spatial per-pixel IGN half-step dither eliminates step ghosting across 9 taps.
    let dither = fx_ign(ctx.uv * ctx.res) - 0.5;
    let hi_thr = clamp(0.46 + 0.26 * fx_sstep(0.50, 0.90, ctx.luma), 0.42, 0.76);

    var acc_base = vec3<f32>(0.0, 0.0, 0.0);
    var w_base_sum = 0.0;
    var acc_streak = vec3<f32>(0.0, 0.0, 0.0);
    var w_streak_sum = 0.0;
    var tap_m2 = ctx.rgb;
    var tap_p2 = ctx.rgb;

    // 9-tap bidirectional cosine-tent directional shutter integration (strictly 9 mode taps!).
    for (var i = -4; i <= 4; i = i + 1) {
        let t_j = (f32(i) + dither) / 4.5;
        let tap_uv = fx_mirror_uv(ctx.uv + dir_uv * (t_j + pan_drift));
        let s = fx_sample(tap_uv);

        if (i == -2) {
            tap_m2 = s;
        }
        if (i == 2) {
            tap_p2 = s;
        }

        let w_cos = 0.5 + 0.5 * cos(clamp(abs(t_j), 0.0, 1.0) * FX_PI * 0.90);
        let w = 0.14 + 0.86 * w_cos;
        acc_base = acc_base + s * w;
        w_base_sum = w_base_sum + w;

        // Luminous highlight trails strictly via fx_bright_pass (zero dark-tone washout).
        let hi_c = fx_bright_pass(s, hi_thr);
        let w_axis = 0.42 + 0.58 * w;
        acc_streak = acc_streak + hi_c * w_axis;
        w_streak_sum = w_streak_sum + w_axis;
    }

    var blur_col = acc_base / max(w_base_sum, 1e-5);

    // Zero-cost optional chromatic offset reusing taps i = -2 and i = +2 (0 extra texture taps).
    if (ctx.chroma > 0.0001) {
        blur_col = vec3<f32>(
            mix(blur_col.r, tap_p2.r, 0.38 * ctx.chroma),
            blur_col.g,
            mix(blur_col.b, tap_m2.b, 0.38 * ctx.chroma)
        );
    }

    let blur_luma = fx_luma(blur_col);
    let adapted = fx_adaptive_exposure(blur_col, blur_luma);
    let base_col = mix(blur_col, adapted, 0.35 + 0.45 * fx_sstep(0.45, 0.90, blur_luma));

    let streak_col = acc_streak / max(w_streak_sum, 1e-5);
    let streak_gain = (0.40 + 0.50 * ctx.param_c) * (1.0 + 0.25 * ctx.motion);
    var out_col = fx_soft_shoulder(base_col + streak_col * streak_gain);

    if (ctx.color_mix < 0.999) {
        let mono = vec3<f32>(fx_luma(out_col));
        out_col = mix(mono, out_col, ctx.color_mix);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
