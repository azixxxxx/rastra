// MIT - Rastra v2.3.0 FX Mode 94: `ripple`
// Liquid concentric water-surface ripple refraction with analytical normal derivatives,
// Snell-like chromatic dispersion, and wave-crest caustic highlights.

struct RippleWave {
    height: f32,
    grad: vec2<f32>,
    crest: f32,
};

fn ripple_eval_ring(
    p_aspect: vec2<f32>,
    center_uv: vec2<f32>,
    aspect: f32,
    amp: f32,
    freq: f32,
    damp: f32,
    phase: f32,
    phase_offset: f32,
) -> RippleWave {
    let d = p_aspect - vec2<f32>(center_uv.x * aspect, center_uv.y);
    let r = sqrt(dot(d, d) + 0.000064);
    let inv_r = 1.0 / r;
    let dir = d * inv_r;

    let env = amp * exp(-damp * r);
    let u = freq * r - phase + phase_offset;
    let s1 = sin(u);
    let c1 = cos(u);
    let s2 = sin(u * 2.0);
    let c2 = cos(u * 2.0);

    // Stokes-like asymmetric profile: sharper liquid crests, smoother troughs.
    let wave = s1 + 0.16 * s2;
    let dwave_du = c1 + 0.32 * c2;

    let h = env * wave;
    let dh_dr = env * (freq * dwave_du - damp * wave);
    let crest = max(h, 0.0) * (0.45 + 0.55 * max(c1 * c1, 0.0));

    return RippleWave(h, dir * dh_dr, crest);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // 100% bit-exact static when ctx.motion == 0.0; smooth outward propagation when > 0.0.
    let motion_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_phase = motion_phase * (2.6 + 1.4 * ctx.motion);

    // Scale & user parameters.
    let freq_scale = clamp(0.70 + 0.72 * ctx.param_a, 0.45, 1.90) / clamp(ctx.scale, 0.35, 2.5);
    let refr_strength = (0.015 + 0.018 * ctx.param_b) * clamp(0.85 + 0.30 * ctx.px_scale, 0.85, 1.45);
    let caustic_gain = 0.22 + 0.28 * ctx.param_c;

    // Multi-center concentric ripple field (5 balanced drop centers).
    let w0 = ripple_eval_ring(
        p_aspect, vec2<f32>(0.50, 0.50), aspect,
        1.00, 34.0 * freq_scale, 1.45, wave_phase * 1.00, 0.85
    );
    let w1 = ripple_eval_ring(
        p_aspect, vec2<f32>(0.23, 0.30), aspect,
        0.65, 42.0 * freq_scale, 1.95, wave_phase * 1.18, 2.30
    );
    let w2 = ripple_eval_ring(
        p_aspect, vec2<f32>(0.77, 0.68), aspect,
        0.64, 40.0 * freq_scale, 1.90, wave_phase * 1.12, 4.15
    );
    let w3 = ripple_eval_ring(
        p_aspect, vec2<f32>(0.76, 0.26), aspect,
        0.46, 48.0 * freq_scale, 2.35, wave_phase * 1.32, 1.40
    );
    let w4 = ripple_eval_ring(
        p_aspect, vec2<f32>(0.25, 0.74), aspect,
        0.45, 46.0 * freq_scale, 2.30, wave_phase * 1.26, 5.20
    );

    let total_h = w0.height + w1.height + w2.height + w3.height + w4.height;
    let total_grad = w0.grad + w1.grad + w2.grad + w3.grad + w4.grad;
    let total_crest = w0.crest + w1.crest + w2.crest + w3.crest + w4.crest;

    // Analytical 3D water surface normal from exact (dH/dx, dH/dy).
    let slope_scale = 0.0135 * (0.75 + 0.55 * ctx.param_b);
    let n_raw = vec3<f32>(-total_grad.x * slope_scale, -total_grad.y * slope_scale, 1.0);
    let normal = normalize(n_raw);

    // Snell-like refraction UV offset converted back to isotropic UV space.
    let inv_aspect = 1.0 / max(aspect, 0.001);
    let refr_dir = normal.xy / max(normal.z, 0.35);
    let refr_uv = vec2<f32>(refr_dir.x * inv_aspect, refr_dir.y) * refr_strength;

    // Faint chromatic dispersion on steep slopes (red bends less, blue bends more).
    let slope_mag = clamp(length(normal.xy), 0.0, 1.0);
    let disp = (0.12 + 0.22 * ctx.chroma + 0.06 * ctx.param_c) * (0.50 + 0.50 * slope_mag);
    let uv_r = ctx.uv + refr_uv * (1.0 - disp);
    let uv_g = ctx.uv + refr_uv;
    let uv_b = ctx.uv + refr_uv * (1.0 + disp);

    let refr_col = vec3<f32>(
        fx_sample(uv_r).r,
        fx_sample(uv_g).g,
        fx_sample(uv_b).b
    );

    // Subtle 3D water relief shading (crisp wave crests, soft troughs).
    let crest_norm = clamp(total_crest * 0.68, 0.0, 1.0);
    let trough_norm = clamp(-total_h * 0.42, 0.0, 1.0);
    let caustic_sharp = fx_pow_safe(crest_norm, 3.0) * (0.45 + 0.55 * fx_sstep(0.06, 0.46, slope_mag));

    // Crisp glassy specular highlight along steep wave crests.
    let light_dir = normalize(vec3<f32>(-0.38, -0.56, 0.74));
    let half_vec = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let ndh = max(dot(normal, half_vec), 0.0);
    let spec_tight = fx_pow_safe(ndh, 76.0);
    let spec_broad = fx_pow_safe(ndh, 16.0) * 0.09;
    let fresnel = fx_pow_safe(clamp(1.0 - normal.z, 0.0, 1.0), 2.4);

    // Blend caustics & specular with refracted palette so image stays bright, vivid, and glassy.
    let refr_luma = fx_luma(refr_col);
    let caustic_tint = mix(vec3<f32>(0.88, 0.96, 1.0), clamp(refr_col * 1.28 + vec3<f32>(0.12), vec3<f32>(0.0), vec3<f32>(1.0)), 0.50);
    let relief = 1.0 + crest_norm * 0.09 - trough_norm * 0.04;
    let caustics = caustic_tint * (caustic_sharp * caustic_gain * (0.30 + 0.70 * refr_luma));
    let specular = vec3<f32>(0.94, 0.98, 1.0) * ((spec_tight * 0.34 + spec_broad * 0.14 + fresnel * 0.10) * (0.65 + 0.35 * ctx.param_c));

    let water_col = fx_soft_shoulder(refr_col * relief + caustics + specular);
    return clamp(mix(ctx.rgb, water_col, clamp(0.88 + 0.12 * ctx.color_mix, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}
