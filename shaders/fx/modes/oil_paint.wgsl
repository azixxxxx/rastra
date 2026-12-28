// MIT - Rastra v2.4.0 FX Mode 80: `oil_paint` (Anisotropic Kuwahara Impasto Oil Painting)
// 9-tap oriented 4-sector Kuwahara (`FX_MODE_NEEDS_CTX_RGB = false` -> 9 taps chroma=0 & chroma>0 <= 10),
// singularity-free directional LIC bristle impasto relief (zero radial pinwheels!),
// zero dark-sky fog, vivid brushwork on DARK/DETAIL/BRIGHT, and sliders: BRUSH (param_a), RELIEF (param_b), SAT (param_c).

// Singularity-free directional LIC hog-bristle & palette-knife heightfield (no global dot(px, brush_dir)!).
fn oil_relief_height(
    px: vec2<f32>,
    brush_dir: vec2<f32>,
    bristle_shift: f32,
    paint_thick: f32,
) -> f32 {
    // Fixed world-space noise coordinates smoothed along local brush_dir via 3-tap directional LIC.
    let p_rot = vec2<f32>(px.x * 0.80 - px.y * 0.60, px.x * 0.60 + px.y * 0.80);
    let d_rot = vec2<f32>(brush_dir.x * 0.80 - brush_dir.y * 0.60, brush_dir.x * 0.60 + brush_dir.y * 0.80);

    let p_a = p_rot * 0.088 + vec2<f32>(bristle_shift * 0.35, -bristle_shift * 0.25);
    let p_b = p_rot * 0.038 + vec2<f32>(11.3 + bristle_shift * 0.22, 5.7 - bristle_shift * 0.18);
    let step_a = d_rot * 0.75;
    let step_b = d_rot * 0.68;

    let lic_a = (fx_vnoise2(p_a - step_a) + fx_vnoise2(p_a) + fx_vnoise2(p_a + step_a)) * 0.33333334;
    let lic_b = (fx_vnoise2(p_b - step_b) + fx_vnoise2(p_b) + fx_vnoise2(p_b + step_b)) * 0.33333334;
    return (lic_a * 0.56 + lic_b * 0.44) * (0.45 + 0.55 * paint_thick);
}

fn oil_sector_stats(c0: vec3<f32>, c1: vec3<f32>, c2: vec3<f32>) -> vec4<f32> {
    let mean = (c0 + c1 + c2) * 0.33333334;
    let d0 = c0 - mean;
    let d1 = c1 - mean;
    let d2 = c2 - mean;
    let v = (dot(d0, d0) + dot(d1, d1) + dot(d2, d2)) * 0.33333334;
    return vec4<f32>(mean.r, mean.g, mean.b, v);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / max(res, vec2<f32>(1.0, 1.0));
    let px_scale = ctx.px_scale;

    let density_scale = clamp(64.0 / max(ctx.density, 16.0), 0.72, 1.50);
    let stroke_px = clamp(
        px_scale * (1.75 + 2.95 * ctx.param_a) * clamp(ctx.scale, 0.50, 2.00) * density_scale,
        1.55,
        7.8
    );

    // 1. Center + 4 inner axial taps (5 taps; FX_MODE_NEEDS_CTX_RGB = false).
    let r_in = stroke_px * 0.78 * inv_res;
    let c_c = fx_sample(ctx.uv);
    let c_r = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(r_in.x, 0.0)));
    let c_l = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(r_in.x, 0.0)));
    let c_d = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, r_in.y)));
    let c_u = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, r_in.y)));

    let lc = fx_luma(c_c);
    let lr = fx_luma(c_r);
    let ll = fx_luma(c_l);
    let ld = fx_luma(c_d);
    let lu = fx_luma(c_u);
    let mean_luma = lc * 0.36 + (lr + ll + ld + lu) * 0.16;

    let gx = (lr - ll) * 0.5;
    let gy = (ld - lu) * 0.5;
    let e_gain = clamp(0.32 / max(mean_luma, 0.16), 1.0, 2.0);
    let edge = length(vec2<f32>(gx, gy)) * e_gain;
    let grad_n = fx_norm_safe(vec2<f32>(gx, gy) * e_gain, vec2<f32>(0.0, -1.0));
    let img_tan = vec2<f32>(-grad_n.y, grad_n.x);

    let flow_raw = fx_curl2(ctx.uv * vec2<f32>(2.4, 1.5) + vec2<f32>(1.7, 4.3));
    let flow_dir = fx_norm_safe(flow_raw, vec2<f32>(0.8660254, 0.5));
    let aligned_t = select(img_tan, -img_tan, dot(img_tan, flow_dir) < 0.0);
    let coh_w = 0.30 + 0.66 * fx_sstep(0.015, 0.11, edge);
    let brush_dir = fx_norm_safe(mix(flow_dir, aligned_t, coh_w), vec2<f32>(1.0, 0.0));
    let brush_perp = vec2<f32>(-brush_dir.y, brush_dir.x);

    // 2. Smart motion: 100% bit-exact static when ctx.motion == 0.0.
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), m > 0.0001);
    let px_base = ctx.uv * res / max(px_scale, 0.5);

    var sample_uv = ctx.uv;
    var bristle_shift = 0.0;
    var light_angle = -2.28;
    var light_z = 0.66;
    if (m > 0.0) {
        let flow_n = fx_vnoise2(ctx.uv * vec2<f32>(3.6, 2.1) + vec2<f32>(2.4, 8.1));
        let wet_wave = sin(phase * 1.45 + flow_n * 4.5 + ctx.uv.x * 5.0 - ctx.uv.y * 3.5);
        let edge_calm = 1.0 - 0.50 * fx_sstep(0.08, 0.25, edge);
        let advect_px = brush_dir * (wet_wave * (1.6 + 1.4 * ctx.param_a) * px_scale * m * edge_calm);
        sample_uv = fx_mirror_uv(ctx.uv + advect_px * inv_res);
        bristle_shift = phase * 1.05 * m;
        light_angle = -2.28 + sin(phase * 0.92) * 1.35 * m + cos(phase * 0.48) * 0.48 * m;
        light_z = clamp(0.66 + sin(phase * 0.62) * 0.18 * m, 0.44, 0.88);
    }

    // 3. 4 outer oriented taps -> 4-sector anisotropic Kuwahara (5 + 4 = 9 taps total <= 10!).
    let step_u = brush_dir * (stroke_px * 1.90) * inv_res;
    let step_v = brush_perp * (stroke_px * 1.05) * inv_res;
    let o0 = fx_sample(fx_mirror_uv(sample_uv + step_u + step_v));
    let o1 = fx_sample(fx_mirror_uv(sample_uv - step_u + step_v));
    let o2 = fx_sample(fx_mirror_uv(sample_uv + step_u - step_v));
    let o3 = fx_sample(fx_mirror_uv(sample_uv - step_u - step_v));

    let s0 = oil_sector_stats(c_c, c_r, o0);
    let s1 = oil_sector_stats(c_c, c_l, o1);
    let s2 = oil_sector_stats(c_c, c_d, o2);
    let s3 = oil_sector_stats(c_c, c_u, o3);

    let min_v = min(min(s0.w, s1.w), min(s2.w, s3.w));
    let i0 = 1.0 / (1.0 + max(s0.w - min_v, 0.0) * 1800.0);
    let i1 = 1.0 / (1.0 + max(s1.w - min_v, 0.0) * 1800.0);
    let i2 = 1.0 / (1.0 + max(s2.w - min_v, 0.0) * 1800.0);
    let i3 = 1.0 / (1.0 + max(s3.w - min_v, 0.0) * 1800.0);
    let w0 = i0 * i0;
    let w1 = i1 * i1;
    let w2 = i2 * i2;
    let w3 = i3 * i3;
    var paint_rgb = (s0.xyz * w0 + s1.xyz * w1 + s2.xyz * w2 + s3.xyz * w3) / max(w0 + w1 + w2 + w3, 1e-6);

    // Crisp brush-edge retention on high-contrast typography, while letting mid-edges stay richly painterly!
    let edge_sharp = 0.36 * fx_sstep(0.14, 0.38, edge);
    paint_rgb = mix(paint_rgb, c_c, edge_sharp);

    // 4. Rich painterly Oklab chiaroscuro (NO adaptive exposure lift, NO lifted black floor!).
    let sat_k = clamp(ctx.param_c, 0.0, 1.0);
    let lab0 = fx_srgb_to_oklab(paint_rgb);
    let mid_mask = fx_sstep(0.03, 0.24, lab0.x) * (1.0 - fx_sstep(0.80, 0.98, lab0.x));
    let chroma_boost = mix(0.75, 1.62, sat_k) * (0.82 + 0.20 * mid_mask);
    let l_s = lab0.x * lab0.x * (3.0 - 2.0 * lab0.x);
    let l_curved = clamp(mix(lab0.x, l_s, 0.26), 0.0, 0.985);
    var oil_col = fx_oklab_to_srgb(vec3<f32>(l_curved, lab0.y * chroma_boost, lab0.z * chroma_boost));

    // Warm Rembrandt shadow glaze strictly dark-guarded (velvet dark midnight skies stay truly dark).
    let oil_luma = fx_luma(oil_col);
    let dg = fx_sstep(0.015, 0.085, oil_luma);
    let shadow_mask = (1.0 - fx_sstep(0.04, 0.42, oil_luma)) * dg;
    let umber_glaze = vec3<f32>(0.020, 0.014, 0.008) * (0.50 + 0.50 * sat_k);
    oil_col = mix(oil_col, oil_col * vec3<f32>(1.08, 1.00, 0.88) + umber_glaze, shadow_mask * 0.45);

    if (ctx.color_mix < 0.999) {
        let gris = ctx.tint * clamp(oil_luma, 0.0, 1.0);
        oil_col = mix(gris, oil_col, clamp(ctx.color_mix, 0.0, 1.0));
    }

    // 5. Singularity-free palette-knife impasto relief & specular edge catchlights (RELIEF param_b).
    let relief_amt = 0.42 + 1.25 * ctx.param_b;
    let edge_thick = fx_sstep(0.02, 0.16, edge);
    let paint_thick = clamp(0.32 + 0.46 * oil_luma + 0.36 * edge_thick, 0.26, 1.0);

    let eps = 1.8;
    let h_c = oil_relief_height(px_base, brush_dir, bristle_shift, paint_thick);
    let h_x = oil_relief_height(px_base + vec2<f32>(eps, 0.0), brush_dir, bristle_shift, paint_thick);
    let h_y = oil_relief_height(px_base + vec2<f32>(0.0, eps), brush_dir, bristle_shift, paint_thick);

    let dh_x = (h_x - h_c) / eps + gx * 0.92;
    let dh_y = (h_y - h_c) / eps + gy * 0.92;
    let slope_scale = 2.6 + 4.4 * ctx.param_b;
    let n_raw = vec3<f32>(-dh_x * slope_scale, -dh_y * slope_scale, 1.0);
    let normal3 = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-8));

    let l_xy = vec2<f32>(cos(light_angle), sin(light_angle)) * sqrt(max(1.0 - light_z * light_z, 0.01));
    let light3 = vec3<f32>(l_xy.x, l_xy.y, light_z);
    let h_raw = light3 + vec3<f32>(0.0, 0.0, 1.0);
    let half3 = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-8));

    let ndotl = dot(normal3, light3);
    let ridge_shade = clamp((ndotl - light_z) * 1.65, -0.36, 0.48);
    let ndoth = max(dot(normal3, half3), 0.0);
    let sp2 = ndoth * ndoth;
    let sp4 = sp2 * sp2;
    let sp8 = sp4 * sp4;
    let sp16 = sp8 * sp8;
    let spec_lobe = sp16 * sp16;
    let broad_sheen = sp8;

    let hi_tame = 1.0 - 0.44 * fx_sstep(0.74, 0.96, oil_luma);
    // Catch directional impasto ridges on lit DARK city buildings/water while keeping pitch-black sky clean.
    let glint_gate = (0.04 + 0.96 * max(dg, edge_thick * 0.85)) * hi_tame;
    let warm_gallery = vec3<f32>(1.0, 0.95, 0.84);
    let spec_strength = (0.18 + 0.40 * paint_thick) * relief_amt;
    let sheen_strength = (0.024 + 0.042 * paint_thick) * relief_amt;

    var final_col = oil_col * (0.88 + 0.22 * h_c) * (1.0 + ridge_shade * (0.80 + 0.20 * paint_thick));
    final_col = final_col + warm_gallery * (spec_lobe * spec_strength + broad_sheen * sheen_strength) * glint_gate;

    // Multiplicative woven linen canvas tooth (never fogs dark shadows).
    let canvas_tex = fx_paper_substrate(ctx.uv, vec3<f32>(0.95, 0.92, 0.86), 0.26 + 0.56 * sat_k);
    let weave_mod = mix(vec3<f32>(1.0), canvas_tex / vec3<f32>(0.95, 0.92, 0.86), 0.60 * (0.30 + 0.70 * sat_k));
    final_col = final_col * weave_mod;

    if (m > 0.0) {
        let sweep = 0.5 + 0.5 * sin(phase * 0.92 + dot(ctx.uv - vec2<f32>(0.5), l_xy) * 2.6);
        final_col = final_col * (0.92 + 0.16 * sweep * m) + warm_gallery * (0.026 * sweep * m * paint_thick * glint_gate);
    }

    return fx_soft_shoulder(clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
