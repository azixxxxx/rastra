// MIT - Rastra v2.3.0 FX Mode 85: `datamosh`
// Authentic MPEG-4 / DivX P-frame video compression datamosh:
// 16x16 macroblock motion-vector corridors, multi-step P-frame advection,
// 4:2:0 YCbCr chroma subsampling & drift, 8x8 DCT quantization, and corrupted macroblock bleed.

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

struct DmBlockMV {
    mv_uv: vec2<f32>,
    activity: f32,
    corrupt: f32,
    quant: f32,
    chroma_shift: vec2<f32>,
};

fn dm_block_mv(
    mb_id: vec2<f32>,
    mb_px: f32,
    res: vec2<f32>,
    phase: f32,
    motion: f32,
    smear_amt: f32,
    burst_rate: f32,
) -> DmBlockMV {
    let mb_uv = clamp((mb_id + vec2<f32>(0.5, 0.5)) * mb_px / res, vec2<f32>(0.0), vec2<f32>(1.0));
    let nb = fx_neighborhood(mb_uv, res);

    // Coherent GOP slice & 2x2 macroblock cluster hashes (sin-free polynomial).
    let slice_id = vec2<f32>(floor(mb_id.x * 0.20), floor(mb_id.y * 0.50));
    let band_id = vec2<f32>(floor(mb_id.x * 0.10), floor(mb_id.y * 0.3333));
    let cluster_id = floor(mb_id * 0.5);
    let h_mb = fx_hash22(mb_id + vec2<f32>(3.1, 7.7));
    let h_cluster = fx_hash22(cluster_id + vec2<f32>(29.3, 11.7));
    let h_slice = fx_hash22(slice_id + vec2<f32>(19.3, 5.9));
    let h_band = fx_hash22(band_id + vec2<f32>(41.7, 13.1));

    // Rhythmic P-frame burst stepping when motion > 0 (strictly 0 when static).
    var burst_wave = 0.0;
    var drift_mul = 1.0;
    var time_corrupt = 0.0;
    if (motion > 0.0001) {
        let gop_t = phase * 2.2;
        let gop_idx = floor(gop_t);
        let gop_frac = fract(gop_t);
        let step_ease = fx_sstep(0.0, 0.70, gop_frac);
        let h_t0 = fx_hash22(slice_id + vec2<f32>(gop_idx * 17.3, gop_idx * 9.1));
        let h_t1 = fx_hash22(slice_id + vec2<f32>((gop_idx + 1.0) * 17.3, (gop_idx + 1.0) * 9.1));
        let h_dyn = mix(h_t0, h_t1, step_ease);
        burst_wave = (h_dyn.x - 0.32) * 1.55 * motion;
        let corridor_pulse = sin(phase * 1.6 + h_slice.y * FX_TAU + band_id.y * 0.35);
        drift_mul = 1.0 + (0.60 * corridor_pulse + 0.70 * h_dyn.y) * motion;
        time_corrupt = fx_sstep(0.62, 0.94, h_dyn.y) * 0.42 * motion;
    }

    // Blend image tangent/gradient flow with coherent horizontal-biased P-frame slice vectors.
    let img_flow = fx_norm_safe(
        nb.tangent * 0.74 + vec2<f32>(nb.grad.x * 1.95, nb.grad.y * 0.48),
        vec2<f32>(1.0, 0.0)
    );
    let slice_flow = fx_norm_safe(
        vec2<f32>((h_slice.x - 0.5) * 2.8 + (h_band.x - 0.5) * 1.4, (h_slice.y - 0.5) * 0.55),
        vec2<f32>(1.0, 0.0)
    );
    let dir = fx_norm_safe(
        mix(slice_flow, img_flow, 0.42 + 0.40 * nb.coherence),
        vec2<f32>(1.0, 0.0)
    );

    // Saliency & edge energy: keeps dark quiet sky/water clean while driving sweeping P-frame corridors.
    let lum_gate = fx_sstep(0.08, 0.34, nb.luma + nb.edge * 2.0 + nb.saliency * 0.9);
    let feature_energy = clamp(
        nb.edge * 2.9 + nb.saliency * 1.05 + nb.rms_contrast * 0.85,
        0.0,
        1.5
    );

    let slice_gate = fx_sstep(0.50 - 0.22 * burst_rate, 0.90, h_slice.x * 0.58 + h_band.y * 0.42 + burst_wave * 0.35);
    let corridor = clamp(feature_energy * 0.82 + slice_gate * (0.22 + 0.78 * lum_gate) * fx_sstep(0.04, 0.25, feature_energy + nb.luma * 0.45), 0.0, 1.5);

    // Coherent macroblock displacement in pixels along P-frame corridors.
    let base_px = mb_px * (2.0 + 4.6 * smear_amt) * (0.65 + 0.55 * h_cluster.x + 0.20 * h_mb.x);
    let disp_px = dir * (base_px * corridor * drift_mul);
    let mv_uv = disp_px / res;

    // Coherent cluster/slice corrupted macroblock mask (no isolated confetti speckles in flat dark areas).
    let raw_corrupt = fx_sstep(0.72 - 0.18 * burst_rate, 0.96, h_cluster.y * 0.55 + h_slice.y * 0.45 + time_corrupt);
    let energy_gate = fx_sstep(0.16, 0.52, feature_energy + nb.saliency * 0.6);
    let corrupt = clamp(raw_corrupt * energy_gate * (0.35 + 0.65 * lum_gate), 0.0, 1.0);

    // 8x8 DCT quantization intensity higher in active or sliced macroblocks.
    let quant = clamp(0.14 + 0.48 * corridor + 0.44 * corrupt, 0.0, 1.0);

    // Stale chroma drift offset (MPEG-4 P-frame chroma lag).
    let chroma_shift = mv_uv * (0.60 + 0.95 * corrupt) + vec2<f32>(h_slice.x - 0.5, h_slice.y - 0.5) * (mb_px * 0.40 / res) * corrupt;

    return DmBlockMV(mv_uv, clamp(corridor, 0.0, 1.0), corrupt, quant, chroma_shift);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Crisp 16x16 macroblock grid scaled by resolution & ctx.scale.
    let mb_px = clamp(16.0 * max(ctx.px_scale, 0.65) * clamp(ctx.scale, 0.5, 2.5), 10.0, 48.0);
    let sub8_px = mb_px * 0.5;

    let smear_amt = clamp(0.25 + 0.95 * ctx.param_a, 0.15, 1.35);
    let chroma_corrupt = clamp(0.20 + 0.95 * ctx.param_b, 0.05, 1.35);
    let burst_rate = clamp(ctx.param_c, 0.0, 1.0);

    let px = ctx.uv * res;
    let mb_id = floor(px / mb_px);
    let mb_local = fract(px / mb_px);

    let mv0 = dm_block_mv(mb_id, mb_px, res, phase, ctx.motion, smear_amt, burst_rate);

    // Multi-step backward P-frame advection along piecewise-constant macroblock motion vectors.
    var adv_uv = ctx.uv;
    var total_act = mv0.activity;
    for (var step_i = 0; step_i < 3; step_i = step_i + 1) {
        let cur_mb = floor(clamp(adv_uv, vec2<f32>(0.0), vec2<f32>(0.9999)) * res / mb_px);
        let cur_mv = dm_block_mv(cur_mb, mb_px, res, phase, ctx.motion, smear_amt, burst_rate);
        let step_weight = select(0.38, 0.52, step_i == 0);
        adv_uv = clamp(adv_uv - cur_mv.mv_uv * step_weight, vec2<f32>(0.0), vec2<f32>(1.0));
        total_act = max(total_act, cur_mv.activity * (1.0 - f32(step_i) * 0.18));
    }

    // Occasional macroblock block-copy duplication (classic dropped I-frame P-frame artifact).
    let copy_h = fx_hash21(mb_id + vec2<f32>(71.3, 29.7));
    var copy_shift = vec2<f32>(0.0, 0.0);
    if (copy_h > 0.78 - 0.14 * burst_rate && mv0.activity > 0.28) {
        let jump_blocks = vec2<f32>(
            floor((fx_hash21(mb_id + vec2<f32>(13.1, 5.3)) - 0.5) * 4.0),
            floor((fx_hash21(mb_id + vec2<f32>(2.7, 37.9)) - 0.5) * 2.0)
        );
        copy_shift = jump_blocks * mb_px / res;
        if (ctx.motion > 0.0001) {
            let step_drift = floor(phase * 3.0 + copy_h * 4.0);
            let dir_sign = select(-1.0, 1.0, copy_h > 0.88);
            copy_shift = copy_shift + vec2<f32>(dir_sign * fract(step_drift * 0.25) * 2.0 * mb_px / res.x, 0.0) * ctx.motion;
        }
    }

    let luma_uv = clamp(adv_uv + copy_shift, vec2<f32>(0.0), vec2<f32>(1.0));
    let adv_rgb = fx_sample_rgb(luma_uv, ctx.chroma);

    // 8x8 DCT sub-block DC average for authentic MPEG-4 blockiness & quantization.
    let sub8_id = floor(luma_uv * res / sub8_px);
    let sub8_center_uv = clamp((sub8_id + vec2<f32>(0.5, 0.5)) * sub8_px / res, vec2<f32>(0.0), vec2<f32>(1.0));
    let sub8_rgb = fx_sample(sub8_center_uv);

    // 4:2:0 YCbCr chroma subsampling (coarser grid, plus stale chroma drift).
    let chroma_cell = mix(max(2.0 * ctx.px_scale, 2.0), sub8_px, clamp(0.35 + 0.65 * mv0.corrupt, 0.0, 1.0));
    let chroma_uv_raw = clamp(luma_uv + mv0.chroma_shift * chroma_corrupt, vec2<f32>(0.0), vec2<f32>(1.0));
    let chroma_uv_snap = clamp((floor(chroma_uv_raw * res / chroma_cell) + vec2<f32>(0.5, 0.5)) * chroma_cell / res, vec2<f32>(0.0), vec2<f32>(1.0));
    let chroma_rgb = fx_sample(chroma_uv_snap);

    let ycc_hi = dm_rgb_to_ycbcr(adv_rgb);
    let ycc_dc = dm_rgb_to_ycbcr(sub8_rgb);
    let ycc_ch = dm_rgb_to_ycbcr(chroma_rgb);

    // Quantize AC detail within 8x8 blocks (stronger on corrupted/active macroblocks).
    let ac_luma = ycc_hi.x - ycc_dc.x;
    let q_levels = mix(28.0, 6.0, clamp(mv0.quant * chroma_corrupt * 0.75, 0.0, 1.0));
    let ac_q = floor(ac_luma * q_levels + 0.5) / q_levels;
    let y_out = clamp(ycc_dc.x + mix(ac_luma, ac_q, clamp(0.35 + 0.55 * mv0.quant, 0.0, 0.92)), 0.0, 1.0);

    // Subsampled & quantized Cb/Cr with optional corrupted DivX chroma bleed.
    let c_levels = mix(24.0, 5.0, clamp(mv0.quant * chroma_corrupt * 0.8, 0.0, 1.0));
    var cb_out = floor(ycc_ch.y * c_levels + 0.5) / c_levels;
    var cr_out = floor(ycc_ch.z * c_levels + 0.5) / c_levels;

    // Authentic MPEG-4 emerald / magenta / cyan chroma corruption on flagged macroblock clusters.
    if (mv0.corrupt > 0.02) {
        let bleed_h = fx_hash22(floor(mb_id * 0.5) + vec2<f32>(53.1, 17.9));
        let lum_protect = fx_sstep(0.08, 0.30, y_out);
        let bleed_amt = mv0.corrupt * chroma_corrupt * 0.22 * lum_protect;
        // Shift Cb/Cr toward classic DivX green (-Cb, -Cr) or magenta (+Cb, +Cr) or cyan (+Cb, -Cr).
        let sign_cb = select(-1.0, 1.0, bleed_h.x > 0.48);
        let sign_cr = select(-1.0, 1.0, bleed_h.y > 0.56);
        cb_out = clamp(cb_out + sign_cb * bleed_amt, -0.48, 0.48);
        cr_out = clamp(cr_out + sign_cr * bleed_amt * 0.85, -0.48, 0.48);
    }

    var mosh_rgb = dm_ycbcr_to_rgb(vec3<f32>(y_out, cb_out, cr_out));

    // Subtle crisp 16x16 macroblock seam & 8x8 DCT ringing on high-displacement blocks.
    let edge_px = min(min(mb_local.x, 1.0 - mb_local.x), min(mb_local.y, 1.0 - mb_local.y)) * mb_px;
    let mb_seam = (1.0 - fx_sstep(0.0, 1.25, edge_px)) * mv0.activity * (0.14 + 0.22 * mv0.corrupt);
    let seam_lum = fx_sstep(0.08, 0.35, y_out);
    mosh_rgb = clamp(mosh_rgb + (sub8_rgb - mosh_rgb) * (mb_seam * 0.55) + vec3<f32>(mb_seam * 0.06 * seam_lum), vec3<f32>(0.0), vec3<f32>(1.0));

    // Respect ctx.color_mix & ctx.tint while keeping natural source palette at default color_mix.
    let tinted = clamp(mosh_rgb * mix(vec3<f32>(1.0), ctx.tint * 1.15, (1.0 - ctx.color_mix) * 0.45), vec3<f32>(0.0), vec3<f32>(1.0));

    // Blend cleanly: strong datamosh on active corridors, subtle 4:2:0/block codec texture elsewhere.
    let mix_amt = clamp(0.28 + 0.72 * fx_sstep(0.05, 0.55, total_act + mv0.corrupt * 0.5), 0.0, 1.0);
    return fx_soft_shoulder(mix(ctx.rgb, tinted, mix_amt));
}
