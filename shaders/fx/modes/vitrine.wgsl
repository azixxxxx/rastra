// MIT - Rastra v2.3.0 FX Mode 67: `vitrine` (Luminous Architectural Glass-Block Vitrine)
// Square architectural glass-block tiles with per-tile parallax refraction via `fx_glass_refract`
// (<= 3 taps), bright glowing cyan-white light-catching joints, and high-key white safety.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Square architectural glass-block grid (~5-6 tiles tall at default).
    let tile_div = mix(4.0, 9.0, clamp(ctx.density / 120.0, 0.0, 1.0));
    let tile_px = clamp(
        min(ctx.res.x, ctx.res.y) * ctx.scale / tile_div,
        64.0 * ctx.px_scale,
        240.0 * ctx.px_scale
    );

    let centered_px = (ctx.uv - vec2<f32>(0.5, 0.5)) * ctx.res;
    let grid_pos = centered_px / tile_px + vec2<f32>(0.5, 0.5);
    let tile_id = floor(grid_pos);
    let local_uv = fract(grid_pos);
    let local_u = local_uv - vec2<f32>(0.5, 0.5);
    let local_px = local_u * tile_px;
    let half_tile = tile_px * 0.5;
    let dist_edge = vec2<f32>(half_tile, half_tile) - abs(local_px);
    let min_d = min(dist_edge.x, dist_edge.y);

    // Deterministic per-tile glass block parallax shift + subtle motion breathing.
    let tile_hash = fx_hash22(tile_id + vec2<f32>(19.3, 47.1));
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let shift_anim = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(
            sin(phase * 1.15 + tile_hash.x * FX_TAU),
            cos(phase * 0.95 + tile_hash.y * FX_TAU)
        ) * (10.0 * ctx.px_scale * m),
        has_motion
    );
    let tile_shift_px = (tile_hash - vec2<f32>(0.5, 0.5)) * ((14.0 + 18.0 * ctx.param_a) * ctx.px_scale) + shift_anim;
    let uv_parallax = fx_mirror_uv(ctx.uv + tile_shift_px / ctx.res);

    // Smooth pillow-glass lip normal (flat in tile interior, curving cleanly in outer 16% lip).
    let lip_x = sign(local_u.x) * fx_sstep(0.32, 0.495, abs(local_u.x));
    let lip_y = sign(local_u.y) * fx_sstep(0.32, 0.495, abs(local_u.y));
    let n_2d = vec2<f32>(lip_x, lip_y) * (0.62 + 0.34 * ctx.param_a);

    // Physical glass-block refraction + RGB edge dispersion via `fx_glass_refract` (3 taps total!).
    let ior = mix(1.24, 1.62, ctx.param_a);
    let disp = clamp(0.22 + 0.50 * ctx.chroma, 0.0, 1.0);
    let refr_rgb = fx_glass_refract(uv_parallax, n_2d, ior, disp);

    // Adaptive exposure preserves deep clarity on dark scenes & headroom on bright white scenes.
    let exp_rgb = fx_adaptive_exposure(refr_rgb, fx_luma(refr_rgb));
    let ref_luma = fx_luma(exp_rgb);
    let mono_col = ctx.tint * (0.16 + 0.88 * ref_luma);
    var glass_col = fx_mix_oklab(mono_col, exp_rgb, ctx.color_mix);

    // Subtle cool-crystal architectural glass body transmission.
    glass_col = glass_col * vec3<f32>(0.96, 0.995, 1.01);

    // Diagonal gallery light sweep synchronized across luminous joints when motion > 0.
    let sweep_shift = select(0.0, phase * 0.55 * m, has_motion);
    let diag_coord = ctx.uv.x * 0.85 + ctx.uv.y * 0.52 + dot(tile_hash - vec2<f32>(0.5), vec2<f32>(0.35, -0.25)) - sweep_shift;
    let sheen_band = 0.5 + 0.5 * cos(diag_coord * FX_TAU);
    let sheen_peak = fx_pow_safe(sheen_band, 4.0);
    let sheen_strength = mix(0.45, 1.30, ctx.param_b);

    // Subtle diagonal glass highlight across tile surface (never washing out darks).
    glass_col = glass_col + vec3<f32>(0.82, 0.96, 1.0) * (sheen_peak * (0.065 + 0.095 * m) * sheen_strength);

    // Bright luminous cyan-white glass-block joints (fixes inverted dark mullion polarity!).
    let aa = max(0.85, 0.95 * ctx.px_scale);
    let core_w = mix(1.5, 3.0, ctx.param_c) * ctx.px_scale;
    let pipe_w = mix(6.0, 14.0, ctx.param_b) * ctx.px_scale;

    let joint_core = 1.0 - fx_sstep(core_w - aa * 0.5, core_w + aa * 0.65, min_d);
    let joint_pipe = (1.0 - fx_sstep(core_w * 0.6, pipe_w, min_d)) * (1.0 - joint_core * 0.5);

    // Subtle cool-slate optical edge hairline beside bright joints so grid stays razor-crisp on pure white.
    let hi_bg = fx_sstep(0.60, 0.88, ref_luma);
    let white_guard_ring = (1.0 - fx_sstep(core_w, core_w + 1.5 * ctx.px_scale, min_d)) * (1.0 - joint_core);
    glass_col = glass_col * (1.0 - white_guard_ring * 0.24 * hi_bg);

    let joint_pulse = 0.82 + 0.34 * sheen_peak;
    let joint_col = mix(vec3<f32>(0.80, 0.96, 1.0), vec3<f32>(0.96, 0.995, 1.0), 0.45 + 0.35 * sheen_peak);
    let joint_glow = vec3<f32>(0.62, 0.92, 1.0) * (joint_pipe * (0.28 + 0.24 * ctx.param_b) * joint_pulse);

    let out_col = fx_overlay_composite(glass_col, joint_core, joint_col * clamp(joint_pulse, 0.0, 1.0), joint_glow, 1.0);
    return clamp(fx_soft_shoulder(out_col), vec3<f32>(0.0), vec3<f32>(1.0));
}
