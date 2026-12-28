// MIT - Rastra v2.4.0 FX Mode 99: `zigzag` (Razor-Sharp Luminous Liquid-Ribbon ZigZag Wave)
// 5-tap Catmull-Rom bicubic reconstruction with anti-ringing clarity, wave-in-wave C-infinity
// oscillation, crisp crest specular without adaptive-exposure fog, and controlled Cauchy prism
// dispersion (<= 7 taps, 0 pre-taps).
// Sliders: param_a = AMP, param_b = FREQ, param_c = PRISM.

fn zigzag_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, clamp(ctx.motion, 0.0, 1.0), has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.45, 2.2);
    let freq = (8.5 + 8.5 * ctx.param_b) / scale_c;
    let amp = (0.018 + 0.042 * ctx.param_a) * clamp(scale_c, 0.6, 1.8);

    // Diagonal silky ribbon basis (unit-length orthogonal pair).
    let d_par = vec2<f32>(0.82, 0.57) * inverseSqrt(0.82 * 0.82 + 0.57 * 0.57);
    let d_perp = vec2<f32>(-d_par.y, d_par.x);

    // Wave-in-wave liquid-ribbon oscillation (C-infinity smooth across entire frame).
    let u_par = dot(p, d_par) * freq;
    let u_perp = dot(p, d_perp) * (freq * 1.35) - phase * 1.65 * m_amt;
    let inner_wave = sin(u_perp) * (1.10 + 0.90 * ctx.param_b);
    let zig_arg = u_par + inner_wave - phase * 1.10 * m_amt;

    let zig = sin(zig_arg);
    let dzig = cos(zig_arg);

    let off_p = (d_par * zig + d_perp * dzig * 0.34) * amp;
    let offset_uv = vec2<f32>(off_p.x / max(aspect, 0.5), off_p.y);
    let uv_base = fx_mirror_uv(ctx.uv + offset_uv);

    // 5-tap Catmull-Rom bicubic center sample (razor-sharp wavy lines & typography).
    let c_g = zigzag_bicubic5(uv_base, tex_size, 0.40);
    var col = c_g;

    // Controlled Cauchy prism dispersion concentrated on steep ribbon inflections (<= 7 taps total).
    let steep = clamp(abs(dzig), 0.0, 1.0);
    let prism_k = ctx.param_c * (0.45 + 1.55 * ctx.param_c);
    let disp_px = (2.20 * prism_k + 2.40 * ctx.chroma) * ctx.px_scale * (0.30 + 0.70 * steep);
    if (disp_px > 0.08) {
        let disp_dir = (d_par * disp_px) / ctx.res;
        let r_s = fx_sample(fx_mirror_uv(uv_base + disp_dir)).r;
        let b_s = fx_sample(fx_mirror_uv(uv_base - disp_dir)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Crisp luminous ribbon crest highlight & silk trough relief with pure black-floor protection.
    let ref_luma = fx_luma(col);
    let dark_gate = fx_sstep(0.04, 0.48, ref_luma);
    let crest = fx_sstep(0.55, 0.99, zig);
    let trough = fx_sstep(0.42, 0.98, -zig);

    let sheen_gate = dark_gate * (1.0 - 0.55 * fx_sstep(0.72, 0.96, ref_luma));
    let crest_tint = mix(vec3<f32>(0.90, 0.96, 1.0), col * 1.25, 0.55);
    let sheen = crest_tint * (crest * (0.08 + 0.06 * steep) * sheen_gate);
    let trough_tame = (1.0 - 0.52 * fx_sstep(0.68, 0.94, ref_luma)) * dark_gate;
    let trough_shade = 1.0 - trough * (0.07 + 0.05 * ctx.param_a) * trough_tame;

    col = col * trough_shade + sheen;
    let mono = ctx.tint * fx_luma(col);
    col = mix(mono, col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
