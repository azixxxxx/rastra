// MIT - Rastra v2.3.0 FX Mode 64: `truchet` (Crisp Interlocked Quarter-Arc Weave)
// Bold graphic Truchet quarter-circle weave with strictly boundary-continuous stroke width
// across tile borders, velvety cobalt-obsidian ground on dark scenes, and refined cobalt ink on bright skies.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.46, 12.0),
        16.0 * ctx.px_scale,
        84.0 * ctx.px_scale
    );
    let grid = ctx.uv * ctx.res / cell_px;
    let cid = floor(grid);
    let f = grid - cid;

    let step_uv = vec2<f32>(cell_px, cell_px) / ctx.res;
    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell cross (1 chroma center + 4 cardinal neighbors at +-0.42*cell for contour orientation).
    let q_uv = step_uv * 0.42;
    let cell_rgb = fx_sample_rgb(cell_uv, ctx.chroma);
    let l0 = fx_luma(cell_rgb);
    let l_l = fx_luma(fx_sample(clamp(cell_uv - vec2<f32>(q_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_r = fx_luma(fx_sample(clamp(cell_uv + vec2<f32>(q_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_u = fx_luma(fx_sample(clamp(cell_uv - vec2<f32>(0.0, q_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_d = fx_luma(fx_sample(clamp(cell_uv + vec2<f32>(0.0, q_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_l + l_r + l_u + l_d) * 0.16, 0.0, 1.0);
    let gx = l_r - l_l;
    let gy = l_d - l_u;
    let edge = length(vec2<f32>(gx, gy));

    // Continuous per-pixel exposed luminance guarantees uniform stroke width across cell borders.
    let src_exp = fx_adaptive_exposure(ctx.rgb, ctx.luma);
    let smooth_lum = clamp(fx_luma(src_exp), 0.0, 1.0);
    let cell_exp = fx_adaptive_exposure(cell_rgb, mean_luma);
    let local_rgb = mix(cell_exp, src_exp, 0.65);

    // Choose quarter-arc flip: contour-guided on strong edges, deterministic Truchet maze elsewhere.
    let align_gain = 0.40 + 0.55 * ctx.param_b;
    let coh = fx_sstep(0.04, 0.24, edge);
    let dir_signal = -gx * gy * 18.0 * align_gain;
    let cell_rand = fx_hash21(cid + vec2<f32>(19.37, 47.13)) - 0.5;
    let flip = (dir_signal * coh + cell_rand * (1.0 - 0.70 * coh * align_gain)) > 0.0;

    // Unified tile coordinates with quarter-circle arcs centered at (0,0) and (1,1).
    let q = vec2<f32>(select(f.x, 1.0 - f.x, flip), f.y);
    let v0 = q;
    let v1 = vec2<f32>(1.0, 1.0) - q;
    let d0 = abs(length(v0) - 0.5);
    let d1 = abs(length(v1) - 0.5);
    let use_arc0 = d0 <= d1;
    let d_arc_px = select(d1, d0, use_arc0) * cell_px;
    let v_sel = select(v1, v0, use_arc0);

    // Continuous arc-length parameter across cell boundaries via checkerboard parity.
    let s_hv = 1.0 - fx_atan2_safe(v_sel.y, v_sel.x) / (0.5 * FX_PI);
    let is_odd = fract((cid.x + cid.y) * 0.5) > 0.25;
    let s_cont = select(s_hv, 2.0 - s_hv, is_odd);

    var pulse = 0.0;
    var breathe_px = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wa = 0.5 + 0.5 * sin(s_cont * FX_PI - phase * 2.8 + ctx.uv.x * 2.6 + ctx.uv.y * 1.9);
        let wb = 0.5 + 0.5 * sin(s_cont * FX_TAU - phase * 4.5 - ctx.uv.x * 1.7 + ctx.uv.y * 3.1);
        let wa2 = wa * wa;
        let wb2 = wb * wb;
        pulse = (wa2 * wa * 0.65 + wb2 * wb2 * 0.45) * ctx.motion;
        breathe_px = (sin(phase * 1.9 + ctx.uv.x * 4.0 - ctx.uv.y * 3.2) * 0.018 + pulse * 0.025) * cell_px * ctx.motion;
    }

    let hi_bg = fx_sstep(0.58, 0.86, smooth_lum);
    // Uniform boundary-continuous stroke width in output pixels (slims gracefully on bright white skies).
    let width_scale = 0.78 + 0.44 * ctx.param_a;
    let base_hw = (0.075 + 0.085 * smooth_lum) * width_scale * cell_px + breathe_px;
    let half_w_px = clamp(mix(base_hw, 0.085 * cell_px, hi_bg * 0.75), 1.3 * ctx.px_scale, 0.19 * cell_px);
    let d_px = d_arc_px - half_w_px;
    let cov = (1.0 - fx_sstep(-0.65, 0.65, d_px)) * mix(1.0, 0.52, hi_bg);

    // Graphic cobalt-to-white luminous arc palette on dark, crisp cobalt-indigo ink on bright skies.
    let cobalt_dark = vec3<f32>(0.10, 0.24, 0.64);
    let cyan_white = vec3<f32>(0.90, 0.97, 1.0);
    let arc_ramp = fx_mix_oklab(cobalt_dark, cyan_white, fx_sstep(0.08, 0.86, smooth_lum));
    let vivid_src = clamp(mix(vec3<f32>(smooth_lum), local_rgb, 1.24) * (0.95 + 0.28 * smooth_lum), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_arc = clamp(
        mix(arc_ramp, mix(arc_ramp, vivid_src, 0.68), ctx.color_mix) + vec3<f32>(0.92, 0.97, 1.0) * (pulse * 0.55),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );

    let bright_ink = mix(src_exp * 0.16, vec3<f32>(0.10, 0.22, 0.44), 0.55);
    let arc_ink = mix(pos_arc, bright_ink, hi_bg * 0.90);

    let d_out = max(d_px, 0.0);
    let halo_str = (0.30 * fx_sstep(0.42, 0.88, smooth_lum) + 0.45 * pulse) * (1.0 - hi_bg * 0.88);
    let glow_rgb = pos_arc * (halo_str / (1.0 + 1.6 * d_out * d_out));

    // Velvety deep cobalt-obsidian ground on dark scenes, airy clean bright base on bright white skies.
    let dark_stage = mix(vec3<f32>(0.018, 0.032, 0.085), src_exp * 0.45, mix(0.18, 0.72, ctx.param_c));
    let base_rgb = mix(dark_stage, src_exp, hi_bg);
    let bg_keep = mix(1.0, 0.92, hi_bg);

    let composed = fx_overlay_composite(base_rgb, cov, arc_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
