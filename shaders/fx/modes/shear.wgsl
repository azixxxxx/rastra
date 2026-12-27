// MIT - Rastra v2.3.0 FX Mode 95: `shear` (Kinetic Wave-Shear / Liquid-Silk Ribbon Displacement)

fn shear_mirror_coord(x: f32) -> f32 {
    let m = x - floor(x * 0.5) * 2.0;
    return clamp(1.0 - abs(1.0 - m), 0.0, 1.0);
}

fn shear_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(shear_mirror_coord(uv.x), shear_mirror_coord(uv.y));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let uv = ctx.uv;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.45, 2.5);
    let freq_scale = clamp(0.65 + ctx.param_b * 1.15, 0.4, 2.2) / scale_c;
    let amp_x = (0.045 + 0.075 * ctx.param_a) * clamp(scale_c, 0.5, 2.0);
    let amp_y = amp_x * 0.24;

    // Multi-harmonic horizontal silk ribbon shear waves
    let w1_arg = uv.y * FX_TAU * (1.85 * freq_scale) + uv.x * 1.35 + ph * 1.25;
    let w2_arg = uv.y * FX_TAU * (3.70 * freq_scale) - uv.x * 2.10 - ph * 1.85 + 0.85;
    let w3_arg = uv.y * FX_TAU * (7.20 * freq_scale) + uv.x * 0.90 + ph * 2.60 + 2.10;
    let w1 = sin(w1_arg);
    let w2 = sin(w2_arg);
    let w3 = sin(w3_arg);

    let env_arg = uv.y * FX_TAU * (0.95 * freq_scale) - ph * 0.65 + 0.40;
    let env = 0.72 + 0.28 * cos(env_arg);

    let shear_x = (w1 * 0.62 + w2 * 0.28 + w3 * 0.10) * env * amp_x;

    // Subtle coupled vertical ribbon swell
    let v1_arg = uv.x * FX_TAU * (1.40 * freq_scale) + uv.y * 1.60 + ph * 0.95 + 0.50;
    let v2_arg = uv.x * FX_TAU * (2.85 * freq_scale) - uv.y * 1.15 - ph * 1.45 + 1.90;
    let shear_y = (sin(v1_arg) * 0.68 + sin(v2_arg) * 0.32) * amp_y;

    // Analytical local shear velocity (band strain) for dispersion & sheen
    let shear_vel = cos(w1_arg) * 0.50 + cos(w2_arg) * 0.35 + cos(w3_arg) * 0.15;
    let vel_band = fx_sstep(0.28, 0.92, clamp(abs(shear_vel), 0.0, 1.0));

    let warped_uv = shear_mirror_uv(uv + vec2<f32>(shear_x, shear_y));

    // Directional chromatic edge dispersion along peak shear-velocity bands
    let disp_strength = (0.0045 + 0.0095 * ctx.param_c + 0.012 * ctx.chroma) * (0.25 + 0.75 * vel_band);
    let disp_vec = vec2<f32>(shear_vel, 0.18 * cos(v1_arg)) * disp_strength;

    let col_r = fx_sample(shear_mirror_uv(warped_uv + disp_vec)).r;
    let col_g = fx_sample(warped_uv).g;
    let col_b = fx_sample(shear_mirror_uv(warped_uv - disp_vec)).b;
    let sheared_rgb = vec3<f32>(col_r, col_g, col_b);

    // Crisp vertical contrast preservation across ribbon boundaries
    let step_y = vec2<f32>(0.0, 1.25 * ctx.px_scale / max(ctx.res.y, 1.0));
    let c_up = fx_sample(shear_mirror_uv(warped_uv - step_y));
    let c_dn = fx_sample(shear_mirror_uv(warped_uv + step_y));
    let detail = sheared_rgb - (c_up + c_dn) * 0.5;
    let sharp_rgb = clamp(sheared_rgb + detail * (0.22 + 0.18 * vel_band), vec3<f32>(0.0), vec3<f32>(1.0));

    // Subtle liquid-silk crest sheen & fold shading
    let wave_sum = w1 * 0.65 + w2 * 0.35;
    let crest = fx_sstep(0.35, 0.98, wave_sum);
    let trough = fx_sstep(0.35, 0.98, -wave_sum);
    let silk_luma = fx_luma(sharp_rgb);
    let sheen_amt = (0.038 + 0.055 * ctx.param_c) * crest * (0.35 + 0.65 * vel_band) * (0.25 + 0.75 * silk_luma);
    let fold_shade = 1.0 - (0.045 + 0.040 * ctx.param_a) * trough * (0.40 + 0.60 * env);
    let sheen_tint = mix(vec3<f32>(0.96, 0.98, 1.0), mix(sharp_rgb, ctx.tint, 0.35), 0.55);

    var out_col = sharp_rgb * fold_shade + sheen_tint * sheen_amt;
    let mono_col = ctx.tint * clamp(fx_luma(out_col) * 1.12, 0.0, 1.0);
    out_col = mix(mono_col, out_col, ctx.color_mix);
    return fx_soft_shoulder(out_col);
}
