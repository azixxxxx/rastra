// MIT - Rastra v2.3.0 FX Mode 81: `thin_film` (Smooth Iridescent Oil-Slick Soap-Bubble Film)
// 8-tap contour-driven thin-film optical interference with sweeping macro oil-slick bands,
// boosted Oklab spectral purity, velvety deep petrol shadows, and pearlescent bright rims.

fn tf_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn tf_fbm2(p: vec2<f32>) -> f32 {
    let n0 = fx_vnoise2(p);
    let p1 = vec2<f32>(p.x * 1.80 - p.y * 0.75, p.x * 0.75 + p.y * 1.80) + vec2<f32>(3.7, 2.3);
    return n0 * 0.68 + fx_vnoise2(p1) * 0.32;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let fine_step = vec2<f32>(1.20 * ctx.px_scale) / ctx.res;
    let wide_step = vec2<f32>(3.0 * ctx.px_scale * 0.70710678) / ctx.res;

    // 4 fine axial + 4 wide diagonal taps (8 mode taps total, reusing ctx.rgb).
    let c_l = fx_sample(ctx.uv - vec2<f32>(fine_step.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(fine_step.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, fine_step.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, fine_step.y));

    let w_tl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, -wide_step.y));
    let w_tr = fx_sample(ctx.uv + vec2<f32>(wide_step.x, -wide_step.y));
    let w_bl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, wide_step.y));
    let w_br = fx_sample(ctx.uv + vec2<f32>(wide_step.x, wide_step.y));

    let l_l = fx_luma(c_l);
    let l_r = fx_luma(c_r);
    let l_u = fx_luma(c_u);
    let l_d = fx_luma(c_d);
    let l_tl = fx_luma(w_tl);
    let l_tr = fx_luma(w_tr);
    let l_bl = fx_luma(w_bl);
    let l_br = fx_luma(w_br);

    let mean_luma = (ctx.luma * 4.0 + (l_l + l_r + l_u + l_d) * 2.0 + l_tl + l_tr + l_bl + l_br) * 0.0625;
    let grad_fine = vec2<f32>(l_r - l_l, l_d - l_u) * 0.5;
    let d_main = l_br - l_tl;
    let d_cross = l_bl - l_tr;
    let grad_wide = vec2<f32>(d_main - d_cross, d_main + d_cross) * 0.35355339;
    let grad = grad_fine * 0.65 + grad_wide * 1.15;
    let edge = length(grad_fine) * 1.1 + length(grad_wide) * 1.6;
    let local_contrast = ctx.luma - mean_luma;

    // Bit-exact static when ctx.motion == 0.0; smooth iridescent phase glide when > 0.0.
    let m = ctx.motion;
    let has_motion = m > 0.0001;
    let anim_phase = select(0.0, fx_motion_phase(m, ctx.speed), has_motion);

    // Smooth large-scale oil-slick thickness field (low frequency, zero busy camo spots).
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_scale = 0.85 / clamp(ctx.scale, 0.40, 2.50);
    let p_base = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * inv_scale;
    let drift = vec2<f32>(anim_phase * 0.16, -anim_phase * 0.12) * m;
    let curl = fx_curl2(p_base * 0.75 + drift);
    let swirl_p = p_base + curl * (0.28 + 0.18 * ctx.param_c);
    let film_thick = tf_fbm2(swirl_p * 0.95 - drift * 0.5);

    // Smooth contour-bound 3D surface normal.
    let slope_gain = 3.6 + 2.6 * ctx.param_b;
    let n3 = tf_norm3(
        vec3<f32>(-grad.x * slope_gain + curl.x * 0.08, -grad.y * slope_gain + curl.y * 0.08, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let view_dir = tf_norm3(
        vec3<f32>((0.5 - ctx.uv.x) * 0.30, (0.5 - ctx.uv.y) * 0.30, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let ndotv = clamp(dot(n3, view_dir), 0.08, 1.0);

    // Schlick Fresnel (squaring only) + silhouette contour grazing boost.
    let f0 = 0.08 + 0.16 * ctx.param_b;
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let fresnel_geo = f0 + (1.0 - f0) * (omv2 * omv2 * omv);
    let edge_rim = fx_sstep(0.014, 0.16, edge);
    let fresnel = clamp(fresnel_geo + edge_rim * 0.58, 0.0, 1.0);

    // Snell refracted angle inside thin film (IOR 1.38 soap -> 1.82 TiO2).
    let n_ior = 1.38 + 0.44 * ctx.param_b;
    let sin2_t = max(0.0, 1.0 - ndotv * ndotv) / (n_ior * n_ior);
    let cos_t = sqrt(max(1.0 - sin2_t, 0.08));

    // Silhouette & luminance-driven optical path difference (clean macro soap-bubble bands).
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let smooth_lum = mean_luma * 0.65 + fx_luma(adapted) * 0.35;
    let slope_opd = clamp(edge * 2.4, 0.0, 1.15);
    let opd = (smooth_lum * 1.45 + slope_opd * 1.30 + film_thick * 0.55) * cos_t;

    let order_freq = 4.6 + 6.4 * ctx.param_a;
    let phase = opd * order_freq + anim_phase * 1.35 * m + ctx.param_c * FX_TAU;

    // Electric 3-band spectral interference with boosted Oklab chroma purity.
    let raw_spec = vec3<f32>(0.5) + vec3<f32>(0.5) * cos(phase + vec3<f32>(0.0, 2.0943951, 4.1887902));
    let spec_lab = fx_srgb_to_oklab(raw_spec);
    let spectrum = fx_oklab_to_srgb(vec3<f32>(clamp(spec_lab.x * 1.04, 0.0, 0.96), spec_lab.y * 1.18, spec_lab.z * 1.18));

    // Grazing iridescent specular sheen.
    let light_dir = tf_norm3(vec3<f32>(0.36, -0.52, 0.77), vec3<f32>(0.0, 0.0, 1.0));
    let half_vec = tf_norm3(light_dir + view_dir, vec3<f32>(0.0, 0.0, 1.0));
    let ndoth = clamp(dot(n3, half_vec), 0.0, 1.0);
    let spec2 = ndoth * ndoth;
    let spec4 = spec2 * spec2;
    let spec_lobe = spec4 * spec4 * (0.20 + 0.80 * fresnel);
    let spec_sheen = spectrum * spec_lobe * (0.28 + 0.42 * edge_rim);

    // Velvety dark petrol/violet sheen ONLY on grazing ridges (no flat milky lift in dark skies).
    let dark_mask = 1.0 - fx_sstep(0.04, 0.38, mean_luma);
    let dark_irid = spectrum * vec3<f32>(0.46, 0.82, 1.12) * ((0.03 + 0.14 * fresnel + 0.14 * edge_rim) * dark_mask);

    // Dichroic oil-slick body preserving crisp silhouettes and pearlescent bright-scene rims.
    let hi_keep = fx_sstep(0.74, 0.96, mean_luma);
    let coated_base = adapted * mix(vec3<f32>(0.90), vec3<f32>(0.42) + spectrum * 0.98, (0.34 + 0.44 * fresnel) * (1.0 - 0.50 * hi_keep));
    let irid_mix = clamp(0.24 + 0.46 * fresnel + 0.16 * edge_rim, 0.0, 0.78) * (0.55 + 0.45 * ctx.color_mix) * (1.0 - 0.46 * hi_keep);
    let body = fx_mix_oklab(coated_base, spectrum * (0.14 + 0.88 * smooth_lum), irid_mix * 0.62);

    // Crisp neon-dichroic rim glow hugging silhouettes (adds dark petrol edge contrast on bright skies).
    let rim_col = mix(spectrum, spectrum * 0.55, hi_keep * 0.60);
    let rim_glow = rim_col * (edge_rim * (0.32 + 0.30 * ctx.param_b));

    let combined = body + dark_irid + spec_sheen + rim_glow + vec3<f32>(clamp(local_contrast * 0.22, -0.14, 0.14));
    return fx_soft_shoulder(combined);
}
