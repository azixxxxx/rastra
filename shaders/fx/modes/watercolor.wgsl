// MIT - Rastra v2.3.0 FX Mode 82: `watercolor`
// Luminous airy cel-watercolor wash islands on cold-press cotton paper (`fx_paper_substrate`):
// 8-tap rotated-ring bilateral wash (`<= 8` mode taps, cut from 18!), bright bare-paper
// highlight reserves, organic cel-wash pools, bold capillary dried wet-edge rings, bit-exact static.

struct WcWashAcc {
    wash_acc: vec3<f32>,
    wash_w: f32,
    outer_acc: vec3<f32>,
    luma_acc: f32,
};

fn wc_wash_tap(
    acc: WcWashAcc,
    wuv: vec2<f32>,
    off: vec2<f32>,
    c0: vec3<f32>,
    spatial_w: f32,
    outer_w: f32
) -> WcWashAcc {
    let sc = fx_sample(fx_mirror_uv(wuv + off));
    let diff = sc - c0;
    let w = spatial_w * exp(-dot(diff, diff) * 8.0);
    return WcWashAcc(
        acc.wash_acc + sc * w,
        acc.wash_w + w,
        acc.outer_acc + sc * outer_w,
        acc.luma_acc + fx_luma(sc)
    );
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let tex_scale = clamp(0.85 + 0.45 * ctx.scale, 0.5, 2.2);

    let wet_amt = 0.78 + 0.68 * ctx.param_a;
    let tooth_amt = 0.60 + 0.75 * ctx.param_b;
    let lift_amt = 0.55 + 0.70 * ctx.param_c;

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    var eddy_uv = vec2<f32>(0.0, 0.0);
    var pool_shift = vec2<f32>(0.0, 0.0);
    var wash_bloom_wave = 0.0;
    var rim_bleed_pulse = 0.0;
    if (m > 0.0) {
        let curl = fx_curl2(p_aspect * 2.1 + vec2<f32>(phase * 0.34, -phase * 0.25));
        let flow_a = fx_vnoise2(p_aspect * 2.6 + vec2<f32>(phase * 0.38, -phase * 0.27));
        let bleed_wave = sin(phase * 1.55 + flow_a * 4.8 + p_aspect.x * 2.4 - p_aspect.y * 1.7);
        eddy_uv = (curl * 0.0085 + vec2<f32>(flow_a - 0.5, 0.5 - flow_a) * 0.0088) * m;
        pool_shift = vec2<f32>(phase * 0.44, phase * 0.30) * m;
        wash_bloom_wave = ((flow_a - 0.5) * 1.50 + bleed_wave * 0.55) * (0.48 * m);
        rim_bleed_pulse = (0.5 + 0.5 * bleed_wave) * (0.78 * m);
    }

    // Organic hand-painted wet-edge UV wobble (2 noise ops).
    let wob = vec2<f32>(
        fx_vnoise2(p_aspect * (6.0 * tex_scale) + vec2<f32>(1.7, 3.3) + pool_shift * 0.55) - 0.5,
        fx_vnoise2(p_aspect * (6.0 * tex_scale) + vec2<f32>(9.4, 6.1) - pool_shift * 0.45) - 0.5
    );
    let px_step = vec2<f32>(max(1.0, ctx.px_scale)) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let wuv = fx_mirror_uv(ctx.uv + wob * (6.8 * wet_amt) * px_step + eddy_uv);

    // 8 mode taps total: c0 + 7 unrolled rotated-ring bilateral wash taps (zero local arrays).
    let c0 = fx_sample(wuv);
    let r1 = px_step * (4.2 * wet_amt);
    let r2 = px_step * (9.2 * wet_amt);
    var wa = WcWashAcc(c0 * 1.15, 1.15, vec3<f32>(0.0, 0.0, 0.0), fx_luma(c0));
    wa = wc_wash_tap(wa, wuv, vec2<f32>(r1.x, 0.0), c0, 1.0, 0.0);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(-r1.x * 0.5, r1.y * 0.8660254), c0, 1.0, 0.0);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(-r1.x * 0.5, -r1.y * 0.8660254), c0, 1.0, 0.0);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(r2.x * 0.7071068, r2.y * 0.7071068), c0, 0.70, 0.25);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(-r2.x * 0.7071068, r2.y * 0.7071068), c0, 0.70, 0.25);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(-r2.x * 0.7071068, -r2.y * 0.7071068), c0, 0.70, 0.25);
    wa = wc_wash_tap(wa, wuv, vec2<f32>(r2.x * 0.7071068, -r2.y * 0.7071068), c0, 0.70, 0.25);

    let wash_rgb = clamp(wa.wash_acc / max(wa.wash_w, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
    let mean_luma = wa.luma_acc * 0.125;
    let bleed_diff = length(wash_rgb - wa.outer_acc);
    let local_edge = length(wash_rgb - c0) + bleed_diff;

    // Adaptive exposure + bold cel-watercolor wash island simplification in Oklab.
    let exp_wash = fx_adaptive_exposure(wash_rgb, mean_luma);
    let lab = fx_srgb_to_oklab(exp_wash);

    // Organic blotch modulation makes smooth gradients settle into distinct hand-painted wash islands.
    let blotch = fx_fbm(p_aspect * (3.6 * tex_scale) + vec2<f32>(6.7, 14.2) + pool_shift * 0.75);
    let bands = mix(3.2, 4.6, 1.0 - ctx.param_a * 0.5);
    let l_jittered = clamp(lab.x + (blotch - 0.5) * 0.10, 0.0, 1.0);
    let l_scaled = l_jittered * bands;
    let l_fl = floor(l_scaled);
    let l_soft = (l_fl + fx_sstep(0.36, 0.64, l_scaled - l_fl)) / bands;
    let l_pooled = mix(lab.x, l_soft, 0.68 + 0.22 * ctx.param_a);

    let l_floor = 0.28 + 0.10 * lift_amt;
    let l_lifted = clamp(mix(l_floor, 0.99, fx_pow_safe(clamp(l_pooled, 0.0, 1.0), 0.76)), 0.26, 0.99);
    let chroma_gain = (1.30 + 0.28 * ctx.param_a) * (0.45 + 0.55 * ctx.color_mix);
    let pool_rgb = fx_oklab_to_srgb(vec3<f32>(l_lifted, lab.y * chroma_gain, lab.z * chroma_gain));

    // Translucent ultramarine / Payne's-slate wash in deep shadows.
    let wash_luma = fx_luma(exp_wash);
    let ultramarine = vec3<f32>(0.20, 0.38, 0.68);
    let paynes_slate = vec3<f32>(0.28, 0.36, 0.48);
    let shadow_pigment = fx_mix_oklab(ultramarine, paynes_slate, clamp(0.35 + (blotch - 0.5) * 0.80, 0.0, 1.0));
    let dark_mask = 1.0 - fx_sstep(0.05, 0.40, wash_luma);
    let pigment_rgb = fx_mix_oklab(pool_rgb, shadow_pigment, dark_mask * (0.52 + 0.16 * (1.0 - ctx.color_mix)));

    // Textured cold-press cotton paper via shared `fx_paper_substrate`.
    let paper_base = mix(vec3<f32>(0.972, 0.956, 0.916), vec3<f32>(0.984, 0.960, 0.896), clamp(0.25 + 0.55 * ctx.param_c, 0.0, 1.0));
    let paper_lit = fx_paper_substrate(ctx.uv, paper_base, clamp(0.52 + 0.42 * ctx.param_b, 0.0, 1.0));

    // Generous bare-paper highlight reserve + organic wet-on-wet pigment pooling!
    let hi_reserve = fx_sstep(0.66, 0.88, wash_luma + (blotch - 0.5) * 0.10);
    let wash_density = clamp(0.84 + (blotch - 0.5) * 0.46 + wash_bloom_wave, 0.42, 1.22);
    let base_coverage = clamp((1.0 - hi_reserve * 0.94) * (0.74 + 0.24 * wash_density), 0.04, 0.93);
    var col = paper_lit * mix(vec3<f32>(1.0), pigment_rgb, base_coverage);

    let vivid = clamp(
        max(exp_wash.r, max(exp_wash.g, exp_wash.b)) - min(exp_wash.r, min(exp_wash.g, exp_wash.b)),
        0.0,
        1.0
    );
    col = mix(col, fx_mix_oklab(col, pigment_rgb, 0.44), vivid * 0.52 * ctx.color_mix * (1.0 - hi_reserve * 0.70));

    // Bold dried capillary backrun wet-edge rings along wash boundaries & macro pools!
    let backrun_rim = clamp(1.0 - abs(blotch - 0.50) * 6.2, 0.0, 1.0);
    let cauli_n = fx_vnoise2(p_aspect * (10.0 * tex_scale) + wob * 2.4 + pool_shift * 0.90);
    let ring_shape = fx_sstep(0.045, 0.26, bleed_diff + local_edge * 0.52) * (0.65 + 0.65 * cauli_n);
    let pool_strength = clamp(
        (ring_shape * 0.56 + backrun_rim * 0.22 * (1.0 - hi_reserve * 0.72)) * wet_amt
            + ring_shape * rim_bleed_pulse * 0.26,
        0.0,
        0.78
    );
    let pool_pigment = clamp(pigment_rgb * vec3<f32>(0.46, 0.50, 0.62), vec3<f32>(0.04), vec3<f32>(0.88));
    col = fx_mix_oklab(col, col * (vec3<f32>(0.48) + pool_pigment * 0.58), pool_strength);

    // Cold-press paper tooth peeking cleanly through dry pigment ridges.
    let tooth_peak = fx_vnoise2(p_aspect * (32.0 * tex_scale) + vec2<f32>(13.7, 29.1));
    let dry_tooth = fx_sstep(0.58, 0.90, tooth_peak) * (0.14 * tooth_amt) * (0.35 + 0.65 * wash_luma);
    col = mix(col, paper_lit, clamp(dry_tooth, 0.0, 0.20));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
