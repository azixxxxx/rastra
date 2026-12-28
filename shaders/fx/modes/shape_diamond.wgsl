// MIT - Rastra v2.4.0 FX Mode 37: `shape_diamond` (Razor-Sharp Hollow-to-Jewel Diamond Overlay)
// Precision L1 diamond outlines on midtones & bright plateaus (zero bright-sky white checkerboard!)
// morphing into faceted luminous jewels strictly on dark-backdrop highlights & local contrast peaks.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let local = (g - cid) - vec2<f32>(0.5, 0.5);
    let p_px = local * cell;

    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell stencil (1 chroma center + 4 diagonal taps reused for cell color, mean_luma & edge).
    let q = step_uv * 0.34;
    let c0 = fx_sample_rgb(center_uv, ctx.chroma);
    let c1 = fx_sample(clamp(center_uv + vec2<f32>(-q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c2 = fx_sample(clamp(center_uv + vec2<f32>(q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c3 = fx_sample(clamp(center_uv + vec2<f32>(-q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c4 = fx_sample(clamp(center_uv + vec2<f32>(q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(c0);
    let l1 = fx_luma(c1);
    let l2 = fx_luma(c2);
    let l3 = fx_luma(c3);
    let l4 = fx_luma(c4);
    let mean_luma = clamp(l0 * 0.36 + (l1 + l2 + l3 + l4) * 0.16, 0.0, 1.0);
    let edge = clamp(length(vec2<f32>((l2 + l4) - (l1 + l3), (l3 + l4) - (l1 + l2))) * 0.70710678, 0.0, 1.0);
    let src = c0 * 0.52 + (c1 + c2 + c3 + c4) * 0.12;

    let raw_cell_peak = max(src.r, max(src.g, src.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let cell_exp = mix(src, fx_adaptive_exposure(src, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

    var drive = base_drive;
    var radius_mod = 1.0;
    var glint_boost = 0.0;
    var light_dir = vec2<f32>(-0.68, -0.73);

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let diag = (cid.x * 0.85 + cid.y * 0.65) * 0.24;
        let cell_h = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let wave = sin(phase * 2.2 - diag + base_drive * 2.5);
        let shimmer = sin(phase * 3.1 - diag * 1.35 + cell_h * FX_TAU);
        let w = 0.35 + 0.65 * base_drive;

        radius_mod = 1.0 + wave * 0.26 * w * ctx.motion;
        drive = clamp(base_drive + wave * 0.18 * w * ctx.motion, 0.0, 1.0);
        glint_boost = fx_sstep(0.28, 0.96, shimmer) * w * ctx.motion;

        let sway = sin(phase * 1.4 - diag * 0.5) * 0.34 * ctx.motion;
        let cs = cos(sway);
        let sn = sin(sway);
        light_dir = vec2<f32>(light_dir.x * cs - light_dir.y * sn, light_dir.x * sn + light_dir.y * cs);
    }

    let vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.16 * e_gate);
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));

    let size_gain = 0.80 + 0.40 * ctx.param_a;
    let rad_hi = 0.44 * cell;
    let pos_rad = (0.16 + 0.28 * sqrt(drive) * size_gain) * cell * radius_mod;
    let neg_rad = (0.20 + 0.14 * (1.10 - clamp(mean_luma, 0.5, 1.0)) * size_gain) * cell * radius_mod;
    let radius_px = clamp(mix(pos_rad, neg_rad, is_bright_bg), min(1.5, rad_hi), rad_hi);

    // Razor-sharp 1-pixel L1 diamond SDF:
    // keep flat bright skies as open hairline architectural diamonds (zero white checkerboard flood!),
    // reserving solid faceted jewels for dark/vivid highlights and true specular peaks.
    let d_px = (abs(p_px.x) + abs(p_px.y) - radius_px) * 0.70710678;
    let fill = 1.0 - fx_sstep(-0.45, 0.45, d_px);
    let outline = 1.0 - fx_sstep(-0.45, 0.45, abs(d_px) - 0.62 * ctx.px_scale);
    let tiny_solid = 1.0 - fx_sstep(5.5, 8.0, cell);
    let local_peak = fx_sstep(0.05, 0.16, l0 - mean_luma) * fx_sstep(0.84, 0.96, l0);
    let jewel_gate = max(fx_sstep(0.52, 0.84, drive) * (1.0 - is_bright_bg), local_peak);
    let solid_t = max(jewel_gate, tiny_solid * (1.0 - is_bright_bg));
    let mask = vis * mix(outline, fill, solid_t);

    // Faceted jewel shading inside filled bright diamonds.
    let r_norm = (abs(p_px.x) + abs(p_px.y)) / max(radius_px, 1.0);
    let bevel_mask = fx_sstep(0.36, 0.56, r_norm);
    let ridge_hi = radius_px * 0.3;
    let ridge_aa = clamp(1.1, min(0.6, ridge_hi), ridge_hi);
    let sx = fx_sstep(-ridge_aa, ridge_aa, p_px.x) * 2.0 - 1.0;
    let sy = fx_sstep(-ridge_aa, ridge_aa, p_px.y) * 2.0 - 1.0;
    let ndl = dot(vec2<f32>(sx, sy) * 0.70710678, light_dir);
    let facet_mul = mix(1.0, clamp(1.06 + bevel_mask * ndl * (0.24 + 0.24 * ctx.param_b) - fx_sstep(0.78, 1.02, r_norm) * 0.14, 0.66, 1.34), solid_t);

    let vivid_src = clamp(mix(vec3<f32>(l_exp), cell_exp, 1.24 + 0.18 * ctx.param_b), vec3<f32>(0.0), vec3<f32>(1.0));
    let mono_col = ctx.tint * (0.45 + 0.75 * drive);
    let pos_base = mix(mono_col, vivid_src * (1.08 + 0.22 * drive), ctx.color_mix);
    let glint_col = mix(vec3<f32>(1.0, 0.99, 0.95), vivid_src + vec3<f32>(0.32), 0.35);
    let pos_ink = clamp(pos_base * facet_mul + glint_col * (glint_boost * 0.42 * (0.4 + 0.6 * solid_t)), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_ink = clamp(mix(cell_exp * 0.22, vec3<f32>(0.06, 0.09, 0.15), 0.50), vec3<f32>(0.03), vec3<f32>(0.28));

    let bg_keep = mix(0.86, 0.96, ctx.param_c);
    let base_photo = clamp(src_exp * mix(bg_keep, 0.97, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), mask * 0.92), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = mask * mix(0.52, 0.38, fx_sstep(0.76, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    let use_neg = is_bright_bg * (1.0 - local_peak);
    var col = mix(pos_comp, neg_comp, use_neg);

    // Tight analytic sparkle halo on luminous diamond peaks only.
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, length(p_px));
    let halo = pos_ink
        * (0.28 * fx_sstep(0.52, 0.88, drive) / (1.0 + 3.2 * d_out * d_out))
        * (0.60 + 0.65 * ctx.param_b)
        * bound_fade
        * (1.0 - use_neg)
        * (1.0 - mask * 0.85);
    col = col + (vec3<f32>(1.0) - col) * clamp(halo, vec3<f32>(0.0), vec3<f32>(0.45));

    return fx_soft_shoulder(col);
}
