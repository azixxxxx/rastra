// MIT - Rastra v2.4.0 FX Mode 95: `shear` (Razor-Sharp Graphic Diagonal Oblique Slant Shear)
// 5-tap Catmull-Rom bicubic reconstruction with anti-ringing clarity, seamless fx_mirror_uv,
// subtle single-sine silk wave, and controlled directional prism dispersion (<= 7 taps, 0 pre-taps).
// Sliders: param_a = SLANT, param_b = WAVE, param_c = PRISM.

fn shear_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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
    let uv = ctx.uv;
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.5, 2.0);
    let base_slant = (0.24 + 0.38 * ctx.param_a) * scale_c;

    // Smooth kinetic slant oscillation & glide when animated (strictly 0 when static).
    let slant_mod = select(1.0, 1.0 + 0.32 * sin(ph * 1.15) * ctx.motion, has_motion);
    let slant = base_slant * slant_mod;
    let pan = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(ph * 0.85) * 0.055, cos(ph * 0.65) * 0.018) * ctx.motion,
        has_motion
    );

    // Primary sleek oblique diagonal shear + subtle single-sine silk wave controlled by WAVE (`param_b`).
    let silk_phase = uv.y * FX_TAU * 1.5 + select(0.0, ph * 1.45, has_motion);
    let silk = sin(silk_phase) * (0.015 * ctx.param_b);
    let shear_x = (uv.y - 0.5) * slant + silk + pan.x;
    let shear_y = (uv.x - 0.5) * slant * 0.24 + pan.y;
    let warped_uv = fx_mirror_uv(uv + vec2<f32>(shear_x, shear_y));

    // 5-tap Catmull-Rom bicubic lookup (crisp diagonals & typography).
    let c_g = shear_bicubic5(warped_uv, tex_size, 0.38);
    var out_col = c_g;

    // Controlled directional Cauchy dispersion along oblique shear axis (<= 7 taps total).
    let strain = clamp(abs(uv.y - 0.5) * 1.6 + abs(cos(silk_phase)) * 0.35 * ctx.param_b, 0.15, 1.0);
    let prism_k = ctx.param_c * (0.45 + 1.55 * ctx.param_c);
    let disp_px = (2.20 * prism_k + 2.40 * ctx.chroma) * ctx.px_scale * strain;
    if (disp_px > 0.08) {
        let shear_dir = fx_norm_safe(vec2<f32>(1.0, 0.24), vec2<f32>(1.0, 0.0));
        let disp_vec = (shear_dir * disp_px) / ctx.res;
        let r_s = fx_sample(fx_mirror_uv(warped_uv + disp_vec)).r;
        let b_s = fx_sample(fx_mirror_uv(warped_uv - disp_vec)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        out_col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Delicate oblique kinetic highlight sheen strictly gated above black floor.
    let sheen_band = 0.5 + 0.5 * cos((uv.x * 0.85 - uv.y * 0.52) * FX_TAU + select(0.0, ph * 1.2, has_motion));
    let lum = fx_luma(out_col);
    let sheen_amt = 0.04 * fx_sstep(0.45, 0.96, sheen_band) * fx_sstep(0.08, 0.60, lum);
    let sheen_tint = mix(vec3<f32>(0.96, 0.98, 1.0), mix(out_col, ctx.tint, 0.35), 0.5);
    out_col = out_col + sheen_tint * sheen_amt;

    let mono_col = ctx.tint * fx_luma(out_col);
    out_col = mix(mono_col, out_col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(fx_soft_shoulder(out_col), vec3<f32>(0.0), vec3<f32>(1.0));
}
