// MIT - Rastra v2.3.0 FX Mode 45: `cyanotype`
// Authentic 19th-century photochemical Prussian-blue cyanotype sun-print with
// adaptive shadow-lifting S-curve, 4-stop Oklab iron-gall-to-cotton-rag ramp,
// hand-coated brush-stroke vignetting, watercolor paper fiber texture, crisp
// contact-print edge clarity, and smooth developer-wash / sunlight exposure motion.

fn fx_cyanotype_ramp(t_in: f32, warmth: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    // Deep iron-gall Prussian indigo (#071C3C) -> Luminous cobalt (#1D5E9E)
    // -> Cerulean (#68AED8) -> Warm sun-exposed cotton rag paper (#F4F2E8)
    let c_indigo = vec3<f32>(0.027451, 0.109804, 0.235294);
    let c_cobalt = vec3<f32>(0.113725, 0.368627, 0.619608);
    let c_cerulean = vec3<f32>(0.407843, 0.682353, 0.847059);
    let c_paper_base = vec3<f32>(0.956863, 0.949020, 0.909804);
    let c_paper_warm = vec3<f32>(0.976471, 0.956863, 0.894118);
    let c_paper = mix(c_paper_base, c_paper_warm, clamp(warmth, 0.0, 1.0));

    if (t < 0.36) {
        return fx_mix_oklab(c_indigo, c_cobalt, t / 0.36);
    }
    if (t < 0.70) {
        return fx_mix_oklab(c_cobalt, c_cerulean, (t - 0.36) / 0.34);
    }
    return fx_mix_oklab(c_cerulean, c_paper, (t - 0.70) / 0.30);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // Photochemical UV/blue-weighted luminance blended with perceptual luma so
    // warm hues still separate cleanly while skies and highlights read authentically.
    let uv_luma = clamp(
        nb.luma * 0.80 + (ctx.rgb.b * 0.50 + ctx.rgb.g * 0.32 + ctx.rgb.r * 0.18) * 0.20,
        0.0,
        1.0
    );

    // Adaptive shadow lift: compress deep blacks upward so dark scenes, silhouettes,
    // and subtle gradients never crush to solid black.
    let shadow_boost = 1.0 - fx_sstep(0.04, 0.48, nb.mean_luma);
    let lift_gamma = mix(0.84, 0.64, shadow_boost);
    let lifted = fx_pow_safe(uv_luma, lift_gamma);
    let toe = 0.045 + 0.055 * shadow_boost;
    var tonal = clamp(toe + lifted * (1.0 - toe), 0.0, 1.0);

    // Crisp local contact-print edge clarity & micro-contrast from 9-tap neighborhood.
    let clarity_gain = 0.42 + 0.38 * ctx.param_a;
    let acutance = clamp(nb.local_contrast * clarity_gain, -0.16, 0.20);
    let edge_crisp = nb.edge * (0.14 + 0.16 * nb.coherence) * sign(nb.local_contrast + 1e-4);
    tonal = clamp(tonal + acutance + edge_crisp, 0.02, 1.0);

    // Photographic cyanotype S-curve (controlled by param_a) keeping shadow toe open.
    let s_curve = fx_sstep(0.02, 0.98, tonal);
    let curve_amt = 0.32 + 0.32 * ctx.param_a;
    tonal = clamp(mix(tonal, s_curve, curve_amt), 0.02, 1.0);

    // Fine cold-press watercolor cotton rag paper fiber texture (2-scale fBM).
    let tex_scale = clamp(0.85 + 0.45 * ctx.scale, 0.5, 2.2);
    let fiber_coarse = fx_fbm(p_aspect * (11.5 * tex_scale) + vec2<f32>(3.1, 7.4));
    let fiber_fine = fx_fbm(vec2<f32>(p_aspect.x * 38.0, p_aspect.y * 54.0) * tex_scale + vec2<f32>(19.3, 5.7));
    let paper_tooth = (fiber_coarse - 0.5) * 0.55 + (fiber_fine - 0.5) * 0.45;
    let paper_strength = 0.055 + 0.055 * ctx.param_b;

    // Hand-coated hake-brush sensitizer vignetting along outer edges.
    let centered = (ctx.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let brush_streak = fx_fbm(vec2<f32>(ctx.uv.x * 4.5, ctx.uv.y * 22.0) + vec2<f32>(11.7, 2.3));
    let edge_box = max(abs(centered.x), abs(centered.y));
    let radial = length(centered * vec2<f32>(0.88, 0.96));
    let coat_dist = mix(radial, edge_box, 0.52) + (brush_streak - 0.5) * 0.16;
    let coat_pool = fx_sstep(0.62, 1.04, coat_dist);
    let brush_strength = 0.45 + 0.45 * ctx.param_b;

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    // When active, a gentle photochemical developer wash and sunlight exposure wave
    // drifts smoothly across highlights and midtones.
    var wash_exposure = 0.0;
    var wash_warmth = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let flow_a = fx_fbm(p_aspect * 1.9 + vec2<f32>(phase * 0.34, -phase * 0.19));
        let flow_b = fx_fbm(
            p_aspect * 3.1
            + vec2<f32>(-phase * 0.24 + flow_a * 0.85, phase * 0.28 - flow_a * 0.60)
        );
        let sun_wave = sin(ctx.uv.x * 3.8 + ctx.uv.y * 2.2 - phase * 0.95 + flow_a * 2.4);
        let bath_ripple = (flow_b - 0.5) * 1.45 + sun_wave * 0.55;

        // Emphasize midtones and highlights while keeping deep shadows grounded.
        let mid_hi_mask = 0.32 + 0.68 * fx_sstep(0.08, 0.72, tonal);
        let edge_flow = 1.0 + nb.edge * 0.45;
        wash_exposure = bath_ripple * (0.145 * ctx.motion) * mid_hi_mask * edge_flow;
        wash_warmth = clamp((sun_wave * 0.5 + 0.5) * ctx.motion * mid_hi_mask, 0.0, 1.0);
    }

    // Combine tonal exposure, paper tooth pooling, and brush-coated edge darkening.
    let paper_mod = paper_tooth * paper_strength * (0.45 + 0.55 * tonal);
    let pool_darken = coat_pool * (0.16 * brush_strength);
    let exposed_tonal = clamp(tonal + paper_mod - pool_darken + wash_exposure, 0.015, 1.0);

    // Map through 4-stop perceptual Oklab Prussian-blue cyanotype ramp.
    let paper_warmth = clamp(0.25 + 0.45 * ctx.param_c + wash_warmth * 0.35, 0.0, 1.0);
    var col = fx_cyanotype_ramp(exposed_tonal, paper_warmth);

    // Subtle cotton-rag fiber relief on highlights & midtones.
    let rag_tint = vec3<f32>(0.96, 0.95, 0.91);
    let fiber_hi = fx_sstep(0.45, 0.96, exposed_tonal);
    col = mix(col, col * (1.0 + paper_tooth * 0.11), 0.75);
    col = mix(col, rag_tint, clamp(max(paper_tooth, 0.0) * 0.14 * fiber_hi, 0.0, 0.12));

    // Subtle photochemical border deckle where brush coating thins at extreme edges.
    let deckle = fx_sstep(0.96, 1.06, coat_dist + (fiber_coarse - 0.5) * 0.06);
    col = fx_mix_oklab(col, rag_tint * 0.92, deckle * 0.28 * brush_strength);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
