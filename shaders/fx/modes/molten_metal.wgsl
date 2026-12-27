// MIT - Rastra v2.3.0 FX Mode 79: `molten_metal` (Dark Liquid Obsidian Relief & Studio Glints)
// 8-tap image-contour-first liquid obsidian sculpture with razor-tight studio specular catchlights
// and serene dark obsidian negative space. Zero turbulent noise puddles, zero raw pow().

fn mm_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn mm_height(c: vec3<f32>) -> f32 {
    let lum = fx_luma(c);
    let pk = max(c.r, max(c.g, c.b));
    return lum * 0.80 + pk * 0.20;
}

fn mm_spec64(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    let x32 = x16 * x16;
    return x32 * x32;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let fine_step = vec2<f32>(1.25 * ctx.px_scale) / ctx.res;
    let wide_r = (4.5 + 1.8 * ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.5, 2.0);
    let wide_step = vec2<f32>(wide_r * 0.70710678) / ctx.res;

    // 4 fine axial + 4 wide diagonal taps (8 mode taps total, reusing ctx.rgb).
    let c_l = fx_sample(ctx.uv - vec2<f32>(fine_step.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(fine_step.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, fine_step.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, fine_step.y));

    let w_tl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, -wide_step.y));
    let w_tr = fx_sample(ctx.uv + vec2<f32>(wide_step.x, -wide_step.y));
    let w_bl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, wide_step.y));
    let w_br = fx_sample(ctx.uv + vec2<f32>(wide_step.x, wide_step.y));

    let mean_luma = (
        ctx.luma * 4.0
        + (fx_luma(c_l) + fx_luma(c_r) + fx_luma(c_u) + fx_luma(c_d)) * 2.0
        + fx_luma(w_tl) + fx_luma(w_tr) + fx_luma(w_bl) + fx_luma(w_br)
    ) * 0.0625;

    // Normalize relief via adaptive exposure so dark and bright subjects both sculpt sharp contours.
    let h_l = mm_height(fx_adaptive_exposure(c_l, mean_luma));
    let h_r = mm_height(fx_adaptive_exposure(c_r, mean_luma));
    let h_u = mm_height(fx_adaptive_exposure(c_u, mean_luma));
    let h_d = mm_height(fx_adaptive_exposure(c_d, mean_luma));
    let h_tl = mm_height(fx_adaptive_exposure(w_tl, mean_luma));
    let h_tr = mm_height(fx_adaptive_exposure(w_tr, mean_luma));
    let h_bl = mm_height(fx_adaptive_exposure(w_bl, mean_luma));
    let h_br = mm_height(fx_adaptive_exposure(w_br, mean_luma));

    let grad_fine = vec2<f32>(h_r - h_l, h_d - h_u) * 0.5;
    let d_main = h_br - h_tl;
    let d_cross = h_bl - h_tr;
    let grad_wide = vec2<f32>(d_main - d_cross, d_main + d_cross) * 0.35355339;

    let edge_mag = length(grad_wide) * 2.1 + length(grad_fine) * 1.3;
    let contour = fx_sstep(0.012, 0.14, edge_mag);

    // Subtle viscous liquid surface ripple strictly subordinated to image contours (90% source-driven).
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_view = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5);
    let ripple_p = p_view * (2.6 / clamp(ctx.scale, 0.45, 2.2)) + vec2<f32>(phase * 0.28, -phase * 0.22);
    let ripple_grad = fx_curl2(ripple_p) * (0.06 + 0.22 * contour);

    let n_xy = -(grad_fine * 1.55 + grad_wide * (3.1 + 2.4 * ctx.param_a)) - ripple_grad;
    let n = mm_norm3(vec3<f32>(n_xy.x, n_xy.y, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let v = mm_norm3(vec3<f32>(-p_view.x * 0.22, -p_view.y * 0.22, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let ndv = clamp(dot(n, v), 0.0, 1.0);
    let refl = n * (2.0 * ndv) - v;

    // Schlick Fresnel (squaring only).
    let om = 1.0 - ndv;
    let om2 = om * om;
    let fresnel = clamp(0.08 + 0.92 * (om2 * om2 * om), 0.0, 1.0);

    // Velvety dark obsidian body keeping quiet backgrounds pure and sleek.
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let body_lum = fx_sstep(0.06, 0.92, mean_luma);
    let obsidian_body = mix(
        vec3<f32>(0.016, 0.018, 0.024),
        adapted * (0.14 + 0.16 * body_lum),
        ctx.color_mix * 0.72
    );

    // Dark studio reflection band sculpted strictly to contour curvature.
    let warmth = clamp(ctx.param_b, 0.0, 1.0);
    let ry = clamp(refl.y + select(0.0, sin(phase * 0.85) * 0.18 * ctx.motion, has_motion), -1.0, 1.0);
    let softbox = fx_sstep(0.18, 0.68, ry) * (0.35 + 0.65 * fresnel);
    let alloy_tint = mix(vec3<f32>(0.84, 0.89, 0.97), vec3<f32>(0.98, 0.78, 0.54), warmth * 0.55);
    let env_sheen = alloy_tint * (softbox * (0.14 + 0.42 * contour));

    // Dual studio specular catchlights: razor-tight pinpoint streak (ndh^256) + metallic rim (ndh^64).
    let gloss = 0.75 + 0.75 * ctx.param_c;
    let l1_ang = 0.75 + select(0.0, phase * 0.95, has_motion);
    let l2_ang = -2.35 - select(0.0, phase * 0.72, has_motion);
    let l1 = mm_norm3(vec3<f32>(cos(l1_ang) * 0.76, sin(l1_ang) * 0.36 + 0.50, 0.76), vec3<f32>(0.4, 0.6, 0.7));
    let l2 = mm_norm3(vec3<f32>(cos(l2_ang) * 0.78, sin(l2_ang) * 0.34 - 0.34, 0.74), vec3<f32>(-0.5, -0.3, 0.8));
    let h1 = mm_norm3(l1 + v, vec3<f32>(0.0, 0.0, 1.0));
    let h2 = mm_norm3(l2 + v, vec3<f32>(0.0, 0.0, 1.0));

    let s1_64 = mm_spec64(clamp(dot(n, h1), 0.0, 1.0));
    let s1_256 = s1_64 * s1_64 * s1_64 * s1_64;
    let s2_64 = mm_spec64(clamp(dot(n, h2), 0.0, 1.0));
    let s2_256 = s2_64 * s2_64 * s2_64 * s2_64;

    let key_col = mix(vec3<f32>(0.96, 0.98, 1.0), vec3<f32>(1.0, 0.84, 0.62), warmth * 0.48);
    let rim_col = vec3<f32>(0.78, 0.88, 1.0);
    let glint_gate = 0.22 + 0.78 * contour;

    let spec = (
        key_col * (s1_64 * 0.55 + s1_256 * 1.75)
        + rim_col * (s2_64 * 0.44 + s2_256 * 1.45)
    ) * (gloss * glint_gate);

    // Crisp grazing liquid-mercury rim tracing form ridges cleanly.
    let edge_rim = alloy_tint * (contour * (0.24 + 0.65 * fresnel) * gloss);
    let sweep_sheen = select(
        vec3<f32>(0.0),
        alloy_tint * (0.045 * (0.5 + 0.5 * sin(p_view.x * 5.0 - p_view.y * 3.2 + phase * 1.7)) * (0.35 + 0.65 * contour) * ctx.motion),
        has_motion
    );

    let col = obsidian_body + env_sheen + spec + edge_rim + sweep_sheen;
    return fx_soft_shoulder(col);
}
