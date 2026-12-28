// MIT - Rastra v2.4.0 FX Mode 85: `datamosh` (Authentic MPEG-4 I/P-Frame Macroblock Datamosh)
// Saliency-gated integer-pixel-snapped macroblock motion-vector displacement, crisp 8x8/16x16
// hard block edges, 4:2:0 YCbCr chroma lag, and clean unblurred unaffected zones
// (zero purple wash, zero synthetic wireframe outlines; 7 taps chroma=0, 9 taps chroma>0).

fn dm_rgb_to_ycbcr(c: vec3<f32>) -> vec3<f32> {
    let y = 0.299000 * c.r + 0.587000 * c.g + 0.114000 * c.b;
    let cb = -0.168736 * c.r - 0.331264 * c.g + 0.500000 * c.b;
    let cr = 0.500000 * c.r - 0.418688 * c.g - 0.081312 * c.b;
    return vec3<f32>(y, cb, cr);
}

fn dm_ycbcr_to_rgb(ycc: vec3<f32>) -> vec3<f32> {
    let r = ycc.x + 1.402000 * ycc.z;
    let g = ycc.x - 0.344136 * ycc.y - 0.714136 * ycc.z;
    let b = ycc.x + 1.772000 * ycc.y;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    // Sliders: BLOCK = param_a, DRIFT = param_b, SMEAR = param_c.
    let block_ctrl = clamp(ctx.param_a, 0.0, 1.0);
    let drift_ctrl = clamp(ctx.param_b, 0.0, 1.0);
    let smear_ctrl = clamp(ctx.param_c, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = ctx.motion;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Integer-snapped MPEG-4 16x16 macroblock & 8x8 sub-block grid.
    let mb_px = max(8.0, floor(mix(10.0, 30.0, block_ctrl) * max(ctx.px_scale, 0.75) * clamp(ctx.scale, 0.5, 2.2) + 0.5));
    let sub_px = max(4.0, floor(mb_px * 0.5 + 0.5));

    let mb_id = floor(px / mb_px);
    let mb_center_uv = clamp((mb_id + vec2<f32>(0.5, 0.5)) * mb_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));

    // Tap 1 (or 1..3 at chroma > 0): native full-resolution clean source pixel.
    let c_orig = fx_sample_rgb(ctx.uv, ctx.chroma);

    // Taps +3: macroblock activity & local gradient (center, +X, +Y).
    let c_mb = fx_sample(mb_center_uv);
    let c_rx = fx_sample(fx_mirror_uv(mb_center_uv + vec2<f32>(mb_px * inv_res.x, 0.0)));
    let c_dy = fx_sample(fx_mirror_uv(mb_center_uv + vec2<f32>(0.0, mb_px * inv_res.y)));

    let l_mb = fx_luma(c_mb);
    let g_mb = vec2<f32>(fx_luma(c_rx) - l_mb, fx_luma(c_dy) - l_mb);
    let act_col = length(c_mb - c_rx) + length(c_mb - c_dy) + length(c_orig - c_mb) * 0.65;
    let act = clamp(act_col * 2.15 + length(g_mb) * 2.5, 0.0, 1.6);

    // Coherent MPEG slice & 2x2 macroblock cluster hashes (sin-free polynomial).
    let slice_id = vec2<f32>(floor(mb_id.x * 0.25), floor(mb_id.y * 0.5));
    let cluster_id = floor(mb_id * 0.5);
    let h_mb = fx_hash22(mb_id + vec2<f32>(3.1, 7.7));
    let h_cluster = fx_hash22(cluster_id + vec2<f32>(29.3, 11.7));
    let h_slice = fx_hash22(slice_id + vec2<f32>(19.3, 5.9));

    // Stepped P-frame GOP cadence when motion > 0 (wrapped for 6h+ precision).
    var gop_shift = 0.0;
    var gop_gate = 0.0;
    var drift_mul = 1.0;
    if (has_motion) {
        let gop_t = phase * 3.0;
        let gop_idx = fx_step_wrap(floor(gop_t));
        let gop_next = fx_step_wrap(gop_idx + 1.0);
        let gop_ease = fx_sstep(0.0, 0.55, fract(gop_t));
        let ht0 = fx_hash22(slice_id + vec2<f32>(gop_idx * 17.3, gop_idx * 9.1));
        let ht1 = fx_hash22(slice_id + vec2<f32>(gop_next * 17.3, gop_next * 9.1));
        let h_dyn = mix(ht0, ht1, gop_ease);
        gop_shift = (h_dyn.x - 0.5) * 2.4 * m_amt;
        gop_gate = (h_dyn.y - 0.44) * 0.58 * m_amt;
        drift_mul = 1.0 + (0.60 * sin(phase * 1.9 + h_slice.y * FX_TAU) + 0.50 * h_dyn.x) * m_amt;
    }

    // Selective saliency-driven P-frame corridor: quiet sky/water stays 100% crisp & untouched!
    let active_sal = fx_sstep(0.035, 0.24, act);
    let slice_score = h_slice.x * 0.58 + h_cluster.x * 0.42 + gop_gate;
    let slice_thr = mix(0.82, 0.40, smear_ctrl);
    let in_corridor = select(0.0, 1.0, active_sal > 0.10 && slice_score > slice_thr);
    let in_burst = select(0.0, 1.0, active_sal > 0.30 && h_mb.x > mix(0.84, 0.52, smear_ctrl));
    let mosh_on = max(in_corridor, in_burst);

    let slice_dir = fx_norm_safe(
        vec2<f32>((h_slice.x - 0.5) * 2.8 + gop_shift, (h_slice.y - 0.5) * 0.65),
        vec2<f32>(1.0, 0.0)
    );
    let flow_dir = fx_norm_safe(mix(slice_dir, vec2<f32>(-g_mb.y, g_mb.x) * 3.0 + g_mb * 2.0, 0.30), slice_dir);

    // Integer-pixel snapped motion vector preserves 100% micro-sharpness inside displaced blocks!
    let mv_mag_px = mb_px * mix(0.75, 4.2, drift_ctrl) * (0.45 + 0.85 * h_cluster.y) * drift_mul;
    let mv_px = floor(flow_dir * mv_mag_px + vec2<f32>(0.5, 0.5));
    let mv_uv = mv_px * inv_res;

    // Occasional crisp integer macroblock copy jump on strong P-frame drops.
    let copy_on = select(0.0, 1.0, mosh_on > 0.5 && h_mb.y > (0.70 - 0.18 * smear_ctrl));
    let jump_px = vec2<f32>(
        floor((h_cluster.x - 0.5) * 4.0 + gop_shift) * mb_px,
        floor((h_cluster.y - 0.5) * 2.0) * mb_px
    ) * copy_on;

    let adv_uv = fx_mirror_uv(ctx.uv - mv_uv + jump_px * inv_res);

    // 8x8 sub-block DC center and 4:2:0 lagged chroma coordinate.
    let sub_id = floor(adv_uv * res / sub_px);
    let sub_uv = fx_mirror_uv((sub_id + vec2<f32>(0.5, 0.5)) * sub_px * inv_res);
    let chroma_off_px = floor((mv_px * (0.55 + 0.90 * smear_ctrl) + vec2<f32>(h_slice.x - 0.5, h_slice.y - 0.5) * mb_px * 0.75) + vec2<f32>(0.5, 0.5));
    let chroma_uv = fx_mirror_uv(adv_uv + chroma_off_px * inv_res);

    // Taps +3: displaced sharp pixel, 8x8 block DC, and lagged 4:2:0 chroma
    // (total 7 taps at chroma=0, 9 taps at chroma>0).
    let adv_rgb = fx_sample(adv_uv);
    let sub_rgb = fx_sample(sub_uv);
    let chroma_rgb = fx_sample(chroma_uv);

    // Recombine crisp displaced luma + 8x8 DCT residual quantization + lagged 4:2:0 CbCr.
    let ycc_hi = dm_rgb_to_ycbcr(adv_rgb);
    let ycc_dc = dm_rgb_to_ycbcr(sub_rgb);
    let ycc_ch = dm_rgb_to_ycbcr(chroma_rgb);

    let q_levels = mix(24.0, 5.0, clamp(0.25 + 0.55 * block_ctrl + 0.25 * smear_ctrl, 0.0, 1.0));
    let ac_raw = ycc_hi.x - ycc_dc.x;
    let ac_q = floor(ac_raw * q_levels + 0.5) / q_levels;
    let ac_mix = mix(0.25, 0.72, block_ctrl);
    let sub_h = fx_hash21(sub_id + vec2<f32>(11.3, 43.7));
    let flat_dc = select(0.0, 1.0, copy_on > 0.5 && sub_h > (0.76 - 0.14 * block_ctrl));
    let y_out = clamp(ycc_dc.x + mix(ac_raw, ac_q, ac_mix) * (1.0 - flat_dc * 0.82), 0.0, 1.0);
    let cb_out = mix(ycc_hi.y, floor(ycc_ch.y * q_levels + 0.5) / q_levels, clamp(0.45 + 0.50 * smear_ctrl, 0.0, 0.95));
    let cr_out = mix(ycc_hi.z, floor(ycc_ch.z * q_levels + 0.5) / q_levels, clamp(0.45 + 0.50 * smear_ctrl, 0.0, 0.95));
    let codec_rgb = dm_ycbcr_to_rgb(vec3<f32>(y_out, cb_out, cr_out));

    // Crisp hard macroblock selection: active blocks show pure sharp MPEG datamosh,
    // inactive blocks stay 100% untouched native pixels!
    var out_col = mix(c_orig, codec_rgb, mosh_on);
    let tinted = mix(vec3<f32>(fx_luma(out_col)) * ctx.tint, out_col, ctx.color_mix);
    return fx_soft_shoulder(tinted);
}
