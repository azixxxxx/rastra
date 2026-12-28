// MIT - Rastra v2.4.0 FX Mode 60: `neon_grid` (Synthwave Perspective Horizon + 3D Relief Wireframe)
// Razor-sharp derivative-AA perspective neon ground grid + glowing horizon beam + 3D luminance
// relief wireframe over intact photography. Vivid on DARK (zero milky sky lift), crisp on BRIGHT.
// UI sliders: GRID / GLOW / HORIZ (animated).
// Tap budget: 1 prelude (`ctx.rgb`) + 4 cross gradient + 4 local bloom = 9 taps total.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let inv_res = vec2<f32>(1.0 / max(res.x, 1.0), 1.0 / max(res.y, 1.0));
    let step_uv = vec2<f32>(2.2 * pxs) * inv_res;

    // 4-tap cross gradient around reused ctx.rgb (+4 in fx_local_bloom_c = 9 taps total).
    let l0 = ctx.luma;
    let l_l = fx_luma(fx_sample(clamp(ctx.uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_r = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_u = fx_luma(fx_sample(clamp(ctx.uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_d = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_l + l_r + l_u + l_d) * 0.16, 0.0, 1.0);
    let peak_luma = max(l0, max(max(l_l, l_r), max(l_u, l_d)));
    let gx = (l_r - l_l) * 0.5;
    let gy = (l_d - l_u) * 0.5;
    let edge = clamp(length(vec2<f32>(gx, gy)) * 1.5, 0.0, 1.0);

    let max_c = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let h_base = clamp(l0 * 0.72 + max_c * 0.28, 0.0, 1.0);

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    // UI sliders: param_a = GRID, param_b = GLOW, param_c = HORIZ.
    let grid_scale = clamp(
        mix(1.8, 5.2, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        1.2,
        8.5
    );
    let glow_gain = mix(0.28, 1.15, ctx.param_b);
    let horizon_y = mix(0.36, 0.72, ctx.param_c);
    let vp_x = 0.5 + (ctx.param_c - 0.5) * 0.08;

    var h_eff = h_base;
    var z_scroll = 0.0;
    var wave_glow = 0.0;
    if (has_m) {
        let ripple = sin(ctx.uv.x * 9.0 - ctx.uv.y * 6.0 - phase * 2.6 + h_base * 4.5);
        h_eff = clamp(h_base + ripple * 0.12 * m * (0.25 + 0.75 * h_base), 0.0, 1.0);
        z_scroll = phase * 1.35 * m;
        let crest = 0.5 + 0.5 * sin(ctx.uv.y * 8.0 - phase * 3.1 + h_base * 5.0);
        let c2 = crest * crest;
        wave_glow = c2 * c2 * m;
    }

    let hi_bg = fx_sstep(0.58, 0.84, l0);
    let line_hw = clamp((0.58 + 0.44 * ctx.param_b) * pxs, 0.52 * pxs, 1.45 * pxs);

    // 1. Perspective synthwave ground plane below horizon_y with analytic derivative AA (zero moire!).
    let dy = ctx.uv.y - horizon_y;
    let ex = (ctx.uv.x - vp_x) * aspect;
    let d_persp = max(dy, 0.0) + 0.032;
    let relief_p = mix(0.18, 0.55, ctx.param_a) * (h_eff - 0.25);
    let xw = (ex / d_persp) * grid_scale + relief_p * 0.45;
    let zw = (0.65 / d_persp) * grid_scale + z_scroll - relief_p * 0.28;

    let dxdx = grid_scale * aspect / max(d_persp * res.x, 1e-4);
    let dxdy = grid_scale * abs(ex) / max(d_persp * d_persp * res.y, 1e-4);
    let dzdy = 0.65 * grid_scale / max(d_persp * d_persp * res.y, 1e-4);
    let dx_px = abs(fract(xw + 0.5) - 0.5) / max(length(vec2<f32>(dxdx, dxdy)), 1e-4);
    let dz_px = abs(fract(zw + 0.5) - 0.5) / max(dzdy, 1e-4);

    let below_hor = fx_sstep(0.004, 0.032, dy);
    let dist_fade = fx_sstep(0.014, 0.14, dy);
    let nyq_z = 1.0 - fx_sstep(0.32, 0.62, dzdy);
    let p_hw = line_hw * mix(0.68, 1.05, dist_fade);
    let p_cov_x = (1.0 - fx_sstep(p_hw - 0.48, p_hw + 0.48, dx_px)) * dist_fade;
    let p_cov_z = (1.0 - fx_sstep(p_hw - 0.48, p_hw + 0.48, dz_px)) * dist_fade * nyq_z;
    let persp_cov = max(p_cov_x, p_cov_z) * below_hor;
    let d_persp_min = min(dx_px, dz_px);

    // Crisp glowing synthwave horizon beam.
    let hy_px = abs(dy) * res.y;
    let hor_core = 1.0 - fx_sstep(0.45 * pxs, 1.25 * pxs, hy_px);
    let hor_sigma = mix(3.5, 9.5, ctx.param_b) * pxs;
    let hor_glow = exp(-(hy_px * hy_px) / max(2.0 * hor_sigma * hor_sigma, 1.0)) * glow_gain * 0.55;

    // 2. Crisp 3D luminance-displaced wireframe relief wrapping bright structures & skyline.
    let cell_px = clamp(
        res.x * ctx.scale / max(mix(28.0, 68.0, ctx.param_a) * (ctx.density / 64.0), 16.0),
        10.0 * pxs,
        38.0 * pxs
    );
    let relief_px = mix(10.0, 28.0, ctx.param_a) * pxs;
    let raw_px = ctx.uv * res;
    let g_px = raw_px + vec2<f32>(gx * relief_px * 0.85, -h_eff * relief_px + gy * relief_px * 0.85);
    let jac = clamp(1.0 + edge * relief_px / max(cell_px, 4.0) * 1.5, 1.0, 2.8);
    let d_grid = abs(fract(g_px / cell_px + 0.5) - 0.5) * cell_px / jac;
    let r_hw = line_hw * 0.90;
    let rel_x = 1.0 - fx_sstep(r_hw - 0.48, r_hw + 0.48, d_grid.x);
    let rel_y = 1.0 - fx_sstep(r_hw - 0.48, r_hw + 0.48, d_grid.y);
    let d_node = length(d_grid);
    let node_dot = 1.0 - fx_sstep(1.15 * pxs, 2.15 * pxs, d_node);

    // Relief wraps salient subject structures; quiet dark sky above horizon stays pure obsidian!
    let void_gate = fx_sstep(0.025, 0.085, max(peak_luma, 0.80 * max_c) + 0.35 * edge);
    let rel_vis = fx_sstep(0.08, 0.34, h_eff + edge * 0.55) * void_gate * (1.0 - below_hor * 0.65);
    let rel_cov = max(max(rel_x, rel_y), node_dot) * rel_vis;

    // Combine perspective plane + horizon line + relief mesh (preserve sharp text/cables on bright).
    let raw_cov = max(max(persp_cov * 0.92, hor_core * 0.85), rel_cov);
    let total_cov = clamp(raw_cov * mix(1.0, 0.58, hi_bg), 0.0, 1.0);

    // Synthwave electric cyan <-> neon magenta gradient across perspective depth & luminance.
    let neon_cyan = vec3<f32>(0.08, 0.96, 0.98);
    let neon_magenta = vec3<f32>(1.0, 0.22, 0.78);
    let synth_mix = clamp(below_hor * (0.28 + 0.52 * (1.0 - dist_fade)) + hor_core * 0.72, 0.0, 1.0);
    let neon_base = mix(neon_cyan, neon_magenta, synth_mix);
    let wire_tint = mix(neon_base, mix(neon_base, ctx.rgb * 1.15 + vec3<f32>(0.12), 0.35), ctx.color_mix * (1.0 - below_hor * 0.55));
    let pos_ink = clamp(
        wire_tint * (1.08 + 0.28 * h_eff) + vec3<f32>(0.94, 0.99, 1.0) * (node_dot * rel_vis * 0.45 + hor_core * 0.40 + wave_glow * 0.45),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
    let dark_wire = clamp(mix(vec3<f32>(0.04, 0.24, 0.34), vec3<f32>(0.24, 0.08, 0.28), synth_mix), vec3<f32>(0.03), vec3<f32>(0.34));
    let wire_ink = mix(pos_ink, dark_wire, hi_bg * 0.90);

    // Local highlight bloom (+4 taps) + tight analytic line halo (zero dark-sky fog & zero bright whiteout).
    let local_bloom = fx_local_bloom_c(ctx.uv, ctx.rgb, 3.4, clamp(0.34 + 0.42 * mean_luma, 0.30, 0.82));
    let d_rel_min = min(d_grid.x, d_grid.y);
    let persp_halo = wire_tint * (0.42 / (1.0 + 1.45 * d_persp_min * d_persp_min)) * below_hor * dist_fade;
    let rel_halo = wire_tint * (0.32 / (1.0 + 1.65 * d_rel_min * d_rel_min)) * rel_vis;
    let glow_rgb = (
        (persp_halo + rel_halo) * glow_gain
        + neon_magenta * hor_glow
        + local_bloom * neon_cyan * (0.35 * glow_gain * rel_vis)
        + neon_cyan * (wave_glow * 0.32 * max(below_hor, rel_vis))
    ) * (1.0 - hi_bg * 0.92);

    let bg_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(ctx.rgb, total_cov, wire_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
