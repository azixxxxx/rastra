// MIT - Rastra v2.3.0 FX Mode 60: `neon_grid` (3D Luminance-Displaced Wireframe Heightfield)
// Glowing cyan-emerald wireframe grid displaced directly onto the subject's 3D luminance relief
// with Jacobian-stabilized output-pixel lines, quiet dark backgrounds, and bright-sky legibility.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let step_uv = vec2<f32>(3.0 * ctx.px_scale) * inv_res;

    // 4-tap smoothed cross around reused ctx.rgb (+ 5 taps in fx_local_bloom = 9 mode taps total).
    let l0 = ctx.luma;
    let l_l = fx_luma(fx_sample(clamp(ctx.uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_r = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_u = fx_luma(fx_sample(clamp(ctx.uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_d = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_l + l_r + l_u + l_d) * 0.16, 0.0, 1.0);
    let gx = (l_r - l_l) * 0.5;
    let gy = (l_d - l_u) * 0.5;
    let edge = clamp(length(vec2<f32>(gx, gy)) * 1.45, 0.0, 1.0);

    let exposed = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let exp_l = fx_luma(exposed);
    let max_c = max(exposed.r, max(exposed.g, exposed.b));
    let h_base = clamp(exp_l * 0.76 + max_c * 0.24, 0.0, 1.0);

    var h_eff = h_base;
    var wave_glow = 0.0;
    var drift_px = vec2<f32>(0.0, 0.0);
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let ripple = sin(ctx.uv.x * 9.0 - ctx.uv.y * 6.0 - phase * 2.6 + h_base * 4.5);
        h_eff = clamp(h_base + ripple * 0.14 * ctx.motion * (0.25 + 0.75 * h_base), 0.0, 1.0);
        let crest = 0.5 + 0.5 * sin(ctx.uv.y * 8.0 - phase * 3.1 + h_base * 5.0);
        let c2 = crest * crest;
        wave_glow = c2 * c2 * ctx.motion;
        drift_px = vec2<f32>(sin(phase * 1.1) * 4.5, cos(phase * 0.9) * 3.5) * ctx.px_scale * ctx.motion;
    }

    // Bold 3D luminance heightfield displacement BEFORE distance evaluation.
    let cell_px = clamp(ctx.res.x * ctx.scale / max(ctx.density * 0.78, 15.0), 10.0 * ctx.px_scale, 36.0 * ctx.px_scale);
    let relief = mix(16.0, 44.0, ctx.param_a) * ctx.px_scale;
    let tilt = (ctx.param_b - 0.5) * 0.30;
    let raw_px = ctx.uv * ctx.res;
    let tilt_shift = vec2<f32>((ctx.uv.y - 0.5) * ctx.res.x * tilt * 0.35, (ctx.uv.x - 0.5) * ctx.res.y * tilt * 0.25);
    let g_px = raw_px + tilt_shift + drift_px + vec2<f32>(gx * relief * 1.05, -h_eff * relief + gy * relief * 1.05);

    // Analytic output-pixel wireframe lines stabilized by local fold Jacobian.
    let jac = clamp(1.0 + length(vec2<f32>(gx, gy)) * relief / max(cell_px, 4.0) * 1.8, 1.0, 3.0);
    let d_grid = abs(fract(g_px / cell_px + 0.5) - 0.5) * cell_px / jac;
    let line_w = (0.95 + 0.38 * h_eff) * ctx.px_scale;
    let line_x = 1.0 - fx_sstep(line_w - 0.55, line_w + 0.55, d_grid.x);
    let line_y = 1.0 - fx_sstep(line_w - 0.55, line_w + 0.55, d_grid.y);
    let wire_cov = max(line_x, line_y);

    let d_node = length(d_grid);
    let node_dot = 1.0 - fx_sstep(1.35 * ctx.px_scale, 2.55 * ctx.px_scale, d_node);
    let node_halo = exp(-(d_node * d_node) / max(11.0 * ctx.px_scale * ctx.px_scale, 1.0));

    // Clean quiet dark sky: wireframe wraps tightly onto subject relief (vis -> 0 on dark void).
    let vis = fx_sstep(0.16, 0.48, h_eff + edge * 0.42);
    let hi_bg = fx_sstep(0.60, 0.86, exp_l);
    let total_cov = clamp(max(wire_cov, node_dot) * vis * mix(1.0, 0.52, hi_bg), 0.0, 1.0);

    // Blazing electric cyan-emerald wireframe palette.
    let neon_cyan = vec3<f32>(0.08, 0.98, 0.90);
    let neon_emerald = vec3<f32>(0.24, 1.0, 0.66);
    let neon_base = mix(neon_emerald, neon_cyan, fx_sstep(0.25, 0.82, h_eff));
    let src_vivid = max(mix(vec3<f32>(exp_l), exposed, 1.28), vec3<f32>(0.0));
    let wire_tint = mix(neon_base, mix(neon_base, src_vivid, 0.42), ctx.color_mix);
    let pos_ink = clamp(wire_tint * (1.12 + 0.34 * h_eff) + vec3<f32>(0.88, 1.0, 0.98) * (node_dot * 0.42 + wave_glow * 0.58), vec3<f32>(0.0), vec3<f32>(1.0));

    let dark_wire = vec3<f32>(0.04, 0.24, 0.28);
    let wire_ink = mix(pos_ink, dark_wire, hi_bg * 0.88);

    var bloom_center = ctx.rgb;
    if (ctx.chroma > 0.0001) {
        bloom_center = fx_sample(ctx.uv);
    }
    let local_bloom = fx_local_bloom_c(ctx.uv, bloom_center, 4.0, clamp(0.34 + 0.42 * mean_luma, 0.30, 0.82));
    let d_wire = min(d_grid.x, d_grid.y);
    let line_halo = wire_tint * (0.42 / (1.0 + 1.3 * d_wire * d_wire) + node_halo * 0.48);
    let glow_rgb = (line_halo + local_bloom * neon_cyan * 0.65 + neon_cyan * wave_glow * 0.50) * vis * (1.0 - hi_bg * 0.86);

    let bg_keep = mix(mix(0.22, 0.72, ctx.param_c), mix(0.86, 0.95, ctx.param_c), hi_bg);
    let composed = fx_overlay_composite(exposed, total_cov, wire_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
