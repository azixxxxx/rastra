// MIT - Rastra v2.3.0 FX Mode 87: `forensics`
// Dramatic photographic split-band forensic inspection: blazing flame-orange / incandescent amber
// exposure paired with stark high-contrast silver-halide B&W, subtle 8x8 ELA residual accents,
// and razor-crisp telemetry ticks via fx_overlay_composite (<= 6 mode taps).

fn forensics_flame_ramp(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let c0 = vec3<f32>(0.032, 0.010, 0.004); // deep soot black
    let c1 = vec3<f32>(0.540, 0.095, 0.008); // burnt crimson
    let c2 = vec3<f32>(1.000, 0.425, 0.028); // blazing flame-orange
    let c3 = vec3<f32>(1.000, 0.805, 0.310); // incandescent amber
    let c4 = vec3<f32>(1.000, 0.968, 0.865); // hot white-gold core
    if (t < 0.28) {
        return mix(c0, c1, fx_sstep(0.0, 0.28, t));
    }
    if (t < 0.60) {
        return mix(c1, c2, fx_sstep(0.28, 0.60, t));
    }
    if (t < 0.84) {
        return mix(c2, c3, fx_sstep(0.60, 0.84, t));
    }
    return mix(c3, c4, fx_sstep(0.84, 1.0, t));
}

fn forensics_corner_hud(px: vec2<f32>, res: vec2<f32>, px_scale: f32, split_px: f32) -> f32 {
    let mpx = min(px, res - px);
    let inset = 24.0 * px_scale;
    let arm = 24.0 * px_scale;
    let thick = max(1.1, 1.35 * px_scale);

    let c_h = (1.0 - fx_sstep(0.0, thick, abs(mpx.y - inset)))
        * fx_sstep(inset - thick, inset, mpx.x)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.x));
    let c_v = (1.0 - fx_sstep(0.0, thick, abs(mpx.x - inset)))
        * fx_sstep(inset - thick, inset, mpx.y)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.y));

    // Fine inspection divider ticks along the split line.
    let d_split = abs(px.x - split_px);
    let split_line = 1.0 - fx_sstep(0.0, max(1.0, 1.15 * px_scale), d_split);
    let tick_step = max(18.0, floor(28.0 * px_scale + 0.5));
    let ty = px.y - floor(px.y / tick_step) * tick_step;
    let on_tick = 1.0 - fx_sstep(0.0, thick * 0.9, min(ty, tick_step - ty));
    let split_ticks = on_tick * (1.0 - fx_sstep(3.5 * px_scale, 5.0 * px_scale, d_split));

    return clamp(max(max(c_h, c_v), max(split_line * 0.55, split_ticks * 0.85)), 0.0, 1.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    // Taps 1-4: fine +/-1.2px cross (reusing ctx.rgb as center).
    let step_f = 1.2 * ctx.px_scale * inv_res;
    let c_l = fx_sample(ctx.uv - vec2<f32>(step_f.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(step_f.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, step_f.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, step_f.y));

    // Tap 5: 8x8 DCT block center DC for subtle forensic ELA residual.
    let blk_px = max(6.0, floor(8.0 * ctx.px_scale * clamp(ctx.scale, 0.65, 1.8) + 0.5));
    let bid = floor(px / blk_px);
    let c_blk = fx_sample(clamp((bid + vec2<f32>(0.5, 0.5)) * blk_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0)));

    // Tap 6: wide local exposure reference (6 mode taps total).
    let c_wide = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(4.2, -4.2) * ctx.px_scale * inv_res));

    let cross_mean = (c_l + c_r + c_u + c_d) * 0.25;
    let mean_luma = fx_luma(ctx.rgb) * 0.36 + fx_luma(cross_mean) * 0.44 + fx_luma(c_wide) * 0.20;
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);

    // Crisp photographic micro-detail & ELA residual energy.
    let hf_grad = length(c_r - c_l) + length(c_d - c_u);
    let dct_res = length(ctx.rgb - c_blk);
    let detail = (fx_luma(ctx.rgb) - fx_luma(cross_mean)) * 1.85;
    let ela_gain = 0.65 + 1.25 * ctx.param_a;
    let ela = clamp((hf_grad * 0.52 + dct_res * 0.72) * ela_gain, 0.0, 1.0);

    // Base photographic tonal drive keeping faces, textures, and skylines fiercely legible.
    let peak = max(adapted.r, max(adapted.g, adapted.b));
    let base_tone = clamp(fx_luma(adapted) * 0.78 + peak * 0.22 + detail * 0.45, 0.0, 1.0);

    // Band A: dramatic flame-orange / incandescent amber forensic exposure with subtle ELA edge glow.
    let flame_t = clamp(fx_sstep(0.03, 0.88, base_tone) + ela * 0.22, 0.0, 1.0);
    var flame_col = forensics_flame_ramp(flame_t);
    flame_col = flame_col + vec3<f32>(1.0, 0.52, 0.10) * (fx_sstep(0.24, 0.78, ela) * 0.26);

    // Band B: stark high-exposure silver-halide B&W keeping sharp micro-detail and sky/wall separation.
    let bw_l = clamp(fx_sstep(0.06, 0.86, base_tone + ela * 0.12) + detail * 0.30, 0.0, 1.0);
    let bw_col = mix(vec3<f32>(0.022, 0.024, 0.030), vec3<f32>(0.992, 0.995, 1.000), bw_l);

    // Smart-motion split-band sweep (bit-exact static when ctx.motion == 0.0).
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let split_base = clamp(0.18 + 0.64 * ctx.param_b, 0.16, 0.84);
    let split_x = clamp(
        split_base + select(0.0, sin(phase * 0.92) * 0.24 * ctx.motion, has_motion),
        0.08,
        0.92
    );

    // Clean razor-sharp split transition (~1.5px AA).
    let split_aa = max(1.5 * ctx.px_scale * inv_res.x, 0.0012);
    let band_mask = fx_sstep(split_x - split_aa, split_x + split_aa, ctx.uv.x);
    var col = mix(flame_col, bw_col, band_mask);

    // Subtle forensic seam luminescence when sweeping.
    let d_seam = abs(ctx.uv.x - split_x);
    let seam_glow = (1.0 - fx_sstep(0.0, 0.018, d_seam)) * (0.14 + select(0.0, 0.24 * ctx.motion, has_motion));
    col = col + vec3<f32>(1.0, 0.56, 0.18) * (seam_glow * (0.35 + 0.65 * ela));

    // Preserve a hint of original chroma only when user dials color_mix below 1.0 -> full iconic contrast at default.
    let natural_hint = mix(adapted, col, clamp(0.62 + 0.38 * ctx.color_mix, 0.0, 1.0));
    col = natural_hint;

    // Ultra-fine corner calibration brackets & split ticks via fx_overlay_composite (dual-key safe).
    let hud_mask = forensics_corner_hud(px, res, ctx.px_scale, split_x * res.x) * (0.30 + 0.60 * ctx.param_c);
    let hud_ink = mix(vec3<f32>(1.0, 0.78, 0.44), vec3<f32>(0.08, 0.09, 0.12), fx_sstep(0.48, 0.76, fx_luma(col)));
    let out_col = fx_overlay_composite(col, hud_mask, hud_ink, vec3<f32>(0.0), 1.0);
    return fx_soft_shoulder(out_col);
}
