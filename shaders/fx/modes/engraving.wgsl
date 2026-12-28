// MIT - Rastra v2.4.0 FX Mode 46: `engraving` (Intaglio Copperplate & Banknote Burin Engraving)
// Refined contour-following variable-width burin strokes (`5.5-15 px` pitch) with slope-aware
// 1 px analytical anti-aliasing, clean solid-shadow seam closure, delicate highlight taper
// on crisp ivory parchment (`fx_paper_substrate`, `9` mode taps, bit-exact static).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res;
    let px_s = max(ctx.px_scale, 0.5);

    // Refined banknote/copperplate line pitch (~7.5-8.5 px at 720p default, scalable).
    let target_lines = clamp(ctx.density * 1.15 / max(ctx.scale, 0.25), 36.0, 145.0);
    let period_px = clamp(ctx.res.y / target_lines, 5.5 * px_s, 15.0 * px_s);
    let inv_period = 1.0 / period_px;

    // Horizontal banknote lines at default param_b = 0.5, tiltable via param_b.
    let base_angle = (ctx.param_b - 0.5) * 0.95;
    let ca = cos(base_angle);
    let sa = sin(base_angle);
    let line_t = vec2<f32>(ca, sa);
    let line_n = vec2<f32>(-sa, ca);

    // Secondary cross-burin angle (~52 deg offset) for deep diamond shadow massing.
    let cross_angle = base_angle + 0.90757;
    let cc = cos(cross_angle);
    let sc = sin(cross_angle);
    let cross_t = vec2<f32>(cc, sc);
    let cross_n = vec2<f32>(-sc, cc);

    let p_centered = px - ctx.res * 0.5;
    let u_along = dot(p_centered, line_t) * inv_period;
    let v_across = dot(p_centered, line_n) * inv_period;
    let cross_period_px = period_px * 0.92;
    let cu_along = dot(p_centered, cross_t) / cross_period_px;
    let cv_across = dot(p_centered, cross_n) / cross_period_px;

    // Balanced tonal range preserving full white parchment highlights and structured dark shadows.
    let raw_l = fx_luma(mix(nb.rgb, nb.mean_rgb, 0.20));
    let exp_rgb = mix(nb.rgb, fx_adaptive_exposure(nb.rgb, nb.mean_luma), 0.45);
    let local_luma = clamp(mix(raw_l, fx_luma(exp_rgb), 0.50) + nb.local_contrast * 0.36, 0.0, 1.0);
    let darkness = clamp(1.0 - local_luma, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let m_on = ctx.motion > 0.0001;
    let m_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_primary = select(
        0.0,
        sin(m_phase * 1.95 + nb.mean_luma * 6.4 + u_along * 0.22) * 0.28 * ctx.motion
            + cos(m_phase * 1.25 - v_across * 0.14 + nb.edge * 4.2) * 0.12 * ctx.motion,
        m_on
    );
    let wave_cross = select(
        0.0,
        cos(m_phase * 1.55 - nb.mean_luma * 5.8 + cu_along * 0.20) * 0.24 * ctx.motion,
        m_on
    );
    let shimmer = select(
        0.0,
        sin(m_phase * 2.3 + local_luma * 9.0 + u_along * 0.16) * 0.055 * ctx.motion,
        m_on
    );

    // Restrained, organic contour-hugging relief warp (zero staircase kinks at object boundaries!).
    let grad_warp_p = clamp(dot(nb.grad, line_n) * 1.15, -0.35, 0.35);
    let relief_p = (nb.mean_luma - 0.5) * (0.62 + 0.42 * ctx.param_a);
    let hand_undul = sin(u_along * 0.20 + nb.mean_luma * 2.4) * 0.11
        + (fx_vnoise2(vec2<f32>(u_along * 0.09, v_across * 0.14)) - 0.5) * 0.14;
    let coord_p = v_across + relief_p + grad_warp_p + hand_undul + wave_primary;

    let dist_p = abs(fract(coord_p) - 0.5);
    // Analytical slope compensation keeps warped lines razor-sharp 1 px anti-aliased without dpdx hazards.
    let slope_p = 1.0 + abs(dot(nb.grad, line_n)) * 1.4;

    // Graceful burin taper: open clean parchment in brightest highlights, crisp fine engraving lines
    // through midtones, swelling smoothly into rich solid black copperplate ink in deepest shadows.
    let burin_gain = 0.86 + 0.28 * ctx.param_a;
    let hi_taper = 1.0 - fx_sstep(0.84, 0.96, local_luma);
    let min_w = max(0.055, 0.85 * inv_period) * hi_taper;
    let shadow_swell = fx_sstep(0.76, 0.98, darkness) * 0.15;
    let w_primary = clamp(min_w + darkness * 0.35 * burin_gain + shadow_swell + shimmer, 0.0, 0.52);

    let d_px_p = (dist_p - w_primary) * period_px / slope_p;
    let solid_p = fx_sstep(0.485, 0.505, w_primary);
    let cov_primary = clamp(0.5 - d_px_p, 0.0, 1.0) * fx_sstep(0.01, 0.06, hi_taper + darkness);

    // Cross-burin diamond hatching reinforces deep shadows cleanly (1 px analytical AA).
    let grad_warp_c = clamp(dot(nb.grad, cross_n) * 0.95, -0.30, 0.30);
    let relief_c = (nb.mean_luma - 0.5) * 0.52;
    let coord_c = cv_across + relief_c + grad_warp_c + wave_cross;
    let dist_c = abs(fract(coord_c) - 0.5);
    let slope_c = 1.0 + abs(dot(nb.grad, cross_n)) * 1.3;

    let cross_mask = fx_sstep(0.54, 0.86, darkness) * (0.48 + 0.52 * ctx.param_c);
    let w_cross = clamp(cross_mask * 0.28 + shimmer * 0.35, 0.0, 0.32);
    let d_px_c = (dist_c - w_cross) * cross_period_px / slope_c;
    let cov_cross = clamp(0.5 - d_px_c, 0.0, 1.0) * fx_sstep(0.02, 0.12, cross_mask);

    // Crisp burin silhouette contour along structural edges (narrow crisp window).
    let edge_ink = fx_sstep(0.052, 0.120, nb.edge) * (0.72 + 0.28 * darkness);
    let press_var = 0.95 + 0.05 * fx_vnoise2(vec2<f32>(u_along * 0.85, floor(coord_p) * 1.7));
    let line_cov = max(max(cov_primary, cov_cross * 0.88) * press_var, solid_p);
    var ink_cov = clamp(max(line_cov, edge_ink * 0.92), 0.0, 0.99);

    // Subtle highlight-engraved rim along dark-on-dark edges so nocturnal silhouettes read cleanly!
    let dark_scene = 1.0 - fx_sstep(0.05, 0.22, nb.mean_luma);
    let rim_cut = fx_sstep(0.032, 0.095, nb.edge) * fx_sstep(0.008, 0.045, nb.local_contrast) * dark_scene;
    ink_cov = clamp(ink_cov * (1.0 - rim_cut * 0.82), 0.0, 0.99);

    // Crisp warm ivory cotton parchment via shared `fx_paper_substrate` (zero muddy grey haze!).
    let paper_base = fx_paper_substrate(ctx.uv, vec3<f32>(0.972, 0.945, 0.880), 0.38);
    let hi_keep = 1.0 - fx_sstep(0.76, 0.92, raw_l);
    let subtle_wash = mix(
        paper_base,
        paper_base * clamp(exp_rgb * 0.30 + vec3<f32>(0.72), vec3<f32>(0.0), vec3<f32>(1.0)),
        ctx.color_mix * 0.16 * hi_keep
    );

    // Deep warm charcoal-black copperplate intaglio ink.
    let ink_classic = vec3<f32>(0.032, 0.028, 0.026);
    let ink_tinted = clamp(mix(ink_classic, exp_rgb * 0.24 + vec3<f32>(0.018, 0.016, 0.018), 0.38), vec3<f32>(0.015), vec3<f32>(0.24));
    let ink_col = mix(ink_classic, ink_tinted, ctx.color_mix * 0.32);

    return clamp(mix(subtle_wash, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
