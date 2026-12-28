// MIT - Rastra v2.4.0 FX Mode 98: `twirl` (Razor-Sharp Hypnotic Vortex Twirl)
// 5-tap Catmull-Rom bicubic vortex reconstruction with anti-ringing micro-clarity,
// true parametric FALL exponent (`param_c`), seamless fx_mirror_uv border safety,
// and optional tangential chroma dispersion (<= 7 taps, 0 pre-taps).
// Sliders: param_a = ANGLE, param_b = RADIUS, param_c = FALL.

fn twirl_rotate_uv(center: vec2<f32>, p: vec2<f32>, angle: f32, inv_aspect: f32) -> vec2<f32> {
    let ca = cos(angle);
    let sa = sin(angle);
    let pr = vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
    return fx_mirror_uv(center + vec2<f32>(pr.x * inv_aspect, pr.y));
}

fn twirl_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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
    let lo_b = mn - (mx - mn) * (0.24 * blur_k * dark_floor);
    let hi_b = mx + (mx - mn) * (0.24 * blur_k);
    let sharp = acc + (acc - nb_avg) * (clarity * blur_k);
    return clamp(clamp(sharp, lo_b, hi_b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 1e-4);

    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Smooth harmonic center orbit and twist breathing (strictly 0.0 when static).
    let orbit = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(ph * 0.90) * 0.042, (1.0 - cos(ph * 0.68)) * 0.028) * ctx.motion,
        has_motion
    );
    let center = vec2<f32>(0.5, 0.5) + orbit;

    let d_uv = ctx.uv - center;
    let p = vec2<f32>(d_uv.x * aspect, d_uv.y);
    let r = length(p);

    // Smooth generous vortex radius controlled by RADIUS (`param_b`).
    let r_pulse = select(1.0, 1.0 + sin(ph * 0.75) * 0.06 * ctx.motion, has_motion);
    let radius = clamp((0.72 + (ctx.param_b - 0.5) * 0.26) * clamp(ctx.scale, 0.5, 1.8), 0.34, 0.90) * r_pulse;

    // Anti-aliased center stabilization: zero radial derivative at r = 0.
    let r_aa = sqrt(r * r + 0.00035);
    let r_norm = clamp(r_aa / max(radius, 1e-4), 0.0, 1.0);
    let u = clamp(1.0 - r_norm, 0.0, 1.0);

    let edge_margin = min(min(ctx.uv.x, 1.0 - ctx.uv.x), min(ctx.uv.y, 1.0 - ctx.uv.y));
    let edge_guard = fx_sstep(0.0, 0.055, edge_margin);

    // FALL (`param_c`) controls radial falloff sharpness (0.0 = broad dome swirl, 0.5 = classic ~1.85, 1.0 = tight core).
    let fall_p = mix(0.80, 2.90, clamp(ctx.param_c, 0.0, 1.0));
    let falloff = fx_pow_safe(u, fall_p) * fx_sstep(0.0, 0.02, u) * edge_guard;

    // ANGLE (`param_a`) controls total vortex twist angle.
    let base_strength = 1.4 + ctx.param_a * 7.6;
    let breathe = select(
        0.0,
        (sin(ph * 1.25) * 1.45 + sin(ph * 0.58 + 0.8) * 0.55) * ctx.motion,
        has_motion
    );
    let spiral_ripple = select(
        0.0,
        sin(r_norm * 11.0 - ph * 2.4) * 0.26 * ctx.motion,
        has_motion
    );
    let angle = (base_strength + breathe + spiral_ripple) * falloff;
    let shear = clamp(falloff * (1.0 - falloff) * 4.0, 0.0, 1.0);

    // 5-tap Catmull-Rom bicubic rotated sample (eliminates tangential box-blur mush!).
    let uv_c = twirl_rotate_uv(center, p, angle, inv_aspect);
    let c_g = twirl_bicubic5(uv_c, tex_size, 0.22 + 0.08 * shear);
    var col = c_g;

    // Optional tangential prism dispersion (2 taps only when ctx.chroma > 0; <= 7 taps total).
    let disp_px = 2.0 * ctx.chroma * ctx.px_scale * shear;
    if (disp_px > 0.08) {
        let dtheta = disp_px / max(r * ctx.res.y, 8.0);
        let r_s = fx_sample(twirl_rotate_uv(center, p, angle + dtheta, inv_aspect)).r;
        let b_s = fx_sample(twirl_rotate_uv(center, p, angle - dtheta, inv_aspect)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Subtle tangential liquid sheen strictly gated above black floor.
    let theta = fx_atan2_safe(p.y, p.x);
    let swirl_band = 0.5 + 0.5 * sin(theta * 2.0 + angle * 1.35);
    let luma_g = fx_sstep(0.05, 0.48, fx_luma(col));
    let sheen_tint = mix(vec3<f32>(0.90, 0.96, 1.0), mix(vec3<f32>(1.0), ctx.tint, 0.45), ctx.color_mix);
    let sheen_gain = 0.08 * shear * (0.28 + 0.72 * swirl_band) * luma_g;

    let out_col = fx_soft_shoulder(col + sheen_tint * sheen_gain);
    let mono = ctx.tint * fx_luma(out_col);
    return clamp(mix(mono, out_col, clamp(ctx.color_mix, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}
