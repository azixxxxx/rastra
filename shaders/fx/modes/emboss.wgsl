// MIT - Rastra v2.4.0 FX Mode 77: `emboss` (Directional Anodized-Metal Bas-Relief)
// 6-tap fine axial + directional light-axis relief (7 taps chroma=0 / 9 taps chroma>0 <= 10),
// zero pale-gray midnight washout, crisp 1px carving, and sliders: DEPTH (param_a), ANGLE (param_b), COLOR (param_c).

fn emboss_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn emboss_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let sc = clamp(ctx.scale, 0.55, 1.85);
    let r1_px = max(1.0, 1.05 * ctx.px_scale * sc);
    let r2_px = 3.40 * ctx.px_scale * sc;

    // Studio raking light angle: ANGLE (param_b) sweeps full 360 deg (FX_TAU) around classic -135 deg; orbits when animated.
    let is_anim = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);
    let orbit = select(0.0, phase * (1.05 + 0.60 * ctx.motion), is_anim);
    let light_ang = -2.35619449 + (ctx.param_b - 0.5) * FX_TAU + orbit;
    let l_dir2 = vec2<f32>(cos(light_ang), sin(light_ang));
    let l_perp2 = vec2<f32>(-l_dir2.y, l_dir2.x);

    // 4 fine axial + 2 medium directional taps along light axis (6 taps + ctx.rgb -> 7/9 taps <= 10).
    let d1 = vec2<f32>(r1_px) * inv_res;
    let d2 = l_dir2 * (r2_px * inv_res);

    let h_c = ctx.luma;
    let h_r = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(d1.x, 0.0))));
    let h_l = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(d1.x, 0.0))));
    let h_d = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, d1.y))));
    let h_u = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, d1.y))));
    let h_wp = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d2)));
    let h_wm = fx_luma(fx_sample(fx_mirror_uv(ctx.uv - d2)));

    let l_mean = (h_c * 2.0 + h_r + h_l + h_d + h_u) * 0.16666667;
    let g_gain = clamp(0.32 / max(l_mean, 0.16), 1.0, 2.0);

    let g_fine = vec2<f32>(h_r - h_l, h_d - h_u) * 0.5;
    let g_w = (h_wp - h_wm) * 0.5;
    let g_par = dot(g_fine, l_dir2);
    let g_perp = dot(g_fine, l_perp2);
    let g = (l_dir2 * mix(g_par, g_w, 0.52) + l_perp2 * g_perp) * g_gain;
    let edge_mag = length(g);

    // Suppress sub-threshold noise static (e.g. dim 1px water ripples) while keeping real edges razor sharp.
    let edge_clean = fx_sstep(0.012, 0.050, edge_mag);
    let g_clean = g * (0.28 + 0.72 * edge_clean);

    // DEPTH (param_a): directional relief slope & 3D bevel normal.
    let depth = 3.2 + 8.0 * ctx.param_a;
    let slope = clamp(dot(g_clean, l_dir2) * depth, -1.45, 1.45);
    let n3 = emboss_norm3(vec3<f32>(-g_clean.x * depth, -g_clean.y * depth, 1.0), vec3<f32>(0.0, 0.0, 1.0));

    let key3 = emboss_norm3(vec3<f32>(l_dir2.x * 0.72, l_dir2.y * 0.72, 0.62), vec3<f32>(-0.5, -0.5, 0.7));
    let view3 = emboss_norm3(vec3<f32>((0.5 - ctx.uv.x) * 0.22, (0.5 - ctx.uv.y) * 0.22, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let half3 = emboss_norm3(key3 + view3, vec3<f32>(0.0, 0.0, 1.0));

    // Adaptive metallic plate: deep anodized gunmetal on DARK scenes, brushed pewter/color metal on lit scenes.
    let src = ctx.rgb;
    let dg = fx_sstep(0.014, 0.085, l_mean);
    let hi = fx_sstep(0.76, 0.96, l_mean);

    // Subtle directional brushed metal grain (strictly luminance-scaled so black stays velvet black).
    let px = floor(ctx.uv * ctx.res);
    let brush_grain = (fx_hash21(floor(px / vec2<f32>(4.0, 1.0))) - 0.5) * 0.044 * (0.12 + 0.88 * dg);

    let silver_tone = vec3<f32>(0.90, 0.94, 1.0) * clamp(0.025 + 0.82 * l_mean, 0.0, 0.90);
    // COLOR (param_c): 0.0 -> sterling pewter relief, 0.5 -> rich anodized metal, 1.0 -> full color bas-relief.
    let color_amt = clamp(ctx.param_c, 0.0, 1.0) * (0.28 + 0.68 * ctx.color_mix);
    // Subtle directional raking sheen across the embossed metal plate (orbits when animated, 0-cost static).
    let raking = dot((ctx.uv - vec2<f32>(0.5, 0.5)) * 1.65, l_dir2) * 0.14 * (0.15 + 0.85 * dg);
    let plate_col = clamp(mix(silver_tone, src, color_amt) * (1.0 + raking) + vec3<f32>(brush_grain), vec3<f32>(0.0), vec3<f32>(1.2));

    // Bold stamped bas-relief shading: deep sharp undercuts + blazing metallic crests + bevel thickness.
    let dark_cut = fx_sstep(0.010, 0.48, max(-slope, 0.0));
    let bright_rim = fx_sstep(0.010, 0.44, max(slope, 0.0));
    let cavity = clamp((h_c - l_mean) * (0.95 + 0.65 * ctx.param_a), -0.26, 0.26);

    let undercut_col = plate_col * 0.14;
    let crest_col = mix(plate_col * 1.62 + vec3<f32>(0.26), vec3<f32>(0.98, 0.99, 1.0), 0.56 * (1.0 - color_amt * 0.45));
    let crest_gate = (0.36 + 0.64 * max(dg, edge_clean)) * (1.0 - 0.34 * hi);

    var col = mix(plate_col, undercut_col, dark_cut * 0.90);
    col = mix(col, crest_col, bright_rim * 0.88 * crest_gate);
    col = col + vec3<f32>(cavity * (0.22 + 0.78 * dg));

    // Tight metallic bevel specular catchlight (squaring only).
    let ndh = clamp(dot(n3, half3), 0.0, 1.0);
    let sp16 = emboss_pow16(ndh);
    let spec = (sp16 * sp16 * 1.05 + sp16 * 0.18) * (0.40 + 0.60 * ctx.param_a)
        * edge_clean * (0.22 + 0.78 * dg) * (1.0 - 0.44 * hi);
    col = col + mix(vec3<f32>(0.96, 0.98, 1.0), src + vec3<f32>(0.35), color_amt * 0.35) * spec;

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.35)));
}
