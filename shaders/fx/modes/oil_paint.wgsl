// MIT - Rastra v2.3.0 FX Mode 80: `oil_paint`
// Museum-grade impasto oil painting via oriented 4-sector mini-Kuwahara (`8` new mode taps,
// cut from 45!), bold palette-knife relief, warm chiaroscuro depth, and woven canvas
// (`fx_paper_substrate`) with bit-exact static freeze.

fn oil_relief_height(
    px: vec2<f32>,
    brush_dir: vec2<f32>,
    brush_perp: vec2<f32>,
    bristle_shift: f32,
    paint_thick: f32,
) -> f32 {
    let u_s = dot(px, brush_dir);
    let v_s = dot(px, brush_perp);

    // Broad macro palette-knife & hog-bristle impasto ridges (3x broader than micro-scratches).
    let b_broad = fx_vnoise2(vec2<f32>(u_s * 0.014 + bristle_shift, v_s * 0.075));
    let b_knife = fx_vnoise2(vec2<f32>(u_s * 0.008 + bristle_shift * 0.55, v_s * 0.032) + vec2<f32>(11.3, 5.7));
    let daub = fx_vnoise2(vec2<f32>(u_s * 0.018 + bristle_shift * 0.30, v_s * 0.048) + vec2<f32>(3.1, 19.4));

    return (b_broad * 0.46 + b_knife * 0.34 + daub * 0.20) * (0.45 + 0.55 * paint_thick);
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

    let density_scale = clamp(64.0 / max(ctx.density, 16.0), 0.72, 1.55);
    let stroke_px = clamp(
        px_scale * (3.0 + 3.2 * ctx.param_a) * clamp(ctx.scale, 0.5, 2.2) * density_scale,
        2.2,
        10.5
    );

    // 1. 4 inner axial taps (reusing ctx.rgb as center) -> local gradient, tangent, mean_luma, and inner sectors!
    let r_in = stroke_px * 0.85 * inv_res;
    let c_c = ctx.rgb;
    let c_r = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(r_in.x, 0.0)));
    let c_l = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(r_in.x, 0.0)));
    let c_d = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, r_in.y)));
    let c_u = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, r_in.y)));

    let lc = ctx.luma;
    let lr = fx_luma(c_r);
    let ll = fx_luma(c_l);
    let ld = fx_luma(c_d);
    let lu = fx_luma(c_u);
    let mean_luma = lc * 0.36 + (lr + ll + ld + lu) * 0.16;

    let gx = (lr - ll) * 0.5;
    let gy = (ld - lu) * 0.5;
    let edge = length(vec2<f32>(gx, gy));
    let grad_n = fx_norm_safe(vec2<f32>(gx, gy), vec2<f32>(0.0, -1.0));
    let img_tan = vec2<f32>(-grad_n.y, grad_n.x);

    let flow_raw = fx_curl2(ctx.uv * vec2<f32>(2.8, 1.7) + vec2<f32>(1.7, 4.3));
    let flow_dir = fx_norm_safe(flow_raw, vec2<f32>(0.8660254, 0.5));
    let aligned_t = select(img_tan, -img_tan, dot(img_tan, flow_dir) < 0.0);
    let coh_w = 0.25 + 0.70 * fx_sstep(0.015, 0.12, edge);
    let brush_dir = fx_norm_safe(mix(flow_dir, aligned_t, coh_w), vec2<f32>(1.0, 0.0));
    let brush_perp = vec2<f32>(-brush_dir.y, brush_dir.x);

    // 2. Smart motion (100% bit-exact static when ctx.motion == 0.0).
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    let px_base = ctx.uv * res / max(px_scale, 0.5);

    var sample_uv = ctx.uv;
    var bristle_shift = 0.0;
    var light_angle = -2.28;
    var light_z = 0.68;
    if (m > 0.0) {
        let perp_coord = dot(px_base, brush_perp) * 0.014;
        let flow_n = fx_vnoise2(ctx.uv * vec2<f32>(3.6, 2.1) + vec2<f32>(2.4, 8.1));
        let wet_wave = sin(phase * 1.45 + perp_coord + flow_n * 3.2);
        let edge_calm = 1.0 - 0.50 * fx_sstep(0.08, 0.26, edge);
        let advect_px = brush_dir * (wet_wave * 3.2 * px_scale * m * edge_calm);
        sample_uv = fx_mirror_uv(ctx.uv + advect_px * inv_res);
        bristle_shift = phase * 1.05 * m;
        light_angle = -2.28 + sin(phase * 0.92) * 1.35 * m + cos(phase * 0.48) * 0.48 * m;
        light_z = clamp(0.68 + sin(phase * 0.62) * 0.18 * m, 0.44, 0.88);
    }

    // 3. 4 outer oriented taps -> 4-sector mini-Kuwahara (`4 + 4 = 8` new taps total!).
    let step_u = brush_dir * (stroke_px * 1.95) * inv_res;
    let step_v = brush_perp * (stroke_px * 1.15) * inv_res;
    let o0 = fx_sample(fx_mirror_uv(sample_uv + step_u + step_v));
    let o1 = fx_sample(fx_mirror_uv(sample_uv - step_u + step_v));
    let o2 = fx_sample(fx_mirror_uv(sample_uv + step_u - step_v));
    let o3 = fx_sample(fx_mirror_uv(sample_uv - step_u - step_v));

    let s0 = oil_sector_stats(c_c, c_r, o0);
    let s1 = oil_sector_stats(c_c, c_l, o1);
    let s2 = oil_sector_stats(c_c, c_d, o2);
    let s3 = oil_sector_stats(c_c, c_u, o3);

    let min_v = min(min(s0.w, s1.w), min(s2.w, s3.w));
    let i0 = 1.0 / (1.0 + max(s0.w - min_v, 0.0) * 1400.0);
    let i1 = 1.0 / (1.0 + max(s1.w - min_v, 0.0) * 1400.0);
    let i2 = 1.0 / (1.0 + max(s2.w - min_v, 0.0) * 1400.0);
    let i3 = 1.0 / (1.0 + max(s3.w - min_v, 0.0) * 1400.0);
    let w0 = i0 * i0;
    let w1 = i1 * i1;
    let w2 = i2 * i2;
    let w3 = i3 * i3;
    let paint_rgb = (s0.xyz * w0 + s1.xyz * w1 + s2.xyz * w2 + s3.xyz * w3) / max(w0 + w1 + w2 + w3, 1e-6);

    // 4. Bold painterly chiaroscuro grading in Oklab.
    let pigment_rich = 0.5 + 0.5 * ctx.param_c;
    let exp_paint = fx_adaptive_exposure(paint_rgb, mean_luma);
    let lab0 = fx_srgb_to_oklab(exp_paint);
    let mid_mask = fx_sstep(0.03, 0.26, lab0.x) * (1.0 - fx_sstep(0.82, 0.99, lab0.x));
    let chroma_boost = 1.0 + (0.24 + 0.24 * pigment_rich) * (0.35 + 0.65 * mid_mask);
    let l_s = fx_sstep(0.04, 0.94, lab0.x);
    let l_curved = clamp(mix(lab0.x, l_s, 0.34), 0.026, 0.98);
    var oil_col = fx_oklab_to_srgb(vec3<f32>(l_curved, lab0.y * chroma_boost, lab0.z * chroma_boost));

    let oil_luma = fx_luma(oil_col);
    let shadow_mask = 1.0 - fx_sstep(0.04, 0.42, oil_luma);
    let umber_glaze = vec3<f32>(0.026, 0.018, 0.010) * (0.65 + 0.45 * pigment_rich);
    oil_col = mix(oil_col, oil_col * vec3<f32>(1.06, 1.00, 0.90) + umber_glaze, shadow_mask * 0.55);

    if (ctx.color_mix < 0.999) {
        let gris = ctx.tint * (0.14 + 0.88 * oil_luma);
        oil_col = mix(gris, oil_col, clamp(ctx.color_mix, 0.0, 1.0));
    }

    // 5. Bold palette-knife impasto relief & woven linen canvas (`fx_paper_substrate`).
    let relief_amt = 0.65 + 0.95 * ctx.param_b;
    let edge_thick = fx_sstep(0.02, 0.18, edge);
    let paint_thick = clamp(0.32 + 0.46 * oil_luma + 0.34 * edge_thick, 0.28, 1.0);

    let eps = 1.6;
    let h_c = oil_relief_height(px_base, brush_dir, brush_perp, bristle_shift, paint_thick);
    let h_x = oil_relief_height(px_base + vec2<f32>(eps, 0.0), brush_dir, brush_perp, bristle_shift, paint_thick);
    let h_y = oil_relief_height(px_base + vec2<f32>(0.0, eps), brush_dir, brush_perp, bristle_shift, paint_thick);

    let dh_x = (h_x - h_c) / eps + gx * 0.42;
    let dh_y = (h_y - h_c) / eps + gy * 0.42;
    let slope_scale = 3.4 * relief_amt;
    let n_raw = vec3<f32>(-dh_x * slope_scale, -dh_y * slope_scale, 1.0);
    let normal3 = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-8));

    let l_xy = vec2<f32>(cos(light_angle), sin(light_angle)) * sqrt(max(1.0 - light_z * light_z, 0.01));
    let light3 = vec3<f32>(l_xy.x, l_xy.y, light_z);
    let h_raw = light3 + vec3<f32>(0.0, 0.0, 1.0);
    let half3 = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-8));

    let ndotl = dot(normal3, light3);
    let ridge_shade = clamp((ndotl - light_z) * 1.45, -0.34, 0.42);
    let ndoth = max(dot(normal3, half3), 0.0);
    let sp2 = ndoth * ndoth;
    let sp4 = sp2 * sp2;
    let sp8 = sp4 * sp4;
    let spec_lobe = sp8 * sp8;
    let broad_sheen = sp4 * sp2;

    let warm_gallery = vec3<f32>(1.0, 0.94, 0.82);
    let spec_strength = (0.16 + 0.30 * paint_thick) * relief_amt;
    let sheen_strength = (0.020 + 0.035 * paint_thick) * relief_amt;

    var final_col = oil_col * (0.90 + 0.18 * h_c) * (1.0 + ridge_shade * (0.80 + 0.20 * paint_thick));
    final_col = final_col + warm_gallery * (spec_lobe * spec_strength + broad_sheen * sheen_strength * (0.45 + 0.55 * shadow_mask));

    // Tasteful woven linen canvas tooth via `fx_paper_substrate` (never washes out dark velvet shadows).
    let canvas_tex = fx_paper_substrate(ctx.uv, vec3<f32>(0.95, 0.92, 0.86), 0.40 + 0.45 * ctx.param_c);
    let weave_mod = mix(vec3<f32>(1.0), canvas_tex / vec3<f32>(0.95, 0.92, 0.86), 0.65 * (0.35 + 0.65 * ctx.param_c));
    final_col = final_col * weave_mod;

    if (m > 0.0) {
        let sweep = 0.5 + 0.5 * sin(phase * 0.92 + dot(ctx.uv - vec2<f32>(0.5), l_xy) * 2.6);
        final_col = final_col * (0.92 + 0.16 * sweep * m) + warm_gallery * (0.024 * sweep * m * paint_thick);
    }

    return fx_soft_shoulder(clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
