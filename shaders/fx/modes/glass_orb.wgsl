// MIT - Rastra v2.3.0 FX Mode 66: `glass_orb` (Monumental Studio Crystal Lens Sphere)
// Huge ~80% frame-height crystal sphere with sharp exterior by default (<= 4 taps),
// bold spherical Snell fisheye refraction, vivid chromatic inner limb, razor-sharp white
// Fresnel rim, and crisp asymmetric internal caustic.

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
    let k = clamp((1.0 - eta) * refr_power, 0.12, 0.70);
    let edge_bend = 1.0 - z;
    let scale_r = (1.0 - k * z) + disp_shift * edge_bend;
    let p_refr = p * scale_r;
    return fx_mirror_uv(center + vec2<f32>(p_refr.x / aspect, p_refr.y) * radius + parallax_uv);
}

fn glass_orb_softbox(refl: vec3<f32>, light_dir: vec3<f32>, half_size: vec2<f32>, corner_r: f32, softness: f32) -> f32 {
    let up_ref = vec3<f32>(0.0, 1.0, 0.0);
    let side = normalize(cross(up_ref, light_dir));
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

fn fx_apply(ctx: FxContext) -> vec3<f32> {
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

    // Monumental gallery proportion (~80% viewport height on landscape; unclipped on portrait).
    let scale_mod = clamp(ctx.scale, 0.65, 1.45);
    let max_r = min(0.485, 0.46 * aspect);
    let min_r = min(0.24, max_r);
    let radius = clamp((0.355 + 0.125 * ctx.param_a) * mix(1.0, scale_mod, 0.45) * breathe, min_r, max_r);

    let delta = ctx.uv - center;
    let p_aspect = vec2<f32>(delta.x * aspect, delta.y);
    let dist = length(p_aspect);
    let r = dist / max(radius, 1e-4);

    // Anti-aliased crystal sphere silhouette mask.
    let aa = clamp(1.25 / max(min(ctx.res.x, ctx.res.y) * radius, 1.0), 0.0012, 0.012);
    let inside = 1.0 - fx_sstep(1.0 - aa, 1.0 + aa, r);

    // --- Exterior: Crisp background by default (0 extra taps), optional 4-tap DoF if param_c > 0.60 ---
    var bg_col = ctx.rgb;
    if (inside < 0.999) {
        if (ctx.param_c > 0.60) {
            let dof_t = fx_sstep(0.60, 1.0, ctx.param_c);
            let blur_r = (3.8 * dof_t * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0));
            let b0 = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(blur_r.x, blur_r.y)));
            let b1 = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(-blur_r.x, blur_r.y)));
            let b2 = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(blur_r.x, -blur_r.y)));
            let b3 = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(-blur_r.x, -blur_r.y)));
            bg_col = mix(ctx.rgb, (b0 + b1 + b2 + b3) * 0.25, dof_t * 0.72);
        }

        // Subtle contact shadow & ambient occlusion rim right outside the crystal silhouette.
        let sh_off = vec2<f32>(0.025, 0.16) * radius;
        let sh_vec = (p_aspect - sh_off) / max(radius, 1e-4);
        let sh_ell = length(vec2<f32>(sh_vec.x * 0.92, sh_vec.y * 1.08));
        let drop_shadow = (1.0 - fx_sstep(0.76, 1.32, sh_ell)) * (0.24 + 0.16 * ctx.param_c);
        let rim_ao = (1.0 - fx_sstep(0.99, 1.09, r)) * fx_sstep(0.94, 1.01, r) * 0.22;
        bg_col = bg_col * clamp(1.0 - drop_shadow - rim_ao, 0.48, 1.0);
    }

    var out_col = bg_col;
    if (inside > 0.0005) {
        // --- Interior: Photorealistic crystal sphere optics (4 taps: R, G, B + curved env) ---
        let p_clamped = p_aspect / max(max(radius, dist), 1e-4);
        let p = select(p_aspect / max(radius, 1e-4), p_clamped, r > 1.0);
        let r2 = min(dot(p, p), 1.0);
        let z = sqrt(max(1.0 - r2, 0.0));
        let n = vec3<f32>(p.x, p.y, z);
        let view_in = vec3<f32>(0.0, 0.0, -1.0);

        // Bold spherical Snell fisheye refraction + vivid Cauchy RGB limb dispersion.
        let ior = mix(1.44, 1.74, ctx.param_a);
        let eta = 1.0 / ior;
        let refr_power = mix(1.22, 1.66, ctx.param_a);
        let limb_curve = 0.18 + 0.82 * r2 * r2;
        let disp_edge = (0.045 + 0.055 * ctx.param_b + 0.040 * ctx.chroma) * limb_curve;

        let parallax_uv = select(
            vec2<f32>(0.0, 0.0),
            vec2<f32>(-drift.x * 0.45, -drift.y * 0.45),
            has_motion
        );

        let uv_r = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 1.022, refr_power, disp_edge, parallax_uv);
        let uv_g = glass_orb_refract_uv(center, p, z, radius, aspect, eta, refr_power, 0.0, parallax_uv);
        let uv_b = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 0.978, refr_power, -disp_edge, parallax_uv);

        var refr_col = vec3<f32>(
            fx_sample(uv_r).r,
            fx_sample(uv_g).g,
            fx_sample(uv_b).b
        );

        // Crisp crystal clarity & adaptive exposure headroom (keeps white rim razor-sharp on bright photos).
        refr_col = fx_adaptive_exposure(refr_col, fx_luma(refr_col));
        let refr_luma = fx_luma(refr_col);
        refr_col = mix(vec3<f32>(refr_luma), refr_col, 1.16);
        refr_col = clamp((refr_col - vec3<f32>(0.5)) * 1.07 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));

        // Optical glass body tint + tight dark TIR inner bevel right inside the white Fresnel edge.
        let glass_tint = mix(
            vec3<f32>(0.96, 0.99, 1.0),
            mix(vec3<f32>(0.96, 0.99, 1.0), ctx.tint, 0.35),
            1.0 - ctx.color_mix * 0.68
        );
        let path_abs = 1.0 - 0.11 * fx_pow_safe(1.0 - z, 1.8);
        let tir_bevel = fx_sstep(0.925, 0.978, r) * (1.0 - fx_sstep(0.985, 1.0, r));
        refr_col = refr_col * glass_tint * path_abs * (1.0 - tir_bevel * 0.34);

        // Curved mirror environment reflection (4th tap).
        let refl = reflect(view_in, n);
        let env_uv = fx_mirror_uv(center + vec2<f32>(refl.x / aspect, refl.y) * (radius * 1.28));
        let env_col = fx_sample(env_uv);

        // Schlick Fresnel reflection & razor-sharp white Fresnel outer rim.
        let f0 = 0.045;
        let one_minus_z = clamp(1.0 - z, 0.0, 1.0);
        let omz2 = one_minus_z * one_minus_z;
        let fresnel = f0 + (1.0 - f0) * (omz2 * omz2 * one_minus_z);
        let rim_white = fx_pow_safe(one_minus_z, 11.0);
        let rim_inner = fx_pow_safe(one_minus_z, 4.2);

        // Animated studio key light & caustic glide when motion > 0.
        let light_yaw = select(0.0, sin(t * 0.78) * 0.38 * m, has_motion);
        let light_pitch = select(0.0, cos(t * 0.56) * 0.18 * m, has_motion);
        let l1 = normalize(vec3<f32>(-0.52 + light_yaw, -0.62 + light_pitch, 0.59));
        let l2 = normalize(vec3<f32>(0.56 - light_yaw * 0.85, 0.58 - light_pitch * 0.72, 0.58));

        // Studio softbox reflection + sharp specular dot.
        let softbox_main = glass_orb_softbox(refl, l1, vec2<f32>(0.22, 0.11), 0.05, 0.065);
        let h1 = normalize(l1 + vec3<f32>(0.0, 0.0, 1.0));
        let ndh1 = max(dot(n, h1), 0.0);
        let spec_core = fx_pow_safe(ndh1, 130.0);
        let spec_sheen = fx_pow_safe(ndh1, 20.0) * 0.11;

        // ONE crisp asymmetric internal caustic crescent opposite the key light.
        let caustic_align = max(dot(n, l2), 0.0);
        let caustic_band = fx_sstep(0.60, 0.94, r) * (1.0 - fx_sstep(0.955, 0.996, r));
        let caustic_glow = fx_pow_safe(caustic_align, 5.5) * caustic_band * (0.78 + 0.45 * ctx.param_b);
        let caustic_tint = mix(vec3<f32>(0.88, 0.96, 1.0), refr_col * 1.45 + vec3<f32>(0.22, 0.26, 0.32), 0.50);

        // Vivid prismatic spectral fringe hugging the inner grazing limb.
        let rim_angle = fx_atan2_safe(p.y, p.x) + select(0.0, t * 0.55 * m, has_motion);
        let prism_rgb = vec3<f32>(
            0.5 + 0.5 * cos(rim_angle * 2.0),
            0.5 + 0.5 * cos(rim_angle * 2.0 + 2.0943951),
            0.5 + 0.5 * cos(rim_angle * 2.0 + 4.1887902)
        );
        let rim_dir_boost = 0.60 + 0.40 * max(dot(fx_norm_safe(p, vec2<f32>(1.0, 0.0)), fx_norm_safe(l1.xy, vec2<f32>(-0.7, -0.7))), 0.0);
        let chromatic_limb = prism_rgb * (rim_inner * (0.30 + 0.34 * ctx.param_b) * (1.0 - rim_white * 0.65));
        let razor_white_rim = vec3<f32>(0.99, 0.995, 1.0) * (rim_white * 1.15 * rim_dir_boost);

        // Combine optical layers inside the crystal sphere.
        var orb_col = mix(refr_col, env_col * 1.12, clamp(fresnel * 0.46, 0.0, 0.46));
        orb_col = orb_col + caustic_tint * caustic_glow;
        orb_col = orb_col + chromatic_limb + razor_white_rim;
        orb_col = orb_col + vec3<f32>(0.99, 0.995, 1.0) * (softbox_main * 0.62 + spec_core * 0.92 + spec_sheen);
        orb_col = fx_soft_shoulder(orb_col);
        out_col = mix(bg_col, orb_col, inside);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
