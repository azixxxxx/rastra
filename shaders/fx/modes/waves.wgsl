// MIT - Rastra v2.3.0 FX Mode 83: `waves` (Harmonic Wave Interference & Water-Glass Refraction)

fn waves_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    let m = abs(uv - 2.0 * floor((uv + vec2<f32>(1.0, 1.0)) * 0.5));
    return clamp(m, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);

    // 100% bit-exact static when ctx.motion == 0.0; continuous propagation when ctx.motion > 0.0.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let motion_amp = select(1.0, 0.88 + 0.24 * ctx.motion, ctx.motion > 0.0001);

    let freq = (8.5 + 11.0 * ctx.param_b) * clamp(1.0 / max(ctx.scale, 0.25), 0.45, 2.4);
    let amp = (0.013 + 0.026 * ctx.param_a) * motion_amp;
    let sheen_gain = 0.50 + 0.90 * ctx.param_c;

    // Organic fBM phase modulation so waves bend fluidly instead of forming rigid stripes.
    let fbm_drift = vec2<f32>(phase * 0.16, -phase * 0.11);
    let warp1 = (fx_fbm(p * 2.2 + fbm_drift) - 0.5) * 2.10;
    let warp2 = (fx_fbm(p * 3.0 - fbm_drift * 0.8 + vec2<f32>(7.3, 4.1)) - 0.5) * 1.75;
    let warp3 = (fx_fbm(p * 4.0 + vec2<f32>(fbm_drift.y, fbm_drift.x) + vec2<f32>(13.7, 9.2)) - 0.5) * 1.30;

    // 3 angled travelling harmonic wave trains with trochoidal crest sharpening.
    let d1 = vec2<f32>(0.9135, 0.4067);
    let d2 = vec2<f32>(-0.7880, 0.6157);
    let d3 = vec2<f32>(0.3090, -0.9511);

    let k1 = freq * 1.00;
    let k2 = freq * 1.44;
    let k3 = freq * 2.22;

    let th1 = dot(p, d1) * k1 + warp1 - phase * 2.40;
    let th2 = dot(p, d2) * k2 + warp2 - phase * 1.90;
    let th3 = dot(p, d3) * k3 + warp3 - phase * 3.05;

    let h1 = sin(th1) + 0.22 * sin(2.0 * th1);
    let h2 = sin(th2) + 0.20 * sin(2.0 * th2);
    let h3 = sin(th3) + 0.16 * sin(2.0 * th3);

    let dh1 = cos(th1) + 0.44 * cos(2.0 * th1);
    let dh2 = cos(th2) + 0.40 * cos(2.0 * th2);
    let dh3 = cos(th3) + 0.32 * cos(2.0 * th3);

    let height = 0.50 * h1 + 0.33 * h2 + 0.17 * h3;
    let grad = (0.50 * dh1 * d1) + (0.33 * 1.44 * dh2 * d2) + (0.17 * 2.22 * dh3 * d3);
    let slope = length(grad);

    // Smooth UV refraction with mirrored frame-edge preservation.
    let disp = vec2<f32>(grad.x / max(aspect, 0.5), grad.y) * amp;
    let ref_uv = waves_mirror_uv(ctx.uv + disp);

    // Subtle chromatic dispersion concentrated on steep wave crests.
    let crest = fx_sstep(-0.05, 0.95, height);
    let trough = fx_sstep(-0.95, 0.05, -height);
    let steep = fx_sstep(0.18, 1.35, slope);
    let disp_dir = fx_norm_safe(disp, vec2<f32>(0.7071, 0.7071));
    let chroma_off = (0.0024 + 0.0044 * ctx.param_c + 0.0085 * ctx.chroma) * (0.35 + 0.95 * steep * (0.45 + 0.55 * crest));

    let uv_r = waves_mirror_uv(ref_uv + disp_dir * chroma_off);
    let uv_b = waves_mirror_uv(ref_uv - disp_dir * chroma_off);
    let col_g = fx_sample(ref_uv);
    let refracted = vec3<f32>(fx_sample(uv_r).r, col_g.g, fx_sample(uv_b).b);

    // Analytical 3D water-glass surface normal & Schlick Fresnel.
    let n_scale = 0.38 + 0.42 * ctx.param_a;
    let n_raw = vec3<f32>(-grad.x * n_scale, -grad.y * n_scale, 1.0);
    let n = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-8));

    let om = clamp(1.0 - n.z, 0.0, 1.0);
    let om2 = om * om;
    let fresnel = 0.04 + 0.96 * (om2 * om2 * om);

    // Dual key/rim sunlit & moonlit specular catchlights.
    let h_key = vec3<f32>(0.2454, -0.3162, 0.9164);
    let h_rim = vec3<f32>(-0.2794, -0.2364, 0.9306);
    let ndh1 = max(dot(n, h_key), 0.0);
    let ndh2 = max(dot(n, h_rim), 0.0);

    let spec_sharp = fx_pow_safe(ndh1, 64.0);
    let spec_broad = fx_pow_safe(ndh1, 16.0);
    let spec_rim = fx_pow_safe(ndh2, 42.0);

    // Wave-trough relief shading + caustic crest lift.
    let relief = 1.0 - 0.15 * trough + 0.11 * crest;
    let base_col = refracted * relief;

    // Crisp Fresnel-weighted specular crest catchlights & dark-silk sheen.
    let ref_luma = fx_luma(refracted);
    let warm_glint = mix(vec3<f32>(0.92, 0.97, 1.0), vec3<f32>(1.0, 0.96, 0.88), 0.35 + 0.35 * ref_luma);
    let cool_silk = mix(vec3<f32>(0.42, 0.66, 0.92), ctx.tint, 0.22);

    let glint = warm_glint * (spec_sharp * (0.72 + 0.85 * fresnel) + spec_broad * (0.05 + 0.14 * fresnel)) * (0.40 + 0.60 * crest);
    let rim_gleam = cool_silk * (spec_rim * (0.34 + 0.55 * fresnel) + fresnel * (0.08 + 0.16 * crest));

    // Faint prismatic highlight fringe along steep crests.
    let prism = vec3<f32>(0.20, 0.06, -0.15) * (spec_sharp * steep * 0.24 * (0.5 + ctx.param_c));

    let lit = base_col + (glint + rim_gleam + prism) * sheen_gain;
    let out_col = mix(refracted, lit, 0.35 + 0.65 * ctx.color_mix);
    return fx_soft_shoulder(out_col);
}
