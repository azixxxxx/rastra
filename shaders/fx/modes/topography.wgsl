// MIT - Rastra v2.4.0 FX Mode 63: `topography` (Bilateral Coherence-Gated Cartographic Isolines)
// Eliminates DARK 1px window TV-static explosion & DETAIL text contour clutter via 9-tap bilateral
// macro-elevation kernel + slope-coherence/impulse rejection while keeping RGB 100% razor-sharp.
// Dual-weight major/minor analytic 1px AA isolines. UI sliders: BANDS / WIDTH / TINT.
// Tap budget: 1 prelude (`ctx.rgb`) + 8 wide-ring neighbors = 9 taps total.

fn topo_hypsometric(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let c0 = vec3<f32>(0.042, 0.092, 0.145);
    let c1 = vec3<f32>(0.088, 0.218, 0.258);
    let c2 = vec3<f32>(0.215, 0.365, 0.295);
    let c3 = vec3<f32>(0.565, 0.478, 0.335);
    let c4 = vec3<f32>(0.905, 0.880, 0.820);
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

fn topo_bilat_w(dl: f32, sp: f32, inv_2sig2: f32) -> f32 {
    return sp * exp(-(dl * dl) * inv_2sig2);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    // Wide 9-tap bilateral + Scharr macro-elevation kernel (8 new taps + reused ctx.rgb = 9 total).
    let step_px = 3.8 * pxs;
    let s = vec2<f32>(step_px) * inv_res;
    let l_mm = ctx.luma;
    let l_tl = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, -s.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_tm = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(0.0, -s.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_tr = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(s.x, -s.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_ml = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_mr = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(s.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_bl = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(-s.x, s.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_bm = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(0.0, s.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_br = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(s.x, s.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    // Bilateral range weights: narrow sigma on dark scenes rejects 1px bright neon window impulses.
    let sig_r = mix(0.055, 0.145, fx_sstep(0.06, 0.36, l_mm));
    let inv_2sig2 = 0.5 / max(sig_r * sig_r, 1e-4);
    let w_tl = topo_bilat_w(l_tl - l_mm, 0.50, inv_2sig2);
    let w_tm = topo_bilat_w(l_tm - l_mm, 0.78, inv_2sig2);
    let w_tr = topo_bilat_w(l_tr - l_mm, 0.50, inv_2sig2);
    let w_ml = topo_bilat_w(l_ml - l_mm, 0.78, inv_2sig2);
    let w_mr = topo_bilat_w(l_mr - l_mm, 0.78, inv_2sig2);
    let w_bl = topo_bilat_w(l_bl - l_mm, 0.50, inv_2sig2);
    let w_bm = topo_bilat_w(l_bm - l_mm, 0.78, inv_2sig2);
    let w_br = topo_bilat_w(l_br - l_mm, 0.50, inv_2sig2);

    let w_sum = 1.0 + w_tl + w_tm + w_tr + w_ml + w_mr + w_bl + w_bm + w_br;
    let elev = clamp(
        (l_mm + w_tl * l_tl + w_tm * l_tm + w_tr * l_tr + w_ml * l_ml + w_mr * l_mr + w_bl * l_bl + w_bm * l_bm + w_br * l_br) / max(w_sum, 1e-5),
        0.0,
        1.0
    );

    // Edge-shrunk bilateral neighbor values for clean Scharr slope derivative.
    let d_tl = l_mm + w_tl * (l_tl - l_mm);
    let d_tm = l_mm + w_tm * (l_tm - l_mm);
    let d_tr = l_mm + w_tr * (l_tr - l_mm);
    let d_ml = l_mm + w_ml * (l_ml - l_mm);
    let d_mr = l_mm + w_mr * (l_mr - l_mm);
    let d_bl = l_mm + w_bl * (l_bl - l_mm);
    let d_bm = l_mm + w_bm * (l_bm - l_mm);
    let d_br = l_mm + w_br * (l_br - l_mm);

    let gx_b = ((d_tr + d_br) * 3.0 + d_mr * 10.0) - ((d_tl + d_bl) * 3.0 + d_ml * 10.0);
    let gy_b = ((d_bl + d_br) * 3.0 + d_bm * 10.0) - ((d_tl + d_tr) * 3.0 + d_tm * 10.0);
    let grad_elev_lin = length(vec2<f32>(gx_b, gy_b)) / (32.0 * step_px);

    // Perceptual gamma-expanded elevation coordinate for contour spacing (reveals subtle dark sky/water
    // & bright snow slopes WITHOUT lifting or washing out the underlying RGB photo!).
    let elev_curve = fx_pow_safe(elev + 0.008, 0.62);
    let dcurve_de = 0.62 / fx_pow_safe(elev + 0.008, 0.38);
    let grad_elev = grad_elev_lin * dcurve_de;

    // Slope-coherence & impulse rejection (0 extra taps):
    // Smooth terrain/sky/water/color ramps pass at 1.0; 1px windows, 9pt text, checkerboards & cables reject cleanly!
    let mean_nb = (l_tl + l_tm + l_tr + l_ml + l_mr + l_bl + l_bm + l_br) * 0.125;
    let gx_raw = ((l_tr + l_br) * 3.0 + l_mr * 10.0) - ((l_tl + l_bl) * 3.0 + l_ml * 10.0);
    let gy_raw = ((l_bl + l_br) * 3.0 + l_bm * 10.0) - ((l_tl + l_tr) * 3.0 + l_tm * 10.0);
    let raw_coh_grad = length(vec2<f32>(gx_raw, gy_raw)) * 0.03125;
    let mean_abs_dev = (
        abs(l_tl - l_mm) + abs(l_tm - l_mm) + abs(l_tr - l_mm)
        + abs(l_ml - l_mm) + abs(l_mr - l_mm)
        + abs(l_bl - l_mm) + abs(l_bm - l_mm) + abs(l_br - l_mm)
    ) * 0.125;
    let slope_coh = fx_sstep(0.22, 0.54, raw_coh_grad / max(mean_abs_dev, 0.004));
    let spike_guard = 1.0 - fx_sstep(0.09, 0.24, abs(l_mm - mean_nb));
    let hf_guard = 1.0 - fx_sstep(0.14, 0.30, mean_abs_dev);
    let smooth_field = slope_coh * spike_guard * hf_guard;

    // UI sliders: param_a = BANDS, param_b = WIDTH, param_c = TINT.
    let levels = clamp(
        mix(10.0, 26.0, ctx.param_a) * (0.85 + 0.15 * clamp(ctx.density / 64.0, 0.5, 1.5)) / clamp(ctx.scale, 0.6, 1.8),
        8.0,
        32.0
    );

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);
    var scroll = 0.0;
    var wave_hi = 0.0;
    if (has_m) {
        scroll = -phase * 0.90 * m;
        let wc = fract(elev_curve * 2.6 - phase * 0.55);
        wave_hi = fx_sstep(0.0, 0.14, wc) * (1.0 - fx_sstep(0.14, 0.46, wc)) * m * (0.55 + 0.45 * ctx.param_b);
    }

    let v = elev_curve * levels + scroll;
    let v_maj = v * 0.25;
    let dv_dpx = grad_elev * levels;
    let dv_maj_dpx = dv_dpx * 0.25;

    // Analytic constant-width 1px AA dual-weight isolines with Nyquist steep-cliff guard.
    let dist_minor_px = abs(fract(v + 0.5) - 0.5) / max(dv_dpx, 0.0012);
    let dist_major_px = abs(fract(v_maj + 0.5) - 0.5) / max(dv_maj_dpx, 0.0006);

    let void_gate = fx_sstep(0.006, 0.024, elev);
    let nyq_minor = 1.0 - fx_sstep(0.22, 0.46, dv_dpx);
    let nyq_major = 1.0 - fx_sstep(0.34, 0.68, dv_maj_dpx);
    let conf_minor = fx_sstep(0.0014, 0.0065, dv_dpx) * void_gate * smooth_field;
    let conf_major = fx_sstep(0.0006, 0.0030, dv_maj_dpx) * void_gate * smooth_field;

    let w_minor = mix(0.55, 1.05, ctx.param_b) * pxs;
    let w_major = mix(1.30, 2.05, ctx.param_b) * pxs;
    let minor_cov = (1.0 - fx_sstep(w_minor - 0.46, w_minor + 0.46, dist_minor_px)) * nyq_minor * conf_minor;
    let major_cov = (1.0 - fx_sstep(w_major - 0.48, w_major + 0.48, dist_major_px)) * nyq_major * conf_major;
    let major_glow = (1.0 - fx_sstep(w_major, w_major + 2.4 * pxs, dist_major_px)) * nyq_major * conf_major;

    // Preserve razor-sharp original photo RGB; TINT blends optional hypsometric cartographic coloring.
    let hypso = topo_hypsometric(elev_curve);
    let tint_amt = clamp(mix(0.0, 0.58, ctx.param_c) * fx_sstep(0.025, 0.14, elev) * (1.0 - fx_sstep(0.84, 0.96, elev)), 0.0, 0.62);
    let color_base = fx_mix_oklab(ctx.rgb, hypso, tint_amt * (1.0 - 0.65 * (1.0 - smooth_field)));
    let base_photo = fx_mix_oklab(hypso * fx_sstep(0.008, 0.06, elev), color_base, clamp(ctx.color_mix * 1.10, 0.0, 1.0));

    // Dual-polarity isoline ink: crisp ivory/cyan on dark & mid slopes, architectural dark ink on bright summits.
    let hi_bg = fx_sstep(0.58, 0.84, fx_luma(base_photo));
    let line_mask = clamp(max(minor_cov * 0.72, major_cov), 0.0, 1.0);
    let pos_minor = mix(vec3<f32>(0.56, 0.88, 0.98), vec3<f32>(0.96, 0.92, 0.80), elev_curve);
    let pos_major = mix(vec3<f32>(0.98, 0.95, 0.84), vec3<f32>(0.52, 0.96, 1.0), 0.34 * (1.0 - elev_curve));
    let pos_ink = mix(pos_minor, pos_major, fx_sstep(0.15, 0.65, major_cov));
    let ink_col = mix(pos_ink, clamp(base_photo * 0.16, vec3<f32>(0.04), vec3<f32>(0.24)), hi_bg * 0.92);

    let wave_tint = mix(vec3<f32>(0.42, 0.90, 1.0), vec3<f32>(1.0, 0.92, 0.70), elev_curve);
    let glow_rgb = wave_tint * (major_glow * (0.20 + 0.28 * ctx.param_b + 0.45 * wave_hi) + wave_hi * 0.12 * conf_major) * (1.0 - hi_bg * 0.92);

    let bg_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(base_photo, line_mask, ink_col, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
