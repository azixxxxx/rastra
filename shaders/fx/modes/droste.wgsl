// MIT - Rastra v2.3.0 FX Mode 54: `droste`
// Escher-inspired conformal complex-logarithmic recursive Droste spiral with
// seamless mirrored UV mapping, periodic concentric frame depth shading,
// anti-aliased spiral seam & center singularity, and infinite zoom-twist motion.

fn fx_droste_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    let t = fract(uv * 0.5) * 2.0;
    return vec2<f32>(1.0, 1.0) - abs(t - vec2<f32>(1.0, 1.0));
}

fn fx_droste_sample_annulus(
    u_rel: f32,
    v_ang: f32,
    r1: f32,
    log_ratio: f32,
    inv_aspect: f32,
    chroma: f32,
) -> vec3<f32> {
    let r_map = r1 * exp(clamp(u_rel, 0.0, 1.0) * log_ratio);
    let z_map = vec2<f32>(cos(v_ang), sin(v_ang)) * r_map;
    let raw_uv = vec2<f32>(z_map.x * inv_aspect + 0.5, z_map.y + 0.5);
    let safe_uv = fx_droste_mirror_uv(raw_uv);
    return fx_sample_rgb(safe_uv, chroma);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 0.001);

    // Annulus inner/outer radii in aspect-corrected centered space (y in [-0.5, 0.5]).
    // param_a controls recursion tightness (ring ratio); scale frames the overall spiral.
    let r1 = mix(0.18, 0.34, ctx.param_a);
    let r2 = mix(0.62, 0.78, 1.0 - ctx.param_a * 0.35);
    let log_r1 = log(max(r1, 1e-5));
    let log_ratio = log(max(r2 / max(r1, 1e-4), 1.25));

    // Exact period-preserving conformal twist factor:
    // M = [[1, beta], [-beta, 1]] maps (0, 2*pi) -> (N * log_ratio, 2*pi).
    let branches = select(1.0, 2.0, ctx.param_b > 0.78);
    let twist_sign = select(1.0, -1.0, ctx.param_b < 0.22);
    let beta = twist_sign * branches * log_ratio / FX_TAU;

    // Aspect-corrected centered coordinate z.
    let zoom = clamp(ctx.scale, 0.35, 2.5);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0) / zoom;
    let r = length(p);
    let log_r = log(max(r, 1e-5));
    let theta = fx_atan2_safe(p.y, p.x);

    // Smooth infinite inward zoom + conformal rotation when ctx.motion > 0.0.
    // Bit-exact 0.0 when ctx.motion == 0.0 because ctx.time == fx_motion_phase(motion, speed).
    let zoom_shift = select(0.0, ctx.time * (0.55 + 0.45 * ctx.motion) * log_ratio, ctx.motion > 0.0001);
    let rot_offset = (ctx.param_b - 0.5) * 1.2;

    let wx = log_r - zoom_shift;
    let wy = theta + rot_offset;

    // Conformal complex-log spiral transform (angle-preserving, zero branch-cut seam).
    let u_prime = wx + beta * wy;
    let v_prime = wy - beta * wx;

    // Wrap u_prime into [0, 1) within the [log(r1), log(r2)] annulus.
    let layer_f = (u_prime - log_r1) / log_ratio;
    let u_rel = fract(layer_f);

    // Sample primary spiral coordinate.
    var col = fx_droste_sample_annulus(u_rel, v_prime, r1, log_ratio, inv_aspect, ctx.chroma);

    // Anti-alias the recursive frame transition near u_rel = 0 / 1 so every loop edge is crisp & clean.
    let aa_width = clamp(0.022 / max(r * 1.4, 0.14), 0.012, 0.065);
    if (u_rel < aa_width) {
        let prev_col = fx_droste_sample_annulus(1.0 - (aa_width - u_rel) * 0.5, v_prime, r1, log_ratio, inv_aspect, ctx.chroma);
        let blend = fx_sstep(0.0, aa_width, u_rel);
        col = mix(prev_col, col, 0.5 + 0.5 * blend);
    } else if (u_rel > 1.0 - aa_width) {
        let next_col = fx_droste_sample_annulus((u_rel - (1.0 - aa_width)) * 0.5, v_prime, r1, log_ratio, inv_aspect, ctx.chroma);
        let blend = fx_sstep(1.0 - aa_width, 1.0, u_rel);
        col = mix(col, next_col, 0.5 * blend);
    }

    // Periodic concentric frame depth shading (scrolls seamlessly with zero layer-popping).
    let depth_amt = mix(0.22, 0.72, ctx.param_c);
    // Subtle outer-edge contact shadow cast by the enclosing recursive frame.
    let outer_shadow = fx_sstep(0.84, 1.0, u_rel);
    // Subtle inner-edge bevel highlight catching light along the spiral lip.
    let inner_rim = (1.0 - fx_sstep(0.0, 0.08, u_rel)) * fx_sstep(0.0, 0.018, u_rel);
    // Gentle mid-loop tonal gradient for 3D recursive depth separation.
    let loop_curve = 0.90 + 0.14 * sin(u_rel * FX_PI);

    let lum = fx_luma(col);
    let shadow_tint = mix(col * 0.42, col * col * 0.65, 0.5);
    col = mix(col * loop_curve, shadow_tint, outer_shadow * depth_amt * 0.68);
    let rim_col = mix(col + vec3<f32>(0.18, 0.19, 0.21), ctx.tint * 0.9 + vec3<f32>(0.15), 0.25);
    col = mix(col, rim_col, inner_rim * depth_amt * (0.28 + 0.35 * lum));

    // Smoothly soften the innermost optical singularity (r -> 0) to prevent sub-pixel Moire.
    let center_blend = 1.0 - fx_sstep(0.006, 0.032, r);
    if (center_blend > 0.001) {
        let center_src = fx_sample_rgb(vec2<f32>(0.5, 0.5), ctx.chroma);
        let vortex_col = mix(center_src * 0.72, col, 0.35);
        col = mix(col, vortex_col, center_blend);
    }

    // Respect color_mix (1.0 = vivid source colors, lower = tint-harmonized monochrome).
    let mono = ctx.tint * (0.18 + 0.92 * fx_luma(col));
    col = mix(mono, col, ctx.color_mix);

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
