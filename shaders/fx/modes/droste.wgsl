// MIT - Rastra v2.3.0 FX Mode 54: `droste` (Conformal Recursive Spiral Aperture Zoom)
// Tightly framed Escher complex-logarithmic spiral without exposed corner mirror stripes,
// clean circular optical recursion borders, delicate lip dispersion, and <= 4 taps total.

fn fx_droste_annulus_uv(
    u_rel: f32,
    v_ang: f32,
    r1: f32,
    log_ratio: f32,
    inv_aspect: f32,
) -> vec2<f32> {
    let r_map = r1 * exp(clamp(u_rel, 0.0, 1.0) * log_ratio);
    let z_map = vec2<f32>(cos(v_ang), sin(v_ang)) * r_map;
    let raw_uv = vec2<f32>(z_map.x * inv_aspect + 0.5, z_map.y + 0.5);
    return fx_mirror_uv(raw_uv);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 0.001);

    // Tightened annulus radii & generous zoom keep outer corners clean (no exposed mirror stripes).
    let r1 = mix(0.24, 0.40, ctx.param_a);
    let r2 = mix(0.84, 0.96, 1.0 - ctx.param_a * 0.25);
    let log_r1 = log(max(r1, 1e-5));
    let log_ratio = log(max(r2 / max(r1, 1e-4), 1.25));

    // Period-preserving conformal spiral twist.
    let branches = select(1.0, 2.0, ctx.param_b > 0.78);
    let twist_sign = select(1.0, -1.0, ctx.param_b < 0.22);
    let beta = twist_sign * branches * log_ratio / FX_TAU;

    let zoom = clamp(ctx.scale * 1.28, 0.55, 2.60);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0) / zoom;
    let r = length(p);
    let log_r = log(max(r, 1e-5));
    let theta = fx_atan2_safe(p.y, p.x);

    // Bit-exact static when ctx.motion == 0.0; smooth infinite inward spiral zoom when > 0.
    let has_motion = ctx.motion > 0.0001;
    let zoom_shift = select(0.0, ctx.time * (0.55 + 0.45 * ctx.motion) * log_ratio, has_motion);
    let rot_offset = (ctx.param_b - 0.5) * 1.2;

    let wx = log_r - zoom_shift;
    let wy = theta + rot_offset;

    let u_prime = wx + beta * wy;
    let v_prime = wy - beta * wx;

    let layer_f = (u_prime - log_r1) / log_ratio;
    let u_rel = fract(layer_f);

    // Primary annulus tap (1 tap).
    let main_uv = fx_droste_annulus_uv(u_rel, v_prime, r1, log_ratio, inv_aspect);
    var col = fx_sample(main_uv);

    // Clean circular border anti-aliasing & delicate optical lip dispersion (<= 4 taps total).
    let aa_width = clamp(0.018 / max(r * 1.5, 0.14), 0.010, 0.055);
    let radial_dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));
    let disp_vec = vec2<f32>(radial_dir.x * inv_aspect, radial_dir.y) * (0.0042 + 0.008 * ctx.chroma);

    if (u_rel < aa_width) {
        let prev_uv = fx_droste_annulus_uv(1.0 - (aa_width - u_rel) * 0.5, v_prime, r1, log_ratio, inv_aspect);
        let prev_col = fx_sample(prev_uv);
        let blend = fx_sstep(0.0, aa_width, u_rel);
        col = mix(prev_col, col, 0.5 + 0.5 * blend);
    } else if (u_rel > 1.0 - aa_width) {
        let next_uv = fx_droste_annulus_uv((u_rel - (1.0 - aa_width)) * 0.5, v_prime, r1, log_ratio, inv_aspect);
        let next_col = fx_sample(next_uv);
        let blend = fx_sstep(1.0 - aa_width, 1.0, u_rel);
        col = mix(col, next_col, 0.5 * blend);
    } else if (u_rel < 0.065 && (ctx.param_c > 0.20 || ctx.chroma > 0.0001)) {
        // Delicate optical lip dispersion right inside each circular aperture rim (+2 taps => 3 total).
        let lip_w = (1.0 - fx_sstep(0.015, 0.065, u_rel)) * (0.35 + 0.65 * ctx.param_c);
        let cr = fx_sample(fx_mirror_uv(main_uv + disp_vec)).r;
        let cb = fx_sample(fx_mirror_uv(main_uv - disp_vec)).b;
        col = mix(col, vec3<f32>(cr, col.g, cb), lip_w * 0.65);
    }

    // Adaptive exposure keeps nested dark turns rich without muddying bright scenes.
    col = fx_adaptive_exposure(col, fx_luma(col));

    // Sleek Oklab depth attenuation & crisp delicate circular border rim (no heavy gray cutout).
    let depth_amt = mix(0.20, 0.68, ctx.param_c);
    let outer_shadow = fx_sstep(0.86, 1.0, u_rel);
    let inner_rim = (1.0 - fx_sstep(0.0, 0.032, u_rel)) * fx_sstep(0.0, 0.009, u_rel);
    let loop_curve = 0.94 + 0.09 * sin(u_rel * FX_PI);

    let lum = fx_luma(col);
    let deep_col = col * 0.56;
    col = fx_mix_oklab(col * loop_curve, deep_col, outer_shadow * depth_amt * 0.36);

    let rim_tint = mix(vec3<f32>(0.92, 0.96, 1.0), col + vec3<f32>(0.24), 0.45);
    col = mix(col, rim_tint, inner_rim * depth_amt * (0.24 + 0.30 * lum));

    // Tightened center singularity softening (0.004..0.022).
    let center_blend = 1.0 - fx_sstep(0.004, 0.022, r);
    if (center_blend > 0.001) {
        let center_src = fx_sample(vec2<f32>(0.5, 0.5));
        col = mix(col, mix(center_src * 0.80, col, 0.40), center_blend);
    }

    let mono = ctx.tint * (0.18 + 0.90 * fx_luma(col));
    col = fx_mix_oklab(mono, col, ctx.color_mix);

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
