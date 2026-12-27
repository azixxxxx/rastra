// MIT - Rastra v2.3.0 FX Mode 70: `edge_glow`
// Multi-radius electroluminescent neon edge glow with Oklab hue boost,
// electric cyan/violet low-chroma fallback, adaptive shadow-lifted base,
// and contour-tracing electric current pulses.

fn eg_pick_vivid(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let sa = fx_luma(a) * 0.55 + (max(a.r, max(a.g, a.b)) - min(a.r, min(a.g, a.b))) * 0.85;
    let sb = fx_luma(b) * 0.55 + (max(b.r, max(b.g, b.b)) - min(b.r, min(b.g, b.b))) * 0.85;
    return select(a, b, sb > sa);
}

fn eg_neon_color(
    src_rgb: vec3<f32>,
    normal: vec2<f32>,
    uv: vec2<f32>,
    color_mix: f32,
    tint: vec3<f32>,
) -> vec3<f32> {
    let lab = fx_srgb_to_oklab(src_rgb);
    let ab = lab.yz;
    let ch = length(ab);
    let ab_dir = fx_norm_safe(ab, vec2<f32>(0.0, 1.0));

    // Intensified vivid Oklab saturation boost preserving the local edge hue.
    let target_l = clamp(0.74 + lab.x * 0.18, 0.72, 0.92);
    let target_c = clamp(0.17 + ch * 0.95, 0.17, 0.29);
    let vivid = fx_oklab_to_srgb(vec3<f32>(target_l, ab_dir.x * target_c, ab_dir.y * target_c));

    // Electric cyan / violet fallback for low-chroma grey or white edges.
    let electric_cyan = vec3<f32>(0.08, 0.94, 1.00);
    let electric_violet = vec3<f32>(0.72, 0.24, 1.00);
    let fb_t = clamp(
        0.5 + 0.32 * dot(normal, vec2<f32>(0.70710678, 0.70710678))
            + 0.22 * sin((uv.x * 2.4 + uv.y * 1.6) * FX_PI),
        0.0,
        1.0
    );
    let fallback = fx_mix_oklab(electric_cyan, electric_violet, fb_t);
    let chroma_w = fx_sstep(0.022, 0.095, ch);
    let local_neon = fx_mix_oklab(fallback, vivid, chroma_w);

    let tint_neon = clamp(tint * 1.15 + vec3<f32>(0.04, 0.08, 0.12), vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(tint_neon, local_neon, clamp(color_mix, 0.0, 1.0));
}

// 8-tap (4 opposing pairs) gradient-invariant edge halo sampler.
// Opposing-pair midpoint difference cancels out on flat areas & smooth linear gradients
// while lighting up cleanly around step edges and thin features within `step_uv`.
fn eg_ring_halo(
    uv: vec2<f32>,
    step_uv: vec2<f32>,
    center_rgb: vec3<f32>,
    rot_angle: f32,
) -> vec4<f32> {
    var sum_e = 0.0;
    var sum_c = vec3<f32>(0.0);
    let center_l = fx_luma(center_rgb);

    for (var k = 0; k < 4; k = k + 1) {
        let ang = rot_angle + f32(k) * 0.78539816;
        let off = vec2<f32>(cos(ang), sin(ang)) * step_uv;
        let p1 = fx_sample(uv + off);
        let p2 = fx_sample(uv - off);
        let mid = (p1 + p2) * 0.5;

        let lap_rgb = length(mid - center_rgb);
        let lap_lum = abs(fx_luma(mid) - center_l);
        let resp = max(lap_rgb * 0.86, lap_lum * 1.18);

        let d1 = length(p1 - center_rgb);
        let d2 = length(p2 - center_rgb);
        let far_side = select(p2, p1, d1 >= d2);
        let edge_src = eg_pick_vivid(far_side, center_rgb);

        sum_e = sum_e + resp;
        sum_c = sum_c + edge_src * resp;
    }

    let avg_e = sum_e * 0.25;
    let avg_c = select(center_rgb, sum_c / max(sum_e, 1e-4), sum_e > 1e-4);
    return vec4<f32>(avg_c, avg_e);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = vec2<f32>(max(1.0, ctx.px_scale)) / ctx.res;

    // 1px chromatic RGB edge combined with isotropic Scharr luminance edge.
    let c_r = fx_sample(ctx.uv + vec2<f32>(px.x, 0.0));
    let c_l = fx_sample(ctx.uv - vec2<f32>(px.x, 0.0));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, px.y));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, px.y));
    let rgb_gx = length(c_r - c_l) * 0.5;
    let rgb_gy = length(c_d - c_u) * 0.5;
    let color_edge = sqrt(rgb_gx * rgb_gx + rgb_gy * rgb_gy) * 0.78;
    let fine_raw = max(nb.edge * 1.32, color_edge);

    // Pick the most vivid/bright sample along the 1px edge so dark-side pixels inherit the object's hue.
    var core_src = eg_pick_vivid(nb.rgb, eg_pick_vivid(c_r, c_l));
    core_src = eg_pick_vivid(core_src, eg_pick_vivid(c_d, c_u));

    // User parameter modulation (defaults: param_a=0.5, param_b=0.5, param_c=0.5).
    let glow_strength = mix(0.65, 1.45, ctx.param_a);
    let spread_mul = clamp(mix(0.70, 1.40, ctx.param_b) * clamp(ctx.scale, 0.6, 1.8), 0.55, 2.0);
    let base_lift_param = mix(0.72, 1.28, ctx.param_c);

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var pulse_gain = 1.0;
    var halo_breath = 1.0;
    var spark_boost = 0.0;
    var ambient_breath = 1.0;
    var radius_breath = 1.0;
    if (ctx.motion > 0.0001) {
        let aspect = ctx.res.x / max(ctx.res.y, 1.0);
        let p_uv = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
        let t_coord = dot(p_uv, nb.tangent);
        let n_coord = dot(p_uv, nb.normal);
        let flow_n = fx_vnoise2(p_uv * 3.8 + vec2<f32>(1.7, 4.3));

        // Electric current pulses racing smoothly along image contours.
        let w_contour = sin(t_coord * 13.5 + flow_n * 5.0 - ctx.time * 4.5);
        let w_sweep = sin((p_uv.x * 4.8 - p_uv.y * 3.6) + n_coord * 3.2 - ctx.time * 2.5);
        let surge = fx_sstep(0.08, 0.94, 0.5 + 0.5 * w_contour);
        let surge2 = surge * surge;

        // Organic breathing across glowing edges and halos.
        let breath = 0.5 + 0.5 * sin(ctx.time * 2.1 + flow_n * 3.2 + p_uv.x * 2.0 - p_uv.y * 1.4);

        pulse_gain = mix(1.0, 0.38 + 1.42 * surge2 + 0.40 * (0.5 + 0.5 * w_sweep), ctx.motion);
        halo_breath = mix(1.0, 0.42 + 1.25 * breath + 0.55 * surge, ctx.motion);
        spark_boost = ctx.motion * surge2 * 0.55;
        ambient_breath = mix(1.0, 0.85 + 0.30 * breath, ctx.motion);
        radius_breath = 1.0 + 0.22 * ctx.motion * (breath - 0.5);
    }

    // Multi-radius soft bloom halo taps: 3px inner neon bloom + 6px wide atmospheric aura.
    let step_inner = px * (2.9 * spread_mul * radius_breath);
    let step_outer = px * (6.0 * spread_mul * radius_breath);
    let halo_inner = eg_ring_halo(ctx.uv, step_inner, nb.rgb, 0.0);
    let halo_outer = eg_ring_halo(ctx.uv, step_outer, nb.rgb, 0.39269908);

    // Shape crisp 1px edge core + inner/outer halos with clean point-echo & noise rejection.
    let core_mask = fx_sstep(0.030, 0.22, fine_raw);
    let razor_core = fx_sstep(0.080, 0.32, fine_raw);
    let inner_lin = fx_sstep(0.052, 0.33, halo_inner.w);
    let inner_mask = inner_lin * sqrt(max(inner_lin, 0.0));
    let outer_lin = fx_sstep(0.078, 0.40, halo_outer.w);
    let outer_mask = outer_lin * sqrt(max(outer_lin, 0.0));

    // Colorize each scale via Oklab saturation boost + cyan/violet low-chroma fallback.
    let neon_core = eg_neon_color(core_src, nb.normal, ctx.uv, ctx.color_mix, ctx.tint);
    let neon_inner = eg_neon_color(halo_inner.xyz, nb.normal, ctx.uv, ctx.color_mix, ctx.tint);
    let neon_outer = eg_neon_color(halo_outer.xyz, nb.normal, ctx.uv, ctx.color_mix, ctx.tint);

    // Hot filament center on razor-sharp peaks + travelling electric current crests.
    let hot_white = mix(neon_core, vec3<f32>(0.96, 0.99, 1.00), clamp(0.30 * razor_core + spark_boost, 0.0, 0.68));

    // Adaptive shadow-lifted darkened base wallpaper (~35-48%, never crushing into flat black void).
    let base_scale = mix(0.48, 0.36, fx_sstep(0.15, 0.85, ctx.luma)) * base_lift_param;
    let shadow_floor = vec3<f32>(0.015, 0.019, 0.030) * (1.0 - fx_sstep(0.0, 0.38, ctx.luma));
    let base_col = (ctx.rgb * base_scale + shadow_floor) * ambient_breath;

    // Composite multi-radius electroluminescent glow over base wallpaper.
    let core_contrib = hot_white * (core_mask * (1.04 + 0.58 * razor_core) * pulse_gain);
    let inner_contrib = neon_inner * (inner_mask * 0.68 * halo_breath);
    let outer_contrib = neon_outer * (outer_mask * 0.48 * halo_breath);

    let combined = base_col + (core_contrib + inner_contrib + outer_contrib) * glow_strength;
    return fx_soft_shoulder(combined);
}
