// MIT - Rastra v2.3.0 FX Mode 89: `pixel_sort` (Smart Image-Aware Thresholded Pixel Sort)
// Iconic glitch-art directional pixel sorting along crisp 1-2px jittered columns using a
// 12-tap bounded span lookup with rank-weighted chroma grading and edge-anchored shadows.

fn fx_pixel_sort_key(c: vec3<f32>) -> f32 {
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    return clamp(fx_luma(c) + (hi - lo) * 0.24, 0.0, 1.25);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);

    // Directional sort basis: vertical at default param_c=0.5, angled up to +/-32 deg.
    let angle = (ctx.param_c - 0.5) * 1.12;
    let dir = vec2<f32>(sin(angle), cos(angle));
    let perp = vec2<f32>(dir.y, -dir.x);

    // Crisp 1-2px wide sort columns with per-column & cluster organic jitter.
    let col_w = clamp(1.45 * ctx.px_scale * (0.75 + 0.5 * ctx.scale), 1.0, 2.5);
    let px = ctx.uv * ctx.res;
    let col_id = floor(dot(px, perp) / col_w);
    let grp_id = floor(col_id * 0.25);

    let h0 = fx_hash21(vec2<f32>(col_id, 19.37));
    let h1 = fx_hash21(vec2<f32>(col_id, 73.91));
    let h2 = fx_hash21(vec2<f32>(col_id, 149.13));
    let h_grp = fx_hash21(vec2<f32>(grp_id, 41.73));

    // Smart image-aware motion: strictly 0.0 when ctx.motion == 0.0 for bit-exact static output.
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let wave_thr = select(
        0.0,
        (sin(phase * 1.7 + col_id * 0.055 + h0 * FX_TAU) * 0.11
            + sin(phase * 0.95 - ctx.uv.y * 4.2 + ctx.uv.x * 2.4) * 0.08) * ctx.motion,
        has_motion
    );
    let flow_len = select(
        0.0,
        (0.5 + 0.5 * sin(phase * 2.15 + h1 * FX_TAU + col_id * 0.032)) * 0.62 * ctx.motion,
        has_motion
    );
    let flow_rank = select(
        0.0,
        sin(phase * 1.85 + h2 * FX_TAU - ctx.uv.y * 5.0) * 0.24 * ctx.motion,
        has_motion
    );

    // Adaptive luminance threshold & organic per-column drip length.
    let col_len_mul = 0.42 + 0.88 * (h0 * 0.62 + h_grp * 0.38);
    let thr_lo = clamp(
        0.15 + 0.32 * (1.0 - ctx.param_a) + (h1 - 0.5) * 0.11 + wave_thr,
        0.07,
        0.72
    );
    let span_px = (68.0 + 156.0 * ctx.param_b) * ctx.px_scale * col_len_mul * (1.0 + flow_len);
    let step_uv = (dir * span_px) / ctx.res;

    // 12-tap bounded upstream span lookup along the sort column.
    var cols: array<vec3<f32>, 12>;
    var keys: array<f32, 12>;
    var weights: array<f32, 12>;
    let sub_jit = (h2 - 0.5) * (0.45 / 11.0);

    for (var i = 0; i < 12; i = i + 1) {
        let u_lin = f32(i) / 11.0;
        let u = clamp(u_lin * 0.68 + u_lin * u_lin * 0.32 + select(0.0, sub_jit, i > 0), 0.0, 1.0);
        let tap_uv = clamp(ctx.uv - step_uv * u, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
        let c_i = fx_sample(tap_uv);
        let k_i = fx_pixel_sort_key(c_i);

        // Bright & vivid sources cascade further downward; dark pixels stay anchored.
        let reach = clamp((k_i - thr_lo) / max(1.0 - thr_lo, 0.14), 0.0, 1.0);
        let above = fx_sstep(thr_lo - 0.03, thr_lo + 0.07, k_i);
        let in_reach = 1.0 - fx_sstep(reach * 0.78, reach * 1.04 + 0.05, u);
        let w_i = above * in_reach * (1.0 - 0.30 * u);

        cols[i] = c_i;
        keys[i] = k_i;
        weights[i] = w_i;
    }

    // Reject isolated 1-tap spikes (e.g. 1-2px horizontal lines) via 3-tap median key & neighbor support.
    var filt_keys: array<f32, 12>;
    var filt_w: array<f32, 12>;
    var w_sum = 0.0;
    var max_k = 0.0;
    var min_k = 2.0;
    var peak_u = 0.0;
    var best_col = ctx.rgb;

    for (var i = 0; i < 12; i = i + 1) {
        let ip = max(i - 1, 0);
        let inx = min(i + 1, 11);
        let kp = keys[ip];
        let kc = keys[i];
        let kn = keys[inx];
        let k_med = max(min(kp, kc), min(max(kp, kc), kn));
        let nbr_sup = clamp((weights[ip] + weights[inx]) * 0.85, 0.0, 1.0);
        let wi = weights[i] * nbr_sup;

        filt_keys[i] = k_med;
        filt_w[i] = wi;

        if (wi > 0.001) {
            w_sum = w_sum + wi;
            let u_lin = f32(i) / 11.0;
            let u = u_lin * 0.68 + u_lin * u_lin * 0.32;
            if (k_med > max_k) {
                max_k = k_med;
                peak_u = u;
                best_col = cols[i];
            }
            if (k_med < min_k) {
                min_k = k_med;
            }
        }
    }

    if (w_sum < 0.25) {
        return ctx.rgb;
    }

    // Rank-ordered target key along the dripping streak for sleek, smoothly graded chroma.
    let fill_frac = clamp(w_sum / 5.0, 0.0, 1.0);
    let rank_t = clamp(peak_u * 0.72 + (1.0 - fill_frac) * 0.24 + flow_rank, 0.0, 1.0);
    let target_k = mix(max_k, min(min_k, max_k), rank_t * 0.78);

    var ranked_col = vec3<f32>(0.0, 0.0, 0.0);
    var ranked_w = 0.0;
    for (var i = 0; i < 12; i = i + 1) {
        let wi = filt_w[i];
        if (wi > 0.001) {
            let dk = filt_keys[i] - target_k;
            let dk_raw = keys[i] - filt_keys[i];
            let spike_rej = 1.0 / (1.0 + dk_raw * dk_raw * 60.0);
            let k_match = 1.0 / (0.006 + dk * dk * 165.0);
            let rw = wi * k_match * spike_rej;
            ranked_col = ranked_col + cols[i] * rw;
            ranked_w = ranked_w + rw;
        }
    }

    var sorted_col = select(best_col, ranked_col / max(ranked_w, 1e-5), ranked_w > 1e-5);

    // Subtle 1-2px vertical strand definition & perceptual chroma polish.
    let strand_sheen = 1.0 + (h0 - 0.5) * 0.14 + (1.0 - peak_u) * 0.06;
    sorted_col = fx_soft_shoulder(sorted_col * strand_sheen);

    // Optional tint/color_mix modulation for stylized palettes.
    let tinted = sorted_col * (0.45 + 0.75 * ctx.tint);
    sorted_col = mix(tinted, sorted_col, ctx.color_mix);

    // Keep dark architectural shadows & sharp edges cleanly anchored without black crush.
    let self_key = fx_pixel_sort_key(ctx.rgb);
    let dark_anchor = 1.0 - fx_sstep(thr_lo * 0.55, thr_lo * 1.15, self_key);
    let edge_anchor = fx_sstep(0.10, 0.30, nb.edge) * dark_anchor;
    let cascade_strength = fx_sstep(0.35, 1.65, w_sum);
    let sort_mix = clamp(cascade_strength * (1.0 - edge_anchor * 0.45) * (0.84 + 0.16 * fill_frac), 0.0, 0.96);

    let out_col = fx_mix_oklab(ctx.rgb, sorted_col, sort_mix);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
