// MIT - Rastra v2.3.0 FX Mode 66: `glass_orb` (GLASS ORB - Studio Crystal Optical Lens Ball)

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
    // Strictly monotonic spherical lens refraction using Snell normal z = sqrt(1 - r^2)
    let k = clamp((1.0 - eta) * refr_power, 0.08, 0.62);
    let edge_bend = 1.0 - z;
    let scale_r = (1.0 - k * z) + disp_shift * edge_bend;
    let p_refr = p * scale_r;
    return center + vec2<f32>(p_refr.x / aspect, p_refr.y) * radius + parallax_uv;
}

fn glass_orb_dof_blur(uv: vec2<f32>, res: vec2<f32>, blur_px: f32, chroma: f32) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / max(res, vec2<f32>(1.0, 1.0));
    let r1 = blur_px * 0.55;
    let r2 = blur_px * 1.05;

    var acc = fx_sample_rgb(uv, chroma * 0.35) * 0.16;
    // Inner ring (4 rotated taps)
    acc = acc + fx_sample(uv + vec2<f32>(0.9239, 0.3827) * r1 * inv_res) * 0.09;
    acc = acc + fx_sample(uv + vec2<f32>(-0.3827, 0.9239) * r1 * inv_res) * 0.09;
    acc = acc + fx_sample(uv + vec2<f32>(-0.9239, -0.3827) * r1 * inv_res) * 0.09;
    acc = acc + fx_sample(uv + vec2<f32>(0.3827, -0.9239) * r1 * inv_res) * 0.09;
    // Outer ring (8 circular bokeh taps)
    acc = acc + fx_sample(uv + vec2<f32>(1.0, 0.0) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(0.7071, 0.7071) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(0.0, 1.0) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(-0.7071, 0.7071) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(-1.0, 0.0) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(-0.7071, -0.7071) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(0.0, -1.0) * r2 * inv_res) * 0.06;
    acc = acc + fx_sample(uv + vec2<f32>(0.7071, -0.7071) * r2 * inv_res) * 0.06;
    return acc;
}

fn glass_orb_softbox(refl: vec3<f32>, light_dir: vec3<f32>, half_size: vec2<f32>, corner_r: f32, softness: f32) -> f32 {
    let up_ref = vec3<f32>(0.0, 1.0, 0.0);
    let side = normalize(cross(up_ref, light_dir));
    let up = cross(light_dir, side);
    let proj_z = dot(refl, light_dir);
    if (proj_z <= 0.08) {
        return 0.0;
    }
    let plane = vec2<f32>(dot(refl, side), dot(refl, up)) / max(proj_z, 0.25);
    let inner = max(half_size - vec2<f32>(corner_r, corner_r), vec2<f32>(0.01, 0.01));
    let q = abs(plane) - inner;
    let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - corner_r;
    return 1.0 - fx_sstep(-softness, softness, d);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let t = select(0.0, ctx.time, has_motion);

    // Gentle orbital parallax float & subtle breathing when motion > 0 (bit-exact static when motion == 0)
    let drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(t * 0.85) * 0.058 + cos(t * 0.42) * 0.018, cos(t * 0.64) * 0.036) * m,
        has_motion
    );
    let breathe = select(1.0, 1.0 + sin(t * 1.15) * 0.022 * m, has_motion);
    let center = vec2<f32>(0.5, 0.5) + drift;

    // Orb radius responsive to param_a, scale & density
    let dens_mod = clamp((ctx.density - 80.0) * 0.0006, -0.03, 0.03);
    let radius = clamp(
        (0.28 + 0.14 * ctx.param_a + (clamp(ctx.scale, 0.5, 1.8) - 1.0) * 0.08 + dens_mod) * breathe,
        0.18,
        0.46
    );

    let delta = ctx.uv - center;
    let p_aspect = vec2<f32>(delta.x * aspect, delta.y);
    let dist = length(p_aspect);
    let r = dist / max(radius, 1e-4);

    // Anti-aliased sphere silhouette mask
    let aa = clamp(1.35 / max(min(ctx.res.x, ctx.res.y) * radius, 1.0), 0.0014, 0.014);
    let inside = 1.0 - fx_sstep(1.0 - aa, 1.0 + aa, r);

    // --- Exterior: Atmospheric shallow-DoF blur + soft contact shadow & subtle caustic spill ---
    let dof_strength = 0.45 + 0.95 * ctx.param_c;
    let edge_ramp = fx_sstep(0.92, 1.45, r);
    let blur_px = (4.5 + 5.5 * dof_strength) * ctx.px_scale * (0.65 + 0.35 * edge_ramp);
    var bg_col = glass_orb_dof_blur(ctx.uv, ctx.res, blur_px, ctx.chroma);

    // Gentle atmospheric vignette outside the orb so the crystal lens pops
    let bg_vignette = 1.0 - fx_sstep(0.98, 2.35, r) * (0.12 + 0.10 * ctx.param_c);
    bg_col = bg_col * bg_vignette;

    // Soft elliptical drop/contact shadow beneath & slightly behind the suspended orb
    let sh_off = vec2<f32>(0.03, 0.22) * radius;
    let sh_vec = (p_aspect - sh_off) / max(radius, 1e-4);
    let sh_ell = length(vec2<f32>(sh_vec.x * 0.88, sh_vec.y * 1.12));
    let drop_shadow = (1.0 - fx_sstep(0.68, 1.38, sh_ell)) * (0.34 + 0.22 * ctx.param_c);

    // Tight ambient-occlusion rim right outside the glass silhouette
    let rim_ao = (1.0 - fx_sstep(0.98, 1.12, r)) * fx_sstep(0.92, 1.02, r) * 0.26;
    bg_col = bg_col * clamp(1.0 - drop_shadow - rim_ao, 0.40, 1.0);

    // Subtle focused caustic light patch cast onto the lower-right background
    let caust_off = vec2<f32>(0.24, 0.46) * radius;
    let caust_d = length((p_aspect - caust_off) / max(radius, 1e-4));
    let cast_caustic = (1.0 - fx_sstep(0.06, 0.62, caust_d)) * fx_sstep(0.95, 1.12, r) * (0.11 + 0.08 * ctx.param_b);
    let bg_luma_ref = fx_luma(fx_sample(center));
    bg_col = bg_col + vec3<f32>(0.90, 0.95, 1.0) * (cast_caustic * (0.35 + 0.65 * bg_luma_ref));

    if (inside <= 0.0005) {
        return clamp(bg_col, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // --- Interior: Physically grounded crystal sphere optics ---
    let p_clamped = p_aspect / max(max(radius, dist), 1e-4);
    let p = select(p_aspect / max(radius, 1e-4), p_clamped, r > 1.0);
    let r2 = min(dot(p, p), 1.0);
    let z = sqrt(max(1.0 - r2, 0.0));
    let n = vec3<f32>(p.x, p.y, z);
    let view_in = vec3<f32>(0.0, 0.0, -1.0);

    // Snell refraction with Cauchy spectral RGB dispersion concentrated near grazing limb
    let ior = mix(1.38, 1.62, ctx.param_a);
    let eta = 1.0 / ior;
    let refr_power = mix(1.05, 1.52, ctx.param_a);
    let disp_edge = (0.018 + 0.036 * ctx.param_b + 0.034 * ctx.chroma) * (0.35 + 0.65 * r2);

    let parallax_uv = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(-drift.x * 0.42, -drift.y * 0.42),
        has_motion
    );

    let uv_r = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 1.015, refr_power, disp_edge, parallax_uv);
    let uv_g = glass_orb_refract_uv(center, p, z, radius, aspect, eta, refr_power, 0.0, parallax_uv);
    let uv_b = glass_orb_refract_uv(center, p, z, radius, aspect, eta * 0.985, refr_power, -disp_edge, parallax_uv);

    var refr_col = vec3<f32>(
        fx_sample(uv_r).r,
        fx_sample(uv_g).g,
        fx_sample(uv_b).b
    );

    // Crisp crystal clarity & gentle contrast boost inside the lens
    let refr_luma = fx_luma(refr_col);
    refr_col = mix(vec3<f32>(refr_luma), refr_col, 1.12);
    refr_col = clamp((refr_col - vec3<f32>(0.5)) * 1.06 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));

    // Optical glass body tint & subtle internal total-internal-reflection dark bevel at limb
    let glass_tint = mix(
        vec3<f32>(0.94, 0.98, 1.0),
        mix(vec3<f32>(0.94, 0.98, 1.0), ctx.tint, 0.42),
        1.0 - ctx.color_mix * 0.65
    );
    let path_abs = 1.0 - 0.13 * fx_pow_safe(1.0 - z, 1.7);
    let tir_bevel = fx_sstep(0.87, 0.985, r) * (1.0 - fx_sstep(0.985, 1.0, r));
    refr_col = refr_col * glass_tint * path_abs * (1.0 - tir_bevel * 0.22);

    // Environment reflection sample (curved mirror reflection of surrounding scene)
    let refl = reflect(view_in, n);
    let env_uv = clamp(center + vec2<f32>(refl.x / aspect, refl.y) * (radius * 1.32), vec2<f32>(0.0), vec2<f32>(1.0));
    let env_col = fx_sample(env_uv);

    // Schlick Fresnel reflection & luminous crystal rim glow
    let f0 = 0.045;
    let one_minus_z = clamp(1.0 - z, 0.0, 1.0);
    let omz2 = one_minus_z * one_minus_z;
    let fresnel = f0 + (1.0 - f0) * (omz2 * omz2 * one_minus_z);
    let rim_wide = fx_pow_safe(one_minus_z, 3.2);
    let rim_sharp = fx_pow_safe(one_minus_z, 7.2);

    // Animated studio key light & caustic glide when motion > 0
    let light_yaw = select(0.0, sin(t * 0.72) * 0.34 * m, has_motion);
    let light_pitch = select(0.0, cos(t * 0.54) * 0.16 * m, has_motion);
    let l1 = normalize(vec3<f32>(-0.52 + light_yaw, -0.62 + light_pitch, 0.59));
    let l2 = normalize(vec3<f32>(0.54 - light_yaw * 0.8, 0.58 - light_pitch * 0.7, 0.58));

    // Curved studio softbox window reflection + crisp Blinn-Phong specular core
    let softbox_main = glass_orb_softbox(refl, l1, vec2<f32>(0.26, 0.13), 0.06, 0.075);
    let h1 = normalize(l1 + vec3<f32>(0.0, 0.0, 1.0));
    let ndh1 = max(dot(n, h1), 0.0);
    let spec_core = fx_pow_safe(ndh1, 110.0);
    let spec_sheen = fx_pow_safe(ndh1, 18.0) * 0.13;

    // Subtle secondary studio rim strip along upper-right curve
    let fill_dir = normalize(vec3<f32>(0.76 - light_yaw * 0.45, -0.38 + light_pitch * 0.45, 0.52));
    let softbox_fill = glass_orb_softbox(refl, fill_dir, vec2<f32>(0.06, 0.24), 0.04, 0.095) * 0.26;

    // Secondary internal caustic crescent reflection (focused light along opposite inner wall)
    let caustic_align = max(dot(n, l2), 0.0);
    let caustic_band = fx_sstep(0.50, 0.93, r) * (1.0 - fx_sstep(0.93, 0.996, r));
    let caustic_glow = fx_pow_safe(caustic_align, 4.8) * caustic_band * (0.64 + 0.42 * ctx.param_b);
    let caustic_tint = mix(vec3<f32>(0.84, 0.95, 1.0), refr_col * 1.40 + vec3<f32>(0.20, 0.24, 0.30), 0.55);

    // Subtle prismatic Fresnel dispersion along the outer crystal rim
    let rim_angle = fx_atan2_safe(p.y, p.x) + select(0.0, t * 0.55 * m, has_motion);
    let prism_rgb = vec3<f32>(
        0.5 + 0.5 * cos(rim_angle * 2.0),
        0.5 + 0.5 * cos(rim_angle * 2.0 + 2.0943951),
        0.5 + 0.5 * cos(rim_angle * 2.0 + 4.1887902)
    );
    let rim_col = mix(vec3<f32>(0.88, 0.96, 1.0), prism_rgb, 0.20 + 0.26 * ctx.param_b);
    let rim_dir_boost = 0.55 + 0.45 * max(dot(normalize(vec2<f32>(p.x, p.y) + vec2<f32>(1e-5, 0.0)), normalize(l1.xy)), 0.0);
    let rim_emit = rim_col * (rim_wide * 0.34 + rim_sharp * 0.66) * rim_dir_boost * (0.75 + 0.5 * ctx.param_b);

    // Combine optical layers inside the crystal sphere
    var orb_col = mix(refr_col, env_col * 1.15, clamp(fresnel * 0.52, 0.0, 0.52));
    orb_col = orb_col + caustic_tint * caustic_glow;
    orb_col = orb_col + rim_emit;
    orb_col = orb_col + vec3<f32>(0.98, 0.99, 1.0) * (softbox_main * 0.68 + spec_core * 0.85 + spec_sheen + softbox_fill);
    orb_col = fx_soft_shoulder(orb_col);

    return clamp(mix(bg_col, orb_col, inside), vec3<f32>(0.0), vec3<f32>(1.0));
}
