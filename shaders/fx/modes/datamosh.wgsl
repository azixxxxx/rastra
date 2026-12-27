// MIT - Rastra v2.3.0 FX Mode 85: `datamosh`
// Editorial MPEG-4 P-frame datamosh: deep midnight violet-plum atmosphere,
// chunky quantized peach/cream/violet 8-bit macroblocks along salient corridors,
// 4:2:0 chroma lag, and crisp 1px dashed empty macroblock outlines (<= 6 mode taps).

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

fn dm_editorial_palette(lum: f32, h: f32) -> vec3<f32> {
    let plum = vec3<f32>(0.227, 0.129, 0.392);      // #3A2164 deep plum
    let violet = vec3<f32>(0.643, 0.357, 1.000);    // #A45BFF neon violet
    let peach = vec3<f32>(1.000, 0.800, 0.659);     // #FFCCA8 chunky peach
    let cream = vec3<f32>(1.000, 0.949, 0.863);     // #FFF2DC luminous cream
    let t = clamp(lum + (h - 0.5) * 0.24, 0.0, 1.0);
    if (t < 0.32) {
        return mix(plum, violet, fx_sstep(0.0, 0.32, t));
    }
    if (t < 0.68) {
        return mix(violet, peach, fx_sstep(0.32, 0.68, t));
    }
    return mix(peach, cream, fx_sstep(0.68, 1.0, t));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // 24x24 / 12x12 bold editorial macroblock grid scaled to output resolution.
    let mb_px = clamp(26.0 * max(ctx.px_scale, 0.70) * clamp(ctx.scale, 0.5, 2.2), 16.0, 56.0);
    let sub_px = mb_px * 0.5;
    let smear_amt = clamp(0.28 + 0.92 * ctx.param_a, 0.15, 1.35);
    let chroma_corrupt = clamp(0.25 + 0.90 * ctx.param_b, 0.10, 1.35);
    let burst_rate = clamp(ctx.param_c, 0.0, 1.0);

    let px = ctx.uv * res;
    let mb_id = floor(px / mb_px);
    let mb_local = fract(px / mb_px);
    let mb_center_uv = clamp((mb_id + vec2<f32>(0.5, 0.5)) * mb_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));

    // Taps 1-3: compute block stats ONCE (center, +X, +Y).
    let c_mb = fx_sample(mb_center_uv);
    let c_rx = fx_sample(fx_mirror_uv(mb_center_uv + vec2<f32>(mb_px * inv_res.x, 0.0)));
    let c_dy = fx_sample(fx_mirror_uv(mb_center_uv + vec2<f32>(0.0, mb_px * inv_res.y)));

    let l_mb = fx_luma(c_mb);
    let g_mb = vec2<f32>(fx_luma(c_rx) - l_mb, fx_luma(c_dy) - l_mb);
    let act_raw = length(c_mb - c_rx) + length(c_mb - c_dy);
    let act = clamp(act_raw * 1.85 + length(g_mb) * 2.2, 0.0, 1.5);

    // Coherent GOP slice & 2x2 cluster hashes (sin-free polynomial).
    let slice_id = vec2<f32>(floor(mb_id.x * 0.25), floor(mb_id.y * 0.50));
    let cluster_id = floor(mb_id * 0.5);
    let h_mb = fx_hash22(mb_id + vec2<f32>(3.1, 7.7));
    let h_cluster = fx_hash22(cluster_id + vec2<f32>(29.3, 11.7));
    let h_slice = fx_hash22(slice_id + vec2<f32>(19.3, 5.9));

    // Stepped P-frame GOP motion when ctx.motion > 0 (strictly 0 when static).
    var gop_shift = 0.0;
    var gop_gate = 0.0;
    var drift_mul = 1.0;
    if (has_motion) {
        let gop_t = phase * 2.1;
        let gop_idx = floor(gop_t);
        let gop_ease = fx_sstep(0.0, 0.72, fract(gop_t));
        let ht0 = fx_hash22(slice_id + vec2<f32>(gop_idx * 17.3, gop_idx * 9.1));
        let ht1 = fx_hash22(slice_id + vec2<f32>((gop_idx + 1.0) * 17.3, (gop_idx + 1.0) * 9.1));
        let h_dyn = mix(ht0, ht1, gop_ease);
        gop_shift = (h_dyn.x - 0.5) * 2.2 * m_amt;
        gop_gate = (h_dyn.y - 0.42) * 0.65 * m_amt;
        drift_mul = 1.0 + (0.65 * sin(phase * 1.7 + h_slice.y * FX_TAU) + 0.55 * h_dyn.x) * m_amt;
    }

    // Single cached P-frame advection vector (horizontal-biased slice corridor + block gradient).
    let slice_dir = fx_norm_safe(
        vec2<f32>((h_slice.x - 0.5) * 2.6 + gop_shift, (h_slice.y - 0.5) * 0.55),
        vec2<f32>(1.0, 0.0)
    );
    let flow_dir = fx_norm_safe(mix(slice_dir, vec2<f32>(-g_mb.y, g_mb.x) * 3.0 + g_mb * 2.0, 0.32), slice_dir);
    let lum_sal = fx_sstep(0.10, 0.55, l_mb + act * 0.85);
    let corridor = clamp(act * 0.78 + fx_sstep(0.46 - 0.22 * burst_rate, 0.88, h_slice.x * 0.55 + h_cluster.x * 0.45 + gop_gate) * (0.28 + 0.72 * lum_sal), 0.0, 1.35);

    let disp_px = flow_dir * (mb_px * (1.8 + 3.6 * smear_amt) * (0.55 + 0.65 * h_cluster.x) * corridor * drift_mul);
    let mv_uv = disp_px * inv_res;

    // Occasional macroblock block-copy jump on active clusters.
    let copy_on = select(0.0, 1.0, h_mb.y > (0.76 - 0.14 * burst_rate) && corridor > 0.26);
    let jump_uv = vec2<f32>(
        floor((h_cluster.x - 0.5) * 4.0 + gop_shift),
        floor((h_cluster.y - 0.5) * 2.0)
    ) * (mb_px * inv_res) * copy_on;

    let adv_uv = fx_mirror_uv(ctx.uv - mv_uv + jump_uv);
    let sub_id = floor(adv_uv * res / sub_px);
    let sub_uv = fx_mirror_uv((sub_id + vec2<f32>(0.5, 0.5)) * sub_px * inv_res);
    let chroma_drift = mv_uv * (0.65 + 0.85 * chroma_corrupt) + vec2<f32>(h_slice.x - 0.5, h_slice.y - 0.5) * (mb_px * 0.45 * inv_res);

    // Taps 4-6: advected detail, chunky 8-bit sub-block DC, and lagged 4:2:0 chroma (6 mode taps total).
    let adv_rgb = fx_sample(adv_uv);
    let sub_rgb = fx_sample(sub_uv);
    let chroma_rgb = fx_sample(fx_mirror_uv(adv_uv + chroma_drift));

    // Recombine advected luma + quantized AC + lagged chroma.
    let ycc_hi = dm_rgb_to_ycbcr(adv_rgb);
    let ycc_dc = dm_rgb_to_ycbcr(sub_rgb);
    let ycc_ch = dm_rgb_to_ycbcr(chroma_rgb);
    let q_amt = clamp(0.24 + 0.62 * corridor, 0.0, 1.0);
    let q_levels = mix(20.0, 5.0, q_amt * clamp(chroma_corrupt * 0.78, 0.0, 1.0));
    let ac_q = floor((ycc_hi.x - ycc_dc.x) * q_levels + 0.5) / q_levels;
    let y_out = clamp(ycc_dc.x + mix(ycc_hi.x - ycc_dc.x, ac_q, 0.45 + 0.45 * q_amt), 0.0, 1.0);
    let cb_out = floor(ycc_ch.y * q_levels + 0.5) / q_levels;
    let cr_out = floor(ycc_ch.z * q_levels + 0.5) / q_levels;
    let codec_rgb = dm_ycbcr_to_rgb(vec3<f32>(y_out, cb_out, cr_out));

    // Editorial Ref #43 midnight violet-plum atmosphere preserving continuous subject readability.
    let adapted = fx_adaptive_exposure(ctx.rgb, l_mb);
    let is_bright_bg = fx_sstep(0.55, 0.86, l_mb);
    let plum_wash = vec3<f32>(0.088, 0.056, 0.172) + adapted * vec3<f32>(0.76, 0.66, 0.96);
    let bright_grade = mix(adapted, adapted * vec3<f32>(0.93, 0.88, 0.99), 0.48);
    let atmo_base = mix(clamp(plum_wash, vec3<f32>(0.0), vec3<f32>(1.0)), bright_grade, is_bright_bg);
    var col = mix(atmo_base, codec_rgb, clamp(0.32 + 0.58 * fx_sstep(0.08, 0.62, corridor), 0.0, 0.90));

    // Chunky peach/cream/violet 8-bit filled macroblocks around salient & bright features.
    let sub_h = fx_hash22(sub_id + vec2<f32>(11.3, 43.7));
    let fill_score = act * 0.85 + fx_sstep(0.24, 0.82, fx_luma(sub_rgb)) * 0.28 + h_cluster.y * 0.28 + gop_gate * 0.50;
    let fill_thr = 0.78 - 0.16 * burst_rate;
    let is_filled = select(0.0, 1.0, fill_score > fill_thr && act > 0.08 && sub_h.x > (0.38 - 0.12 * burst_rate));

    if (is_filled > 0.5) {
        let ed_pal = dm_editorial_palette(fx_luma(sub_rgb), sub_h.y);
        let quant_sub = floor(sub_rgb * 5.0 + vec3<f32>(0.5)) / 5.0;
        let tile_col = mix(ed_pal, mix(ed_pal, quant_sub, 0.45), ctx.color_mix * 0.65);
        // Keep subtle sub-block inner bevel for crisp 8-bit square definition.
        let sl = fract(px / sub_px);
        let s_edge = min(min(sl.x, 1.0 - sl.x), min(sl.y, 1.0 - sl.y)) * sub_px;
        let bevel = 0.92 + 0.12 * fx_sstep(0.0, 1.5 * ctx.px_scale, s_edge);
        col = mix(col, clamp(tile_col * bevel, vec3<f32>(0.0), vec3<f32>(1.0)), 0.82);
    }

    // Crisp 1px dashed empty macroblock outlines strictly near salient/active zones (quiet sky stays clean).
    let dash_zone = select(
        0.0,
        1.0,
        (is_filled < 0.5)
            && (h_mb.x > (0.68 - 0.16 * burst_rate))
            && (corridor > 0.24 || (act > 0.12 && h_cluster.y > 0.58))
    );
    let bx = min(mb_local.x, 1.0 - mb_local.x) * mb_px;
    let by = min(mb_local.y, 1.0 - mb_local.y) * mb_px;
    let border_d = min(bx, by);
    let line_w = max(1.0, 1.15 * ctx.px_scale);
    let on_border = 1.0 - fx_sstep(line_w * 0.5, line_w * 1.25, border_d);
    let perim_px = select(mb_local.y * mb_px, mb_local.x * mb_px, by < bx);
    let dash_pat = select(0.0, 1.0, fract(perim_px / max(6.0 * ctx.px_scale, 4.0)) < 0.52);
    let dash_mask = dash_zone * on_border * dash_pat * (0.72 + 0.28 * fx_sstep(0.10, 0.55, corridor));

    // Light peach/lavender dashes on dark scenes; deep indigo-plum dashes on bright backgrounds.
    let dash_ink_dark = mix(vec3<f32>(1.0, 0.82, 0.68), vec3<f32>(0.76, 0.54, 1.0), h_mb.y);
    let dash_ink_light = vec3<f32>(0.18, 0.08, 0.34);
    let dash_ink = mix(dash_ink_dark, dash_ink_light, fx_sstep(0.48, 0.76, fx_luma(col)));
    let dash_glow = dash_ink_dark * (0.22 * dash_zone * (1.0 - fx_sstep(0.0, 3.5 * ctx.px_scale, border_d)) * (1.0 - is_bright_bg));

    let comp = fx_overlay_composite(col, dash_mask, dash_ink, dash_glow, 1.0);
    let tinted = mix(comp * mix(vec3<f32>(1.0), ctx.tint * 1.15, 0.45), comp, ctx.color_mix);
    return fx_soft_shoulder(tinted);
}
