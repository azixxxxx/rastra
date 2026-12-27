// MIT - Rastra v2.3.0 FX Mode 68: `anaglyph_3d` (Cinema Stereoscopic Red/Cyan 3D Anaglyph)
// Clean ethereal chromatic 3D depth separation with 4-tap cross gradient + single-pass
// depth-guided stereo projection (<= 7 taps total), Dubois linear matrices, and smooth wiggle.

fn fx_anaglyph_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec3<f32>(
        fx_pow_safe(clamped.r, 2.2),
        fx_pow_safe(clamped.g, 2.2),
        fx_pow_safe(clamped.b, 2.2)
    );
}

fn fx_anaglyph_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec3<f32>(
        fx_pow_safe(clamped.r, 0.45454545),
        fx_pow_safe(clamped.g, 0.45454545),
        fx_pow_safe(clamped.b, 0.45454545)
    );
}

fn fx_anaglyph_dubois(left_lin: vec3<f32>, right_lin: vec3<f32>) -> vec3<f32> {
    let r = 0.456100 * left_lin.r + 0.500484 * left_lin.g + 0.176381 * left_lin.b
          - 0.043471 * right_lin.r - 0.087939 * right_lin.g - 0.001555 * right_lin.b;
    let g = -0.040082 * left_lin.r - 0.037825 * left_lin.g - 0.015759 * left_lin.b
          + 0.378476 * right_lin.r + 0.733640 * right_lin.g - 0.018450 * right_lin.b;
    let b = -0.015216 * left_lin.r - 0.020597 * left_lin.g - 0.005469 * left_lin.b
          - 0.072153 * right_lin.r - 0.112961 * right_lin.g + 1.226400 * right_lin.b;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // 4-tap cross gradient (reuses ctx.rgb as center -> 4 taps) for edge, mean_luma, pseudo-depth.
    let step_uv = (1.5 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0));
    let c_l = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(step_uv.x, 0.0)));
    let c_r = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(step_uv.x, 0.0)));
    let c_u = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, step_uv.y)));
    let c_d = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, step_uv.y)));

    let ll = fx_luma(c_l);
    let lr = fx_luma(c_r);
    let lu = fx_luma(c_u);
    let ld = fx_luma(c_d);
    let mean_luma = ctx.luma * 0.36 + (ll + lr + lu + ld) * 0.16;
    let edge = length(vec2<f32>(lr - ll, ld - lu)) * 0.75;
    let local_sal = clamp(abs(ctx.luma - mean_luma) * 3.0 + edge * 1.4, 0.0, 1.0);

    // Pseudo depth from lower-frame perspective + luminance + saliency; optional AI depth (+1 tap).
    let pseudo_z = clamp(ctx.uv.y * 0.42 + ctx.luma * 0.36 + local_sal * 0.28, 0.0, 1.0);
    var z_raw = pseudo_z;
    if (ctx.depth_mode > 0.25) {
        let ai_z = fx_sample_depth(ctx.uv, pseudo_z, ctx.depth_mode);
        z_raw = clamp(mix(pseudo_z, ai_z, 0.80), 0.0, 1.0);
    }

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let ph = fx_motion_phase(ctx.motion, ctx.speed);
    let conv_osc = select(0.0, sin(ph * 1.95) * 0.38 * m, has_motion);
    let depth_breath = select(1.0, 1.0 + sin(ph * 1.35 + 0.45) * 0.42 * m, has_motion);
    let wiggle_phase = select(0.0, sin(ph * 2.45) * m, has_motion);
    let nod_phase = select(0.0, sin(ph * 1.65 + 1.1) * m, has_motion);

    // Punchy cinema foreground/background separation (clean ethereal chromatic 3D depth).
    let conv_plane = clamp(ctx.focus_plane + conv_osc, 0.12, 0.88);
    let rel_z = clamp((z_raw - conv_plane) * 2.55, -1.0, 1.0);

    let stereo_px = (36.0 + 36.0 * ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.45, 2.5) * depth_breath;
    let max_shift_uv = stereo_px / max(ctx.res.x, 1.0);

    let edge_relief = fx_sstep(0.012, 0.11, edge) * (0.48 + 0.45 * fx_sstep(0.28, 0.78, z_raw));
    let signed_disp = rel_z * 0.92 + select(-edge_relief, edge_relief, rel_z >= 0.0) * 0.52;
    let half_shift = signed_disp * max_shift_uv * 0.5;

    let wiggle_x = wiggle_phase * (26.0 * ctx.px_scale / max(ctx.res.x, 1.0)) * (rel_z * 0.85 + 0.35);
    let wiggle_y = nod_phase * (3.5 * ctx.px_scale / max(ctx.res.y, 1.0)) * rel_z;
    let wiggle_uv = vec2<f32>(wiggle_x, wiggle_y);

    let conv_bias = (ctx.param_c - 0.5) * 0.52 * max_shift_uv;
    let uv_left = fx_mirror_uv(ctx.uv + wiggle_uv + vec2<f32>(-half_shift - conv_bias, 0.0));
    let uv_right = fx_mirror_uv(ctx.uv + wiggle_uv + vec2<f32>(half_shift + conv_bias, 0.0));

    // Single-pass stereo taps (2 taps => 6 taps total, 7 with AI depth!).
    let left_raw = fx_sample(uv_left);
    let right_raw = fx_sample(uv_right);

    // Adaptive exposure protects bright clouds from R/C white clipping & lifts dark stereo rims.
    let left_src = fx_adaptive_exposure(left_raw, mean_luma);
    let right_src = fx_adaptive_exposure(right_raw, mean_luma);

    let left_mono = vec3<f32>(fx_luma(left_src));
    let right_mono = vec3<f32>(fx_luma(right_src));
    let left_col = mix(left_mono, left_src, clamp(ctx.color_mix * 0.86 + 0.14, 0.0, 1.0));
    let right_col = mix(right_mono, right_src, clamp(ctx.color_mix * 0.86 + 0.14, 0.0, 1.0));

    // Eric Dubois balanced least-squares projection + vivid classic Red/Cyan edge fringes.
    let dubois_lin = fx_anaglyph_dubois(fx_anaglyph_to_linear(left_col), fx_anaglyph_to_linear(right_col));
    let dubois_srgb = fx_anaglyph_to_srgb(dubois_lin);
    let classic_rc = vec3<f32>(left_col.r, right_col.g, right_col.b);

    let stereo_delta = length(left_src - right_src);
    let edge_mask = fx_sstep(0.015, 0.12, edge);
    let fringe_mask = clamp(edge_mask * 0.65 + fx_sstep(0.026, 0.20, stereo_delta) * 0.65, 0.0, 1.0);

    let classic_blend = clamp(0.36 + 0.34 * ctx.param_b + 0.30 * fringe_mask, 0.0, 0.92);
    var out_col = mix(dubois_srgb, classic_rc, classic_blend);

    // Ethereal chromatic cinema glow on displaced red/cyan fringes.
    let dark_scene = 1.0 - fx_sstep(0.08, 0.45, mean_luma);
    let r_fringe = max(left_col.r - right_col.r, 0.0);
    let c_fringe = max((right_col.g + right_col.b) * 0.5 - (left_col.g + left_col.b) * 0.5, 0.0);
    let fringe_boost = vec3<f32>(r_fringe * 1.42, c_fringe * 1.12, c_fringe * 1.32)
        * (0.32 + 0.34 * dark_scene) * (0.50 + 0.50 * fringe_mask);

    out_col = fx_soft_shoulder(out_col + fringe_boost);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
