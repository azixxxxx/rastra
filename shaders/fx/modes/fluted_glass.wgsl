// MIT - Rastra v2.4.0 FX Mode 65: `fluted_glass` (Architectural Reeded Cylindrical Glass)
// True cylindrical reed lens profile with 5-tap Catmull-Rom bicubic crown clarity,
// shoulder-focused Snell refraction + Cauchy RGB dispersion (7 taps total, 0 pre-taps),
// razor-crisp Fresnel caustic ridge, hairline reed groove, and obsidian shadow preservation.
// Sliders: param_a = RIBS, param_b = REFRACT, param_c = SPEC.

fn fluted_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>) -> vec3<f32> {
    let ts = max(tex_size, vec2<f32>(1.0, 1.0));
    let inv = vec2<f32>(1.0, 1.0) / ts;
    let sp = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * ts;
    let tc = floor(sp - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sp - tc;
    let f2 = f * f;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = vec2<f32>(1.0, 1.0) + f2 * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f2 * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let off12 = w2 / max(w12, vec2<f32>(1e-5, 1e-5));

    let p0 = (tc - vec2<f32>(1.0, 1.0)) * inv;
    let p3 = (tc + vec2<f32>(2.0, 2.0)) * inv;
    let p12 = (tc + off12) * inv;

    let c_tc = fx_sample(vec2<f32>(p12.x, p0.y));
    let c_ml = fx_sample(vec2<f32>(p0.x, p12.y));
    let c_mc = fx_sample(p12);
    let c_mr = fx_sample(vec2<f32>(p3.x, p12.y));
    let c_bc = fx_sample(vec2<f32>(p12.x, p3.y));

    let wt_tc = w12.x * w0.y;
    let wt_ml = w0.x * w12.y;
    let wt_mc = w12.x * w12.y;
    let wt_mr = w3.x * w12.y;
    let wt_bc = w12.x * w3.y;
    let w_sum = max(wt_tc + wt_ml + wt_mc + wt_mr + wt_bc, 1e-5);
    let acc = c_tc * wt_tc + c_ml * wt_ml + c_mc * wt_mc + c_mr * wt_mr + c_bc * wt_bc;
    return clamp(acc / w_sum, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));

    // Bold architectural vertical flute pitch driven by RIBS (`param_a`) + scale/density.
    let dens_mod = clamp(mix(1.0, 64.0 / max(ctx.density, 16.0), 0.25), 0.72, 1.40);
    let flute_px = max(
        12.0 * ctx.px_scale,
        mix(44.0, 16.0, ctx.param_a) * ctx.px_scale * clamp(ctx.scale, 0.60, 1.80) * dens_mod
    );

    // Strictly bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let parallax_x = select(
        0.0,
        (sin(phase * 0.92) * 0.032 + sin(phase * 0.44 + ctx.uv.y * 1.5) * 0.006) * m,
        has_motion
    );
    let parallax_y = select(0.0, cos(phase * 0.66) * 0.005 * m, has_motion);
    let light_x = -0.54 + select(0.0, sin(phase * 1.12) * 0.74 * m, has_motion);
    let rib_shift = select(0.0, sin(phase * 0.58) * 0.32 * m, has_motion);

    // Architectural cylindrical reed coordinates.
    let flute_coord = (ctx.uv.x * ctx.res.x) / flute_px + rib_shift;
    let flute_id = floor(flute_coord);
    let local_x = fract(flute_coord);
    let u = local_x * 2.0 - 1.0;
    let abs_u = abs(u);
    let sgn_u = select(-1.0, 1.0, u >= 0.0);

    // True cylindrical reed normal with crisp optical crown & curved shoulders (preserves center detail).
    let flute_var = 0.97 + 0.06 * fx_hash21(vec2<f32>(flute_id, 23.7));
    let curved_u = sgn_u * fx_pow_safe(abs_u, 1.64);
    let nx = clamp(curved_u * 0.92, -0.92, 0.92);
    let nz = sqrt(max(1.0 - nx * nx, 0.08));
    let n_vec = vec3<f32>(nx, 0.0, nz);

    // Snell cylindrical lens refraction driven by REFRACT (`param_b`).
    let ior = clamp(mix(1.12, 1.72, ctx.param_b) * flute_var, 1.08, 1.92);
    let eta = 1.0 / ior;
    let ct = sqrt(max(0.0, 1.0 - eta * eta * nx * nx));
    let bend = max(0.0, ct - eta * nz);
    let refr_px = mix(7.5, 25.0, ctx.param_b) * ctx.px_scale;
    let off_x = (nx * refr_px * bend) / ctx.res.x;

    let uv_in = fx_mirror_uv(ctx.uv + vec2<f32>(parallax_x, parallax_y));
    let uv_g = fx_mirror_uv(uv_in - vec2<f32>(off_x, 0.0));

    // 5-tap Catmull-Rom bicubic center + 2-tap Cauchy RGB shoulder dispersion = 7 taps total.
    let c_g = fluted_bicubic5(uv_g, tex_size);
    let flank = 1.0 - nz;
    let disp_x = off_x * (0.16 + 0.36 * ctx.chroma) * flank;
    let r_s = fx_sample(fx_mirror_uv(uv_g + vec2<f32>(disp_x, 0.0))).r;
    let b_s = fx_sample(fx_mirror_uv(uv_g - vec2<f32>(disp_x, 0.0))).b;
    let ca_w = clamp(fx_sstep(0.14, 0.62, flank) * (0.62 + 0.38 * ctx.chroma), 0.0, 1.0);
    let glass_rgb = vec3<f32>(
        mix(c_g.r, r_s, ca_w),
        c_g.g,
        mix(c_g.b, b_s, ca_w)
    );

    // Preserve exact deep blacks & high dynamic range (zero milky adaptive exposure wash).
    let glass_luma = fx_luma(glass_rgb);
    let mono_col = ctx.tint * glass_luma;
    var col = fx_mix_oklab(mono_col, glass_rgb, ctx.color_mix);

    // Subtle crystal body transmission + gentle convex cylinder crown clarity.
    col = col * vec3<f32>(0.986, 0.997, 1.006) * (0.96 + 0.06 * nz);

    // Hairline optical groove between adjacent glass cylinders (~1px physical seam).
    let half_flute = max(flute_px * 0.5, 4.0);
    let seam_w = clamp((1.0 * ctx.px_scale) / half_flute, 0.018, 0.12);
    let seam_aa = clamp((0.85 * ctx.px_scale) / half_flute, 0.012, 0.07);
    let seam_mask = fx_sstep(1.0 - seam_w - seam_aa, 1.0 - seam_w * 0.12, abs_u);
    col = col * (1.0 - seam_mask * 0.40);

    // Razor-sharp vertical Fresnel caustic ridge + subtle grazing sheen driven by SPEC (`param_c`).
    let l_key_raw = vec3<f32>(light_x, -0.22, 0.78);
    let l_key = l_key_raw * inverseSqrt(max(dot(l_key_raw, l_key_raw), 1e-6));
    let h_key_raw = l_key + vec3<f32>(0.0, 0.0, 1.0);
    let h_key = h_key_raw * inverseSqrt(max(dot(h_key_raw, h_key_raw), 1e-6));
    let ndh_key = max(dot(n_vec, h_key), 0.0);
    let spec_ridge = fx_pow_safe(ndh_key, 72.0);

    let f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
    let fresnel = f0 + (1.0 - f0) * (flank * flank * flank * flank * flank);

    let spec_scale = mix(0.0, 1.48, ctx.param_c);
    let dark_guard = 0.22 + 0.78 * fx_sstep(0.025, 0.46, glass_luma);
    let ridge_tint = mix(vec3<f32>(0.93, 0.975, 1.0), col * 1.18 + vec3<f32>(0.18), 0.26);
    let spec_energy = (spec_ridge * 0.46 + fresnel * 0.15) * spec_scale * dark_guard * (1.0 - seam_mask * 0.85);
    col = col + ridge_tint * spec_energy;

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
