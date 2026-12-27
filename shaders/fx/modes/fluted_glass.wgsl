// MIT - Rastra v2.3.0 FX Mode 65: `fluted_glass` (Architectural Vertical Fluted / Reeded Cylindrical Glass)

fn fx_fluted_sample_frosted(uv: vec2<f32>, step_uv: vec2<f32>) -> vec3<f32> {
    let c0 = fx_sample(uv);
    let c1 = fx_sample(uv + vec2<f32>(step_uv.x * 0.35, step_uv.y));
    let c2 = fx_sample(uv - vec2<f32>(step_uv.x * 0.35, step_uv.y));
    let c3 = fx_sample(uv + vec2<f32>(-step_uv.x * 0.25, step_uv.y * 2.1));
    let c4 = fx_sample(uv + vec2<f32>(step_uv.x * 0.25, -step_uv.y * 2.1));
    return c0 * 0.34 + (c1 + c2) * 0.22 + (c3 + c4) * 0.11;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Flute pitch in physical pixels driven cleanly by resolution, scale, and density.
    let base_cell_px = max(8.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 10.0));
    let flute_px = max(12.0 * ctx.px_scale, base_cell_px * 1.45);
    let flute_uv_w = flute_px / ctx.res.x;

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    var parallax_x = 0.0;
    var parallax_y = 0.0;
    var light_x = -0.54;
    var rib_shift = 0.0;
    if (ctx.motion > 0.0001) {
        parallax_x = sin(phase * 0.92) * 0.032 * ctx.motion
            + sin(phase * 0.45 + ctx.uv.y * 1.6) * 0.006 * ctx.motion;
        parallax_y = cos(phase * 0.68) * 0.004 * ctx.motion;
        light_x = -0.54 + sin(phase * 1.15) * 0.72 * ctx.motion;
        rib_shift = sin(phase * 0.55) * 0.18 * ctx.motion;
    }

    // Vertical cylindrical half-round flute coordinates.
    let flute_coord = (ctx.uv.x * ctx.res.x) / flute_px + rib_shift;
    let flute_id = floor(flute_coord);
    let local_x = fract(flute_coord);
    let u = local_x * 2.0 - 1.0;
    let abs_u = abs(u);

    // Cylindrical glass surface normal (half-round reed cross-section).
    let nx = clamp(u * 0.93, -0.93, 0.93);
    let nz = sqrt(max(1.0 - nx * nx, 0.06));
    let n_vec = vec3<f32>(nx, 0.0, nz);

    // Per-flute handcrafted glass optical micro-variation.
    let flute_h = fx_hash21(vec2<f32>(flute_id, 23.7));
    let flute_var = 0.96 + 0.08 * flute_h;

    // Physically plausible Snell cylindrical refraction bending UV horizontally inside each reed.
    let refract_strength = mix(0.65, 1.85, ctx.param_a) * flute_var;
    let lens_arch = sin(local_x * FX_PI);
    let snell_curve = sin(u * 1.36) * (0.78 + 0.34 * u * u);
    let refract_dx = -snell_curve * flute_uv_w * 1.48 * refract_strength;
    let refract_dy = (1.0 - lens_arch) * flute_uv_w * 0.14 * (ctx.uv.y - 0.5) * refract_strength;

    let base_uv = clamp(
        ctx.uv + vec2<f32>(refract_dx + parallax_x, refract_dy + parallax_y),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0)
    );

    // Subtle multi-tap frosted glass vertical softness (stronger with param_b and near steep walls).
    let frost_amt = mix(0.35, 1.45, ctx.param_b) * (0.72 + 0.48 * (1.0 - lens_arch));
    let frost_step = vec2<f32>(
        flute_uv_w * 0.08 * frost_amt,
        (2.4 * ctx.px_scale / ctx.res.y) * frost_amt
    );

    // Delicate prismatic RGB dispersion near flute edges.
    let edge_disp = fx_sstep(0.16, 0.96, abs_u);
    let disp_gain = (0.34 + 0.76 * ctx.chroma) * (0.68 + 0.68 * ctx.param_a);
    let disp_uv = u * edge_disp * flute_uv_w * 0.34 * disp_gain;

    let uv_r = clamp(base_uv + vec2<f32>(disp_uv, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));
    let uv_b = clamp(base_uv - vec2<f32>(disp_uv, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));

    let frosted_g = fx_fluted_sample_frosted(base_uv, frost_step);
    let sample_r = 0.55 * fx_sample(uv_r).r
        + 0.225 * fx_sample(clamp(uv_r + vec2<f32>(0.0, frost_step.y), vec2<f32>(0.0), vec2<f32>(1.0))).r
        + 0.225 * fx_sample(clamp(uv_r - vec2<f32>(0.0, frost_step.y), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let sample_b = 0.55 * fx_sample(uv_b).b
        + 0.225 * fx_sample(clamp(uv_b + vec2<f32>(0.0, frost_step.y), vec2<f32>(0.0), vec2<f32>(1.0))).b
        + 0.225 * fx_sample(clamp(uv_b - vec2<f32>(0.0, frost_step.y), vec2<f32>(0.0), vec2<f32>(1.0))).b;
    let glass_rgb = vec3<f32>(
        mix(frosted_g.r, sample_r, 0.78),
        frosted_g.g,
        mix(frosted_g.b, sample_b, 0.78)
    );

    // Respect color_mix for monochrome architectural glass vs full-color transmission.
    let glass_luma = fx_luma(glass_rgb);
    let mono_col = ctx.tint * (0.16 + 0.92 * glass_luma);
    var col = mix(mono_col, glass_rgb, ctx.color_mix);

    // Subtle architectural soda-lime glass body transmission & depth shading across cylinder.
    let body_tint = vec3<f32>(0.975, 0.996, 1.008);
    let crown_lift = 0.94 + 0.11 * lens_arch;
    col = col * body_tint * crown_lift;

    // Crisp studio specular ridge highlight along the flute shoulder + subtle fill rim.
    let l_key_raw = vec3<f32>(light_x, -0.24, 0.74);
    let l_key = l_key_raw * inverseSqrt(max(dot(l_key_raw, l_key_raw), 1e-6));
    let v_dir = vec3<f32>(0.0, 0.0, 1.0);
    let h_key_raw = l_key + v_dir;
    let h_key = h_key_raw * inverseSqrt(max(dot(h_key_raw, h_key_raw), 1e-6));

    let ndh_key = max(dot(n_vec, h_key), 0.0);
    let spec_ridge = fx_pow_safe(ndh_key, 34.0);
    let spec_sheen = fx_pow_safe(ndh_key, 6.5);

    let l_fill_raw = vec3<f32>(-light_x * 0.82, 0.18, 0.68);
    let l_fill = l_fill_raw * inverseSqrt(max(dot(l_fill_raw, l_fill_raw), 1e-6));
    let h_fill_raw = l_fill + v_dir;
    let h_fill = h_fill_raw * inverseSqrt(max(dot(h_fill_raw, h_fill_raw), 1e-6));
    let spec_fill = fx_pow_safe(max(dot(n_vec, h_fill), 0.0), 18.0);

    // Subtle dark optical seam between reeds + delicate inner Fresnel grazing glint.
    let seam_aa = clamp(1.35 / max(flute_px, 8.0), 0.025, 0.14);
    let seam_mask = fx_sstep(1.0 - seam_aa * 2.4, 1.0 - seam_aa * 0.25, abs_u);
    let fresnel_glint = fx_pow_safe(1.0 - nz, 2.8) * (1.0 - seam_mask);

    let spec_scale = mix(0.55, 1.45, ctx.param_c);
    let scene_boost = 0.34 + 0.66 * fx_sstep(0.06, 0.85, glass_luma);
    let spec_tint = mix(vec3<f32>(0.88, 0.94, 1.0), col * 1.15 + vec3<f32>(0.22), 0.42);

    // Apply dark optical valley between reeds before adding studio glass highlights.
    let seam_atten = 1.0 - seam_mask * 0.56;
    col = col * seam_atten;

    // Add sculptural specular ridge, soft glass body sheen, fill shoulder, and Fresnel glint.
    let spec_add = (spec_ridge * 0.36 + spec_sheen * 0.08 + spec_fill * 0.11 + fresnel_glint * 0.16)
        * spec_scale * scene_boost * (1.0 - seam_mask * 0.72);
    col = col + spec_tint * spec_add;

    // Subtle cool ambient rib definition so dark scenes still glow with architectural glass form.
    let dark_rib_glow = (spec_ridge * 0.075 + fresnel_glint * 0.045) * spec_scale * (1.0 - seam_mask * 0.7);
    col = col + vec3<f32>(0.78, 0.89, 1.0) * dark_rib_glow;

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
