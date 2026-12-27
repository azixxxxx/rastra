// MIT - Rastra v2.3.0 FX Mode 65: `fluted_glass` (Architectural Vertical Ribbed Glass)
// Razor-crisp vertical cylindrical reeds via `fx_glass_refract` (<= 3 taps default),
// ZERO default frost when `param_b <= 0.5`, single crisp specular ridge + dark optical seam.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Bold architectural vertical flute pitch in physical pixels.
    let base_cell_px = max(10.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 10.0));
    let flute_px = max(16.0 * ctx.px_scale, base_cell_px * 1.55);

    // Strictly bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let parallax_x = select(
        0.0,
        (sin(phase * 0.95) * 0.040 + sin(phase * 0.45 + ctx.uv.y * 1.6) * 0.008) * m,
        has_motion
    );
    let parallax_y = select(0.0, cos(phase * 0.68) * 0.006 * m, has_motion);
    let light_x = -0.56 + select(0.0, sin(phase * 1.15) * 0.78 * m, has_motion);
    let rib_shift = select(0.0, sin(phase * 0.62) * 0.34 * m, has_motion);

    // Vertical cylindrical half-round flute coordinates.
    let flute_coord = (ctx.uv.x * ctx.res.x) / flute_px + rib_shift;
    let flute_id = floor(flute_coord);
    let local_x = fract(flute_coord);
    let u = local_x * 2.0 - 1.0;
    let abs_u = abs(u);

    // Outward cylindrical surface normal for each vertical reed.
    let flute_var = 0.96 + 0.08 * fx_hash21(vec2<f32>(flute_id, 23.7));
    let nx = clamp(u * 0.94, -0.94, 0.94);
    let nz = sqrt(max(1.0 - nx * nx, 0.06));
    let n_vec = vec3<f32>(nx, 0.0, nz);

    // Physical cylindrical refraction + Cauchy RGB dispersion via `fx_glass_refract` (3 taps).
    let ior = clamp(mix(1.30, 1.82, ctx.param_a) * flute_var, 1.12, 1.98);
    let disp = clamp(0.28 + 0.65 * ctx.chroma, 0.0, 1.0);
    let uv_in = fx_mirror_uv(ctx.uv + vec2<f32>(parallax_x, parallax_y));
    var glass_rgb = fx_glass_refract(uv_in, vec2<f32>(nx, 0.0), ior, disp);

    // ZERO default frost! Optional vertical frost activates ONLY when param_b > 0.50 (adds 2 taps max).
    if (ctx.param_b > 0.5001) {
        let frost = fx_sstep(0.50, 1.0, ctx.param_b);
        let dy = (2.6 * frost * ctx.px_scale) / max(ctx.res.y, 1.0);
        let eta = 1.0 / ior;
        let ct = sqrt(max(0.0, 1.0 - eta * eta * nx * nx));
        let bend = max(0.0, ct - eta * nz);
        let base_u = fx_mirror_uv(uv_in - vec2<f32>(nx * 24.0 * ctx.px_scale * bend / ctx.res.x, 0.0));
        let f_up = fx_sample(fx_mirror_uv(base_u + vec2<f32>(0.0, dy)));
        let f_dn = fx_sample(fx_mirror_uv(base_u - vec2<f32>(0.0, dy)));
        glass_rgb = mix(glass_rgb, glass_rgb * 0.46 + (f_up + f_dn) * 0.27, frost * 0.78);
    }

    // Adaptive exposure keeps dark scenes obsidian-crisp and bright wallpapers free of white-out.
    let exp_rgb = fx_adaptive_exposure(glass_rgb, fx_luma(glass_rgb));
    let glass_luma = fx_luma(exp_rgb);
    let mono_col = ctx.tint * (0.14 + 0.90 * glass_luma);
    var col = fx_mix_oklab(mono_col, exp_rgb, ctx.color_mix);

    // Subtle soda-lime architectural crystal body tint & cylinder crown clarity.
    let lens_arch = sin(local_x * FX_PI);
    col = col * vec3<f32>(0.978, 0.996, 1.008) * (0.95 + 0.08 * lens_arch);

    // ONE razor-sharp bright specular rib ridge paired with ONE crisp dark optical groove.
    let l_key_raw = vec3<f32>(light_x, -0.22, 0.76);
    let l_key = l_key_raw * inverseSqrt(max(dot(l_key_raw, l_key_raw), 1e-6));
    let h_key_raw = l_key + vec3<f32>(0.0, 0.0, 1.0);
    let h_key = h_key_raw * inverseSqrt(max(dot(h_key_raw, h_key_raw), 1e-6));
    let ndh_key = max(dot(n_vec, h_key), 0.0);
    let spec_ridge = fx_pow_safe(ndh_key, 46.0);

    let seam_aa = clamp(1.25 / max(flute_px, 8.0), 0.020, 0.12);
    let seam_mask = fx_sstep(0.88 - seam_aa, 0.99, abs_u);

    // Crisp dark optical groove between reeds (zero hazy grey dark_rib_glow on dark skies).
    let seam_atten = 1.0 - seam_mask * 0.64;
    col = col * seam_atten;

    let spec_scale = mix(0.60, 1.40, ctx.param_c);
    let scene_boost = 0.22 + 0.78 * fx_sstep(0.05, 0.80, glass_luma);
    let ridge_tint = mix(vec3<f32>(0.92, 0.97, 1.0), col * 1.15 + vec3<f32>(0.24), 0.30);
    col = col + ridge_tint * (spec_ridge * 0.44 * spec_scale * scene_boost * (1.0 - seam_mask * 0.85));

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
