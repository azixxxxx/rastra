// MIT - Rastra v2.3.0 FX Mode 59: `low_poly` (Smart Edge-Aware 3D Faceted Low-Poly)
// Partitions the frame into a jittered convex quad mesh split along the image-edge-aligned
// diagonal into exact barycentric triangles, with flat centroid shading, deterministic 3D
// facet normals, sculpted dark obsidian sheen, crisp specular ridge highlights, and smooth
// vertex drift + sweeping studio light when `ctx.motion > 0.0`.

fn lp_cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn lp_norm3_safe(v: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(vec3<f32>(0.0, 0.0, 1.0), v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn lp_vertex(gid: vec2<f32>, jitter: f32, motion: f32, phase: f32) -> vec2<f32> {
    let h = fx_hash22(gid + vec2<f32>(19.37, 47.13)) - vec2<f32>(0.5, 0.5);
    var offset = h * (2.0 * jitter);
    if (motion > 0.0001) {
        let ph = fx_hash22(gid + vec2<f32>(83.11, 29.73)) * FX_TAU;
        let drift = vec2<f32>(
            sin(phase * 1.15 + ph.x + gid.y * 0.42),
            cos(phase * 0.95 + ph.y + gid.x * 0.37)
        ) * (0.11 * motion);
        offset = clamp(offset + drift, vec2<f32>(-0.41, -0.41), vec2<f32>(0.41, 0.41));
    }
    return gid + offset;
}

fn lp_vertex_z(gid: vec2<f32>, luma: f32, relief: f32, motion: f32, phase: f32) -> f32 {
    let hz = fx_hash21(gid + vec2<f32>(61.7, 13.9)) - 0.5;
    var wave = 0.0;
    if (motion > 0.0001) {
        wave = sin(phase * 1.45 - (gid.x * 0.38 + gid.y * 0.27) + hz * 3.1) * 0.16 * motion;
    }
    return (luma * 0.62 + hz * 0.54 + wave) * relief;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.60, 8.0),
        12.0 * ctx.px_scale,
        92.0 * ctx.px_scale
    );
    let p = (ctx.uv * ctx.res) / cell_px;
    let base_cell = floor(p);

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let jitter = mix(0.18, 0.36, ctx.param_a);
    let relief = mix(0.55, 1.35, ctx.param_b);
    let ridge_amt = mix(0.40, 1.20, ctx.param_c);

    // Find the unique jittered convex quad containing pixel `p` in the 3x3 cell neighborhood.
    var best_q = base_cell;
    var best_score = -1.0e9;
    var q_v00 = vec2<f32>(0.0, 0.0);
    var q_v10 = vec2<f32>(1.0, 0.0);
    var q_v01 = vec2<f32>(0.0, 1.0);
    var q_v11 = vec2<f32>(1.0, 1.0);

    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let q = base_cell + vec2<f32>(f32(dx), f32(dy));
            let v00 = lp_vertex(q, jitter, m, phase);
            let v10 = lp_vertex(q + vec2<f32>(1.0, 0.0), jitter, m, phase);
            let v01 = lp_vertex(q + vec2<f32>(0.0, 1.0), jitter, m, phase);
            let v11 = lp_vertex(q + vec2<f32>(1.0, 1.0), jitter, m, phase);

            let e0 = lp_cross2(v10 - v00, p - v00);
            let e1 = lp_cross2(v11 - v10, p - v10);
            let e2 = lp_cross2(v01 - v11, p - v11);
            let e3 = lp_cross2(v00 - v01, p - v01);
            let score = min(min(e0, e1), min(e2, e3));
            if (score > best_score) {
                best_score = score;
                best_q = q;
                q_v00 = v00;
                q_v10 = v10;
                q_v01 = v01;
                q_v11 = v11;
            }
        }
    }

    // Sample the 4 quad corners to align the split diagonal with local image edge contrast.
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let c00 = fx_sample(q_v00 * cell_px * inv_res);
    let c10 = fx_sample(q_v10 * cell_px * inv_res);
    let c01 = fx_sample(q_v01 * cell_px * inv_res);
    let c11 = fx_sample(q_v11 * cell_px * inv_res);

    let d_main = c00 - c11;
    let d_anti = c10 - c01;
    let tie = (fx_hash21(best_q + vec2<f32>(31.4, 71.9)) - 0.5) * 0.015;
    let use_main_diag = (dot(d_main, d_main) + tie) <= dot(d_anti, d_anti);

    let g00 = best_q;
    let g10 = best_q + vec2<f32>(1.0, 0.0);
    let g01 = best_q + vec2<f32>(0.0, 1.0);
    let g11 = best_q + vec2<f32>(1.0, 1.0);

    let z00 = lp_vertex_z(g00, fx_luma(c00), relief, m, phase);
    let z10 = lp_vertex_z(g10, fx_luma(c10), relief, m, phase);
    let z01 = lp_vertex_z(g01, fx_luma(c01), relief, m, phase);
    let z11 = lp_vertex_z(g11, fx_luma(c11), relief, m, phase);

    // Select the exact triangle containing `p` (clockwise winding in screen space).
    var ta = q_v00;
    var tb = q_v10;
    var tc = q_v11;
    var za = z00;
    var zb = z10;
    var zc = z11;
    var tri_id = best_q * 2.0;

    if (use_main_diag) {
        let side = lp_cross2(q_v11 - q_v00, p - q_v00);
        if (side >= 0.0) {
            ta = q_v00; tb = q_v11; tc = q_v01;
            za = z00;   zb = z11;   zc = z01;
            tri_id = best_q * 2.0 + vec2<f32>(1.0, 0.0);
        } else {
            ta = q_v00; tb = q_v10; tc = q_v11;
            za = z00;   zb = z10;   zc = z11;
            tri_id = best_q * 2.0;
        }
    } else {
        let side = lp_cross2(q_v01 - q_v10, p - q_v10);
        if (side >= 0.0) {
            ta = q_v10; tb = q_v11; tc = q_v01;
            za = z10;   zb = z11;   zc = z01;
            tri_id = best_q * 2.0 + vec2<f32>(0.0, 1.0);
        } else {
            ta = q_v00; tb = q_v10; tc = q_v01;
            za = z00;   zb = z10;   zc = z01;
            tri_id = best_q * 2.0 + vec2<f32>(1.0, 1.0);
        }
    }

    // Flat-shaded triangle color from centroid + soft inner-centroid average for clean silhouettes.
    let centroid = (ta + tb + tc) * 0.33333334;
    let cent_uv = centroid * cell_px * inv_res;
    let ia_uv = mix(centroid, ta, 0.45) * cell_px * inv_res;
    let ib_uv = mix(centroid, tb, 0.45) * cell_px * inv_res;
    let ic_uv = mix(centroid, tc, 0.45) * cell_px * inv_res;

    let c_cent = fx_sample_rgb(cent_uv, ctx.chroma);
    let c_inner = (fx_sample(ia_uv) + fx_sample(ib_uv) + fx_sample(ic_uv)) * 0.33333334;
    let raw_col = mix(c_cent, c_inner, 0.35);
    let tri_luma = fx_luma(raw_col);

    // Subtle per-facet craft tonal shift so adjacent uniform triangles read as distinct planes.
    let h_tri = fx_hash21(tri_id + vec2<f32>(11.3, 53.7)) - 0.5;
    let mono_col = ctx.tint * (0.14 + 0.90 * tri_luma);
    let base_col = mix(mono_col, raw_col, ctx.color_mix);

    // Exact 3D geometric facet normal from the 3 lifted triangle vertices.
    let p_a = vec3<f32>(ta, za);
    let p_b = vec3<f32>(tb, zb);
    let p_c = vec3<f32>(tc, zc);
    var normal = lp_norm3_safe(cross(p_b - p_a, p_c - p_a));
    if (normal.z < 0.0) {
        normal = -normal;
    }

    // Studio key light + cool fill light; key sweeps smoothly across facets when ctx.motion > 0.
    let key_ang = -2.25 + select(0.0, phase * 0.85 * m, m > 0.0);
    let key_xy = vec2<f32>(cos(key_ang), sin(key_ang));
    let key_dir = lp_norm3_safe(vec3<f32>(key_xy * 0.78, 0.62));
    let fill_dir = lp_norm3_safe(vec3<f32>(-key_xy * 0.62, 0.78));
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);

    let ndl_key = clamp(dot(normal, key_dir), 0.0, 1.0);
    let ndl_fill = clamp(dot(normal, fill_dir), 0.0, 1.0);
    let half_vec = lp_norm3_safe(key_dir + view_dir);
    let spec_dot = clamp(dot(normal, half_vec), 0.0, 1.0);

    // Sweeping studio highlight band across the mesh during motion.
    var sweep_spec = 0.0;
    if (m > 0.0001) {
        let proj = dot(cent_uv - vec2<f32>(0.5, 0.5), key_xy);
        let sweep_pos = sin(phase * 0.75) * 0.65;
        let band = 1.0 - fx_sstep(0.0, 0.42, abs(proj - sweep_pos));
        sweep_spec = band * fx_pow_safe(spec_dot, 8.0) * 0.34 * m;
    }

    let facet_spec = fx_pow_safe(spec_dot, 22.0) * (0.24 * relief) + sweep_spec;
    let diffuse = 0.56 + 0.48 * ndl_key + 0.12 * ndl_fill + h_tri * 0.08;

    // Dark obsidian / origami facet sheen so dark areas remain sculpted rather than flat black.
    let dark_mask = 1.0 - fx_sstep(0.02, 0.26, tri_luma);
    let obsidian_sheen = vec3<f32>(0.68, 0.78, 1.0)
        * (0.006 + 0.038 * fx_pow_safe(ndl_key, 1.6) + 0.014 * ndl_fill + facet_spec * 0.26)
        * dark_mask;

    let spec_col = mix(vec3<f32>(0.92, 0.96, 1.0), base_col + vec3<f32>(0.25), 0.25);
    var col = base_col * diffuse + spec_col * (facet_spec * (0.42 + 0.58 * tri_luma)) + obsidian_sheen;

    // Ultra-thin anti-aliased specular ridge highlights & micro-crease along triangle edges.
    let d_ab = fx_seg_dist(p, ta, tb);
    let d_bc = fx_seg_dist(p, tb, tc);
    let d_ca = fx_seg_dist(p, tc, ta);

    var edge_d = d_ab;
    var edge_vec = tb - ta;
    if (d_bc < edge_d) {
        edge_d = d_bc;
        edge_vec = tc - tb;
    }
    if (d_ca < edge_d) {
        edge_d = d_ca;
        edge_vec = ta - tc;
    }

    let edge_px = edge_d * cell_px;
    let ridge_line = 1.0 - fx_sstep(0.20 * ctx.px_scale, 1.15 * ctx.px_scale, edge_px);
    let crease_line = 1.0 - fx_sstep(0.0, 0.90 * ctx.px_scale, edge_px);

    let edge_dir = fx_norm_safe(edge_vec, vec2<f32>(1.0, 0.0));
    let edge_perp = vec2<f32>(-edge_dir.y, edge_dir.x);
    let edge_catch = abs(dot(edge_perp, key_xy));
    let ridge_lit = (0.22 + 0.78 * edge_catch) * (0.35 + 0.65 * ndl_key);

    // Subtle dark crease on unlit edges, crisp specular glint on lit origami ridges.
    col = col * (1.0 - crease_line * 0.18 * (1.0 - ridge_lit));
    let ridge_col = mix(vec3<f32>(0.78, 0.86, 1.0), base_col + vec3<f32>(0.42), 0.45);
    let ridge_gain = ridge_line * ridge_lit * ridge_amt * (0.12 + 0.14 * dark_mask + 0.24 * facet_spec);
    col = col + ridge_col * ridge_gain;

    return fx_soft_shoulder(col);
}
