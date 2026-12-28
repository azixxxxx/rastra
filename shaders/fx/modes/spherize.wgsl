// MIT - Rastra v2.4.0 FX Mode 97: `spherize` (Razor-Sharp Full-Frame Convex Crystal Dome Lens)
// 5-tap Catmull-Rom bicubic dome magnification with anti-ringing clarity, zero adaptive-exposure
// fog, controlled Cauchy shoulder dispersion (<= 7 taps, 0 pre-taps), and obsidian dark floor.
// Sliders: param_a = POWER, param_b = RADIUS, param_c = PRISM.

fn spherize_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Smooth Lissajous lens glide & convex breathing when motion > 0; bit-exact static at 0.
    let drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(
            sin(ph * 0.72) * 0.10 + cos(ph * 0.44) * 0.035,
            cos(ph * 0.56) * 0.075 + sin(ph * 0.38) * 0.025
        ) * m,
        has_motion
    );
    let center = vec2<f32>(0.5, 0.5) + drift;
    let breathe = select(0.0, sin(ph * 0.96) * 0.16 * m, has_motion);
    let rad_pulse = select(0.0, cos(ph * 0.64) * 0.06 * m, has_motion);

    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 1e-4);

    let rel = ctx.uv - center;
    let p = vec2<f32>(rel.x * aspect, rel.y);
    let dist = length(p);
    let dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));

    let radius = clamp((0.68 + 0.36 * ctx.param_b) * clamp(ctx.scale, 0.55, 1.75) * (1.0 + rad_pulse), 0.45, 1.25);
    let bulge = clamp((0.72 + 0.44 * ctx.param_a) * (1.0 + breathe), 0.18, 1.22);

    let rn = dist / max(radius, 0.001);
    let rn_c = clamp(rn, 0.0, 1.0);
    let dome_blend = 1.0 - fx_sstep(0.45, 1.08, rn);

    // Aspect-corrected convex dome projection.
    let sin_curve = sin(rn_c * (FX_PI * 0.5));
    let asin_curve = (2.0 / FX_PI) * fx_asin_safe(rn_c * 0.992);
    let r_convex = mix(rn_c * sin_curve, asin_curve, 0.64);
    let r_warped = mix(rn, r_convex, clamp(bulge * 0.88, 0.0, 0.96) * dome_blend);

    let p_warped = dir * (r_warped * radius);
    let uv_base = fx_mirror_uv(center + vec2<f32>(p_warped.x * inv_aspect, p_warped.y));

    // 5-tap Catmull-Rom bicubic center sample (extra clarity in magnified dome crown).
    let crown_clarity = 0.34 + 0.08 * dome_blend * (1.0 - rn_c);
    let c_g = spherize_bicubic5(uv_base, tex_size, crown_clarity);
    var col = c_g;

    // Controlled radial Cauchy dispersion along curved dome shoulder (<= 7 taps total).
    let shoulder = fx_sstep(0.28, 0.92, rn_c) * dome_blend;
    let prism_k = ctx.param_c * (0.45 + 1.55 * ctx.param_c);
    let disp_px = (3.80 * prism_k + 2.80 * ctx.chroma) * ctx.px_scale * shoulder * clamp(bulge, 0.5, 1.2);
    if (disp_px > 0.08) {
        let disp_vec = (dir * disp_px) / ctx.res;
        let r_s = fx_sample(fx_mirror_uv(uv_base - disp_vec)).r;
        let b_s = fx_sample(fx_mirror_uv(uv_base + disp_vec)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Subtle convex dome specular sheen strictly gated above black floor (no milky sky wash).
    let nz = sqrt(max(1.0 - rn_c * rn_c * 0.82, 0.18));
    let n3_raw = vec3<f32>(dir.x * rn_c * 0.72, dir.y * rn_c * 0.72, nz);
    let n3 = n3_raw * inverseSqrt(max(dot(n3_raw, n3_raw), 1e-6));
    let l_raw = vec3<f32>(-0.46, -0.56, 0.69);
    let l_key = l_raw * inverseSqrt(max(dot(l_raw, l_raw), 1e-6));
    let h_raw = l_key + vec3<f32>(0.0, 0.0, 1.0);
    let h_key = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-6));

    let col_lum = fx_luma(col);
    let dark_gate = fx_sstep(0.04, 0.48, col_lum);
    let spec_broad = fx_pow_safe(clamp(dot(n3, h_key), 0.0, 1.0), 22.0) * 0.065 * dome_blend * dark_gate;

    let dome_pop = mix(col, clamp((col - vec3<f32>(0.5)) * 1.05 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0)), dome_blend * 0.45 * dark_gate);
    let sheen_col = mix(vec3<f32>(0.96, 0.985, 1.0), col + vec3<f32>(0.22), 0.35);
    let out_col = fx_soft_shoulder(dome_pop + sheen_col * spec_broad);

    let mono = ctx.tint * fx_luma(out_col);
    return clamp(fx_mix_oklab(mono, out_col, clamp(ctx.color_mix, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}
