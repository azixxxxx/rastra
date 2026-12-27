// MIT - Rastra v2.3.0 FX Mode 72: `light_wind` (Silky Horizontal Highlight Light-Wind Ribbons)
// Cut 19 -> 10 mode taps: crisp focal anchor (`ctx.rgb`) + 10 IGN-smoothed quadratic upwind
// highlight streaks (~200px reach) strictly gated via `fx_bright_pass`, zero neighborhood overhead.

fn lw_rot2(v: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let uv = ctx.uv;
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let p_asp = vec2<f32>(uv.x * aspect, uv.y);

    // 100% bit-exact static when ctx.motion == 0.0; smooth traveling gust surges when > 0.0.
    let active_motion = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = select(0.0, fx_motion_phase(active_motion, ctx.speed), active_motion > 0.0);

    // Default 0-deg horizontal silk breeze (user-steerable via param_b).
    let base_angle = (ctx.param_b - 0.5) * FX_PI;
    let base_dir = vec2<f32>(cos(base_angle), sin(base_angle));
    let base_perp = vec2<f32>(-base_dir.y, base_dir.x);

    // Smooth low-frequency wind shear & traveling gust wave.
    let advect = base_dir * (phase * 0.78);
    let shear_n = fx_vnoise2(p_asp * 1.85 - advect) - 0.5;
    let gust_n = fx_vnoise2(p_asp * 1.25 - base_dir * (phase * 1.20) + base_perp * (shear_n * 0.45));
    let along_coord = dot(p_asp, base_dir);
    let across_coord = dot(p_asp, base_perp);

    let gust_wave = select(
        0.5,
        0.5 + 0.5 * sin(along_coord * 4.4 - phase * 3.1 + shear_n * 2.8),
        active_motion > 0.0
    );
    let gust_surge = mix(
        0.82 + 0.36 * gust_n,
        0.48 + 1.08 * gust_n * (0.45 + 0.85 * gust_wave),
        active_motion
    );

    let bend_angle = shear_n * (0.20 + 0.24 * active_motion)
        + select(0.0, sin(across_coord * 3.6 - phase * 1.9) * 0.14 * active_motion, active_motion > 0.0);
    let wind_dir = lw_rot2(base_dir, bend_angle);
    let wind_perp = vec2<f32>(-wind_dir.y, wind_dir.x);

    // Long ~210px silky upwind streamline reach (10 mode taps total, zero fx_neighborhood!).
    let reach_px = (145.0 + 175.0 * ctx.param_a) * clamp(ctx.scale, 0.40, 2.0) * ctx.px_scale * (0.82 + 0.34 * gust_surge);
    let px_to_uv = vec2<f32>(1.0 / max(res.x, 1.0), 1.0 / max(res.y, 1.0));

    // Purely spatial IGN dither smooths the 10 quadratic taps into seamless silk ribbons.
    let j1 = fx_ign(uv * res);
    let j2 = fx_ign(uv * res + vec2<f32>(23.0, 41.0)) - 0.5;
    let perp_jit = wind_perp * (px_to_uv * (j2 * 1.8 * ctx.px_scale));

    // Adaptive bright-pass threshold: rich trails on dark scenes, peak-only ribbons on bright scenes.
    let hi_src = fx_sstep(0.45, 0.88, ctx.luma);
    let base_thr = clamp(0.24 + 0.54 * hi_src - 0.08 * ctx.param_a, 0.16, 0.82);
    let decay_k = mix(1.50, 0.88, ctx.param_a);
    let prism_amt = 0.28 + 0.48 * ctx.param_c;

    let warm_gold = vec3<f32>(1.20, 0.90, 0.56);
    let cool_cyan = vec3<f32>(0.56, 0.96, 1.22);

    var streak_acc = vec3<f32>(0.0, 0.0, 0.0);
    var streak_wsum = 0.0;
    var mean_acc = ctx.luma;

    for (var i = 0; i < 10; i = i + 1) {
        let u = (f32(i) + 0.25 + 0.70 * j1) / 10.0;
        let dist_px = reach_px * (u * (0.35 + 0.65 * u));
        let tap_dir = lw_rot2(wind_dir, shear_n * 0.16 * u);
        let tap_uv = fx_mirror_uv(uv - tap_dir * (dist_px * px_to_uv) + perp_jit);

        let tap_rgb = fx_sample(tap_uv);
        let tap_lum = fx_luma(tap_rgb);
        mean_acc = mean_acc + tap_lum;

        let bp = fx_bright_pass(tap_rgb, base_thr);
        let tap_sat = clamp(max(tap_rgb.r, max(tap_rgb.g, tap_rgb.b)) - min(tap_rgb.r, min(tap_rgb.g, tap_rgb.b)), 0.0, 1.0);
        let sat_lift = tap_rgb * (tap_sat * fx_sstep(0.14, 0.55, tap_lum) * 0.55);
        // Suppress flat bright-wall washout on high-key scenes by requiring upwind contrast or peak luminance.
        let peak_gate = mix(1.0, fx_sstep(0.03, 0.20, max(tap_lum - ctx.luma, 0.0) + max(tap_lum - 0.84, 0.0)), hi_src);
        let emit_rgb = (bp + sat_lift * (1.0 - hi_src)) * peak_gate;

        let decay = exp(-u * decay_k);
        let sheen = mix(warm_gold, cool_cyan, fx_sstep(0.15, 0.90, u));
        let tinted = mix(emit_rgb, emit_rgb * sheen, prism_amt * (0.35 + 0.65 * u));

        streak_acc = streak_acc + tinted * decay;
        streak_wsum = streak_wsum + decay;
    }

    let streak_avg = streak_acc / max(streak_wsum, 1e-4);
    let local_mean = mean_acc / 11.0;

    // Fine anisotropic ribbon modulation so long streaks catch silky directional shimmer.
    let rib_u = dot(p_asp, wind_dir) * 1.15 - phase * 1.25;
    let rib_v = dot(p_asp, wind_perp) * 11.5 + shear_n * 1.8;
    let rib_n = fx_vnoise2(vec2<f32>(rib_u, rib_v));
    let rib_mod = 0.72 + 0.52 * fx_sstep(0.22, 0.85, rib_n);

    let hi_scene = fx_sstep(0.52, 0.88, local_mean);
    let trail_gain = (0.88 + 0.58 * ctx.param_a) * (0.82 + 0.34 * gust_surge) * rib_mod * (1.0 - 0.42 * hi_scene);
    let light_trail = streak_avg * trail_gain;

    // Preserve razor-sharp focal detail on ctx.rgb while weaving luminous silk trails smoothly over it.
    let adapted = fx_adaptive_exposure(ctx.rgb, local_mean);
    let base_col = mix(ctx.rgb * 0.94, mix(adapted, ctx.rgb, 0.55), 0.35 + 0.55 * hi_scene);

    let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - base_col) * (vec3<f32>(1.0) - clamp(light_trail * 0.82, vec3<f32>(0.0), vec3<f32>(0.92)));
    var out_col = mix(base_col + light_trail * 0.72, screened + light_trail * 0.24, 0.55 + 0.30 * hi_scene);

    // Subtle warm ribbon tint when color_mix < 1.0.
    if (ctx.color_mix < 0.999) {
        let tinted_mono = ctx.tint * fx_luma(out_col) * 1.10;
        out_col = mix(tinted_mono, out_col, ctx.color_mix);
    }

    return fx_soft_shoulder(out_col);
}
