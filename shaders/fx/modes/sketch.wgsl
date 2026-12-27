// MIT - Rastra v2.3.0 FX Mode 50: `sketch` (Bold Expressive Charcoal & Graphite Sketch)
// Single 3x3 chromatic+luma Scharr stencil (`<= 9` mode taps, cut from 18!) + bold
// charcoal silhouettes + tangent-steered shading on bright sketchbook `fx_paper_substrate`.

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
    let boil_step = select(0.0, fx_step_wrap(floor(phase * 9.0)), has_motion);
    let boil_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 7.31, boil_step * 13.17), has_motion);

    let line_weight = 0.72 + 0.68 * ctx.param_a;
    let shade_amt = 0.55 + 0.85 * ctx.param_b;
    let tooth_amt = 0.45 + 0.75 * ctx.param_c;
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let stroke_scale = max(ctx.px_scale * max(ctx.scale, 0.35), 0.35);
    let p_px = ctx.uv * ctx.res / stroke_scale;

    // Organic hand-drawn line boil UV displacement when motion > 0 (skipped cleanly when static).
    var boil_uv_off = vec2<f32>(0.0, 0.0);
    if (has_motion) {
        boil_uv_off = vec2<f32>(
            fx_snoise(p_px * 0.022 + boil_seed),
            fx_snoise(p_px * 0.022 + boil_seed + vec2<f32>(37.4, 19.2))
        ) * (2.6 * ctx.px_scale * ctx.motion) * inv_res;
    }
    let uv_s = clamp(ctx.uv + boil_uv_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    // Single 3x3 stencil (8 new taps static, 9 animated) computing both luma and chromatic edges.
    let st = vec2<f32>(1.45 * max(1.0, ctx.px_scale)) * inv_res;
    var c_mc = ctx.rgb;
    if (has_motion) {
        c_mc = fx_sample(uv_s);
    }
    let c_tl = fx_sample(uv_s + vec2<f32>(-st.x, -st.y));
    let c_tc = fx_sample(uv_s + vec2<f32>(0.0, -st.y));
    let c_tr = fx_sample(uv_s + vec2<f32>(st.x, -st.y));
    let c_ml = fx_sample(uv_s + vec2<f32>(-st.x, 0.0));
    let c_mr = fx_sample(uv_s + vec2<f32>(st.x, 0.0));
    let c_bl = fx_sample(uv_s + vec2<f32>(-st.x, st.y));
    let c_bc = fx_sample(uv_s + vec2<f32>(0.0, st.y));
    let c_br = fx_sample(uv_s + vec2<f32>(st.x, st.y));

    let tl = fx_luma(c_tl);
    let tc = fx_luma(c_tc);
    let tr = fx_luma(c_tr);
    let ml = fx_luma(c_ml);
    let mc = fx_luma(c_mc);
    let mr = fx_luma(c_mr);
    let bl = fx_luma(c_bl);
    let bc = fx_luma(c_bc);
    let br = fx_luma(c_br);

    let mean_luma = (tl + tr + bl + br + (tc + ml + mr + bc) * 2.0 + mc * 4.0) * 0.0625;
    let gx = (3.0 * (tr - tl + br - bl) + 10.0 * (mr - ml)) * 0.03125;
    let gy = (3.0 * (bl - tl + br - tr) + 10.0 * (bc - tc)) * 0.03125;
    let grad = vec2<f32>(gx, gy);
    let luma_edge = length(grad);
    let normal = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);
    let rms = clamp((abs(tl - br) + abs(tr - bl) + abs(ml - mr) + abs(tc - bc)) * 0.5, 0.0, 1.0);
    let coherence = clamp(luma_edge / max(rms * 0.65 + 0.0001, luma_edge), 0.0, 1.0) * fx_sstep(0.015, 0.09, luma_edge);

    let gx_rgb = c_mr - c_ml;
    let gy_rgb = c_bc - c_tc;
    let chroma_edge = sqrt(max(dot(gx_rgb, gx_rgb) + dot(gy_rgb, gy_rgb), 0.0)) * 0.52;

    // Adaptive exposure keeps silhouette contours bold on dark scenes without amplifying flat sky noise.
    let exposed = fx_adaptive_exposure(c_mc, mean_luma);
    let exp_luma = fx_luma(exposed);
    let dark_boost = mix(2.25, 1.0, fx_sstep(0.05, 0.44, mean_luma));

    // Analytic hand-drawn contour wobble along tangent (zero extra taps!).
    let wob_mod = 1.0 + fx_snoise(vec2<f32>(dot(p_px, tangent) * 0.055, dot(p_px, normal) * 0.045) + boil_seed * 0.6) * 0.22;
    let raw_edge = max(luma_edge * 1.85, chroma_edge * 0.92);
    let adapted_edge = raw_edge * dark_boost * line_weight * wob_mod;

    // Clean bright sketchbook paper via `fx_paper_substrate`.
    let paper_boil = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 4.13, boil_step * 2.71), has_motion);
    let paper_tooth = fx_vnoise2(p_px * 0.34 + paper_boil);
    var paper_col = fx_paper_substrate(ctx.uv, vec3<f32>(0.965, 0.948, 0.905), clamp(0.45 * tooth_amt, 0.0, 1.0));

    let vc = ctx.uv - vec2<f32>(0.5, 0.5);
    paper_col = paper_col * (1.0 - clamp(dot(vc, vc) * 0.14, 0.0, 0.09));

    // Bold expressive charcoal outlines (non-eroded pressure so lines read decisively!).
    let pressure = 0.86 + 0.14 * paper_tooth;
    let contour = clamp(fx_sstep(0.055, 0.185, adapted_edge) * pressure, 0.0, 1.0);

    // Directional graphite shading steered along local tangent.
    let artist_dir = vec2<f32>(0.819152, -0.573576);
    let steer_w = fx_sstep(0.03, 0.26, coherence);
    let stroke_dir = fx_norm_safe(mix(artist_dir, tangent, steer_w), artist_dir);
    let cross_dir = fx_norm_safe(stroke_dir * 0.56 + vec2<f32>(-stroke_dir.y, stroke_dir.x) * 0.83, vec2<f32>(0.56, 0.83));

    let drift = select(
        vec2<f32>(0.0, 0.0),
        stroke_dir * (phase * 10.5 * ctx.motion) + vec2<f32>(boil_step * 2.9, boil_step * 1.7),
        has_motion
    );
    let p_hatch = p_px + drift;

    // Clean bright highlights stay pure sketchbook paper; shadows receive expressive charcoal shading.
    let tone_luma = clamp(exp_luma * 0.78 + mean_luma * 0.22, 0.0, 1.0);
    let dark = clamp(1.0 - tone_luma, 0.0, 1.0);
    let highlight_guard = 1.0 - fx_sstep(0.70, 0.88, tone_luma);

    let dens_fac = clamp(ctx.density / 80.0, 0.65, 1.50);
    let s_light = sketch_stroke_layer(p_hatch, stroke_dir, 0.052 * dens_fac, 0.30 * dens_fac, vec2<f32>(1.7, 3.3));
    let s_mid = sketch_stroke_layer(p_hatch, stroke_dir, 0.072 * dens_fac, 0.46 * dens_fac, vec2<f32>(19.4, 7.1));
    let s_cross = sketch_stroke_layer(p_hatch, cross_dir, 0.068 * dens_fac, 0.44 * dens_fac, vec2<f32>(31.8, 14.2));

    let tier1 = fx_sstep(0.18, 0.56, dark) * fx_sstep(0.36, 0.78, s_light) * 0.36;
    let tier2 = fx_sstep(0.40, 0.78, dark) * fx_sstep(0.32, 0.74, s_mid) * 0.42;
    let tier3 = fx_sstep(0.62, 0.94, dark) * fx_sstep(0.34, 0.78, s_cross) * 0.38;

    let graphite_tooth = mix(1.0, 0.65 + 0.50 * paper_tooth, clamp(tooth_amt * 0.65, 0.0, 1.0));
    let shading = clamp((tier1 + tier2 + tier3) * shade_amt * graphite_tooth * highlight_guard, 0.0, 0.84);

    let ink_density = clamp(max(shading, contour * 0.96) + shading * contour * 0.10, 0.0, 0.97);

    // Rich deep charcoal-graphite core + delicate optional colored-pencil tint.
    let cinfo = fx_color_info(exposed);
    let charcoal_core = vec3<f32>(0.068, 0.065, 0.074);
    let graphite_soft = vec3<f32>(0.185, 0.180, 0.194);
    let base_graphite = mix(graphite_soft, charcoal_core, contour);

    let pencil_pigment = clamp(exposed * 0.55 + vec3<f32>(0.04, 0.036, 0.042), vec3<f32>(0.0), vec3<f32>(1.0));
    let stroke_col = mix(
        base_graphite,
        mix(base_graphite, pencil_pigment, 0.45),
        ctx.color_mix * fx_sstep(0.06, 0.35, cinfo.chroma) * (1.0 - contour * 0.55)
    );

    let wash_tint = mix(
        vec3<f32>(1.0),
        clamp(exposed * 0.48 + vec3<f32>(0.54, 0.53, 0.52), vec3<f32>(0.0), vec3<f32>(1.0)),
        0.18 * ctx.color_mix * fx_sstep(0.10, 0.45, cinfo.chroma) * highlight_guard
    );
    let tinted_paper = paper_col * wash_tint;

    return clamp(mix(tinted_paper, stroke_col, ink_density), vec3<f32>(0.0), vec3<f32>(1.0));
}
