// MIT - Rastra v2.3.0 FX Mode 38: `shape_lines` (LINES - architectural variable-width scan ribbons)
// Crisp horizontal variable-width raster scan ribbons modulated by continuous local luminance
// with subpixel AA (`fx_sstep`), rich photo colors on a deep dark ground, and smart motion ripples/pulses.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Physical-resolution-aware line pitch (crisp architectural scanline spacing).
    let raw_pitch = ctx.res.x * ctx.scale / max(ctx.density, 12.0);
    let pitch = clamp(raw_pitch * 0.72, 4.5 * ctx.px_scale, 34.0 * ctx.px_scale);
    let inv_res_y = 1.0 / max(ctx.res.y, 1.0);

    let px_y = ctx.uv.y * ctx.res.y;
    var y_coord = px_y;
    var motion_phase = 0.0;

    // Smart image-aware harmonic ripple when motion > 0 (bit-exact static at motion == 0).
    // Uses continuous vertical phase `py_cont` so ribbons undulate smoothly without row-pinching.
    if (ctx.motion > 0.0001) {
        motion_phase = fx_motion_phase(ctx.motion, ctx.speed);
        let py_cont = px_y / pitch;
        let guide_lum = clamp(fx_luma(fx_sample(ctx.uv)), 0.0, 1.0);
        let wave1 = sin(ctx.uv.x * FX_TAU * 2.0 - motion_phase * 1.9 + py_cont * 0.34);
        let wave2 = sin(ctx.uv.x * FX_TAU * 3.8 + motion_phase * 1.15 - py_cont * 0.21);
        let ripple = (wave1 * 0.74 + wave2 * 0.26) * (0.35 + 0.65 * guide_lum);
        y_coord = px_y + ripple * pitch * 0.22 * ctx.motion;
    }

    let row = floor(y_coord / pitch);
    let local_y = fract(y_coord / pitch) - 0.5;

    // Continuous along-line sampling with 3-tap vertical integration across the ribbon band
    // so fine highlights (stars, windows, specular edges) register cleanly without X-blockiness.
    let line_y = clamp((row + 0.5) * pitch * inv_res_y, 0.0, 1.0);
    let dy_tap = 0.28 * pitch * inv_res_y;
    let c_mid = fx_sample_rgb(vec2<f32>(ctx.uv.x, line_y), ctx.chroma);
    let c_up = fx_sample_rgb(vec2<f32>(ctx.uv.x, clamp(line_y - dy_tap, 0.0, 1.0)), ctx.chroma);
    let c_dn = fx_sample_rgb(vec2<f32>(ctx.uv.x, clamp(line_y + dy_tap, 0.0, 1.0)), ctx.chroma);
    let src = c_mid * 0.50 + (c_up + c_dn) * 0.25;

    let lum = clamp(fx_luma(src), 0.0, 1.0);
    let lum_vis = fx_sstep(0.015, 0.085, lum);
    let lum_curve = fx_pow_safe(lum, 0.74);

    // Traveling luminous pulses flowing horizontally along bright ribbons when animated.
    var pulse_width = 0.0;
    var pulse_glow = 0.0;
    if (ctx.motion > 0.0001) {
        let row_h = fx_hash21(vec2<f32>(row, 19.37));
        let bright_gate = fx_sstep(0.08, 0.58, lum);
        let hi_gate = fx_sstep(0.24, 0.84, lum);
        let p1 = 0.5 + 0.5 * sin((ctx.uv.x * 2.4 - motion_phase * (0.62 + 0.38 * row_h) + row_h * 4.1) * FX_TAU);
        let p2 = 0.5 + 0.5 * sin((ctx.uv.x * 5.2 - motion_phase * (1.05 + 0.45 * row_h) + row * 0.31) * FX_TAU);
        let primary_pulse = fx_pow_safe(p1, 2.6) * bright_gate;
        let fine_shimmer = fx_pow_safe(p2, 2.0) * hi_gate;
        pulse_width = (0.065 * primary_pulse + 0.025 * fine_shimmer) * ctx.motion;
        pulse_glow = (0.34 * primary_pulse + 0.16 * fine_shimmer) * ctx.motion;
    }

    // Param A (`SIZE`): ribbon thickness; Param B (`BOOST`): ink intensity; Param C (`SOFT`): AA softness.
    let size_gain = 0.58 + 0.84 * ctx.param_a;
    let half_w = clamp(((0.032 + 0.415 * lum_curve) * size_gain + pulse_width) * lum_vis, 0.0, 0.475);

    let px_aa = 1.05 / max(pitch, 4.0);
    let aa = clamp(px_aa * (0.72 + 1.48 * ctx.param_c), 0.012, 0.16);
    let dist_y = abs(local_y);
    let cov = 1.0 - fx_sstep(half_w - aa, half_w + aa, dist_y);

    // Subtle plotter-ink core profile across ribbon cross-section.
    let core = 1.0 - fx_sstep(0.0, max(half_w, 0.04), dist_y);

    // Preserve crisp vivid photo colors on a deep dark architectural ground.
    let boost = 0.88 + 0.54 * ctx.param_b;
    let max_c = max(src.r, max(src.g, src.b));
    let min_c = min(src.r, min(src.g, src.b));
    let chroma_pop = mix(vec3<f32>(lum), src, 1.14 + 0.12 * clamp(max_c - min_c, 0.0, 1.0));
    let ink_photo = clamp(chroma_pop, vec3<f32>(0.0), vec3<f32>(1.0)) * boost * (0.92 + 0.16 * core);
    let ink_tint = ctx.tint * (0.32 + 0.88 * lum_curve) * boost;

    var fg = mix(ink_tint, ink_photo, ctx.color_mix);
    if (pulse_glow > 0.0001) {
        let sheen_col = mix(fg, vec3<f32>(1.0, 0.98, 0.94), 0.32);
        fg = fg + sheen_col * pulse_glow;
    }
    fg = fx_soft_shoulder(fg);

    let ground = mix(vec3<f32>(0.018, 0.021, 0.028), src * 0.10, ctx.color_mix * 0.45);
    return clamp(mix(ground, fg, cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
