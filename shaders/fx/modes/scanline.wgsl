// MIT - Rastra v2.3.0 FX Mode 90: `scanline` (Broadcast PVM / Sony Trinitron Precision Scanlines)
// Flat, zero-warp broadcast raster with luminance-modulated phosphor beam thickness,
// lifted dark-phosphor shadow floor, horizontal bright-row phosphor bleed, ultra-subtle
// vertical aperture-grille micro-mask, and rolling broadcast refresh scan-bar motion.

fn fx_scanline_beam_sigma(c: vec3<f32>, beam_focus: f32) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let min_sig = mix(0.145, 0.195, beam_focus);
    let max_sig = mix(0.370, 0.455, beam_focus);
    return vec3<f32>(
        mix(min_sig, max_sig, fx_pow_safe(clamped.r, 0.72)),
        mix(min_sig, max_sig, fx_pow_safe(clamped.g, 0.72)),
        mix(min_sig, max_sig, fx_pow_safe(clamped.b, 0.72))
    );
}

fn fx_scanline_gauss(dist: f32, sigma: vec3<f32>) -> vec3<f32> {
    let d2 = dist * dist;
    let inv2s2 = vec3<f32>(
        0.5 / max(sigma.r * sigma.r, 1e-4),
        0.5 / max(sigma.g * sigma.g, 1e-4),
        0.5 / max(sigma.b * sigma.b, 1e-4)
    );
    return vec3<f32>(
        exp(-d2 * inv2s2.r),
        exp(-d2 * inv2s2.g),
        exp(-d2 * inv2s2.b)
    );
}

fn fx_scanline_row_sample(u: f32, row_idx: f32, pitch_px: f32, res_y: f32, chroma: f32) -> vec3<f32> {
    let v = clamp((row_idx + 0.5) * pitch_px / max(res_y, 1.0), 0.0, 1.0);
    return fx_sample_rgb(vec2<f32>(u, v), chroma);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Resolution-independent broadcast scanline pitch (flat, zero CRT barrel warp).
    let scale_clamped = clamp(ctx.scale, 0.45, 2.5);
    let pitch_px = clamp(6.0 * ctx.px_scale * scale_clamped * (1.22 - 0.44 * ctx.param_a), 2.5, 18.0);
    let beam_focus = clamp(0.35 + 0.55 * ctx.param_b, 0.0, 1.0);
    let grille_amt = clamp(0.08 + 0.14 * ctx.param_c, 0.0, 0.28);

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    let y_px = ctx.uv.y * ctx.res.y;
    let scan_coord = y_px / pitch_px;
    let row_idx = floor(scan_coord);
    let row_f = scan_coord - row_idx;
    let dy_curr = abs(row_f - 0.5);
    let dy_prev = row_f + 0.5;
    let dy_next = 1.5 - row_f;

    // Sample current and neighboring broadcast raster rows at their beam centers.
    let c_curr = fx_scanline_row_sample(ctx.uv.x, row_idx, pitch_px, ctx.res.y, ctx.chroma);
    let c_prev = fx_scanline_row_sample(ctx.uv.x, row_idx - 1.0, pitch_px, ctx.res.y, ctx.chroma);
    let c_next = fx_scanline_row_sample(ctx.uv.x, row_idx + 1.0, pitch_px, ctx.res.y, ctx.chroma);

    let lum_curr = fx_luma(c_curr);

    // Broadcast refresh rolling scan-bar + subtle interlaced phosphor shimmer when motion > 0.
    var bar_boost = 0.0;
    var bar_glow = 0.0;
    var interlace_mod = 1.0;
    var beam_bloom_mod = 0.0;
    if (has_motion) {
        let bar_pos = fract(ph * 0.34);
        let raw_dy = ctx.uv.y - bar_pos;
        let wrap_dy = raw_dy - floor(raw_dy + 0.5);

        // Crisp leading scan-bar excitation + trailing phosphor decay tail behind the sweep.
        let lead_core = exp(-(wrap_dy * wrap_dy) / (2.0 * 0.048 * 0.048));
        let trail_dist = max(-wrap_dy, 0.0);
        let trail_mask = 1.0 - fx_sstep(-0.004, 0.025, wrap_dy);
        let trail_decay = exp(-trail_dist * 6.8) * trail_mask;
        let refresh_env = clamp(lead_core * 0.85 + trail_decay * 0.55, 0.0, 1.0);

        bar_boost = refresh_env * 0.42 * ctx.motion;
        bar_glow = lead_core * 0.14 * ctx.motion;
        beam_bloom_mod = refresh_env * 0.12 * ctx.motion;

        // Subtle interlaced even/odd field phosphor shimmer.
        let row_parity = row_idx - floor(row_idx * 0.5) * 2.0;
        let field_shimmer = sin(ph * 8.2 + row_parity * FX_PI + ctx.uv.y * 14.0);
        let h_sweep = sin(ph * 4.6 + ctx.uv.x * 9.0 + row_parity * 1.5707963);
        interlace_mod = 1.0 + (field_shimmer * 0.075 + h_sweep * 0.030) * ctx.motion;
    }

    // Luminance-modulated per-channel beam thickness (thin crisp beams in shadows, blooming wide in highlights).
    let focus_eff = clamp(beam_focus + beam_bloom_mod, 0.0, 1.0);
    let sig_curr = fx_scanline_beam_sigma(c_curr, focus_eff);
    let sig_prev = fx_scanline_beam_sigma(c_prev, focus_eff);
    let sig_next = fx_scanline_beam_sigma(c_next, focus_eff);

    let w_curr = fx_scanline_gauss(dy_curr, sig_curr);
    let w_prev = fx_scanline_gauss(dy_prev, sig_prev);
    let w_next = fx_scanline_gauss(dy_next, sig_next);

    // Core beam emission with energy-preserving highlight balance so bright rows bloom without washing out.
    let shadow_boost = mix(1.48, 1.18, fx_sstep(0.10, 0.85, lum_curr));
    let beam_rgb = (c_curr * w_curr + c_prev * w_prev * 0.88 + c_next * w_next * 0.88) * shadow_boost;

    // Lifted dark-phosphor floor so dark wallpapers stay richly visible and colorful instead of black.
    let dark_weight = 1.0 - fx_sstep(0.05, 0.48, lum_curr);
    let phosphor_floor = c_curr * (0.24 + 0.16 * dark_weight) + vec3<f32>(0.010, 0.014, 0.020) * dark_weight;

    // Clean horizontal phosphor glow bleed along bright scanline rows.
    let dx1 = (1.6 * ctx.px_scale) / max(ctx.res.x, 1.0);
    let dx2 = (3.6 * ctx.px_scale) / max(ctx.res.x, 1.0);
    let h_l1 = fx_scanline_row_sample(clamp(ctx.uv.x - dx1, 0.0, 1.0), row_idx, pitch_px, ctx.res.y, 0.0);
    let h_r1 = fx_scanline_row_sample(clamp(ctx.uv.x + dx1, 0.0, 1.0), row_idx, pitch_px, ctx.res.y, 0.0);
    let h_l2 = fx_scanline_row_sample(clamp(ctx.uv.x - dx2, 0.0, 1.0), row_idx, pitch_px, ctx.res.y, 0.0);
    let h_r2 = fx_scanline_row_sample(clamp(ctx.uv.x + dx2, 0.0, 1.0), row_idx, pitch_px, ctx.res.y, 0.0);

    let h_avg = (h_l1 + h_r1) * 0.34 + (h_l2 + h_r2) * 0.16;
    let h_hi = fx_sstep(0.38, 0.90, fx_luma(h_avg));
    let h_bleed = h_avg * h_hi * (0.24 + 0.24 * ctx.param_b) * (0.35 + 0.65 * w_curr);

    var col = beam_rgb + phosphor_floor * (1.0 - w_curr * 0.65) + h_bleed;

    // Apply broadcast rolling refresh bar and interlaced shimmer.
    if (has_motion) {
        let bar_tint = mix(c_curr, vec3<f32>(0.78, 0.92, 1.0), 0.32);
        col = col * (interlace_mod + bar_boost) + bar_tint * bar_glow * (0.35 + 0.65 * w_curr);
    }

    // Ultra-subtle Sony Trinitron vertical aperture-grille micro-mask (energy-neutral mean = 1.0).
    let ag_pitch = max(1.0, ctx.px_scale);
    let ag_phase = (ctx.uv.x * ctx.res.x / ag_pitch) * (FX_TAU / 3.0);
    let ag_triad = vec3<f32>(
        0.5 + 0.5 * cos(ag_phase),
        0.5 + 0.5 * cos(ag_phase - FX_TAU * 0.33333334),
        0.5 + 0.5 * cos(ag_phase - FX_TAU * 0.66666667)
    );
    // Bright phosphor bloom softly attenuates the aperture grille, just like a real Trinitron tube.
    let ag_mask_amt = grille_amt * (1.0 - 0.45 * fx_sstep(0.55, 0.95, lum_curr));
    let ag_mask = mix(vec3<f32>(1.0), vec3<f32>(0.86) + ag_triad * 0.28, ag_mask_amt);
    col = col * ag_mask;

    // Preserve vibrant RGB at full color_mix; allow clean monochrome broadcast monitor look when reduced.
    let mono_phosphor = vec3<f32>(fx_luma(col)) * vec3<f32>(0.88, 0.96, 1.0);
    col = mix(mono_phosphor, col, clamp(ctx.color_mix, 0.0, 1.0));

    return fx_soft_shoulder(col);
}
