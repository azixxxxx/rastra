// MIT - Rastra v2.3.0 FX Mode 92: `pinch` (C-infinity Smooth Optical Gravity-Well Pinch)
// Unified Gaussian-exponential pinch curve r * (1 + k * exp(-2.6 * rn^2)) with zero center shelf,
// zero outer seam, mirrored UV continuation, and luminance-gated glass optics (<= 3 mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let aspect_v = vec2<f32>(aspect, 1.0);

    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    var center = vec2<f32>(0.5, 0.5);
    var k = 0.56 + 0.88 * ctx.param_a;
    if (has_motion) {
        let orbit = vec2<f32>(sin(phase * 1.15) * 0.14, cos(phase * 0.85) * 0.10) * ctx.motion;
        center = center + orbit;
        k = k * (1.0 + 0.36 * sin(phase * 1.45) * ctx.motion);
    }

    let radius = clamp((0.56 + 0.28 * ctx.param_b) * clamp(ctx.scale, 0.5, 1.8), 0.32, 1.05);
    let delta = (ctx.uv - center) * aspect_v;
    let r = length(delta);
    let dir = fx_norm_safe(delta, vec2<f32>(1.0, 0.0));

    // Unified C-infinity smooth pinch curve: zero center shelf, zero outer ring kink.
    let rn = r / max(radius, 0.001);
    let falloff = exp(-2.6 * rn * rn);
    let r_src = r * (1.0 + k * falloff);

    let uv_warped = fx_mirror_uv(center + (dir * r_src) / aspect_v);

    // Mid-slope radial chromatic dispersion (peaks where curvature bends strongest, 0 at center & outer edge).
    let slope = clamp(k * rn * 2.1 * falloff, 0.0, 1.0);
    let disp_amt = (0.0038 + 0.0075 * ctx.param_c + 0.011 * ctx.chroma) * slope;
    let disp_uv = (dir * disp_amt) / aspect_v;

    // 3 mode taps total.
    let col_r = fx_sample(fx_mirror_uv(uv_warped + disp_uv)).r;
    let col_g = fx_sample(uv_warped).g;
    let col_b = fx_sample(fx_mirror_uv(uv_warped - disp_uv)).b;
    var col = vec3<f32>(col_r, col_g, col_b);

    // Subtle concave optical sheen gated by scene luminance so dark skies stay crisp black.
    let tilt = slope * 0.58;
    let n3 = normalize(vec3<f32>(-dir.x * tilt, -dir.y * tilt, 1.0));
    let h1 = normalize(vec3<f32>(-0.46, -0.56, 1.68));
    let ndh = max(dot(n3, h1), 0.0);
    let ndh2 = ndh * ndh;
    let ndh4 = ndh2 * ndh2;
    let ndh16 = ndh4 * ndh4 * ndh4 * ndh4;
    let om = clamp(1.0 - n3.z, 0.0, 1.0);
    let rim = om * om * falloff;

    let col_lum = fx_luma(col);
    let sheen_gate = 0.14 + 0.86 * fx_sstep(0.06, 0.55, col_lum);
    let sheen_strength = (0.08 + 0.14 * ctx.param_c) * sheen_gate;
    let sheen_tint = mix(vec3<f32>(0.90, 0.96, 1.0), mix(vec3<f32>(1.0), ctx.tint, 0.45), 0.5);
    let well_depth = 1.0 - 0.05 * falloff * fx_sstep(0.05, 0.45, col_lum);

    col = fx_soft_shoulder(col * well_depth + sheen_tint * ((ndh16 * 0.55 + rim * 0.35) * sheen_strength * slope));
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
