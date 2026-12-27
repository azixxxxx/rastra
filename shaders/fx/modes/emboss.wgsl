// MIT - Rastra v2.3.0 FX Mode 77: `emboss` (Sculpted Metal Bas-Relief Emboss)
// Multi-scale directional relief normal (Scharr + 1px/3px bevel taps) onto satin-brushed
// anodized silver/pewter metal with adaptive shadow lift, source hue infusion, and
// orbiting studio raking light when `ctx.motion > 0.0`.

fn emboss_height(c: vec3<f32>) -> f32 {
    let lum = fx_luma(c);
    let max_c = max(c.r, max(c.g, c.b));
    let min_c = min(c.r, min(c.g, c.b));
    let chroma_e = max_c - min_c;
    let raw_h = max(lum * 0.84 + chroma_e * 0.18 + (c.r - c.b) * 0.025, 0.0);
    return clamp(raw_h / (0.90 + 0.14 * raw_h), 0.0, 1.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let step_scale = max(1.0, ctx.px_scale) * clamp(ctx.scale, 0.5, 2.2);
    let d1 = vec2<f32>(step_scale) / ctx.res;
    let d3 = d1 * 3.0;

    // 1px fine chroma-aware bevel taps
    let h_r1 = emboss_height(fx_sample(ctx.uv + vec2<f32>(d1.x, 0.0)));
    let h_l1 = emboss_height(fx_sample(ctx.uv - vec2<f32>(d1.x, 0.0)));
    let h_d1 = emboss_height(fx_sample(ctx.uv + vec2<f32>(0.0, d1.y)));
    let h_u1 = emboss_height(fx_sample(ctx.uv - vec2<f32>(0.0, d1.y)));
    let g1 = vec2<f32>(h_r1 - h_l1, h_d1 - h_u1) * 0.5;

    // 3px wider sculpted bevel taps (axial + 45-deg diagonals for smooth curved reliefs)
    let h_r3 = emboss_height(fx_sample(ctx.uv + vec2<f32>(d3.x, 0.0)));
    let h_l3 = emboss_height(fx_sample(ctx.uv - vec2<f32>(d3.x, 0.0)));
    let h_d3 = emboss_height(fx_sample(ctx.uv + vec2<f32>(0.0, d3.y)));
    let h_u3 = emboss_height(fx_sample(ctx.uv - vec2<f32>(0.0, d3.y)));
    let h_br3 = emboss_height(fx_sample(ctx.uv + vec2<f32>(d3.x, d3.y)));
    let h_tl3 = emboss_height(fx_sample(ctx.uv - vec2<f32>(d3.x, d3.y)));
    let h_bl3 = emboss_height(fx_sample(ctx.uv + vec2<f32>(-d3.x, d3.y)));
    let h_tr3 = emboss_height(fx_sample(ctx.uv + vec2<f32>(d3.x, -d3.y)));

    let g3_ax = vec2<f32>(h_r3 - h_l3, h_d3 - h_u3) * 0.5;
    let d_main = h_br3 - h_tl3;
    let d_cross = h_bl3 - h_tr3;
    let g3_diag = vec2<f32>(d_main - d_cross, d_main + d_cross) * 0.35355339;
    let g3 = g3_ax * 0.58 + g3_diag * 0.42;

    // Multi-scale relief gradient combining isotropic Scharr + 1px + 3px bevels
    let g_comb = nb.grad * 1.2 + g1 * 0.8 + g3 * 1.75;
    let edge_mag = length(g_comb);

    // Ultra-fine satin-brushed anodized metal micro-grain
    let px_pos = ctx.uv * ctx.res;
    let brush_streak = fx_vnoise2(vec2<f32>(px_pos.x * 0.075, px_pos.y * 0.92)) - 0.5;
    let micro_grain = fx_hash21(floor(px_pos) + vec2<f32>(19.3, 47.1)) - 0.5;
    let brush = brush_streak * 0.72 + micro_grain * 0.28;

    // Sculpted 3D relief normal
    let relief_depth = 2.6 + 3.4 * ctx.param_a;
    let n_xy = -g_comb * relief_depth + vec2<f32>(brush * 0.015, brush * (0.062 + 0.045 * ctx.param_b));
    let normal = normalize(vec3<f32>(n_xy.x, n_xy.y, 1.0));

    // Studio raking light: upper-left 45 deg when static; smooth orbit when ctx.motion > 0.0
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let is_anim = ctx.motion > 0.0001;
    let orbit = select(0.0, phase * (0.85 + 0.75 * ctx.motion), is_anim);
    let light_angle = -2.35619449 + orbit;
    let lx = cos(light_angle);
    let ly = sin(light_angle);
    let elev = 0.56 + select(0.0, sin(phase * 0.9) * 0.12 * ctx.motion, is_anim);

    let key_dir = normalize(vec3<f32>(lx, ly, elev));
    let fill_dir = normalize(vec3<f32>(-lx, -ly, 0.78));
    let half_vec = normalize(key_dir + vec3<f32>(0.0, 0.0, 1.0));

    // Adaptive shadow lift + anodized satin pewter/silver base with tasteful source hue infusion
    let lifted_luma = clamp(
        0.34 + 0.44 * fx_pow_safe(clamp(nb.mean_luma, 0.0, 1.0), 0.72) + (ctx.param_c - 0.5) * 0.14,
        0.18,
        0.92
    );
    let src_max = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let norm_hue = ctx.rgb / max(src_max, 0.16);
    let hue_valid = fx_sstep(0.04, 0.28, src_max);
    let pewter_neutral = vec3<f32>(0.53, 0.55, 0.59);
    let tinted_metal = mix(pewter_neutral, clamp(norm_hue * 0.72 + vec3<f32>(0.22, 0.23, 0.26), vec3<f32>(0.0), vec3<f32>(1.0)), hue_valid);
    let anodized = mix(pewter_neutral, tinted_metal, 0.58 * ctx.color_mix);
    let base_metal = anodized * (0.72 + 0.54 * lifted_luma) * (1.0 + brush * (0.062 + 0.042 * ctx.param_b));

    // Lighting: raking diffuse + cool bounce fill + directional bevel + satin/bevel specular
    let key_diff = clamp(dot(normal, key_dir), 0.0, 1.0);
    let fill_diff = clamp(dot(normal, fill_dir), 0.0, 1.0);
    let bevel = clamp(dot(n_xy, vec2<f32>(lx, ly)) * 0.75, -1.0, 1.0);

    let ndh = clamp(dot(normal, half_vec), 0.0, 1.0);
    let satin_sheen = fx_pow_safe(ndh, 10.0 + 14.0 * ctx.param_b);
    let bevel_spec = fx_pow_safe(ndh, 38.0 + 36.0 * ctx.param_b);
    let bevel_mask = 0.30 + 0.70 * fx_sstep(0.012, 0.15, edge_mag);

    // Subtle cavity ambient occlusion in carved creases
    let cavity = clamp(
        1.0 - max(-nb.local_contrast, 0.0) * (0.85 + 0.45 * ctx.param_c) - nb.edge * 0.22,
        0.64,
        1.06
    );

    // Subtle directional softbox reflection across the brushed metal plate
    let plate_sheen = clamp(dot((ctx.uv - vec2<f32>(0.5, 0.5)) * 1.35, vec2<f32>(lx, ly)), -1.0, 1.0);

    let key_tint = vec3<f32>(1.04, 1.02, 0.99);
    let fill_tint = vec3<f32>(0.76, 0.82, 0.90);
    let lit = base_metal * (0.34 + 0.68 * key_diff * key_tint + 0.24 * fill_diff * fill_tint) * cavity
        + base_metal * (bevel * 0.34);

    let spec_col = mix(vec3<f32>(0.94, 0.96, 1.0), base_metal * 1.25 + vec3<f32>(0.20), 0.36 * ctx.color_mix);
    let spec_term = spec_col * (
        satin_sheen * (0.18 + 0.14 * ctx.param_b)
        + bevel_spec * (0.34 + 0.26 * ctx.param_b) * bevel_mask
        + plate_sheen * 0.085
    );

    return fx_soft_shoulder(lit + spec_term);
}
