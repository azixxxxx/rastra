// MIT - Rastra v2.3.0 FX Mode 96: `smudge`
// Painterly multi-step Liquid Smudge / Oil Finger-Smear warp.
// Continuously advects UVs along a C2-smooth divergence-free curl-noise + image-tangent flow field,
// then blends 6 weighted streamline trail taps with pigment-preserving Oklab chroma & impasto relief.

fn fx_smudge_curl(uv_a: vec2<f32>, freq: f32, turb: f32, phase: f32, motion: f32) -> vec2<f32> {
    let drift_a = vec2<f32>(phase * 0.34, -phase * 0.23) * motion;
    let drift_b = vec2<f32>(-phase * 0.52, phase * 0.39) * motion;
    let c_macro = fx_curl2(uv_a * freq + drift_a + vec2<f32>(3.17, 7.43));
    let c_meso = fx_curl2(uv_a * (freq * 1.95) + drift_b + vec2<f32>(11.29, 2.61));
    let raw = c_macro + c_meso * (0.28 + 0.38 * turb);
    // Soft-normalize so curl zero-crossings stay C2-smooth with zero vortex pinches.
    return raw * inverseSqrt(dot(raw, raw) + 0.45);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 0.0001);
    let uv_a = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // Strictly zero when ctx.motion == 0.0 for 100% bit-exact static output.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, ctx.time, has_motion);

    let nb = fx_neighborhood(ctx.uv, ctx.res);

    let scale_f = clamp(ctx.scale, 0.35, 2.5);
    let base_freq = (1.75 + 1.85 * ctx.param_b) / scale_f;
    let turb = ctx.param_b;
    let impasto_amt = ctx.param_c;

    // Divergence-free curl flow softly guided by local image contours.
    let curl0 = fx_smudge_curl(uv_a, base_freq, turb, phase, m);
    let tan_sign = select(-1.0, 1.0, dot(nb.tangent, curl0) >= 0.0);
    let aligned_tan = nb.tangent * tan_sign * length(curl0);
    let contour_w = clamp(nb.coherence * 0.28, 0.0, 0.28);
    let flow0 = mix(curl0, aligned_tan, contour_w);

    // Smooth stroke-pressure modulation (palette knife press & lift).
    let press_drift = vec2<f32>(phase * 0.22, phase * 0.16) * m;
    let pressure = 0.65 + 0.65 * fx_vnoise2(uv_a * (base_freq * 0.72) + press_drift + vec2<f32>(5.4, 9.1));

    // Continuous 3-step curved UV advection (liquid oil finger-push).
    let warp_reach = (0.022 + 0.052 * ctx.param_a) * scale_f * pressure;
    let warp_step = warp_reach / 3.0;
    var warped_uv = ctx.uv;
    var w_dir = flow0;
    for (var s = 0; s < 3; s = s + 1) {
        let d_uv = vec2<f32>(w_dir.x * inv_aspect, w_dir.y) * warp_step;
        warped_uv = clamp(warped_uv + d_uv, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));
        let wa = vec2<f32>(warped_uv.x * aspect, warped_uv.y);
        let next_c = fx_smudge_curl(wa, base_freq, turb, phase, m);
        w_dir = mix(next_c, w_dir, 0.42);
    }

    // 6-tap silky streamline smear centered around the advected UV (zero ghosting/stepping).
    let trail_dir0 = fx_norm_safe(w_dir, vec2<f32>(1.0, 0.0));
    let flow_mag = clamp(length(w_dir) * 1.35, 0.25, 1.15);
    let trail_step = clamp(warp_reach * 0.075 * flow_mag, 0.0012, 0.0040);
    let step_vec = vec2<f32>(trail_dir0.x * inv_aspect, trail_dir0.y) * trail_step;

    var trail_pos = clamp(
        warped_uv - step_vec * 2.0,
        vec2<f32>(0.001, 0.001),
        vec2<f32>(0.999, 0.999)
    );
    var trail_dir = trail_dir0;

    var weights = array<f32, 6>(0.10, 0.18, 0.28, 0.21, 0.14, 0.09);
    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;
    var hi_peak = vec3<f32>(0.0);
    var luma_head = 0.0;
    var luma_tail = 0.0;

    for (var i = 0; i < 6; i = i + 1) {
        let tap = fx_sample_rgb(trail_pos, ctx.chroma);
        let tap_luma = fx_luma(tap);
        let tap_max = max(tap.r, max(tap.g, tap.b));
        let tap_min = min(tap.r, min(tap.g, tap.b));
        let tap_vivid = tap_max - tap_min;

        if (i == 0) {
            luma_tail = tap_luma;
        }
        if (i == 5) {
            luma_head = tap_luma;
        }

        // Pigment-preserving weighting: keep vivid hues & bright lights rich, never muddy grey.
        let pigment_w = 1.0 + tap_vivid * 0.48 + fx_sstep(0.55, 0.95, tap_luma) * 0.30;
        let w = weights[i] * pigment_w;
        acc = acc + tap * w;
        w_sum = w_sum + w;
        hi_peak = max(hi_peak, tap * (0.94 + 0.06 * weights[i]));

        let pa = vec2<f32>(trail_pos.x * aspect, trail_pos.y);
        let c_loc = fx_smudge_curl(pa, base_freq, turb, phase, m);
        trail_dir = fx_norm_safe(mix(c_loc, trail_dir, 0.55), trail_dir);
        let adv = vec2<f32>(trail_dir.x * inv_aspect, trail_dir.y) * trail_step;
        trail_pos = clamp(trail_pos + adv, vec2<f32>(0.001, 0.001), vec2<f32>(0.999, 0.999));
    }

    var smeared = acc / max(w_sum, 1e-5);

    // Preserve luminous specular highlights cleanly without clipping.
    let peak_luma = fx_luma(hi_peak);
    let hi_mask = fx_sstep(0.62, 0.96, peak_luma) * (0.24 + 0.20 * impasto_amt);
    smeared = mix(smeared, max(smeared, hi_peak), hi_mask);

    // Restore Oklab chroma so wet oil pigments remain lush and luminous.
    let lab_smear = fx_srgb_to_oklab(smeared);
    let c_smear = length(lab_smear.yz);
    let chroma_gain = clamp(1.0 + (0.12 + 0.16 * impasto_amt) * fx_sstep(0.02, 0.16, c_smear), 1.0, 1.28);
    let vivid_col = fx_oklab_to_srgb(vec3<f32>(lab_smear.x, lab_smear.y * chroma_gain, lab_smear.z * chroma_gain));

    // Tactile wet-oil impasto ridge along real paint transitions (zero Moire in smooth sky).
    let paint_slope = clamp(luma_head - luma_tail, -0.5, 0.5);
    let warped_a = vec2<f32>(warped_uv.x * aspect, warped_uv.y);
    let sheen_n = fx_vnoise2(warped_a * (base_freq * 3.8) + press_drift * 1.4 + vec2<f32>(1.9, 6.3)) - 0.5;
    let relief = paint_slope * (0.14 + 0.14 * impasto_amt) + sheen_n * (0.016 + 0.020 * impasto_amt) * fx_sstep(0.08, 0.55, fx_luma(vivid_col));
    let oil_col = fx_soft_shoulder(vivid_col + vec3<f32>(relief));

    // Color-mix blends between monochrome tinted oil and full-color pigments (zero unwarped ghosting).
    let mono_oil = ctx.tint * fx_luma(oil_col);
    let out_col = mix(mono_oil, oil_col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
