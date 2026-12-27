// MIT - Rastra v2.3.0 FX Mode 50: `sketch` (Hand-Drawn Graphite Pencil Sketch on Sketchbook Paper)
// Multi-scale adaptive contour outlines + tangent-steered directional graphite strokes + cross-hatching
// + warm toothy sketchbook paper (#F4F0E6) + delicate colored-pencil tint + hand-drawn line-boil motion.

fn sketch_stroke_layer(p: vec2<f32>, dir: vec2<f32>, freq_along: f32, freq_across: f32, seed: vec2<f32>) -> f32 {
    let perp = vec2<f32>(-dir.y, dir.x);
    let along = dot(p, dir);
    let across = dot(p, perp);
    let n1 = fx_vnoise2(vec2<f32>(along * freq_along, across * freq_across) + seed);
    let n2 = fx_vnoise2(vec2<f32>(along * freq_along * 2.1, across * freq_across * 1.9) + seed * 1.7 + vec2<f32>(11.3, 5.7));
    return clamp(n1 * 0.65 + n2 * 0.35, 0.0, 1.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let boil_step = select(0.0, floor(phase * 9.0), has_motion);
    let boil_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 7.31, boil_step * 13.17), has_motion);

    let line_weight = 0.65 + 0.70 * ctx.param_a;
    let shade_amt = 0.55 + 0.90 * ctx.param_b;
    let tooth_amt = 0.50 + 1.00 * ctx.param_c;
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let stroke_scale = max(ctx.px_scale * max(ctx.scale, 0.35), 0.35);
    let p_px = ctx.uv * ctx.res / stroke_scale;

    // Subtle organic hand-drawn line boil UV displacement when motion > 0 (bit-exact 0.0 when static).
    let boil_uv_off = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(
            fx_snoise(p_px * 0.022 + boil_seed),
            fx_snoise(p_px * 0.022 + boil_seed + vec2<f32>(37.4, 19.2))
        ) * (2.6 * ctx.px_scale * ctx.motion) * inv_res,
        has_motion
    );
    let uv_s = clamp(ctx.uv + boil_uv_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    // Primary 3x3 isotropic Scharr neighborhood analysis.
    let nb = fx_neighborhood(uv_s, ctx.res);

    // Secondary wider contour scale + hand-drawn over-sketch wobble for expressive pencil outlines.
    let wobble_seed = vec2<f32>(3.1, 8.7) + boil_seed * 0.63;
    let wobble = vec2<f32>(
        fx_snoise(p_px * 0.045 + wobble_seed),
        fx_snoise(p_px * 0.045 + wobble_seed + vec2<f32>(17.9, 29.1))
    ) * (1.35 * ctx.px_scale) * inv_res;
    let uv_w = clamp(uv_s + wobble, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let w_step = vec2<f32>(3.0 * ctx.px_scale) * inv_res;
    let cw_l = fx_sample(uv_w - vec2<f32>(w_step.x, 0.0));
    let cw_r = fx_sample(uv_w + vec2<f32>(w_step.x, 0.0));
    let cw_u = fx_sample(uv_w - vec2<f32>(0.0, w_step.y));
    let cw_d = fx_sample(uv_w + vec2<f32>(0.0, w_step.y));
    let wide_luma_e = length(vec2<f32>(fx_luma(cw_r) - fx_luma(cw_l), fx_luma(cw_d) - fx_luma(cw_u)));
    let wide_rgb_e = length(cw_r - cw_l) * 0.58 + length(cw_d - cw_u) * 0.58;

    // Adaptive contour gain: boosts low-luma dark-scene silhouettes without blowing out bright edges.
    let dark_boost = mix(2.95, 1.0, fx_sstep(0.04, 0.44, nb.mean_luma));
    let raw_edge = max(nb.edge * 1.45, max(wide_luma_e * 0.95, wide_rgb_e * 0.60));
    let adapted_edge = raw_edge * dark_boost * line_weight;

    // Secondary faint loose double-sketch contour for authentic hand-drawn feel.
    let ghost_off = nb.normal * (2.2 * ctx.px_scale * inv_res) + wobble * 1.4;
    let uv_g = clamp(uv_s + ghost_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let cg_a = fx_sample(uv_g + vec2<f32>(w_step.x * 0.7, 0.0));
    let cg_b = fx_sample(uv_g - vec2<f32>(w_step.x * 0.7, 0.0));
    let cg_c = fx_sample(uv_g + vec2<f32>(0.0, w_step.y * 0.7));
    let cg_d = fx_sample(uv_g - vec2<f32>(0.0, w_step.y * 0.7));
    let ghost_edge = length(vec2<f32>(fx_luma(cg_a) - fx_luma(cg_b), fx_luma(cg_c) - fx_luma(cg_d))) * dark_boost * line_weight;

    // Warm toothy sketchbook paper (#F4F0E6) with multi-scale fiber & tooth.
    let paper_base = vec3<f32>(0.9568627, 0.9411765, 0.9019608);
    let paper_boil = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 4.13, boil_step * 2.71), has_motion);
    let paper_fbm = fx_fbm(p_px * 0.018 + paper_boil * 0.25);
    let tooth_coarse = fx_vnoise2(p_px * 0.24 + paper_boil);
    let tooth_fine = fx_vnoise2(p_px * 0.62 + paper_boil * 1.3 + vec2<f32>(23.1, 41.7));
    let paper_tooth = clamp(tooth_coarse * 0.55 + tooth_fine * 0.45, 0.0, 1.0);
    let paper_var = (paper_fbm - 0.5) * 0.048 * tooth_amt + (paper_tooth - 0.5) * 0.036 * tooth_amt;
    var paper_col = clamp(paper_base + vec3<f32>(paper_var, paper_var * 0.96, paper_var * 0.86), vec3<f32>(0.0), vec3<f32>(1.0));

    // Gentle sketchbook page edge warmth.
    let vc = ctx.uv - vec2<f32>(0.5, 0.5);
    let page_vig = 1.0 - clamp(dot(vc, vc) * 0.16, 0.0, 0.10);
    paper_col = paper_col * page_vig;

    // Pressure-varied graphite contours modulated by paper tooth.
    let pressure = 0.72 + 0.28 * fx_vnoise2(p_px * 0.09 + boil_seed * 0.4);
    let tooth_catch = mix(0.62, 1.15, paper_tooth);
    let contour_main = fx_sstep(0.085, 0.34, adapted_edge) * pressure * clamp(tooth_catch, 0.0, 1.0);
    let contour_ghost = fx_sstep(0.16, 0.48, ghost_edge) * 0.26 * paper_tooth;
    let contour = clamp(contour_main + contour_ghost * (1.0 - contour_main * 0.6), 0.0, 1.0);

    // Directional graphite shading steered along `nb.tangent` (blended smoothly to artist diagonal in flat zones).
    let artist_dir = vec2<f32>(0.819152, -0.573576);
    let steer_w = fx_sstep(0.03, 0.26, nb.coherence);
    let stroke_dir = fx_norm_safe(mix(artist_dir, nb.tangent, steer_w), artist_dir);
    let cross_dir = fx_norm_safe(stroke_dir * 0.56 + vec2<f32>(-stroke_dir.y, stroke_dir.x) * 0.83, vec2<f32>(0.56, 0.83));

    // Gentle stroke drift along edges/tangent when motion > 0 (exact 0.0 when static).
    let drift = select(
        vec2<f32>(0.0, 0.0),
        stroke_dir * (phase * 10.5 * ctx.motion) + vec2<f32>(boil_step * 2.9, boil_step * 1.7),
        has_motion
    );
    let p_hatch = p_px + drift;

    // Perceptual tonal darkness with preserved shadow separation and clean paper highlights.
    let tone_luma = clamp(fx_pow_safe(nb.mean_luma * 0.72 + nb.luma * 0.28, 0.78), 0.0, 1.0);
    let dark = 1.0 - tone_luma;
    let highlight_guard = 1.0 - fx_sstep(0.76, 0.94, tone_luma);

    // Density gently tunes stroke fineness while keeping defaults well-balanced.
    let dens_fac = clamp(ctx.density / 80.0, 0.65, 1.55);
    let s_light = sketch_stroke_layer(p_hatch, stroke_dir, 0.055 * dens_fac, 0.34 * dens_fac, vec2<f32>(1.7, 3.3));
    let s_mid = sketch_stroke_layer(p_hatch, stroke_dir, 0.075 * dens_fac, 0.52 * dens_fac, vec2<f32>(19.4, 7.1));
    let s_cross = sketch_stroke_layer(p_hatch, cross_dir, 0.070 * dens_fac, 0.48 * dens_fac, vec2<f32>(31.8, 14.2));

    let tier1 = fx_sstep(0.14, 0.58, dark) * fx_sstep(0.32, 0.80, s_light) * 0.34;
    let tier2 = fx_sstep(0.38, 0.78, dark) * fx_sstep(0.28, 0.76, s_mid) * 0.38;
    let tier3 = fx_sstep(0.62, 0.94, dark) * fx_sstep(0.34, 0.82, s_cross) * 0.34;

    // Soft graphite smudge tone in shadows modulated by paper tooth so paper always breathes.
    let smudge = fx_sstep(0.28, 0.96, dark) * 0.22 * (0.55 + 0.45 * paper_fbm);
    let graphite_tooth = mix(1.0, 0.48 + 0.72 * paper_tooth, clamp(tooth_amt * 0.75, 0.0, 1.0));
    let shading = clamp((tier1 + tier2 + tier3 + smudge) * shade_amt * graphite_tooth * highlight_guard, 0.0, 0.82);

    // Combine graphite contours and shading.
    let ink_density = clamp(shading + contour * (1.0 - shading * 0.35), 0.0, 0.94);

    // Graphite pigment + optional delicate colored-pencil tint (`ctx.color_mix`).
    let src_rgb = fx_sample_rgb(uv_s, ctx.chroma);
    let cinfo = fx_color_info(src_rgb);
    let graphite_core = vec3<f32>(0.145, 0.140, 0.155);
    let graphite_soft = vec3<f32>(0.245, 0.238, 0.255);
    let base_graphite = mix(graphite_soft, graphite_core, contour);

    // Delicate colored-pencil pigment in strokes + subtle waxy wash on vivid regions.
    let pencil_pigment = clamp(src_rgb * 0.62 + vec3<f32>(0.06, 0.055, 0.06), vec3<f32>(0.0), vec3<f32>(1.0));
    let stroke_col = mix(base_graphite, mix(base_graphite, pencil_pigment, 0.50), ctx.color_mix * fx_sstep(0.05, 0.35, cinfo.chroma));

    let wash_tint = mix(vec3<f32>(1.0, 1.0, 1.0), clamp(src_rgb * 0.65 + vec3<f32>(0.38, 0.37, 0.36), vec3<f32>(0.0), vec3<f32>(1.0)), 0.26 * ctx.color_mix * fx_sstep(0.08, 0.45, cinfo.chroma));
    let tinted_paper = paper_col * wash_tint;

    let sketched = mix(tinted_paper, stroke_col, ink_density);
    return clamp(sketched, vec3<f32>(0.0), vec3<f32>(1.0));
}
