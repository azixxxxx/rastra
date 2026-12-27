// MIT - Rastra v2.3.0 FX Mode 94: `ripple` (Sculptural Concentric Molten Glass Ripple)
// Single iconic focal concentric refraction ripple via `fx_glass_refract` (<= 3 taps),
// crisp directional Fresnel ring highlights, clean dark TIR troughs, zero raindrop noise.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let center_aspect = vec2<f32>(0.5 * aspect, 0.5);

    // 100% bit-exact static when ctx.motion == 0.0; smooth outward propagation when > 0.
    let has_motion = ctx.motion > 0.0001;
    let motion_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let wave_phase = select(0.0, motion_phase * (2.8 + 1.4 * ctx.motion), has_motion);

    // Single sculptural concentric ripple field (clean, bold molten glass rings).
    let d = p_aspect - center_aspect;
    let r = sqrt(dot(d, d) + 0.00012);
    let dir = d / r;

    let freq = (12.0 + 14.0 * ctx.param_a) / clamp(ctx.scale, 0.40, 2.20);
    let damp = 1.05;
    let env = exp(-damp * r);
    let u = freq * r - wave_phase + 0.65;
    let s1 = sin(u);
    let c1 = cos(u);
    let s2 = sin(u * 2.0);
    let c2 = cos(u * 2.0);

    // Sculpted Stokes-like asymmetric molten wave profile (crisp crests, broad glossy troughs).
    var h = env * (s1 + 0.18 * s2);
    var dh_dr = env * (freq * (c1 + 0.36 * c2) - damp * (s1 + 0.18 * s2));

    // Optional gentle secondary harmonic echo only when param_b > 0.65.
    if (ctx.param_b > 0.65) {
        let echo_w = fx_sstep(0.65, 1.0, ctx.param_b) * 0.36;
        let d2 = p_aspect - vec2<f32>(0.68 * aspect, 0.64);
        let r2 = sqrt(dot(d2, d2) + 0.0002);
        let env2 = echo_w * exp(-1.65 * r2);
        let u2 = freq * 1.25 * r2 - wave_phase * 1.15 + 2.1;
        h = h + env2 * sin(u2);
        dh_dr = dh_dr + env2 * (freq * 1.25 * cos(u2) - 1.65 * sin(u2)) * dot(dir, d2 / r2);
    }

    // Analytical 2D refraction normal & 3D surface normal.
    let slope_scale = (0.042 + 0.048 * ctx.param_b) * clamp(0.85 + 0.25 * ctx.px_scale, 0.85, 1.40);
    let raw_n2 = -dir * (dh_dr * slope_scale);
    let n2_len = length(raw_n2);
    let n_2d = select(raw_n2, raw_n2 * (0.94 / max(n2_len, 1e-4)), n2_len > 0.94);
    let nz = sqrt(max(1.0 - dot(n_2d, n_2d), 0.08));
    let normal = vec3<f32>(n_2d.x, n_2d.y, nz);

    // Physical molten glass refraction + Cauchy dispersion via `fx_glass_refract` (3 taps total!).
    let ior = mix(1.34, 1.84, ctx.param_b);
    let disp = clamp(0.32 * ctx.param_c + 0.62 * ctx.chroma + 0.12, 0.0, 1.0);
    let refr_raw = fx_glass_refract(ctx.uv, n_2d, ior, disp);

    // Adaptive exposure keeps dark glass sculptural and bright surfaces crystal-clear.
    let refr_col = fx_adaptive_exposure(refr_raw, fx_luma(refr_raw));
    let refr_luma = fx_luma(refr_col);

    // Sculptural directional Fresnel highlights along key-lit wave crests + dark TIR inner troughs.
    let crest = clamp(h * 0.95, 0.0, 1.0);
    let trough = clamp(-h * 0.85, 0.0, 1.0);
    let light_dir = normalize(vec3<f32>(-0.46, -0.58, 0.67));
    let half_vec = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let ndh = max(dot(normal, half_vec), 0.0);
    let spec_tight = fx_pow_safe(ndh, 58.0);
    let spec_sheen = fx_pow_safe(ndh, 14.0) * 0.12;
    let fresnel = fx_pow_safe(clamp(1.0 - nz, 0.0, 1.0), 2.8);

    // Scene-aware specular & crest relief (deep glossy obsidian on dark skies, zero speckled noise).
    let scene_gate = 0.24 + 0.76 * fx_sstep(0.04, 0.75, refr_luma);
    let relief_gain = 1.0 + crest * 0.10 - trough * 0.16;
    let spec_col = mix(vec3<f32>(0.94, 0.98, 1.0), refr_col * 1.25 + vec3<f32>(0.18), 0.32);
    let specular = spec_col * ((spec_tight * 0.42 + spec_sheen + fresnel * 0.18) * (0.60 + 0.60 * ctx.param_c) * scene_gate);

    let water_col = fx_soft_shoulder(refr_col * relief_gain + specular);
    let mono_col = ctx.tint * (0.16 + 0.90 * fx_luma(water_col));
    let out_col = fx_mix_oklab(mono_col, water_col, clamp(0.35 + 0.65 * ctx.color_mix, 0.0, 1.0));
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
