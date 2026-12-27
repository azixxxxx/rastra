// MIT - Rastra v2.3.0 FX Mode 34: `shape_dots` (DOTS — Continuous Photo Overlay Dot Matrix)
// Preserves continuous photography via fx_adaptive_exposure + fx_overlay_composite,
// with luminous warm highlight dots, refined subtle graphic dots on bright clouds, tight rim halo,
// and image-aware travelling luminance wave when ctx.motion > 0.0.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let p_px = p * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell stencil (1 chroma center + 4 cardinal neighbors for mean_luma, edge & peak bleed).
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let n_r = fx_sample(clamp(center_uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_l = fx_sample(clamp(center_uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_d = fx_sample(clamp(center_uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_u = fx_sample(clamp(center_uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(src);
    let lr = fx_luma(n_r);
    let ll = fx_luma(n_l);
    let ld = fx_luma(n_d);
    let lu = fx_luma(n_u);
    let mean_luma = clamp(l0 * 0.36 + (lr + ll + ld + lu) * 0.16, 0.0, 1.0);
    let edge = clamp(length(vec2<f32>(lr - ll, ld - lu)) * 0.70710678, 0.0, 1.0);

    let cell_exp = fx_adaptive_exposure(src, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.42));

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(l_exp, 0.62 * p_exp) + 0.14 * e_gate, 0.0, 1.0);
    let color_vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var drive = base_drive;
    var radius_mod = 1.0;
    var shimmer_gain = 1.0;
    var halo_pulse = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let salient = clamp(0.40 + 0.65 * fx_sstep(0.08, 0.85, base_drive) + 0.30 * color_vivid, 0.0, 1.40);
        let wave_coord = center_uv.x * 7.2 - center_uv.y * 4.0 + sin(center_uv.y * 4.6 + phase * 0.7) * 0.45;
        let travel = sin(wave_coord - phase * 2.6);
        let cell_ph = fx_hash21(cid + vec2<f32>(17.3, 41.9)) * FX_TAU;
        let sparkle = sin(phase * 3.3 + cell_ph);
        let breath = (travel * 0.70 + sparkle * 0.30) * ctx.motion * salient;

        drive = clamp(base_drive + breath * 0.24, 0.0, 1.0);
        radius_mod = clamp(1.0 + breath * 0.34, 0.62, 1.38);
        shimmer_gain = clamp(1.0 + (travel * 0.62 + sparkle * 0.38) * 0.50 * ctx.motion * salient, 0.55, 1.65);
        halo_pulse = clamp(1.0 + (0.25 + 0.75 * travel) * 0.58 * ctx.motion * salient, 0.72, 1.88);
    }

    let vis = fx_sstep(0.035, 0.22, drive + 0.06 * e_gate);
    let hi_flat = fx_sstep(0.60, 0.86, fx_luma(src_exp)) * (1.0 - e_gate * 0.50);
    // Keep pure blazing highlights (moon, specular peaks) luminous; refine dot size on bright flat areas.
    let pure_peak = fx_sstep(0.84, 0.94, l0);
    let neg_zone = hi_flat * (1.0 - pure_peak * 0.72);

    let size_scale = 0.78 + 0.44 * ctx.param_a;
    let base_rad = (0.085 + 0.34 * sqrt(drive) * size_scale) * cell * radius_mod;
    let rad_px = clamp(mix(base_rad, min(base_rad, 0.25 * cell), neg_zone), 1.0, 0.44 * cell);
    let dist_px = length(p_px);
    let d_px = dist_px - rad_px;
    let dot_cov = (1.0 - fx_sstep(-0.65, 0.65, d_px)) * vis;
    // Soften negative dot alpha on bright clouds/walls so they read as refined halftone, never harsh black pox.
    let dot_mask = dot_cov * mix(1.0, 0.36, neg_zone);

    // Luminous warm highlight dots on dark/midtones, refined cool-slate dots on bright clouds.
    let hi_dot = fx_sstep(0.52, 0.94, drive);
    let warm_core = mix(
        cell_exp,
        cell_exp * vec3<f32>(1.04, 0.98, 0.88) + vec3<f32>(0.15, 0.12, 0.06),
        hi_dot * 0.46
    );
    let mono_ink = ctx.tint * (0.42 + 0.78 * drive);
    let pos_ink = clamp(mix(mono_ink, warm_core * (1.08 + 0.22 * ctx.param_b), ctx.color_mix) * shimmer_gain, vec3<f32>(0.0), vec3<f32>(1.0));
    let dot_ink = mix(pos_ink, src_exp * 0.18, neg_zone);

    // Tight bounded analytic rim halo (self + peak bleed from bright cardinal neighbors).
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.48 * cell, dist_px);
    var halo = pos_ink * (0.34 * fx_sstep(0.46, 0.86, drive) / (1.0 + 1.8 * d_out * d_out)) * bound_fade;

    let hr = fx_sstep(0.76, 0.98, lr) / (1.0 + 1.6 * dot(p_px - vec2<f32>(cell, 0.0), p_px - vec2<f32>(cell, 0.0)) / max(cell * cell * 0.08, 1.0));
    let hl = fx_sstep(0.76, 0.98, ll) / (1.0 + 1.6 * dot(p_px + vec2<f32>(cell, 0.0), p_px + vec2<f32>(cell, 0.0)) / max(cell * cell * 0.08, 1.0));
    let hd = fx_sstep(0.76, 0.98, ld) / (1.0 + 1.6 * dot(p_px - vec2<f32>(0.0, cell), p_px - vec2<f32>(0.0, cell)) / max(cell * cell * 0.08, 1.0));
    let hu = fx_sstep(0.76, 0.98, lu) / (1.0 + 1.6 * dot(p_px + vec2<f32>(0.0, cell), p_px + vec2<f32>(0.0, cell)) / max(cell * cell * 0.08, 1.0));
    halo = halo + (n_r * hr + n_l * hl + n_d * hd + n_u * hu) * 0.22;
    let glow_rgb = halo * (0.55 + 0.70 * ctx.param_b) * halo_pulse * (1.0 - neg_zone * 0.85);

    let bg_keep = mix(0.82, 0.94, ctx.param_c);
    let composed = fx_overlay_composite(src_exp, dot_mask, dot_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
