// MIT - Rastra v2.3.0 FX Mode 77: `emboss` (Crisp Platinum-Silver 3D Bas-Relief)
// 8-tap razor-crisp bas-relief on `fx_paper_substrate` platinum plate with `fx_adaptive_exposure`
// height normalization, deep carved obsidian undercuts, blazing silver crests, and orbiting raking light.

fn emboss_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn emboss_height(c: vec3<f32>) -> f32 {
    let lum = fx_luma(c);
    let pk = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    return clamp(lum * 0.84 + (pk - mn) * 0.16, 0.0, 1.0);
}

fn emboss_spec16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let step_px = max(1.0, ctx.px_scale) * clamp(ctx.scale, 0.5, 2.0);
    let d1 = vec2<f32>(step_px) / ctx.res;
    let d2 = vec2<f32>(step_px * 2.1 * 0.70710678) / ctx.res;

    // 4 fine axial + 4 medium diagonal taps (8 mode taps total, reusing ctx.rgb).
    let c_r1 = fx_sample(ctx.uv + vec2<f32>(d1.x, 0.0));
    let c_l1 = fx_sample(ctx.uv - vec2<f32>(d1.x, 0.0));
    let c_d1 = fx_sample(ctx.uv + vec2<f32>(0.0, d1.y));
    let c_u1 = fx_sample(ctx.uv - vec2<f32>(0.0, d1.y));

    let c_br = fx_sample(ctx.uv + vec2<f32>(d2.x, d2.y));
    let c_tl = fx_sample(ctx.uv - vec2<f32>(d2.x, d2.y));
    let c_bl = fx_sample(ctx.uv + vec2<f32>(-d2.x, d2.y));
    let c_tr = fx_sample(ctx.uv + vec2<f32>(d2.x, -d2.y));

    let mean_luma = (
        ctx.luma * 2.0
        + fx_luma(c_r1) + fx_luma(c_l1) + fx_luma(c_d1) + fx_luma(c_u1)
    ) * 0.16666667;

    // Normalize samples via fx_adaptive_exposure BEFORE differentiating so dark & bright scenes carve sharply.
    let h_c  = emboss_height(fx_adaptive_exposure(ctx.rgb, mean_luma));
    let h_r1 = emboss_height(fx_adaptive_exposure(c_r1, mean_luma));
    let h_l1 = emboss_height(fx_adaptive_exposure(c_l1, mean_luma));
    let h_d1 = emboss_height(fx_adaptive_exposure(c_d1, mean_luma));
    let h_u1 = emboss_height(fx_adaptive_exposure(c_u1, mean_luma));
    let h_br = emboss_height(fx_adaptive_exposure(c_br, mean_luma));
    let h_tl = emboss_height(fx_adaptive_exposure(c_tl, mean_luma));
    let h_bl = emboss_height(fx_adaptive_exposure(c_bl, mean_luma));
    let h_tr = emboss_height(fx_adaptive_exposure(c_tr, mean_luma));

    let h_mean = (h_c * 2.0 + h_r1 + h_l1 + h_d1 + h_u1) * 0.16666667;
    let g_fine = vec2<f32>(h_r1 - h_l1, h_d1 - h_u1) * 0.5;
    let d_main = h_br - h_tl;
    let d_cross = h_bl - h_tr;
    let g_diag = vec2<f32>(d_main - d_cross, d_main + d_cross) * 0.35355339;

    // Razor-crisp directional relief gradient (no mushy 3px pillow blur).
    let g = g_fine * 1.65 + g_diag * 0.80;
    let edge_mag = length(g);

    // Studio raking light: upper-left -135 deg when static; smooth orbit when ctx.motion > 0.0.
    let is_anim = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);
    let orbit = select(0.0, phase * (1.10 + 0.65 * ctx.motion), is_anim);
    let light_angle = -2.35619449 + orbit;
    let light_2d = vec2<f32>(cos(light_angle), sin(light_angle));

    let slope = dot(g, light_2d) * (3.8 + 4.4 * ctx.param_a);
    let relief_depth = 2.4 + 3.0 * ctx.param_a;
    let normal = emboss_norm3(vec3<f32>(-g.x * relief_depth, -g.y * relief_depth, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let key_dir = emboss_norm3(vec3<f32>(light_2d.x, light_2d.y, 0.54), vec3<f32>(-0.6, -0.6, 0.5));
    let half_vec = emboss_norm3(key_dir + vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0));

    // Bright stamped platinum plate via fx_paper_substrate (clean brushed silver tooth).
    let plate_rgb = vec3<f32>(0.76, 0.78, 0.81);
    let plate = fx_paper_substrate(ctx.uv, plate_rgb, 0.22 + 0.36 * ctx.param_b);

    // Subtle tasteful source hue infusion (keeps iconic sterling-platinum bas-relief look).
    let src_max = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let norm_hue = ctx.rgb / max(src_max, 0.16);
    let hue_valid = fx_sstep(0.05, 0.28, src_max);
    let tinted_plate = mix(
        plate,
        plate * mix(vec3<f32>(1.0), clamp(norm_hue, vec3<f32>(0.0), vec3<f32>(1.0)), 0.22 * hue_valid),
        ctx.color_mix * 0.34
    );

    // Subtle directional raking sheen across the stamped plate (shifts smoothly with orbiting light).
    let plate_sheen = dot((ctx.uv - vec2<f32>(0.5, 0.5)) * 1.45, light_2d) * (0.075 + 0.055 * ctx.param_c);
    var col = tinted_plate * (0.94 + 0.14 * h_c + plate_sheen);

    // Asymmetric stamped carving: deep sharp obsidian undercuts & blazing silver crests.
    let dark_cut = fx_sstep(0.012, 0.44, max(-slope, 0.0));
    let bright_rim = fx_sstep(0.012, 0.38, max(slope, 0.0));
    let cavity_micro = clamp((h_c - h_mean) * (0.50 + 0.35 * ctx.param_c), -0.18, 0.18);

    col = mix(col, vec3<f32>(0.075, 0.090, 0.120), dark_cut * 0.86);
    col = mix(col, vec3<f32>(0.985, 0.992, 1.000), bright_rim * 0.84);
    col = col + vec3<f32>(cavity_micro);

    // Tight Blinn-Phong bevel specular glint on carved edges (squaring only).
    let ndh = clamp(dot(normal, half_vec), 0.0, 1.0);
    let spec16 = emboss_spec16(ndh);
    let spec_bevel = spec16 * spec16 * (0.28 + 0.36 * ctx.param_b) * fx_sstep(0.015, 0.16, edge_mag);
    col = col + vec3<f32>(0.97, 0.985, 1.0) * spec_bevel;

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
