// MIT - Rastra v2.3.0 FX Mode 86: `digital_distortion`
// Broadcast RGB phosphor scan-bar grating + structured translucent green/cyan/magenta
// macroblocks + controlled horizontal sync tears preserving subject clarity (<= 5 mode taps).

fn dd_quantize_4bit(c: vec3<f32>) -> vec3<f32> {
    return floor(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * 15.0 + vec3<f32>(0.5)) / 15.0;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let tear_amt = clamp(0.30 + 0.90 * ctx.param_a, 0.15, 1.30);
    let block_amt = clamp(0.30 + 0.90 * ctx.param_b, 0.15, 1.30);
    let bar_amt = clamp(0.28 + 0.72 * ctx.param_c, 0.15, 1.05);
    let grid_scale = clamp(ctx.scale, 0.45, 2.2);

    // Stepped broadcast interference ticks (strictly 0 when static; wrapped for 6h+ precision).
    let tick_c = select(0.0, fx_step_wrap(floor(phase * 4.2)), has_motion);
    let tick_f = select(0.0, fx_step_wrap(floor(phase * 11.0)), has_motion);
    let burst = mix(1.0, 0.78 + 0.58 * (0.5 + 0.5 * sin(phase * 3.1 + fx_hash21(vec2<f32>(tick_c, 3.7)) * FX_TAU)), m_amt);

    // 1. Controlled horizontal broadcast sync tears (sleek, structured bands).
    let band_rows = max(10.0, floor(18.0 / grid_scale));
    let by = floor(ctx.uv.y * band_rows);
    let bh = fx_hash22(vec2<f32>(by, tick_c * 0.73 + 5.1));
    let band_on = select(0.0, 1.0, bh.x > (0.76 - 0.08 * tear_amt));
    let band_jump = (bh.y * 2.0 - 1.0) * (0.016 + 0.026 * tear_amt) * band_on * burst;

    let fine_rows = clamp(floor(res.y / max(4.0 * ctx.px_scale, 3.0)), 64.0, 180.0);
    let fy = floor(ctx.uv.y * fine_rows);
    let fh = fx_hash22(vec2<f32>(fy, tick_f * 0.91 + 23.7));
    let fine_kick = select(0.0, 1.0, fh.x > (0.88 - 0.05 * tear_amt));
    let fine_jump = (fh.y * 2.0 - 1.0) * 0.012 * tear_amt * fine_kick * burst;

    let tear_mask = clamp(band_on * 0.85 + fine_kick * 0.55, 0.0, 1.0);
    let uv_tear = fx_mirror_uv(ctx.uv + vec2<f32>(band_jump + fine_jump, 0.0));

    // Structured broadcast macroblock coordinates (16..32px scaled).
    let blk_px = clamp(22.0 * max(ctx.px_scale, 0.65) * grid_scale, 14.0, 44.0);
    let blk_id = floor(px / vec2<f32>(blk_px * 1.45, blk_px * 0.85));
    let blk_local = fract(px / vec2<f32>(blk_px * 1.45, blk_px * 0.85));
    let blk_uv = fx_mirror_uv((blk_id + vec2<f32>(0.5, 0.5)) * vec2<f32>(blk_px * 1.45, blk_px * 0.85) * inv_res);

    // 2. Crisp RGB sub-channel desync + 5 total mode taps.
    let desync_x = (0.0028 + 0.0046 * tear_amt + 0.0055 * ctx.chroma) * (0.45 + 0.85 * tear_mask) * burst;
    let desync_y = (bh.y - 0.5) * 0.0022 * tear_mask * burst;

    let c_r = fx_sample(fx_mirror_uv(uv_tear + vec2<f32>(desync_x, desync_y))).r;
    let c_mid = fx_sample(uv_tear);
    let c_b = fx_sample(fx_mirror_uv(uv_tear - vec2<f32>(desync_x * 1.1, -desync_y * 0.5))).b;
    let c_blk = fx_sample(blk_uv);
    let c_edge = fx_sample(fx_mirror_uv(uv_tear + vec2<f32>(0.0, 2.0 * ctx.px_scale * inv_res.y)));

    var col = vec3<f32>(c_r, c_mid.g, c_b);
    let edge_sal = clamp(length(c_mid - c_edge) * 3.6 + length(c_mid - c_blk) * 1.4, 0.0, 1.0);

    // 3. Structured translucent green/cyan/magenta broadcast macroblocks clustered in coherent bands near edges.
    let blk_row_h = fx_hash22(vec2<f32>(blk_id.y, tick_c * 0.61 + 17.3));
    let blk_h = fx_hash22(blk_id + vec2<f32>(tick_c * 1.13 + 7.9, tick_f * 0.27 + 31.1));
    let band_cluster = fx_sstep(0.44 - 0.14 * block_amt, 0.84, blk_row_h.x * 0.65 + blk_h.x * 0.35);
    let blk_gate = select(0.0, 1.0, band_cluster * (0.28 + 1.05 * edge_sal + 0.52 * tear_mask) > (0.58 - 0.14 * block_amt));

    if (blk_gate > 0.5) {
        let q_blk = dd_quantize_4bit(mix(col, c_blk, 0.52));
        var pkt_tint = vec3<f32>(0.173, 0.961, 0.604); // #2CF59A broadcast emerald-green
        if (blk_h.y > 0.68) {
            pkt_tint = vec3<f32>(0.141, 0.910, 1.000); // #24E8FF broadcast cyan
        } else if (blk_h.y > 0.46) {
            pkt_tint = vec3<f32>(1.000, 0.220, 0.596); // #FF3898 broadcast magenta
        }
        let blk_lum = max(fx_luma(q_blk), 0.10);
        let tinted_blk = mix(q_blk, q_blk * 0.52 + pkt_tint * (0.28 + 0.42 * blk_lum), 0.56);
        let blk_glow = fx_bright_pass(tinted_blk, 0.34) * 0.26;
        col = mix(col, clamp(tinted_blk + blk_glow, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(0.46 + 0.24 * block_amt, 0.0, 0.72));
    }

    // 4. Translucent rainbow RGB phosphor scan-bar grating (energy-neutral mean = 1.0).
    let triad_pitch = max(3.0 * ctx.px_scale, 3.0);
    let sub_phase = (px.x / triad_pitch) * FX_TAU;
    let rgb_cols = vec3<f32>(
        0.5 + 0.5 * cos(sub_phase),
        0.5 + 0.5 * cos(sub_phase - FX_TAU * 0.33333334),
        0.5 + 0.5 * cos(sub_phase - FX_TAU * 0.66666667)
    );
    let hbar_pitch = max(2.2 * ctx.px_scale, 2.0);
    let hbar_wave = 0.5 + 0.5 * cos((px.y / hbar_pitch) * FX_TAU + select(0.0, phase * 4.5, has_motion));
    let scan_grate = mix(vec3<f32>(1.0), (vec3<f32>(0.76) + rgb_cols * 0.48) * (0.86 + 0.28 * hbar_wave), clamp(0.24 + 0.36 * bar_amt, 0.0, 0.62));
    col = col * scan_grate;

    // 5. Crisp broadcast packet border & subtle rainbow scan highlight via fx_overlay_composite.
    let pkt_bx = min(blk_local.x, 1.0 - blk_local.x) * (blk_px * 1.45);
    let pkt_by = min(blk_local.y, 1.0 - blk_local.y) * (blk_px * 0.85);
    let pkt_edge = blk_gate * (1.0 - fx_sstep(0.5, 1.5 * ctx.px_scale, min(pkt_bx, pkt_by)));
    let edge_ink = mix(vec3<f32>(0.24, 0.96, 0.72), vec3<f32>(0.08, 0.32, 0.46), fx_sstep(0.55, 0.82, fx_luma(col)));
    let hi_glow = fx_bright_pass(col, 0.44) * vec3<f32>(0.22, 0.32, 0.28) * (0.25 + 0.55 * blk_gate);

    let out_col = fx_overlay_composite(col, pkt_edge * 0.65, edge_ink, hi_glow, 1.0);
    let final_col = mix(vec3<f32>(fx_luma(out_col)) * ctx.tint, out_col, ctx.color_mix);
    return fx_soft_shoulder(final_col);
}
