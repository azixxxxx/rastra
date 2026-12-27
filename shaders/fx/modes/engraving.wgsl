// MIT - Rastra v2.3.0 FX Mode 46: `engraving` (Copperplate & Banknote Burin Engraving)
// Bold undulating variable-thickness horizontal banknote lines (`7.5-24 px` pitch)
// staying crisp thin waves in bright sky and swelling into rich deep black ink in shadows
// on warm ivory parchment (`fx_paper_substrate`, `9` mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res;
    let px_s = max(ctx.px_scale, 0.5);

    // Bold readable undulating line period (7.5-24 px scaled).
    let target_lines = clamp(ctx.density * 0.72 / max(ctx.scale, 0.25), 22.0, 105.0);
    let period_px = clamp(ctx.res.y / target_lines, 7.5 * px_s, 24.0 * px_s);
    let inv_period = 1.0 / period_px;

    // Horizontal banknote lines at default param_b = 0.5, tiltable via param_b.
    let base_angle = (ctx.param_b - 0.5) * 0.95;
    let ca = cos(base_angle);
    let sa = sin(base_angle);
    let line_t = vec2<f32>(ca, sa);
    let line_n = vec2<f32>(-sa, ca);

    // Secondary cross-burin angle (~50 deg offset) reserved for deep shadow massing.
    let cross_angle = base_angle + 0.88;
    let cc = cos(cross_angle);
    let sc = sin(cross_angle);
    let cross_t = vec2<f32>(cc, sc);
    let cross_n = vec2<f32>(-sc, cc);

    let p_centered = px - ctx.res * 0.5;
    let u_along = dot(p_centered, line_t) * inv_period;
    let v_across = dot(p_centered, line_n) * inv_period;
    let cu_along = dot(p_centered, cross_t) * inv_period * 1.10;
    let cv_across = dot(p_centered, cross_n) * inv_period * 1.10;

    // Adaptive exposure + local contrast so shadows reach true black without losing detail.
    let exposed = fx_adaptive_exposure(mix(nb.rgb, nb.mean_rgb, 0.28), nb.mean_luma);
    let local_luma = clamp(fx_luma(exposed) + nb.local_contrast * 0.24, 0.0, 1.0);
    let darkness = clamp(1.0 - local_luma, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let m_on = ctx.motion > 0.0001;
    let m_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_primary = select(
        0.0,
        sin(m_phase * 1.95 + nb.mean_luma * 6.8 + u_along * 0.22) * 0.34 * ctx.motion
            + cos(m_phase * 1.25 - v_across * 0.14 + nb.edge * 4.5) * 0.14 * ctx.motion,
        m_on
    );
    let wave_cross = select(
        0.0,
        cos(m_phase * 1.55 - nb.mean_luma * 6.2 + cu_along * 0.20) * 0.28 * ctx.motion,
        m_on
    );
    let shimmer = select(
        0.0,
        sin(m_phase * 2.3 + local_luma * 9.0 + u_along * 0.16) * 0.06 * ctx.motion,
        m_on
    );

    // Undulating woodcut/copperplate groove flow driven by luminance relief and local gradient.
    let grad_warp_p = clamp(dot(nb.grad, line_n) * 3.4, -0.80, 0.80);
    let relief_p = (local_luma - 0.5) * (2.2 + 1.4 * ctx.param_a);
    let hand_undul = sin(u_along * 0.24 + local_luma * 3.4) * 0.30
        + (fx_vnoise2(vec2<f32>(u_along * 0.10, v_across * 0.16)) - 0.5) * 0.34;
    let coord_p = v_across + relief_p + grad_warp_p + hand_undul + wave_primary;

    let dist_p = abs(fract(coord_p) - 0.5);
    let aa_p = clamp(0.92 * inv_period, 0.025, 0.125);

    // Crisp thin wavy hairlines stay visible in bright sky (`w_min = 0.068`),
    // swelling smoothly up to `0.50` solid deep black copperplate masses in shadows!
    let burin_gain = 0.86 + 0.30 * ctx.param_a;
    let shadow_swell = fx_sstep(0.58, 0.92, darkness) * 0.10;
    let w_primary = clamp(0.068 + darkness * 0.39 * burin_gain + shadow_swell + shimmer, 0.0, 0.505);
    let spec_cut = 1.0 - fx_sstep(0.96, 0.995, local_luma);
    let cov_primary = (1.0 - fx_sstep(w_primary - aa_p, w_primary + aa_p, dist_p)) * spec_cut;

    // Cross-burin hatching reinforces deep shadows cleanly.
    let grad_warp_c = clamp(dot(nb.grad, cross_n) * 2.6, -0.70, 0.70);
    let relief_c = (local_luma - 0.5) * 1.7;
    let coord_c = cv_across + relief_c + grad_warp_c + wave_cross;
    let dist_c = abs(fract(coord_c) - 0.5);
    let aa_c = clamp(0.95 * inv_period * 1.10, 0.03, 0.14);

    let cross_mask = fx_sstep(0.56, 0.90, darkness) * (0.45 + 0.55 * ctx.param_c);
    let w_cross = clamp(cross_mask * 0.28 + shimmer * 0.4, 0.0, 0.30);
    let cov_cross = (1.0 - fx_sstep(w_cross - aa_c, w_cross + aa_c, dist_c)) * fx_sstep(0.02, 0.14, cross_mask);

    // Bold burin silhouette contour along strong image edges.
    let edge_ink = fx_sstep(0.042, 0.18, nb.edge) * (0.62 + 0.34 * darkness);
    let press_var = 0.93 + 0.07 * fx_vnoise2(vec2<f32>(u_along * 0.85, floor(coord_p) * 1.7));
    let ink_cov = clamp(max(cov_primary, cov_cross * 0.84) * press_var + edge_ink * 0.72, 0.0, 0.98);

    // Crisp warm ivory parchment via shared `fx_paper_substrate` (zero muddy grey haze!).
    let paper_base = fx_paper_substrate(ctx.uv, vec3<f32>(0.96, 0.925, 0.84), 0.45);
    let subtle_wash = mix(paper_base, paper_base * clamp(exposed * 0.35 + vec3<f32>(0.68), vec3<f32>(0.0), vec3<f32>(1.0)), ctx.color_mix * 0.22);

    // Deep warm charcoal-black copperplate ink.
    let ink_classic = vec3<f32>(0.048, 0.042, 0.038);
    let ink_tinted = clamp(mix(ink_classic, exposed * 0.26 + vec3<f32>(0.025, 0.022, 0.024), 0.42), vec3<f32>(0.02), vec3<f32>(0.28));
    let ink_col = mix(ink_classic, ink_tinted, ctx.color_mix * 0.35);

    return clamp(mix(subtle_wash, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
