// MIT - Rastra v2.3.0 FX Mode 39: `shape_mixed` (MIXED — Smart Bauhaus Multi-Primitive Grid)
// Selects crisp AA Bauhaus SDF glyphs per cell from local luminance + Scharr edge strength:
// fine dots (shadows), tangent-aligned diagonals (strong edges), crosses (midtones),
// faceted diamonds (upper midtones), and luminous rings/circles (highlights).

fn shape_mixed_dot(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

fn shape_mixed_diag(p: vec2<f32>, half_len: f32, thick: f32, flip: f32) -> f32 {
    let a = vec2<f32>(-half_len, -half_len * flip);
    let b = vec2<f32>(half_len, half_len * flip);
    return fx_seg_dist(p, a, b) - thick;
}

fn shape_mixed_cross(p: vec2<f32>, arm: f32, thick: f32) -> f32 {
    let ap = abs(p);
    let dh = max(ap.x - arm, ap.y - thick);
    let dv = max(ap.x - thick, ap.y - arm);
    return min(dh, dv);
}

fn shape_mixed_diamond(p: vec2<f32>, r: f32) -> f32 {
    let ap = abs(p);
    return (ap.x + ap.y) * 0.70710678 - r;
}

fn shape_mixed_ring_circle(p: vec2<f32>, r: f32, fill_t: f32) -> f32 {
    let dist = length(p);
    let d_circle = dist - r;
    let d_ring = abs(dist - r * 0.80) - max(r * 0.20, 0.045);
    let d_core = dist - r * 0.34;
    let d_ringed = min(d_ring, d_core);
    return mix(d_ringed, d_circle, fill_t);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res;

    let nb = fx_neighborhood(center_uv, ctx.res);
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let base_lum = clamp(fx_luma(src), 0.0, 1.0);
    let edge_str = clamp(nb.edge * (2.6 + 1.5 * ctx.param_b), 0.0, 1.0);
    let sal = clamp(nb.saliency * 0.65 + edge_str * 0.40 + base_lum * 0.25, 0.0, 1.0);

    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    var lum = base_lum;
    var p = p_raw;
    var edge_wave = 0.0;
    var twinkle = 1.0;
    if (ctx.motion > 0.0001) {
        let chash = fx_hash21(cid + vec2<f32>(19.3, 47.1));
        let wave_arg = (cid.x * 0.15 + cid.y * 0.11) - phase * 1.95;
        let wave = sin(wave_arg + chash * 1.7);
        let pulse = sin(phase * 2.85 + chash * FX_TAU);
        let m = ctx.motion * (0.45 + 0.55 * sal);

        lum = clamp(base_lum + wave * 0.18 * m, 0.0, 1.0);
        edge_wave = (0.5 + 0.5 * wave) * 0.14 * m;
        twinkle = 1.0 + (0.24 * pulse + 0.20 * wave) * m;

        let ang = (wave * 0.28 + pulse * 0.14) * m;
        let ca = cos(ang);
        let sa = sin(ang);
        p = vec2<f32>(p_raw.x * ca - p_raw.y * sa, p_raw.x * sa + p_raw.y * ca);
    }

    let aa = clamp(1.15 / max(cell, 4.0), 0.012, 0.09);
    let size_mul = 0.76 + 0.48 * ctx.param_a;
    let sz = clamp((0.12 + 0.36 * sqrt(max(lum, 0.01))) * size_mul, 0.07, 0.46);

    // Individual Bauhaus primitive SDFs
    let d_dot = shape_mixed_dot(p, clamp(sz * 0.52, 0.06, 0.22));
    let flip = select(-1.0, 1.0, nb.tangent.x * nb.tangent.y >= 0.0);
    let d_diag = shape_mixed_diag(p, clamp(sz * 0.92, 0.22, 0.40), clamp(sz * 0.26, 0.045, 0.125), flip);
    let d_cross = shape_mixed_cross(p, clamp(sz * 0.96, 0.18, 0.43), clamp(sz * 0.30, 0.055, 0.14));
    let d_diamond = shape_mixed_diamond(p, clamp(sz * 0.94, 0.20, 0.43));
    let hi_fill = fx_sstep(0.76, 0.92, lum);
    let d_hi = shape_mixed_ring_circle(p, clamp(sz * 0.98, 0.24, 0.44), hi_fill);

    // Luminance-banded primitive selection with narrow smooth morph transitions
    let t_cross = fx_sstep(0.22, 0.28, lum);
    let t_diam = fx_sstep(0.47, 0.53, lum);
    let t_hi = fx_sstep(0.71, 0.77, lum);
    var d_tone = mix(d_dot, d_cross, t_cross);
    d_tone = mix(d_tone, d_diamond, t_diam);
    d_tone = mix(d_tone, d_hi, t_hi);

    // Override with tangent-aligned diagonal stroke along strong edges
    let edge_thr = mix(0.46, 0.24, ctx.param_c);
    let edge_w = fx_sstep(edge_thr - 0.06, edge_thr + 0.06, edge_str + edge_wave) * fx_sstep(0.04, 0.14, base_lum + edge_str * 0.25);
    let d = mix(d_tone, d_diag, edge_w);

    let cov = 1.0 - fx_sstep(-aa, aa, d);
    let core = 1.0 - fx_sstep(-aa * 1.5, aa * 1.5, d + sz * 0.34);

    // Vivid cell color preservation with subtle faceted / luminous glyph depth
    let cinfo = fx_color_info(src);
    let vivid_src = clamp(mix(vec3<f32>(base_lum), src, 1.14 + 0.20 * cinfo.sat_hsv), vec3<f32>(0.0), vec3<f32>(1.0));
    let fg_base = mix(
        ctx.tint * (0.44 + 0.76 * lum),
        vivid_src * (1.04 + 0.24 * ctx.param_b),
        ctx.color_mix
    );
    let facet_boost = 1.0 + (0.14 * core * (t_diam + edge_w * 0.6)) + (0.18 * t_hi * core);
    let fg = fx_soft_shoulder(fg_base * facet_boost * twinkle);

    // Subtle dark architectural backing that respects cell hue
    let bg = mix(vec3<f32>(0.022, 0.026, 0.035), src * 0.16, ctx.color_mix * 0.50);
    return clamp(mix(bg, fg, cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
