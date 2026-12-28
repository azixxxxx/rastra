// MIT - Rastra v2.4.0 FX Mode 64: `truchet` (Crisp Beveled Interlocked Quarter-Arc Weave)
// Boundary-continuous analytic SDF Truchet ribbons with subtle 3D bevel highlight profile,
// 0.95px AA, energy-masked dark-sky void preservation (zero navy lift or dark-sky clutter!),
// and crisp cobalt-ink bright-sky compositing. UI sliders: TILES / WIDTH / GLOW.
// Tap budget: 1 prelude (`ctx.rgb`) + 5 cell cross probes = 6 taps total.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    // UI sliders: param_a = TILES, param_b = WIDTH, param_c = GLOW.
    let cols = clamp(
        mix(18.0, 48.0, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        12.0,
        68.0
    );
    let cell_px = clamp(ctx.res.x / cols, 14.0 * pxs, 72.0 * pxs);
    let grid = ctx.uv * ctx.res / cell_px;
    let cid = floor(grid);
    let f = grid - cid;

    let step_uv = vec2<f32>(cell_px, cell_px) / ctx.res;
    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell cross (+1 prelude ctx.rgb = 6 taps total).
    let q_uv = step_uv * 0.42;
    let cell_rgb = fx_sample(cell_uv);
    let l0 = fx_luma(cell_rgb);
    let l_l = fx_luma(fx_sample(clamp(cell_uv - vec2<f32>(q_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_r = fx_luma(fx_sample(clamp(cell_uv + vec2<f32>(q_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_u = fx_luma(fx_sample(clamp(cell_uv - vec2<f32>(0.0, q_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_d = fx_luma(fx_sample(clamp(cell_uv + vec2<f32>(0.0, q_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let peak_cell_l = max(l0, max(max(l_l, l_r), max(l_u, l_d)));
    let gx = l_r - l_l;
    let gy = l_d - l_u;
    let edge = length(vec2<f32>(gx, gy));

    let smooth_lum = clamp(ctx.luma, 0.0, 1.0);
    let max_px = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let local_rgb = mix(cell_rgb, ctx.rgb, 0.68);

    // Energy-masked dark-void gate: empty midnight sky stays pure obsidian; neon towers/moon/detail weave cleanly!
    let energy = max(max(smooth_lum, 0.80 * max_px), max(peak_cell_l * 0.85, edge * 1.25));
    let vis = fx_sstep(0.055, 0.16, energy);

    // Contour-guided quarter-arc orientation on strong edges, deterministic Truchet maze elsewhere.
    let align_gain = 0.68;
    let coh = fx_sstep(0.04, 0.22, edge);
    let dir_signal = -gx * gy * 18.0 * align_gain;
    let cell_rand = fx_hash21(cid + vec2<f32>(19.37, 47.13)) - 0.5;
    let flip = (dir_signal * coh + cell_rand * (1.0 - 0.70 * coh * align_gain)) > 0.0;

    let q = vec2<f32>(select(f.x, 1.0 - f.x, flip), f.y);
    let v0 = q;
    let v1 = vec2<f32>(1.0, 1.0) - q;
    let d0 = abs(length(v0) - 0.5);
    let d1 = abs(length(v1) - 0.5);
    let use_arc0 = d0 <= d1;
    let d_arc_px = select(d1, d0, use_arc0) * cell_px;
    let v_sel = select(v1, v0, use_arc0);

    // Continuous arc-length parameter across tile borders via checkerboard parity.
    // Guard v_sel == (0,0) BEFORE calling fx_atan2_safe (WGSL select evaluates both operands).
    let v_ang_x = select(v_sel.x, 1.0, dot(v_sel, v_sel) < 1e-10);
    let s_hv = 1.0 - fx_atan2_safe(v_sel.y, v_ang_x) / (0.5 * FX_PI);
    let is_odd = fract((cid.x + cid.y) * 0.5) > 0.25;
    let s_cont = select(s_hv, 2.0 - s_hv, is_odd);

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    var pulse = 0.0;
    var breathe_px = 0.0;
    if (has_m) {
        let wa = 0.5 + 0.5 * sin(s_cont * FX_PI - phase * 2.8 + ctx.uv.x * 2.6 + ctx.uv.y * 1.9);
        let wb = 0.5 + 0.5 * sin(s_cont * FX_TAU - phase * 4.5 - ctx.uv.x * 1.7 + ctx.uv.y * 3.1);
        let wa2 = wa * wa;
        let wb2 = wb * wb;
        pulse = (wa2 * wa * 0.65 + wb2 * wb2 * 0.45) * m;
        breathe_px = (sin(phase * 1.9 + ctx.uv.x * 4.0 - ctx.uv.y * 3.2) * 0.015 + pulse * 0.022) * cell_px * m;
    }

    let hi_bg = fx_sstep(0.60, 0.86, smooth_lum);
    // Boundary-continuous stroke width controlled by WIDTH (`param_b`).
    let width_scale = mix(0.62, 1.32, ctx.param_b);
    let base_hw = (0.068 + 0.072 * smooth_lum) * width_scale * cell_px + breathe_px;
    let half_w_px = clamp(mix(base_hw, 0.078 * width_scale * cell_px, hi_bg * 0.72), 1.05 * pxs, 0.19 * cell_px);
    let d_px = d_arc_px - half_w_px;
    let cov = (1.0 - fx_sstep(-0.48, 0.48, d_px)) * vis * mix(0.92, 0.54, hi_bg);

    // Analytic 3D bevel crest along ribbon centerline (adds razor-crisp tactile relief without blurring).
    let edge_frac = clamp(d_arc_px / max(half_w_px, 0.5), 0.0, 1.0);
    let bevel = cos(edge_frac * 1.45);
    let bevel_crest = fx_sstep(0.55, 0.98, bevel);

    // Vivid cobalt-to-ice-cyan luminous arc palette on dark/midtones, crisp cobalt-indigo ink on bright skies.
    let glow_gain = mix(0.18, 1.10, ctx.param_c);
    let cobalt_dark = vec3<f32>(0.22, 0.48, 0.96);
    let cyan_white = vec3<f32>(0.90, 0.97, 1.0);
    let arc_ramp = fx_mix_oklab(cobalt_dark, cyan_white, fx_sstep(0.06, 0.84, smooth_lum));
    let vivid_src = clamp(mix(vec3<f32>(smooth_lum), local_rgb, 1.24) * (0.96 + 0.24 * smooth_lum), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_arc = clamp(
        mix(arc_ramp, mix(arc_ramp, vivid_src, 0.66), ctx.color_mix) * (0.86 + 0.24 * bevel)
        + vec3<f32>(0.92, 0.97, 1.0) * (bevel_crest * 0.14 * glow_gain + pulse * 0.52 * glow_gain),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
    let bright_ink = clamp(mix(ctx.rgb * 0.16, vec3<f32>(0.09, 0.20, 0.42), 0.58), vec3<f32>(0.04), vec3<f32>(0.30));
    let arc_ink = mix(pos_arc, bright_ink, hi_bg * 0.92);

    let d_out = max(d_px, 0.0);
    let halo_k = mix(2.6, 1.35, ctx.param_c);
    let halo_str = (0.28 * fx_sstep(0.32, 0.86, smooth_lum) + 0.42 * pulse) * glow_gain;
    let glow_rgb = pos_arc * (halo_str / (1.0 + halo_k * d_out * d_out)) * vis * (1.0 - hi_bg * 0.92);

    // Keep razor-sharp original photo contrast (zero navy black-lift, zero bright-sky dimming!).
    let bg_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(ctx.rgb, cov, arc_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
