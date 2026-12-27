// MIT - Rastra v2.3.0 FX Mode 89: `pixel_sort`
// Crisp horizontal-default pixel sorting along bright ridges & sunlit spans using sharp
// rank selection (zero blurry ghosting) while anchoring dark foreground silhouettes cleanly (<= 9 mode taps).

struct PsStats {
    w_sum: f32,
    max_k: f32,
    min_k: f32,
    peak_u: f32,
    best_col: vec3<f32>,
};

fn ps_key(c: vec3<f32>) -> f32 {
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    return clamp(fx_luma(c) * 0.78 + hi * 0.22 + (hi - lo) * 0.18, 0.0, 1.35);
}

fn ps_tap(uv: vec2<f32>, step_uv: vec2<f32>, u_base: f32, sub_jit: f32) -> vec3<f32> {
    let u = clamp(u_base + sub_jit, 0.0, 1.0);
    return fx_sample(fx_mirror_uv(uv - step_uv * u));
}

fn ps_weight(k_i: f32, thr_lo: f32, u: f32) -> f32 {
    let reach = clamp((k_i - thr_lo) / max(1.08 - thr_lo, 0.14), 0.0, 1.0);
    let above = fx_sstep(thr_lo - 0.025, thr_lo + 0.065, k_i);
    let in_reach = 1.0 - fx_sstep(reach * 0.80, reach * 1.05 + 0.04, u);
    return above * in_reach * (1.0 - 0.22 * u);
}

fn ps_acc_stat(st: PsStats, c: vec3<f32>, k: f32, w: f32, u: f32) -> PsStats {
    var out = st;
    if (w > 0.005) {
        out.w_sum = out.w_sum + w;
        if (k > out.max_k) {
            out.max_k = k;
            out.peak_u = u;
            out.best_col = c;
        }
        if (k < out.min_k) {
            out.min_k = k;
        }
    }
    return out;
}

fn ps_acc_rank(acc: vec4<f32>, c: vec3<f32>, k: f32, w: f32, target_k: f32) -> vec4<f32> {
    var out = acc;
    if (w > 0.005) {
        let dk = k - target_k;
        let rw = w / (0.0008 + dk * dk * 900.0);
        out = vec4<f32>(out.xyz + c * rw, out.w + rw);
    }
    return out;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;

    // Horizontal default at param_c = 0.5 (Ref #45), rotatable +/-90 deg.
    let angle = (ctx.param_c - 0.5) * FX_PI;
    let dir = vec2<f32>(cos(angle), sin(angle));
    let perp = vec2<f32>(-dir.y, dir.x);

    // Crisp 1-1.5px strand thickness with coherent row/group hash lengths.
    let strand_w = clamp(1.35 * ctx.px_scale * (0.78 + 0.44 * ctx.scale), 1.0, 2.4);
    let px = ctx.uv * res;
    let row_id = floor(dot(px, perp) / strand_w);
    let grp_id = floor(row_id * 0.25);

    let h0 = fx_hash21(vec2<f32>(row_id, 19.37));
    let h1 = fx_hash21(vec2<f32>(row_id, 73.91));
    let h2 = fx_hash21(vec2<f32>(row_id, 149.13));
    let h_grp = fx_hash21(vec2<f32>(grp_id, 41.73));

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_thr = select(
        0.0,
        (sin(phase * 1.65 + row_id * 0.048 + h0 * FX_TAU) * 0.12
            + sin(phase * 0.95 - ctx.uv.x * 3.8 + ctx.uv.y * 2.2) * 0.08) * ctx.motion,
        has_motion
    );
    let flow_len = select(
        0.0,
        (0.5 + 0.5 * sin(phase * 2.1 + h1 * FX_TAU + row_id * 0.028)) * 0.65 * ctx.motion,
        has_motion
    );
    let flow_rank = select(
        0.0,
        sin(phase * 1.8 + h2 * FX_TAU - dot(ctx.uv, dir) * 4.5) * 0.28 * ctx.motion,
        has_motion
    );

    // Tap 1: perpendicular neighbor for sharp dark-silhouette edge anchoring.
    let c_perp = fx_sample(fx_mirror_uv(ctx.uv + perp * (1.5 * ctx.px_scale * inv_res)));
    let perp_edge = length(ctx.rgb - c_perp);

    // Organic per-row streak reach (bold horizontal streaks across bright ridges & sunlit reflections).
    let row_len_mul = 0.50 + 1.00 * (h0 * 0.60 + h_grp * 0.40);
    let span_px = (96.0 + 195.0 * ctx.param_b) * ctx.px_scale * row_len_mul * (1.0 + flow_len);
    let step_uv = dir * span_px * inv_res;

    // 9-sample span: c0 reuses ctx.rgb; c1..c8 are 8 upstream taps (9 mode taps total, zero local arrays).
    let sub_jit = (h2 - 0.5) * (0.35 / 8.0);
    let c0 = ctx.rgb;
    let c1 = ps_tap(ctx.uv, step_uv, 0.094375, sub_jit);
    let c2 = ps_tap(ctx.uv, step_uv, 0.1975, sub_jit);
    let c3 = ps_tap(ctx.uv, step_uv, 0.309375, sub_jit);
    let c4 = ps_tap(ctx.uv, step_uv, 0.43, sub_jit);
    let c5 = ps_tap(ctx.uv, step_uv, 0.559375, sub_jit);
    let c6 = ps_tap(ctx.uv, step_uv, 0.6975, sub_jit);
    let c7 = ps_tap(ctx.uv, step_uv, 0.844375, sub_jit);
    let c8 = ps_tap(ctx.uv, step_uv, 1.0, sub_jit);

    let k0 = ps_key(c0);
    let k1 = ps_key(c1);
    let k2 = ps_key(c2);
    let k3 = ps_key(c3);
    let k4 = ps_key(c4);
    let k5 = ps_key(c5);
    let k6 = ps_key(c6);
    let k7 = ps_key(c7);
    let k8 = ps_key(c8);

    let mean_l = (fx_luma(c0) + fx_luma(c1) + fx_luma(c2) + fx_luma(c3) + fx_luma(c4)
        + fx_luma(c5) + fx_luma(c6) + fx_luma(c7) + fx_luma(c8)) / 9.0;

    // Adaptive threshold: stays selective on both dark night scenes AND bright sunlit skies.
    let base_thr = 0.14 + 0.30 * (1.0 - ctx.param_a) + (h1 - 0.5) * 0.10 + wave_thr;
    let bright_shift = fx_sstep(0.55, 0.88, mean_l) * 0.34;
    let thr_lo = clamp(base_thr + bright_shift, 0.07, 0.84);

    let w0 = ps_weight(k0, thr_lo, 0.0);
    let w1 = ps_weight(k1, thr_lo, 0.094375);
    let w2 = ps_weight(k2, thr_lo, 0.1975);
    let w3 = ps_weight(k3, thr_lo, 0.309375);
    let w4 = ps_weight(k4, thr_lo, 0.43);
    let w5 = ps_weight(k5, thr_lo, 0.559375);
    let w6 = ps_weight(k6, thr_lo, 0.6975);
    let w7 = ps_weight(k7, thr_lo, 0.844375);
    let w8 = ps_weight(k8, thr_lo, 1.0);

    var st = PsStats(0.0, 0.0, 2.0, 0.0, ctx.rgb);
    st = ps_acc_stat(st, c0, k0, w0, 0.0);
    st = ps_acc_stat(st, c1, k1, w1, 0.094375);
    st = ps_acc_stat(st, c2, k2, w2, 0.1975);
    st = ps_acc_stat(st, c3, k3, w3, 0.309375);
    st = ps_acc_stat(st, c4, k4, w4, 0.43);
    st = ps_acc_stat(st, c5, k5, w5, 0.559375);
    st = ps_acc_stat(st, c6, k6, w6, 0.6975);
    st = ps_acc_stat(st, c7, k7, w7, 0.844375);
    st = ps_acc_stat(st, c8, k8, w8, 1.0);

    var final_col = ctx.rgb;
    if (st.w_sum >= 0.20) {
        // Sharp rank-matched selection (tight 900.0 temperature kernel -> solid graphic streaks, zero fuzzy ghosting).
        let fill_frac = clamp(st.w_sum / 4.2, 0.0, 1.0);
        let rank_t = clamp(st.peak_u * 0.76 + (1.0 - fill_frac) * 0.20 + flow_rank, 0.0, 1.0);
        let target_k = mix(st.max_k, min(st.min_k, st.max_k), rank_t * 0.82);

        var r_acc = vec4<f32>(0.0);
        r_acc = ps_acc_rank(r_acc, c0, k0, w0, target_k);
        r_acc = ps_acc_rank(r_acc, c1, k1, w1, target_k);
        r_acc = ps_acc_rank(r_acc, c2, k2, w2, target_k);
        r_acc = ps_acc_rank(r_acc, c3, k3, w3, target_k);
        r_acc = ps_acc_rank(r_acc, c4, k4, w4, target_k);
        r_acc = ps_acc_rank(r_acc, c5, k5, w5, target_k);
        r_acc = ps_acc_rank(r_acc, c6, k6, w6, target_k);
        r_acc = ps_acc_rank(r_acc, c7, k7, w7, target_k);
        r_acc = ps_acc_rank(r_acc, c8, k8, w8, target_k);

        var sorted_col = select(st.best_col, r_acc.xyz / max(r_acc.w, 1e-5), r_acc.w > 1e-5);
        sorted_col = fx_adaptive_exposure(sorted_col, mean_l);

        // Crisp 1px strand definition & optional tint modulation.
        let strand_sheen = 1.0 + (h0 - 0.5) * 0.14 + (1.0 - st.peak_u) * 0.05;
        sorted_col = fx_soft_shoulder(sorted_col * strand_sheen);
        let tinted = sorted_col * (0.48 + 0.72 * ctx.tint);
        sorted_col = mix(tinted, sorted_col, ctx.color_mix);

        // Strict dark foreground silhouette anchor: never bleed bright streaks over sharp dark outlines.
        let is_dark_fg = 1.0 - fx_sstep(thr_lo * 0.45, thr_lo * 0.98, k0);
        let silhouette_lock = is_dark_fg * fx_sstep(0.06, 0.24, perp_edge + (thr_lo - k0));
        let cascade = fx_sstep(0.24, 1.35, st.w_sum);
        let sort_mix = clamp(cascade * (1.0 - silhouette_lock * 0.88) * (0.86 + 0.14 * fill_frac), 0.0, 0.96);

        final_col = clamp(fx_mix_oklab(ctx.rgb, sorted_col, sort_mix), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return final_col;
}
