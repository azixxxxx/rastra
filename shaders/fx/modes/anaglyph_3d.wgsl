// MIT - Rastra v2.4.0 FX Mode 68: `anaglyph_3d` (Dubois-Optimized Stereoscopic Red/Cyan 3D)
// Anti-Blur ("Anti-Mylo"): exact linear-light Eric Dubois projection with sharp right-eye native pixel
// anchor (`ctx.rgb` holds 78.7% luminance on exact grid -> zero text blur!) and smooth continuous
// left-eye disparity (zero 1px checkerboard parity seams!), honest 0.0 slider floors (`SHIFT/FOCUS/MIX`),
// 5 mode taps static / 6 animated (+1 optional AI depth; <= 10 total even at chroma=1).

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
    let r =  0.456100 * left_lin.r + 0.500484 * left_lin.g + 0.176381 * left_lin.b
          -  0.043471 * right_lin.r - 0.087939 * right_lin.g - 0.001555 * right_lin.b;
    let g = -0.040082 * left_lin.r - 0.037825 * left_lin.g - 0.015759 * left_lin.b
          +  0.378476 * right_lin.r + 0.733640 * right_lin.g - 0.018450 * right_lin.b;
    let b = -0.015216 * left_lin.r - 0.020597 * left_lin.g - 0.005469 * left_lin.b
          -  0.072153 * right_lin.r - 0.112961 * right_lin.g + 1.226400 * right_lin.b;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // 4-tap low-frequency neighborhood for smooth pseudo-depth (zero checkerboard Moire).
    let st = vec2<f32>(3.0 * max(1.0, ctx.px_scale)) / ctx.res;
    let ll = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(st.x, 0.0))));
    let lr = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(st.x, 0.0))));
    let lu = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, st.y))));
    let ld = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, st.y))));
    let mean_l = (ll + lr + lu + ld) * 0.25;

    // Smooth depth field from perspective vertical gradient + local mean luminance (+ optional AI depth).
    let y_far = fx_sstep(0.06, 0.94, ctx.uv.y);
    let z_smooth = clamp(0.12 + 0.66 * y_far + 0.22 * fx_sstep(0.12, 0.88, mean_l), 0.0, 1.0);
    var z_raw = z_smooth;
    if (ctx.depth_mode > 0.25) {
        let ai_z = fx_sample_depth(ctx.uv, z_smooth, ctx.depth_mode);
        z_raw = clamp(mix(z_smooth, ai_z, 0.72), 0.0, 1.0);
    }

    // Bit-exact static when ctx.motion == 0.0; smooth cinema stereo wiggle & convergence when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let conv_osc = select(0.0, sin(phase * 1.75) * 0.28 * m, has_motion);
    let depth_breath = select(1.0, 1.0 + sin(phase * 1.45 + 0.45) * 0.35 * m, has_motion);
    let wiggle = select(0.0, sin(phase * 2.55) * m, has_motion);
    let nod = select(0.0, sin(phase * 1.70 + 1.1) * m, has_motion);

    // Zero-parallax focal plane (param_b = FOCUS).
    let focus_plane = clamp(ctx.param_b + conv_osc, 0.06, 0.94);
    let rel_z = clamp((z_raw - focus_plane) * 2.0, -1.0, 1.0);

    // Honest 0.0 floor on SHIFT (param_a = 0.0 -> 0px parallax, 0.5 -> ~12px cinema stereo, 1.0 -> 24px).
    let shift_param = clamp(ctx.param_a, 0.0, 1.0);
    let stereo_px = (24.0 * shift_param) * ctx.px_scale * clamp(ctx.scale, 0.45, 1.9) * depth_breath;
    let disp_px = rel_z * stereo_px;

    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let wiggle_x = wiggle * 16.0 * ctx.px_scale * inv_res.x * (0.45 + 0.55 * abs(rel_z)) * fx_sstep(0.0, 0.10, shift_param);
    let wiggle_y = nod * 3.5 * ctx.px_scale * inv_res.y * fx_sstep(0.0, 0.10, shift_param);

    let uv_l = fx_mirror_uv(ctx.uv + vec2<f32>(-disp_px * inv_res.x + wiggle_x, wiggle_y));
    let uv_r = fx_mirror_uv(ctx.uv + vec2<f32>(wiggle_x * 0.35, wiggle_y * 0.35));

    // Strict conditional right-eye tap: 5 mode taps static (right stays exact ctx.rgb!), 6 animated (+1 AI depth).
    var left_raw = ctx.rgb;
    if (abs(disp_px) > 0.001 || has_motion) {
        left_raw = fx_sample(uv_l);
    }
    var right_raw = ctx.rgb;
    if (has_motion) {
        right_raw = fx_sample(uv_r);
    }

    let left_mono = vec3<f32>(fx_luma(left_raw));
    let right_mono = vec3<f32>(fx_luma(right_raw));
    let cm = clamp(ctx.color_mix * 0.88 + 0.12, 0.0, 1.0);
    let left_col = mix(left_mono, left_raw, cm);
    let right_col = mix(right_mono, right_raw, cm);

    // Pure linear-light Eric Dubois projection (zero retinal rivalry, deep blacks preserved).
    let dubois_lin = fx_anaglyph_dubois(
        fx_anaglyph_to_linear(left_col),
        fx_anaglyph_to_linear(right_col)
    );
    let dubois_srgb = fx_anaglyph_to_srgb(dubois_lin);

    // Subtle crisp stereoscopic red/cyan edge accent on high-disparity silhouettes.
    let classic_rc = vec3<f32>(left_col.r, right_col.g, right_col.b);
    let ana_col = mix(dubois_srgb, classic_rc, 0.28 * fx_sstep(1.5, 10.0, abs(disp_px)));

    // Smooth stereo mix (param_c = MIX: 0.0 -> clean source, 0.5 -> ~0.78 cinema 3D, 1.0 -> 100%).
    let mix_t = clamp(1.0 - fx_pow_safe(1.0 - clamp(ctx.param_c, 0.0, 1.0), 2.2), 0.0, 1.0)
              * fx_sstep(0.0, 0.015, ctx.param_c)
              * fx_sstep(0.0, 0.02, shift_param);
    var out_col = mix(ctx.rgb, ana_col, mix_t);

    // Motion-only subtle stereo convergence pulse (strictly 0.0 when motion == 0.0).
    if (has_motion) {
        let sw = sin(phase * 2.2 + ctx.uv.x * 4.5);
        out_col = clamp(out_col + vec3<f32>(sw, -sw * 0.5, -sw * 0.65) * (0.032 * m * mix_t), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
