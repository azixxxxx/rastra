// MIT - Rastra v2.3.0 FX Mode 44: `crosshatch`
// Crisp graphic 4-layer pen & ink crosshatching on archival stock (`fx_paper_substrate`)
// with `fx_adaptive_exposure` tonal range, output-pixel AA hatching, bold silhouettes,
// and bit-exact static freeze (`9` mode taps).

fn fx_crosshatch_layer(
    px: vec2<f32>,
    dir: vec2<f32>,
    spacing: f32,
    px_scale: f32,
    threshold: f32,
    span: f32,
    darkness: f32,
    wobble_amt: f32,
    stroke_weight: f32,
    seed: f32,
    phase_shift: f32,
    boil_seed: f32,
) -> f32 {
    let perp = vec2<f32>(-dir.y, dir.x);
    let along = dot(px, dir);
    let across = dot(px, perp);
    let inv_s = 1.0 / max(px_scale, 0.5);

    // Subtle organic pen wobble perpendicular to the stroke.
    let wob = fx_snoise(vec2<f32>(
        along * 0.015 * inv_s + seed * 3.1 + boil_seed * 0.48,
        across * 0.009 * inv_s + seed * 5.7 + boil_seed * 0.31
    )) * 0.28 * wobble_amt;

    let u = across / max(spacing, 3.0) + wob + phase_shift;
    let line_id = floor(u);
    let dist = abs(fract(u) - 0.5) * 2.0;

    // Crisp nib pressure variation along each individual ink line.
    let stroke_var = fx_vnoise2(vec2<f32>(
        along * 0.022 * inv_s + seed * 7.3 + boil_seed * 0.95,
        line_id * 2.17 + seed * 2.9
    ));
    let nib = 0.78 + 0.42 * stroke_var;

    let line_jit = (fx_hash21(vec2<f32>(line_id + seed * 19.0, floor(along * 0.012 * inv_s) + seed)) - 0.5) * 0.07;
    let act = fx_sstep(threshold + line_jit, threshold + span + line_jit, darkness);

    let width = clamp(act * (0.24 + 0.20 * act) * stroke_weight * nib, 0.0, 0.62);
    let aa = clamp(0.92 / max(spacing, 3.0), 0.04, 0.14);
    let cov = 1.0 - fx_sstep(width - aa, width + aa, dist);
    return cov * fx_sstep(0.015, 0.14, act);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    var nb_center = ctx.rgb;
    if (ctx.chroma > 0.0001) {
        nb_center = fx_sample(ctx.uv);
    }
    let nb = fx_neighborhood_c(ctx.uv, ctx.res, nb_center);
    let px = ctx.uv * ctx.res;
    let inv_s = 1.0 / max(ctx.px_scale, 0.5);

    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(m, ctx.speed);
    let boil_step = fx_step_wrap(floor(phase * 6.0));
    let boil_seed = select(0.0, (boil_step * 1.37 + phase * 0.40) * m, has_motion);
    let flow_shift = select(0.0, phase * 0.55 * m, has_motion);

    var drift_wave = 0.0;
    if (has_motion) {
        drift_wave = sin(phase * 1.5 + fx_vnoise2(px * (0.008 * inv_s)) * FX_TAU) * 1.8 * ctx.px_scale * m;
    }
    let px_sketch = px + nb.tangent * drift_wave;

    // Adaptive exposure + local contrast for crisp graphic planes on dark & bright scenes.
    let exposed = fx_adaptive_exposure(ctx.rgb, nb.mean_luma);
    let tone = clamp(fx_luma(exposed) + nb.local_contrast * 0.42, 0.0, 1.0);
    let darkness = clamp(1.0 - fx_sstep(0.04, 0.92, tone), 0.0, 1.0);

    // Crisp archival paper stock via `fx_paper_substrate` (cap muddy wash bleed to 0.36).
    let ivory_stock = vec3<f32>(0.955, 0.935, 0.885);
    let slate_stock = vec3<f32>(0.905, 0.922, 0.942);
    let stock_base = mix(slate_stock, ivory_stock, clamp(0.45 + 0.55 * ctx.color_mix, 0.0, 1.0));
    let paper = fx_paper_substrate(ctx.uv, stock_base, 0.45 + 0.40 * ctx.param_c);

    let wash_src = mix(exposed, nb.mean_rgb, 0.30);
    let wash_light = clamp(wash_src * 0.48 + vec3<f32>(0.54, 0.53, 0.50), vec3<f32>(0.0), vec3<f32>(1.0));
    let paper_wash = mix(paper, paper * wash_light, clamp(ctx.color_mix * 0.36, 0.0, 0.38));

    // Legible wider hatch spacing with crisp output-pixel AA.
    let base_spacing = clamp(
        (ctx.res.x * 0.56 * ctx.scale) / max(ctx.density, 20.0),
        5.5 * ctx.px_scale,
        16.0 * ctx.px_scale
    );
    let stroke_weight = 0.78 + 0.56 * ctx.param_a;
    let wobble_amt = 0.55 + 0.85 * ctx.param_c;

    let d45 = vec2<f32>(0.70710678, 0.70710678);
    let dm45 = vec2<f32>(-0.70710678, 0.70710678);
    let d0 = vec2<f32>(1.0, 0.0);
    let d90 = vec2<f32>(0.0, 1.0);

    let align_45 = abs(dot(nb.tangent, d45));
    let align_m45 = abs(dot(nb.tangent, dm45));
    let align_0 = abs(dot(nb.tangent, d0));
    let align_90 = abs(dot(nb.tangent, d90));
    let steer = nb.coherence * 0.11;

    let tan_bias_45 = dot(nb.tangent, vec2<f32>(-d45.y, d45.x)) * nb.coherence * 0.22;
    let tan_bias_m45 = dot(nb.tangent, vec2<f32>(-dm45.y, dm45.x)) * nb.coherence * 0.18;

    let h1 = fx_crosshatch_layer(
        px_sketch,
        d45,
        base_spacing,
        ctx.px_scale,
        0.16 - (align_45 - 0.5) * steer,
        0.30,
        darkness,
        wobble_amt,
        stroke_weight,
        1.1,
        flow_shift * 0.65 + tan_bias_45,
        boil_seed
    );
    let h2 = fx_crosshatch_layer(
        px_sketch,
        dm45,
        base_spacing * 0.94,
        ctx.px_scale,
        0.36 - (align_m45 - 0.5) * steer,
        0.28,
        darkness,
        wobble_amt,
        stroke_weight * 0.96,
        2.7,
        -flow_shift * 0.52 + tan_bias_m45,
        boil_seed * 1.13
    );
    let h3 = fx_crosshatch_layer(
        px_sketch,
        d0,
        base_spacing * 0.86,
        ctx.px_scale,
        0.55 - (align_0 - 0.5) * steer,
        0.26,
        darkness,
        wobble_amt * 0.85,
        stroke_weight * 0.92,
        4.3,
        flow_shift * 0.40,
        boil_seed * 0.87
    );
    let h4 = fx_crosshatch_layer(
        px_sketch,
        d90,
        base_spacing * 0.80,
        ctx.px_scale,
        0.72 - (align_90 - 0.5) * steer,
        0.22,
        darkness,
        wobble_amt * 0.80,
        stroke_weight * 0.88,
        6.1,
        -flow_shift * 0.34,
        boil_seed * 1.29
    );

    // Bold hand-inked silhouette contours.
    let edge_nib = 0.86 + 0.28 * fx_vnoise2(px_sketch * (0.095 * inv_s) + vec2<f32>(boil_seed * 1.7, 3.7));
    let contour = fx_sstep(0.042, 0.165, nb.edge * edge_nib * (0.72 + 0.80 * ctx.param_b));

    let ink_trans = (1.0 - h1 * 0.82) * (1.0 - h2 * 0.78) * (1.0 - h3 * 0.72) * (1.0 - h4 * 0.68);
    let hatch_ink = clamp(1.0 - ink_trans, 0.0, 0.95);
    let total_ink = clamp(max(hatch_ink, contour * 0.96) + hatch_ink * contour * 0.08, 0.0, 0.97);

    // Deep archival charcoal-indigo fountain ink.
    let base_ink = vec3<f32>(0.048, 0.052, 0.064);
    let tinted_ink = mix(
        base_ink,
        clamp(exposed * 0.30 + vec3<f32>(0.028, 0.028, 0.036), vec3<f32>(0.02), vec3<f32>(0.22)),
        ctx.color_mix * 0.45
    );

    return clamp(mix(paper_wash, tinted_ink, total_ink), vec3<f32>(0.0), vec3<f32>(1.0));
}
