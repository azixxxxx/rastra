// MIT - Rastra v2.3.0 FX Mode 44: `crosshatch`
// Museum-grade 4-layer pen & ink crosshatching on archival cream paper with
// Sobel-tangent stroke steering, crisp ink silhouette contours, watercolor wash,
// and smart hand-drawn stroke boil + tangent-flow motion.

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

    // Organic hand-drawn pen wobble perpendicular to the stroke.
    let wob = fx_snoise(vec2<f32>(
        along * 0.015 * inv_s + seed * 3.1 + boil_seed * 0.48,
        across * 0.009 * inv_s + seed * 5.7 + boil_seed * 0.31
    )) * 0.36 * wobble_amt;

    let u = across / max(spacing, 2.5) + wob + phase_shift;
    let line_id = floor(u);
    let dist = abs(fract(u) - 0.5) * 2.0;

    // Nib pressure and natural pen-stroke break along each individual line.
    let stroke_var = fx_vnoise2(vec2<f32>(
        along * 0.024 * inv_s + seed * 7.3 + boil_seed * 0.95,
        line_id * 2.17 + seed * 2.9
    ));
    let nib = 0.72 + 0.48 * stroke_var;

    // Subtle per-line activation jitter so hatch boundaries feather organically.
    let line_jit = (fx_hash21(vec2<f32>(line_id + seed * 19.0, floor(along * 0.012 * inv_s) + seed)) - 0.5) * 0.09;
    let act = fx_sstep(threshold + line_jit, threshold + span + line_jit, darkness);

    let width = clamp(act * (0.20 + 0.17 * act) * stroke_weight * nib, 0.0, 0.58);
    let aa = clamp(1.30 / max(spacing, 3.0), 0.06, 0.28);
    let cov = 1.0 - fx_sstep(width - aa, width + aa, dist);
    return cov * fx_sstep(0.015, 0.16, act);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res;
    let inv_s = 1.0 / max(ctx.px_scale, 0.5);

    // Motion phase: strictly 0.0 when ctx.motion == 0.0 for bit-exact static output.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let boil_step = floor(phase * 6.0);
    let boil_seed = select(0.0, (boil_step * 1.37 + phase * 0.40) * m, has_motion);
    let flow_shift = select(0.0, phase * 0.48 * m, has_motion);

    // Smooth tangent-curve sketch drift (uses low-frequency noise phase, zero |px|*dtheta pinching).
    let drift_wave = select(
        0.0,
        sin(phase * 1.5 + fx_vnoise2(px * (0.008 * inv_s)) * FX_TAU) * 1.8 * ctx.px_scale * m,
        has_motion
    );
    let px_sketch = px + nb.tangent * drift_wave;

    // Adaptive luminance lift keeps dark scenes richly readable instead of turning solid black.
    let luma_lift = fx_pow_safe(clamp(ctx.luma, 0.0, 1.0), 0.78);
    let tone = clamp(luma_lift + nb.local_contrast * 0.34, 0.0, 1.0);
    let darkness = 1.0 - tone;

    // Archival cold-press cream paper with subtle fiber grain.
    let paper_fine = fx_vnoise2(px * (0.36 * inv_s) + vec2<f32>(11.3, 27.1));
    let paper_fib = fx_vnoise2(vec2<f32>(px.x * 0.075, px.y * 0.22) * inv_s + vec2<f32>(43.7, 19.2));
    let paper_grain = (paper_fine * 0.65 + paper_fib * 0.35 - 0.5) * (0.072 * (0.55 + 0.90 * ctx.param_c));
    let cream = clamp(vec3<f32>(0.948, 0.924, 0.874) + vec3<f32>(paper_grain), vec3<f32>(0.0), vec3<f32>(1.0));

    // Subtle watercolor / photo color wash on archival paper.
    let wash_src = mix(ctx.rgb, nb.mean_rgb, 0.35);
    let wash_lift = clamp(wash_src * 0.75 + vec3<f32>(0.24, 0.225, 0.20), vec3<f32>(0.0), vec3<f32>(1.0));
    let paper_wash = mix(
        cream,
        clamp(cream * mix(vec3<f32>(1.0), wash_lift * 1.10, 0.85), vec3<f32>(0.0), vec3<f32>(1.0)),
        clamp(ctx.color_mix * 0.88, 0.0, 0.92)
    );

    // Resolution-aware hatch spacing and pen parameters.
    let base_spacing = clamp(
        (ctx.res.x * 0.44 * ctx.scale) / max(ctx.density, 24.0),
        4.2 * ctx.px_scale,
        14.0 * ctx.px_scale
    );
    let stroke_weight = 0.72 + 0.62 * ctx.param_a;
    let wobble_amt = 0.60 + 0.90 * ctx.param_c;

    // Canonical 4 crosshatch directions (45 deg, -45 deg, 0 deg, 90 deg)
    // with pinch-free Sobel-tangent alignment bias on the primary and secondary layers.
    let d45 = vec2<f32>(0.70710678, 0.70710678);
    let dm45 = vec2<f32>(-0.70710678, 0.70710678);
    let d0 = vec2<f32>(1.0, 0.0);
    let d90 = vec2<f32>(0.0, 1.0);

    let align_45 = abs(dot(nb.tangent, d45));
    let align_m45 = abs(dot(nb.tangent, dm45));
    let align_0 = abs(dot(nb.tangent, d0));
    let align_90 = abs(dot(nb.tangent, d90));
    let steer = nb.coherence * 0.11;

    // Subtle local tangent curve offset (bounded so frequency never pinches).
    let tan_bias_45 = dot(nb.tangent, vec2<f32>(-d45.y, d45.x)) * nb.coherence * 0.22;
    let tan_bias_m45 = dot(nb.tangent, vec2<f32>(-dm45.y, dm45.x)) * nb.coherence * 0.18;

    let h1 = fx_crosshatch_layer(
        px_sketch,
        d45,
        base_spacing,
        ctx.px_scale,
        0.15 - (align_45 - 0.5) * steer,
        0.34,
        darkness,
        wobble_amt,
        stroke_weight,
        1.1,
        flow_shift * 0.62 + tan_bias_45,
        boil_seed
    );
    let h2 = fx_crosshatch_layer(
        px_sketch,
        dm45,
        base_spacing * 0.94,
        ctx.px_scale,
        0.34 - (align_m45 - 0.5) * steer,
        0.32,
        darkness,
        wobble_amt,
        stroke_weight * 0.95,
        2.7,
        -flow_shift * 0.50 + tan_bias_m45,
        boil_seed * 1.13
    );
    let h3 = fx_crosshatch_layer(
        px_sketch,
        d0,
        base_spacing * 0.86,
        ctx.px_scale,
        0.54 - (align_0 - 0.5) * steer,
        0.28,
        darkness,
        wobble_amt * 0.85,
        stroke_weight * 0.90,
        4.3,
        flow_shift * 0.38,
        boil_seed * 0.87
    );
    let h4 = fx_crosshatch_layer(
        px_sketch,
        d90,
        base_spacing * 0.79,
        ctx.px_scale,
        0.72 - (align_90 - 0.5) * steer,
        0.24,
        darkness,
        wobble_amt * 0.80,
        stroke_weight * 0.84,
        6.1,
        -flow_shift * 0.31,
        boil_seed * 1.29
    );

    // Crisp hand-inked silhouette contours from Scharr/Sobel edge magnitude.
    let edge_nib = 0.84 + 0.32 * fx_vnoise2(px_sketch * (0.095 * inv_s) + vec2<f32>(boil_seed * 1.7, 3.7));
    let contour = fx_sstep(0.042, 0.175, nb.edge * edge_nib * (0.65 + 0.85 * ctx.param_b));

    // Multiplicative fountain-pen ink accumulation over paper wash.
    let ink_trans = (1.0 - h1 * 0.72) * (1.0 - h2 * 0.68) * (1.0 - h3 * 0.60) * (1.0 - h4 * 0.54);
    let hatch_ink = clamp(1.0 - ink_trans, 0.0, 0.90);
    let total_ink = clamp(max(hatch_ink, contour * 0.94) + hatch_ink * contour * 0.10, 0.0, 0.96);

    // Archival sepia-charcoal India ink, subtly tinted by scene color.
    let base_ink = vec3<f32>(0.082, 0.074, 0.070);
    let tinted_ink = mix(
        base_ink,
        clamp(ctx.rgb * 0.35 + vec3<f32>(0.042, 0.036, 0.035), vec3<f32>(0.02), vec3<f32>(0.25)),
        ctx.color_mix * 0.55
    );

    return clamp(mix(paper_wash, tinted_ink, total_ink), vec3<f32>(0.0), vec3<f32>(1.0));
}
