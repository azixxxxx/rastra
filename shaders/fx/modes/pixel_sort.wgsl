// MIT - Rastra v2.3.0 FX Mode 89: `pixel_sort`
// Crisp horizontal-default pixel sorting along bright ridges & sunlit spans using sharp
// rank selection (zero blurry ghosting) while anchoring dark foreground silhouettes cleanly (<= 9 mode taps).

fn ps_key(c: vec3<f32>) -> f32 {
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    return clamp(fx_luma(c) * 0.78 + hi * 0.22 + (hi - lo) * 0.18, 0.0, 1.35);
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

    // 9-sample span: i = 0 reuses ctx.rgb; i = 1..8 are 8 upstream taps (9 mode taps total!).
    var cols: array<vec3<f32>, 9>;
    var keys: array<f32, 9>;
    var mean_l = 0.0;
    let sub_jit = (h2 - 0.5) * (0.35 / 8.0);

    for (var i = 0; i < 9; i = i + 1) {
        var c_i = ctx.rgb;
        if (i > 0) {
            let u_lin = f32(i) / 8.0;
            let u = clamp(u_lin * 0.72 + u_lin * u_lin * 0.28 + sub_jit, 0.0, 1.0);
            c_i = fx_sample(fx_mirror_uv(ctx.uv - step_uv * u));
        }
        cols[i] = c_i;
        keys[i] = ps_key(c_i);
        mean_l = mean_l + fx_luma(c_i);
    }
    mean_l = mean_l / 9.0;

    // Adaptive threshold: stays selective on both dark night scenes AND bright sunlit skies.
    let base_thr = 0.14 + 0.30 * (1.0 - ctx.param_a) + (h1 - 0.5) * 0.10 + wave_thr;
    let bright_shift = fx_sstep(0.55, 0.88, mean_l) * 0.34;
    let thr_lo = clamp(base_thr + bright_shift, 0.07, 0.84);

    // Single-pass sharp rank accumulation & peak detection.
    var w_sum = 0.0;
    var max_k = 0.0;
    var min_k = 2.0;
    var peak_u = 0.0;
    var best_col = ctx.rgb;
    var weights: array<f32, 9>;

    for (var i = 0; i < 9; i = i + 1) {
        let u_lin = f32(i) / 8.0;
        let u = u_lin * 0.72 + u_lin * u_lin * 0.28;
        let k_i = keys[i];
        let reach = clamp((k_i - thr_lo) / max(1.08 - thr_lo, 0.14), 0.0, 1.0);
        let above = fx_sstep(thr_lo - 0.025, thr_lo + 0.065, k_i);
        let in_reach = 1.0 - fx_sstep(reach * 0.80, reach * 1.05 + 0.04, u);
        let wi = above * in_reach * (1.0 - 0.22 * u);
        weights[i] = wi;

        if (wi > 0.005) {
            w_sum = w_sum + wi;
            if (k_i > max_k) {
                max_k = k_i;
                peak_u = u;
                best_col = cols[i];
            }
            if (k_i < min_k) {
                min_k = k_i;
            }
        }
    }

    if (w_sum < 0.20) {
        return ctx.rgb;
    }

    // Sharp rank-matched selection (tight 900.0 temperature kernel -> solid graphic streaks, zero fuzzy ghosting).
    let fill_frac = clamp(w_sum / 4.2, 0.0, 1.0);
    let rank_t = clamp(peak_u * 0.76 + (1.0 - fill_frac) * 0.20 + flow_rank, 0.0, 1.0);
    let target_k = mix(max_k, min(min_k, max_k), rank_t * 0.82);

    var ranked_col = vec3<f32>(0.0);
    var ranked_w = 0.0;
    for (var i = 0; i < 9; i = i + 1) {
        let wi = weights[i];
        if (wi > 0.005) {
            let dk = keys[i] - target_k;
            let k_match = 1.0 / (0.0008 + dk * dk * 900.0);
            let rw = wi * k_match;
            ranked_col = ranked_col + cols[i] * rw;
            ranked_w = ranked_w + rw;
        }
    }

    var sorted_col = select(best_col, ranked_col / max(ranked_w, 1e-5), ranked_w > 1e-5);
    sorted_col = fx_adaptive_exposure(sorted_col, mean_l);

    // Crisp 1px strand definition & optional tint modulation.
    let strand_sheen = 1.0 + (h0 - 0.5) * 0.14 + (1.0 - peak_u) * 0.05;
    sorted_col = fx_soft_shoulder(sorted_col * strand_sheen);
    let tinted = sorted_col * (0.48 + 0.72 * ctx.tint);
    sorted_col = mix(tinted, sorted_col, ctx.color_mix);

    // Strict dark foreground silhouette anchor: never bleed bright streaks over sharp dark outlines.
    let self_key = keys[0];
    let is_dark_fg = 1.0 - fx_sstep(thr_lo * 0.45, thr_lo * 0.98, self_key);
    let silhouette_lock = is_dark_fg * fx_sstep(0.06, 0.24, perp_edge + (thr_lo - self_key));
    let cascade = fx_sstep(0.24, 1.35, w_sum);
    let sort_mix = clamp(cascade * (1.0 - silhouette_lock * 0.88) * (0.86 + 0.14 * fill_frac), 0.0, 0.96);

    let out_col = fx_mix_oklab(ctx.rgb, sorted_col, sort_mix);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
