// MIT - Rastra v2.3.0 FX Mode 90: `scanline` (Broadcast Sony PVM / Trinitron Precision Scanlines)
// Crisp narrow phosphor beams with unmistakable dark inter-scanline gaps, minimal neighbor overlap,
// highlight-gated horizontal phosphor bloom via fx_bright_pass, and resolution-locked micro-grille (<= 5 mode taps).

fn fx_scanline_beam_sigma(c: vec3<f32>, beam_focus: f32) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let min_sig = mix(0.105, 0.145, beam_focus);
    let max_sig = mix(0.225, 0.285, beam_focus);
    return vec3<f32>(
        mix(min_sig, max_sig, fx_pow_safe(clamped.r, 0.75)),
        mix(min_sig, max_sig, fx_pow_safe(clamped.g, 0.75)),
        mix(min_sig, max_sig, fx_pow_safe(clamped.b, 0.75))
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

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let scale_clamped = clamp(ctx.scale, 0.45, 2.4);
    let pitch_px = clamp(6.8 * max(ctx.px_scale, 0.80) * scale_clamped * (1.20 - 0.40 * ctx.param_a), 3.5, 20.0);
    let beam_focus = clamp(0.30 + 0.55 * ctx.param_b, 0.0, 1.0);
    let grille_amt = clamp(0.14 + 0.12 * ctx.param_c, 0.0, 0.28);

    // Strictly bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    let y_px = ctx.uv.y * ctx.res.y;
    let scan_coord = y_px / pitch_px;
    let row_idx = floor(scan_coord);
    let row_f = scan_coord - row_idx;
    let dy_curr = abs(row_f - 0.5);
    let dy_prev = row_f + 0.5;
    let dy_next = 1.5 - row_f;

    let inv_ry = 1.0 / max(ctx.res.y, 1.0);
    let v_curr = clamp((row_idx + 0.5) * pitch_px * inv_ry, 0.0, 1.0);
    let v_prev = clamp((row_idx - 0.5) * pitch_px * inv_ry, 0.0, 1.0);
    let v_next = clamp((row_idx + 1.5) * pitch_px * inv_ry, 0.0, 1.0);

    // Taps 1-3: current and neighboring broadcast raster rows.
    let c_curr = fx_sample_rgb(vec2<f32>(ctx.uv.x, v_curr), ctx.chroma);
    let c_prev = fx_sample(vec2<f32>(ctx.uv.x, v_prev));
    let c_next = fx_sample(vec2<f32>(ctx.uv.x, v_next));

    // Taps 4-5: horizontal bright-row phosphor bloom (5 mode taps total).
    let dx = (2.2 * ctx.px_scale) / max(ctx.res.x, 1.0);
    let h_l = fx_bright_pass(fx_sample(vec2<f32>(clamp(ctx.uv.x - dx, 0.0, 1.0), v_curr)), 0.36);
    let h_r = fx_bright_pass(fx_sample(vec2<f32>(clamp(ctx.uv.x + dx, 0.0, 1.0), v_curr)), 0.36);

    let lum_curr = fx_luma(c_curr);

    // Broadcast rolling refresh scan-bar + interlaced phosphor field shimmer when motion > 0.
    var bar_boost = 0.0;
    var bar_glow = 0.0;
    var interlace_mod = 1.0;
    var beam_bloom_mod = 0.0;
    if (has_motion) {
        let bar_pos = fract(ph * 0.36);
        let raw_dy = ctx.uv.y - bar_pos;
        let wrap_dy = raw_dy - floor(raw_dy + 0.5);

        let lead_core = exp(-(wrap_dy * wrap_dy) / (2.0 * 0.055 * 0.055));
        let trail_dist = max(-wrap_dy, 0.0);
        let trail_mask = 1.0 - fx_sstep(-0.004, 0.025, wrap_dy);
        let trail_decay = exp(-trail_dist * 5.8) * trail_mask;
        let refresh_env = clamp(lead_core * 0.90 + trail_decay * 0.58, 0.0, 1.0);

        bar_boost = refresh_env * 0.52 * ctx.motion;
        bar_glow = lead_core * 0.18 * ctx.motion;
        beam_bloom_mod = refresh_env * 0.14 * ctx.motion;

        let row_parity = row_idx - floor(row_idx * 0.5) * 2.0;
        let field_shimmer = sin(ph * 8.4 + row_parity * FX_PI + ctx.uv.y * 12.0);
        interlace_mod = 1.0 + field_shimmer * 0.11 * ctx.motion;
    }

    // Crisp luminance-modulated phosphor beams with low neighbor overlap (0.18) for authentic PVM dark gaps.
    let focus_eff = clamp(beam_focus + beam_bloom_mod, 0.0, 1.0);
    let sig_curr = fx_scanline_beam_sigma(c_curr, focus_eff);
    let sig_prev = fx_scanline_beam_sigma(c_prev, focus_eff);
    let sig_next = fx_scanline_beam_sigma(c_next, focus_eff);

    let w_curr = fx_scanline_gauss(dy_curr, sig_curr);
    let w_prev = fx_scanline_gauss(dy_prev, sig_prev);
    let w_next = fx_scanline_gauss(dy_next, sig_next);

    // Energy-compensated active beam peak so perceived brightness stays punchy across dark & bright scenes.
    let peak_comp = mix(1.54, 1.36, fx_sstep(0.15, 0.88, lum_curr));
    let beam_rgb = (c_curr * w_curr + (c_prev * w_prev + c_next * w_next) * 0.16) * peak_comp;

    // Low dark-phosphor floor (0.04..0.08) preserves unmistakable PVM raster gap contrast.
    let dark_w = 1.0 - fx_sstep(0.05, 0.50, lum_curr);
    let phosphor_floor = c_curr * (0.045 + 0.035 * dark_w);

    // Highlight-gated horizontal phosphor bleed along active scanlines.
    let h_bleed = (h_l + h_r) * (0.20 + 0.18 * ctx.param_b) * (0.28 + 0.72 * w_curr);

    var col = beam_rgb + phosphor_floor * (1.0 - w_curr * 0.75) + h_bleed;

    if (has_motion) {
        let bar_tint = mix(c_curr, vec3<f32>(0.82, 0.94, 1.0), 0.28);
        col = col * (interlace_mod + bar_boost) + bar_tint * bar_glow * (0.30 + 0.70 * w_curr);
    }

    // Resolution-locked Sony Trinitron vertical RGB micro-grille (energy-neutral mean = 1.0).
    let ag_pitch = max(1.0, ctx.px_scale);
    let ag_phase = (ctx.uv.x * ctx.res.x / ag_pitch) * (FX_TAU / 3.0);
    let ag_triad = vec3<f32>(
        0.5 + 0.5 * cos(ag_phase),
        0.5 + 0.5 * cos(ag_phase - FX_TAU * 0.33333334),
        0.5 + 0.5 * cos(ag_phase - FX_TAU * 0.66666667)
    );
    let ag_mask_amt = grille_amt * (1.0 - 0.40 * fx_sstep(0.55, 0.95, lum_curr));
    let ag_mask = mix(vec3<f32>(1.0), vec3<f32>(0.84) + ag_triad * 0.32, ag_mask_amt);
    col = col * ag_mask;

    let mono_phosphor = vec3<f32>(fx_luma(col)) * vec3<f32>(0.90, 0.96, 1.0);
    col = mix(mono_phosphor, col, clamp(ctx.color_mix, 0.0, 1.0));
    return fx_soft_shoulder(col);
}
