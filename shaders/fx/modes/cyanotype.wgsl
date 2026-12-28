// MIT - Rastra v2.4.0 FX Mode 45: `cyanotype`
// Deep velvety Prussian-indigo photochemical sun-print on bright cotton rag (`fx_paper_substrate`)
// with crisp 5-tap contact-print acutance (`4` new taps), full-white sunlit highlights,
// fine iron-salt grain (zero blurry cloud fog!), and bit-exact static freeze.

fn fx_cyanotype_ramp(t_in: f32, cotton_paper: vec3<f32>) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    // Authentic iron-gall Prussian indigo -> Deep Prussian -> Crisp Cerulean -> Pure Cotton Rag
    let c_indigo = vec3<f32>(0.012, 0.044, 0.175);
    let c_royal = vec3<f32>(0.058, 0.185, 0.495);
    let c_cerulean = vec3<f32>(0.365, 0.625, 0.840);

    if (t < 0.38) {
        return fx_mix_oklab(c_indigo, c_royal, t / 0.38);
    }
    if (t < 0.70) {
        return fx_mix_oklab(c_royal, c_cerulean, (t - 0.38) / 0.32);
    }
    return fx_mix_oklab(c_cerulean, cotton_paper, (t - 0.70) / 0.30);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = ctx.uv * ctx.res;
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // Crisp 5-tap cross stencil (reuse ctx.rgb + 4 cardinal taps = 4 new taps).
    let st = vec2<f32>(1.15 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0, 1.0));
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

    // Highlight-preserving exposure: lifts deep darks gently while letting sunlit whites hit 1.0!
    let exp_raw = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let dark_w = 1.0 - fx_sstep(0.18, 0.62, mean_luma);
    let exposed = mix(ctx.rgb, exp_raw, 0.55 * dark_w);
    let uv_luma = clamp(
        fx_luma(exposed) * 0.78 + (exposed.b * 0.44 + exposed.g * 0.34 + exposed.r * 0.22) * 0.22,
        0.0,
        1.0
    );

    // Crisp contact-print acutance + punchy photochemical S-curve reaching pure cotton white!
    let clarity_gain = 0.62 + 0.38 * ctx.param_a;
    let acutance = clamp(local_contrast * clarity_gain, -0.24, 0.26);
    let edge_sign = select(-1.0, 1.0, local_contrast >= 0.0);
    let edge_crisp = edge * 0.15 * edge_sign;
    var tonal = clamp(uv_luma + acutance + edge_crisp, 0.0, 1.0);
    let s_curve = fx_sstep(0.04, 0.90, tonal);
    tonal = clamp(mix(tonal, s_curve, 0.58 + 0.28 * ctx.param_a), 0.0, 1.0);

    // Clean bright cotton-rag substrate + fine archival iron-salt tooth (zero blurry cloud fog!).
    let paper_base = mix(
        vec3<f32>(0.965, 0.965, 0.945),
        vec3<f32>(0.980, 0.962, 0.918),
        clamp(0.25 + 0.55 * ctx.param_c, 0.0, 1.0)
    );
    let cotton_paper = fx_paper_substrate(ctx.uv, paper_base, 0.42);

    let grain_px = floor(px / max(ctx.px_scale, 1.0));
    let tex_scale = clamp(1.0 + 0.45 * ctx.scale, 0.6, 2.2);
    let p_rot = vec2<f32>(p_aspect.x * 0.80 - p_aspect.y * 0.60, p_aspect.x * 0.60 + p_aspect.y * 0.80);
    let fiber_fine = fx_vnoise2(p_aspect * (96.0 * tex_scale) + vec2<f32>(3.1, 7.4)) * 0.55
        + fx_vnoise2(p_rot * (175.0 * tex_scale) + vec2<f32>(19.3, 11.7)) * 0.45;
    let iron_salt = fx_ign(grain_px) - 0.5;
    let tooth_env = fx_sstep(0.04, 0.20, tonal) * (1.0 - fx_sstep(0.80, 0.96, tonal));
    let paper_tooth = ((fiber_fine - 0.5) * 0.34 + iron_salt * 0.32) * tooth_env;
    let paper_strength = 0.055 + 0.045 * ctx.param_b;

    // Restrained hand-coated hake-brush sensitizer border strictly along outer frame edge.
    let centered = (ctx.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let brush_streak = fx_vnoise2(vec2<f32>(ctx.uv.x * 6.0, ctx.uv.y * 28.0) + vec2<f32>(11.7, 2.3));
    let edge_box = max(abs(centered.x), abs(centered.y));
    let radial = length(centered * vec2<f32>(0.88, 0.96));
    let coat_dist = mix(radial, edge_box, 0.58) + (brush_streak - 0.5) * 0.09;
    let coat_pool = fx_sstep(0.78, 1.04, coat_dist);
    let brush_strength = 0.36 + 0.44 * ctx.param_b;

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var wash_exposure = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let flow_a = fx_fbm(p_aspect * 1.9 + vec2<f32>(phase * 0.34, -phase * 0.19));
        let flow_b = fx_fbm(
            p_aspect * 3.0 + vec2<f32>(-phase * 0.24 + flow_a * 0.85, phase * 0.28 - flow_a * 0.60)
        );
        let sun_wave = sin(ctx.uv.x * 3.8 + ctx.uv.y * 2.2 - phase * 0.95 + flow_a * 2.4);
        let bath_ripple = (flow_b - 0.5) * 1.45 + sun_wave * 0.55;
        let mid_hi_mask = 0.30 + 0.70 * fx_sstep(0.06, 0.72, tonal);
        wash_exposure = bath_ripple * (0.16 * ctx.motion) * mid_hi_mask * (1.0 + edge * 0.45);
    }

    let exposed_tonal = clamp(
        tonal + paper_tooth * paper_strength - coat_pool * (0.11 * brush_strength) * (1.0 - fx_sstep(0.86, 0.98, tonal)) + wash_exposure,
        0.0,
        1.0
    );

    var col = fx_cyanotype_ramp(exposed_tonal, cotton_paper);

    // Subtle crisp analog iron-salt granularity (gated cleanly out of pure highlights) & cotton deckle edge.
    col = col * (1.0 + (iron_salt * (0.032 + 0.028 * ctx.param_b) + (fiber_fine - 0.5) * 0.032) * (0.25 + 0.75 * tooth_env));
    let deckle = fx_sstep(0.96, 1.05, coat_dist + (fiber_fine - 0.5) * 0.04);
    col = fx_mix_oklab(col, cotton_paper * 0.96, deckle * 0.28 * brush_strength);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
