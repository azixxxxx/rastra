// MIT - Rastra v2.3.0 FX Mode 98: `twirl` (Hypnotic Liquid Vortex Twirl)
// Aspect-corrected smooth radial vortex with quadratic falloff, center stabilization,
// seamless fx_mirror_uv border safety, and unified 3-tap tangential AA + glass dispersion (<= 3 mode taps).

fn twirl_rotate_uv(center: vec2<f32>, p: vec2<f32>, angle: f32, inv_aspect: f32) -> vec2<f32> {
    let ca = cos(angle);
    let sa = sin(angle);
    let pr = vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
    return fx_mirror_uv(center + vec2<f32>(pr.x * inv_aspect, pr.y));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 1e-4);

    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Smooth harmonic center orbit and twist breathing (strictly 0.0 when static).
    let orbit = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(ph * 0.90) * 0.042, (1.0 - cos(ph * 0.68)) * 0.028) * ctx.motion,
        has_motion
    );
    let center = vec2<f32>(0.5, 0.5) + orbit;

    let d_uv = ctx.uv - center;
    let p = vec2<f32>(d_uv.x * aspect, d_uv.y);
    let r = length(p);

    // Smooth generous vortex radius with seamless mirror-UV safety at extreme settings.
    let r_pulse = select(1.0, 1.0 + sin(ph * 0.75) * 0.06 * ctx.motion, has_motion);
    let radius = clamp((0.72 + (ctx.param_b - 0.5) * 0.26) * ctx.scale, 0.34, 0.88) * r_pulse;

    // Anti-aliased center stabilization: zero radial derivative at r = 0.
    let r_aa = sqrt(r * r + 0.00035);
    let r_norm = clamp(r_aa / max(radius, 1e-4), 0.0, 1.0);
    let u = 1.0 - r_norm;

    let edge_margin = min(min(ctx.uv.x, 1.0 - ctx.uv.x), min(ctx.uv.y, 1.0 - ctx.uv.y));
    let edge_guard = fx_sstep(0.0, 0.055, edge_margin);
    let falloff = u * u * edge_guard;

    let base_strength = 4.2 + ctx.param_a * 4.2;
    let breathe = select(
        0.0,
        (sin(ph * 1.25) * 1.45 + sin(ph * 0.58 + 0.8) * 0.55) * ctx.motion,
        has_motion
    );
    let spiral_ripple = select(
        0.0,
        sin(r_norm * 11.0 - ph * 2.4) * 0.26 * ctx.motion,
        has_motion
    );
    let angle = (base_strength + breathe + spiral_ripple) * falloff;

    // Tangential shear envelope (peaks in mid-swirl, 0 at center and outer boundary).
    let shear = clamp(falloff * (1.0 - falloff) * 4.0, 0.0, 1.0);

    // Unified 3-tap tangential AA + liquid-glass prism dispersion (3 mode taps total!).
    let span = (0.020 + 0.036 * ctx.param_c + 0.052 * ctx.chroma) * max(ctx.px_scale, 0.75) * shear;
    let uv_c = twirl_rotate_uv(center, p, angle, inv_aspect);
    let uv_p = twirl_rotate_uv(center, p, angle + span, inv_aspect);
    let uv_m = twirl_rotate_uv(center, p, angle - span, inv_aspect);

    let col_c = fx_sample(uv_c);
    let col_p = fx_sample(uv_p);
    let col_m = fx_sample(uv_m);

    let aa_col = col_c * 0.56 + (col_p + col_m) * 0.22;
    let disp_mix = clamp(0.42 + 0.34 * ctx.param_c + 0.24 * ctx.chroma, 0.0, 0.88);
    let glass_col = vec3<f32>(
        mix(aa_col.r, col_p.r, disp_mix),
        aa_col.g,
        mix(aa_col.b, col_m.b, disp_mix)
    );

    // Subtle tangential liquid sheen derived from local swirl contrast & polar phase.
    let theta = fx_atan2_safe(p.y, p.x);
    let swirl_band = 0.5 + 0.5 * sin(theta * 2.0 + angle * 1.35);
    let lum_diff = abs(fx_luma(col_p) - fx_luma(col_m));
    let sheen_mask = shear * (0.28 + 0.72 * swirl_band) * (0.22 + 1.35 * lum_diff);
    let sheen_tint = mix(vec3<f32>(0.90, 0.96, 1.0), mix(vec3<f32>(1.0), ctx.tint, 0.45), ctx.color_mix);
    let sheen_gain = (0.07 + 0.13 * ctx.param_c) * sheen_mask;

    let out_col = fx_soft_shoulder(glass_col + sheen_tint * sheen_gain);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
