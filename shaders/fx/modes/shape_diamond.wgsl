// MIT - Rastra v2.3.0 FX Mode 37: `shape_diamond` (Hollow-to-Solid L1 Diamond Overlay)
// Preserves continuous photography via fx_adaptive_exposure + fx_overlay_composite:
// open dark/light diamond outlines on midtones/petals morphing into faceted luminous jewels on peaks.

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

    let cell_exp = fx_adaptive_exposure(src, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.62 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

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

    let vis = fx_sstep(0.035, 0.22, drive + 0.06 * e_gate);
    let size_gain = 0.80 + 0.40 * ctx.param_a;
    let rad_hi = 0.45 * cell;
    let radius_px = clamp((0.15 + 0.30 * sqrt(drive) * size_gain) * cell * radius_mod, min(1.5, rad_hi), rad_hi);

    // Output-pixel L1 diamond SDF: hollow outlines in midtones -> solid faceted jewels on highlights.
    let d_px = (abs(p_px.x) + abs(p_px.y) - radius_px) * 0.70710678;
    let fill = 1.0 - fx_sstep(-0.6, 0.6, d_px);
    let outline = 1.0 - fx_sstep(-0.6, 0.6, abs(d_px) - 0.70 * ctx.px_scale);
    let tiny_solid = 1.0 - fx_sstep(5.5, 8.0, cell);
    let solid_t = max(fx_sstep(0.48, 0.82, drive), tiny_solid);
    let mask = vis * mix(outline, fill, solid_t);

    // Jewel facet shading applied only inside filled bright diamonds.
    let r_norm = (abs(p_px.x) + abs(p_px.y)) / max(radius_px, 1.0);
    let bevel_mask = fx_sstep(0.36, 0.56, r_norm);
    let ridge_hi = radius_px * 0.3;
    let ridge_aa = clamp(1.4, min(0.8, ridge_hi), ridge_hi);
    let sx = fx_sstep(-ridge_aa, ridge_aa, p_px.x) * 2.0 - 1.0;
    let sy = fx_sstep(-ridge_aa, ridge_aa, p_px.y) * 2.0 - 1.0;
    let ndl = dot(vec2<f32>(sx, sy) * 0.70710678, light_dir);
    let facet_mul = mix(1.0, clamp(1.06 + bevel_mask * ndl * (0.22 + 0.24 * ctx.param_b) - fx_sstep(0.78, 1.02, r_norm) * 0.12, 0.68, 1.32), solid_t);

    let vivid_src = clamp(mix(vec3<f32>(l_exp), cell_exp, 1.20 + 0.18 * ctx.param_b), vec3<f32>(0.0), vec3<f32>(1.0));
    let mono_col = ctx.tint * (0.42 + 0.78 * drive);
    let pos_base = mix(mono_col, vivid_src * (1.06 + 0.22 * drive), ctx.color_mix);
    let glint_col = mix(vec3<f32>(1.0, 0.99, 0.95), vivid_src + vec3<f32>(0.32), 0.35);
    let pos_ink = clamp(pos_base * facet_mul + glint_col * (glint_boost * 0.42 * (0.4 + 0.6 * solid_t)), vec3<f32>(0.0), vec3<f32>(1.0));

    // Bright petals/clouds get crisp dark open diamond outlines while peak fills stay luminous.
    let hi_bg = fx_sstep(0.54, 0.80, fx_luma(src_exp));
    let neg_w = hi_bg * (1.0 - solid_t * 0.85);
    let ink_col = mix(pos_ink, src_exp * 0.14, neg_w * 0.90);

    // Tight analytic halo on luminous diamond peaks.
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.34 * cell, 0.48 * cell, length(p_px));
    let halo = pos_ink
        * (0.32 * fx_sstep(0.50, 0.86, drive) / (1.0 + 1.8 * d_out * d_out))
        * (0.60 + 0.65 * ctx.param_b)
        * bound_fade
        * (1.0 - hi_bg * (1.0 - solid_t) * 0.85);

    let bg_keep = mix(0.84, 0.95, ctx.param_c);
    let composed = fx_overlay_composite(src_exp, mask, ink_col, halo, bg_keep);
    return fx_soft_shoulder(composed);
}
