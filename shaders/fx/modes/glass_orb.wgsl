// MIT - Rastra v2.4.0 FX Mode 66: `glass_orb` (Museum-Grade Crystal Lens Sphere)
// Monumental crystal sphere with 5-tap Catmull-Rom bicubic interior refraction + Cauchy limb
// dispersion + curved mirror env (8 taps max, 0 pre-taps), dual-lobe specular + softbox,
// crisp Fresnel rim, and 100% razor-sharp undisturbed background outside the orb.
// Sliders: param_a = RADIUS, param_b = IOR, param_c = FRESNEL.

fn glass_orb_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>) -> vec3<f32> {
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

fn glass_orb_refract_uv(
    center: vec2<f32>,
    p: vec2<f32>,
    z: f32,
    radius: f32,
    aspect: f32,
    eta: f32,
    refr_power: f32,
    disp_shift: f32,
    parallax_uv: vec2<f32>
) -> vec2<f32> {
    let k = clamp((1.0 - eta) * refr_power, 0.12, 0.72);
    let edge_bend = 1.0 - z;
    let scale_r = (1.0 - k * z) + disp_shift * edge_bend;
    let p_refr = p * scale_r;
    return fx_mirror_uv(center + vec2<f32>(p_refr.x / aspect, p_refr.y) * radius + parallax_uv);
}

fn glass_orb_softbox(refl: vec3<f32>, light_dir: vec3<f32>, half_size: vec2<f32>, corner_r: f32, softness: f32) -> f32 {
    let up_ref = vec3<f32>(0.0, 1.0, 0.0);
    let side_raw = cross(up_ref, light_dir);
    let side = side_raw * inverseSqrt(max(dot(side_raw, side_raw), 1e-6));
    let up = cross(light_dir, side);
    let proj_z = dot(refl, light_dir);
    var out = 0.0;
    if (proj_z > 0.08) {
        let plane = vec2<f32>(dot(refl, side), dot(refl, up)) / max(proj_z, 0.25);
        let inner = max(half_size - vec2<f32>(corner_r, corner_r), vec2<f32>(0.01, 0.01));
        let q = abs(plane) - inner;
        let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - corner_r;
        out = 1.0 - fx_sstep(-softness, softness, d);
    }
    return out;
}

fn glass_orb_exterior(uv: vec2<f32>, chroma: f32, p_aspect: vec2<f32>, radius: f32, r: f32) -> vec3<f32> {
    // 100% sharp undisturbed background outside the sphere (1 tap default, 3 with chroma).
    let src = fx_sample_rgb(uv, chroma);
    let sh_off = vec2<f32>(0.024, 0.155) * radius;
    let sh_vec = (p_aspect - sh_off) / max(radius, 1e-4);
    let sh_ell = length(vec2<f32>(sh_vec.x * 0.92, sh_vec.y * 1.08));
    let drop_shadow = (1.0 - fx_sstep(0.76, 1.32, sh_ell)) * 0.30;
    let rim_ao = (1.0 - fx_sstep(0.99, 1.09, r)) * fx_sstep(0.94, 1.01, r) * 0.22;
    return src * clamp(1.0 - drop_shadow - rim_ao, 0.52, 1.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let t = select(0.0, ctx.time, has_motion);

    // Gentle orbital float & breathing when motion > 0 (bit-exact static when motion == 0).
    let drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(t * 0.85) * 0.056 + cos(t * 0.42) * 0.018, cos(t * 0.64) * 0.036) * m,
        has_motion
    );
    let breathe = select(1.0, 1.0 + sin(t * 1.15) * 0.025 * m, has_motion);
    let center = vec2<f32>(0.5, 0.5) + drift;

    // Monumental gallery proportion driven strictly by RADIUS (`param_a`).
    let scale_mod = clamp(ctx.scale, 0.65, 1.45);
    let max_r = min(0.485, 0.46 * aspect);
    let min_r = min(0.20, max_r);
    let radius = clamp((0.305 + 0.175 * ctx.param_a) * mix(1.0, scale_mod, 0.45) * breathe, min_r, max_r);

    let delta = ctx.uv - center;
    let p_aspect = vec2<f32>(delta.x * aspect, delta.y);
    let dist = length(p_aspect);
    let r = dist / max(radius, 1e-4);

    // Anti-aliased crystal sphere silhouette mask.
    let aa = clamp(1.25 / max(min(ctx.res.x, ctx.res.y) * radius, 1.0), 0.0012, 0.012);
    let inside = 1.0 - fx_sstep(1.0 - aa, 1.0 + aa, r);

    var out_col = vec3<f32>(0.0, 0.0, 0.0);

    if (inside > 0.0005) {
        let p_clamped = p_aspect / max(max(radius, dist), 1e-4);
        let p = select(p_aspect / max(radius, 1e-4), p_clamped, r > 1.0);
        let r2 = min(dot(p, p), 1.0);
        let z = sqrt(max(1.0 - r2, 0.0));
        let n = vec3<f32>(p.x, p.y, z);
        let view_in = vec3<f32>(0.0, 0.0, -1.0);

        // Spherical Snell refraction + Cauchy limb dispersion driven by IOR (`param_b`).
        let ior = mix(1.30, 1.84, ctx.param_b);
        let eta = 1.0 / ior;
        let refr_power = mix(1.06, 1.72, ctx.param_b);
        let limb_curve = 0.14 + 0.86 * r2 * r2;
        let disp_edge = (0.026 + 0.056 * ctx.param_b + 0.036 * ctx.chroma) * limb_curve;

        let parallax_uv = select(
            vec2<f32>(0.0, 0.0),
            vec2<f32>(-drift.x * 0.45, -drift.y * 0.45),
            has_motion
        );

        let uv_r = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 1.020, refr_power, disp_edge, parallax_uv);
        let uv_g = glass_orb_refract_uv(center, p, z, radius, aspect, eta, refr_power, 0.0, parallax_uv);
        let uv_b = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 0.980, refr_power, -disp_edge, parallax_uv);

        var refr_col = vec3<f32>(0.0, 0.0, 0.0);
        if (inside >= 0.999) {
            // Deep interior: 5-tap Catmull-Rom bicubic G + 2-tap Cauchy R/B = 7 taps (+ 1 env = 8 max).
            let c_g = glass_orb_bicubic5(uv_g, tex_size);
            let r_s = fx_sample(uv_r).r;
            let b_s = fx_sample(uv_b).b;
            let sep_r = abs(uv_r.x - uv_g.x) + abs(uv_r.y - uv_g.y);
            let sep_b = abs(uv_b.x - uv_g.x) + abs(uv_b.y - uv_g.y);
            let sep_px = max(sep_r, sep_b) * min(ctx.res.x, ctx.res.y);
            let ca_w = clamp(fx_sstep(0.15, 1.15, sep_px) * (0.60 + 0.40 * ctx.chroma), 0.0, 0.92);
            refr_col = vec3<f32>(
                mix(c_g.r, r_s, ca_w),
                c_g.g,
                mix(c_g.b, b_s, ca_w)
            );
        } else {
            // 1px silhouette AA ring: 3 taps (+ 1 env + exterior = 5..7 taps <= 10).
            refr_col = vec3<f32>(
                fx_sample(uv_r).r,
                fx_sample(uv_g).g,
                fx_sample(uv_b).b
            );
        }

        // Preserve deep blacks & crystal clarity (zero murky adaptive shadow lifting).
        let refr_luma = fx_luma(refr_col);
        refr_col = mix(vec3<f32>(refr_luma), refr_col, 1.12);
        refr_col = clamp((refr_col - vec3<f32>(0.5)) * 1.05 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));

        // Optical glass body tint + tight dark TIR inner bevel inside the Fresnel edge.
        let glass_tint = mix(
            vec3<f32>(0.97, 0.992, 1.0),
            mix(vec3<f32>(0.97, 0.992, 1.0), ctx.tint, 0.35),
            1.0 - ctx.color_mix * 0.68
        );
        let one_minus_z = clamp(1.0 - z, 0.0, 1.0);
        let path_abs = 1.0 - 0.10 * fx_pow_safe(one_minus_z, 1.8);
        let tir_bevel = fx_sstep(0.925, 0.978, r) * (1.0 - fx_sstep(0.985, 1.0, r));
        refr_col = refr_col * glass_tint * path_abs * (1.0 - tir_bevel * 0.34);

        // Curved mirror environment reflection (1 tap).
        let refl = reflect(view_in, n);
        let env_uv = fx_mirror_uv(center + vec2<f32>(refl.x / aspect, refl.y) * (radius * 1.28));
        let env_col = fx_sample(env_uv);

        // Schlick Fresnel reflection & outer rim driven by FRESNEL (`param_c`).
        let fresnel_amt = mix(0.35, 1.55, ctx.param_c);
        let f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
        let omz2 = one_minus_z * one_minus_z;
        let fresnel = f0 + (1.0 - f0) * (omz2 * omz2 * one_minus_z);
        let rim_white = fx_pow_safe(one_minus_z, 11.5);
        let rim_inner = fx_pow_safe(one_minus_z, 4.4);

        // Animated studio key light & caustic glide when motion > 0.
        let light_yaw = select(0.0, sin(t * 0.78) * 0.38 * m, has_motion);
        let light_pitch = select(0.0, cos(t * 0.56) * 0.18 * m, has_motion);
        let l1_raw = vec3<f32>(-0.52 + light_yaw, -0.62 + light_pitch, 0.59);
        let l1 = l1_raw * inverseSqrt(max(dot(l1_raw, l1_raw), 1e-6));
        let l2_raw = vec3<f32>(0.56 - light_yaw * 0.85, 0.58 - light_pitch * 0.72, 0.58);
        let l2 = l2_raw * inverseSqrt(max(dot(l2_raw, l2_raw), 1e-6));

        // Studio softbox reflection + sharp dual-lobe specular glint.
        let softbox_main = glass_orb_softbox(refl, l1, vec2<f32>(0.21, 0.105), 0.048, 0.060);
        let h1_raw = l1 + vec3<f32>(0.0, 0.0, 1.0);
        let h1 = h1_raw * inverseSqrt(max(dot(h1_raw, h1_raw), 1e-6));
        let h2_raw = l2 + vec3<f32>(0.0, 0.0, 1.0);
        let h2 = h2_raw * inverseSqrt(max(dot(h2_raw, h2_raw), 1e-6));
        let ndh1 = max(dot(n, h1), 0.0);
        let spec_tight = fx_pow_safe(ndh1, 155.0) * 0.94;
        let spec_broad = fx_pow_safe(ndh1, 22.0) * 0.10;
        let spec_second = fx_pow_safe(max(dot(n, h2), 0.0), 96.0) * 0.10;

        // Asymmetric internal caustic crescent linked to IOR focus.
        let caustic_align = max(dot(n, l2), 0.0);
        let caustic_band = fx_sstep(0.62, 0.94, r) * (1.0 - fx_sstep(0.955, 0.996, r));
        let caustic_glow = fx_pow_safe(caustic_align, 5.8) * caustic_band * (0.64 + 0.52 * ctx.param_b);
        let caustic_tint = mix(vec3<f32>(0.88, 0.96, 1.0), refr_col * 1.40 + vec3<f32>(0.18, 0.22, 0.28), 0.52);

        // Prismatic spectral fringe hugging the inner grazing limb.
        let rim_angle = fx_atan2_safe(p.y, p.x) + select(0.0, t * 0.55 * m, has_motion);
        let prism_rgb = vec3<f32>(
            0.5 + 0.5 * cos(rim_angle * 2.0),
            0.5 + 0.5 * cos(rim_angle * 2.0 + 2.0943951),
            0.5 + 0.5 * cos(rim_angle * 2.0 + 4.1887902)
        );
        let rim_dir_boost = 0.58 + 0.42 * max(dot(fx_norm_safe(p, vec2<f32>(1.0, 0.0)), fx_norm_safe(l1.xy, vec2<f32>(-0.7, -0.7))), 0.0);
        let chromatic_limb = prism_rgb * (rim_inner * 0.42 * fresnel_amt * (1.0 - rim_white * 0.65));
        let razor_white_rim = vec3<f32>(0.99, 0.995, 1.0) * (rim_white * 1.12 * fresnel_amt * rim_dir_boost);

        // Combine optical layers inside the crystal sphere.
        var orb_col = mix(refr_col, env_col * 1.10, clamp(fresnel * 0.44 * fresnel_amt, 0.0, 0.54));
        orb_col = orb_col + caustic_tint * caustic_glow;
        orb_col = orb_col + chromatic_limb + razor_white_rim;
        let spec_total = (softbox_main * 0.60 + spec_tight + spec_broad + spec_second) * (0.55 + 0.45 * fresnel_amt);
        orb_col = orb_col + vec3<f32>(0.99, 0.995, 1.0) * spec_total;
        orb_col = fx_soft_shoulder(orb_col);

        if (inside >= 0.999) {
            out_col = orb_col;
        } else {
            let bg_col = glass_orb_exterior(ctx.uv, ctx.chroma, p_aspect, radius, r);
            out_col = mix(bg_col, orb_col, inside);
        }
    } else {
        out_col = glass_orb_exterior(ctx.uv, ctx.chroma, p_aspect, radius, r);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
