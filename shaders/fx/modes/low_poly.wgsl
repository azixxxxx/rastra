// MIT - Rastra v2.4.0 FX Mode 59: `low_poly` (Razor-Sharp Edge-Aligned Origami Triangle Mesh)
// ~42% finer default cells, edge-aligned quad diagonal splitting, highlight-preserving dark facets
// (zero lifted blue sky!), crisp 0.85px wireframe creases & directional specular bevels.
// UI sliders: CELLS / FACET / EDGE.
// Tap budget: 1 prelude (`ctx.rgb`) + 4 quad corners + 1 centroid = 6 taps total at chroma==0!

fn lp_vertex(gid: vec2<f32>, jitter: f32, motion: f32, phase: f32) -> vec2<f32> {
    let h = fx_hash22(gid + vec2<f32>(19.37, 47.13)) - vec2<f32>(0.5, 0.5);
    var off = h * (2.0 * jitter);
    if (motion > 0.0001) {
        let ph = fx_hash22(gid + vec2<f32>(83.11, 29.73)) * FX_TAU;
        let drift = vec2<f32>(
            sin(phase * 1.25 + ph.x + gid.y * 0.42),
            cos(phase * 1.05 + ph.y + gid.x * 0.37)
        ) * (0.11 * motion);
        off = clamp(off + drift, vec2<f32>(-0.38, -0.38), vec2<f32>(0.38, 0.38));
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
    let wave = select(0.0, sin(phase * 1.50 - (gid.x * 0.38 + gid.y * 0.27) + hz * 3.1) * 0.16 * motion, motion > 0.0001);
    return (luma * 0.72 + hz * 0.44 + wave) * relief;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    // UI sliders: param_a = CELLS, param_b = FACET, param_c = EDGE.
    let cols = clamp(
        mix(42.0, 102.0, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        24.0,
        140.0
    );
    let cell_px = clamp(ctx.res.x / cols, 9.5 * pxs, 52.0 * pxs);
    let p = (ctx.uv * ctx.res) / cell_px;
    let base_cell = floor(p);

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);
    let jitter = 0.27;
    let relief = mix(0.55, 1.45, ctx.param_b);
    let edge_amt = mix(0.25, 1.25, ctx.param_c);

    // 4x4 shared vertices across 3x3 quad neighborhood (zero stack arrays).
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

    // 4 quad corner taps for edge-aligned diagonal split (taps 1..4).
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let c00 = fx_sample(q00 * cell_px * inv_res);
    let c10 = fx_sample(q10 * cell_px * inv_res);
    let c01 = fx_sample(q01 * cell_px * inv_res);
    let c11 = fx_sample(q11 * cell_px * inv_res);

    // Split diagonal along the color contour (connect the most similar opposite corners).
    let d_main = c00 - c11;
    let d_anti = c10 - c01;
    let tie = (fx_hash21(best_q + vec2<f32>(31.4, 71.9)) - 0.5) * 0.012;
    let use_main = (dot(d_main, d_main) + tie) <= dot(d_anti, d_anti);

    let l00 = fx_luma(c00); let l10 = fx_luma(c10);
    let l01 = fx_luma(c01); let l11 = fx_luma(c11);

    let z00 = lp_z(best_q, l00, relief, m, phase);
    let z10 = lp_z(best_q + vec2<f32>(1.0, 0.0), l10, relief, m, phase);
    let z01 = lp_z(best_q + vec2<f32>(0.0, 1.0), l01, relief, m, phase);
    let z11 = lp_z(best_q + vec2<f32>(1.0, 1.0), l11, relief, m, phase);

    let da = select(q10 - q01, q11 - q00, use_main);
    let dp = select(p - q01, p - q00, use_main);
    let side_pos = (da.x * dp.y - da.y * dp.x) >= 0.0;

    let ta = select(select(q00, q10, side_pos), q00, use_main);
    let tb = select(q10, q11, side_pos);
    let tc = select(q01, select(q11, q01, side_pos), use_main);
    let ca = select(select(c00, c10, side_pos), c00, use_main);
    let cb = select(c10, c11, side_pos);
    let cc_v = select(c01, select(c11, c01, side_pos), use_main);
    let za = select(select(z00, z10, side_pos), z00, use_main);
    let zb = select(z10, z11, side_pos);
    let zc = select(z01, select(z11, z01, side_pos), use_main);
    let tri_id = best_q * 2.0 + vec2<f32>(select(0.0, 1.0, use_main == side_pos), select(1.0, 0.0, use_main));

    // Tap 5: crisp triangle centroid sample with chroma support + peak vertex awareness for dark neon scenes.
    let centroid = (ta + tb + tc) * 0.33333334;
    let cent_uv = clamp(centroid * cell_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
    let c_cent = fx_sample_rgb(cent_uv, ctx.chroma);
    let vert_avg = (ca + cb + cc_v) * 0.33333334;
    let vert_peak = max(c_cent, max(ca, max(cb, cc_v)));
    let l_cent = fx_luma(c_cent);
    let l_peak = fx_luma(vert_peak);
    // Preserve bright 1px windows & moon highlights on dark facets without lifting empty midnight sky.
    let peak_keep = fx_sstep(0.10, 0.42, l_peak - l_cent) * (1.0 - fx_sstep(0.08, 0.30, l_cent));
    let facet_raw = mix(mix(c_cent, vert_avg, 0.18), vert_peak, peak_keep * 0.72);

    // Prelude tap (`ctx.rgb`): retain subtle crisp high-contrast silhouette fidelity (text/cables) & chroma parity.
    let c_px = ctx.rgb;
    let l_px = ctx.luma;
    let high_contrast = fx_sstep(0.22, 0.58, abs(l_px - fx_luma(facet_raw)));
    let raw_col = mix(facet_raw, c_px, high_contrast * mix(0.28, 0.14, ctx.param_b));

    let tri_luma = fx_luma(raw_col);
    let dark_guard = fx_sstep(0.032, 0.14, max(tri_luma, max(raw_col.r, max(raw_col.g, raw_col.b)) * 0.8));
    let lab = fx_srgb_to_oklab(raw_col);
    let sat = 1.0 + (0.16 + 0.18 * ctx.param_b) * dark_guard;
    let vivid = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * sat, lab.z * sat));
    let h_tri = fx_hash21(tri_id + vec2<f32>(11.3, 53.7)) - 0.5;
    let base_col = fx_mix_oklab(ctx.tint * (0.04 + 0.96 * tri_luma), vivid, ctx.color_mix);

    // 3D planar origami facet normal & directional key/fill lighting.
    let cr = cross(vec3<f32>(tb - ta, zb - za), vec3<f32>(tc - ta, zc - za));
    let cr_l2 = dot(cr, cr);
    var normal = select(vec3<f32>(0.0, 0.0, 1.0), cr * inverseSqrt(max(cr_l2, 1e-10)), cr_l2 > 1e-10);
    if (normal.z < 0.0) { normal = -normal; }

    let key_ang = -2.25 + select(0.0, phase * 0.95 * m, has_m);
    let key_xy = vec2<f32>(cos(key_ang), sin(key_ang));
    let key_dir = normalize(vec3<f32>(key_xy * 0.80, 0.60));
    let fill_dir = normalize(vec3<f32>(-key_xy * 0.62, 0.78));
    let ndl_key = clamp(dot(normal, key_dir), 0.0, 1.0);
    let ndl_fill = clamp(dot(normal, fill_dir), 0.0, 1.0);
    let spec_dot = clamp(dot(normal, normalize(key_dir + vec3<f32>(0.0, 0.0, 1.0))), 0.0, 1.0);

    let sweep_band = 1.0 - fx_sstep(0.0, 0.42, abs(dot(cent_uv - vec2<f32>(0.5), key_xy) - sin(phase * 0.85) * 0.65));
    let sweep_spec = select(0.0, sweep_band * fx_pow_safe(spec_dot, 8.0) * 0.34 * m, has_m);

    let spec_pow = mix(18.0, 32.0, ctx.param_b);
    let facet_spec = fx_pow_safe(spec_dot, spec_pow) * (0.30 * relief) + sweep_spec;
    let hi_facet = fx_sstep(0.68, 0.92, tri_luma);
    // Bold planar contrast on both dark neon peaks (DR >= 0.65) and bright alpine skies (DR >= 0.83, crisp triangles).
    let diffuse_raw = mix(0.60, 0.48, ctx.param_b) + mix(0.54, 0.80, ctx.param_b) * ndl_key + 0.14 * ndl_fill + h_tri * 0.11 * dark_guard;
    let diffuse = mix(diffuse_raw, clamp(diffuse_raw * 0.96, 0.78, 1.05), hi_facet);
    let spec_col = mix(vec3<f32>(0.96, 0.98, 1.0), base_col + vec3<f32>(0.24), 0.24);
    var col = base_col * diffuse + spec_col * (facet_spec * dark_guard * (0.48 + 0.52 * tri_luma) * (1.0 - hi_facet * 0.70));

    // Razor-sharp 0.85px analytic polygonal wireframe creases & subtle lit origami ridges.
    let d_ab = fx_seg_dist(p, ta, tb);
    let d_bc = fx_seg_dist(p, tb, tc);
    let d_ca = fx_seg_dist(p, tc, ta);
    let use_bc = d_bc < d_ab;
    let d_min0 = select(d_ab, d_bc, use_bc);
    let v_min0 = select(tb - ta, tc - tb, use_bc);
    let use_ca = d_ca < d_min0;
    let edge_px = select(d_min0, d_ca, use_ca) * cell_px;
    let edge_dir = fx_norm_safe(select(v_min0, ta - tc, use_ca), vec2<f32>(1.0, 0.0));

    let ridge_w = clamp((0.42 + 0.40 * ctx.param_c) * pxs, 0.38 * pxs, 1.05 * pxs);
    let ridge_line = 1.0 - fx_sstep(ridge_w - 0.42, ridge_w + 0.42, edge_px);
    let crease_line = 1.0 - fx_sstep(0.0, (0.65 + 0.25 * ctx.param_c) * pxs, edge_px);
    let ridge_lit = (0.22 + 0.78 * abs(edge_dir.x * key_xy.y - edge_dir.y * key_xy.x)) * (0.38 + 0.62 * ndl_key);

    let crease_atten = mix(0.16 * (1.0 - ridge_lit * 0.65), 0.14, hi_facet) * (0.55 + 0.55 * ctx.param_c);
    col = col * (1.0 - crease_line * crease_atten);
    let ridge_col = mix(vec3<f32>(0.84, 0.90, 1.0), base_col + vec3<f32>(0.36), 0.42);
    col = col + ridge_col * (ridge_line * ridge_lit * edge_amt * dark_guard * (0.12 + 0.22 * facet_spec) * (1.0 - hi_facet * 0.72));

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
