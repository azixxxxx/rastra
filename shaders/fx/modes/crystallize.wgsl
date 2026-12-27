// MIT - Rastra v2.3.0 FX Mode 76: `crystallize`
// Faceted crystalline Voronoi gemstone mosaic with bevel shading, prismatic internal refraction,
// luminous ridge catchlights, and smooth harmonic seed orbit + studio glint sweep motion.

fn fx_crystal_seed_offset(cell_id: vec2<f32>, motion: f32, t: f32) -> vec2<f32> {
    let h = fx_hash22(cell_id);
    var o = vec2<f32>(0.10, 0.10) + h * 0.80;
    if (motion > 0.0001) {
        let ph_x = h.x * FX_TAU + t * (1.15 + 0.55 * h.y);
        let ph_y = h.y * FX_TAU + t * (1.05 + 0.55 * h.x);
        let drift = vec2<f32>(sin(ph_x), cos(ph_y)) * (0.20 * motion);
        o = clamp(o + drift, vec2<f32>(0.04, 0.04), vec2<f32>(0.96, 0.96));
    }
    return o;
}

fn fx_crystal_prism_tint(angle: f32) -> vec3<f32> {
    return vec3<f32>(
        0.5 + 0.5 * cos(angle),
        0.5 + 0.5 * cos(angle + 2.0943951),
        0.5 + 0.5 * cos(angle + 4.1887902)
    );
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / res;

    // Derive physical-resolution-aware crystal cell size from scale & density.
    let base_cell = res.x * ctx.scale / max(ctx.density, 12.0);
    let max_cell = min(res.x, res.y) * 0.22;
    let cell_px = clamp(base_cell * 1.95, 10.0 * ctx.px_scale, max(12.0 * ctx.px_scale, max_cell));

    let p = (ctx.uv * res) / cell_px;
    let n = floor(p);
    let f = p - n;

    // Pass 1: 3x3 Worley/Voronoi nearest cell (F1) and second-nearest (F2).
    var f1_d2 = 16.0;
    var f2_d2 = 16.0;
    var best_g = vec2<f32>(0.0, 0.0);
    var best_r = vec2<f32>(0.0, 0.0);
    var best_o = vec2<f32>(0.5, 0.5);

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let cid = n + g;
            let o = fx_crystal_seed_offset(cid, ctx.motion, ctx.time);
            let r = g + o - f;
            let d2 = dot(r, r);
            if (d2 < f1_d2) {
                f2_d2 = f1_d2;
                f1_d2 = d2;
                best_g = g;
                best_r = r;
                best_o = o;
            } else if (d2 < f2_d2) {
                f2_d2 = d2;
            }
        }
    }

    // Pass 2: Exact perpendicular bisector distance to nearest facet boundary & edge normal.
    var edge_dist = 8.0;
    var edge_dir = vec2<f32>(0.0, -1.0);
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let dg = g - best_g;
            if (dot(dg, dg) > 0.001) {
                let cid = n + g;
                let o = fx_crystal_seed_offset(cid, ctx.motion, ctx.time);
                let r = g + o - f;
                let mid = (best_r + r) * 0.5;
                let dir = fx_norm_safe(r - best_r, vec2<f32>(1.0, 0.0));
                let ed = dot(mid, dir);
                if (ed < edge_dist) {
                    edge_dist = ed;
                    edge_dir = dir;
                }
            }
        }
    }

    let f1 = sqrt(max(f1_d2, 0.0));
    let f2 = sqrt(max(f2_d2, 0.0));
    let f2_minus_f1 = max(f2 - f1, 0.0);
    let boundary_d = min(edge_dist, f2_minus_f1 * 0.85);

    let best_id = n + best_g;
    let facet_rand = fx_hash22(best_id + vec2<f32>(17.3, 41.7));
    let facet_hash = fx_hash21(best_id + vec2<f32>(53.1, 11.9));

    // Facet seed center UV and subtle internal prismatic refraction sampling.
    let seed_uv = clamp((best_id + best_o) * cell_px * inv_res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let facet_tilt = (facet_rand - vec2<f32>(0.5, 0.5)) * 2.0;
    let refr_strength = (0.35 + 0.65 * ctx.param_b) * cell_px * inv_res;
    let refr_dir = fx_norm_safe(facet_tilt + edge_dir * 0.45, vec2<f32>(0.7071, 0.7071));

    let sample_uv = clamp(mix(seed_uv, ctx.uv, 0.14), vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let core_rgb = fx_sample_rgb(seed_uv, ctx.chroma);
    let refr_r = fx_sample(sample_uv + refr_dir * refr_strength * 0.28).r;
    let refr_g = fx_sample(sample_uv).g;
    let refr_b = fx_sample(sample_uv - refr_dir * refr_strength * 0.28).b;
    let refr_rgb = vec3<f32>(refr_r, refr_g, refr_b);
    let base_src = mix(core_rgb, refr_rgb, 0.28);

    let base_luma = fx_luma(base_src);
    let mono_col = ctx.tint * (0.18 + 0.85 * base_luma);
    var col = mix(mono_col, base_src, ctx.color_mix);

    // 3D crystal facet normal: flat tilted table + chamfered bevel near Voronoi edges.
    let bevel_w = 0.14 + 0.10 * ctx.param_a;
    let bevel_mask = 1.0 - fx_sstep(0.015, bevel_w, boundary_d);
    let table_n = facet_tilt * (0.42 + 0.24 * ctx.param_a);
    let bevel_n = edge_dir * (0.95 + 0.35 * ctx.param_a);
    let n_xy = mix(table_n, bevel_n, bevel_mask * 0.82);
    let n3 = normalize(vec3<f32>(n_xy.x, n_xy.y, 1.0));

    // Studio key & cool sapphire counter-light; smooth sweeping glint when motion > 0.
    var l1_xy = vec2<f32>(-0.56, -0.62);
    var l2_xy = vec2<f32>(0.68, 0.48);
    var sweep_glint = 0.0;
    if (ctx.motion > 0.0001) {
        let ang = ctx.time * 0.85 * ctx.motion;
        let ca = cos(ang);
        let sa = sin(ang);
        l1_xy = vec2<f32>(l1_xy.x * ca - l1_xy.y * sa, l1_xy.x * sa + l1_xy.y * ca);
        l2_xy = vec2<f32>(l2_xy.x * ca + l2_xy.y * sa, -l2_xy.x * sa + l2_xy.y * ca);

        let sweep_coord = dot(ctx.uv, vec2<f32>(2.4, 1.5)) * FX_PI - ctx.time * 1.55 + facet_hash * 1.35;
        let band = 0.5 + 0.5 * sin(sweep_coord);
        sweep_glint = fx_pow_safe(band, 6.0) * ctx.motion;
    }

    let l1 = normalize(vec3<f32>(l1_xy.x, l1_xy.y, 0.88));
    let l2 = normalize(vec3<f32>(l2_xy.x, l2_xy.y, 0.62));
    let view_v = vec3<f32>(0.0, 0.0, 1.0);
    let h1 = normalize(l1 + view_v);
    let h2 = normalize(l2 + view_v);

    let ndl1 = max(dot(n3, l1), 0.0);
    let ndl2 = max(dot(n3, l2), 0.0);
    let spec1 = fx_pow_safe(max(dot(n3, h1), 0.0), 22.0);
    let spec2 = fx_pow_safe(max(dot(n3, h2), 0.0), 14.0);

    // Subtle per-facet plane brightness & internal depth gradient.
    let plane_shade = 0.72 + 0.42 * ndl1 + 0.12 * ndl2 + (facet_hash - 0.5) * 0.22;
    let center_glow = 1.0 - fx_sstep(0.0, 0.72, f1);
    col = col * (plane_shade * (0.92 + 0.14 * center_glow));

    // Delicate prismatic dispersion tint per facet & bevel.
    let prism_angle = facet_hash * FX_TAU + dot(n_xy, l1_xy) * 2.4;
    let prism_col = fx_crystal_prism_tint(prism_angle);
    let prism_amt = (0.06 + 0.11 * ctx.param_b) * (0.30 + 0.70 * bevel_mask);
    col = mix(col, col * (vec3<f32>(0.88) + prism_col * 0.32) + prism_col * 0.03, prism_amt);

    // Rich obsidian / sapphire crystal glass reflection so dark areas gleam with depth rather than flat black.
    let dark_lift = 1.0 - fx_sstep(0.02, 0.32, base_luma);
    let sapphire_glass = mix(vec3<f32>(0.04, 0.08, 0.18), vec3<f32>(0.14, 0.26, 0.46), ndl1 * 0.65 + ndl2 * 0.35);
    let fresnel_tilt = clamp(1.0 - n3.z, 0.0, 1.0);
    col = col + sapphire_glass * (dark_lift * (0.08 + 0.34 * bevel_mask + 0.32 * fresnel_tilt));

    // Specular facet catchlights (broad studio key + animated sweep glints).
    let spec_tint = mix(vec3<f32>(0.88, 0.95, 1.0), prism_col, 0.25 + 0.25 * ctx.param_b);
    let facet_spec = (spec1 * (0.28 + 0.42 * bevel_mask) + spec2 * 0.14) * (0.72 + 0.55 * ctx.param_c);
    let glint_boost = sweep_glint * (0.14 + 0.42 * spec1 + 0.32 * bevel_mask);
    col = col + spec_tint * (facet_spec + glint_boost);

    // Directional razor-sharp luminous ridge catchlights along F2 - F1 / perpendicular bisector boundaries.
    let px_edge = clamp(1.25 / max(cell_px, 8.0), 0.012, 0.052);
    let seam_dark = 1.0 - fx_sstep(0.0, px_edge * 0.9, boundary_d);
    let ridge_line = (1.0 - fx_sstep(px_edge * 0.25, px_edge * 1.9 + 0.018 * ctx.param_c, boundary_d)) * (1.0 - seam_dark * 0.55);
    let key_edge = max(dot(edge_dir, -l1_xy), 0.0);
    let rim_edge = max(dot(edge_dir, -l2_xy), 0.0);
    let ridge_dir_light = clamp(0.14 + 0.86 * key_edge + 0.36 * rim_edge, 0.0, 1.2);
    let ridge_color = mix(
        mix(vec3<f32>(0.72, 0.88, 1.0), col + vec3<f32>(0.36, 0.40, 0.48), 0.45),
        prism_col * 0.60 + vec3<f32>(0.50, 0.54, 0.62),
        0.28 * ctx.param_b
    );

    col = col * (1.0 - seam_dark * 0.42);
    col = col + ridge_color * (ridge_line * ridge_dir_light * (0.34 + 0.38 * ctx.param_c + 0.38 * sweep_glint));

    return fx_soft_shoulder(col);
}
