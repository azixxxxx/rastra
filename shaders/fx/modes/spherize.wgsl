// MIT - Rastra v2.3.0 FX Mode 97: `spherize`
// Convex crystal Fisheye / Spherize dome lens with aspect-corrected spherical
// projection, radial optical chromatic dispersion, Fresnel rim & specular depth,
// and smooth breathing/gliding smart motion.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let m = ctx.motion;
    let ph = fx_motion_phase(m, ctx.speed);

    // Subtle Lissajous lens glide and convex magnification breathing when motion > 0.
    // Guaranteed bit-exact zero offset when motion == 0.0.
    let drift = vec2<f32>(
        sin(ph * 0.68) * 0.095 + cos(ph * 0.43) * 0.032,
        cos(ph * 0.54) * 0.072 + sin(ph * 0.37) * 0.024
    ) * m;
    let center = vec2<f32>(0.5, 0.5) + drift;

    let breathe = sin(ph * 0.92) * 0.14 * m;
    let rad_pulse = cos(ph * 0.61) * 0.055 * m;

    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 1e-4);

    // Aspect-corrected polar coordinates relative to dome center.
    let rel = ctx.uv - center;
    let p = vec2<f32>(rel.x * aspect, rel.y);
    let dist = length(p);
    let dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));

    // Dome radius & bulge strength driven by params + breathing motion.
    let radius = clamp((0.46 + 0.24 * ctx.param_b) * (1.0 + rad_pulse), 0.24, 0.92);
    let bulge = clamp((0.68 + 0.42 * ctx.param_a) * (1.0 + breathe), 0.15, 1.15);

    let rn = dist / radius;
    let rn_c = clamp(rn, 0.0, 1.0);

    // Smooth dome mask blending interior projection seamlessly into outer frame identity
    // (zero black borders, zero hard clipping).
    let dome_blend = 1.0 - fx_sstep(0.76, 1.02, rn);
    let dome_rim_aa = 1.0 - fx_sstep(0.95, 1.015, rn);

    // Aspect-corrected spherical dome projection:
    // Forward dome projection r' = sin(r * pi/2) -> inverse convex magnification
    // r_src = (2/pi) * asin(r), softened near the equator for smooth optical wrap.
    let sin_curve = sin(rn_c * (FX_PI * 0.5));
    let asin_curve = (2.0 / FX_PI) * asin(rn_c * 0.992);
    let r_convex = mix(rn_c * sin_curve, asin_curve, 0.62);
    let r_warped = mix(rn, r_convex, clamp(bulge * 0.85, 0.0, 0.96) * dome_blend);

    // Base refracted UV mapped back to texture space.
    let p_warped = dir * (r_warped * radius);
    let uv_base = center + vec2<f32>(p_warped.x * inv_aspect, p_warped.y);

    // Delicate optical radial chromatic dispersion concentrated along the curved dome rim.
    let rim_curve = fx_sstep(0.42, 0.96, rn_c) * dome_rim_aa;
    let disp_amt = (0.0042 + 0.0082 * ctx.param_c + 0.015 * ctx.chroma) * rim_curve * bulge;
    let disp_vec = vec2<f32>(dir.x * inv_aspect, dir.y) * disp_amt;

    let col_r = fx_sample(uv_base - disp_vec).r;
    let col_g = fx_sample(uv_base).g;
    let col_b = fx_sample(uv_base + disp_vec).b;
    var col = vec3<f32>(col_r, col_g, col_b);

    // 3D hemispherical surface normal for crystal-lens Fresnel & specular shading.
    let nz = sqrt(max(1.0 - rn_c * rn_c, 0.0004));
    let n3 = vec3<f32>(dir.x * rn_c, dir.y * rn_c, nz);

    // Crisp Schlick-style Fresnel rim glow along the convex dome boundary.
    let fresnel = fx_pow_safe(1.0 - nz, 3.8) * dome_rim_aa;
    let rim_band = fx_sstep(0.74, 0.97, rn_c) * dome_rim_aa;

    // Upper-left key light & subtle opposite rim bounce for tactile 3D crystal depth.
    let l_key = vec3<f32>(-0.465, -0.558, 0.687);
    let h_key = normalize(l_key + vec3<f32>(0.0, 0.0, 1.0));
    let ndoth_key = clamp(dot(n3, h_key), 0.0, 1.0);
    let spec_sharp = fx_pow_safe(ndoth_key, 56.0) * 0.36 * dome_rim_aa;
    let spec_broad = fx_pow_safe(ndoth_key, 11.0) * 0.062 * dome_rim_aa;

    let l_rim = vec3<f32>(0.502, 0.544, 0.672);
    let h_rim = normalize(l_rim + vec3<f32>(0.0, 0.0, 1.0));
    let ndoth_rim = clamp(dot(n3, h_rim), 0.0, 1.0);
    let spec_bounce = fx_pow_safe(ndoth_rim, 22.0) * 0.095 * rim_band;

    // Subtle optical clarity inside the crystal dome + gentle outer contact shadow.
    let dome_interior = 1.0 - fx_sstep(0.84, 1.0, rn);
    let outer_shadow = fx_sstep(0.95, 1.01, rn) * (1.0 - fx_sstep(1.01, 1.09, rn));
    col = col * (1.0 - outer_shadow * 0.16);

    // Subtle inner rim darkening (total internal reflection feel) before Fresnel glint.
    col = col * (1.0 - rim_band * 0.075);

    // Apply subtle color_mix-respecting glass sheen and Fresnel rim highlight.
    let glass_tint = mix(vec3<f32>(0.88, 0.95, 1.0), ctx.tint, 0.32);
    let spec_col = mix(vec3<f32>(1.0, 0.99, 0.97), glass_tint, 0.30);
    let rim_col = mix(glass_tint, col * 1.15 + vec3<f32>(0.18), 0.35 * ctx.color_mix);

    let crystal_light = spec_col * (spec_sharp + spec_broad)
        + rim_col * (fresnel * 0.27 + spec_bounce);

    // Gently boost dome micro-pop and roll off highlights cleanly without clipping.
    let dome_pop = mix(col, (col - vec3<f32>(0.5)) * 1.06 + vec3<f32>(0.5), dome_interior * 0.55);
    let out_col = fx_soft_shoulder(max(dome_pop, vec3<f32>(0.0)) + crystal_light);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
