// MIT - Rastra v2.3.0 FX Mode 68: `anaglyph_3d` (Cinema Stereoscopic Red/Cyan 3D Anaglyph)
// Depth-aware horizontal stereo parallax with Eric Dubois balanced least-squares matrices,
// high-contrast Red/Cyan edge fringe separation, and smooth 3D wiggle-stereo breathing motion.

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

// Eric Dubois (2001) least-squares balanced Red/Cyan anaglyph projection in linear RGB.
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
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let dep = fx_analyze_depth(ctx.uv, nb, ctx.focus_plane, ctx.depth_mode);

    // Combine true AI/pseudo depth with luminance & saliency proxy so foreground subjects
    // pop out cleanly while distant/sky regions recede into the screen.
    let luma_cue = clamp(nb.luma * 0.60 + nb.saliency * 0.30 + nb.coherence * 0.15, 0.0, 1.0);
    let z_raw = clamp(mix(dep.z * 0.68 + luma_cue * 0.32, dep.z * 0.85 + luma_cue * 0.15, dep.is_ai), 0.0, 1.0);

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);
    let conv_osc = select(0.0, sin(ph * 1.95) * 0.38 * ctx.motion, has_motion);
    let depth_breath = select(1.0, 1.0 + sin(ph * 1.35 + 0.45) * 0.42 * ctx.motion, has_motion);
    let wiggle_phase = select(0.0, sin(ph * 2.45) * ctx.motion, has_motion);
    let nod_phase = select(0.0, sin(ph * 1.65 + 1.1) * ctx.motion, has_motion);

    // Signed stereo parallax relative to the convergence plane.
    let conv_plane = clamp(ctx.focus_plane + conv_osc, 0.10, 0.90);
    let rel_z = clamp((z_raw - conv_plane) * 2.15, -1.0, 1.0);

    // Base horizontal stereo separation in UV space, resolution-independent via px_scale.
    let stereo_px = (24.0 + 26.0 * ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.45, 2.5) * depth_breath;
    let max_shift_uv = stereo_px / max(ctx.res.x, 1.0);

    // Ensure a crisp baseline stereo relief along salient edges even near the convergence plane.
    let edge_relief = fx_sstep(0.015, 0.13, nb.edge) * (0.35 + 0.40 * dep.fg_mask);
    let signed_disp = rel_z * 0.88 + select(-edge_relief, edge_relief, rel_z >= 0.0) * 0.42;
    let base_half_shift = signed_disp * max_shift_uv * 0.5;

    // Subtle cinema 3D wiggle-stereo parallax shift during motion (zero vertical stereo disparity).
    let wiggle_x = wiggle_phase * (24.0 * ctx.px_scale / max(ctx.res.x, 1.0)) * (rel_z * 0.85 + 0.35);
    let wiggle_y = nod_phase * (3.5 * ctx.px_scale / max(ctx.res.y, 1.0)) * rel_z;
    let wiggle_uv = vec2<f32>(wiggle_x, wiggle_y);

    // Two-pass depth-guided stereo UV lookup to keep foreground edges crisp without background smear.
    let probe_l_uv = clamp(ctx.uv + wiggle_uv + vec2<f32>(-base_half_shift, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));
    let probe_r_uv = clamp(ctx.uv + wiggle_uv + vec2<f32>(base_half_shift, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));

    let z_l = fx_sample_depth(probe_l_uv, fx_luma(fx_sample(probe_l_uv)), ctx.depth_mode);
    let z_r = fx_sample_depth(probe_r_uv, fx_luma(fx_sample(probe_r_uv)), ctx.depth_mode);
    let z_refined = clamp(z_raw * 0.65 + (z_l + z_r) * 0.175, 0.0, 1.0);
    let refined_disp = clamp((z_refined - conv_plane) * 2.15, -1.0, 1.0) * 0.88
        + select(-edge_relief, edge_relief, z_refined >= conv_plane) * 0.42;
    let half_shift = mix(base_half_shift, refined_disp * max_shift_uv * 0.5, 0.55);

    // Slight additional stereo convergence push controlled by param_c.
    let conv_bias = (ctx.param_c - 0.5) * 0.50 * max_shift_uv;
    let uv_left = clamp(ctx.uv + wiggle_uv + vec2<f32>(-half_shift - conv_bias, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));
    let uv_right = clamp(ctx.uv + wiggle_uv + vec2<f32>(half_shift + conv_bias, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));

    let left_src = fx_sample_rgb(uv_left, ctx.chroma * 0.35);
    let right_src = fx_sample_rgb(uv_right, ctx.chroma * 0.35);

    // Color-mix allows blending from monochrome cinema 3D to full-color Dubois 3D.
    let left_mono = vec3<f32>(fx_luma(left_src));
    let right_mono = vec3<f32>(fx_luma(right_src));
    let left_col = mix(left_mono, left_src, clamp(ctx.color_mix * 0.86 + 0.14, 0.0, 1.0));
    let right_col = mix(right_mono, right_src, clamp(ctx.color_mix * 0.86 + 0.14, 0.0, 1.0));

    // Dubois balanced least-squares Red/Cyan projection in linear space.
    let dubois_lin = fx_anaglyph_dubois(fx_anaglyph_to_linear(left_col), fx_anaglyph_to_linear(right_col));
    let dubois_srgb = fx_anaglyph_to_srgb(dubois_lin);

    // High-impact classic Red/Cyan stereoscopic projection for vivid, crisp edge fringes.
    let classic_rc = vec3<f32>(left_col.r, right_col.g, right_col.b);

    // Edge- and disparity-aware fringe weight so contours pop unmistakably without muddying smooth zones.
    let stereo_delta = length(left_src - right_src);
    let edge_mask = fx_sstep(0.016, 0.13, nb.edge);
    let fringe_mask = clamp(edge_mask * 0.65 + fx_sstep(0.030, 0.22, stereo_delta) * 0.60, 0.0, 1.0);

    let classic_blend = clamp(0.24 + 0.34 * ctx.param_b + 0.36 * fringe_mask, 0.0, 0.88);
    var out_col = mix(dubois_srgb, classic_rc, classic_blend);

    // Keep red/cyan stereo separation crisp and readable on dark high-contrast scenes.
    let dark_scene = 1.0 - fx_sstep(0.08, 0.42, nb.mean_luma);
    let r_fringe = max(left_col.r - right_col.r, 0.0);
    let c_fringe = max((right_col.g + right_col.b) * 0.5 - (left_col.g + left_col.b) * 0.5, 0.0);
    let fringe_boost = vec3<f32>(r_fringe * 1.25, c_fringe * 1.02, c_fringe * 1.18)
        * (0.24 + 0.30 * dark_scene) * (0.48 + 0.52 * fringe_mask);

    out_col = fx_soft_shoulder(out_col + fringe_boost);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
