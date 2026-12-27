// MIT - Rastra v2.3.0 FX Mode 39: `shape_mixed` (Discrete Bauhaus Multi-Primitive Overlay)
// Preserves continuous photography via fx_adaptive_exposure + fx_overlay_composite,
// selecting one crisp discrete output-pixel SDF glyph per cell (+, /, \, open diamond, bar, dot)
// with zero mushy SDF morphing and dual-polarity dark/luminous strokes.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(6.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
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
    let chash = fx_hash21(cid + vec2<f32>(19.3, 47.1));

    var drive = base_drive;
    var p_px = p_raw_px;
    var twinkle = 1.0;
    var edge_boost = 0.0;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave = sin((cid.x * 0.15 + cid.y * 0.11) - phase * 2.0 + chash * 1.7);
        let pulse = sin(phase * 2.9 + chash * FX_TAU);
        let m = ctx.motion * (0.45 + 0.55 * clamp(base_drive + e_gate * 0.5, 0.0, 1.0));

        drive = clamp(base_drive + wave * 0.22 * m, 0.0, 1.0);
        edge_boost = (0.5 + 0.5 * wave) * 0.16 * m;
        twinkle = 1.0 + (0.28 * pulse + 0.22 * wave) * m;

        let ang = (wave * 0.30 + pulse * 0.15) * m;
        let ca = cos(ang);
        let sa = sin(ang);
        p_px = vec2<f32>(p_raw_px.x * ca - p_raw_px.y * sa, p_raw_px.x * sa + p_raw_px.y * ca);
    }

    let vis = fx_sstep(0.035, 0.22, drive + 0.06 * e_gate);
    let size_mul = 0.78 + 0.44 * ctx.param_a;
    let rad_hi = 0.44 * cell;
    let rad_px = clamp((0.15 + 0.28 * sqrt(drive)) * size_mul * cell, min(1.8, rad_hi), rad_hi);
    let stroke_hi = 1.65 * ctx.px_scale;
    let stroke_px = clamp((0.68 + 0.32 * ctx.param_a) * ctx.px_scale, min(0.55, stroke_hi), stroke_hi);

    // Discrete per-cell primitive selection (no mushy SDF morphing).
    let edge_thr = mix(0.58, 0.28, ctx.param_c);
    var d_px = 100.0;
    var is_solid = 0.0;
    if (e_gate + edge_boost > edge_thr) {
        // Tangent-aligned hairline `/` or `\` slash.
        let flip = select(1.0, -1.0, gx * gy < 0.0);
        let a = vec2<f32>(-rad_px * 0.74, -rad_px * 0.74 * flip);
        let b = vec2<f32>(rad_px * 0.74, rad_px * 0.74 * flip);
        d_px = fx_seg_dist(p_px, a, b) - stroke_px;
    } else if (drive < 0.34) {
        if (chash < 0.52) {
            // Tiny crisp dot.
            let dot_hi = 0.20 * cell;
            d_px = length(p_px) - clamp(rad_px * 0.42, min(1.1, dot_hi), dot_hi);
            is_solid = 0.5;
        } else {
            // Thin horizontal or vertical bar.
            let ap = abs(p_px);
            let dh = max(ap.x - rad_px * 0.82, ap.y - stroke_px);
            let dv = max(ap.x - stroke_px, ap.y - rad_px * 0.82);
            d_px = select(dh, dv, chash > 0.76);
        }
    } else if (drive < 0.64) {
        if (chash < 0.52) {
            // Hairline `+` registration cross.
            let ap = abs(p_px);
            let dh = max(ap.x - rad_px * 0.90, ap.y - stroke_px);
            let dv = max(ap.x - stroke_px, ap.y - rad_px * 0.90);
            d_px = min(dh, dv);
        } else {
            // Hollow open diamond outline.
            let d_diam = (abs(p_px.x) + abs(p_px.y) - rad_px * 0.96) * 0.70710678;
            d_px = abs(d_diam) - stroke_px;
        }
    } else if (drive < 0.80) {
        // Crisp open highlight ring.
        d_px = abs(length(p_px) - rad_px * 0.84) - stroke_px;
    } else {
        // Crisp filled highlight diamond.
        d_px = (abs(p_px.x) + abs(p_px.y) - rad_px * 0.94) * 0.70710678;
        is_solid = 1.0;
    }

    let cov = (1.0 - fx_sstep(-0.6, 0.6, d_px)) * vis;

    // Dual-polarity Bauhaus glyphs: bright luminous marks on dark, dark graphic marks on bright skies.
    let cinfo = fx_color_info(cell_exp);
    let vivid_src = clamp(mix(vec3<f32>(l_exp), cell_exp, 1.18 + 0.18 * cinfo.sat_hsv), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_base = mix(
        ctx.tint * (0.44 + 0.76 * drive),
        vivid_src * (1.08 + 0.24 * ctx.param_b),
        ctx.color_mix
    );
    let pos_ink = clamp(pos_base * twinkle, vec3<f32>(0.0), vec3<f32>(1.0));

    let hi_bg = fx_sstep(0.55, 0.82, fx_luma(src_exp));
    let neg_w = hi_bg * (1.0 - is_solid * 0.75);
    let glyph_ink = mix(pos_ink, src_exp * 0.14, neg_w * 0.90);

    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.34 * cell, 0.48 * cell, length(p_raw_px));
    let halo = pos_ink
        * (0.32 * fx_sstep(0.48, 0.86, drive) / (1.0 + 1.8 * d_out * d_out))
        * (0.60 + 0.65 * ctx.param_b)
        * bound_fade
        * (1.0 - neg_w * 0.85);

    let bg_keep = mix(0.84, 0.95, ctx.param_c);
    let composed = fx_overlay_composite(src_exp, cov, glyph_ink, halo, bg_keep);
    return fx_soft_shoulder(composed);
}
