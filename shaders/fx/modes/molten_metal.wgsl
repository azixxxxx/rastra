// MIT - Rastra v2.4.0 FX Mode 79: `molten_metal` (Incandescent Planck Molten Metal & Basalt Crust)
// 6-tap denoised hex-ring normal reconstruction (7 taps chroma=0 / 9 taps chroma>0 <= 10),
// physical Planck black-body radiation (950K crimson -> 2400K magma -> 4800K white-gold)
// contrasted against cooled dark basalt slag, and sliders: FLOW (param_a), HEAT (param_b), SHINE (param_c).

fn mm_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn mm_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn mm_pow6(x: f32) -> f32 {
    let x2 = x * x;
    return x2 * x2 * x2;
}

// Physical Planck black-body chromaticity at R=650nm, G=550nm, B=450nm (950K crimson -> 2200K fiery orange -> 3800K gold).
fn mm_planck_rgb(t_norm: f32) -> vec3<f32> {
    let tn = clamp(t_norm, 0.0, 1.0);
    let temp_k = 950.0 + 2850.0 * (tn * tn);
    let xr = clamp(22135.0 / temp_k, 0.10, 52.0);
    let xg = clamp(26160.0 / temp_k, 0.10, 52.0);
    let xb = clamp(31973.0 / temp_k, 0.10, 52.0);
    let br = 0.434 / max(exp(xr) - 1.0, 1e-6);
    let bg = 1.000 / max(exp(xg) - 1.0, 1e-6);
    let bb = 2.727 / max(exp(xb) - 1.0, 1e-6);
    let pk = max(br, max(bg, bb));
    return clamp(vec3<f32>(br, bg, bb) / max(pk, 1e-24), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let r_px = (1.35 + 0.50 * ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.55, 1.85);
    let rad = vec2<f32>(r_px) * inv_res;

    // 6-tap isotropic hex ring (reuses ctx.rgb/ctx.luma -> 7/9 taps <= 10).
    let d0 = vec2<f32>(1.0, 0.0);
    let d1 = vec2<f32>(0.5, 0.8660254);
    let d2 = vec2<f32>(-0.5, 0.8660254);
    let d3 = vec2<f32>(-1.0, 0.0);
    let d4 = vec2<f32>(-0.5, -0.8660254);
    let d5 = vec2<f32>(0.5, -0.8660254);

    let l0 = ctx.luma;
    let l1 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d0 * rad)));
    let l2 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d1 * rad)));
    let l3 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d2 * rad)));
    let l4 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d3 * rad)));
    let l5 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d4 * rad)));
    let l6 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d5 * rad)));

    let l_mean = (l0 * 2.0 + l1 + l2 + l3 + l4 + l5 + l6) * 0.125;

    // Bilateral-damped hex gradient (eliminates 1px water/window noise while keeping razor contours).
    let df1 = l1 - l0;
    let df2 = l2 - l0;
    let df3 = l3 - l0;
    let df4 = l4 - l0;
    let df5 = l5 - l0;
    let df6 = l6 - l0;
    let w1 = 0.35 + 0.65 * exp(-df1 * df1 * 18.0);
    let w2 = 0.35 + 0.65 * exp(-df2 * df2 * 18.0);
    let w3 = 0.35 + 0.65 * exp(-df3 * df3 * 18.0);
    let w4 = 0.35 + 0.65 * exp(-df4 * df4 * 18.0);
    let w5 = 0.35 + 0.65 * exp(-df5 * df5 * 18.0);
    let w6 = 0.35 + 0.65 * exp(-df6 * df6 * 18.0);

    let g_raw = (d0 * (df1 * w1) + d1 * (df2 * w2) + d2 * (df3 * w3)
        + d3 * (df4 * w4) + d4 * (df5 * w5) + d5 * (df6 * w6)) * 0.33333334;
    let g_gain = clamp(0.34 / max(l_mean, 0.16), 1.0, 2.2);
    var g = g_raw * g_gain;
    let g_len = length(g);
    let g_cap = 0.55 + 0.65 * ctx.param_b;
    g = g * min(1.0, g_cap / max(g_len, 1e-5));

    let contour = fx_sstep(0.015, 0.14, g_len);
    let dg = fx_sstep(0.012, 0.075, l0);
    let dg_mean = fx_sstep(0.012, 0.085, l_mean);

    // Bit-exact static when ctx.motion == 0.0; smooth molten magma convection when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_view = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5);

    let flow_ph = select(0.0, phase * (0.48 + 0.90 * ctx.param_a) * ctx.motion, has_motion);
    let flow_scale = (2.1 + 2.2 * ctx.param_a) / clamp(ctx.scale, 0.5, 2.0);
    let p_flow = p_view * flow_scale + vec2<f32>(flow_ph * 0.52, -flow_ph * 0.38);
    let curl_f = fx_curl2(p_flow);
    let crust_n = fx_fbm(p_flow * 0.95 + curl_f * (0.42 + 0.26 * ctx.param_a));
    let ridge = clamp(1.0 - abs(crust_n * 2.0 - 1.0), 0.0, 1.0);
    let magma_vein = mm_pow6(ridge);

    // 3D molten metal surface normal sculpted by image contours + viscous liquid convection.
    let relief_k = 3.4 + 6.8 * ctx.param_b;
    let ripple_k = (0.08 + 0.22 * ctx.param_a) * (0.25 + 0.75 * contour);
    let n3 = mm_norm3(
        vec3<f32>(-(g.x * relief_k + curl_f.x * ripple_k), -(g.y * relief_k + curl_f.y * ripple_k), 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let v3 = mm_norm3(vec3<f32>(-p_view.x * 0.24, -p_view.y * 0.24, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let ndv = clamp(dot(n3, v3), 0.05, 1.0);
    let refl = mm_norm3(n3 * (2.0 * ndv) - v3, vec3<f32>(0.0, 0.0, 1.0));

    let om = 1.0 - ndv;
    let om2 = om * om;
    let fresnel = clamp(0.08 + 0.92 * (om2 * om2 * om), 0.0, 1.0);

    // Thermal field driven by subject luminance, sculpted edges, and magma fissures (HEAT param_b).
    let tone = clamp(l0 * 0.70 + l_mean * 0.30, 0.0, 1.0);
    let heat_thr = mix(0.56, 0.12, ctx.param_b);
    let core_hot = fx_sstep(heat_thr, heat_thr + 0.44, tone);
    let edge_hot = contour * (0.45 + 0.55 * ctx.param_b) * (0.22 + 0.78 * max(dg, dg_mean));
    let fissure_hot = magma_vein * (0.35 + 0.45 * ctx.param_b) * (0.12 + 0.88 * dg_mean);

    // Cooled basalt crust modulation breaks up large flat bright areas with dramatic dark slag plates!
    let crust_cool = fx_sstep(0.28, 0.72, crust_n) * (1.0 - magma_vein) * (0.52 - 0.20 * ctx.param_b);
    let temp_n = clamp(core_hot * (0.56 + 0.40 * ctx.param_b) + edge_hot * 0.65 + fissure_hot - crust_cool * 0.55, 0.0, 1.0);

    // Nonlinear fiery Planck emission: crimson/orange embers stay vividly luminous at mid-temperatures!
    let emis = clamp(temp_n * (0.36 + 0.92 * temp_n), 0.0, 1.25);
    let planck_col = mm_planck_rgb(temp_n) * emis * (0.72 + 0.66 * ctx.param_b);

    // Cooled dark volcanic basalt/bronze crust preserving crisp typography & deep midnight shadow floor.
    let slag_lo = vec3<f32>(0.015, 0.014, 0.016);
    let slag_hi = vec3<f32>(0.085, 0.072, 0.064);
    let slag_base = mix(slag_lo, slag_hi, fx_sstep(0.08, 0.85, tone) * (0.45 + 0.55 * ridge));
    let src_tint = ctx.rgb * (0.14 + 0.18 * tone) * ctx.color_mix;
    let crust_col = slag_base + src_tint * (0.35 + 0.65 * dg_mean);

    // Metallic bronze/gold studio reflection band + dual tight specular catchlights (SHINE param_c).
    let shine_k = 0.25 + 1.05 * ctx.param_c;
    let ry = clamp(refl.y + select(0.0, sin(phase * 0.90) * 0.18 * ctx.motion, has_motion), -1.0, 1.0);
    let env_band = fx_sstep(0.06, 0.48, ry) * (1.0 - fx_sstep(0.68, 0.95, ry));
    let alloy = mix(vec3<f32>(0.78, 0.74, 0.72), vec3<f32>(1.00, 0.80, 0.52), 0.45 + 0.40 * ctx.param_b);
    let dark_spec_gate = 0.08 + 0.92 * max(dg_mean, contour);
    let env_refl = alloy * (env_band * (0.18 + 0.44 * fresnel) * shine_k * dark_spec_gate);

    let light_ang = 0.78 + select(0.0, phase * 0.92 * ctx.motion, has_motion);
    let light1 = mm_norm3(vec3<f32>(cos(light_ang) * 0.74, sin(light_ang) * 0.36 + 0.52, 0.76), vec3<f32>(0.4, 0.6, 0.7));
    let h1 = mm_norm3(light1 + v3, vec3<f32>(0.0, 0.0, 1.0));
    let sp16 = mm_pow16(clamp(dot(n3, h1), 0.0, 1.0));
    let sp64 = sp16 * sp16 * sp16 * sp16;
    let spec_col = mix(vec3<f32>(1.0, 0.92, 0.78), vec3<f32>(1.0, 0.76, 0.42), 0.45);
    let spec = spec_col * (sp64 * 1.45 + sp16 * 0.22) * shine_k * dark_spec_gate;

    // Crisp micro-detail anchoring keeps text and fine lines legible across molten metal.
    let micro_d = clamp((l0 - l_mean) * 0.95, -0.22, 0.28);
    let col = crust_col + env_refl + planck_col * (0.82 + 0.28 * contour) + spec
        + alloy * (micro_d * (0.28 + 0.72 * dg_mean));

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
