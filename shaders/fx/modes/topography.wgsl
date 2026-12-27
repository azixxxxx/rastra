// MIT - Rastra v2.3.0 FX Mode 63: `topography` (Crisp AA Cartographic Isoline Overlay)
// Single 9-tap Gaussian+Scharr elevation kernel (<= 9 taps total), zero noise ripples on flat sky,
// constant-width gradient-normalized major/minor isolines over intact photography.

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
    let pxs = max(1.0, ctx.px_scale);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    // Single 9-tap wide Gaussian + Scharr kernel (8 new taps + reused ctx.rgb = 8 mode taps!).
    let s = vec2<f32>(2.2 * pxs) * inv_res;
    let c_tl = fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, -s.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_tm = fx_sample(clamp(ctx.uv + vec2<f32>(0.0, -s.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_tr = fx_sample(clamp(ctx.uv + vec2<f32>(s.x, -s.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_ml = fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_mr = fx_sample(clamp(ctx.uv + vec2<f32>(s.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_bl = fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, s.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_bm = fx_sample(clamp(ctx.uv + vec2<f32>(0.0, s.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_br = fx_sample(clamp(ctx.uv + vec2<f32>(s.x, s.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l_mm = ctx.luma;
    let l_tl = fx_luma(c_tl);
    let l_tm = fx_luma(c_tm);
    let l_tr = fx_luma(c_tr);
    let l_ml = fx_luma(c_ml);
    let l_mr = fx_luma(c_mr);
    let l_bl = fx_luma(c_bl);
    let l_bm = fx_luma(c_bm);
    let l_br = fx_luma(c_br);

    // Smooth Gaussian elevation field + Scharr derivative in px_scale units (zero noise on flat sky!).
    let mean_luma = clamp(
        l_mm * 0.25 + (l_tm + l_bm + l_ml + l_mr) * 0.125 + (l_tl + l_tr + l_bl + l_br) * 0.0625,
        0.0,
        1.0
    );
    let gx_raw = ((l_tr + l_br) * 3.0 + l_mr * 10.0) - ((l_tl + l_bl) * 3.0 + l_ml * 10.0);
    let gy_raw = ((l_bl + l_br) * 3.0 + l_bm * 10.0) - ((l_tl + l_tr) * 3.0 + l_tm * 10.0);
    let grad_mag = length(vec2<f32>(gx_raw, gy_raw)) / (32.0 * 2.2);

    // Adaptive exposure elevation curve (lifts deep darks cleanly while reserving bright headroom).
    let src_exp = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let elev_base = clamp(fx_luma(fx_adaptive_exposure(vec3<f32>(mean_luma), mean_luma)), 0.0, 1.0);
    let elev_gain = 1.0 + 0.55 * (1.0 - fx_sstep(0.06, 0.48, mean_luma));
    let grad_elev = grad_mag * elev_gain;

    // Elevation contour density & motion scroll (bit-exact static at motion == 0).
    let levels = clamp((10.0 + ctx.density * 0.12) / clamp(ctx.scale, 0.55, 2.0), 9.0, 26.0);
    var scroll = 0.0;
    var wave_hi = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        scroll = -phase * 0.95 * ctx.motion;
        let wc = fract(elev_base * 2.6 - phase * 0.55);
        wave_hi = fx_sstep(0.0, 0.14, wc) * (1.0 - fx_sstep(0.14, 0.46, wc)) * ctx.motion * (0.60 + 0.40 * ctx.param_b);
    }

    let v = elev_base * levels + scroll;
    let v_maj = v * 0.25;
    let dv_dpx = grad_elev * levels;
    let dv_maj_dpx = dv_dpx * 0.25;

    // Constant-width AA isolines with Nyquist steep-cliff fade & flat-sky suppression.
    let dist_minor_px = abs(fract(v + 0.5) - 0.5) / max(dv_dpx, 0.025);
    let dist_major_px = abs(fract(v_maj + 0.5) - 0.5) / max(dv_maj_dpx, 0.012);

    let nyq_minor = 1.0 - fx_sstep(0.32, 0.65, dv_dpx);
    let nyq_major = 1.0 - fx_sstep(0.46, 0.95, dv_maj_dpx);
    let conf_minor = fx_sstep(0.008, 0.028, dv_dpx);
    let conf_major = fx_sstep(0.004, 0.018, dv_maj_dpx);

    let w_minor = (0.58 + 0.26 * ctx.param_a) * pxs;
    let w_major = (1.18 + 0.45 * ctx.param_a) * pxs;
    let minor_cov = (1.0 - fx_sstep(w_minor - 0.48, w_minor + 0.52, dist_minor_px)) * nyq_minor * conf_minor;
    let major_cov = (1.0 - fx_sstep(w_major - 0.50, w_major + 0.56, dist_major_px)) * nyq_major * conf_major;
    let major_glow = (1.0 - fx_sstep(w_major, w_major + 2.8 * pxs, dist_major_px)) * nyq_major * conf_major;

    // Preserve vivid original photo (hypsometric map tint reserved for low ctx.color_mix).
    let hypso = topo_hypsometric(elev_base);
    let base_photo = fx_mix_oklab(hypso, src_exp, clamp(ctx.color_mix * 1.12, 0.0, 1.0));

    // Dual-polarity isoline ink: luminous ivory/cyan on dark & mid slopes, crisp dark ink on bright summits.
    let hi_bg = fx_sstep(0.56, 0.84, fx_luma(base_photo));
    let line_mask = clamp(max(minor_cov * 0.60, major_cov), 0.0, 1.0);
    let pos_minor = mix(vec3<f32>(0.74, 0.90, 0.95), vec3<f32>(0.96, 0.92, 0.80), elev_base);
    let pos_major = mix(vec3<f32>(0.96, 0.94, 0.84), vec3<f32>(0.68, 0.96, 1.0), 0.28 * (1.0 - elev_base));
    let pos_ink = mix(pos_minor, pos_major, fx_sstep(0.15, 0.65, major_cov));
    let ink_col = mix(pos_ink, base_photo * 0.14, hi_bg * 0.92);

    let wave_tint = mix(vec3<f32>(0.42, 0.90, 1.0), vec3<f32>(1.0, 0.92, 0.70), elev_base);
    let glow_rgb = wave_tint * (major_glow * (0.16 + 0.30 * ctx.param_b + 0.52 * wave_hi) + wave_hi * 0.12 * conf_major) * (1.0 - hi_bg * 0.88);

    let bg_keep = mix(0.88, 0.97, ctx.param_c);
    let composed = fx_overlay_composite(base_photo, line_mask, ink_col, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
