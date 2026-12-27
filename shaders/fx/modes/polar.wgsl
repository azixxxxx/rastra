// MIT - Rastra v2.3.0 FX Mode 93: `polar` (Bold Little-Planet Stereographic Polar Warp)
// Aspect-corrected stereographic projection with bold ~0.56 base zoom, seamless fx_mirror_uv,
// tight 3-tap singularity-free pole cap, and smooth azimuth/horizon motion (<= 4 mode taps).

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

    // Bit-exact static when ctx.motion == 0.0; smooth azimuth rotation + horizon breathing when active.
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let az_spin = select(0.0, phase * 0.09 * ctx.motion, has_motion);
    let zoom_breathe = select(0.0, sin(phase * 0.90) * 0.055 * ctx.motion, has_motion);

    // Bold default framing (~0.56 base zoom) so the stereographic planet fills the frame gracefully.
    let base_zoom = clamp(0.56 * clamp(ctx.scale, 0.4, 2.5) * (0.72 + 0.56 * ctx.param_a) + zoom_breathe, 0.22, 1.15);
    let curve = 0.82 + 0.36 * ctx.param_b;
    let az_base = (ctx.param_c - 0.5) * 0.5 + 0.25;

    let lat_n = (2.0 / FX_PI) * atan(r / base_zoom);
    let lat_shaped = fx_pow_safe(clamp(lat_n, 0.0, 1.0), curve);
    let v_coord = clamp(1.0 - lat_shaped * 1.02, 0.001, 0.999);

    let theta = fx_atan2_safe(p.y, p.x);
    let a = fract((theta + FX_PI) / FX_TAU + az_base + az_spin);
    let u_coord = fx_polar_mirror_u(a);
    let polar_uv = fx_mirror_uv(vec2<f32>(u_coord, v_coord));

    // Tap 1: main stereographic lookup.
    var col = fx_sample_rgb(polar_uv, ctx.chroma);

    // Tight 3-tap azimuth-independent pole cap (total <= 4 mode taps at default chroma).
    let pole_w = 1.0 - fx_sstep(0.0, 0.060, r);
    if (pole_w > 0.0001) {
        let v_pole = clamp(mix(v_coord, 0.978, pole_w * 0.55), 0.001, 0.999);
        let p0 = fx_sample(fx_mirror_uv(vec2<f32>(0.1667, v_pole)));
        let p1 = fx_sample(fx_mirror_uv(vec2<f32>(0.5000, v_pole)));
        let p2 = fx_sample(fx_mirror_uv(vec2<f32>(0.8333, v_pole)));
        let pole_avg = (p0 + p1 + p2) * 0.33333334;
        col = mix(col, pole_avg, pole_w * pole_w);
    }

    let lum = fx_luma(col);
    let hi_boost = fx_sstep(0.68, 0.96, lum) * 0.12;
    col = fx_soft_shoulder(col * (1.0 + hi_boost));

    let outer_vig = 1.0 - 0.14 * fx_sstep(0.64, 1.18, r);
    let core_depth = 0.95 + 0.05 * fx_sstep(0.0, 0.14, r);
    col = col * (outer_vig * core_depth);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
