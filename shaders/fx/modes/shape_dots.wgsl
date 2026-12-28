// MIT - Rastra v2.4.0 FX Mode 34: `shape_dots` (Razor-Sharp Dual-Polarity Dot Matrix Overlay)
// Preserves crisp continuous photography with 1-pixel SDF AA, clean jet-black void suppression,
// unified high-contrast dual-polarity dots (zero grey dead-zone, zero text washout on bright skies).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let p_px = p * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell stencil (1 chroma center + 4 cardinal neighbors for mean_luma, edge & local peak).
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let n_r = fx_sample(clamp(center_uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_l = fx_sample(clamp(center_uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_d = fx_sample(clamp(center_uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_u = fx_sample(clamp(center_uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(src);
    let lr = fx_luma(n_r);
    let ll = fx_luma(n_l);
    let ld = fx_luma(n_d);
    let lu = fx_luma(n_u);
    let mean_luma = clamp(l0 * 0.36 + (lr + ll + ld + lu) * 0.16, 0.0, 1.0);
    let edge = clamp(length(vec2<f32>(lr - ll, ld - lu)) * 0.70710678, 0.0, 1.0);

    // Preserve pure jet-black voids and crisp original photo contrast (zero muddy exposure lift).
    let raw_cell_peak = max(src.r, max(src.g, src.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let cell_exp = mix(src, fx_adaptive_exposure(src, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.42)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);
    let color_vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var drive = base_drive;
    var radius_mod = 1.0;
    var shimmer_gain = 1.0;
    var halo_pulse = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let salient = clamp(0.40 + 0.65 * fx_sstep(0.08, 0.85, base_drive) + 0.30 * color_vivid, 0.0, 1.40);
        let wave_coord = center_uv.x * 7.2 - center_uv.y * 4.0 + sin(center_uv.y * 4.6 + phase * 0.7) * 0.45;
        let travel = sin(wave_coord - phase * 2.6);
        let cell_ph = fx_hash21(cid + vec2<f32>(17.3, 41.9)) * FX_TAU;
        let sparkle = sin(phase * 3.3 + cell_ph);
        let breath = (travel * 0.70 + sparkle * 0.30) * ctx.motion * salient;

        drive = clamp(base_drive + breath * 0.24, 0.0, 1.0);
        radius_mod = clamp(1.0 + breath * 0.34, 0.62, 1.38);
        shimmer_gain = clamp(1.0 + (travel * 0.62 + sparkle * 0.38) * 0.50 * ctx.motion * salient, 0.55, 1.65);
        halo_pulse = clamp(1.0 + (0.25 + 0.75 * travel) * 0.58 * ctx.motion * salient, 0.72, 1.88);
    }

    // Clean void gate: pure black backgrounds stay jet-black without noisy dots.
    let vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.14 * e_gate);

    // Coherent per-cell dual-polarity (zero 50%-grey dead-zone, zero text corruption):
    // dark/midtone backdrops -> luminous vivid dots; bright skies/plateaus -> crisp architectural dark-slate dots.
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, color_vivid));
    let size_scale = 0.78 + 0.44 * ctx.param_a;
    let pos_rad = (0.09 + 0.33 * sqrt(drive) * size_scale) * cell * radius_mod;
    let neg_rad = (0.09 + 0.14 * (1.15 - clamp(mean_luma, 0.5, 1.0)) * size_scale) * cell * radius_mod;
    let rad_px = clamp(mix(pos_rad, neg_rad, is_bright_bg), 0.95 * ctx.px_scale, 0.43 * cell);

    // Razor-sharp 1-pixel SDF anti-aliasing (zero blur).
    let dist_px = length(p_px);
    let d_px = dist_px - rad_px;
    let dot_cov = (1.0 - fx_sstep(-0.46, 0.46, d_px)) * vis;

    // Positive luminous jewel ink vs refined deep color-matched slate ink on bright plateaus.
    let hi_dot = fx_sstep(0.52, 0.94, drive);
    let vivid_pos = clamp(mix(vec3<f32>(l_exp), cell_exp, 1.24), vec3<f32>(0.0), vec3<f32>(1.0));
    let warm_core = mix(
        vivid_pos,
        vivid_pos * vec3<f32>(1.05, 0.99, 0.90) + vec3<f32>(0.16, 0.13, 0.08),
        hi_dot * 0.42
    );
    let mono_ink = ctx.tint * (0.45 + 0.75 * drive);
    let pos_ink = clamp(mix(mono_ink, warm_core * (1.10 + 0.24 * ctx.param_b), ctx.color_mix) * shimmer_gain, vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_ink = clamp(mix(cell_exp * 0.26, vec3<f32>(0.07, 0.10, 0.16), 0.48), vec3<f32>(0.03), vec3<f32>(0.32));

    // Preserve razor-sharp continuous underlying photo (text, fine lines, silhouettes).
    let bg_keep = mix(0.86, 0.95, ctx.param_c);
    let base_photo = clamp(src_exp * mix(bg_keep, 0.96, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));

    // Direct crisp dual-polarity alpha composite (eliminates grey null-zone and bright-text washout).
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), dot_cov * 0.92), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = dot_cov * mix(0.46, 0.34, fx_sstep(0.75, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    var col = mix(pos_comp, neg_comp, is_bright_bg);

    // Tight bounded rim sparkle ONLY on luminous dark/midtone highlight dots (zero bright-sky fog).
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, dist_px);
    let rim_glow = pos_ink
        * (0.28 * fx_sstep(0.50, 0.88, drive) / (1.0 + 3.2 * d_out * d_out))
        * (0.55 + 0.70 * ctx.param_b)
        * halo_pulse
        * bound_fade
        * (1.0 - is_bright_bg)
        * (1.0 - dot_cov * 0.85);
    col = col + (vec3<f32>(1.0) - col) * clamp(rim_glow, vec3<f32>(0.0), vec3<f32>(0.45));

    return fx_soft_shoulder(col);
}
