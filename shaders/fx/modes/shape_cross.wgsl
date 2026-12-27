// MIT - Rastra v2.3.0 FX Mode 35: `shape_cross` (Hairline Registration Cross Overlay)
// Razor-thin luminous `+` registration crosses over intact photography via fx_overlay_composite,
// dark drafting ink on bright skies, clean dark-space suppression, and gradient-wave rotation.

fn fx_shape_cross_box_sdf(p: vec2<f32>, half_ext: vec2<f32>) -> f32 {
    let q = abs(p) - half_ext;
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(6.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell stencil (center chroma + 4 cardinal neighbors for mean_luma, edge & gradient angle).
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let l0 = fx_luma(src);
    let l_l = fx_luma(fx_sample(clamp(center_uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_r = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_u = fx_luma(fx_sample(clamp(center_uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_d = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_l + l_r + l_u + l_d) * 0.16, 0.0, 1.0);
    let grad = vec2<f32>(l_r - l_l, l_d - l_u);
    let edge = clamp(length(grad) * 0.70710678, 0.0, 1.0);

    let cell_exp = fx_adaptive_exposure(src, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.62 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

    var p_px = p_raw_px;
    var drive = base_drive;
    var thick_pulse = 1.0;
    var glow_pulse = 1.0;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let grad_angle = fx_atan2_safe(grad.y, grad.x);
        let seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let wave_a = sin(phase * 2.15 + cid.x * 0.14 + cid.y * 0.11 + grad_angle * 0.65 + seed * 1.35);
        let wave_b = cos(phase * 1.55 - cid.x * 0.09 + cid.y * 0.13 + e_gate * 2.40 + seed * 0.85);

        let rot = (0.42 + 0.58 * e_gate + 0.25 * base_drive) * (FX_PI * 0.25) * wave_a * ctx.motion;
        let ca = cos(rot);
        let sa = sin(rot);
        p_px = vec2<f32>(p_raw_px.x * ca - p_raw_px.y * sa, p_raw_px.x * sa + p_raw_px.y * ca);

        thick_pulse = 1.0 + (0.32 * wave_b + 0.22 * e_gate * wave_a) * ctx.motion;
        drive = clamp(base_drive + (0.18 * wave_a + 0.12 * wave_b) * ctx.motion * (0.35 + 0.65 * base_drive), 0.0, 1.0);
        glow_pulse = 1.0 + 0.55 * max(wave_b, 0.0) * ctx.motion;
    }

    let vis = fx_sstep(0.04, 0.22, drive + 0.08 * e_gate);
    let size_ctrl = 0.76 + 0.48 * ctx.param_a;
    let arm_hi = 0.45 * cell;
    let arm_px = clamp((0.18 + 0.27 * sqrt(drive)) * size_ctrl * cell, min(2.2, arm_hi), arm_hi);
    let hw_hi = min(1.90 * ctx.px_scale, arm_px * 0.24);
    let half_w_px = clamp(
        (0.62 + 0.48 * drive * (0.6 + 0.8 * ctx.param_a)) * ctx.px_scale * thick_pulse,
        min(0.55, hw_hi),
        hw_hi
    );

    let d_h = fx_shape_cross_box_sdf(p_px, vec2<f32>(arm_px, half_w_px));
    let d_v = fx_shape_cross_box_sdf(p_px, vec2<f32>(half_w_px, arm_px));
    let d_cross_px = min(d_h, d_v);
    let cov = (1.0 - fx_sstep(-0.6, 0.6, d_cross_px)) * vis;

    // Dual-polarity ink: luminous highlight crosses on dark, dark architectural ink on bright skies.
    let mono_fg = ctx.tint * (0.42 + 0.78 * drive);
    let color_fg = cell_exp * (1.12 + 0.28 * ctx.param_b);
    let pos_base = mix(mono_fg, color_fg, ctx.color_mix);
    let pos_ink = clamp(mix(pos_base, vec3<f32>(0.96, 0.99, 1.0), fx_sstep(0.58, 0.95, drive) * 0.38), vec3<f32>(0.0), vec3<f32>(1.0));

    let hi_bg = fx_sstep(0.55, 0.82, fx_luma(src_exp)) * (1.0 - e_gate * 0.35);
    let ink_col = mix(pos_ink, src_exp * 0.14, hi_bg * 0.90);

    // Tight bounded analytic highlight glow.
    let d_out = max(d_cross_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.34 * cell, 0.48 * cell, length(p_raw_px));
    let halo = pos_ink
        * (0.36 * fx_sstep(0.46, 0.86, drive) / (1.0 + 1.8 * d_out * d_out))
        * (0.55 + 0.75 * ctx.param_b)
        * glow_pulse
        * bound_fade
        * (1.0 - hi_bg * 0.85);

    let bg_keep = mix(0.85, 0.95, ctx.param_c);
    let composed = fx_overlay_composite(src_exp, cov, ink_col, halo, bg_keep);
    return fx_soft_shoulder(composed);
}
