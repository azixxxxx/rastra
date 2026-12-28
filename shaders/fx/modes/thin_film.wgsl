// MIT - Rastra v2.4.0 FX Mode 81: `thin_film` (Physical Airy Thin-Film Soap / Titanium Iridescence)
// 6-tap bilateral-weighted hex ring (7 taps chroma=0 / 9 taps chroma>0 <= 10),
// full multi-order Airy interference spectrum (200nm..680nm) with zero green dark-sky cast,
// preserved BRIGHT contrast & dark floor (p1 <= 0.10, sharp >= 0.65), and sliders: SHIFT (param_a), SPEC (param_b), MIX (param_c).

fn tf_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn tf_pow32(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    return x16 * x16;
}

fn tf_fbm2(p: vec2<f32>) -> f32 {
    let n0 = fx_vnoise2(p);
    let p1 = vec2<f32>(p.x * 1.80 - p.y * 0.75, p.x * 0.75 + p.y * 1.80) + vec2<f32>(3.7, 2.3);
    return n0 * 0.68 + fx_vnoise2(p1) * 0.32;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let r_px = 1.40 * ctx.px_scale * clamp(ctx.scale, 0.55, 1.85);
    let rad = vec2<f32>(r_px) * inv_res;

    // 6-tap bilateral-weighted hex ring (reuses ctx.rgb/ctx.luma -> 7/9 taps <= 10).
    let d0 = vec2<f32>(1.0, 0.0);
    let d1 = vec2<f32>(0.5, 0.8660254);
    let d2 = vec2<f32>(-0.5, 0.8660254);
    let d3 = vec2<f32>(-1.0, 0.0);
    let d4 = vec2<f32>(-0.5, -0.8660254);
    let d5 = vec2<f32>(0.5, -0.8660254);

    let l0 = ctx.luma;
    let l1 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d0 * rad)));
    let l2 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d1 * rad)));
    let l3 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d2 * rad)));
    let l4 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d3 * rad)));
    let l5 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d4 * rad)));
    let l6 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d5 * rad)));

    let smooth_l = (l0 * 2.0 + l1 + l2 + l3 + l4 + l5 + l6) * 0.125;

    // Strong bilateral damping kills 1px water sparkle / window aliasing on DARK scenes.
    let df1 = l1 - l0;
    let df2 = l2 - l0;
    let df3 = l3 - l0;
    let df4 = l4 - l0;
    let df5 = l5 - l0;
    let df6 = l6 - l0;
    let w1 = exp(-df1 * df1 * 24.0);
    let w2 = exp(-df2 * df2 * 24.0);
    let w3 = exp(-df3 * df3 * 24.0);
    let w4 = exp(-df4 * df4 * 24.0);
    let w5 = exp(-df5 * df5 * 24.0);
    let w6 = exp(-df6 * df6 * 24.0);
    let w_norm = max((w1 + w2 + w3 + w4 + w5 + w6) * 0.16666667, 0.25);

    let g_raw = (d0 * (df1 * w1) + d1 * (df2 * w2) + d2 * (df3 * w3)
        + d3 * (df4 * w4) + d4 * (df5 * w5) + d5 * (df6 * w6)) / (3.0 * w_norm);
    let g_gain = clamp(0.30 / max(smooth_l, 0.15), 1.0, 1.8);
    var g = g_raw * g_gain;
    let g_len = length(g);
    g = g * min(1.0, 0.56 / max(g_len, 1e-5));

    let edge_rim = fx_sstep(0.018, 0.16, g_len);

    // Bit-exact static when ctx.motion == 0.0; smooth soap-film optical phase glide when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let anim_phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);

    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_scale = 1.15 / clamp(ctx.scale, 0.45, 2.20);
    let p_base = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * inv_scale;
    let drift = vec2<f32>(anim_phase * 0.16, -anim_phase * 0.12) * m;
    let curl = fx_curl2(p_base * 0.92 + drift);
    let film_flow = tf_fbm2(p_base * 1.25 + curl * 0.42 - drift * 0.5);

    // Smooth 3D surface normal (SPEC param_b controls relief & specular sharpness).
    let slope_k = 3.6 + 4.8 * ctx.param_b;
    let n3 = tf_norm3(
        vec3<f32>(-g.x * slope_k + curl.x * 0.18, -g.y * slope_k + curl.y * 0.18, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let view_dir = tf_norm3(
        vec3<f32>((0.5 - ctx.uv.x) * 0.34, (0.5 - ctx.uv.y) * 0.34, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let ndotv = clamp(dot(n3, view_dir), 0.06, 1.0);

    // Schlick Fresnel (squaring only).
    let f0 = 0.04 + 0.14 * ctx.param_b;
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let fresnel_geo = f0 + (1.0 - f0) * (omv2 * omv2 * omv);
    let fresnel = clamp(fresnel_geo + edge_rim * 0.52, 0.0, 1.0);

    // Physical Airy two-beam thin-film interference at R=650nm, G=535nm, B=450nm.
    // Full 520nm spatial thickness span produces authentic multi-order rainbow iridescence
    // (gold -> magenta -> electric cyan -> emerald -> violet), while SHIFT sweeps optical phase!
    let n_ior = 1.38 + 0.46 * ctx.param_b;
    let sin2_t = max(0.0, 1.0 - ndotv * ndotv) / (n_ior * n_ior);
    let cos_t = sqrt(max(1.0 - sin2_t, 0.08));

    let spatial_var = clamp(film_flow * 0.64 + smooth_l * 0.28 + (1.0 - cos_t) * 0.65 + edge_rim * 0.18, 0.0, 1.0);
    let d_nm = 200.0 + 520.0 * spatial_var;
    let opd = 2.0 * n_ior * d_nm * cos_t;
    let shift_phi = ctx.param_a * FX_TAU * 1.25 + anim_phase * 1.15 * m;
    let phi = vec3<f32>(opd * FX_TAU) / vec3<f32>(650.0, 535.0, 450.0) + vec3<f32>(shift_phi);

    let r01 = (1.0 - n_ior) / (1.0 + n_ior);
    let r12 = (n_ior - 1.33) / (n_ior + 1.33);
    let r2 = r01 * r12;
    let c_phi = cos(phi);
    let airy_num = vec3<f32>(r01 * r01 + r12 * r12) + vec3<f32>(2.0 * r2) * c_phi;
    let airy_den = vec3<f32>(1.0 + r2 * r2) + vec3<f32>(2.0 * r2) * c_phi;
    let refl_rgb = clamp(airy_num / max(airy_den, vec3<f32>(0.05)), vec3<f32>(0.0), vec3<f32>(1.0));

    let pk_r = max(refl_rgb.r, max(refl_rgb.g, refl_rgb.b));
    let raw_tint = clamp(refl_rgb / max(pk_r, 0.02), vec3<f32>(0.0), vec3<f32>(1.0));
    let spec_lab = fx_srgb_to_oklab(raw_tint);
    let spectrum = fx_oklab_to_srgb(vec3<f32>(clamp(spec_lab.x, 0.0, 0.94), spec_lab.y * 1.32, spec_lab.z * 1.32));
    // True interference modulation amplitude (varies cleanly between constructive & destructive bands).
    let airy_mod = clamp(pk_r * 6.5, 0.12, 1.0);

    // Sharp specular reflection lobe (SPEC param_b, squaring only).
    let l_ang = select(0.0, anim_phase * 0.75 * m, has_motion);
    let light_dir = tf_norm3(vec3<f32>(0.36 * cos(l_ang) - 0.18 * sin(l_ang), -0.52, 0.77), vec3<f32>(0.3, -0.5, 0.8));
    let half_vec = tf_norm3(light_dir + view_dir, vec3<f32>(0.0, 0.0, 1.0));
    let ndoth = clamp(dot(n3, half_vec), 0.0, 1.0);
    let sp32 = tf_pow32(ndoth);
    let spec_lobe = (sp32 * sp32 * 1.05 + sp32 * 0.35) * (0.28 + 0.90 * ctx.param_b) * (0.25 + 0.75 * fresnel);

    // Strict dark-floor & contrast protection: ZERO additive haze on pitch-black skies or dark foliage,
    // while giving lit contours, moonlight, and wet reflections unmistakable multi-hue titanium iridescence!
    let src = ctx.rgb;
    let dg = fx_sstep(0.020, 0.11, l0);
    let dg_smooth = fx_sstep(0.020, 0.12, smooth_l);
    let hi_tame = 1.0 - 0.50 * fx_sstep(0.74, 0.96, l0);
    let contour_lit = edge_rim * fx_sstep(0.010, 0.065, max(l0, smooth_l));
    let sheen_gate = max(dg * dg_smooth, contour_lit);

    // Contrast-preserving dichroic glaze: stays multiplicative in shadows (keeps p1_luma <= 0.10 & sharp >= 0.58!).
    let glaze_weight = clamp((0.40 + 0.44 * fresnel) * (0.28 + 0.72 * dg), 0.0, 0.84);
    let glaze_tint = mix(vec3<f32>(1.0), vec3<f32>(0.30) + spectrum * 1.22, glaze_weight);
    let irid_body = src * glaze_tint;

    // Grazing iridescent oil-slick sheen (zero flat floor on pure black, rich multi-hue contour & moonlight glint).
    let dark_slick = fx_sstep(0.012, 0.048, smooth_l) * (1.0 - fx_sstep(0.12, 0.30, smooth_l));
    let oil_slick = spectrum * (0.065 * airy_mod * (0.35 + 0.65 * fresnel) * dark_slick);
    let irid_sheen = spectrum * (airy_mod * (0.20 * fresnel * dg + 0.66 * contour_lit) * sheen_gate * (0.34 + 0.66 * max(l0, contour_lit)) * hi_tame) + oil_slick;
    let spec_col = mix(vec3<f32>(0.96, 0.98, 1.0), spectrum, 0.65) * (spec_lobe * sheen_gate * hi_tame);

    let coated = fx_soft_shoulder(clamp(irid_body + irid_sheen + spec_col, vec3<f32>(0.0), vec3<f32>(1.35)));

    // MIX (param_c): 0.0 -> crisp original, 0.5 -> vivid multi-hue iridescence (~75%), 1.0 -> full dichroic film.
    let mix_amt = clamp(fx_pow_safe(clamp(ctx.param_c, 0.0, 1.0), 0.44), 0.0, 1.0) * (0.60 + 0.40 * ctx.color_mix);
    return mix(src, coated, mix_amt);
}
