// MIT - Rastra v2.3.0 FX Mode 55: `flow_field` (FLOW FIELD)
// Long silky directional curved brush-stroke streamlines along image contours with
// crisp dark valleys (`10` mode taps — cut from 73!): 4-tap cross tangent + 6-tap
// bidirectional color advection + purely analytic 8-step LIC brush-stroke integration
// (analytical value-noise curl, zero pinwheel projection artifacts, zero texture fetches in LIC loop).

fn ff_dir_at(p_asp: vec2<f32>, field_freq: f32, curl_drift: vec2<f32>, tan0: vec2<f32>, tan_w: f32) -> vec2<f32> {
    // Broad sweeping curl potential biased gently toward horizontal painterly flow + local image tangent.
    let c = fx_curl2(p_asp * field_freq + curl_drift);
    let flow = fx_norm_safe(c + vec2<f32>(0.38, 0.08), vec2<f32>(1.0, 0.0));
    let aligned_t = select(tan0, -tan0, dot(tan0, flow) < 0.0);
    return fx_norm_safe(mix(flow, aligned_t, tan_w), flow);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    let motion_on = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, motion_on);
    let phase = fx_motion_phase(m, ctx.speed);

    // 1. 4-tap cross gradient (reusing ctx.rgb as center -> 4 taps).
    let g_st = vec2<f32>(1.8 * ctx.px_scale) * inv_res;
    let cl = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(g_st.x, 0.0)));
    let cr = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(g_st.x, 0.0)));
    let cu = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, g_st.y)));
    let cd = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, g_st.y)));

    let ll = fx_luma(cl);
    let lr = fx_luma(cr);
    let lu = fx_luma(cu);
    let ld = fx_luma(cd);
    let mean_luma = ctx.luma * 0.36 + (ll + lr + lu + ld) * 0.16;

    let grad = vec2<f32>((lr - ll) * 0.5, (ld - lu) * 0.5);
    let edge = length(grad);
    let grad_n = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let img_tan = vec2<f32>(-grad_n.y, grad_n.x);
    let coherence = fx_sstep(0.014, 0.10, edge);

    // 2. Smooth low-frequency flow field (sweeping Ref #63 strokes, zero noisy chatter).
    let scale_c = clamp(ctx.scale, 0.45, 2.2);
    let field_freq = (1.15 + 0.85 * ctx.param_a) / scale_c;
    let curl_blend = clamp(0.24 + 0.48 * ctx.param_a, 0.14, 0.78);
    let curl_drift = select(vec2<f32>(0.0, 0.0), vec2<f32>(phase * 0.16 * m, -phase * 0.10 * m), motion_on);

    let p0_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let tan_w0 = clamp(coherence * (0.90 - curl_blend * 0.42), 0.0, 0.88);
    let dir0 = ff_dir_at(p0_asp, field_freq, curl_drift, img_tan, tan_w0);

    // 3. 6-tap bidirectional color advection (3 forward + 3 backward = 6 taps; 4 + 6 = 10 total!).
    let step_px = (4.8 + 3.2 * ctx.param_b) * ctx.px_scale;
    let step_uv = vec2<f32>(step_px * inv_res.x, step_px * inv_res.y);

    var pf = ctx.uv;
    var df = dir0;
    var pb = ctx.uv;
    var db = -dir0;

    var col_acc = ctx.rgb * 1.15;
    var col_w = 1.15;

    for (var i = 1; i <= 3; i = i + 1) {
        let fi = f32(i);
        let w = 0.5 + 0.5 * cos((fi / 4.0) * FX_PI);

        pf = fx_mirror_uv(pf + df * step_uv);
        let pf_asp = vec2<f32>(pf.x * aspect, pf.y);
        let vf = ff_dir_at(pf_asp, field_freq, curl_drift, img_tan, tan_w0 * 0.65);
        df = select(vf, -vf, dot(vf, df) < 0.0);
        let cf = fx_sample(pf);

        pb = fx_mirror_uv(pb + db * step_uv);
        let pb_asp = vec2<f32>(pb.x * aspect, pb.y);
        let vb = ff_dir_at(pb_asp, field_freq, curl_drift, img_tan, tan_w0 * 0.65);
        db = select(vb, -vb, dot(vb, db) < 0.0);
        let cb = fx_sample(pb);

        col_acc = col_acc + (cf + cb) * w;
        col_w = col_w + 2.0 * w;
    }

    let brushed_rgb = col_acc / max(col_w, 1e-5);

    // 4. Purely analytic 8-step LIC brush-stroke integration (ZERO texture taps, analytical curl!).
    let grain_freq = clamp(ctx.density * 0.52, 26.0, 56.0) / scale_c;
    let lic_step = (0.0088 + 0.0056 * ctx.param_b) / scale_c;
    let seed_slide = select(vec2<f32>(0.0, 0.0), dir0 * (phase * 1.65 * m), motion_on);

    var lf = p0_asp;
    var ldf = dir0;
    var lb = p0_asp;
    var ldb = -dir0;

    let g0 = fx_vnoise2(p0_asp * grain_freq - seed_slide);
    var lic_acc = g0;
    var lic_w = 1.0;
    var pulse_acc = 0.0;

    for (var k = 1; k <= 4; k = k + 1) {
        let fk = f32(k);
        let wk = 0.5 + 0.5 * cos((fk / 5.0) * FX_PI);

        lf = lf + ldf * lic_step;
        let vlf = ff_dir_at(lf, field_freq, curl_drift, img_tan, tan_w0 * 0.55);
        ldf = select(vlf, -vlf, dot(vlf, ldf) < 0.0);
        let nf = fx_vnoise2(lf * grain_freq - seed_slide);

        lb = lb + ldb * lic_step;
        let vlb = ff_dir_at(lb, field_freq, curl_drift, img_tan, tan_w0 * 0.55);
        ldb = select(vlb, -vlb, dot(vlb, ldb) < 0.0);
        let nb_n = fx_vnoise2(lb * grain_freq - seed_slide);

        lic_acc = lic_acc + (nf + nb_n) * wk;
        if (motion_on) {
            let wf = 0.5 + 0.5 * sin(fk * 1.25 - phase * 3.4 + nf * FX_TAU);
            let wb = 0.5 + 0.5 * sin(-fk * 1.25 - phase * 3.4 + nb_n * FX_TAU);
            pulse_acc = pulse_acc + (wf * wf * nf + wb * wb * nb_n) * wk;
        }
        lic_w = lic_w + 2.0 * wk;
    }

    let lic_val = lic_acc / max(lic_w, 1e-5);
    let pulse_energy = select(0.0, clamp((pulse_acc / max(lic_w, 1e-5)) * 2.1 * m, 0.0, 1.0), motion_on);

    // Sculpt bold, silky directional paint ribbons separated by crisp dark valleys (Ref #63).
    let stroke_mask = fx_sstep(0.42, 0.60, lic_val);
    let crest_hi = fx_sstep(0.54, 0.68, lic_val);
    let valley_deep = 1.0 - fx_sstep(0.34, 0.50, lic_val);

    let exposed_base = fx_adaptive_exposure(mix(brushed_rgb, ctx.rgb, 0.16), mean_luma);
    let base_lum = fx_luma(exposed_base);
    let lab = fx_srgb_to_oklab(exposed_base);
    let vivid_stroke = fx_oklab_to_srgb(vec3<f32>(
        clamp(lab.x * (1.06 + 0.16 * ctx.param_b) + crest_hi * 0.08 + pulse_energy * 0.14, 0.0, 1.0),
        lab.y * 1.32,
        lab.z * 1.32
    ));

    // Crisp dark valleys in dark/midtones, refined dark brush grooves on bright skies/walls.
    let hi_bg = fx_sstep(0.64, 0.90, base_lum);
    let bg_keep = mix(0.18, 0.62, ctx.param_c);
    let valley_col = exposed_base * mix(bg_keep, 0.68, hi_bg) * (1.0 - valley_deep * mix(0.58, 0.32, hi_bg));

    let contour_glow = vivid_stroke * (fx_sstep(0.03, 0.16, edge) * 0.24 + pulse_energy * 0.30) * (0.55 + 0.65 * ctx.param_b);
    var out_col = mix(valley_col, vivid_stroke, stroke_mask * 0.92);
    out_col = fx_soft_shoulder(out_col + contour_glow * (0.45 + 0.55 * stroke_mask));

    let mono_col = ctx.tint * clamp(fx_luma(out_col) * 1.12, 0.0, 1.0);
    return clamp(mix(mono_col, out_col, ctx.color_mix), vec3<f32>(0.0), vec3<f32>(1.0));
}
