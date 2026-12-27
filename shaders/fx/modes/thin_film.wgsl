// MIT - Rastra v2.3.0 FX Mode 81: `thin_film` (THIN-FILM)
// Physically inspired optical thin-film interference: soap-bubble, anodized titanium,
// and dichroic oil-slick iridescence driven by image luminance, Sobel relief, and swirling fBM.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let m = ctx.motion;
    let anim_phase = select(0.0, ctx.time, m > 0.0001);

    // Aspect-corrected coordinates scaled by user scale control.
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_scale = 2.2 / clamp(ctx.scale, 0.35, 3.0);
    let p_base = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * inv_scale;

    // Swirling organic film-thickness field (bit-exact static when motion == 0.0).
    let drift = vec2<f32>(anim_phase * 0.14, -anim_phase * 0.10) * m;
    let curl = fx_curl2(p_base * 0.80 + drift);
    let warp_amp = 0.26 + 0.18 * ctx.param_c;
    let swirl_p = p_base + curl * warp_amp + vec2<f32>(-drift.y * 0.60, drift.x * 0.60);

    let film_coarse = fx_fbm(swirl_p * 1.15);
    let film_fine = fx_fbm(swirl_p * 2.45 - curl * 0.40 + vec2<f32>(4.1, 7.9));
    let film_thick = film_coarse * 0.72 + film_fine * 0.28;

    // Pseudo-3D surface normal from image relief slope + subtle film ripple.
    let slope_gain = 3.8 + 2.8 * ctx.param_b;
    let ripple_n = curl * 0.14;
    let n_raw = vec3<f32>(
        -nb.grad.x * slope_gain + ripple_n.x,
        -nb.grad.y * slope_gain + ripple_n.y,
        1.0
    );
    let n3 = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-10));

    // Gently curved perspective view vector so flat regions exhibit natural angular shift.
    let v_raw = vec3<f32>((0.5 - ctx.uv.x) * 0.34, (0.5 - ctx.uv.y) * 0.34, 1.0);
    let view_dir = v_raw * inverseSqrt(max(dot(v_raw, v_raw), 1e-10));
    let ndotv = clamp(dot(n3, view_dir), 0.08, 1.0);

    // Schlick Fresnel (explicit 5th power via multiplication) + coherent contour grazing boost.
    let f0 = 0.06 + 0.18 * ctx.param_b;
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let fresnel_geo = f0 + (1.0 - f0) * (omv2 * omv2 * omv);
    let edge_rim = fx_sstep(0.015, 0.17, nb.edge) * (0.45 + 0.55 * nb.coherence);
    let fresnel = clamp(fresnel_geo + edge_rim * 0.52, 0.0, 1.0);

    // Snell refracted angle cosine inside thin film (IOR 1.38 soap -> 1.82 TiO2).
    let n_ior = 1.38 + 0.44 * ctx.param_b;
    let sin2_t = max(0.0, 1.0 - ndotv * ndotv) / (n_ior * n_ior);
    let cos_t = sqrt(max(1.0 - sin2_t, 0.08));

    // Optical path-length phase: smooth luminance + relief slope + organic film thickness.
    let smooth_lum = nb.mean_luma * 0.65 + ctx.luma * 0.35;
    let slope_opd = clamp(nb.edge * 2.5, 0.0, 1.1);
    let chroma_cue = (ctx.rgb.r - ctx.rgb.b) * 0.14;
    let opd = (film_thick * 1.35 + smooth_lum * 0.90 + slope_opd * 0.52 + chroma_cue) * cos_t;

    let order_freq = 5.4 + 7.4 * ctx.param_a;
    let phase = opd * order_freq + anim_phase * 0.95 * m + ctx.param_c * FX_TAU;

    // Smooth Airy-inspired 3-band spectral interference (R, G, B at 120-deg phase steps).
    let band1 = vec3<f32>(0.5) + vec3<f32>(0.5) * cos(phase + vec3<f32>(0.0, 2.0943951, 4.1887902));
    let band2 = vec3<f32>(0.5) + vec3<f32>(0.5) * cos(phase * 1.50 + vec3<f32>(0.52, 2.618, 4.712));
    let spectrum = clamp(mix(band1, band1 * (0.62 + 0.56 * band2), 0.34), vec3<f32>(0.0), vec3<f32>(1.0));

    // Soft grazing specular sheen tinted by thin-film interference.
    let l_raw = vec3<f32>(0.38, -0.52, 0.76);
    let light_dir = l_raw * inverseSqrt(max(dot(l_raw, l_raw), 1e-10));
    let h_raw = light_dir + view_dir;
    let half_vec = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-10));
    let ndoth = clamp(dot(n3, half_vec), 0.0, 1.0);
    let spec2 = ndoth * ndoth;
    let spec4 = spec2 * spec2;
    let spec_lobe = spec4 * spec4 * (0.25 + 0.75 * fresnel);
    let spec_sheen = spectrum * spec_lobe * (0.24 + 0.32 * nb.saliency + 0.24 * edge_rim);

    // Dark-region deep petrol/violet/teal iridescent luster (luxurious sheen without muddy lift).
    let dark_mask = 1.0 - fx_sstep(0.03, 0.38, nb.mean_luma);
    let petrol_tint = vec3<f32>(0.58, 0.80, 1.18);
    let dark_ridge = fx_sstep(0.28, 0.85, film_thick);
    let dark_irid = spectrum * petrol_tint * (0.055 + 0.13 * fresnel + 0.085 * dark_ridge) * dark_mask;

    // Dichroic body modulation preserving crisp silhouettes & luminous pearlescent highlights.
    let hi_keep = fx_sstep(0.76, 0.98, ctx.luma);
    let detail = clamp(nb.local_contrast * 1.15, -0.25, 0.25);
    let coated_base = ctx.rgb * mix(vec3<f32>(0.90), vec3<f32>(0.46) + spectrum * 0.94, (0.30 + 0.38 * fresnel) * (1.0 - 0.55 * hi_keep));
    let irid_mix = clamp(0.18 + 0.42 * fresnel + 0.14 * film_thick, 0.0, 0.72) * (0.55 + 0.45 * ctx.color_mix) * (1.0 - 0.52 * hi_keep);
    let body = fx_mix_oklab(coated_base, spectrum * (0.16 + 0.86 * smooth_lum), irid_mix * 0.55);

    // Crisp dichroic rim highlight along silhouettes and edges.
    let rim_glow = spectrum * edge_rim * (0.22 + 0.26 * ctx.param_b);

    let combined = body + dark_irid + spec_sheen + rim_glow + vec3<f32>(detail * 0.26);
    let out_col = fx_soft_shoulder(combined);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
