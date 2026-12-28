// MIT - Rastra v2.4.0 FX Mode 76: `crystallize` (Faceted Cut-Crystal Refraction & Bevel Speculars)
// Sharp polygonal Voronoi crystal facets with internal refractive clarity, razor-crisp 3D facet bevels,
// dark-scene highlight retention, and sliders: CELLS (param_a), BEVEL (param_b), SHINE (param_c).
// Tap budget: FX_MODE_NEEDS_CTX_RGB = false -> 4 taps (chroma=0) / 6 taps (chroma>0) <= 10.

fn cry_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn cry_pow32(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    return x16 * x16;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / res;

    // CELLS (param_a): crisp gallery crystal facet pitch (~15px default at 720p, range ~8px..28px).
    let cell_factor = mix(2.25, 0.62, clamp(ctx.param_a, 0.0, 1.0));
    let base_cell = res.x * ctx.scale * cell_factor / max(ctx.density, 12.0);
    let min_cell = 7.5 * ctx.px_scale;
    let max_cell = max(min_cell, min(res.x, res.y) * 0.14);
    let cell_px = clamp(base_cell, min_cell, max_cell);

    // Bit-exact static when ctx.motion == 0.0; smooth crystal mesh glide + glint sweep when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let drift_cell = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 0.72) * 0.34 + cos(phase * 0.41) * 0.14, cos(phase * 0.58) * 0.28) * m,
        has_motion
    );

    let p = (ctx.uv * res) / cell_px + drift_cell;
    let facet = fx_voronoi_crisp(p, 0.84);

    let facet_rand = fx_hash22(facet.id + vec2<f32>(17.3, 41.7));
    let facet_hash = fx_hash21(facet.id + vec2<f32>(53.1, 11.9));
    let tilt_2d = (facet_rand - vec2<f32>(0.5, 0.5)) * 2.0;

    // Pixel-accurate facet boundary distance and inward bevel normal.
    let edge_px = facet.edge * cell_px;
    let to_site = fx_norm_safe(facet.site - p, vec2<f32>(0.7071, 0.7071));
    let bevel_w = (1.1 + 3.0 * ctx.param_b) * ctx.px_scale;
    let bevel_band = 1.0 - fx_sstep(0.0, bevel_w, edge_px);
    let edge_hair = 1.0 - fx_sstep(0.0, 1.15 * ctx.px_scale, edge_px);

    // Subtle cut-crystal planar refraction through each angled facet (keeps subject crisp & recognizable!).
    let refr_px = (0.75 + 1.65 * ctx.param_b) * ctx.px_scale;
    let refr_dir = tilt_2d * 0.68 + to_site * (bevel_band * 0.65);
    let refr_uv = fx_mirror_uv(ctx.uv + refr_dir * refr_px * inv_res);

    let site_px = (facet.site - drift_cell) * cell_px;
    let site_uv = fx_mirror_uv(site_px * inv_res);

    // 4 taps (chroma=0) / 6 taps (chroma>0): refracted crystal + facet site + 2 symmetric tangent neighbors.
    let c_refr = fx_sample_rgb(refr_uv, ctx.chroma);
    let c_site = fx_sample(site_uv);
    let tang_dir = fx_norm_safe(vec2<f32>(-tilt_2d.y, tilt_2d.x), vec2<f32>(0.7071, 0.7071));
    let sym_off = tang_dir * (1.05 * ctx.px_scale) * inv_res;
    let c_p = fx_sample(fx_mirror_uv(refr_uv + sym_off));
    let c_m = fx_sample(fx_mirror_uv(refr_uv - sym_off));

    let l_refr = fx_luma(c_refr);
    let l_site = fx_luma(c_site);
    let l_p = fx_luma(c_p);
    let l_m = fx_luma(c_m);
    let l_peak = max(l_refr, max(l_p, l_m));

    // Similarity-gated facet color anchor: prevents stray 1px window sites from lighting up dark polygons on DARK!
    let site_sim = exp(-abs(l_site - l_refr) * 5.8);
    let hi_keep = fx_sstep(0.30, 0.72, l_peak);
    let site_mix = (0.24 + 0.10 * (1.0 - bevel_band)) * site_sim * (1.0 - 0.75 * hi_keep);
    var raw_col = mix(c_refr, c_site, site_mix);

    // Symmetric optical crystal clarity boost (eliminates asymmetric 1px star doubling, 0 extra taps).
    let sym_avg = (c_p + c_m) * 0.5;
    raw_col = clamp(raw_col + (c_refr - sym_avg) * 0.58, vec3<f32>(0.0), vec3<f32>(1.0));

    // Vivid cut-gem Oklab clarity without any dark-lifting adaptive exposure!
    let lab = fx_srgb_to_oklab(raw_col);
    let mid_mask = fx_sstep(0.04, 0.22, lab.x) * (1.0 - fx_sstep(0.76, 0.98, lab.x));
    let chroma_boost = 1.0 + (0.14 + 0.16 * ctx.param_c) * mid_mask;
    let vivid = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * chroma_boost, lab.z * chroma_boost));

    let raw_lum = fx_luma(raw_col);
    let mono_col = ctx.tint * clamp(raw_lum, 0.0, 1.0);
    var col = fx_mix_oklab(mono_col, vivid, ctx.color_mix);

    // 3D crystal facet + bevel normal lighting.
    let k_tilt = 0.24 + 0.44 * ctx.param_b;
    let k_bev = 0.72 + 1.15 * ctx.param_b;
    let n3 = cry_norm3(
        vec3<f32>(-(tilt_2d.x * k_tilt + to_site.x * bevel_band * k_bev), -(tilt_2d.y * k_tilt + to_site.y * bevel_band * k_bev), 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let light_ang = -2.20 + select(0.0, phase * 1.10 * m, has_motion);
    let l_dir = cry_norm3(vec3<f32>(cos(light_ang) * 0.66, sin(light_ang) * 0.66, 0.68), vec3<f32>(-0.5, -0.5, 0.7));
    let v_dir = cry_norm3(vec3<f32>((0.5 - ctx.uv.x) * 0.24, (0.5 - ctx.uv.y) * 0.24, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let h_dir = cry_norm3(l_dir + v_dir, vec3<f32>(0.0, 0.0, 1.0));

    let ndl = clamp(dot(n3, l_dir), 0.0, 1.0);
    let ndh = clamp(dot(n3, h_dir), 0.0, 1.0);
    let ndv = clamp(dot(n3, v_dir), 0.05, 1.0);
    let om = 1.0 - ndv;
    let om2 = om * om;
    let fresnel = clamp(0.05 + 0.95 * (om2 * om2 * om), 0.0, 1.0);

    // Multiplicative planar facet shading + dark undercut on shadow-facing bevels.
    let facet_shade = 0.74 + 0.36 * ndl + (facet_hash - 0.5) * (0.14 + 0.14 * ctx.param_b);
    let bevel_cut = 1.0 - 0.36 * bevel_band * (1.0 - ndl) * (0.45 + 0.55 * ctx.param_b);
    col = col * facet_shade * bevel_cut;

    // Dark guard & bright tame for razor-clean specular crystal highlights (SHINE param_c).
    let dg = fx_sstep(0.012, 0.075, max(raw_lum, l_peak));
    let hi_tame = 1.0 - 0.45 * fx_sstep(0.74, 0.96, raw_lum);
    let shine_k = 0.28 + 0.95 * ctx.param_c;

    let spec = cry_pow32(ndh) * shine_k * (0.35 + 0.65 * bevel_band) * (0.14 + 0.86 * dg) * hi_tame;
    let lit_edge = max(dot(to_site, l_dir.xy), 0.0);
    let edge_glint = (bevel_band * 0.45 + edge_hair * 0.55) * (0.28 + 0.72 * lit_edge)
        * shine_k * (0.16 + 0.84 * dg) * hi_tame;

    // Sweeping diamond facet flash when motion > 0.
    var sweep_glint = 0.0;
    if (has_motion) {
        let sc = dot(ctx.uv, vec2<f32>(2.4, 1.5)) * FX_PI - phase * 1.75 + facet_hash * 1.6;
        let b1 = 0.5 + 0.5 * sin(sc);
        let b2 = b1 * b1;
        sweep_glint = (b2 * b2 * b1) * m * shine_k * (0.18 + 0.82 * dg) * hi_tame;
    }

    let spec_tint = mix(vec3<f32>(0.96, 0.985, 1.0), col + vec3<f32>(0.32), 0.30);
    col = col + spec_tint * (spec * 0.68 + edge_glint * (0.24 + 0.28 * fresnel) + sweep_glint * 0.32);

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.35)));
}
