// MIT - Rastra v2.3.0 FX Mode 46: `engraving` (Copperplate & Banknote Burin Engraving)
// Parallel undulating burin lines warped by local luminance and Sobel gradient,
// tapered line weights, deep-shadow cross-burin hatching, and antique ivory parchment paper.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res;
    let px_s = max(ctx.px_scale, 0.5);

    // Line spacing in pixels: crisp, anti-aliased burin grooves across resolutions.
    let target_lines = clamp(ctx.density * 1.45 / max(ctx.scale, 0.25), 32.0, 220.0);
    let period_px = clamp(ctx.res.y / target_lines, 4.2 * px_s, 18.0 * px_s);
    let inv_period = 1.0 / period_px;

    // Primary engraving angle (~11 deg classic banknote tilt, tunable via param_b).
    let base_angle = 0.19 + (ctx.param_b - 0.5) * 1.25;
    let ca = cos(base_angle);
    let sa = sin(base_angle);
    let line_t = vec2<f32>(ca, sa);
    let line_n = vec2<f32>(-sa, ca);

    // Secondary cross-burin angle (~48 deg offset for copperplate shadow hatching).
    let cross_angle = base_angle + 0.84;
    let cc = cos(cross_angle);
    let sc = sin(cross_angle);
    let cross_t = vec2<f32>(cc, sc);
    let cross_n = vec2<f32>(-sc, cc);

    // Coordinates along and across burin grooves.
    let p_centered = px - ctx.res * 0.5;
    let u_along = dot(p_centered, line_t) * inv_period;
    let v_across = dot(p_centered, line_n) * inv_period;
    let cu_along = dot(p_centered, cross_t) * inv_period * 1.12;
    let cv_across = dot(p_centered, cross_n) * inv_period * 1.12;

    // Local tone with gentle shadow lift so dark scenes preserve crisp engraved grooves.
    let local_luma = clamp(mix(nb.luma, nb.mean_luma, 0.30) + nb.local_contrast * 0.18, 0.0, 1.0);
    let shaped_luma = fx_pow_safe(local_luma, 0.86);
    let darkness = clamp(1.0 - shaped_luma, 0.0, 1.0);

    // Smart image-aware motion: strictly 0.0 when ctx.motion == 0.0 (bit-exact static).
    let m_on = ctx.motion > 0.0001;
    let m_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_primary = select(
        0.0,
        sin(m_phase * 1.95 + nb.mean_luma * 7.2 + u_along * 0.22) * 0.30 * ctx.motion
            + cos(m_phase * 1.25 - v_across * 0.14 + nb.edge * 5.0) * 0.12 * ctx.motion,
        m_on
    );
    let wave_cross = select(
        0.0,
        cos(m_phase * 1.55 - nb.mean_luma * 6.4 + cu_along * 0.20) * 0.26 * ctx.motion,
        m_on
    );
    let shimmer = select(
        0.0,
        sin(m_phase * 2.3 + nb.luma * 9.5 + u_along * 0.16) * 0.055 * ctx.motion,
        m_on
    );

    // Contour warp from local luminance relief, Sobel gradient projection, and gentle undulation.
    let grad_warp_p = clamp(dot(nb.grad, line_n) * 3.8, -0.85, 0.85);
    let relief_p = (nb.mean_luma - 0.5) * (2.6 + 1.4 * ctx.param_a);
    let hand_undul = sin(u_along * 0.28 + nb.mean_luma * 3.14159) * 0.22
        + (fx_vnoise2(vec2<f32>(u_along * 0.12, v_across * 0.18)) - 0.5) * 0.24;
    let coord_p = v_across + relief_p + grad_warp_p + hand_undul + wave_primary;

    // Primary burin groove distance to nearest line center in [0, 0.5].
    let dist_p = abs(fract(coord_p) - 0.5);
    let aa_p = clamp(1.15 * inv_period, 0.035, 0.22);

    // Tapered burin width: swells in shadows, tapers cleanly to hairlines in highlights.
    // Capped below 0.42 so dark areas retain fine parchment separation instead of solid black.
    let burin_gain = 0.84 + 0.32 * ctx.param_a;
    let w_primary = clamp((darkness * 0.43 * burin_gain - 0.035) + shimmer, 0.0, 0.415);
    let highlight_fade = 1.0 - fx_sstep(0.84, 0.98, local_luma);
    let cov_primary = (1.0 - fx_sstep(w_primary - aa_p, w_primary + aa_p, dist_p)) * highlight_fade;

    // Secondary cross-burin shading reserved for deep shadows so midtones show crisp parallel lines.
    let grad_warp_c = clamp(dot(nb.grad, cross_n) * 2.8, -0.75, 0.75);
    let relief_c = (nb.mean_luma - 0.5) * 1.9;
    let coord_c = cv_across + relief_c + grad_warp_c + wave_cross;
    let dist_c = abs(fract(coord_c) - 0.5);
    let aa_c = clamp(1.25 * inv_period * 1.12, 0.04, 0.24);

    let cross_mask = fx_sstep(0.54, 0.92, darkness) * (0.45 + 0.55 * ctx.param_c);
    let w_cross = clamp(cross_mask * 0.23 + shimmer * 0.4, 0.0, 0.25);
    let cov_cross = (1.0 - fx_sstep(w_cross - aa_c, w_cross + aa_c, dist_c)) * fx_sstep(0.02, 0.14, cross_mask);

    // Crisp burin contour accent along strong image edges.
    let edge_ink = fx_sstep(0.045, 0.22, nb.edge) * (0.48 + 0.32 * darkness);

    // Subtle organic burin stroke modulation (fine ink-press variation along the groove).
    let press_var = 0.90 + 0.10 * fx_vnoise2(vec2<f32>(u_along * 0.9, floor(coord_p) * 1.7));
    let ink_cov = clamp(max(cov_primary, cov_cross * 0.72) * press_var + edge_ink * 0.58, 0.0, 0.93);

    // Antique ivory / parchment paper tone (#F3EFE6) with subtle cotton-rag paper texture.
    let paper_base = vec3<f32>(0.95294, 0.93725, 0.90196);
    let rag_fine = fx_vnoise2(px / (2.4 * px_s)) - 0.5;
    let rag_broad = fx_fbm(ctx.uv * vec2<f32>(12.0, 7.0)) - 0.5;
    let paper_textured = clamp(
        paper_base + vec3<f32>(rag_fine * 0.026 + rag_broad * 0.032),
        vec3<f32>(0.84, 0.81, 0.76),
        vec3<f32>(0.99, 0.98, 0.95)
    );

    // Delicate color_mix tinting: hand-tinted engraving wash on parchment + rich tinted ink.
    let src_wash = mix(paper_textured, clamp(ctx.rgb * 0.55 + vec3<f32>(0.45), vec3<f32>(0.0), vec3<f32>(1.0)), 0.42);
    let paper_col = mix(paper_textured, src_wash, ctx.color_mix * 0.72);

    // Deep warm iron-gall / copperplate burin ink (never flat digital black).
    let ink_classic = vec3<f32>(0.115, 0.104, 0.095);
    let ink_tinted = clamp(mix(ink_classic, ctx.rgb * 0.38 + vec3<f32>(0.04, 0.038, 0.042), 0.62), vec3<f32>(0.05), vec3<f32>(0.42));
    let ink_col = mix(ink_classic, ink_tinted, ctx.color_mix * 0.78);

    // Slight warm highlight paper gleam on brightest peaks (moon / speculars).
    let bright_gleam = fx_sstep(0.86, 0.99, local_luma) * 0.04;
    let final_paper = clamp(paper_col + vec3<f32>(bright_gleam), vec3<f32>(0.0), vec3<f32>(1.0));

    return clamp(mix(final_paper, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
