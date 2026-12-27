// MIT - Rastra v2.3.0 FX Mode 70: `edge_glow` (Crisp Neon Filament Contours & Halo)
// Cut 29 -> 9 mode taps: 5-point fine chromatic cross + 4-tap opposing-pair halo + 1 outward
// filament radiance tap, composited with `fx_overlay_composite` and adaptive `bg_keep`.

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

    let target_l = clamp(0.75 + lab.x * 0.17, 0.72, 0.92);
    let target_c = clamp(0.18 + ch * 0.92, 0.18, 0.30);
    let vivid = fx_oklab_to_srgb(vec3<f32>(target_l, ab_dir.x * target_c, ab_dir.y * target_c));

    // Electric ice-cyan / violet fallback for neutral white/grey edges.
    let electric_cyan = vec3<f32>(0.10, 0.95, 1.00);
    let electric_violet = vec3<f32>(0.74, 0.28, 1.00);
    let fb_t = clamp(
        0.5 + 0.32 * dot(normal, vec2<f32>(0.70710678, 0.70710678))
            + 0.20 * sin((uv.x * 2.4 + uv.y * 1.6) * FX_PI),
        0.0,
        1.0
    );
    let fallback = fx_mix_oklab(electric_cyan, electric_violet, fb_t);
    let chroma_w = fx_sstep(0.022, 0.095, ch);
    let local_neon = fx_mix_oklab(fallback, vivid, chroma_w);

    let tint_neon = clamp(tint * 1.15 + vec3<f32>(0.04, 0.08, 0.12), vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(tint_neon, local_neon, clamp(color_mix, 0.0, 1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = vec2<f32>(max(1.0, ctx.px_scale)) / ctx.res;

    // 1. 4 fine axial taps + reused ctx.rgb (5-point chromatic + luma cross).
    let c_r = fx_sample(ctx.uv + vec2<f32>(px.x, 0.0));
    let c_l = fx_sample(ctx.uv - vec2<f32>(px.x, 0.0));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, px.y));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, px.y));

    let l_r = fx_luma(c_r);
    let l_l = fx_luma(c_l);
    let l_d = fx_luma(c_d);
    let l_u = fx_luma(c_u);

    let lum_grad = vec2<f32>(l_r - l_l, l_d - l_u) * 0.5;
    let rgb_gx = length(c_r - c_l) * 0.5;
    let rgb_gy = length(c_d - c_u) * 0.5;
    let color_edge = sqrt(rgb_gx * rgb_gx + rgb_gy * rgb_gy) * 0.82;
    let fine_raw = max(length(lum_grad) * 1.45, color_edge);

    let normal = fx_norm_safe(lum_grad, vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);

    var core_src = eg_pick_vivid(ctx.rgb, eg_pick_vivid(c_r, c_l));
    core_src = eg_pick_vivid(core_src, eg_pick_vivid(c_d, c_u));

    let glow_strength = mix(0.70, 1.48, ctx.param_a);
    let spread_mul = clamp(mix(0.75, 1.40, ctx.param_b) * clamp(ctx.scale, 0.6, 1.8), 0.55, 2.0);
    let base_lift_param = mix(0.78, 1.18, ctx.param_c);

    // Smart image-aware contour current pulse (bit-exact static when ctx.motion == 0.0).
    var pulse_gain = 1.0;
    var halo_breath = 1.0;
    var spark_boost = 0.0;
    var radius_breath = 1.0;
    var ambient_breath = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let aspect = ctx.res.x / max(ctx.res.y, 1.0);
        let p_uv = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
        let t_coord = dot(p_uv, tangent);
        let n_coord = dot(p_uv, normal);
        let flow_n = fx_vnoise2(p_uv * 3.6 + vec2<f32>(1.7, 4.3));

        let w_contour = sin(t_coord * 13.5 + flow_n * 4.8 - phase * 4.4);
        let w_sweep = sin((p_uv.x * 4.6 - p_uv.y * 3.4) + n_coord * 3.0 - phase * 2.4);
        let surge = fx_sstep(0.08, 0.92, 0.5 + 0.5 * w_contour);
        let surge2 = surge * surge;
        let breath = 0.5 + 0.5 * sin(phase * 2.1 + flow_n * 3.0 + p_uv.x * 2.0 - p_uv.y * 1.4);

        pulse_gain = mix(1.0, 0.35 + 1.55 * surge2 + 0.45 * (0.5 + 0.5 * w_sweep), ctx.motion);
        halo_breath = mix(1.0, 0.32 + 1.50 * breath + 0.65 * surge, ctx.motion);
        spark_boost = ctx.motion * surge2 * 0.62;
        radius_breath = 1.0 + 0.28 * ctx.motion * (breath - 0.5);
        ambient_breath = mix(1.0, 0.78 + 0.44 * breath, ctx.motion);
    }

    // 2. 4-tap opposing-pair diagonal halo (cancels on flat skies & smooth gradients).
    let d_halo = px * (5.2 * spread_mul * radius_breath * 0.70710678);
    let h_tl = fx_sample(ctx.uv + vec2<f32>(-d_halo.x, -d_halo.y));
    let h_br = fx_sample(ctx.uv + vec2<f32>(d_halo.x, d_halo.y));
    let h_tr = fx_sample(ctx.uv + vec2<f32>(d_halo.x, -d_halo.y));
    let h_bl = fx_sample(ctx.uv + vec2<f32>(-d_halo.x, d_halo.y));

    let mid_a = (h_tl + h_br) * 0.5;
    let mid_b = (h_tr + h_bl) * 0.5;
    let resp_a = max(length(mid_a - ctx.rgb) * 0.88, abs(fx_luma(mid_a) - ctx.luma) * 1.20);
    let resp_b = max(length(mid_b - ctx.rgb) * 0.88, abs(fx_luma(mid_b) - ctx.luma) * 1.20);
    let halo_raw = (resp_a + resp_b) * 0.5;

    let far_a = select(h_br, h_tl, length(h_tl - ctx.rgb) >= length(h_br - ctx.rgb));
    let far_b = select(h_bl, h_tr, length(h_tr - ctx.rgb) >= length(h_bl - ctx.rgb));
    let halo_src = eg_pick_vivid(far_a, far_b);

    // 3. 1 directional outward filament ray tap along contour normal (total = 9 mode taps!).
    let ray_sample = fx_sample(ctx.uv + normal * (px * (6.8 * spread_mul)));
    let ray_resp = max(length(ray_sample - ctx.rgb) * 0.72, abs(fx_luma(ray_sample) - ctx.luma));

    let mean_luma = (
        ctx.luma * 2.0 + l_r + l_l + l_d + l_u
        + (fx_luma(h_tl) + fx_luma(h_br) + fx_luma(h_tr) + fx_luma(h_bl)) * 0.5
    ) * 0.125;

    // Razor core filament + silky halo masks.
    let core_mask = fx_sstep(0.032, 0.20, fine_raw);
    let razor_core = fx_sstep(0.075, 0.30, fine_raw);
    let halo_lin = fx_sstep(0.042, 0.30, halo_raw * 0.85 + ray_resp * 0.32);
    let halo_mask = halo_lin * sqrt(max(halo_lin, 0.0));

    let neon_core = eg_neon_color(core_src, normal, ctx.uv, ctx.color_mix, ctx.tint);
    let neon_halo = eg_neon_color(halo_src, normal, ctx.uv, ctx.color_mix, ctx.tint);

    // On bright skies, keep sky luminous & airy (never muddy grey) while crisp edges pop cleanly.
    let hi_key = fx_sstep(0.46, 0.84, mean_luma);
    let hot_white = mix(neon_core, vec3<f32>(0.97, 0.99, 1.00), clamp(0.38 * razor_core + spark_boost, 0.0, 0.74));
    let bright_ink = fx_mix_oklab(neon_core * 0.52, vec3<f32>(0.05, 0.14, 0.28), 0.42);
    let core_rgb = mix(hot_white, bright_ink, hi_key * 0.72);

    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let bright_base = mix(adapted, ctx.rgb, hi_key * 0.78);
    let bg_keep = clamp(mix(0.34, 0.96, hi_key) * mix(base_lift_param, 1.0, hi_key * 0.75), 0.26, 0.98);

    let halo_glow = neon_halo * (halo_mask * 0.78 * halo_breath * glow_strength * (1.0 - 0.55 * hi_key));
    let comp = fx_overlay_composite(
        bright_base * ambient_breath,
        clamp(core_mask * (0.98 + 0.35 * razor_core) * pulse_gain, 0.0, 1.0),
        core_rgb,
        halo_glow,
        bg_keep
    );

    // Extra luminous core peak lift + soft outer neon aura for dark-scene authority.
    let peak_add = (hot_white * (razor_core * 0.56 * pulse_gain) + neon_halo * (halo_mask * 0.34 * halo_breath))
        * (glow_strength * (1.0 - 0.70 * hi_key));
    return fx_soft_shoulder(comp + peak_add);
}
