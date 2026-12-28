// MIT - Rastra v2.4.0 FX Mode 44: `crosshatch`
// Razor-sharp 4-layer pen & ink crosshatching on clean archival cotton rag (`fx_paper_substrate`)
// with commensurate moire-free layer pitch (45/-45/0/90 deg), 1 px analytical nib AA,
// crisp silhouettes on both dark & bright scenes, and bit-exact static freeze (`9` mode taps).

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
    )) * 0.22 * wobble_amt;

    let sp = max(spacing, 3.0);
    let u = across / sp + wob + phase_shift;
    let line_id = floor(u);
    let dist = abs(fract(u) - 0.5) * 2.0;

    // Crisp nib pressure variation along each individual ink line.
    let stroke_var = fx_vnoise2(vec2<f32>(
        along * 0.022 * inv_s + seed * 7.3 + boil_seed * 0.95,
        line_id * 2.17 + seed * 2.9
    ));
    let nib = 0.82 + 0.36 * stroke_var;

    let line_jit = (fx_hash21(vec2<f32>(line_id + seed * 19.0, floor(along * 0.012 * inv_s) + seed)) - 0.5) * 0.05;
    let act = fx_sstep(threshold + line_jit, threshold + span + line_jit, darkness);

    let width = clamp(act * (0.23 + 0.24 * act) * stroke_weight * nib, 0.0, 0.68);
    // Razor-sharp 1 px analytical pen-edge coverage (zero blurry gray fringes).
    let cov = clamp(0.5 + (width - dist) * sp * 0.5, 0.0, 1.0);
    return cov * fx_sstep(0.02, 0.10, act);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // 9 total mode taps always (skips ctx.rgb auto-tap so chroma > 0 never exceeds 10 taps).
    let nb = fx_neighborhood(ctx.uv, ctx.res);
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

    // Balanced tonal range: keeps dark scenes structured (buildings vs night sky!) and bright skies crisp white paper.
    let exposed = fx_adaptive_exposure(nb.rgb, nb.mean_luma);
    let raw_l = clamp(nb.luma, 0.0, 1.0);
    let exp_l = clamp(fx_luma(exposed), 0.0, 1.0);
    let dark_lift = (1.0 - fx_sstep(0.04, 0.30, nb.mean_luma)) * 0.16;
    let tone = clamp(mix(raw_l, exp_l, 0.55) + dark_lift * raw_l + nb.local_contrast * 0.78, 0.0, 1.0);
    let darkness = clamp(1.0 - fx_sstep(0.02, 0.88, tone), 0.0, 1.0);

    // Clean bright archival cotton rag stock (zero muddy gray wash over bright skies!).
    let ivory_stock = vec3<f32>(0.972, 0.955, 0.915);
    let slate_stock = vec3<f32>(0.935, 0.945, 0.958);
    let stock_base = mix(slate_stock, ivory_stock, clamp(0.50 + 0.50 * ctx.color_mix, 0.0, 1.0));
    let paper = fx_paper_substrate(ctx.uv, stock_base, 0.36 + 0.34 * ctx.param_c);

    let hi_guard = 1.0 - fx_sstep(0.74, 0.90, raw_l);
    let wash_src = mix(exposed, nb.mean_rgb, 0.25);
    let wash_light = clamp(wash_src * 0.36 + vec3<f32>(0.64, 0.63, 0.60), vec3<f32>(0.0), vec3<f32>(1.0));
    let paper_wash = mix(paper, paper * wash_light, clamp(ctx.color_mix * 0.22 * hi_guard, 0.0, 0.24));

    // Commensurate moire-free layer spacing (45/-45 at 1.0, 0/90 at 1/sqrt(2) through exact lattice vertices).
    let base_spacing = clamp(
        (ctx.res.x * 0.54 * ctx.scale) / max(ctx.density, 20.0),
        5.5 * ctx.px_scale,
        15.0 * ctx.px_scale
    );
    let ortho_spacing = base_spacing * 0.70710678;
    let stroke_weight = 0.82 + 0.52 * ctx.param_a;
    let wobble_amt = 0.45 + 0.75 * ctx.param_c;

    let d45 = vec2<f32>(0.70710678, 0.70710678);
    let dm45 = vec2<f32>(-0.70710678, 0.70710678);
    let d0 = vec2<f32>(1.0, 0.0);
    let d90 = vec2<f32>(0.0, 1.0);

    let align_45 = abs(dot(nb.tangent, d45));
    let align_m45 = abs(dot(nb.tangent, dm45));
    let align_0 = abs(dot(nb.tangent, d0));
    let align_90 = abs(dot(nb.tangent, d90));
    let steer = nb.coherence * 0.10;

    let tan_bias_45 = dot(nb.tangent, vec2<f32>(-d45.y, d45.x)) * nb.coherence * 0.20;
    let tan_bias_m45 = dot(nb.tangent, vec2<f32>(-dm45.y, dm45.x)) * nb.coherence * 0.16;

    // Tight crisp line-birth spans (`0.12..0.14`) so every stroke reads as solid black pen ink.
    let h1 = fx_crosshatch_layer(
        px_sketch,
        d45,
        base_spacing,
        ctx.px_scale,
        0.15 - (align_45 - 0.5) * steer,
        0.14,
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
        base_spacing,
        ctx.px_scale,
        0.36 - (align_m45 - 0.5) * steer,
        0.14,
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
        ortho_spacing,
        ctx.px_scale,
        0.58 - (align_0 - 0.5) * steer,
        0.13,
        darkness,
        wobble_amt * 0.80,
        stroke_weight * 0.90,
        4.3,
        flow_shift * 0.40,
        boil_seed * 0.87
    );
    let h4 = fx_crosshatch_layer(
        px_sketch,
        d90,
        ortho_spacing,
        ctx.px_scale,
        0.76 - (align_90 - 0.5) * steer,
        0.12,
        darkness,
        wobble_amt * 0.75,
        stroke_weight * 0.86,
        6.1,
        -flow_shift * 0.34,
        boil_seed * 1.29
    );

    // Razor-sharp hand-inked silhouette contours (narrow edge window for decisive 1-2 px ink).
    let edge_nib = 0.88 + 0.24 * fx_vnoise2(px_sketch * (0.095 * inv_s) + vec2<f32>(boil_seed * 1.7, 3.7));
    let dark_edge_gain = mix(1.85, 1.0, fx_sstep(0.04, 0.32, nb.mean_luma));
    let contour = fx_sstep(0.048, 0.112, nb.edge * edge_nib * dark_edge_gain * (0.76 + 0.72 * ctx.param_b));

    let ink_trans = (1.0 - h1 * 0.92) * (1.0 - h2 * 0.90) * (1.0 - h3 * 0.86) * (1.0 - h4 * 0.82);
    let hatch_ink = clamp(1.0 - ink_trans, 0.0, 0.96);
    // Deepest shadows (pure black) close cleanly into rich archival ink without Swiss-cheese holes.
    let deep_solid = fx_sstep(0.90, 0.99, darkness) * 0.95;
    let total_ink = clamp(max(max(hatch_ink, deep_solid), contour * 0.98), 0.0, 0.99);

    // Subtle paper-rim relief along dark-on-dark object silhouettes so night skylines stay crisp!
    let dark_scene = 1.0 - fx_sstep(0.05, 0.24, nb.mean_luma);
    let rim_etch = fx_sstep(0.032, 0.095, nb.edge) * fx_sstep(0.008, 0.045, nb.local_contrast) * dark_scene;
    let final_ink = clamp(total_ink * (1.0 - rim_etch * 0.78), 0.0, 0.99);

    // Deep archival charcoal-indigo fountain ink.
    let base_ink = vec3<f32>(0.032, 0.036, 0.046);
    let tinted_ink = mix(
        base_ink,
        clamp(exposed * 0.26 + vec3<f32>(0.020, 0.022, 0.028), vec3<f32>(0.015), vec3<f32>(0.20)),
        ctx.color_mix * 0.40
    );

    return clamp(mix(paper_wash, tinted_ink, final_ink), vec3<f32>(0.0), vec3<f32>(1.0));
}
