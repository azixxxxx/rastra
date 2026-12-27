// MIT - Rastra v2.3.0 FX Mode 93: `polar` (Little-Planet Stereographic Polar Warp)
// Aspect-corrected stereographic polar coordinates with seamless horizontal mirror-wrap,
// singularity-free pole blending, crisp highlight preservation, and smart azimuth/horizon motion.

fn fx_polar_mirror_u(a: f32) -> f32 {
    let w = fract(a);
    let m = 1.0 - abs(w * 2.0 - 1.0);
    return clamp(m, 0.001, 0.999);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let c = ctx.uv - vec2<f32>(0.5, 0.5);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = vec2<f32>(c.x * aspect, c.y);
    let r = length(p);

    // Smart motion: bit-exact static when ctx.motion == 0.0; smooth azimuth rotation + horizon breathing when active.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let az_spin = select(0.0, phase * 0.075 * ctx.motion, ctx.motion > 0.0001);
    let zoom_breathe = select(0.0, sin(phase * 0.85) * 0.045 * ctx.motion, ctx.motion > 0.0001);

    // Parameter mapping with balanced defaults (param_a/b/c = 0.5, scale = 1.0).
    let base_zoom = clamp(0.38 * clamp(ctx.scale, 0.4, 2.5) * (0.72 + 0.56 * ctx.param_a) + zoom_breathe, 0.16, 0.90);
    let curve = 0.82 + 0.36 * ctx.param_b;
    let az_base = (ctx.param_c - 0.5) * 0.5 + 0.25;

    // Stereographic radial mapping: bottom of source (v=1) at center pole, top of source (v=0) at outer sky.
    let lat_n = (2.0 / FX_PI) * atan(r / base_zoom);
    let lat_shaped = fx_pow_safe(clamp(lat_n, 0.0, 1.0), curve);
    let v_coord = clamp(1.0 - lat_shaped * 1.15, 0.001, 0.999);

    // Seamless 0/360 degree mirror-wrap on azimuth.
    let theta = fx_atan2_safe(p.y, p.x);
    let a = fract((theta + FX_PI) / FX_TAU + az_base + az_spin);
    let u_coord = fx_polar_mirror_u(a);
    let polar_uv = vec2<f32>(u_coord, v_coord);

    var col = fx_sample_rgb(polar_uv, ctx.chroma);

    // Smooth center singularity blending: azimuth-independent 4-tap pole cap eliminates pinch artifacts completely.
    let pole_w = 1.0 - fx_sstep(0.0, 0.095, r);
    if (pole_w > 0.0001) {
        let v_pole = clamp(mix(v_coord, 0.975, pole_w * 0.55), 0.001, 0.999);
        let p0 = fx_sample(vec2<f32>(0.125, v_pole));
        let p1 = fx_sample(vec2<f32>(0.375, v_pole));
        let p2 = fx_sample(vec2<f32>(0.625, v_pole));
        let p3 = fx_sample(vec2<f32>(0.875, v_pole));
        let pole_avg = (p0 + p1 + p2 + p3) * 0.25;
        col = mix(col, pole_avg, pole_w * pole_w);
    }

    // Preserve crisp highlights with gentle optical shoulder.
    let lum = fx_luma(col);
    let hi_boost = fx_sstep(0.68, 0.96, lum) * 0.14;
    col = fx_soft_shoulder(col * (1.0 + hi_boost));

    // Subtle stereographic spherical depth vignette (horizon-bright, gentle outer & nadir falloff).
    let outer_vig = 1.0 - 0.18 * fx_sstep(0.56, 1.12, r);
    let core_depth = 0.94 + 0.06 * fx_sstep(0.0, 0.16, r);
    col = col * (outer_vig * core_depth);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
