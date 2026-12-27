// MIT - Rastra v2.3.0 FX Mode 97: `spherize` (Wide Full-Frame Convex Crystal Dome Bulge)
// Organic full-frame fisheye convex bulge without artificial floating-orb sticker borders,
// mirrored corner UV safety, delicate radial dispersion, and <= 3 taps total.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Smooth Lissajous lens glide & convex breathing when motion > 0; bit-exact static at 0.
    let drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(
            sin(ph * 0.72) * 0.10 + cos(ph * 0.44) * 0.035,
            cos(ph * 0.56) * 0.075 + sin(ph * 0.38) * 0.025
        ) * m,
        has_motion
    );
    let center = vec2<f32>(0.5, 0.5) + drift;
    let breathe = select(0.0, sin(ph * 0.96) * 0.16 * m, has_motion);
    let rad_pulse = select(0.0, cos(ph * 0.64) * 0.06 * m, has_motion);

    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 1e-4);

    // Aspect-corrected polar coordinates relative to dome center.
    let rel = ctx.uv - center;
    let p = vec2<f32>(rel.x * aspect, rel.y);
    let dist = length(p);
    let dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));

    // Wide full-frame convex dome radius (0.86 at default param_b = 0.5, no small sticker circle).
    let radius = clamp((0.68 + 0.36 * ctx.param_b) * (1.0 + rad_pulse), 0.45, 1.15);
    let bulge = clamp((0.72 + 0.44 * ctx.param_a) * (1.0 + breathe), 0.18, 1.22);

    let rn = dist / radius;
    let rn_c = clamp(rn, 0.0, 1.0);

    // Wide, seamless organic dome falloff into outer corners (zero hard sticker rim!).
    let dome_blend = 1.0 - fx_sstep(0.45, 1.08, rn);

    // Aspect-corrected convex dome projection.
    let sin_curve = sin(rn_c * (FX_PI * 0.5));
    let asin_curve = (2.0 / FX_PI) * fx_asin_safe(rn_c * 0.992);
    let r_convex = mix(rn_c * sin_curve, asin_curve, 0.64);
    let r_warped = mix(rn, r_convex, clamp(bulge * 0.88, 0.0, 0.96) * dome_blend);

    let p_warped = dir * (r_warped * radius);
    let uv_base = center + vec2<f32>(p_warped.x * inv_aspect, p_warped.y);

    // Delicate organic radial optical prism dispersion along the curved dome shoulder.
    let shoulder = fx_sstep(0.28, 0.92, rn_c) * dome_blend;
    let disp_amt = (0.0045 + 0.0095 * ctx.param_c + 0.016 * ctx.chroma) * shoulder * bulge;
    let disp_vec = vec2<f32>(dir.x * inv_aspect, dir.y) * disp_amt;

    let col_r = fx_sample(fx_mirror_uv(uv_base - disp_vec)).r;
    let col_g = fx_sample(fx_mirror_uv(uv_base)).g;
    let col_b = fx_sample(fx_mirror_uv(uv_base + disp_vec)).b;
    var col = vec3<f32>(col_r, col_g, col_b);

    // Gentle convex optical micro-clarity & ultra-subtle broad dome sheen (no sticker rim or dark border).
    col = fx_adaptive_exposure(col, fx_luma(col));
    let nz = sqrt(max(1.0 - rn_c * rn_c * 0.82, 0.18));
    let n3 = normalize(vec3<f32>(dir.x * rn_c * 0.72, dir.y * rn_c * 0.72, nz));
    let l_key = normalize(vec3<f32>(-0.46, -0.56, 0.69));
    let h_key = normalize(l_key + vec3<f32>(0.0, 0.0, 1.0));
    let spec_broad = fx_pow_safe(clamp(dot(n3, h_key), 0.0, 1.0), 18.0) * 0.065 * dome_blend * (0.40 + 0.60 * ctx.param_c);

    let dome_pop = mix(col, (col - vec3<f32>(0.5)) * 1.05 + vec3<f32>(0.5), dome_blend * 0.50);
    let sheen_col = mix(vec3<f32>(0.96, 0.985, 1.0), col + vec3<f32>(0.25), 0.35);
    let out_col = fx_soft_shoulder(max(dome_pop, vec3<f32>(0.0)) + sheen_col * spec_broad);

    let mono = ctx.tint * (0.16 + 0.90 * fx_luma(out_col));
    return clamp(fx_mix_oklab(mono, out_col, clamp(0.35 + 0.65 * ctx.color_mix, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}
