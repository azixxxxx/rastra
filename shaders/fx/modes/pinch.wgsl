// MIT - Rastra v2.4.0 FX Mode 92: `pinch` (Razor-Sharp C-infinity Optical Gravity-Well Pinch)
// 5-tap Catmull-Rom bicubic reconstruction with zero-extra-tap anti-ringing micro-clarity,
// C-infinity Gaussian pinch curve, controlled Cauchy radial dispersion (<= 7 taps, 0 pre-taps),
// and obsidian dark-floor preservation.
// Sliders: param_a = AMOUNT, param_b = RADIUS, param_c = PRISM.

fn pinch_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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
    let aspect_v = vec2<f32>(aspect, 1.0);

    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let orbit = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 1.15) * 0.14, cos(phase * 0.85) * 0.10) * ctx.motion,
        has_motion
    );
    let center = vec2<f32>(0.5, 0.5) + orbit;
    let k_mod = select(1.0, 1.0 + 0.36 * sin(phase * 1.45) * ctx.motion, has_motion);
    let k = (0.56 + 0.88 * ctx.param_a) * k_mod;

    let radius = clamp((0.56 + 0.28 * ctx.param_b) * clamp(ctx.scale, 0.5, 1.8), 0.32, 1.05);
    let delta = (ctx.uv - center) * aspect_v;
    let r = length(delta);
    let dir = fx_norm_safe(delta, vec2<f32>(1.0, 0.0));

    // Unified C-infinity smooth pinch curve: zero center shelf, zero outer ring kink.
    let rn = r / max(radius, 0.001);
    let falloff = exp(-2.6 * rn * rn);
    let r_src = r * (1.0 + k * falloff);
    let uv_warped = fx_mirror_uv(center + (dir * r_src) / aspect_v);

    // 5-tap Catmull-Rom bicubic center sample with sub-pixel micro-clarity.
    let c_g = pinch_bicubic5(uv_warped, tex_size, 0.36 + 0.10 * clamp(falloff, 0.0, 1.0));
    var col = c_g;

    // Controlled Cauchy radial prism dispersion (0 at PRISM=0, crisp optical micro-fringe at 0.5, bold at 1.0).
    let slope = clamp(k * rn * 2.1 * falloff, 0.0, 1.0);
    let prism_k = ctx.param_c * (0.45 + 1.55 * ctx.param_c);
    let disp_px = (2.80 * prism_k + 2.40 * ctx.chroma) * ctx.px_scale * slope;
    if (disp_px > 0.08) {
        let disp_uv = (dir * disp_px) / ctx.res;
        let r_s = fx_sample(fx_mirror_uv(uv_warped + disp_uv)).r;
        let b_s = fx_sample(fx_mirror_uv(uv_warped - disp_uv)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Subtle concave optical sheen strictly gated by scene luminance (obsidian black stays 0.0).
    let tilt = slope * 0.58;
    let n3_raw = vec3<f32>(-dir.x * tilt, -dir.y * tilt, 1.0);
    let n3 = n3_raw * inverseSqrt(max(dot(n3_raw, n3_raw), 1e-6));
    let h1_raw = vec3<f32>(-0.46, -0.56, 1.68);
    let h1 = h1_raw * inverseSqrt(max(dot(h1_raw, h1_raw), 1e-6));
    let ndh = max(dot(n3, h1), 0.0);
    let ndh2 = ndh * ndh;
    let ndh4 = ndh2 * ndh2;
    let ndh16 = ndh4 * ndh4 * ndh4 * ndh4;
    let om = clamp(1.0 - n3.z, 0.0, 1.0);
    let rim = om * om * falloff;

    let col_lum = fx_luma(col);
    let sheen_gate = fx_sstep(0.05, 0.45, col_lum);
    let sheen_strength = (0.06 + 0.08 * ctx.param_a) * sheen_gate;
    let sheen_tint = mix(vec3<f32>(0.90, 0.96, 1.0), mix(vec3<f32>(1.0), ctx.tint, 0.45), 0.5);
    let well_depth = 1.0 - 0.05 * falloff * sheen_gate;

    col = fx_soft_shoulder(col * well_depth + sheen_tint * ((ndh16 * 0.55 + rim * 0.35) * sheen_strength * slope));
    let mono = ctx.tint * fx_luma(col);
    col = mix(mono, col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
