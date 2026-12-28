// MIT - Rastra v2.4.0 FX Mode 36: `shape_diagonal` (Razor-Sharp Editorial Diagonal Hatch Overlay)
// Preserves continuous photography with 1-pixel SDF AA, tangent-coherent +/-45 deg hairlines,
// clean dark-void floor, and unified zero-dead-zone dual-polarity across bright skies.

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

    let raw_cell_peak = max(src.r, max(src.g, src.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let cell_exp = mix(src, fx_adaptive_exposure(src, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

    // Coherent +45 deg hairline default; flip to -45 deg on crisp high-coherence edges.
    let grad_cross = gx * gy;
    let strong_flip = edge > 0.12 && abs(grad_cross) > 0.005 && grad_cross < 0.0;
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

    let vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.16 * e_gate);
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));

    let half_len_hi = 0.46 * cell;
    let half_len_px = clamp((0.23 + 0.23 * sqrt(drive)) * (0.78 + 0.44 * ctx.param_c) * cell * len_mul, min(2.2, half_len_hi), half_len_hi);
    let half_w_hi = 2.0 * ctx.px_scale;
    let raw_w_px = (0.56 + 0.52 * drive * (0.60 + 0.80 * ctx.param_a)) * ctx.px_scale * width_mul;
    let half_w_px = clamp(mix(raw_w_px, 0.72 * ctx.px_scale * width_mul, is_bright_bg), min(0.46, half_w_hi), half_w_hi);

    // Razor-sharp rounded-cap diagonal hairline SDF in output pixels (1-pixel AA).
    let dx = max(abs(u_along_px) - half_len_px, 0.0);
    let d_px = length(vec2<f32>(dx, u_across_px)) - half_w_px;
    let cov = (1.0 - fx_sstep(-0.45, 0.45, d_px)) * vis;

    // Unified dual-polarity editorial hatching: luminous on dark/mid, crisp deep-slate strokes on bright skies.
    let sat_src = max(vec3<f32>(l_exp) + (cell_exp - vec3<f32>(l_exp)) * (1.22 + 0.22 * ctx.param_b), vec3<f32>(0.0));
    let pos_photo = clamp(mix(sat_src * (1.16 + 0.24 * ctx.param_b) * lum_breath, vec3<f32>(1.0, 0.99, 0.96), fx_sstep(0.66, 0.94, drive) * 0.34), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_mono = clamp(ctx.tint * (0.46 + 0.76 * sqrt(drive)) * lum_breath, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_ink = mix(pos_mono, pos_photo, ctx.color_mix);
    let neg_ink = clamp(mix(cell_exp * 0.22, vec3<f32>(0.06, 0.09, 0.15), 0.50), vec3<f32>(0.03), vec3<f32>(0.28));

    let base_photo = clamp(src_exp * mix(0.92, 0.97, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), cov * 0.92), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = cov * mix(0.54, 0.40, fx_sstep(0.76, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    var col = mix(pos_comp, neg_comp, is_bright_bg);

    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, length(p_px));
    let halo = pos_ink
        * ((0.22 * fx_sstep(0.50, 0.88, drive) + 0.44 * crest_glow) / (1.0 + 2.6 * d_out * d_out))
        * (0.65 + 0.65 * ctx.param_b)
        * bound_fade
        * (1.0 - is_bright_bg)
        * (1.0 - cov * 0.85);
    col = col + (vec3<f32>(1.0) - col) * clamp(halo, vec3<f32>(0.0), vec3<f32>(0.45));

    return fx_soft_shoulder(col);
}
