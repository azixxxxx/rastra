// MIT - Rastra v2.4.0 FX Mode 89: `pixel_sort` (Segment-Locked AsdfPixelSort Directional Streaks)
// Segment-locked directional pixel sorting: every pixel in a staggered row interval evaluates the
// exact same 7 integer-snapped segment anchors, producing continuous solid 1px ribbons with ZERO
// dotted echo fans while anchoring dark foreground typography & silhouettes razor-sharp.
// HARD TAP CEILING: 8 taps at chroma=0, 10 taps at chroma>0 (ctx.rgb + 7 segment taps; DO NOT ADD TAPS!).

fn ps_key(c: vec3<f32>) -> f32 {
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    return clamp(fx_luma(c) * 0.70 + hi * 0.30 + (hi - lo) * 0.14, 0.0, 1.35);
}

fn ps_seg_tap(seg_origin_px: vec2<f32>, dir: vec2<f32>, seg_px: f32, frac_u: f32, inv_res: vec2<f32>) -> vec3<f32> {
    let pos_px = floor(seg_origin_px + dir * (seg_px * frac_u) + vec2<f32>(0.5, 0.5));
    return fx_sample(fx_mirror_uv(pos_px * inv_res));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;

    // Sliders: THRESH = param_a, SPAN = param_b, ANGLE = param_c.
    // ANGLE: 0.5 = horizontal (0 deg), 0.0 = -90 deg, 1.0 = +90 deg.
    let angle = (ctx.param_c - 0.5) * FX_PI;
    let dir = vec2<f32>(cos(angle), sin(angle));
    let perp = vec2<f32>(-dir.y, dir.x);

    // Crisp 1px..2px strand bands with organic row & cluster variation.
    let strand_w = max(1.0, floor(1.25 * max(ctx.px_scale, 0.80) * clamp(ctx.scale, 0.5, 2.2) + 0.5));
    let px = ctx.uv * res;
    let along = dot(px, dir);
    let across = dot(px, perp);
    let row_id = floor(across / strand_w);
    let grp_id = floor(row_id * 0.25);

    let h0 = fx_hash21(vec2<f32>(row_id, 19.37));
    let h1 = fx_hash21(vec2<f32>(row_id, 73.91));
    let h2 = fx_hash21(vec2<f32>(row_id, 149.13));
    let h_grp = fx_hash21(vec2<f32>(grp_id, 41.73));

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let slide_px = select(
        0.0,
        (phase * (28.0 + 36.0 * h1) + sin(phase * 1.6 + row_id * 0.05) * 18.0) * ctx.motion,
        has_motion
    );
    let wave_thr = select(
        0.0,
        sin(phase * 1.7 + row_id * 0.045 + h0 * FX_TAU) * 0.10 * ctx.motion,
        has_motion
    );

    // Staggered per-row segment length: compact enough to catch fine detail cleanly, wide enough for bold streaks.
    let row_len_mul = 0.48 + 1.04 * (h0 * 0.55 + h_grp * 0.45);
    let seg_px = max(16.0, (20.0 + 76.0 * ctx.param_b) * max(ctx.px_scale, 0.85) * row_len_mul);
    let seg_phase = (h2 * 1.73 + h_grp * 0.61) * seg_px + slide_px;

    let seg_coord = (along + seg_phase) / seg_px;
    let seg_id = floor(seg_coord);
    let seg_u = seg_coord - seg_id; // [0.0, 1.0) position along this locked segment

    // Exact origin pixel of this locked segment (shared identically by every pixel in the segment!).
    let seg_start_along = seg_id * seg_px - seg_phase;
    let seg_origin_px = dir * seg_start_along + perp * ((row_id + 0.5) * strand_w);

    // 7 fixed segment anchors + ctx.rgb = 8 taps (chroma=0) / 10 taps (chroma>0).
    let c0 = ctx.rgb;
    let s0 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.0714286, inv_res);
    let s1 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.2142857, inv_res);
    let s2 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.3571429, inv_res);
    let s3 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.5000000, inv_res);
    let s4 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.6428571, inv_res);
    let s5 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.7857143, inv_res);
    let s6 = ps_seg_tap(seg_origin_px, dir, seg_px, 0.9285714, inv_res);

    let k0 = ps_key(c0);
    let ks0 = ps_key(s0);
    let ks1 = ps_key(s1);
    let ks2 = ps_key(s2);
    let ks3 = ps_key(s3);
    let ks4 = ps_key(s4);
    let ks5 = ps_key(s5);
    let ks6 = ps_key(s6);

    let mean_l = (fx_luma(s0) + fx_luma(s1) + fx_luma(s2) + fx_luma(s3)
        + fx_luma(s4) + fx_luma(s5) + fx_luma(s6) + ctx.luma) * 0.125;

    // Scene-adaptive threshold: catches neon lights/moon on DARK, color bars & peaks on DETAIL,
    // and snow ridges/sun on BRIGHT without blurring dark text or flat skies.
    let h_seg = fx_hash21(vec2<f32>(seg_id + 3.1, row_id + 7.7));
    let base_thr = mix(0.68, 0.16, ctx.param_a) + (h_seg - 0.5) * 0.08 + wave_thr;
    let bright_shift = fx_sstep(0.48, 0.84, mean_l) * 0.34;
    let dark_bonus = (1.0 - fx_sstep(0.06, 0.26, mean_l)) * 0.14;
    let thr = clamp(base_thr + bright_shift - dark_bonus, 0.12, 0.86);

    // Anchor dark foreground structures (9pt black-on-white typography, Siemens spokes, bridge cables)
    // when embedded inside bright panels (mean_l > 0.35), while letting DARK-scene neon lights streak cleanly!
    let dark_anchor = fx_sstep(0.30, 0.52, mean_l) * (1.0 - fx_sstep(0.16, 0.36, k0));
    if (dark_anchor > 0.85) {
        return fx_soft_shoulder(c0);
    }

    // Gather segment-level statistics across the 7 fixed anchors (identical for every pixel in segment!).
    var active_cnt = 0.0;
    var max_k = -1.0;
    var min_k = 2.0;
    var max_col = c0;
    var first_u = 1.0;
    var last_u = 0.0;

    if (ks0 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.0714286); last_u = max(last_u, 0.0714286); if (ks0 > max_k) { max_k = ks0; max_col = s0; } min_k = min(min_k, ks0); }
    if (ks1 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.2142857); last_u = max(last_u, 0.2142857); if (ks1 > max_k) { max_k = ks1; max_col = s1; } min_k = min(min_k, ks1); }
    if (ks2 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.3571429); last_u = max(last_u, 0.3571429); if (ks2 > max_k) { max_k = ks2; max_col = s2; } min_k = min(min_k, ks2); }
    if (ks3 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.5000000); last_u = max(last_u, 0.5000000); if (ks3 > max_k) { max_k = ks3; max_col = s3; } min_k = min(min_k, ks3); }
    if (ks4 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.6428571); last_u = max(last_u, 0.6428571); if (ks4 > max_k) { max_k = ks4; max_col = s4; } min_k = min(min_k, ks4); }
    if (ks5 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.7857143); last_u = max(last_u, 0.7857143); if (ks5 > max_k) { max_k = ks5; max_col = s5; } min_k = min(min_k, ks5); }
    if (ks6 > thr) { active_cnt = active_cnt + 1.0; first_u = min(first_u, 0.9285714); last_u = max(last_u, 0.9285714); if (ks6 > max_k) { max_k = ks6; max_col = s6; } min_k = min(min_k, ks6); }

    if (active_cnt < 0.5) {
        return fx_soft_shoulder(c0);
    }

    // Continuous solid ribbon bounds anchored at the first qualifying bright emitter in the segment!
    // Length scales smoothly with active fill & peak luminance -> ZERO dotted 7-tap echo fans!
    let fill_frac = active_cnt / 7.0;
    let peak_boost = clamp((max_k - thr) / max(1.06 - thr, 0.18), 0.0, 1.0);
    let ribbon_start = max(first_u - 0.06, 0.0);
    let ribbon_len = clamp(max(last_u - first_u, 0.18) + (0.18 + 0.42 * peak_boost) * (0.45 + 0.55 * fill_frac), 0.20, 1.0);
    let ribbon_end = min(ribbon_start + ribbon_len, 1.0);

    if (seg_u < ribbon_start || seg_u > ribbon_end) {
        return fx_soft_shoulder(c0);
    }

    // Monotonic bright -> mid sorted rank position along the continuous ribbon.
    let local_t = clamp((seg_u - ribbon_start) / max(ribbon_end - ribbon_start, 0.05), 0.0, 1.0);
    var sorted_col = max_col;
    if (active_cnt >= 2.0) {
        let target_k = mix(max_k, min(min_k, max_k), local_t * 0.88);
        var best_err = abs(max_k - target_k);
        if (ks0 > thr && abs(ks0 - target_k) < best_err) { best_err = abs(ks0 - target_k); sorted_col = s0; }
        if (ks1 > thr && abs(ks1 - target_k) < best_err) { best_err = abs(ks1 - target_k); sorted_col = s1; }
        if (ks2 > thr && abs(ks2 - target_k) < best_err) { best_err = abs(ks2 - target_k); sorted_col = s2; }
        if (ks3 > thr && abs(ks3 - target_k) < best_err) { best_err = abs(ks3 - target_k); sorted_col = s3; }
        if (ks4 > thr && abs(ks4 - target_k) < best_err) { best_err = abs(ks4 - target_k); sorted_col = s4; }
        if (ks5 > thr && abs(ks5 - target_k) < best_err) { best_err = abs(ks5 - target_k); sorted_col = s5; }
        if (ks6 > thr && abs(ks6 - target_k) < best_err) { sorted_col = s6; }
    }

    // Crisp ribbon edges and row-selective comb gating (unsorted rows remain 100% razor-sharp).
    let tail_fade = 1.0 - fx_sstep(0.84, 1.0, local_t);
    let head_in = fx_sstep(0.0, 0.06, local_t);
    let row_gate = select(0.0, 1.0, h0 > 0.22 || k0 > thr);

    let strand_pop = 1.0 + (h1 - 0.5) * 0.10 - local_t * 0.10;
    sorted_col = clamp(sorted_col * strand_pop, vec3<f32>(0.0), vec3<f32>(1.0));
    let tinted = sorted_col * (0.50 + 0.70 * ctx.tint);
    sorted_col = mix(tinted, sorted_col, ctx.color_mix);

    let sort_mask = clamp(row_gate * head_in * tail_fade * (1.0 - dark_anchor) * fx_sstep(thr, thr + 0.05, max_k), 0.0, 1.0);
    let out_col = mix(c0, sorted_col, sort_mask);
    return fx_soft_shoulder(out_col);
}
