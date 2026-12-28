// MIT - Rastra v2.4.0 FX Mode 74: `warpbloom` (Sharp-Core Cinema Optical Warp & Smooth Saliency Bloom)
// Anti-Blur ("Anti-Mylo"): single coherent `warp_uv` space (zero double-exposure ghosting),
// tack-sharp inner focal core (`r < 0.34`), unsharp-compensated peripheral warp (`param_a = WARP`),
// continuous inner+IGN-disk coherence-gated bloom (`param_b = BLOOM`, zero 4-copy text/laser ghosts!),
// chromatic radial pulse (`param_c = PULSE`), honest 0.0 slider floors, 9 mode taps max (<= 12 at chroma=1).

fn wb_soft_clip(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - 0.94, 0.0);
    let rolled = 0.94 + (0.06 * over) / (over + 0.06);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.94);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let is_anim = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, is_anim);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);

    let warp_param = clamp(ctx.param_a, 0.0, 1.0);
    let bloom_param = clamp(ctx.param_b, 0.0, 1.0);
    let pulse_param = clamp(ctx.param_c, 0.0, 1.0);

    // Gentle focal drift only when animated (100% static when ctx.motion == 0.0).
    let focus_shift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(phase * 0.68) * 0.060, sin(phase * 0.54) * 0.045) * m,
        is_anim
    );
    let centered = ctx.uv - (vec2<f32>(0.5, 0.5) + focus_shift);
    let p_aspect = vec2<f32>(centered.x * aspect, centered.y);
    let r = length(p_aspect);
    let r_dir = fx_norm_safe(p_aspect, vec2<f32>(1.0, 0.0));

    let bx = fx_sstep(0.0, 0.08, ctx.uv.x) * fx_sstep(0.0, 0.08, 1.0 - ctx.uv.x);
    let by = fx_sstep(0.0, 0.08, ctx.uv.y) * fx_sstep(0.0, 0.08, 1.0 - ctx.uv.y);
    let border_guard = bx * by;

    // Tack-sharp inner focal zone (r < 0.34); coherent smooth optical lens warp outside (WARP=0 -> 0).
    let warp_mask = fx_sstep(0.34, 0.78, r);
    let warp_curve = warp_mask * warp_mask * (0.60 + 0.40 * fx_sstep(0.34, 0.98, r));
    let warp_amp = (0.022 * warp_param) * clamp(0.75 + 0.30 * ctx.scale, 0.5, 1.6);
    let pulse_env = 1.0 + select(0.0, 0.28 * sin(phase * 1.55 - r * 2.6) * m, is_anim);
    let curl_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(phase * 0.52), sin(phase * 0.44)) * (0.42 * m),
        is_anim
    );
    let curl_v = fx_curl2(p_aspect * (1.40 / max(ctx.scale, 0.45)) + curl_drift);
    let warp_aspect = (r_dir * (warp_curve * 0.86) + curl_v * (0.16 * warp_mask))
                    * (warp_amp * pulse_env * border_guard);
    let warp_uv = fx_mirror_uv(ctx.uv - vec2<f32>(warp_aspect.x / max(aspect, 0.001), warp_aspect.y));

    // Single coherent coordinate space (NO mix(ctx.rgb, w_sharp) -> ZERO double-exposure ghosting).
    var w_c = ctx.rgb;
    if (warp_mask > 0.0005 && warp_param > 0.0005) {
        w_c = fx_sample(warp_uv);
    }
    let st = vec2<f32>(max(1.0, ctx.px_scale)) / ctx.res;
    let w_l = fx_sample(fx_mirror_uv(warp_uv - vec2<f32>(st.x, 0.0)));
    let w_r = fx_sample(fx_mirror_uv(warp_uv + vec2<f32>(st.x, 0.0)));
    let w_u = fx_sample(fx_mirror_uv(warp_uv - vec2<f32>(0.0, st.y)));
    let w_d = fx_sample(fx_mirror_uv(warp_uv + vec2<f32>(0.0, st.y)));

    let w_mean = (w_l + w_r + w_u + w_d) * 0.25;
    let unsharp_amt = 1.25 * warp_mask * fx_sstep(0.0, 0.15, warp_param);
    let unsharp_delta = clamp((w_c - w_mean) * unsharp_amt, vec3<f32>(-0.35), vec3<f32>(0.35));
    let base = clamp(w_c + unsharp_delta, vec3<f32>(0.0), vec3<f32>(1.0));
    let base_l = fx_luma(base);

    // 4 IGN-rotated & radially-jittered tight disk taps (1.6..4.0px) + reused 1px axial ring ->
    // silky continuous optical bloom with ZERO 4-copy text/laser ghosting (total <= 9 mode taps!).
    let j_ang = fx_ign(ctx.uv * ctx.res) * 1.5707963;
    let j_rad = fx_ign(ctx.uv * ctx.res + vec2<f32>(17.0, 31.0));
    let disk_r = (1.6 + 2.8 * bloom_param) * (0.52 + 0.68 * j_rad);
    let ca = cos(j_ang);
    let sa = sin(j_ang);
    let v0 = vec2<f32>(ca, sa) * st * disk_r;
    let v1 = vec2<f32>(-sa, ca) * st * disk_r;

    let s0 = fx_sample(fx_mirror_uv(warp_uv + v0));
    let s1 = fx_sample(fx_mirror_uv(warp_uv - v0));
    let s2 = fx_sample(fx_mirror_uv(warp_uv + v1));
    let s3 = fx_sample(fx_mirror_uv(warp_uv - v1));

    let l0 = fx_luma(s0);
    let l1 = fx_luma(s1);
    let l2 = fx_luma(s2);
    let l3 = fx_luma(s3);

    let min_surr = min(min(l0, l1), min(l2, l3));
    let max_surr = max(max(l0, l1), max(l2, l3));
    let mean_surr = (l0 + l1 + l2 + l3) * 0.25;
    let local_mean = (base_l * 2.0 + l0 + l1 + l2 + l3) * (1.0 / 6.0);

    // Diffuse bright sky suppression: only isolated highlight peaks or extreme speculars (>0.95) bloom.
    let sky_field = fx_sstep(0.64, 0.84, min_surr);
    let thr = mix(0.46, 0.92, sky_field);

    let c_peak = fx_sstep(0.025, 0.14, max(base_l - local_mean, 0.0)) + fx_sstep(0.95, 0.995, base_l);
    let p0 = clamp(fx_sstep(0.025, 0.14, max(l0 - mean_surr, 0.0)) + fx_sstep(0.95, 0.995, l0) + (1.0 - sky_field) * fx_sstep(0.58, 0.92, l0) * 0.65, 0.0, 1.0);
    let p1 = clamp(fx_sstep(0.025, 0.14, max(l1 - mean_surr, 0.0)) + fx_sstep(0.95, 0.995, l1) + (1.0 - sky_field) * fx_sstep(0.58, 0.92, l1) * 0.65, 0.0, 1.0);
    let p2 = clamp(fx_sstep(0.025, 0.14, max(l2 - mean_surr, 0.0)) + fx_sstep(0.95, 0.995, l2) + (1.0 - sky_field) * fx_sstep(0.58, 0.92, l2) * 0.65, 0.0, 1.0);
    let p3 = clamp(fx_sstep(0.025, 0.14, max(l3 - mean_surr, 0.0)) + fx_sstep(0.95, 0.995, l3) + (1.0 - sky_field) * fx_sstep(0.58, 0.92, l3) * 0.65, 0.0, 1.0);

    // 2-tap coherence gate on outer disk prevents isolated 1px text strokes from cloning 4 ghost copies!
    let outer_hits = fx_sstep(0.10, 0.45, fx_luma(fx_bright_pass(s0, thr)) * p0)
                   + fx_sstep(0.10, 0.45, fx_luma(fx_bright_pass(s1, thr)) * p1)
                   + fx_sstep(0.10, 0.45, fx_luma(fx_bright_pass(s2, thr)) * p2)
                   + fx_sstep(0.10, 0.45, fx_luma(fx_bright_pass(s3, thr)) * p3);
    let coh_outer = fx_sstep(0.75, 1.95, outer_hits);

    // Continuous 2-ring bloom: inner 1px axial ring + coherence-gated IGN outer disk.
    let inner_bloom = (fx_bright_pass(w_l, thr) + fx_bright_pass(w_r, thr)
                     + fx_bright_pass(w_u, thr) + fx_bright_pass(w_d, thr)) * 0.25;
    let outer_bloom = (fx_bright_pass(s0, thr) * p0 + fx_bright_pass(s1, thr) * p1
                     + fx_bright_pass(s2, thr) * p2 + fx_bright_pass(s3, thr) * p3) * (0.25 * coh_outer);
    let bloom_raw = fx_bright_pass(base, thr) * (clamp(c_peak, 0.0, 1.0) * 0.30)
                  + inner_bloom * 0.14
                  + outer_bloom * 0.56;

    // Warm golden-amber cinema bloom (honest 0.0 at BLOOM=0.0).
    let bloom_gain = (1.75 * bloom_param) * (1.0 + select(0.0, 0.25 * sin(phase * 1.65) * m, is_anim));
    let warm_amber = vec3<f32>(1.18, 0.78, 0.42);
    let crisp_pearl = vec3<f32>(1.05, 0.96, 0.88);
    let bloom_tint = mix(warm_amber, crisp_pearl, 0.55 * sky_field);
    let glow = bloom_raw * bloom_tint * bloom_gain;

    // Directional chromatic radial pulse (honest 0.0 at PULSE=0.0; static at motion=0, ripples at >0).
    let ring_phase = r * (13.0 / clamp(ctx.scale, 0.5, 1.8)) - select(0.0, phase * 2.5, is_anim) + 0.40;
    let pulse_rgb = vec3<f32>(
        0.5 + 0.5 * sin(ring_phase),
        0.5 + 0.5 * sin(ring_phase - 2.0943951),
        0.5 + 0.5 * sin(ring_phase - 4.1887902)
    );
    let local_peak = max(max(base_l - local_mean, 0.0), max_surr - mean_surr);
    let pulse_gate = fx_sstep(0.025, 0.14, local_peak) * fx_sstep(0.32, 0.78, max(max_surr, base_l)) * (1.0 - 0.70 * sky_field);
    let pulse_wave = fx_sstep(0.45, 0.96, 0.5 + 0.5 * sin(ring_phase));
    let pulse_col = pulse_rgb * (pulse_wave * (0.25 + 0.75 * warp_mask) * pulse_gate * (pulse_param * 0.56));

    // Subtle crisp peripheral chromatic edge highlight from unsharp delta (0 at WARP=0 & PULSE=0 & chroma=0).
    let edge_chroma = clamp(base - w_mean, vec3<f32>(-0.25), vec3<f32>(0.25));
    let chroma_edge_tint = vec3<f32>(edge_chroma.r * 0.28, 0.0, -edge_chroma.b * 0.28)
                         * (warp_mask * (0.85 * pulse_param + 0.5 * ctx.chroma));

    let base_clamped = clamp(base + chroma_edge_tint, vec3<f32>(0.0), vec3<f32>(1.0));
    let screened = vec3<f32>(1.0)
        - (vec3<f32>(1.0) - base_clamped)
        * (vec3<f32>(1.0) - clamp(glow, vec3<f32>(0.0), vec3<f32>(0.82)));
    var out_col = screened + pulse_col;

    // Motion-only radiant lens breathing gated by scene luminance (zero phantom arc in pitch black water).
    if (is_anim) {
        let lit_gate = fx_sstep(0.06, 0.28, max(base_l, max_surr));
        let breath_ring = (0.5 + 0.5 * sin(r * 9.5 - phase * 2.6)) * (0.35 + 0.65 * warp_mask);
        out_col = out_col + pulse_rgb * (0.175 * m * breath_ring * pulse_param * lit_gate);
    }

    if (ctx.color_mix < 0.999) {
        let mono = ctx.tint * fx_luma(out_col);
        out_col = mix(mono, out_col, ctx.color_mix);
    }

    return wb_soft_clip(out_col);
}
