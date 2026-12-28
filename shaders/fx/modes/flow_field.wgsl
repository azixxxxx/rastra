// MIT - Rastra v2.4.0 FX Mode 55: `flow_field` (Razor-Sharp Color-Preserving LIC Streamlines)
// Eliminates blurry multi-tap smear & monochrome zebra stripes: preserves crisp source detail
// with 5-tap bicubic tangent advection + fine RK2 analytic LIC micro-filaments in Oklab L-only
// + strict dark-void & bright-sky guards. UI sliders: CURL / TRAIL / MIX.
// Tap budget: 1 prelude (`ctx.rgb`) + 4 cross gradient + 5 bicubic tangent advect = 10 taps total.

fn ff_bicubic(uv: vec2<f32>, res: vec2<f32>) -> vec3<f32> {
    let tc = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res;
    let tex1 = floor(tc - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = tc - tex1;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = vec2<f32>(1.0) + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let off12 = w2 / max(w12, vec2<f32>(1e-5));
    let inv = vec2<f32>(1.0) / res;

    let tc0 = (tex1 - vec2<f32>(1.0)) * inv;
    let tc3 = (tex1 + vec2<f32>(2.0)) * inv;
    let tc12 = (tex1 + off12) * inv;

    let cc = fx_sample(tc12);
    let ct = fx_sample(vec2<f32>(tc12.x, tc0.y));
    let cb = fx_sample(vec2<f32>(tc12.x, tc3.y));
    let cl = fx_sample(vec2<f32>(tc0.x, tc12.y));
    let cr = fx_sample(vec2<f32>(tc3.x, tc12.y));

    let wc = w12.x * w12.y;
    let wt = w12.x * w0.y;
    let wb = w12.x * w3.y;
    let wl = w0.x * w12.y;
    let wr = w3.x * w12.y;
    let wsum = max(wc + wt + wb + wl + wr, 1e-4);

    let bic = (cc * wc + ct * wt + cb * wb + cl * wl + cr * wr) / wsum;
    let lo = max(cc - vec3<f32>(0.22), vec3<f32>(0.0));
    let hi = min(cc + vec3<f32>(0.22), vec3<f32>(1.0));
    return clamp(bic, lo, hi);
}

fn ff_dir_at(p_asp: vec2<f32>, field_freq: f32, curl_drift: vec2<f32>, tan0: vec2<f32>, tan_w: f32) -> vec2<f32> {
    let c = fx_curl2(p_asp * field_freq + curl_drift);
    let flow = fx_norm_safe(c + vec2<f32>(0.36, 0.08), vec2<f32>(1.0, 0.0));
    let aligned_t = select(tan0, -tan0, dot(tan0, flow) < 0.0);
    return fx_norm_safe(mix(flow, aligned_t, tan_w), flow);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let inv_res = vec2<f32>(1.0 / max(res.x, 1.0), 1.0 / max(res.y, 1.0));

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    // 1. 4-tap tight cross gradient around reused ctx.rgb (5 taps including prelude).
    let g_st = vec2<f32>(1.25 * ctx.px_scale) * inv_res;
    let cl = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(g_st.x, 0.0)));
    let cr = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(g_st.x, 0.0)));
    let cu = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, g_st.y)));
    let cd = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, g_st.y)));

    let ll = fx_luma(cl);
    let lr = fx_luma(cr);
    let lu = fx_luma(cu);
    let ld = fx_luma(cd);
    let grad = vec2<f32>((lr - ll) * 0.5, (ld - lu) * 0.5);
    let edge = length(grad);
    let grad_n = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let img_tan = vec2<f32>(-grad_n.y, grad_n.x);
    let coherence = fx_sstep(0.014, 0.11, edge);

    // UI sliders: param_a = CURL, param_b = TRAIL, param_c = MIX.
    let scale_c = clamp(ctx.scale, 0.50, 2.0);
    let field_freq = mix(1.05, 2.45, ctx.param_a) / scale_c;
    let curl_w = mix(0.18, 0.72, ctx.param_a);
    let curl_drift = select(vec2<f32>(0.0, 0.0), vec2<f32>(phase * 0.18 * m, -phase * 0.11 * m), has_m);

    let p0_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let tan_w0 = clamp(coherence * (0.94 - curl_w * 0.50), 0.0, 0.92);
    let dir0 = ff_dir_at(p0_asp, field_freq, curl_drift, img_tan, tan_w0);

    // 2. Single 5-tap Catmull-Rom bicubic tangent advection (+5 taps => 10 taps total!).
    // Small coherent step along image contour preserves crisp 9pt typography & bridge trusses.
    let adv_px = mix(1.2, 3.2, ctx.param_b) * ctx.px_scale * (1.0 - 0.55 * fx_sstep(0.08, 0.28, edge));
    let adv_uv = fx_mirror_uv(ctx.uv + dir0 * (adv_px * inv_res));
    let c_adv = ff_bicubic(adv_uv, res);
    let adv_mix = mix(0.28, 0.46, ctx.param_b) * (1.0 - 0.60 * fx_sstep(0.10, 0.30, edge));
    let base_rgb = mix(ctx.rgb, c_adv, adv_mix);

    // 3. Purely analytic 10-step RK2-style fine LIC streamlines (ZERO texture taps).
    let grain_freq = clamp(ctx.density * 1.15, 54.0, 110.0) / scale_c;
    let lic_step = mix(0.0036, 0.0076, ctx.param_b) / scale_c;
    let seed_slide = select(vec2<f32>(0.0, 0.0), dir0 * (phase * 1.85 * m), has_m);

    var lf = p0_asp;
    var ldf = dir0;
    var lb = p0_asp;
    var ldb = -dir0;

    let g0 = fx_vnoise2(p0_asp * grain_freq - seed_slide);
    var lic_acc = g0;
    var lic_w = 1.0;
    var pulse_acc = 0.0;

    for (var k = 1; k <= 5; k = k + 1) {
        let fk = f32(k);
        let wk = 0.5 + 0.5 * cos((fk / 6.0) * FX_PI);

        // Midpoint RK2 step forward.
        let mf = lf + ldf * (lic_step * 0.5);
        let vmf = ff_dir_at(mf, field_freq, curl_drift, img_tan, tan_w0 * 0.65);
        let df_m = select(vmf, -vmf, dot(vmf, ldf) < 0.0);
        lf = lf + df_m * lic_step;
        ldf = df_m;
        let nf = fx_vnoise2(lf * grain_freq - seed_slide);

        // Midpoint RK2 step backward.
        let mb = lb + ldb * (lic_step * 0.5);
        let vmb = ff_dir_at(mb, field_freq, curl_drift, img_tan, tan_w0 * 0.65);
        let db_m = select(vmb, -vmb, dot(vmb, ldb) < 0.0);
        lb = lb + db_m * lic_step;
        ldb = db_m;
        let nb_n = fx_vnoise2(lb * grain_freq - seed_slide);

        lic_acc = lic_acc + (nf + nb_n) * wk;
        if (has_m) {
            let wf = 0.5 + 0.5 * sin(fk * 1.15 - phase * 3.8 + nf * FX_TAU);
            let wb = 0.5 + 0.5 * sin(-fk * 1.15 - phase * 3.8 + nb_n * FX_TAU);
            pulse_acc = pulse_acc + (wf * wf * nf + wb * wb * nb_n) * wk;
        }
        lic_w = lic_w + 2.0 * wk;
    }

    let lic_val = lic_acc / max(lic_w, 1e-5);
    let pulse_energy = select(0.0, clamp((pulse_acc / max(lic_w, 1e-5)) * 1.8 * m, 0.0, 1.0), has_m);

    // High-contrast crisp fine silk filaments (ZERO wide binary zebra bars!).
    let lic_signed = clamp((lic_val - 0.50) * 3.6, -1.0, 1.0);
    let filament = fx_sstep(0.18, 0.72, lic_signed);
    let groove = fx_sstep(0.22, 0.76, -lic_signed);

    // Strict dark-void & bright-sky polarity protection.
    let base_lum = fx_luma(base_rgb);
    let peak_nb = max(ctx.luma, max(max(ll, lr), max(lu, ld)));
    let max_c = max(base_rgb.r, max(base_rgb.g, base_rgb.b));
    let dark_gate = fx_sstep(0.015, 0.072, max(max(base_lum, peak_nb * 0.85), 0.78 * max_c) + edge * 0.85);
    let hi_bg = fx_sstep(0.66, 0.90, base_lum);
    // Preserve crisp high-contrast typography/linework by moderating LIC modulation on sharp text edges.
    let detail_guard = 1.0 - 0.36 * fx_sstep(0.16, 0.38, edge);

    let trail_str = mix(0.55, 1.05, ctx.param_b) * dark_gate * detail_guard;
    let lab = fx_srgb_to_oklab(base_rgb);
    let crest_lift = (0.145 * filament + 0.095 * pulse_energy * filament) * trail_str * (1.0 - hi_bg * 0.50);
    // On bright skies, keep delicate engraved slate-cyan streamlines (-0.095 max), NEVER black zebra stripes!
    let groove_cut = groove * mix(0.155, 0.095, hi_bg) * trail_str;
    let l_new = clamp(lab.x + crest_lift - groove_cut, 0.0, 1.0);
    let sat_boost = 1.12 + 0.18 * filament * trail_str * (1.0 - hi_bg * 0.65);

    var stylized = fx_oklab_to_srgb(vec3<f32>(l_new, lab.y * sat_boost, lab.z * sat_boost));

    // Luminous directional silk filaments along dark/midtone contours & neon currents (lifts DARK out of near-noop!).
    let dark_flow_stream = (1.0 - hi_bg) * fx_sstep(0.012, 0.048, max(peak_nb, max_c * 0.75) + edge * 0.70);
    let stream_col = clamp(base_rgb * 1.45 + vec3<f32>(0.08, 0.16, 0.28), vec3<f32>(0.0), vec3<f32>(1.0));
    stylized = mix(stylized, stream_col, filament * dark_flow_stream * (0.20 + 0.24 * fx_sstep(0.025, 0.14, edge)) * mix(0.45, 1.0, ctx.param_b));
    stylized = stylized + stylized * (pulse_energy * filament * 0.30 * dark_gate * (1.0 - hi_bg * 0.80));

    let effect_mix = mix(0.42, 0.98, ctx.param_c);
    var out_col = mix(ctx.rgb, stylized, effect_mix);

    let mono_col = ctx.tint * clamp(fx_luma(out_col) * 1.08, 0.0, 1.0);
    out_col = mix(mono_col, out_col, ctx.color_mix);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
