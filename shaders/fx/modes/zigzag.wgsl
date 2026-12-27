// MIT - Rastra v2.3.0 FX Mode 99: `zigzag` (Pleated Art-Deco Crystal ZigZag Refraction)

fn zigzag_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    let m = abs(vec2<f32>(1.0) - fract(uv * 0.5) * 2.0);
    return clamp(vec2<f32>(1.0) - m, vec2<f32>(0.0005), vec2<f32>(0.9995));
}

fn zigzag_smooth_tri(x: f32) -> f32 {
    let f = fract(x) * 2.0 - 1.0;
    let t = 1.0 - sqrt(f * f + 0.015);
    return t * 2.0 - 1.0;
}

fn zigzag_smooth_tri_deriv(x: f32) -> f32 {
    let f = fract(x) * 2.0 - 1.0;
    return -4.0 * f * inverseSqrt(f * f + 0.015);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let m_amt = select(0.0, clamp(ctx.motion, 0.0, 1.0), ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let center = vec2<f32>(
        0.5 + sin(phase * 0.37) * 0.035 * m_amt,
        0.5 + cos(phase * 0.29) * 0.025 * m_amt
    );
    let delta = ctx.uv - center;
    let p = vec2<f32>(delta.x * aspect, delta.y);
    let r = sqrt(dot(p, p) + 1e-6);
    let dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));
    let tang = vec2<f32>(-dir.y, dir.x);
    let angle = fx_atan2_safe(p.y, p.x);

    let ridge_freq = mix(4.5, 11.5, clamp(ctx.scale, 0.0, 1.0)) * mix(0.85, 1.25, clamp(ctx.density, 0.0, 1.0));
    let strength = mix(0.024, 0.078, clamp(ctx.param_a, 0.0, 1.0));
    let chevron_mix = mix(0.28, 0.62, clamp(ctx.param_b, 0.0, 1.0));

    // Smooth concentric radial decay so frame corners remain artifact-free
    let r_norm = clamp(r / (0.62 * max(aspect, 1.0)), 0.0, 1.0);
    let env = fx_sstep(1.0, 0.08, r_norm) * fx_sstep(0.0, 0.045, r);

    // Primary concentric pleated triangle wave + secondary chevron angular folds
    let radial_coord = r * ridge_freq - phase * 0.65 * m_amt;
    let pleat_val = zigzag_smooth_tri(radial_coord);
    let pleat_slope = zigzag_smooth_tri_deriv(radial_coord);

    let chevron_coord = (p.x * 0.72 + abs(p.y) * 0.68) * ridge_freq * 0.85 - phase * 0.42 * m_amt;
    let chev_val = zigzag_smooth_tri(chevron_coord);
    let chev_slope = zigzag_smooth_tri_deriv(chevron_coord);

    let twist_wave = sin(angle * 4.0 + r * 8.0 - phase * 0.55 * m_amt) * 0.22;
    let disp_rad = (pleat_val * (1.0 - chevron_mix * 0.45) + chev_val * chevron_mix * 0.45) * strength * env;
    let disp_tan = (pleat_slope * 0.18 + twist_wave) * strength * 0.72 * env;

    let offset_p = dir * disp_rad + tang * disp_tan;
    let offset_uv = vec2<f32>(offset_p.x / max(aspect, 1.0), offset_p.y);

    // Optical glass chromatic prism dispersion along steep zigzag fold ridges
    let slope_mag = clamp((abs(pleat_slope) * 0.65 + abs(chev_slope) * 0.35) * 0.25, 0.0, 1.0) * env;
    let prism_amt = (0.0038 + 0.0065 * clamp(ctx.chroma, 0.0, 1.0)) * (0.45 + 0.55 * slope_mag);
    let prism_dir = vec2<f32>(dir.x / max(aspect, 1.0), dir.y) * prism_amt;

    let uv_base = zigzag_mirror_uv(ctx.uv + offset_uv);
    let uv_r = zigzag_mirror_uv(ctx.uv + offset_uv + prism_dir);
    let uv_b = zigzag_mirror_uv(ctx.uv + offset_uv - prism_dir);

    let c_r = fx_sample(uv_r).r;
    let c_g = fx_sample(uv_base).g;
    let c_b = fx_sample(uv_b).b;
    var col = vec3<f32>(c_r, c_g, c_b);

    // Pleated crystal glass specular highlight & bevel contrast along ridges
    let ridge_sharp = fx_pow_safe(clamp(1.0 - abs(pleat_val), 0.0, 1.0), 3.0) * env;
    let facet_shade = clamp(pleat_slope * 0.08 + chev_slope * 0.05, -0.14, 0.14) * env;
    let spec_tint = mix(vec3<f32>(0.92, 0.96, 1.0), max(ctx.tint, vec3<f32>(0.65, 0.72, 0.85)), 0.35);

    col = col * (1.0 + facet_shade) + spec_tint * (ridge_sharp * (0.095 + 0.08 * clamp(ctx.param_c, 0.0, 1.0)));

    // Preserve vivid highlight rolloff without crushing dark scenes
    let luma_out = fx_luma(col);
    let knee = luma_out / (1.0 + 0.18 * luma_out);
    let scale_l = knee / max(luma_out, 1e-5);
    col = select(col, col * scale_l, luma_out > 0.85);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
