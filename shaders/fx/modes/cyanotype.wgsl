// MIT - Rastra v2.3.0 FX Mode 45: `cyanotype`
// Deep velvety Prussian-indigo photochemical sun-print on cotton rag (`fx_paper_substrate`)
// with 5-tap cross acutance (`4` new taps), `fx_adaptive_exposure`, iron-salt grain,
// hake-brush sensitizer border, and bit-exact static freeze.

fn fx_cyanotype_ramp(t_in: f32, cotton_paper: vec3<f32>) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    // Authentic iron-gall Prussian indigo -> Royal Prussian -> Pale cerulean emulsion -> Cotton rag
    let c_indigo = vec3<f32>(0.018, 0.058, 0.210);
    let c_royal = vec3<f32>(0.072, 0.195, 0.500);
    let c_cerulean = vec3<f32>(0.340, 0.590, 0.810);

    if (t < 0.42) {
        return fx_mix_oklab(c_indigo, c_royal, t / 0.42);
    }
    if (t < 0.76) {
        return fx_mix_oklab(c_royal, c_cerulean, (t - 0.42) / 0.34);
    }
    return fx_mix_oklab(c_cerulean, cotton_paper, (t - 0.76) / 0.24);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = ctx.uv * ctx.res;
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // 5-tap cross stencil (reuse ctx.rgb + 4 cardinal taps = 4 new taps).
    let st = vec2<f32>(1.5 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let cl = fx_sample(ctx.uv - vec2<f32>(st.x, 0.0));
    let cr = fx_sample(ctx.uv + vec2<f32>(st.x, 0.0));
    let cu = fx_sample(ctx.uv - vec2<f32>(0.0, st.y));
    let cd = fx_sample(ctx.uv + vec2<f32>(0.0, st.y));

    let ll = fx_luma(cl);
    let lr = fx_luma(cr);
    let lu = fx_luma(cu);
    let ld = fx_luma(cd);
    let mean_luma = ctx.luma * 0.36 + (ll + lr + lu + ld) * 0.16;
    let local_contrast = clamp(ctx.luma - mean_luma, -1.0, 1.0);
    let edge = length(vec2<f32>(lr - ll, ld - lu)) * 0.75;

    // Adaptive exposure keeps deep Prussian shadows rich while lifting dark silhouettes cleanly.
    let exposed = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let uv_luma = clamp(
        fx_luma(exposed) * 0.78 + (exposed.b * 0.52 + exposed.g * 0.30 + exposed.r * 0.18) * 0.22,
        0.0,
        1.0
    );

    // Contact-print acutance + clean photochemical S-curve (zero washed-out milky floor!).
    let clarity_gain = 0.45 + 0.35 * ctx.param_a;
    let acutance = clamp(local_contrast * clarity_gain, -0.18, 0.22);
    let edge_crisp = edge * 0.12 * sign(local_contrast + 1e-4);
    var tonal = clamp(uv_luma + acutance + edge_crisp, 0.0, 1.0);
    let s_curve = fx_sstep(0.03, 0.96, tonal);
    tonal = clamp(mix(tonal, s_curve, 0.36 + 0.30 * ctx.param_a), 0.0, 1.0);

    // Cotton-rag substrate + velvety photochemical iron-salt tooth.
    let paper_base = mix(vec3<f32>(0.945, 0.945, 0.925), vec3<f32>(0.968, 0.948, 0.895), clamp(0.25 + 0.55 * ctx.param_c, 0.0, 1.0));
    let cotton_paper = fx_paper_substrate(ctx.uv, paper_base, 0.55);

    let tex_scale = clamp(0.85 + 0.45 * ctx.scale, 0.5, 2.2);
    let fiber_coarse = fx_fbm(p_aspect * (10.5 * tex_scale) + vec2<f32>(3.1, 7.4));
    let iron_salt = fx_ign(floor(px)) - 0.5;
    let paper_tooth = (fiber_coarse - 0.5) * 0.85 + iron_salt * 0.55;
    let paper_strength = 0.065 + 0.060 * ctx.param_b;

    // Hand-coated hake-brush sensitizer border pooling.
    let centered = (ctx.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let brush_streak = fx_fbm(vec2<f32>(ctx.uv.x * 4.5, ctx.uv.y * 22.0) + vec2<f32>(11.7, 2.3));
    let edge_box = max(abs(centered.x), abs(centered.y));
    let radial = length(centered * vec2<f32>(0.88, 0.96));
    let coat_dist = mix(radial, edge_box, 0.52) + (brush_streak - 0.5) * 0.16;
    let coat_pool = fx_sstep(0.64, 1.04, coat_dist);
    let brush_strength = 0.42 + 0.46 * ctx.param_b;

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var wash_exposure = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let flow_a = fx_fbm(p_aspect * 1.9 + vec2<f32>(phase * 0.34, -phase * 0.19));
        let flow_b = fx_fbm(
            p_aspect * 3.0 + vec2<f32>(-phase * 0.24 + flow_a * 0.85, phase * 0.28 - flow_a * 0.60)
        );
        let sun_wave = sin(ctx.uv.x * 3.8 + ctx.uv.y * 2.2 - phase * 0.95 + flow_a * 2.4);
        let bath_ripple = (flow_b - 0.5) * 1.50 + sun_wave * 0.58;
        let mid_hi_mask = 0.30 + 0.70 * fx_sstep(0.06, 0.72, tonal);
        wash_exposure = bath_ripple * (0.16 * ctx.motion) * mid_hi_mask * (1.0 + edge * 0.45);
    }

    let exposed_tonal = clamp(
        tonal + paper_tooth * paper_strength - coat_pool * (0.16 * brush_strength) + wash_exposure,
        0.0,
        1.0
    );

    var col = fx_cyanotype_ramp(exposed_tonal, cotton_paper);

    // Subtle analog iron-salt granularity & cotton deckle edge.
    col = col * (1.0 + iron_salt * (0.048 + 0.042 * ctx.param_b) + (fiber_coarse - 0.5) * 0.075);
    let deckle = fx_sstep(0.96, 1.06, coat_dist + (fiber_coarse - 0.5) * 0.06);
    col = fx_mix_oklab(col, cotton_paper * 0.94, deckle * 0.26 * brush_strength);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
