// MIT - Rastra v2.3.0 FX Mode 63: `topography`
// Swiss precision cartographic topographic elevation map with constant-width
// gradient-normalized anti-aliased major/minor isolines, hypsometric stepped
// shading, adaptive bathymetric shadow lift, and travelling elevation waves.

fn topo_smooth_luma(uv: vec2<f32>, res: vec2<f32>, px_scale: f32) -> f32 {
    let r1 = vec2<f32>(2.4 * px_scale) / max(res, vec2<f32>(1.0, 1.0));
    let r2 = r1 * 2.1;
    let c0 = fx_luma(fx_sample(uv));
    let c1 = fx_luma(fx_sample(uv + vec2<f32>(r1.x, r1.y * 0.5)));
    let c2 = fx_luma(fx_sample(uv + vec2<f32>(-r1.x * 0.5, r1.y)));
    let c3 = fx_luma(fx_sample(uv + vec2<f32>(-r1.x, -r1.y * 0.5)));
    let c4 = fx_luma(fx_sample(uv + vec2<f32>(r1.x * 0.5, -r1.y)));
    let d1 = fx_luma(fx_sample(uv + vec2<f32>(r2.x * 0.7, -r2.y * 0.7)));
    let d2 = fx_luma(fx_sample(uv + vec2<f32>(-r2.x * 0.7, r2.y * 0.7)));
    return c0 * 0.28 + (c1 + c2 + c3 + c4) * 0.13 + (d1 + d2) * 0.10;
}

fn topo_elev_at(uv: vec2<f32>, res: vec2<f32>, px_scale: f32, aspect: f32, relief_amp: f32) -> f32 {
    let lum = clamp(topo_smooth_luma(uv, res, px_scale), 0.0, 1.0);
    // Adaptive shadow lift so dark regions reveal rich stepped bathymetric/valley contours
    let shadow_lift = fx_pow_safe(lum, 0.74) * 0.82 + lum * 0.18;
    let shadow_weight = 1.0 - fx_sstep(0.02, 0.34, lum);
    let highlight_calm = 1.0 - fx_sstep(0.76, 0.96, lum);
    let terrain_uv = vec2<f32>(uv.x * aspect, uv.y) * 3.1;
    let micro = (fx_fbm(terrain_uv) - 0.5) * 2.0;
    let micro_amp = relief_amp * (0.28 + 0.95 * shadow_weight) * (0.15 + 0.85 * highlight_calm);
    return clamp(shadow_lift * 0.92 + 0.04 + micro * micro_amp, 0.0, 1.0);
}

fn topo_hypsometric(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let c0 = vec3<f32>(0.052, 0.108, 0.158);
    let c1 = vec3<f32>(0.095, 0.228, 0.262);
    let c2 = vec3<f32>(0.215, 0.365, 0.295);
    let c3 = vec3<f32>(0.555, 0.468, 0.325);
    let c4 = vec3<f32>(0.885, 0.858, 0.792);
    if (t < 0.25) {
        return fx_mix_oklab(c0, c1, t * 4.0);
    }
    if (t < 0.50) {
        return fx_mix_oklab(c1, c2, (t - 0.25) * 4.0);
    }
    if (t < 0.75) {
        return fx_mix_oklab(c2, c3, (t - 0.50) * 4.0);
    }
    return fx_mix_oklab(c3, c4, (t - 0.75) * 4.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let px_scale = ctx.px_scale;
    let aspect = res.x / max(res.y, 1.0);
    let nb = fx_neighborhood(ctx.uv, res);

    // Elevation field parameters
    let relief_amp = 0.035 + 0.065 * ctx.param_b;
    let levels = clamp((11.0 + ctx.density * 0.13) / clamp(ctx.scale, 0.55, 2.0), 10.0, 28.0);

    // Sample smoothed elevation + finite-difference gradient in px_scale units
    let h_px = 1.6;
    let step_uv = vec2<f32>(h_px * px_scale) / max(res, vec2<f32>(1.0, 1.0));
    let elev_raw = topo_elev_at(ctx.uv, res, px_scale, aspect, relief_amp);
    let e_r = topo_elev_at(ctx.uv + vec2<f32>(step_uv.x, 0.0), res, px_scale, aspect, relief_amp);
    let e_l = topo_elev_at(ctx.uv - vec2<f32>(step_uv.x, 0.0), res, px_scale, aspect, relief_amp);
    let e_d = topo_elev_at(ctx.uv + vec2<f32>(0.0, step_uv.y), res, px_scale, aspect, relief_amp);
    let e_u = topo_elev_at(ctx.uv - vec2<f32>(0.0, step_uv.y), res, px_scale, aspect, relief_amp);

    // Blend center with neighborhood mean luminance for cohesive terrain continuity
    let elev = clamp(elev_raw * 0.80 + (fx_pow_safe(clamp(nb.mean_luma, 0.0, 1.0), 0.74) * 0.92 + 0.04) * 0.20, 0.0, 1.0);
    let grad_px = vec2<f32>(e_r - e_l, e_d - e_u) / (2.0 * h_px);
    let grad_mag = length(grad_px);

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0
    var scroll = 0.0;
    var wave_hi = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        // Smoothly ripple/scroll contour rings outward across the terrain relief
        scroll = -phase * 0.85 * ctx.motion;
        // Travelling elevation wave highlight sweeping across elevation bands
        let wave_coord = fract(elev * 2.4 - phase * 0.48);
        let wave_env = fx_sstep(0.0, 0.14, wave_coord) * (1.0 - fx_sstep(0.14, 0.46, wave_coord));
        wave_hi = wave_env * ctx.motion * (0.55 + 0.45 * ctx.param_c);
    }

    // Contour coordinates: minor isolines every 1 level, major index contours every 4th level
    let v = elev * levels + scroll;
    let v_maj = v * 0.25;

    let dv_dpx = grad_mag * levels;
    let dv_maj_dpx = dv_dpx * 0.25;

    // Gradient-normalized constant-width pixel distances to nearest isolines
    let dist_minor_px = abs(fract(v + 0.5) - 0.5) / max(dv_dpx, 0.028);
    let dist_major_px = abs(fract(v_maj + 0.5) - 0.5) / max(dv_maj_dpx, 0.013);

    // Nyquist attenuation on ultra-steep cliffs + flat-plateau fade to prevent blotches
    let nyquist_minor = 1.0 - fx_sstep(0.30, 0.62, dv_dpx);
    let nyquist_major = 1.0 - fx_sstep(0.45, 0.92, dv_maj_dpx);
    let slope_conf_minor = fx_sstep(0.005, 0.022, dv_dpx);
    let slope_conf_major = fx_sstep(0.003, 0.014, dv_maj_dpx);

    // Crisp anti-aliased line coverages
    let w_minor = 0.52 + 0.24 * ctx.param_a;
    let w_major = 1.15 + 0.42 * ctx.param_a;
    let minor_cov = (1.0 - fx_sstep(w_minor - 0.42, w_minor + 0.52, dist_minor_px)) * nyquist_minor * slope_conf_minor;
    let major_cov = (1.0 - fx_sstep(w_major - 0.46, w_major + 0.60, dist_major_px)) * nyquist_major * slope_conf_major;
    let major_casing = (1.0 - fx_sstep(w_major + 0.18, w_major + 1.50, dist_major_px)) * nyquist_major * slope_conf_major * (1.0 - major_cov);
    let major_glow = (1.0 - fx_sstep(w_major, w_major + 2.4, dist_major_px)) * nyquist_major * slope_conf_major;

    // Hypsometric stepped terrace shading + subtle NW Swiss cartographic hillshade
    let step_idx = floor(v);
    let step_frac = fract(v);
    let smooth_step = (step_idx + fx_sstep(0.12, 0.88, step_frac)) / max(levels, 1.0);
    let terrace_e = clamp(mix(elev, smooth_step, 0.62), 0.0, 1.0);

    let light_dir = vec2<f32>(-0.70710678, -0.70710678);
    let hill_dot = clamp(0.5 + dot(grad_px, light_dir) * 9.0, 0.12, 0.96);
    let hillshade = mix(0.84, 1.18, hill_dot);

    let hypso = topo_hypsometric(terrace_e) * hillshade;
    let terrace_mod = clamp(0.88 + (terrace_e - elev) * 2.4, 0.72, 1.24);
    let src_lifted = mix(vec3<f32>(0.055, 0.095, 0.130), nb.mean_rgb * 0.55 + ctx.rgb * 0.45, 0.86);
    let src_shaded = clamp(src_lifted * terrace_mod * hillshade, vec3<f32>(0.0), vec3<f32>(1.0));
    var col = fx_mix_oklab(hypso, src_shaded, ctx.color_mix * 0.66);

    // Subtle elevation wave surface sheen when motion is active
    let wave_tint = mix(vec3<f32>(0.42, 0.88, 0.96), vec3<f32>(1.0, 0.90, 0.68), terrace_e);
    col = col + wave_tint * (wave_hi * 0.14);

    // Minor isoline ink: adapts polarity gently on bright summits for universal legibility
    let bright_summit = fx_sstep(0.72, 0.94, elev);
    let minor_light = mix(vec3<f32>(0.76, 0.86, 0.88), vec3<f32>(0.94, 0.90, 0.78), terrace_e);
    let minor_dark = vec3<f32>(0.16, 0.20, 0.24);
    let minor_col = mix(minor_light, minor_dark, bright_summit * 0.65);
    let minor_alpha = minor_cov * (0.42 + 0.18 * (1.0 - bright_summit) + wave_hi * 0.32);
    col = mix(col, minor_col, clamp(minor_alpha, 0.0, 0.85));

    // Major index contours: dark precision casing + luminous thicker index stroke + wave glow
    col = mix(col, col * 0.42, major_casing * 0.55);
    let major_base = mix(vec3<f32>(0.96, 0.93, 0.82), vec3<f32>(0.68, 0.95, 1.0), 0.22 * (1.0 - terrace_e));
    let major_col = mix(major_base, vec3<f32>(1.0, 0.98, 0.90), wave_hi * 0.65);
    col = mix(col, major_col, clamp(major_cov * (0.86 + 0.14 * wave_hi), 0.0, 1.0));
    col = col + wave_tint * (major_glow * (0.06 + 0.28 * ctx.param_c + wave_hi * 0.42));

    return fx_soft_shoulder(col);
}
