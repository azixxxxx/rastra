// MIT - Rastra v2.3.0 FX Mode 84: `beacon` (Frosted White LED Squares & Cyan +/X Mist Matrix)
// Luminous frosted cyan-blue atmospheric mist over intact photography with glowing rounded
// frosted white square LEDs in bright zones and crisp cyan `+`/`X` ASCII glyphs in mid/dark zones.

fn beacon_round_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn beacon_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = clamp(ctx.res.x * ctx.scale / max(ctx.density * 0.72, 14.0), 12.0 * ctx.px_scale, 34.0 * ctx.px_scale);
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5 mode taps total: 4 outer bloom taps (reusing ctx.rgb center at chroma=0) + 1 cell-center tap.
    var bloom_center = ctx.rgb;
    if (ctx.chroma > 0.0001) {
        bloom_center = fx_sample(ctx.uv);
    }
    let bloom = fx_local_bloom_c(ctx.uv, bloom_center, 6.5, 0.34);
    let cell_rgb = fx_sample_rgb(cell_uv, ctx.chroma);

    let cell_luma = fx_luma(cell_rgb);
    let adapted = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, cell_luma, 0.45));
    let cell_adapted = fx_adaptive_exposure(cell_rgb, cell_luma);

    // Dreamy luminous cyan-blue frosted mist veiling the continuous photograph.
    let mist_tint = vec3<f32>(0.48, 0.74, 0.94);
    let mist_bloom = bloom * vec3<f32>(0.72, 0.92, 1.0);
    let veil_base = adapted * mix(vec3<f32>(0.52, 0.76, 0.95), vec3<f32>(0.90, 0.96, 1.0), ctx.color_mix * 0.60)
        + vec3<f32>(0.035, 0.095, 0.165) * (1.0 - fx_sstep(0.45, 0.85, fx_luma(adapted)));
    let mist_amt = 0.52 + 0.30 * ctx.param_b;
    let mist_bg = clamp(mix(adapted, veil_base, 0.58) + mist_bloom * mist_amt, vec3<f32>(0.0), vec3<f32>(1.0));

    // Weight primarily by true perceptual luminance so frosted LED squares cluster on true highlights.
    let max_c = max(cell_adapted.r, max(cell_adapted.g, cell_adapted.b));
    let base_drive = clamp(fx_luma(cell_adapted) * 0.84 + max_c * 0.16, 0.0, 1.0);

    var drive = base_drive;
    var pulse = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let seed = fx_hash21(cid + vec2<f32>(13.7, 37.1));
        let wave = sin((cid.x * 0.14 - cid.y * 0.10) - phase * 2.1 + seed * 1.6);
        let shimmer = 0.5 + 0.5 * sin(phase * 3.2 + seed * FX_TAU);
        drive = clamp(base_drive + wave * 0.20 * ctx.motion * (0.35 + 0.65 * base_drive), 0.0, 1.0);
        pulse = 1.0 + (0.36 * max(wave, 0.0) + 0.24 * shimmer) * ctx.motion;
    }

    // 3-tier Beacon matrix: frosted white square LEDs (hi), cyan `+` (mid), cyan `X` (low-mid).
    let size_mul = 0.82 + 0.36 * ctx.param_a;
    let led_thr = mix(0.64, 0.46, ctx.param_c);
    let mid_thr = 0.24;

    var cov = 0.0;
    var d_out = 100.0;
    var is_led = 0.0;

    if (drive > led_thr) {
        is_led = 1.0;
        let half_s_hi = 0.43 * cell;
        let half_s = clamp((0.30 + 0.09 * fx_sstep(led_thr, 0.96, drive)) * size_mul * cell, min(2.6, half_s_hi), half_s_hi);
        let r_corner = clamp(half_s * 0.24, 1.0, 4.5 * ctx.px_scale);
        let d_led = beacon_round_box(p_px, vec2<f32>(half_s, half_s), r_corner);
        cov = 1.0 - fx_sstep(-0.8, 0.8, d_led);
        d_out = max(d_led, 0.0);
    } else if (drive > mid_thr) {
        let arm_hi = 0.39 * cell;
        let arm = clamp((0.26 + 0.10 * fx_sstep(mid_thr, led_thr, drive)) * size_mul * cell, min(2.4, arm_hi), arm_hi);
        let hw = clamp(0.85 * ctx.px_scale * size_mul, 0.60, 1.85 * ctx.px_scale);
        let d_plus = min(beacon_box(p_px, vec2<f32>(arm, hw)), beacon_box(p_px, vec2<f32>(hw, arm)));
        cov = (1.0 - fx_sstep(-0.6, 0.6, d_plus)) * fx_sstep(mid_thr, mid_thr + 0.08, drive);
        d_out = max(d_plus, 0.0);
    } else {
        let p45 = vec2<f32>(p_px.x + p_px.y, p_px.y - p_px.x) * 0.70710678;
        let arm_hi = 0.36 * cell;
        let arm = clamp(0.26 * size_mul * cell, min(2.0, arm_hi), arm_hi);
        let hw = clamp(0.75 * ctx.px_scale * size_mul, 0.55, 1.60 * ctx.px_scale);
        let d_x = min(beacon_box(p45, vec2<f32>(arm, hw)), beacon_box(p45, vec2<f32>(hw, arm)));
        let fade_in = fx_sstep(0.05, 0.18, drive);
        cov = (1.0 - fx_sstep(-0.6, 0.6, d_x)) * fade_in * 0.82;
        d_out = max(d_x, 0.0);
    }

    let hi_bg = fx_sstep(0.62, 0.88, fx_luma(mist_bg));
    let led_white = vec3<f32>(0.96, 0.99, 1.0);
    let glyph_cyan = mix(vec3<f32>(0.42, 0.92, 1.0), mist_tint + vec3<f32>(0.25), 0.35);
    let pos_ink = clamp(mix(glyph_cyan, led_white, is_led) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));
    let dark_glyph = vec3<f32>(0.08, 0.24, 0.34);

    let rim_led = is_led * (1.0 - fx_sstep(-0.6, 0.6, abs(d_out) - 0.9 * ctx.px_scale));
    let glyph_ink = mix(pos_ink, dark_glyph, hi_bg * (1.0 - is_led * 0.65));

    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.48 * cell, length(p_px));
    let halo_col = mix(glyph_cyan * 0.38, led_white * 0.52, is_led);
    let glow_rgb = halo_col * (1.0 / (1.0 + 1.9 * d_out * d_out)) * bound_fade * pulse * (1.0 - hi_bg * 0.82);

    var composed = fx_overlay_composite(mist_bg, cov, glyph_ink, glow_rgb, 0.94);
    composed = mix(composed, dark_glyph, rim_led * hi_bg * 0.30);
    return fx_soft_shoulder(composed);
}
