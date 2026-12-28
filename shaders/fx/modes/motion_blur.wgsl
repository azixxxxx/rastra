// MIT - Rastra v2.4.0 FX Mode 91: `motion_blur` (Cinema Edge-Preserving Directional Streak)
// Strictly 9 mode taps (1 center impulse + 4 symmetric non-uniform overlapping pairs, 0 pre-taps),
// smooth center-weighted silhouette preservation + bilateral anti-muddy weighting + continuous
// highlight streaks with zero IGN speckling, zero comb ghosting, and zero dark-scene gray wash.
// Sliders: param_a = LENGTH, param_b = ANGLE, param_c = STREAK.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let is_anim = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);

    // Directional shutter angle driven by ANGLE (`param_b`, default 0.5 = 0 deg horizontal).
    let base_angle = (ctx.param_b - 0.5) * FX_PI;
    let angle_sweep = select(
        0.0,
        (sin(phase * 1.12) * 0.36 + cos(phase * 0.56) * 0.12) * ctx.motion,
        is_anim
    );
    let angle = base_angle + angle_sweep;

    // Compact overlapping shutter span driven by LENGTH (`param_a`) for silky, comb-free streaks.
    let vel_surge = select(
        1.0,
        1.0 + (0.42 * sin(phase * 1.50 + 0.65) + 0.16 * cos(phase * 2.25)) * ctx.motion,
        is_anim
    );
    let half_span_px = clamp(
        mix(0.0, 24.0, ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.55, 1.85) * max(vel_surge, 0.40),
        0.0,
        26.0 * max(ctx.px_scale, 0.70)
    );

    let dir_vec = vec2<f32>(cos(angle), sin(angle));
    let dir_uv = (dir_vec * half_span_px) / ctx.res;
    let pan_drift = select(0.0, sin(phase * 1.22 + 0.4) * 0.38 * ctx.motion, is_anim);
    let center_uv = fx_mirror_uv(ctx.uv + dir_uv * pan_drift);

    // Center impulse anchor (tap 1 of 9) keeps core silhouettes, 1px lights & typography sharp.
    let c0 = fx_sample(center_uv);
    let lc = fx_luma(c0);

    // Mild spatial IGN micro-dither scaled quadratically to outer taps only (zero center speckling).
    let jitter = fx_ign(ctx.uv * ctx.res) - 0.5;
    let sigma_r = mix(0.085, 0.32, fx_sstep(0.05, 0.65, lc));
    let inv_sr = 1.0 / max(sigma_r, 0.045);

    // Adaptive bright-pass threshold preserves dark-scene neon lights without washing daytime skies.
    let hi_thr = clamp(mix(0.38, 0.78, fx_sstep(0.18, 0.78, lc)), 0.36, 0.80);

    // Preserve peak luminance of crisp bright cores (1px windows, stars, text) while trailing smoothly.
    let peak_anchor = 1.0 + 1.35 * fx_sstep(0.24, 0.72, lc);
    let w_center = mix(2.35, 1.45, ctx.param_a) * peak_anchor;
    var acc_base = c0 * w_center;
    var w_base_sum = w_center;

    let hi_c0 = fx_bright_pass(c0, hi_thr);
    var acc_streak = hi_c0 * 0.45;
    var w_streak_sum = 0.45;
    var tap_m2 = c0;
    var tap_p2 = c0;

    // 4 strictly symmetric, non-uniformly spaced pairs = 8 taps (+ 1 center tap = 9 taps total).
    // Dense inner spacing (~1.4px at 720p default) guarantees continuous bilinear overlap with zero comb.
    for (var k: i32 = 1; k <= 4; k = k + 1) {
        let u_lin = f32(k) * 0.25;
        let u_pow = fx_pow_safe(u_lin, 1.24);
        let micro_jit = jitter * (0.08 * u_pow * u_pow);
        let off = clamp(u_pow + micro_jit, 0.04, 1.04);

        let s_p = fx_sample(fx_mirror_uv(center_uv + dir_uv * off));
        let s_m = fx_sample(fx_mirror_uv(center_uv - dir_uv * off));

        if (k == 2) {
            tap_p2 = s_p;
            tap_m2 = s_m;
        }

        // Smooth quadratic spatial envelope falling gently to the tail tip.
        let falloff = 1.0 - clamp(off * 0.90, 0.0, 1.0);
        let ws = 0.06 + 0.94 * (falloff * falloff);

        // Edge-preserving bilateral weight (0.24 floor keeps silky trails without muddy wash).
        let dl_p = abs(fx_luma(s_p) - lc) * inv_sr;
        let dl_m = abs(fx_luma(s_m) - lc) * inv_sr;
        let wr_p = 0.24 + 0.76 / (1.0 + dl_p * dl_p);
        let wr_m = 0.24 + 0.76 / (1.0 + dl_m * dl_m);

        let w_p = ws * wr_p;
        let w_m = ws * wr_m;
        acc_base = acc_base + s_p * w_p + s_m * w_m;
        w_base_sum = w_base_sum + w_p + w_m;

        // Smooth continuous luminous streak accumulation (zero max()-induced IGN speckling).
        let hi_p = fx_bright_pass(s_p, hi_thr);
        let hi_m = fx_bright_pass(s_m, hi_thr);
        acc_streak = acc_streak + (hi_p + hi_m) * ws;
        w_streak_sum = w_streak_sum + 2.0 * ws;
    }

    var blur_col = acc_base / max(w_base_sum, 1e-5);

    // Zero-cost optional chromatic offset reusing symmetric taps k = 2 (0 extra texture taps).
    if (ctx.chroma > 0.0001) {
        blur_col = vec3<f32>(
            mix(blur_col.r, tap_p2.r, 0.36 * ctx.chroma),
            blur_col.g,
            mix(blur_col.b, tap_m2.b, 0.36 * ctx.chroma)
        );
    }

    // Smooth identity when LENGTH == 0.0, continuous luminous directional streak otherwise.
    let len_active = fx_sstep(0.0, 0.06, ctx.param_a);
    let mean_streak = acc_streak / max(w_streak_sum, 1e-5);
    let streak_gain = ctx.param_c * (0.95 + 0.75 * ctx.param_c) * (1.0 + 0.22 * ctx.motion) * len_active;

    // Combine with soft highlight shoulder — zero adaptive exposure lift, zero gray wash on DARK!
    var out_col = fx_soft_shoulder(blur_col + mean_streak * streak_gain);
    out_col = mix(c0, out_col, len_active);

    if (ctx.color_mix < 0.999) {
        let mono_col = ctx.tint * fx_luma(out_col);
        out_col = fx_mix_oklab(mono_col, out_col, ctx.color_mix);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
