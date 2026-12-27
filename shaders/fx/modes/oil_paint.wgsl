// MIT - Rastra v2.3.0 FX Mode 80: `oil_paint`
// Museum-grade impasto oil painting on woven linen canvas:
// oriented anisotropic 4-quadrant soft-min Kuwahara brushstroke masses,
// Rembrandt/chiaroscuro oil-pigment grading, directional hog-bristle impasto relief,
// delicate woven linen micro-texture, and tangent-flowing gallery-lit smart motion.

fn oil_relief_height(
    px: vec2<f32>,
    brush_dir: vec2<f32>,
    brush_perp: vec2<f32>,
    bristle_shift: f32,
    paint_thick: f32,
    canvas_amt: f32,
) -> f32 {
    let u_s = dot(px, brush_dir);
    let v_s = dot(px, brush_perp);

    // Directional hog-bristle grooves aligned with local brushstroke tangent.
    let b_fine = fx_vnoise2(vec2<f32>(u_s * 0.026 + bristle_shift, v_s * 0.26));
    let b_med = fx_vnoise2(vec2<f32>(u_s * 0.013 + bristle_shift * 0.55, v_s * 0.105) + vec2<f32>(11.3, 5.7));
    let b_ridge = b_fine * 0.52 + b_med * 0.48;

    // Thick impasto daub undulations along the stroke.
    let daub = fx_vnoise2(vec2<f32>(u_s * 0.011 + bristle_shift * 0.30, v_s * 0.042) + vec2<f32>(3.1, 19.4));

    // Delicate woven linen canvas warp & weft (subtle organic linen under paint).
    let wobble = fx_vnoise2(px * 0.055) * 1.15;
    let warp = 0.5 + 0.5 * sin(px.x * 1.48 + wobble);
    let weft = 0.5 + 0.5 * sin(px.y * 1.48 + wobble * 0.85 + 1.2);
    let weave = (warp + weft) * 0.35 + (warp * weft) * 0.30;

    let impasto_h = (b_ridge * 0.64 + daub * 0.36) * (0.42 + 0.58 * paint_thick);
    let canvas_vis = mix(0.20, 0.08, paint_thick) * canvas_amt;
    return impasto_h * 0.86 + weave * canvas_vis;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / max(res, vec2<f32>(1.0, 1.0));
    let px_scale = ctx.px_scale;

    // 1. Local image structure & smooth painterly flow orientation.
    let nb = fx_neighborhood(ctx.uv, res);
    let flow_raw = fx_curl2(ctx.uv * vec2<f32>(3.0, 1.8) + vec2<f32>(1.7, 4.3));
    let flow_dir = fx_norm_safe(flow_raw, vec2<f32>(0.8660254, 0.5));
    let aligned_t = select(nb.tangent, -nb.tangent, dot(nb.tangent, flow_dir) < 0.0);
    let coh_w = 0.25 + 0.70 * nb.coherence;
    let brush_dir = fx_norm_safe(mix(flow_dir, aligned_t, coh_w), vec2<f32>(1.0, 0.0));
    let brush_perp = vec2<f32>(-brush_dir.y, brush_dir.x);

    // 2. Smart image-aware motion (100% bit-exact static when ctx.motion == 0.0).
    let m = ctx.motion;
    let phase = fx_motion_phase(m, ctx.speed);
    let px_base = ctx.uv * res / max(px_scale, 0.5);

    var sample_uv = ctx.uv;
    var bristle_shift = 0.0;
    var light_angle = -2.28;
    var light_z = 0.70;
    if (m > 0.0001) {
        let perp_coord = dot(px_base, brush_perp) * 0.014;
        let flow_n = fx_vnoise2(ctx.uv * vec2<f32>(3.8, 2.2) + vec2<f32>(2.4, 8.1));
        let wet_wave = sin(phase * 1.40 + perp_coord + flow_n * 3.2);
        let edge_calm = 1.0 - 0.55 * fx_sstep(0.08, 0.28, nb.edge);
        let advect_px = brush_dir * (wet_wave * 2.5 * px_scale * m * edge_calm);
        sample_uv = clamp(ctx.uv + advect_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
        bristle_shift = phase * 0.90 * m;
        light_angle = -2.28 + sin(phase * 0.90) * 1.25 * m + cos(phase * 0.45) * 0.45 * m;
        light_z = clamp(0.70 + sin(phase * 0.62) * 0.16 * m, 0.46, 0.88);
    }

    // 3. Oriented anisotropic 4-quadrant soft-min Kuwahara filter (3x3 per quadrant).
    let density_scale = clamp(64.0 / max(ctx.density, 16.0), 0.70, 1.55);
    let radius_px = clamp(
        px_scale * (1.85 + 1.85 * ctx.param_a) * clamp(ctx.scale, 0.5, 2.2) * density_scale,
        1.2,
        6.0,
    );
    let step_u = brush_dir * (radius_px * 1.38) * inv_res;
    let step_v = brush_perp * (radius_px * 0.82) * inv_res;

    var q_mean = array<vec3<f32>, 4>(
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
    );
    var q_var = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    var min_var = 1.0e9;

    for (var q = 0; q < 4; q = q + 1) {
        let su = select(-1.0, 1.0, (q & 1) != 0);
        let sv = select(-1.0, 1.0, (q & 2) != 0);
        var sum_c = vec3<f32>(0.0);
        var sum_sq = vec3<f32>(0.0);
        for (var j = 0; j < 3; j = j + 1) {
            let fv = f32(j) * sv;
            for (var i = 0; i < 3; i = i + 1) {
                let fu = f32(i) * su;
                let tap_uv = sample_uv + step_u * fu + step_v * fv;
                let c = fx_sample_rgb(tap_uv, ctx.chroma);
                sum_c = sum_c + c;
                sum_sq = sum_sq + c * c;
            }
        }
        let mean_c = sum_c * 0.11111111;
        let var_rgb = max(sum_sq * 0.11111111 - mean_c * mean_c, vec3<f32>(0.0));
        let v = dot(var_rgb, vec3<f32>(0.299, 0.587, 0.114));
        q_mean[q] = mean_c;
        q_var[q] = v;
        if (v < min_var) {
            min_var = v;
        }
    }

    var paint_rgb = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var q = 0; q < 4; q = q + 1) {
        let dv = max(q_var[q] - min_var, 0.0);
        let inv = 1.0 / (1.0 + dv * 1800.0);
        let w = inv * inv;
        paint_rgb = paint_rgb + q_mean[q] * w;
        w_sum = w_sum + w;
    }
    paint_rgb = paint_rgb / max(w_sum, 1e-6);

    // 4. Rembrandt / chiaroscuro oil-pigment richness & velvety dark depth.
    let pigment_rich = 0.5 + 0.5 * ctx.param_c;
    let lab0 = fx_srgb_to_oklab(paint_rgb);
    let mid_mask = fx_sstep(0.02, 0.24, lab0.x) * (1.0 - fx_sstep(0.82, 0.99, lab0.x));
    let chroma_boost = 1.0 + (0.20 + 0.22 * pigment_rich) * (0.35 + 0.65 * mid_mask);
    // Chiaroscuro S-curve: deep velvety darks with luminous oil midtones & highlights.
    let l_curved = clamp(lab0.x + (lab0.x - 0.46) * 0.12 * (1.0 - abs(lab0.x * 2.0 - 1.0)), 0.0, 1.0);
    let l_floor = max(l_curved, 0.024 + 0.014 * pigment_rich);
    var oil_col = fx_oklab_to_srgb(vec3<f32>(l_floor, lab0.y * chroma_boost, lab0.z * chroma_boost));

    // Subtle warm linseed-oil umber glaze in shadows, warm ivory richness in midtones.
    let oil_luma = fx_luma(oil_col);
    let shadow_mask = 1.0 - fx_sstep(0.04, 0.42, oil_luma);
    let umber_glaze = vec3<f32>(0.024, 0.017, 0.011) * (0.65 + 0.45 * pigment_rich);
    oil_col = mix(oil_col, oil_col * vec3<f32>(1.05, 1.00, 0.92) + umber_glaze, shadow_mask * 0.52);
    oil_col = oil_col * mix(vec3<f32>(1.0), vec3<f32>(1.045, 1.01, 0.94), 0.45 * pigment_rich);

    if (ctx.color_mix < 0.999) {
        let gris = ctx.tint * (0.16 + 0.86 * oil_luma);
        oil_col = mix(gris, oil_col, clamp(ctx.color_mix, 0.0, 1.0));
    }

    // 5. Directional bristle impasto ridge relief & delicate woven linen lighting.
    let relief_amt = 0.55 + 0.95 * ctx.param_b;
    let canvas_amt = 0.45 + 0.75 * ctx.param_c;
    let edge_thick = fx_sstep(0.02, 0.20, nb.edge);
    let paint_thick = clamp(0.28 + 0.48 * oil_luma + 0.36 * edge_thick, 0.24, 1.0);

    let eps = 1.25;
    let h_c = oil_relief_height(px_base, brush_dir, brush_perp, bristle_shift, paint_thick, canvas_amt);
    let h_x = oil_relief_height(
        px_base + vec2<f32>(eps, 0.0),
        brush_dir,
        brush_perp,
        bristle_shift,
        paint_thick,
        canvas_amt,
    );
    let h_y = oil_relief_height(
        px_base + vec2<f32>(0.0, eps),
        brush_dir,
        brush_perp,
        bristle_shift,
        paint_thick,
        canvas_amt,
    );

    let dh_x = (h_x - h_c) / eps + nb.gx * 0.34;
    let dh_y = (h_y - h_c) / eps + nb.gy * 0.34;
    let slope_scale = 2.85 * relief_amt;
    let n_raw = vec3<f32>(-dh_x * slope_scale, -dh_y * slope_scale, 1.0);
    let normal3 = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-8));

    let l_xy = vec2<f32>(cos(light_angle), sin(light_angle)) * sqrt(max(1.0 - light_z * light_z, 0.01));
    let light3 = vec3<f32>(l_xy.x, l_xy.y, light_z);
    let h_raw = light3 + vec3<f32>(0.0, 0.0, 1.0);
    let half3 = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-8));

    // Diffuse impasto ridge shading + warm gallery specular glint on thick ridges.
    let ndotl = dot(normal3, light3);
    let ridge_shade = clamp((ndotl - light_z) * 1.25, -0.30, 0.38);
    let ndoth = max(dot(normal3, half3), 0.0);
    let s2 = ndoth * ndoth;
    let s4 = s2 * s2;
    let s8 = s4 * s4;
    let s16 = s8 * s8;
    let spec_lobe = s16 * s8;
    let broad_sheen = s4 * s2;

    let cavity = 0.92 + 0.14 * h_c;
    let warm_gallery = vec3<f32>(1.0, 0.94, 0.83);
    let spec_strength = (0.14 + 0.28 * paint_thick) * relief_amt;
    let sheen_strength = (0.018 + 0.032 * paint_thick) * relief_amt;

    var final_col = oil_col * cavity * (1.0 + ridge_shade * (0.76 + 0.24 * paint_thick));
    final_col = final_col + warm_gallery * (spec_lobe * spec_strength + broad_sheen * sheen_strength * (0.45 + 0.55 * shadow_mask));

    // Gentle gallery spotlight glide across the canvas during smart motion.
    if (m > 0.0001) {
        let sweep = 0.5 + 0.5 * sin(phase * 0.90 + dot(ctx.uv - vec2<f32>(0.5), l_xy) * 2.6);
        final_col = final_col * (0.94 + 0.12 * sweep * m) + warm_gallery * (0.016 * sweep * m * paint_thick);
    }

    return fx_soft_shoulder(clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
