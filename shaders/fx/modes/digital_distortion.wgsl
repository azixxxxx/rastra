// MIT - Rastra v2.4.0 FX Mode 86: `digital_distortion` (Broadcast SDI / DVB Packet Distortion)
// Razor-sharp unglitched photography with integer-pixel-snapped horizontal SDI sync tear bands,
// strictly localized RGB sub-block channel splits, and crisp 4-bit DVB error packets
// (zero global double-vision blur, clean 0.0 slider off-states; 5 taps chroma=0, 7 taps chroma>0).

fn dd_quantize_4bit(c: vec3<f32>) -> vec3<f32> {
    return floor(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * 15.0 + vec3<f32>(0.5)) / 15.0;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    // Sliders: CORRUPT = param_a, RGB = param_b, BANDS = param_c.
    let corrupt_amt = clamp(ctx.param_a, 0.0, 1.0);
    let rgb_amt = clamp(ctx.param_b, 0.0, 1.0);
    let bands_amt = clamp(ctx.param_c, 0.0, 1.0);
    let grid_scale = clamp(ctx.scale, 0.45, 2.2);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = ctx.motion;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let tick_c = select(0.0, fx_step_wrap(floor(phase * 4.5)), has_motion);
    let tick_f = select(0.0, fx_step_wrap(floor(phase * 12.0)), has_motion);
    let burst = mix(1.0, 0.78 + 0.56 * (0.5 + 0.5 * sin(phase * 3.1 + fx_hash21(vec2<f32>(tick_c, 3.7)) * FX_TAU)), m_amt);

    // 1. Crisp integer-pixel-snapped horizontal SDI sync tear bands (cleanly OFF at BANDS == 0.0).
    let band_rows = max(12.0, floor(22.0 / grid_scale));
    let by = floor(ctx.uv.y * band_rows);
    let bh = fx_hash22(vec2<f32>(by, tick_c * 0.73 + 5.1));
    let band_on = select(0.0, 1.0, bands_amt > 0.02 && bh.x > mix(0.94, 0.68, bands_amt));
    let band_jump_px = floor((bh.y * 2.0 - 1.0) * mix(6.0, 38.0, bands_amt) * max(ctx.px_scale, 0.8) * band_on * burst + 0.5);

    let fine_rows = clamp(floor(res.y / max(3.0 * ctx.px_scale, 3.0)), 72.0, 220.0);
    let fy = floor(ctx.uv.y * fine_rows);
    let fh = fx_hash22(vec2<f32>(fy, tick_f * 0.91 + 23.7));
    let fine_kick = select(0.0, 1.0, bands_amt > 0.02 && fh.x > mix(0.97, 0.85, bands_amt));
    let fine_jump_px = floor((fh.y * 2.0 - 1.0) * mix(4.0, 18.0, bands_amt) * max(ctx.px_scale, 0.8) * fine_kick * burst + 0.5);

    let tear_mask = max(band_on, fine_kick);
    let uv_tear = fx_mirror_uv(ctx.uv + vec2<f32>((band_jump_px + fine_jump_px) * inv_res.x, 0.0));

    // 2. Crisp DVB packet grid (integer-aligned rectangles).
    let blk_w = max(10.0, floor(24.0 * max(ctx.px_scale, 0.75) * grid_scale + 0.5));
    let blk_h = max(6.0, floor(12.0 * max(ctx.px_scale, 0.75) * grid_scale + 0.5));
    let blk_sz = vec2<f32>(blk_w, blk_h);
    let blk_id = floor(px / blk_sz);
    let blk_local = fract(px / blk_sz);
    let blk_uv = fx_mirror_uv((blk_id + vec2<f32>(0.5, 0.5)) * blk_sz * inv_res);

    // Tap 1 (or 1..3 at chroma > 0): untouched native crisp source pixel.
    let c_orig = fx_sample_rgb(ctx.uv, ctx.chroma);

    // Taps +4: torn center, integer-snapped RGB split taps, and packet center DC
    // (total 5 taps at chroma=0, 7 taps at chroma>0).
    let c_mid = fx_sample(uv_tear);
    let c_blk = fx_sample(blk_uv);

    // Gate DVB packets strictly on local edge/salience + major sync bands (never fine_kick on empty sky!).
    let blk_row_h = fx_hash22(vec2<f32>(blk_id.y, tick_c * 0.61 + 17.3));
    let blk_h_rnd = fx_hash22(blk_id + vec2<f32>(tick_c * 1.13 + 7.9, tick_f * 0.27 + 31.1));
    let local_sal = clamp(length(c_orig - c_blk) * 2.2 + length(c_mid - c_orig) * 1.2, 0.0, 1.0);
    let pkt_score = (blk_row_h.x * 0.55 + blk_h_rnd.x * 0.45) * (0.18 + 0.82 * local_sal + 0.38 * band_on);
    let blk_gate = select(0.0, 1.0, corrupt_amt > 0.02 && pkt_score > mix(0.95, 0.52, corrupt_amt));

    // STRICT ANTI-BLUR: RGB sub-channel split is ZERO outside active glitch tears/packets AND at RGB == 0.0!
    let glitch_active = max(tear_mask, blk_gate);
    let rgb_on = select(0.0, 1.0, rgb_amt > 0.01);
    let split_px = floor(mix(0.0, 12.0, rgb_amt) * rgb_on * max(ctx.px_scale, 0.8) * glitch_active * burst + 0.5);
    let split_y_px = floor((bh.y - 0.5) * 3.0 * tear_mask * rgb_amt * rgb_on + 0.5);
    let c_r = fx_sample(fx_mirror_uv(uv_tear + vec2<f32>(split_px * inv_res.x, split_y_px * inv_res.y))).r;
    let c_b = fx_sample(fx_mirror_uv(uv_tear - vec2<f32>(split_px * inv_res.x, 0.0))).b;

    // Outside active glitch bands/packets: return 100% razor-sharp native pixels!
    var col = c_orig;
    if (glitch_active > 0.5) {
        col = vec3<f32>(c_r, c_mid.g, c_b);

        if (blk_gate > 0.5) {
            // Preserve crisp internal packet detail (low 18% DC blend + sharp 4-bit quantization & chroma error).
            let q_blk = dd_quantize_4bit(mix(col, c_blk, 0.18));
            let pkt_lum = fx_luma(q_blk);
            var pkt_tint = vec3<f32>(0.16, 0.96, 0.62); // emerald SDI
            if (blk_h_rnd.y > 0.67) {
                pkt_tint = vec3<f32>(0.14, 0.90, 1.00); // cyan SDI
            } else if (blk_h_rnd.y > 0.38) {
                pkt_tint = vec3<f32>(1.00, 0.22, 0.60); // magenta SDI
            }
            let lum_gate = fx_sstep(0.03, 0.22, pkt_lum);
            let tinted_blk = mix(q_blk, q_blk * 0.60 + pkt_tint * (0.12 + 0.48 * pkt_lum), 0.54 * lum_gate);
            col = mix(col, clamp(tinted_blk, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(0.45 + 0.40 * corrupt_amt, 0.0, 0.85));

            // Razor-sharp 1px horizontal SDI sync dropout highlight on top edge of corrupted packets.
            let top_edge = 1.0 - fx_sstep(0.5, 1.4 * ctx.px_scale, blk_local.y * blk_h);
            col = mix(col, mix(pkt_tint, vec3<f32>(0.08, 0.26, 0.36), fx_sstep(0.55, 0.85, pkt_lum)), top_edge * 0.42 * lum_gate);
        }

        // Crisp 1px horizontal line-sync micro-contrast inside active tear bands only.
        let line_odd = select(0.95, 1.05, (u32(floor(px.y)) & 1u) == 0u);
        col = clamp(col * mix(1.0, line_odd, tear_mask * (0.40 + 0.45 * bands_amt)), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    let final_col = mix(vec3<f32>(fx_luma(col)) * ctx.tint, col, ctx.color_mix);
    return fx_soft_shoulder(final_col);
}
