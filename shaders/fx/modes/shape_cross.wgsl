// MIT - Rastra v2.4.0 FX Mode 35: `shape_cross` (Razor-Sharp Hairline Registration Cross Overlay)
// Precision-etched `+` registration crosses over intact photography with 1-pixel SDF AA,
// clean dark-void suppression, and unified zero-dead-zone dual-polarity across bright skies.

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

    let raw_cell_peak = max(src.r, max(src.g, src.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let cell_exp = mix(src, fx_adaptive_exposure(src, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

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

    // Clean void gate: pure black backdrops stay crisp black without faint noisy crosses.
    let vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.16 * e_gate);
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));

    let size_ctrl = 0.76 + 0.48 * ctx.param_a;
    let arm_hi = 0.44 * cell;
    let arm_px = clamp((0.18 + 0.25 * sqrt(drive)) * size_ctrl * cell, min(2.2, arm_hi), arm_hi);
    let hw_hi = min(1.55 * ctx.px_scale, arm_px * 0.22);
    let half_w_px = clamp(
        (0.56 + 0.38 * drive * (0.6 + 0.8 * ctx.param_a)) * ctx.px_scale * thick_pulse,
        min(0.48, hw_hi),
        hw_hi
    );

    let d_h = fx_shape_cross_box_sdf(p_px, vec2<f32>(arm_px, half_w_px));
    let d_v = fx_shape_cross_box_sdf(p_px, vec2<f32>(half_w_px, arm_px));
    let d_cross_px = min(d_h, d_v);
    let cov = (1.0 - fx_sstep(-0.45, 0.45, d_cross_px)) * vis;

    // Dual-polarity drafting ink: luminous highlight crosses on dark, deep tinted architectural ink on bright skies.
    let mono_fg = ctx.tint * (0.45 + 0.75 * drive);
    let vivid_fg = clamp(mix(vec3<f32>(l_exp), cell_exp, 1.24), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_base = mix(mono_fg, vivid_fg * (1.14 + 0.26 * ctx.param_b), ctx.color_mix);
    let pos_ink = clamp(mix(pos_base, vec3<f32>(0.97, 0.99, 1.0), fx_sstep(0.58, 0.95, drive) * 0.36), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_ink = clamp(mix(cell_exp * 0.22, vec3<f32>(0.06, 0.09, 0.15), 0.50), vec3<f32>(0.03), vec3<f32>(0.28));

    let bg_keep = mix(0.87, 0.96, ctx.param_c);
    let base_photo = clamp(src_exp * mix(bg_keep, 0.97, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), cov * 0.92), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = cov * mix(0.58, 0.44, fx_sstep(0.76, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    var col = mix(pos_comp, neg_comp, is_bright_bg);

    // Tight bounded analytic highlight sparkle on dark/midtones only (zero bright-sky haze).
    let d_out = max(d_cross_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, length(p_raw_px));
    let halo = pos_ink
        * (0.28 * fx_sstep(0.48, 0.88, drive) / (1.0 + 3.2 * d_out * d_out))
        * (0.55 + 0.72 * ctx.param_b)
        * glow_pulse
        * bound_fade
        * (1.0 - is_bright_bg)
        * (1.0 - cov * 0.85);
    col = col + (vec3<f32>(1.0) - col) * clamp(halo, vec3<f32>(0.0), vec3<f32>(0.45));

    return fx_soft_shoulder(col);
}
