// MIT - Rastra v2.3.0 FX Mode 86: `digital_distortion` (DIGITAL DISTORT)
// Razor-sharp 2D digital broadcast / bitstream glitch corruption with variable-width
// macroblock tear slices, edge-focused 4-bit quantization & channel-inversion patches,
// crisp RGB sub-channel pulse desync, and fine horizontal sync jitter.

fn fx_quantize_4bit(c: vec3<f32>) -> vec3<f32> {
    return floor(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * 15.0 + vec3<f32>(0.5)) / 15.0;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let anim_on = select(0.0, 1.0, ctx.motion > 0.0001);
    let m_amp = ctx.motion * anim_on;

    let tear_amt = clamp(0.35 + 0.95 * ctx.param_a, 0.15, 1.35);
    let corrupt_amt = clamp(0.35 + 0.95 * ctx.param_b, 0.15, 1.35);
    let sync_amt = clamp(0.35 + 0.95 * ctx.param_c, 0.15, 1.35);
    let grid_scale = clamp(ctx.scale, 0.4, 2.5);

    // Stepped digital broadcast ticks (strictly 0.0 when ctx.motion == 0.0).
    let tick_coarse = floor(phase * 4.5) * anim_on;
    let tick_med = floor(phase * 9.0) * anim_on;
    let tick_fine = floor(phase * 18.0) * anim_on;

    // Rhythmic glitch burst envelope (1.0 when static, pulsed when animated).
    let burst_seed = fx_hash21(vec2<f32>(tick_coarse, 2.71)) * FX_TAU;
    let burst_wave = 0.5 + 0.5 * sin(phase * 3.2 + burst_seed);
    let burst = mix(1.0, 0.80 + 0.65 * fx_sstep(0.28, 0.82, burst_wave), m_amp);

    // 1. Coarse variable-width rectangular macroblock tear slices.
    let coarse_rows = max(7.0, floor(13.0 / grid_scale));
    let cy_f = ctx.uv.y * coarse_rows;
    let cy = floor(cy_f);
    let cy_local = cy_f - cy;
    let crow_h = fx_hash22(vec2<f32>(cy, tick_coarse * 0.73 + 3.17));
    let coarse_cols = floor(2.0 + crow_h.x * 5.0);
    let cx_f = ctx.uv.x * coarse_cols + crow_h.y * 1.37;
    let cx = floor(cx_f);
    let cx_local = cx_f - cx;
    let ch = fx_hash22(vec2<f32>(cx, cy) + vec2<f32>(tick_coarse * 1.31 + 5.7, tick_coarse * 0.59 + 13.3));
    let coarse_on = select(0.0, 1.0, ch.x > (0.72 - 0.06 * tear_amt));
    let coarse_jump = (ch.y * 2.0 - 1.0) * (0.052 + 0.068 * tear_amt) * coarse_on * burst;
    let coarse_vjump = select(0.0, (crow_h.y - 0.5) * 0.020 * tear_amt * burst, ch.x > 0.90);

    // 2. Medium variable-width rectangular macroblock tear slices.
    let med_rows = max(16.0, floor(34.0 / grid_scale));
    let my_f = ctx.uv.y * med_rows;
    let my = floor(my_f);
    let my_local = my_f - my;
    let mrow_h = fx_hash22(vec2<f32>(my, tick_med * 0.89 + 17.4));
    let med_cols = floor(3.0 + mrow_h.x * 7.0);
    let mx_f = ctx.uv.x * med_cols + mrow_h.y * 2.13;
    let mx = floor(mx_f);
    let mh = fx_hash22(vec2<f32>(mx, my) + vec2<f32>(tick_med * 1.17 + 9.2, tick_coarse * 0.43 + 29.1));
    let med_on = select(0.0, 1.0, mh.x > (0.74 - 0.06 * tear_amt));
    let med_jump = (mh.y * 2.0 - 1.0) * (0.024 + 0.040 * tear_amt) * med_on * burst;

    // 3. Fine horizontal sync jitter (thin broadcast scan-strips).
    let sync_rows = clamp(floor(ctx.res.y / max(3.0 * ctx.px_scale, 2.0)), 96.0, 240.0);
    let sy = floor(ctx.uv.y * sync_rows);
    let sh = fx_hash22(vec2<f32>(sy, tick_fine * 0.97 + 41.3));
    let sync_kick = select(0.0, 1.0, sh.x > (0.85 - 0.05 * sync_amt));
    let micro_jitter = (sh.y - 0.5) * 0.0032 * sync_amt * (0.55 + 0.45 * burst);
    let fine_jump = (sh.y * 2.0 - 1.0) * 0.018 * sync_amt * sync_kick * burst + micro_jitter;

    let total_x_jump = coarse_jump + med_jump + fine_jump;
    let tear_mask = clamp(coarse_on * 0.85 + med_on * 0.65 + sync_kick * 0.45, 0.0, 1.0);
    let uv_tear = clamp(
        ctx.uv + vec2<f32>(total_x_jump, coarse_vjump),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0)
    );

    // 4. Image-aware neighborhood analysis for edge-focused corruption & saliency.
    let nb = fx_neighborhood(uv_tear, ctx.res);
    let edge_sal = clamp(
        fx_sstep(0.022, 0.13, nb.edge) * 0.78 + nb.saliency * 0.48 + nb.coherence * 0.22,
        0.0,
        1.0
    );

    // 5. Crisp RGB sub-channel pulse desync.
    let rgb_pulse = mix(
        1.0,
        0.72 + 0.68 * abs(sin(phase * 4.4 + my * 0.65 + ch.y * FX_TAU)),
        m_amp
    );
    let px_step = max(1.0, ctx.px_scale) / max(ctx.res.x, 1.0);
    let desync_mag = (0.0032 + 0.0058 * sync_amt + 0.0045 * ctx.chroma)
        * (0.42 + 0.85 * edge_sal + 1.05 * tear_mask)
        * rgb_pulse;
    let desync_x = max(desync_mag, px_step * (1.2 + 2.8 * tear_mask));
    let desync_y = (mh.y - 0.5) * 0.0038 * sync_amt * tear_mask * rgb_pulse;

    let col_r = fx_sample(uv_tear + vec2<f32>(desync_x, desync_y)).r;
    let col_g = nb.rgb.g;
    let col_b = fx_sample(uv_tear - vec2<f32>(desync_x * 1.15, -desync_y * 0.5)).b;
    var col = vec3<f32>(col_r, col_g, col_b);

    // 6. Edge-focused 4-bit color quantization & horizontal rectangular corruption strips.
    let strip_rows = max(24.0, floor(46.0 / grid_scale));
    let py = floor(ctx.uv.y * strip_rows);
    let prow_h = fx_hash22(vec2<f32>(py, tick_med * 0.79 + 31.1));
    let strip_cols = floor(5.0 + prow_h.x * 10.0);
    let px_id = floor(ctx.uv.x * strip_cols + prow_h.y * 1.9);
    let ph = fx_hash22(vec2<f32>(px_id, py) + vec2<f32>(tick_med * 1.09 + 7.9, tick_coarse * 0.67 + 23.7));

    // Focus corruption strips dynamically near salient edges and active macroblock tears,
    // keeping quiet sky/water backgrounds clean instead of noisy confetti.
    let edge_focus = fx_sstep(0.16, 0.54, edge_sal * 1.15 + nb.saliency * 0.35 + tear_mask * 0.28);
    let strip_gate = select(0.0, 1.0, ph.x > (0.64 - 0.14 * edge_sal - 0.10 * corrupt_amt));

    // Subtle 4-bit quantization across torn slices, active strips, and salient edges.
    let q4 = fx_quantize_4bit(col);
    let q_mix = clamp(0.12 + 0.48 * tear_mask + 0.42 * edge_focus * strip_gate + 0.24 * edge_sal * corrupt_amt, 0.0, 0.94);
    col = mix(col, q4, q_mix);

    // Guard dark backgrounds so corruption strips never crush shadows to black.
    let bg_guard = fx_sstep(0.05, 0.24, nb.luma + edge_sal * 0.42);
    let inv_mix = strip_gate * edge_focus * bg_guard * clamp(0.42 + 0.44 * corrupt_amt, 0.0, 0.88);

    if (inv_mix > 0.001) {
        var corrupted = q4;
        if (ph.y > 0.68) {
            // Selective red-channel inversion (razor-sharp cyan/red digital bit-flip).
            corrupted = vec3<f32>(1.0 - q4.r, q4.g, clamp(q4.b * 1.14, 0.0, 1.0));
        } else if (ph.y > 0.38) {
            // Selective green-channel inversion (magenta/green bitstream error).
            corrupted = vec3<f32>(clamp(q4.r * 1.10, 0.0, 1.0), 1.0 - q4.g, q4.b);
        } else {
            // Crisp RGB channel permutation (packet color-plane swap).
            corrupted = vec3<f32>(q4.b, q4.r, q4.g);
        }
        // Keep corrupted strip luminance anchored near source so dark areas stay balanced.
        let src_l = max(fx_luma(col), 0.05);
        let cor_l = max(fx_luma(corrupted), 0.05);
        let luma_bal = clamp(mix(1.0, src_l / cor_l, 0.42), 0.58, 1.42);
        col = mix(col, clamp(corrupted * luma_bal, vec3<f32>(0.0), vec3<f32>(1.0)), inv_mix);
    }

    // 7. Razor-sharp bitstream tear boundary & digital scan-tick accents (non-darkening).
    let coarse_edge = select(
        0.0,
        1.0,
        (coarse_on > 0.5) && (cy_local < 0.042 || cx_local < 0.012)
    );
    let med_edge = select(0.0, 1.0, (med_on > 0.5) && (my_local < 0.070));
    let seam = clamp(coarse_edge * 0.55 + med_edge * 0.35, 0.0, 0.75);
    let seam_tint = select(vec3<f32>(0.18, 0.90, 1.0), vec3<f32>(1.0, 0.22, 0.68), ch.y > 0.5);
    col = col + seam_tint * (seam * (0.08 + 0.16 * edge_sal) * (0.30 + 0.70 * bg_guard));

    // Gentle high-frequency digital scanline shimmer (centered around 1.0 so darks never crush).
    let scan_parity = fract(sy * 0.5);
    let scan_mod = 1.0 + (scan_parity - 0.5) * 0.055 * (0.30 + 0.70 * tear_mask);
    col = col * scan_mod;

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
