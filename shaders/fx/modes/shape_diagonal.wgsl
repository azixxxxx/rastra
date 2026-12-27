// MIT - Rastra v2.3.0 FX Mode 36: `shape_diagonal` (Editorial Hairline Diagonal Overlay)
// Preserves continuous photography via fx_adaptive_exposure + fx_overlay_composite,
// etching crisp coherent +45 deg diagonal hairlines with dual-polarity dark/luminous strokes.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell stencil (1 chroma center + 4 diagonal taps at +-0.35*cell).
    let q = step_uv * 0.35;
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let l0 = fx_luma(src);
    let l_tl = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(-q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_tr = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_bl = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(-q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_br = fx_luma(fx_sample(clamp(center_uv + vec2<f32>(q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_tl + l_tr + l_bl + l_br) * 0.16, 0.0, 1.0);
    let gx = (l_tr + l_br) - (l_tl + l_bl);
    let gy = (l_bl + l_br) - (l_tl + l_tr);
    let edge = clamp(length(vec2<f32>(gx, gy)) * 0.70710678, 0.0, 1.0);

    let cell_exp = fx_adaptive_exposure(src, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.62 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

    // Coherent +45 deg hairline default; flip to -45 deg only on crisp high-coherence edges.
    let grad_cross = gx * gy;
    let strong_flip = edge > 0.14 && abs(grad_cross) > 0.006 && grad_cross < 0.0;
    let orient = select(1.0, -1.0, strong_flip);
    var dir = vec2<f32>(0.70710678, -0.70710678 * orient);

    var drive = base_drive;
    var slide_px = 0.0;
    var width_mul = 1.0;
    var len_mul = 1.0;
    var lum_breath = 1.0;
    var crest_glow = 0.0;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let flow_proj = dot(cid, dir);
        let cross_proj = dot(cid, vec2<f32>(dir.y, -dir.x));
        let seed = fx_hash21(cid + vec2<f32>(19.3, 41.7)) * FX_TAU;

        let wave = sin(phase * 2.8 - flow_proj * 0.36 + seed * 0.25);
        let ripple = cos(phase * 2.0 + cross_proj * 0.26 - flow_proj * 0.14);
        let act = 0.38 + 0.62 * base_drive;

        // Smooth angular shimmer + stroke glide + luminance crest wave.
        let rot = (0.58 * wave + 0.24 * ripple) * ctx.motion * act;
        let ca = cos(rot);
        let sa = sin(rot);
        dir = vec2<f32>(dir.x * ca - dir.y * sa, dir.x * sa + dir.y * ca);

        slide_px = (0.26 * wave + 0.10 * ripple) * cell * ctx.motion;
        drive = clamp(base_drive + (0.28 * wave + 0.14 * ripple) * ctx.motion * act, 0.0, 1.0);
        width_mul = clamp(1.0 + (0.65 * wave + 0.35 * ripple) * ctx.motion, 0.42, 2.0);
        len_mul = clamp(1.0 + 0.34 * wave * ctx.motion, 0.62, 1.38);
        lum_breath = 1.0 + (0.52 * wave + 0.24 * ripple) * ctx.motion;
        crest_glow = fx_sstep(0.18, 0.96, 0.5 + 0.5 * wave) * ctx.motion * (0.45 + 0.55 * act);
    }

    let nrm = vec2<f32>(dir.y, -dir.x);
    let u_along_px = dot(p_px, dir) - slide_px;
    let u_across_px = dot(p_px, nrm);

    let vis = fx_sstep(0.035, 0.22, drive + 0.06 * e_gate);
    let half_len_hi = 0.47 * cell;
    let half_len_px = clamp((0.23 + 0.24 * sqrt(drive)) * (0.78 + 0.44 * ctx.param_c) * cell * len_mul, min(2.2, half_len_hi), half_len_hi);
    let half_w_hi = 2.5 * ctx.px_scale;
    let half_w_px = clamp((0.62 + 0.62 * drive * (0.60 + 0.80 * ctx.param_a)) * ctx.px_scale * width_mul, min(0.50, half_w_hi), half_w_hi);

    // Crisp rounded-cap diagonal hairline SDF in output pixels.
    let dx = max(abs(u_along_px) - half_len_px, 0.0);
    let d_px = length(vec2<f32>(dx, u_across_px)) - half_w_px;
    let cov = (1.0 - fx_sstep(-0.6, 0.6, d_px)) * vis;

    // Dual-polarity editorial hatching: luminous on dark/mid, delicate dark strokes on bright clouds.
    let sat_src = max(vec3<f32>(l_exp) + (cell_exp - vec3<f32>(l_exp)) * (1.18 + 0.22 * ctx.param_b), vec3<f32>(0.0));
    let pos_photo = clamp(sat_src * (1.14 + 0.22 * ctx.param_b) * lum_breath, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_mono = clamp(ctx.tint * (0.44 + 0.78 * sqrt(drive)) * lum_breath, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_ink = mix(pos_mono, pos_photo, ctx.color_mix);

    let hi_bg = fx_sstep(0.55, 0.82, fx_luma(src_exp)) * (1.0 - e_gate * 0.35);
    let ink = mix(pos_ink, src_exp * 0.16, hi_bg * 0.90);

    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.34 * cell, 0.48 * cell, length(p_px));
    let halo = pos_ink
        * ((0.26 * fx_sstep(0.48, 0.88, drive) + 0.52 * crest_glow) / (1.0 + 1.1 * d_out * d_out))
        * (0.65 + 0.65 * ctx.param_b)
        * bound_fade
        * (1.0 - hi_bg * 0.85);

    let composed = fx_overlay_composite(src_exp, cov, ink, halo, 0.91);
    return fx_soft_shoulder(composed);
}
