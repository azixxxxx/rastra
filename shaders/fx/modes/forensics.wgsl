// MIT - Rastra v2.3.0 FX Mode 87: `forensics` (Digital Forensics ELA & High-Frequency Residual Diagnostics)
// Extracts high-frequency luminance/chroma residuals, 3x3 Scharr edge energy, and simulated 8x8 DCT
// block-boundary variance, mapping them onto a deep-navy -> royal-blue -> cyan -> magenta -> hot-gold
// forensic false-color spectrum with hairline analytical telemetry grid and smart-motion diagnostic sweep.

fn forensics_palette(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let c0 = vec3<f32>(0.0314, 0.0667, 0.1804); // #08112E deep navy-indigo
    let c1 = vec3<f32>(0.0588, 0.2431, 0.7216); // electric royal blue
    let c2 = vec3<f32>(0.0314, 0.8314, 0.9608); // forensic cyan
    let c3 = vec3<f32>(0.9490, 0.1490, 0.7686); // neon magenta
    let c4 = vec3<f32>(1.0000, 0.8745, 0.2902); // hot gold peak
    let c5 = vec3<f32>(1.0000, 0.9725, 0.8392); // incandescent highlight core

    if (t < 0.24) {
        return mix(c0, c1, fx_sstep(0.0, 0.24, t));
    }
    if (t < 0.48) {
        return mix(c1, c2, fx_sstep(0.24, 0.48, t));
    }
    if (t < 0.74) {
        return mix(c2, c3, fx_sstep(0.48, 0.74, t));
    }
    if (t < 0.92) {
        return mix(c3, c4, fx_sstep(0.74, 0.92, t));
    }
    return mix(c4, c5, fx_sstep(0.92, 1.0, t));
}

fn forensics_telemetry_overlay(px: vec2<f32>, res: vec2<f32>, px_scale: f32) -> vec2<f32> {
    let line_w = max(1.0, 1.15 * px_scale);
    let cell = max(48.0, floor(96.0 * px_scale + 0.5));
    let gp = px - floor(px / cell) * cell;
    let dx_grid = min(gp.x, cell - gp.x);
    let dy_grid = min(gp.y, cell - gp.y);
    let gx = 1.0 - fx_sstep(0.0, line_w, dx_grid);
    let gy = 1.0 - fx_sstep(0.0, line_w, dy_grid);
    let major_grid = max(gx, gy);

    // Fine crosshair ticks at major grid intersections.
    let tick_len = 5.0 * px_scale;
    let cross_h = (1.0 - fx_sstep(0.0, line_w * 1.1, dy_grid)) * (1.0 - fx_sstep(tick_len - 0.5, tick_len + 0.5, dx_grid));
    let cross_v = (1.0 - fx_sstep(0.0, line_w * 1.1, dx_grid)) * (1.0 - fx_sstep(tick_len - 0.5, tick_len + 0.5, dy_grid));
    let grid_ticks = max(cross_h, cross_v);

    // Mirror pixel coordinates into top-left quadrant for symmetric 4-corner inspection brackets.
    let mpx = min(px, res - px);
    let inset = 26.0 * px_scale;
    let arm = 28.0 * px_scale;
    let thick = max(1.2, 1.5 * px_scale);
    let c_h = (1.0 - fx_sstep(0.0, thick, abs(mpx.y - inset)))
        * fx_sstep(inset - thick, inset, mpx.x)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.x));
    let c_v = (1.0 - fx_sstep(0.0, thick, abs(mpx.x - inset)))
        * fx_sstep(inset - thick, inset, mpx.y)
        * (1.0 - fx_sstep(inset + arm, inset + arm + thick, mpx.y));
    let corners = max(c_h, c_v);

    // Subtle calibration ruler ticks along outer margins.
    let ruler_step = max(16.0, floor(24.0 * px_scale + 0.5));
    let rx = px.x - floor(px.x / ruler_step) * ruler_step;
    let ry = px.y - floor(px.y / ruler_step) * ruler_step;
    let top_bot_ticks = (1.0 - fx_sstep(0.0, line_w, min(rx, ruler_step - rx)))
        * fx_sstep(inset * 0.55, inset * 0.65, mpx.y)
        * (1.0 - fx_sstep(inset * 0.92, inset * 1.02, mpx.y))
        * fx_sstep(inset + arm + 10.0 * px_scale, inset + arm + 14.0 * px_scale, mpx.x);
    let left_right_ticks = (1.0 - fx_sstep(0.0, line_w, min(ry, ruler_step - ry)))
        * fx_sstep(inset * 0.55, inset * 0.65, mpx.x)
        * (1.0 - fx_sstep(inset * 0.92, inset * 1.02, mpx.x))
        * fx_sstep(inset + arm + 10.0 * px_scale, inset + arm + 14.0 * px_scale, mpx.y);

    // Ultra-fine center diagnostic reticle.
    let c_off = abs(px - res * 0.5);
    let r_gap = 6.0 * px_scale;
    let r_arm = 16.0 * px_scale;
    let ret_h = (1.0 - fx_sstep(0.0, line_w, c_off.y))
        * fx_sstep(r_gap - 0.5, r_gap + 0.5, c_off.x)
        * (1.0 - fx_sstep(r_arm - 0.5, r_arm + 0.5, c_off.x));
    let ret_v = (1.0 - fx_sstep(0.0, line_w, c_off.x))
        * fx_sstep(r_gap - 0.5, r_gap + 0.5, c_off.y)
        * (1.0 - fx_sstep(r_arm - 0.5, r_arm + 0.5, c_off.y));

    let subtle_layer = clamp(major_grid * 0.45 + max(top_bot_ticks, left_right_ticks) * 0.85, 0.0, 1.0);
    let crisp_layer = clamp(max(max(corners, grid_ticks * 0.72), max(ret_h, ret_v) * 0.80), 0.0, 1.0);
    return vec2<f32>(subtle_layer, crisp_layer);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let px = ctx.uv * res;
    let nb = fx_neighborhood(ctx.uv, res);

    // 1. High-frequency luminance & chroma residuals from 3x3 neighborhood.
    let diff_rgb = abs(nb.rgb - nb.mean_rgb);
    let luma_res = abs(nb.local_contrast);
    let chroma_res = max(max(diff_rgb.r, diff_rgb.g), diff_rgb.b) - min(min(diff_rgb.r, diff_rgb.g), diff_rgb.b);
    let hf_rgb_res = length(diff_rgb) * 0.57735027;

    // 2. Simulated 8x8 DCT block quantization residual & cross-boundary seam variance.
    let blk_px = max(6.0, floor(8.0 * ctx.px_scale * clamp(ctx.scale, 0.65, 1.75) + 0.5));
    let bid = floor(px / blk_px);
    let bf = px - bid * blk_px;
    let inv_res = vec2<f32>(1.0) / res;

    let b00 = fx_sample((bid + vec2<f32>(0.25, 0.25)) * blk_px * inv_res);
    let b10 = fx_sample((bid + vec2<f32>(0.75, 0.25)) * blk_px * inv_res);
    let b01 = fx_sample((bid + vec2<f32>(0.25, 0.75)) * blk_px * inv_res);
    let b11 = fx_sample((bid + vec2<f32>(0.75, 0.75)) * blk_px * inv_res);
    let blk_dc = (b00 + b10 + b01 + b11) * 0.25;

    // Intra-block AC energy (variance from 8x8 DC component).
    let dct_ac_px = length(nb.rgb - blk_dc) * 0.57735027;
    let dct_ac_blk = (
        length(b00 - blk_dc) + length(b10 - blk_dc) +
        length(b01 - blk_dc) + length(b11 - blk_dc)
    ) * 0.14433757;

    // Cross-boundary variance between adjacent 8x8 DCT blocks.
    let adj_x = fx_sample((bid + vec2<f32>(1.5, 0.5)) * blk_px * inv_res);
    let adj_y = fx_sample((bid + vec2<f32>(0.5, 1.5)) * blk_px * inv_res);
    let seam_dx = length(blk_dc - adj_x) * 0.57735027;
    let seam_dy = length(blk_dc - adj_y) * 0.57735027;

    let edge_w = max(1.0, 1.1 * ctx.px_scale);
    let on_seam_x = 1.0 - fx_sstep(0.0, edge_w, min(bf.x, blk_px - bf.x));
    let on_seam_y = 1.0 - fx_sstep(0.0, edge_w, min(bf.y, blk_px - bf.y));
    let blk_seam = on_seam_x * seam_dx + on_seam_y * seam_dy;
    let blk_border = max(on_seam_x, on_seam_y);

    // Deterministic per-block quantization signature & anomaly score.
    let blk_hash = fx_hash21(bid + vec2<f32>(11.3, 47.9));
    let blk_anomaly = fx_sstep(0.04, 0.24, dct_ac_blk + 0.5 * max(seam_dx, seam_dy)) * (0.45 + 0.55 * blk_hash);

    // Combine into unified ELA diagnostic energy.
    let ela_gain = 1.65 + 1.85 * ctx.param_a;
    let blk_weight = 0.45 + 0.90 * ctx.param_b;
    let raw_ela = (
        hf_rgb_res * 1.45 +
        luma_res * 0.95 +
        chroma_res * 1.35 +
        nb.edge * 1.15 +
        nb.rms_contrast * 0.42 +
        dct_ac_px * 0.65 * blk_weight +
        blk_seam * 1.35 * blk_weight +
        blk_anomaly * 0.10 * blk_weight
    ) * ela_gain;

    // 3. Smart image-aware motion (100% bit-exact static when ctx.motion == 0.0).
    let motion_amt = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    var scan_beam = 0.0;
    var scan_wake = 0.0;
    var anomaly_pulse = 0.0;
    var scan_line_glow = 0.0;

    if (motion_amt > 0.0) {
        // Primary horizontal forensic sweep with crisp leading edge and luminescent decay wake.
        let sweep_x = fract(phase * 0.24 + 0.12);
        let dist_behind = fract(sweep_x - ctx.uv.x);
        scan_wake = (1.0 - fx_sstep(0.0, 0.34, dist_behind)) * motion_amt;
        let d_beam = min(abs(ctx.uv.x - sweep_x), 1.0 - abs(ctx.uv.x - sweep_x));
        scan_beam = (1.0 - fx_sstep(0.0, 0.0045 * ctx.px_scale, d_beam)) * motion_amt;
        scan_line_glow = (1.0 - fx_sstep(0.0, 0.032, d_beam)) * motion_amt;

        // Secondary vertical calibration scan wave for subtle full-frame diagnostic cadence.
        let sweep_y = fract(phase * 0.14 + 0.65);
        let d_y = min(abs(ctx.uv.y - sweep_y), 1.0 - abs(ctx.uv.y - sweep_y));
        let y_pulse = (1.0 - fx_sstep(0.0, 0.018, d_y)) * 0.35 * motion_amt;

        // Pulsing 8x8 DCT block-boundary anomalies synced to the sweep and per-block phase.
        let blk_osc = 0.5 + 0.5 * sin(phase * 3.4 + blk_hash * FX_TAU + (bid.x * 0.23 - bid.y * 0.17));
        anomaly_pulse = motion_amt * blk_anomaly * (0.28 + 0.72 * scan_wake) * (0.35 + 0.65 * blk_osc) + y_pulse * blk_anomaly;
    }

    // Perceptual compression of ELA intensity into [0, 1] spectrum coordinate.
    let boosted_ela = raw_ela * (1.0 + 0.55 * scan_wake + 0.85 * scan_line_glow) + anomaly_pulse * 0.42;
    let ela_norm = clamp(fx_pow_safe(clamp(boosted_ela, 0.0, 4.0) * 0.52, 0.66), 0.0, 1.0);

    // 4. Map to forensic false-color spectrum with legible deep navy-indigo base silhouette.
    let spec_col = forensics_palette(ela_norm);
    let base_navy = vec3<f32>(0.0314, 0.0667, 0.1804);
    let silhouette = base_navy * (0.52 + 0.68 * nb.mean_luma)
        + vec3<f32>(0.02, 0.06, 0.16) * fx_sstep(0.12, 0.88, nb.luma)
        + nb.rgb * vec3<f32>(0.07, 0.11, 0.18) * (0.35 + 0.65 * ctx.color_mix);

    // Blend silhouette base with false-color ELA spectrum so shadows stay readable navy-indigo.
    let ela_mix = fx_sstep(0.02, 0.34, ela_norm);
    var col = mix(silhouette, spec_col, 0.38 + 0.62 * ela_mix);

    // Highlight 8x8 DCT block boundaries on high-variance anomalies.
    let seam_vis = blk_border * fx_sstep(0.18, 0.72, blk_anomaly + anomaly_pulse * 0.9) * (0.22 + 0.55 * scan_wake + 0.35 * ctx.param_b);
    let seam_col = mix(vec3<f32>(0.08, 0.88, 1.0), vec3<f32>(1.0, 0.78, 0.28), fx_sstep(0.35, 0.85, anomaly_pulse + blk_seam * 2.5));
    col = col + seam_col * (seam_vis * 0.45);

    // Diagnostic scanner beam luminescence (zero when static).
    if (motion_amt > 0.0) {
        let beam_tint = mix(vec3<f32>(0.10, 0.90, 1.0), vec3<f32>(1.0, 0.88, 0.38), fx_sstep(0.35, 0.85, ela_norm));
        col = col + beam_tint * (scan_beam * 0.68 + scan_line_glow * 0.18 * (0.35 + 0.65 * ela_norm));
        col = col + vec3<f32>(0.95, 0.18, 0.78) * (anomaly_pulse * blk_border * 0.42);
    }

    // 5. Ultra-fine analytical telemetry grid & corner inspection ticks.
    let hud_strength = 0.35 + 0.65 * ctx.param_c;
    let hud = forensics_telemetry_overlay(px, res, ctx.px_scale);
    let grid_col = vec3<f32>(0.24, 0.76, 0.98);
    let tick_col = mix(vec3<f32>(0.36, 0.92, 1.0), vec3<f32>(1.0, 0.88, 0.42), scan_line_glow);
    col = mix(col, grid_col, hud.x * 0.14 * hud_strength);
    col = mix(col, tick_col, hud.y * 0.56 * hud_strength);

    return fx_soft_shoulder(col);
}
