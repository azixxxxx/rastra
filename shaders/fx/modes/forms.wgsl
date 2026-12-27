// MIT - Rastra v2.3.0 FX Mode 56: `forms`
// Bauhaus / Swiss modernist geometric tile decomposition with image-aware SDF primitives,
// perceptual Oklab figure-ground harmony, architectural tile seams, and saliency-weighted motion.

fn forms_rot2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let ca = cos(a);
    let sa = sin(a);
    return vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
}

fn forms_sdf_primitive(q: vec2<f32>, kind: i32, fill_w: f32, sub_h: f32) -> vec2<f32> {
    // Returns vec2(primary_sdf, accent_sdf) in normalized tile coordinates [-0.5, 0.5].
    var d_main = 1.0;
    var d_acc = 1.0;

    if (kind == 0) {
        // Quarter-circle arc / Bauhaus corner fan anchored at (-0.5, -0.5)
        let r_corner = length(q - vec2<f32>(-0.5, -0.5));
        if (sub_h > 0.44) {
            let arc_r = clamp(0.65 + 0.10 * fill_w, 0.55, 0.78);
            let arc_half_t = clamp(0.14 + 0.11 * fill_w, 0.10, 0.27);
            d_main = abs(r_corner - arc_r) - arc_half_t;
            if (sub_h > 0.74) {
                d_acc = r_corner - clamp(0.28 + 0.10 * fill_w, 0.22, 0.40);
            }
        } else {
            let wedge_r = clamp(0.74 + 0.19 * fill_w, 0.64, 0.94);
            d_main = r_corner - wedge_r;
        }
    } else if (kind == 1) {
        // Full disc
        let r_disc = clamp(0.25 + 0.20 * fill_w, 0.18, 0.45);
        d_main = length(q) - r_disc;
    } else if (kind == 2) {
        // Diagonal half-square split along 45-degree axis
        let shift = (fill_w - 0.5) * 0.20;
        d_main = (q.x + q.y) * 0.70710678 - shift;
    } else if (kind == 3) {
        // Nested concentric ring + inner target core
        let ring_r = clamp(0.30 + 0.09 * fill_w, 0.24, 0.40);
        let ring_t = clamp(0.055 + 0.045 * fill_w, 0.045, 0.105);
        d_main = abs(length(q) - ring_r) - ring_t;
        d_acc = length(q) - clamp(0.12 + 0.07 * fill_w, 0.09, 0.19);
    } else {
        // Rounded pill / stadium capsule
        let half_len = clamp(0.16 + 0.13 * fill_w, 0.12, 0.29);
        let rad = clamp(0.12 + 0.09 * fill_w, 0.09, 0.21);
        let clamped_x = max(abs(q.x) - half_len, 0.0);
        d_main = length(vec2<f32>(clamped_x, q.y)) - rad;
    }

    return vec2<f32>(d_main, d_acc);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Modular square grid scaled by resolution, ctx.scale, and ctx.density.
    let raw_cell = ctx.res.x * ctx.scale / max(ctx.density * 0.45, 8.0);
    let cell = clamp(raw_cell, 12.0 * ctx.px_scale, 96.0 * ctx.px_scale);
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // Image-aware neighborhood analysis at the tile center.
    let nb = fx_neighborhood(center_uv, ctx.res);
    let src_center = fx_sample_rgb(center_uv, ctx.chroma);
    let cell_rgb = mix(src_center, nb.mean_rgb, 0.35);
    let cell_luma = clamp(fx_luma(cell_rgb), 0.0, 1.0);

    // Deterministic per-cell hashes (sin-free).
    let h0 = fx_hash21(cid + vec2<f32>(3.17, 11.41));
    let h1 = fx_hash21(cid + vec2<f32>(27.83, 5.19));
    let h2 = fx_hash21(cid + vec2<f32>(19.07, 43.29));

    // Quantized gradient angle (4 cardinal/orthogonal orientations).
    let tang_ang = fx_atan2_safe(nb.tangent.y, nb.tangent.x);
    let edge_weight = fx_sstep(0.03, 0.14, nb.edge);
    let raw_q = floor(fract(tang_ang / FX_TAU + 1.0) * 4.0);
    let hash_q = floor(h1 * 4.0);
    let orient_idx = select(hash_q, raw_q, edge_weight > 0.45);
    let base_angle = orient_idx * (FX_PI * 0.5);

    // Primitive selection driven by luminance, gradient coherence, and deterministic cell hash.
    var kind: i32 = 0;
    if (nb.saliency > 0.36 || cell_luma > 0.72) {
        kind = select(1, 3, h0 > 0.46);
    } else if (edge_weight > 0.52) {
        if (h0 < 0.42) {
            kind = 2;
        } else if (h0 < 0.76) {
            kind = 4;
        } else {
            kind = 0;
        }
    } else if (cell_luma < 0.24) {
        if (h0 < 0.44) {
            kind = 0;
        } else if (h0 < 0.74) {
            kind = 2;
        } else {
            kind = 1;
        }
    } else {
        let sel = fract(h0 + cell_luma * 0.37);
        if (sel < 0.26) {
            kind = 0;
        } else if (sel < 0.46) {
            kind = 1;
        } else if (sel < 0.66) {
            kind = 2;
        } else if (sel < 0.84) {
            kind = 3;
        } else {
            kind = 4;
        }
    }

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    var anim_rot = 0.0;
    var anim_scale = 1.0;
    var anim_slide = vec2<f32>(0.0, 0.0);
    var anim_tone = 0.0;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_pos = cid.x * 0.24 + cid.y * 0.17 + h2 * FX_TAU;
        let sal_w = 0.42 + 0.58 * clamp(nb.saliency + edge_weight * 0.65, 0.0, 1.0);
        let w1 = sin(phase * 1.35 + wave_pos);
        let w2 = cos(phase * 0.95 - cid.x * 0.16 + cid.y * 0.23 + h0 * FX_TAU);

        // Smooth breathing scale, travelling rotation wave, and gentle tile slide.
        anim_scale = 1.0 + w1 * (0.16 * ctx.motion * sal_w);
        anim_rot = w2 * (0.58 * ctx.motion * sal_w);
        anim_slide = vec2<f32>(w1, w2) * (0.085 * ctx.motion * sal_w);
        anim_tone = w1 * (0.12 * ctx.motion * sal_w);
    }

    // Transform local tile coordinates for SDF evaluation.
    let fill_w = clamp(0.28 + 0.58 * cell_luma + (ctx.param_a - 0.5) * 0.48 + anim_tone * 0.35, 0.08, 0.98);
    let q_shifted = (p - anim_slide) / max(anim_scale, 0.65);
    let q = forms_rot2(q_shifted, base_angle + anim_rot);

    // Clip primitives cleanly to tile interior with slight architectural margin.
    let inset = clamp(0.015 + 0.028 * ctx.param_c, 0.012, 0.055);
    let d_tile = max(abs(p.x), abs(p.y)) - (0.5 - inset);
    let sdf_pair = forms_sdf_primitive(q, kind, fill_w, h2);
    let d_main = max(sdf_pair.x, d_tile);
    let d_acc = max(sdf_pair.y, d_tile);

    // Anti-aliased coverage masks.
    let aa = clamp(1.15 / max(cell, 8.0), 0.008, 0.075);
    let cov_main = 1.0 - fx_sstep(-aa, aa, d_main);
    let cov_acc = 1.0 - fx_sstep(-aa, aa, d_acc);

    // Perceptual Oklab figure-ground palette so dark images stay gallery-grade without turning black.
    let lab = fx_srgb_to_oklab(cell_rgb);
    let is_dark = 1.0 - fx_sstep(0.26, 0.60, lab.x);
    let chroma_boost = 1.12 + 0.36 * ctx.param_b;
    let ab = lab.yz * chroma_boost;

    // Split-complementary hue rotation (~145 deg) for harmonious Bauhaus cell ground.
    let comp_ab = vec2<f32>(ab.x * -0.82 - ab.y * 0.57, ab.x * 0.57 - ab.y * 0.82) * 0.44;
    let fg_l = clamp(mix(lab.x * 0.84 + 0.14, lab.x * 0.72 + 0.30, is_dark) + anim_tone * 0.18, 0.22, 0.96);
    let bg_l = clamp(mix(lab.x * 0.62 + 0.06, lab.x * 0.48 + 0.11, is_dark) - anim_tone * 0.08, 0.10, 0.76);

    let fg_photo = fx_oklab_to_srgb(vec3<f32>(fg_l, ab.x, ab.y));
    let bg_comp = fx_oklab_to_srgb(vec3<f32>(bg_l, comp_ab.x, comp_ab.y));

    // Warm Swiss paper / architectural charcoal anchors blended via Oklab.
    let paper_warm = vec3<f32>(0.92, 0.89, 0.83);
    let slate_deep = vec3<f32>(0.11, 0.12, 0.15);
    let paper_anchor = fx_mix_oklab(slate_deep, paper_warm, fx_sstep(0.35, 0.78, cell_luma));
    let bg_harmony = fx_mix_oklab(bg_comp, paper_anchor, 0.28 + 0.18 * (1.0 - ctx.param_b));

    // Duotone / tint fallback when ctx.color_mix < 1.0.
    let tint_fg = fx_mix_oklab(ctx.tint * (0.48 + 0.52 * fg_l), paper_warm, 0.16 * fg_l);
    let tint_bg = fx_mix_oklab(slate_deep, ctx.tint * 0.38, 0.25 + 0.35 * cell_luma);
    let fg_col = fx_mix_oklab(tint_fg, fg_photo, ctx.color_mix);
    let bg_col = fx_mix_oklab(tint_bg, bg_harmony, ctx.color_mix);

    // Harmonious secondary accent for nested ring cores and Bauhaus satellite dots.
    let acc_ab = vec2<f32>(ab.x * 0.50 - ab.y * 0.866, ab.x * 0.866 + ab.y * 0.50) * 0.90;
    let acc_l = clamp(mix(0.84, 0.26, fx_sstep(0.55, 0.85, fg_l)), 0.22, 0.94);
    let acc_photo = fx_oklab_to_srgb(vec3<f32>(acc_l, acc_ab.x, acc_ab.y));
    let acc_col = fx_mix_oklab(paper_warm, acc_photo, 0.45 + 0.40 * ctx.color_mix);

    // Subtle per-tile silkscreen print tonal micro-variation.
    let print_var = (h1 - 0.5) * 0.045;
    var col = clamp(bg_col + vec3<f32>(print_var), vec3<f32>(0.0), vec3<f32>(1.0));
    col = fx_mix_oklab(col, fg_col, cov_main);
    col = fx_mix_oklab(col, acc_col, cov_acc * 0.92);

    // Thin architectural tile seams framing the modular Swiss grid.
    let border_dist = min(0.5 - abs(p.x), 0.5 - abs(p.y));
    let seam_w = clamp(0.014 + 0.020 * ctx.param_c, 0.010, 0.040);
    let seam_cov = 1.0 - fx_sstep(seam_w - aa, seam_w + aa, border_dist);
    let seam_target = select(vec3<f32>(0.06, 0.065, 0.08), vec3<f32>(0.24, 0.25, 0.28), is_dark > 0.5);
    let seam_col = fx_mix_oklab(col, seam_target, 0.58);
    col = mix(col, seam_col, seam_cov * (0.65 + 0.35 * ctx.param_c));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
