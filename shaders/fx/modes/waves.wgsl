// MIT - Rastra v2.4.0 FX Mode 83: `waves` (Crystal-Clear Fluid Surface Waves & Organic Caustic Mesh)
// Jimenez 5-tap Catmull-Rom bicubic refraction (`FX_MODE_NEEDS_CTX_RGB = false` -> 5 taps chroma=0 / 7 taps chroma>0 <= 10),
// 3-train balanced organic wave interference + cellular sunlit caustic mesh (zero straight scratch lines!),
// full AMP displacement range, crisp dark-scene moonlight glints without sky haze,
// and sliders: AMP (param_a), FREQ (param_b), CREST (param_c).

fn waves_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn waves_pow64(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    let x32 = x16 * x16;
    return x32 * x32;
}

// 5-tap Catmull-Rom bicubic filter (exact DC gain = 1.0, razor-sharp wave refraction, 5 fx_sample calls).
fn waves_bicubic5(uv: vec2<f32>, res: vec2<f32>) -> vec3<f32> {
    let inv = vec2<f32>(1.0, 1.0) / res;
    let sample_pos = uv * res;
    let tc = floor(sample_pos - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sample_pos - tc;
    let f2 = f * f;
    let f3 = f2 * f;

    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + vec2<f32>(1.0, 1.0);
    let w3 = 0.5 * (f3 - f2);
    let w2 = vec2<f32>(1.0, 1.0) - w0 - w1 - w3;
    let w12 = w1 + w2;

    let tc0 = (tc - vec2<f32>(1.0, 1.0)) * inv;
    let tc3 = (tc + vec2<f32>(2.0, 2.0)) * inv;
    let tc12 = (tc + w2 / max(w12, vec2<f32>(1e-5, 1e-5))) * inv;

    let wt_c = w12.x * w12.y;
    let wt_l = w0.x * w12.y;
    let wt_r = w3.x * w12.y;
    let wt_u = w12.x * w0.y;
    let wt_d = w12.x * w3.y;
    let wt_sum = max(wt_c + wt_l + wt_r + wt_u + wt_d, 1e-5);

    let c_cc = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc12.y)));
    let c_l = fx_sample(fx_mirror_uv(vec2<f32>(tc0.x, tc12.y)));
    let c_r = fx_sample(fx_mirror_uv(vec2<f32>(tc3.x, tc12.y)));
    let c_u = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc0.y)));
    let c_d = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc3.y)));
    let bic = (c_cc * wt_c + c_l * wt_l + c_r * wt_r + c_u * wt_u + c_d * wt_d) / wt_sum;
    let ring_avg = (c_l + c_r + c_u + c_d) * 0.25;
    // Micro-clarity restores razor-sharp edges under fluid sub-pixel wave refraction (0 extra taps).
    return clamp(bic + (c_cc - ring_avg) * 0.28, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);

    // Bit-exact static when ctx.motion == 0.0; crisp flowing water surface when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);

    let scale_c = clamp(ctx.scale, 0.45, 2.2);
    let freq = (5.0 + 8.5 * ctx.param_b) / scale_c;

    // Organic curl-warped phase field breaks straight lines into genuine fluid cellular waves!
    let drift = vec2<f32>(phase * 0.22, -phase * 0.16) * m_amt;
    let curl_w = fx_curl2(p * 1.95 + drift + vec2<f32>(3.1, 7.4));
    let p_org = p + curl_w * 0.14;

    // 3 balanced non-orthogonal wave trains (0.48 / 0.34 / 0.18) -> organic cellular liquid caustic network!
    let d1 = vec2<f32>(0.8480, 0.5299);
    let d2 = vec2<f32>(-0.4695, 0.8829);
    let d3 = vec2<f32>(0.2419, -0.9703);

    let th1 = (p_org.x * d1.x + p_org.y * d1.y) * freq - phase * 2.25 * m_amt;
    let th2 = (p_org.x * d2.x + p_org.y * d2.y) * (freq * 1.24) - phase * 1.75 * m_amt + 1.1;
    let th3 = (p_org.x * d3.x + p_org.y * d3.y) * (freq * 1.62) - phase * 1.35 * m_amt + 2.4;

    let h1 = sin(th1) + 0.18 * sin(2.0 * th1 + 0.35);
    let dh1 = cos(th1) + 0.36 * cos(2.0 * th1 + 0.35);
    let d2h1 = -sin(th1) - 0.72 * sin(2.0 * th1 + 0.35);

    let h2 = sin(th2);
    let dh2 = cos(th2);
    let d2h2 = -sin(th2);

    let h3 = sin(th3);
    let dh3 = cos(th3);
    let d2h3 = -sin(th3);

    let height = h1 * 0.48 + h2 * 0.34 + h3 * 0.18;
    let grad = d1 * (dh1 * 0.48) + d2 * (dh2 * 0.40) + d3 * (dh3 * 0.24);
    // Cellular caustic convergence where multiple wave trains focus light into organic webs.
    let curv = clamp((-d2h1 * 0.44 - d2h2 * 0.36 - d2h3 * 0.20) * 0.52 + 0.48, 0.0, 1.0);
    let c2 = curv * curv;
    let caustic = c2 * c2 * c2;

    // Expressive crystal-sharp Catmull-Rom bicubic refraction (AMP param_a: ~4px default at 720p, ~7px max).
    let slope_uv = vec2<f32>(grad.x / max(aspect, 0.5), grad.y);
    let bend_px = (1.6 + 8.8 * ctx.param_a) * ctx.px_scale;
    let refr_uv = fx_mirror_uv(ctx.uv + slope_uv * (bend_px / res));

    // 5 taps (chroma=0) / 7 taps (chroma>0) <= 10.
    var ref_col = waves_bicubic5(refr_uv, res);
    if (ctx.chroma > 0.0001) {
        let dir_c = fx_norm_safe(slope_uv, vec2<f32>(1.0, 0.0));
        let off_c = dir_c * ((1.2 + 2.6 * ctx.chroma) * ctx.px_scale) / res;
        let cr = fx_sample(fx_mirror_uv(refr_uv + off_c)).r;
        let cb = fx_sample(fx_mirror_uv(refr_uv - off_c)).b;
        ref_col = vec3<f32>(cr, ref_col.g, cb);
    }

    let ref_luma = fx_luma(ref_col);
    let dg = fx_sstep(0.020, 0.095, ref_luma);
    let bright_gate = 0.02 + 0.98 * fx_sstep(0.04, 0.36, ref_luma);
    let hi_tame = 1.0 - 0.52 * fx_sstep(0.72, 0.96, ref_luma);

    // 3D fluid surface normal, Fresnel, and organic sunlit/moonlit crest sparkles (CREST param_c).
    let tilt = 0.78 + 1.55 * ctx.param_a;
    let n3 = waves_norm3(vec3<f32>(-grad.x * tilt, -grad.y * tilt, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let v3 = waves_norm3(vec3<f32>((0.5 - ctx.uv.x) * 0.24, (0.5 - ctx.uv.y) * 0.24, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let ndv = clamp(dot(n3, v3), 0.05, 1.0);
    let om = 1.0 - ndv;
    let om2 = om * om;
    let fresnel = clamp(0.04 + 0.96 * (om2 * om2 * om), 0.0, 1.0);

    let h_key = waves_norm3(vec3<f32>(0.28, -0.36, 1.80), vec3<f32>(0.0, 0.0, 1.0));
    let ndh = clamp(dot(n3, h_key), 0.0, 1.0);
    let spec64 = waves_pow64(ndh);

    let crest = fx_sstep(0.35, 0.95, height);
    let trough = fx_sstep(0.30, 0.95, -height);
    let crest_k = 0.16 + 0.96 * ctx.param_c;

    // Organic cellular caustics + crisp Fresnel crest glints (strictly dark-guarded on pitch-black sky!).
    let relief = 1.0 - 0.085 * trough * hi_tame + 0.065 * crest * bright_gate * hi_tame;
    let caustic_tint = mix(vec3<f32>(0.84, 0.96, 1.0), vec3<f32>(1.0, 0.97, 0.90), 0.35 + 0.35 * ref_luma);
    let caustic_add = ref_col * (caustic * 0.34 * crest_k * bright_gate * hi_tame);
    let spec_add = caustic_tint * (spec64 * 1.35) * crest_k * bright_gate * hi_tame * dg * (0.38 + 0.62 * fresnel);

    let lit = ref_col * relief + caustic_add + spec_add;
    let out_col = mix(ref_col, lit, 0.45 + 0.55 * ctx.color_mix);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.35)));
}
