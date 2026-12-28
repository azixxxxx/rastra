// MIT - Rastra v2.4.0 FX Mode 87: `forensics` (Scientific ELA & Dual-Band Forensic Analysis)
// Razor-sharp split-band incandescent amber / silver-halide inspection over intact photography,
// 8x8 DCT Error-Level Analysis (ELA) residual amplification, aligned frequency-grid & telemetry HUD
// (7 taps chroma=0, 9 taps chroma>0).

fn forensics_flame_ramp(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let c0 = vec3<f32>(0.028, 0.015, 0.006); // velvety deep soot black (matches DARK p1 without crush)
    let c1 = vec3<f32>(0.540, 0.095, 0.008); // burnt crimson
    let c2 = vec3<f32>(1.000, 0.425, 0.028); // blazing flame-orange
    let c3 = vec3<f32>(1.000, 0.805, 0.310); // incandescent amber
    let c4 = vec3<f32>(1.000, 0.972, 0.880); // hot white-gold core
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

fn forensics_grid_line(px: vec2<f32>, step_px: f32, w_px: f32) -> f32 {
    let f = px / max(step_px, 1.0);
    let g = abs(fract(f + vec2<f32>(0.5, 0.5)) - vec2<f32>(0.5, 0.5)) * step_px;
    let d = min(g.x, g.y);
    return 1.0 - fx_sstep(w_px * 0.40, w_px * 1.05, d);
}

fn forensics_corner_hud(px: vec2<f32>, res: vec2<f32>, px_scale: f32, split_px: f32) -> f32 {
    let mpx = min(px, res - px);
    let inset = 22.0 * px_scale;
    let arm = 24.0 * px_scale;
    let thick = max(1.0, 1.25 * px_scale);

    let c_h = (1.0 - fx_sstep(0.0, thick, abs(mpx.y - inset)))
        * fx_sstep(inset - thick, inset, mpx.x)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.x));
    let c_v = (1.0 - fx_sstep(0.0, thick, abs(mpx.x - inset)))
        * fx_sstep(inset - thick, inset, mpx.y)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.y));

    let d_split = abs(px.x - split_px);
    let split_line = 1.0 - fx_sstep(0.0, max(1.0, 1.1 * px_scale), d_split);
    let tick_step = max(18.0, floor(28.0 * px_scale + 0.5));
    let ty = px.y - floor(px.y / tick_step) * tick_step;
    let on_tick = 1.0 - fx_sstep(0.0, thick * 0.85, min(ty, tick_step - ty));
    let split_ticks = on_tick * (1.0 - fx_sstep(3.5 * px_scale, 4.8 * px_scale, d_split));

    return clamp(max(max(c_h, c_v), max(split_line * 0.62, split_ticks * 0.88)), 0.0, 1.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    // Sliders: GAIN = param_a, GRID = param_b, MIX = param_c.
    let ela_gain = 0.55 + 1.45 * ctx.param_a;
    let grid_ctrl = clamp(ctx.param_b, 0.0, 1.0);
    let mix_ctrl = clamp(ctx.param_c, 0.0, 1.0);

    // Taps 1-4: crisp +/-1.0px cross (reusing ctx.rgb as center -> 7 taps chroma=0, 9 taps chroma>0).
    let step_f = max(1.0, ctx.px_scale) * inv_res;
    let c_l = fx_sample(ctx.uv - vec2<f32>(step_f.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(step_f.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, step_f.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, step_f.y));

    // Tap 5: exact 8x8 DCT block center DC for scientific ELA residual.
    let blk_px = max(8.0, floor(8.0 * max(ctx.px_scale, 0.8) * clamp(ctx.scale, 0.65, 1.8) + 0.5));
    let bid = floor(px / blk_px);
    let c_blk = fx_sample(clamp((bid + vec2<f32>(0.5, 0.5)) * blk_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0)));

    // Tap 6: local context reference for exposure awareness without lifting true darks.
    let c_wide = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(4.0, -4.0) * ctx.px_scale * inv_res));

    let cross_mean = (c_l + c_r + c_u + c_d) * 0.25;
    let dark_keep = fx_sstep(0.015, 0.14, ctx.luma);
    let mean_luma = ctx.luma * 0.36 + fx_luma(cross_mean) * 0.44 + fx_luma(c_wide) * 0.20;
    let adapted = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mean_luma), dark_keep);

    // Crisp photographic micro-detail & 8x8 ELA residual energy.
    let hf_grad = length(c_r - c_l) + length(c_d - c_u);
    let dct_res = length(ctx.rgb - c_blk);
    let detail = (ctx.luma - fx_luma(cross_mean)) * 1.90;
    let ela = clamp((hf_grad * 0.54 + dct_res * 0.78) * ela_gain, 0.0, 1.0);

    let peak = max(adapted.r, max(adapted.g, adapted.b));
    let base_tone = clamp(fx_luma(adapted) * 0.78 + peak * 0.22 + detail * 0.44, 0.0, 1.0);

    // Band A (left): blazing flame-orange / amber forensic exposure with sharp ELA edge highlight.
    let flame_t = clamp(fx_sstep(0.025, 0.88, base_tone) + ela * 0.22 * dark_keep, 0.0, 1.0);
    var flame_col = forensics_flame_ramp(flame_t);
    flame_col = flame_col + vec3<f32>(1.0, 0.56, 0.14) * (fx_sstep(0.22, 0.76, ela) * 0.26);

    // Band B (right): stark high-acutance silver-halide B&W keeping razor detail & sky separation.
    let bw_l = clamp(fx_sstep(0.04, 0.88, base_tone + ela * 0.12 * dark_keep) + detail * 0.30, 0.0, 1.0);
    let bw_col = mix(vec3<f32>(0.019, 0.021, 0.027), vec3<f32>(0.992, 0.995, 1.000), bw_l);

    // Smart-motion split-band sweep (bit-exact static at 0.50 when ctx.motion == 0.0).
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let split_x = clamp(0.50 + select(0.0, sin(phase * 0.92) * 0.22 * ctx.motion, has_motion), 0.14, 0.86);

    // Razor-sharp split transition (~1.2px AA) and crisp hairline seam glint.
    let split_aa = max(1.2 * ctx.px_scale * inv_res.x, 0.0009);
    let band_mask = fx_sstep(split_x - split_aa, split_x + split_aa, ctx.uv.x);
    var split_col = mix(flame_col, bw_col, band_mask);

    let d_seam_px = abs(px.x - split_x * res.x);
    let seam_line = 1.0 - fx_sstep(0.0, max(1.5 * ctx.px_scale, 1.2), d_seam_px);
    split_col = split_col + vec3<f32>(1.0, 0.62, 0.22) * (seam_line * (0.18 + select(0.0, 0.22 * ctx.motion, has_motion)));

    // Refined scientific frequency-grid aligned to 8x8 ELA blocks (subtle in calm sky, crisp over ELA detail).
    let grid_on = fx_sstep(0.02, 0.14, grid_ctrl);
    let g_minor = forensics_grid_line(px, blk_px, 0.90);
    let g_major = forensics_grid_line(px, blk_px * 8.0, max(1.0, 1.05 * ctx.px_scale));
    let ela_gate = 0.22 + 0.78 * fx_sstep(0.08, 0.45, ela);
    let grid_mask = clamp(
        max(g_minor * (0.04 + 0.10 * grid_ctrl) * fx_sstep(0.14, 0.55, ela), g_major * (0.08 + 0.22 * grid_ctrl) * ela_gate) * grid_on,
        0.0,
        0.36
    );

    let hud_mask = forensics_corner_hud(px, res, ctx.px_scale, split_x * res.x) * (0.36 + 0.54 * grid_ctrl);
    let overlay_mask = clamp(max(grid_mask, hud_mask), 0.0, 0.95);

    // MIX = param_c blends evenly between clean sharp original photo and full dual-band forensic grade
    // (0.0 -> 0.16 photo + HUD; 0.5 -> ~0.75 iconic punch; 1.0 -> 1.00 full raw forensic).
    let mix_curve = fx_pow_safe(mix_ctrl, 0.52);
    let forensic_mix = clamp(mix(0.16, 1.0, mix_curve) * (0.65 + 0.35 * ctx.color_mix), 0.0, 1.0);
    let blended = mix(ctx.rgb, split_col, forensic_mix);

    let hud_ink = mix(vec3<f32>(1.0, 0.78, 0.44), vec3<f32>(0.07, 0.08, 0.11), fx_sstep(0.48, 0.76, fx_luma(blended)));
    let out_col = fx_overlay_composite(blended, overlay_mask, hud_ink, vec3<f32>(0.0), 1.0);
    return fx_soft_shoulder(out_col);
}
