// MIT - Rastra v2.3.0 FX Mode 59: `low_poly` (Sharp Jittered Origami Triangle Mesh)
// Edge-aligned quad-split triangulation (5 taps total: 4 corners + 1 sharp centroid),
// dramatic planar origami facet lighting, crisp subtle wireframe creases, and smooth drift.

fn lp_vertex(gid: vec2<f32>, jitter: f32, motion: f32, phase: f32) -> vec2<f32> {
    let h = fx_hash22(gid + vec2<f32>(19.37, 47.13)) - vec2<f32>(0.5, 0.5);
    var off = h * (2.0 * jitter);
    if (motion > 0.0001) {
        let ph = fx_hash22(gid + vec2<f32>(83.11, 29.73)) * FX_TAU;
        let drift = vec2<f32>(
            sin(phase * 1.25 + ph.x + gid.y * 0.42),
            cos(phase * 1.05 + ph.y + gid.x * 0.37)
        ) * (0.12 * motion);
        off = clamp(off + drift, vec2<f32>(-0.41, -0.41), vec2<f32>(0.41, 0.41));
    }
    return gid + off;
}

fn lp_quad_score(p: vec2<f32>, v00: vec2<f32>, v10: vec2<f32>, v01: vec2<f32>, v11: vec2<f32>) -> f32 {
    let a0 = v10 - v00; let b0 = p - v00;
    let a1 = v11 - v10; let b1 = p - v10;
    let a2 = v01 - v11; let b2 = p - v11;
    let a3 = v00 - v01; let b3 = p - v01;
    return min(
        min(a0.x * b0.y - a0.y * b0.x, a1.x * b1.y - a1.y * b1.x),
        min(a2.x * b2.y - a2.y * b2.x, a3.x * b3.y - a3.y * b3.x)
    );
}

fn lp_z(gid: vec2<f32>, luma: f32, relief: f32, motion: f32, phase: f32) -> f32 {
    let hz = fx_hash21(gid + vec2<f32>(61.7, 13.9)) - 0.5;
    let wave = select(0.0, sin(phase * 1.50 - (gid.x * 0.38 + gid.y * 0.27) + hz * 3.1) * 0.18 * motion, motion > 0.0001);
    return (luma * 0.65 + hz * 0.56 + wave) * relief;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.58, 8.0),
        13.0 * ctx.px_scale,
        94.0 * ctx.px_scale
    );
    let p = (ctx.uv * ctx.res) / cell_px;
    let base_cell = floor(p);

    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let jitter = mix(0.20, 0.36, ctx.param_a);
    let relief = mix(0.60, 1.38, ctx.param_b);
    let ridge_amt = mix(0.35, 1.15, ctx.param_c);

    // Precompute the 4x4 = 16 unique jittered vertices shared across the 3x3 quad neighborhood
    // (cuts lp_vertex / hash evaluations from 36 -> 16 per pixel with bit-exact geometry).
    let g00 = lp_vertex(base_cell + vec2<f32>(-1.0, -1.0), jitter, m, phase);
    let g10 = lp_vertex(base_cell + vec2<f32>(0.0, -1.0), jitter, m, phase);
    let g20 = lp_vertex(base_cell + vec2<f32>(1.0, -1.0), jitter, m, phase);
    let g30 = lp_vertex(base_cell + vec2<f32>(2.0, -1.0), jitter, m, phase);

    let g01 = lp_vertex(base_cell + vec2<f32>(-1.0, 0.0), jitter, m, phase);
    let g11 = lp_vertex(base_cell + vec2<f32>(0.0, 0.0), jitter, m, phase);
    let g21 = lp_vertex(base_cell + vec2<f32>(1.0, 0.0), jitter, m, phase);
    let g31 = lp_vertex(base_cell + vec2<f32>(2.0, 0.0), jitter, m, phase);

    let g02 = lp_vertex(base_cell + vec2<f32>(-1.0, 1.0), jitter, m, phase);
    let g12 = lp_vertex(base_cell + vec2<f32>(0.0, 1.0), jitter, m, phase);
    let g22 = lp_vertex(base_cell + vec2<f32>(1.0, 1.0), jitter, m, phase);
    let g32 = lp_vertex(base_cell + vec2<f32>(2.0, 1.0), jitter, m, phase);

    let g03 = lp_vertex(base_cell + vec2<f32>(-1.0, 2.0), jitter, m, phase);
    let g13 = lp_vertex(base_cell + vec2<f32>(0.0, 2.0), jitter, m, phase);
    let g23 = lp_vertex(base_cell + vec2<f32>(1.0, 2.0), jitter, m, phase);
    let g33 = lp_vertex(base_cell + vec2<f32>(2.0, 2.0), jitter, m, phase);

    var best_q = base_cell + vec2<f32>(-1.0, -1.0);
    var best_score = lp_quad_score(p, g00, g10, g01, g11);
    var q00 = g00;
    var q10 = g10;
    var q01 = g01;
    var q11 = g11;

    var sc = lp_quad_score(p, g10, g20, g11, g21);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(0.0, -1.0); q00 = g10; q10 = g20; q01 = g11; q11 = g21; }
    sc = lp_quad_score(p, g20, g30, g21, g31);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(1.0, -1.0); q00 = g20; q10 = g30; q01 = g21; q11 = g31; }

    sc = lp_quad_score(p, g01, g11, g02, g12);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(-1.0, 0.0); q00 = g01; q10 = g11; q01 = g02; q11 = g12; }
    sc = lp_quad_score(p, g11, g21, g12, g22);
    if (sc > best_score) { best_score = sc; best_q = base_cell; q00 = g11; q10 = g21; q01 = g12; q11 = g22; }
    sc = lp_quad_score(p, g21, g31, g22, g32);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(1.0, 0.0); q00 = g21; q10 = g31; q01 = g22; q11 = g32; }

    sc = lp_quad_score(p, g02, g12, g03, g13);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(-1.0, 1.0); q00 = g02; q10 = g12; q01 = g03; q11 = g13; }
    sc = lp_quad_score(p, g12, g22, g13, g23);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(0.0, 1.0); q00 = g12; q10 = g22; q01 = g13; q11 = g23; }
    sc = lp_quad_score(p, g22, g32, g23, g33);
    if (sc > best_score) { best_score = sc; best_q = base_cell + vec2<f32>(1.0, 1.0); q00 = g22; q10 = g32; q01 = g23; q11 = g33; }

    // 4 quad corner taps for edge-aligned diagonal split (+ 1 centroid tap = 5 taps total).
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let c00 = fx_sample(q00 * cell_px * inv_res);
    let c10 = fx_sample(q10 * cell_px * inv_res);
    let c01 = fx_sample(q01 * cell_px * inv_res);
    let c11 = fx_sample(q11 * cell_px * inv_res);

    let d_main = c00 - c11;
    let d_anti = c10 - c01;
    let tie = (fx_hash21(best_q + vec2<f32>(31.4, 71.9)) - 0.5) * 0.015;
    let use_main = (dot(d_main, d_main) + tie) <= dot(d_anti, d_anti);

    let l00 = fx_luma(c00); let l10 = fx_luma(c10);
    let l01 = fx_luma(c01); let l11 = fx_luma(c11);
    let mean_luma = (l00 + l10 + l01 + l11) * 0.25;

    let z00 = lp_z(best_q, l00, relief, m, phase);
    let z10 = lp_z(best_q + vec2<f32>(1.0, 0.0), l10, relief, m, phase);
    let z01 = lp_z(best_q + vec2<f32>(0.0, 1.0), l01, relief, m, phase);
    let z11 = lp_z(best_q + vec2<f32>(1.0, 1.0), l11, relief, m, phase);

    let da = select(q01 - q10, q11 - q00, use_main);
    let dp = select(p - q10, p - q00, use_main);
    let side_pos = (da.x * dp.y - da.y * dp.x) >= 0.0;

    let ta = select(select(q00, q10, side_pos), q00, use_main);
    let tb = select(select(q10, q11, side_pos), select(q10, q11, side_pos), use_main);
    let tc = select(q01, select(q11, q01, side_pos), use_main);
    let za = select(select(z00, z10, side_pos), z00, use_main);
    let zb = select(select(z10, z11, side_pos), select(z10, z11, side_pos), use_main);
    let zc = select(z01, select(z11, z01, side_pos), use_main);
    let tri_id = best_q * 2.0 + vec2<f32>(select(0.0, 1.0, use_main == side_pos), select(1.0, 0.0, use_main));

    // 5th tap: razor-crisp flat triangle centroid sample + adaptive exposure & Oklab punch.
    let centroid = (ta + tb + tc) * 0.33333334;
    let cent_uv = clamp(centroid * cell_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
    let c_cent = fx_sample_rgb(cent_uv, ctx.chroma);
    let exp_col = fx_adaptive_exposure(c_cent, mix(fx_luma(c_cent), mean_luma, 0.45));

    let lab = fx_srgb_to_oklab(exp_col);
    let sat = 1.16 + 0.24 * ctx.param_c;
    let vivid = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * sat, lab.z * sat));
    let tri_luma = fx_luma(exp_col);
    let h_tri = fx_hash21(tri_id + vec2<f32>(11.3, 53.7)) - 0.5;
    let base_col = fx_mix_oklab(ctx.tint * (0.14 + 0.90 * tri_luma), vivid, ctx.color_mix);

    // 3D geometric facet normal with safe fallback for degenerate facets.
    let cr = cross(vec3<f32>(tb - ta, zb - za), vec3<f32>(tc - ta, zc - za));
    let cr_l2 = dot(cr, cr);
    var normal = select(vec3<f32>(0.0, 0.0, 1.0), cr * inverseSqrt(max(cr_l2, 1e-10)), cr_l2 > 1e-10);
    if (normal.z < 0.0) { normal = -normal; }

    let key_ang = -2.25 + select(0.0, phase * 0.95 * m, has_motion);
    let key_xy = vec2<f32>(cos(key_ang), sin(key_ang));
    let key_dir = normalize(vec3<f32>(key_xy * 0.80, 0.60));
    let fill_dir = normalize(vec3<f32>(-key_xy * 0.62, 0.78));
    let ndl_key = clamp(dot(normal, key_dir), 0.0, 1.0);
    let ndl_fill = clamp(dot(normal, fill_dir), 0.0, 1.0);
    let spec_dot = clamp(dot(normal, normalize(key_dir + vec3<f32>(0.0, 0.0, 1.0))), 0.0, 1.0);

    let sweep_band = 1.0 - fx_sstep(0.0, 0.42, abs(dot(cent_uv - vec2<f32>(0.5), key_xy) - sin(phase * 0.85) * 0.65));
    let sweep_spec = select(0.0, sweep_band * fx_pow_safe(spec_dot, 8.0) * 0.36 * m, has_motion);

    let facet_spec = fx_pow_safe(spec_dot, 28.0) * (0.28 * relief) + sweep_spec;
    let diffuse = 0.42 + 0.68 * ndl_key + 0.14 * ndl_fill + h_tri * 0.11;
    let dark_mask = 1.0 - fx_sstep(0.02, 0.22, tri_luma);
    let dark_rim = vec3<f32>(0.78, 0.85, 0.98) * (0.022 * fx_pow_safe(ndl_key, 2.2) + facet_spec * 0.20) * dark_mask;
    let spec_col = mix(vec3<f32>(0.96, 0.98, 1.0), base_col + vec3<f32>(0.24), 0.22);
    var col = base_col * diffuse + spec_col * (facet_spec * (0.45 + 0.55 * tri_luma)) + dark_rim;

    // Subtle crisp wireframe creases & lit origami ridges along triangle edges.
    let d_ab = fx_seg_dist(p, ta, tb);
    let d_bc = fx_seg_dist(p, tb, tc);
    let d_ca = fx_seg_dist(p, tc, ta);
    let use_bc = d_bc < d_ab;
    let d_min0 = select(d_ab, d_bc, use_bc);
    let v_min0 = select(tb - ta, tc - tb, use_bc);
    let use_ca = d_ca < d_min0;
    let edge_px = select(d_min0, d_ca, use_ca) * cell_px;
    let edge_dir = fx_norm_safe(select(v_min0, ta - tc, use_ca), vec2<f32>(1.0, 0.0));

    let ridge_line = 1.0 - fx_sstep(0.18 * ctx.px_scale, 1.05 * ctx.px_scale, edge_px);
    let crease_line = 1.0 - fx_sstep(0.0, 0.80 * ctx.px_scale, edge_px);
    let ridge_lit = (0.24 + 0.76 * abs(edge_dir.x * key_xy.y - edge_dir.y * key_xy.x)) * (0.35 + 0.65 * ndl_key);

    let crease_atten = mix(0.14 * (1.0 - ridge_lit * 0.7), 0.16, fx_sstep(0.62, 0.86, tri_luma));
    col = col * (1.0 - crease_line * crease_atten);
    let ridge_col = mix(vec3<f32>(0.84, 0.90, 1.0), base_col + vec3<f32>(0.40), 0.42);
    col = col + ridge_col * (ridge_line * ridge_lit * ridge_amt * (0.11 + 0.10 * dark_mask + 0.22 * facet_spec));

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
