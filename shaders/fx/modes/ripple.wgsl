// MIT - Rastra v2.4.0 FX Mode 94: `ripple` (Razor-Sharp Physical Water Ripple Refraction & Caustics)
// 5-tap Catmull-Rom bicubic Snell refraction with zero milky adaptive-exposure fog,
// razor-crisp specular caustic crest highlights, controlled Cauchy dispersion (<= 7 taps, 0 pre-taps),
// and bit-exact static invariance at ctx.motion == 0.0.
// Sliders: param_a = FREQ, param_b = AMP, param_c = PRISM.

fn ripple_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
    let ts = max(tex_size, vec2<f32>(1.0, 1.0));
    let inv = vec2<f32>(1.0, 1.0) / ts;
    let sp = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * ts;
    let tc = floor(sp - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sp - tc;
    let f2 = f * f;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = vec2<f32>(1.0, 1.0) + f2 * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f2 * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let off12 = w2 / max(w12, vec2<f32>(1e-5, 1e-5));

    let p0 = (tc - vec2<f32>(1.0, 1.0)) * inv;
    let p3 = (tc + vec2<f32>(2.0, 2.0)) * inv;
    let p12 = (tc + off12) * inv;

    let c_tc = fx_sample(fx_mirror_uv(vec2<f32>(p12.x, p0.y)));
    let c_ml = fx_sample(fx_mirror_uv(vec2<f32>(p0.x, p12.y)));
    let c_mc = fx_sample(fx_mirror_uv(p12));
    let c_mr = fx_sample(fx_mirror_uv(vec2<f32>(p3.x, p12.y)));
    let c_bc = fx_sample(fx_mirror_uv(vec2<f32>(p12.x, p3.y)));

    let wt_tc = w12.x * w0.y;
    let wt_ml = w0.x * w12.y;
    let wt_mc = w12.x * w12.y;
    let wt_mr = w3.x * w12.y;
    let wt_bc = w12.x * w3.y;
    let w_sum = max(wt_tc + wt_ml + wt_mc + wt_mr + wt_bc, 1e-5);
    let acc = (c_tc * wt_tc + c_ml * wt_ml + c_mc * wt_mc + c_mr * wt_mr + c_bc * wt_bc) / w_sum;

    let nb_avg = (c_tc + c_ml + c_mr + c_bc) * 0.25;
    let mn = min(c_mc, min(min(c_tc, c_bc), min(c_ml, c_mr)));
    let mx = max(c_mc, max(max(c_tc, c_bc), max(c_ml, c_mr)));
    let subpx = 4.0 * f * (vec2<f32>(1.0, 1.0) - f);
    let blur_k = max(subpx.x, subpx.y);
    let dark_floor = vec3<f32>(
        fx_sstep(0.04, 0.16, mn.r),
        fx_sstep(0.04, 0.16, mn.g),
        fx_sstep(0.04, 0.16, mn.b)
    );
    let lo_b = mn - (mx - mn) * (0.26 * blur_k * dark_floor);
    let hi_b = mx + (mx - mn) * (0.26 * blur_k);
    let sharp = acc + (acc - nb_avg) * (clarity * blur_k);
    return clamp(clamp(sharp, lo_b, hi_b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let center_aspect = vec2<f32>(0.5 * aspect, 0.5);

    // 100% bit-exact static when ctx.motion == 0.0; smooth outward propagation when > 0.
    let has_motion = ctx.motion > 0.0001;
    let motion_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_phase = select(0.0, motion_phase * (2.8 + 1.4 * ctx.motion), has_motion);

    let d = p_aspect - center_aspect;
    let r = sqrt(dot(d, d) + 0.00012);
    let dir = d / r;

    let freq = (12.0 + 14.0 * ctx.param_a) / clamp(ctx.scale, 0.40, 2.20);
    let damp = 1.12;
    let env = exp(-damp * r);
    let u = freq * r - wave_phase + 0.65;
    let s1 = sin(u);
    let c1 = cos(u);
    let s2 = sin(u * 2.0);
    let c2 = cos(u * 2.0);

    // Sculpted asymmetric Stokes-like concentric water wave + analytical 1st/2nd derivatives.
    var h = env * (s1 + 0.18 * s2);
    var dh_dr = env * (freq * (c1 + 0.36 * c2) - damp * (s1 + 0.18 * s2));
    // Positive crest curvature (-d2h/du2 = s1 + 0.72*s2) drives optical caustic focusing on wave crests.
    let d2h_focus = env * clamp(s1 + 0.72 * s2, 0.0, 1.6);

    // Optional gentle secondary harmonic echo when AMP > 0.65.
    if (ctx.param_b > 0.65) {
        let echo_w = fx_sstep(0.65, 1.0, ctx.param_b) * 0.32;
        let d2 = p_aspect - vec2<f32>(0.68 * aspect, 0.64);
        let r2 = sqrt(dot(d2, d2) + 0.0002);
        let env2 = echo_w * exp(-1.65 * r2);
        let u2 = freq * 1.25 * r2 - wave_phase * 1.15 + 2.1;
        h = h + env2 * sin(u2);
        dh_dr = dh_dr + env2 * (freq * 1.25 * cos(u2) - 1.65 * sin(u2)) * dot(dir, d2 / r2);
    }

    // C-infinity soft normal saturation (zero kink ring, |n_2d| < 0.90).
    let slope_scale = (0.036 + 0.046 * ctx.param_b) * clamp(0.85 + 0.25 * ctx.px_scale, 0.85, 1.40);
    let raw_n2 = -dir * (dh_dr * slope_scale);
    let n2_len2 = dot(raw_n2, raw_n2);
    let n_2d = raw_n2 * (0.90 * inverseSqrt(n2_len2 + 0.81));
    let nz = sqrt(max(1.0 - dot(n_2d, n_2d), 0.10));
    let normal = vec3<f32>(n_2d.x, n_2d.y, nz);

    // Physical Snell refraction offset with 5-tap Catmull-Rom bicubic fetch.
    let ior = mix(1.30, 1.78, ctx.param_b);
    let eta = 1.0 / ior;
    let ct = sqrt(max(0.0, 1.0 - eta * eta * dot(n_2d, n_2d)));
    let bend = max(0.0, ct - eta * nz);
    let refr_px = mix(14.0, 38.0, ctx.param_b) * ctx.px_scale;
    let off_uv = (n_2d * (refr_px * bend)) / ctx.res;
    let uv_refr = fx_mirror_uv(ctx.uv - off_uv);

    let c_g = ripple_bicubic5(uv_refr, tex_size, 0.38);
    var col = c_g;

    // Controlled Cauchy prism dispersion along steep wave slopes (<= 7 taps total).
    let slope_w = clamp(sqrt(n2_len2) * 0.85, 0.0, 1.0);
    let prism_k = ctx.param_c * (0.45 + 1.55 * ctx.param_c);
    let disp_px = (2.40 * prism_k + 2.40 * ctx.chroma) * ctx.px_scale * slope_w;
    if (disp_px > 0.08) {
        let disp_dir = fx_norm_safe(n_2d, vec2<f32>(1.0, 0.0));
        let disp_uv = (disp_dir * disp_px) / ctx.res;
        let r_s = fx_sample(fx_mirror_uv(uv_refr + disp_uv)).r;
        let b_s = fx_sample(fx_mirror_uv(uv_refr - disp_uv)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Razor-sharp lit-side specular caustic ridges + deep obsidian black-floor preservation.
    let refr_luma = fx_luma(col);
    let dark_guard = fx_sstep(0.035, 0.42, refr_luma);

    let light_raw = vec3<f32>(-0.46, -0.58, 0.67);
    let light_dir = light_raw * inverseSqrt(max(dot(light_raw, light_raw), 1e-6));
    let half_raw = light_dir + vec3<f32>(0.0, 0.0, 1.0);
    let half_vec = half_raw * inverseSqrt(max(dot(half_raw, half_raw), 1e-6));
    let ndh = max(dot(normal, half_vec), 0.0);

    let spec_ridge = fx_pow_safe(ndh, 96.0);
    let fresnel_glint = fx_pow_safe(clamp(1.0 - nz, 0.0, 1.0), 4.5);
    let caustic_ridge = fx_pow_safe(clamp(d2h_focus * 0.62, 0.0, 1.0), 2.4) * (0.35 + 0.65 * fx_sstep(0.20, 0.85, ndh));

    let crest = clamp(h * 0.95, 0.0, 1.0);
    let trough = clamp(-h * 0.85, 0.0, 1.0);
    let relief_gain = 1.0 + (crest * 0.08 - trough * 0.11) * dark_guard;

    let spec_tint = mix(vec3<f32>(0.93, 0.98, 1.0), col * 1.25 + vec3<f32>(0.12), 0.35);
    let spec_energy = (spec_ridge * 0.58 + caustic_ridge * 0.16 + fresnel_glint * 0.12) * dark_guard;

    let water_col = fx_soft_shoulder(col * relief_gain + spec_tint * spec_energy);
    let mono_col = ctx.tint * fx_luma(water_col);
    let out_col = fx_mix_oklab(mono_col, water_col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
