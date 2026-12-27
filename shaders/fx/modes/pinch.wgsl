// MIT - Rastra v2.3.0 FX Mode 92: `pinch` (Optical Gravity-Well Pinch Lens)
fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let aspect_v = vec2<f32>(aspect, 1.0);

    var center = vec2<f32>(0.5, 0.5);
    var strength = 0.85 + 1.35 * ctx.param_a;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let orbit = vec2<f32>(sin(phase * 1.15) * 0.15, cos(phase * 0.85) * 0.11) * ctx.motion;
        center = center + orbit;
        strength = strength * (1.0 + 0.34 * sin(phase * 1.45) * ctx.motion);
    }

    let radius = clamp((0.64 + 0.26 * ctx.param_b) * clamp(ctx.scale, 0.5, 1.8), 0.35, 1.15);

    let delta = (ctx.uv - center) * aspect_v;
    let r = length(delta);
    let dir = fx_norm_safe(delta, vec2<f32>(1.0, 0.0));

    let rn = clamp(r / max(radius, 0.001), 0.0, 1.0);

    // Smooth gravity-well pinch power curve with finite optical core slope (zero center singularity)
    // and smooth border fade back to identity (zero black borders or edge stretching).
    let lens_env = 1.0 - fx_sstep(0.0, 1.0, rn * rn);
    let edge_dist = min(min(ctx.uv.x, 1.0 - ctx.uv.x), min(ctx.uv.y, 1.0 - ctx.uv.y));
    let border_safe = fx_sstep(0.0, 0.14, edge_dist);

    let rn_pow = fx_pow_safe(rn, 1.0 / (1.0 + max(strength, 0.05)));
    let rn_core = min(rn * (1.0 + strength * 1.15), 1.0);
    let core_blend = fx_sstep(0.0, 0.14, rn);
    let r_pinch = mix(rn_core, rn_pow, core_blend) * radius;

    let radial_shift = (r_pinch - r) * lens_env * border_safe;
    let r_warped = r + radial_shift;

    let uv_warped = clamp(center + (dir * r_warped) / aspect_v, vec2<f32>(0.0), vec2<f32>(1.0));

    // Subtle optical radial chromatic dispersion concentrated on high-curvature pinch slopes.
    let slope = clamp(abs(radial_shift) / max(radius, 0.001) * 3.4, 0.0, 1.0);
    let disp_amt = (0.0045 + 0.0085 * ctx.param_c + 0.012 * ctx.chroma) * slope * border_safe;
    let disp_uv = (dir * disp_amt) / aspect_v;

    let col_r = fx_sample(uv_warped + disp_uv).r;
    let col_g = fx_sample(uv_warped).g;
    let col_b = fx_sample(uv_warped - disp_uv).b;
    var col = vec3<f32>(col_r, col_g, col_b);

    // Gentle concave glass / gravitational-lens specular sheen and subtle well depth.
    let tilt = slope * 0.62 * lens_env;
    let n3 = normalize(vec3<f32>(-dir.x * tilt, -dir.y * tilt, 1.0));
    let l1 = normalize(vec3<f32>(-0.48, -0.58, 0.66));
    let l2 = normalize(vec3<f32>(0.42, 0.50, 0.75));
    let v3 = vec3<f32>(0.0, 0.0, 1.0);
    let h1 = normalize(l1 + v3);
    let h2 = normalize(l2 + v3);

    let spec1 = fx_pow_safe(max(dot(n3, h1), 0.0), 24.0);
    let spec2 = fx_pow_safe(max(dot(n3, h2), 0.0), 16.0);
    let rim = fx_pow_safe(1.0 - max(n3.z, 0.0), 1.8) * lens_env;

    let well_depth = 1.0 - 0.08 * (1.0 - fx_sstep(0.0, 0.50, rn)) * lens_env;
    let sheen_strength = 0.18 + 0.20 * ctx.param_c;
    let sheen_tint = mix(vec3<f32>(0.88, 0.94, 1.0), mix(vec3<f32>(1.0), ctx.tint, 0.45), 0.5);
    let sheen = sheen_tint * ((spec1 * 0.52 + spec2 * 0.20 + rim * 0.26) * sheen_strength * slope);

    col = fx_soft_shoulder(col * well_depth + sheen);
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
