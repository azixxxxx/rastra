// MIT - Rastra v2.3.0 FX Mode 48: `pointillize` (Georges Seurat Neo-Impressionist Pointillism)
// 3x3 jittered overlapping painted brush dabs with Oklab warm/cool optical pigment separation,
// textured bristle edges, warm primed linen canvas ground, and optical breathing/shimmer motion.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let cell = clamp(
        ctx.res.x * ctx.scale / max(ctx.density, 14.0),
        4.5 * ctx.px_scale,
        34.0 * ctx.px_scale
    );

    // Subtle warm primed linen canvas ground with woven fiber texture.
    // Tonally grounded to local image luminance so dark scenes stay readable without black crush.
    let px = ctx.uv * ctx.res;
    let warp_u = sin(px.x * 1.45 / max(ctx.px_scale, 0.5)) * 0.5 + 0.5;
    let warp_v = sin(px.y * 1.45 / max(ctx.px_scale, 0.5)) * 0.5 + 0.5;
    let grain = fx_vnoise2(px * (0.28 / max(ctx.px_scale, 0.5)));
    let weave = (warp_u * 0.45 + warp_v * 0.45 + grain * 0.60) / 1.50;
    let warm_linen = vec3<f32>(0.91, 0.85, 0.74) * (0.88 + 0.20 * weave);
    let canvas_vis = 0.24 + 0.34 * ctx.param_c;
    let underpaint = mix(ctx.tint * (0.18 + 0.65 * ctx.luma), ctx.rgb, ctx.color_mix);
    let canvas_ground = clamp(
        mix(underpaint * 0.68 + warm_linen * 0.10, warm_linen * (0.34 + 0.58 * ctx.luma), canvas_vis),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );

    // 3x3 jittered overlapping brush dab grid.
    let g = px / cell;
    let base_id = floor(g);
    let f = g - base_id;
    let aa = clamp(1.35 / max(cell, 4.0), 0.035, 0.14);

    var best1_z = -1.0;
    var best1_col = canvas_ground;
    var best1_cov = 0.0;

    var best2_z = -1.0;
    var best2_col = canvas_ground;
    var best2_cov = 0.0;

    var under_col = vec3<f32>(0.0);
    var under_w = 0.0;

    for (var jy = -1; jy <= 1; jy = jy + 1) {
        for (var jx = -1; jx <= 1; jx = jx + 1) {
            let offset = vec2<f32>(f32(jx), f32(jy));
            let cid = base_id + offset;
            let jitter = vec2<f32>(0.14, 0.14) + fx_hash22(cid + vec2<f32>(11.3, 27.9)) * 0.72;
            let rel = f - (offset + jitter);

            // Fast bounding reject before sampling.
            if (dot(rel, rel) > 0.92) {
                continue;
            }

            let dab_uv = (cid + jitter) * cell / ctx.res;
            let dab_raw = fx_sample_rgb(dab_uv, ctx.chroma);
            let dab_lum = fx_luma(dab_raw);
            let rnd = fx_hash22(cid + vec2<f32>(53.1, 89.7));

            // Organic oval brush-stroke orientation & bristle edge texture.
            let ang = rnd.x * FX_TAU;
            let ca = cos(ang);
            let sa = sin(ang);
            let rot_p = vec2<f32>(rel.x * ca - rel.y * sa, rel.x * sa + rel.y * ca);
            let oval_p = vec2<f32>(rot_p.x * 0.92, rot_p.y * 1.24);
            let bristle = (fx_vnoise2(rot_p * 5.6 + cid * 3.17) - 0.5) * (0.12 + 0.10 * ctx.param_c);

            // Base dab radius with subtle per-dab & luminance variation.
            var rad = (0.43 + 0.18 * ctx.param_a + (rnd.y - 0.5) * 0.10) * (0.90 + 0.18 * dab_lum);

            // Optical divisionism: warm/cool pigment separation in perceptual Oklab space.
            var sep_amt = (0.22 + 0.36 * ctx.param_b) * (0.40 + 0.60 * ctx.color_mix);
            var lum_shim = 1.0;

            if (ctx.motion > 0.0001) {
                let dab_ph = rnd.x * FX_TAU + cid.x * 0.37 + cid.y * 0.53;
                let breath = sin(phase * 2.1 + dab_ph) * 0.18 * ctx.motion;
                rad = rad * (1.0 + breath);
                let shimmer = sin(phase * 2.8 + dab_ph * 1.31 + dab_lum * 3.5) * ctx.motion;
                lum_shim = 1.0 + shimmer * (0.18 + 0.14 * dab_lum);
                sep_amt = clamp(sep_amt + cos(phase * 2.4 + dab_ph) * 0.26 * ctx.motion, 0.0, 0.85);
            }

            let dist = length(oval_p) + bristle;
            let cov = 1.0 - fx_sstep(rad - aa, rad + aa, dist);
            if (cov <= 0.001) {
                continue;
            }

            let warm_pigment = clamp(
                dab_raw * vec3<f32>(1.18, 1.06, 0.84) + vec3<f32>(0.07, 0.035, 0.0),
                vec3<f32>(0.0),
                vec3<f32>(1.0)
            );
            let cool_pigment = clamp(
                dab_raw * vec3<f32>(0.84, 1.03, 1.20) + vec3<f32>(0.0, 0.02, 0.065),
                vec3<f32>(0.0),
                vec3<f32>(1.0)
            );
            let partner = select(cool_pigment, warm_pigment, rnd.y > 0.5);
            let separated = fx_mix_oklab(dab_raw, partner, sep_amt);
            let mono_dab = ctx.tint * (0.22 + 0.86 * dab_lum);
            var dab_col = mix(mono_dab, separated, ctx.color_mix);

            // Subtle impasto brushstroke relief (light catch across dab + gentle edge pigment density).
            let impasto = 1.0 + clamp(-rot_p.y * 0.22 + (1.0 - dist / max(rad, 0.05)) * 0.10, -0.10, 0.12);
            dab_col = fx_soft_shoulder(dab_col * (impasto * lum_shim));

            // Layering priority: deterministic stroke order with slight preference for luminous highlights on top.
            let z_pri = fx_hash21(cid + vec2<f32>(91.7, 41.3)) + dab_lum * 0.22;
            if (z_pri > best1_z) {
                if (best2_z >= 0.0) {
                    under_col = under_col + best2_col * best2_cov;
                    under_w = under_w + best2_cov;
                }
                best2_z = best1_z;
                best2_col = best1_col;
                best2_cov = best1_cov;

                best1_z = z_pri;
                best1_col = dab_col;
                best1_cov = cov;
            } else if (z_pri > best2_z) {
                if (best2_z >= 0.0) {
                    under_col = under_col + best2_col * best2_cov;
                    under_w = under_w + best2_cov;
                }
                best2_z = z_pri;
                best2_col = dab_col;
                best2_cov = cov;
            } else {
                under_col = under_col + dab_col * cov;
                under_w = under_w + cov;
            }
        }
    }

    // Painterly back-to-front compositing over warm primed linen canvas ground.
    var col = canvas_ground;
    if (under_w > 0.001) {
        col = mix(col, under_col / under_w, clamp(under_w, 0.0, 0.88));
    }
    if (best2_z >= 0.0) {
        col = mix(col, best2_col, best2_cov);
    }
    if (best1_z >= 0.0) {
        col = mix(col, best1_col, best1_cov);
    }

    // Subtle canvas weave embossing transmitted through the oil paint layer.
    let tooth = 0.965 + 0.07 * weave;
    return clamp(col * tooth, vec3<f32>(0.0), vec3<f32>(1.0));
}
