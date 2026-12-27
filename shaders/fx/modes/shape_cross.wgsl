// MIT - Rastra v2.3.0 FX Mode 35: `shape_cross` (Bauhaus Registration Cross Grid)
// Anti-aliased geometric `+` crosses scaled by cell luminance with specular highlight glow
// and image-aware gradient/wave rotation (`+` <-> `x`) + thickness pulse when `ctx.motion > 0`.

fn fx_shape_cross_box_sdf(p: vec2<f32>, half_ext: vec2<f32>) -> f32 {
    let q = abs(p) - half_ext;
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(6.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res;

    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let lum_c = clamp(fx_luma(src), 0.0, 1.0);

    var p = p_raw;
    var lum_eff = lum_c;
    var thick_pulse = 1.0;
    var glow_pulse = 1.0;

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let step_uv = vec2<f32>(cell, cell) / ctx.res;
        let lum_l = fx_luma(fx_sample(center_uv - vec2<f32>(step_uv.x, 0.0)));
        let lum_r = fx_luma(fx_sample(center_uv + vec2<f32>(step_uv.x, 0.0)));
        let lum_u = fx_luma(fx_sample(center_uv - vec2<f32>(0.0, step_uv.y)));
        let lum_d = fx_luma(fx_sample(center_uv + vec2<f32>(0.0, step_uv.y)));
        let grad = vec2<f32>(lum_r - lum_l, lum_d - lum_u);
        let edge = clamp(length(grad) * 2.2, 0.0, 1.0);
        let grad_angle = fx_atan2_safe(grad.y, grad.x);

        let seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let wave_a = sin(phase * 2.15 + cid.x * 0.14 + cid.y * 0.11 + grad_angle * 0.65 + seed * 1.35);
        let wave_b = cos(phase * 1.55 - cid.x * 0.09 + cid.y * 0.13 + edge * 2.40 + seed * 0.85);

        let rot = (0.38 + 0.62 * edge + 0.22 * lum_c) * (FX_PI * 0.25) * wave_a * ctx.motion;
        let ca = cos(rot);
        let sa = sin(rot);
        p = vec2<f32>(p_raw.x * ca - p_raw.y * sa, p_raw.x * sa + p_raw.y * ca);

        thick_pulse = 1.0 + (0.30 * wave_b + 0.20 * edge * wave_a) * ctx.motion;
        lum_eff = clamp(lum_c + (0.14 * wave_a + 0.09 * wave_b) * ctx.motion * (0.30 + 0.70 * lum_c), 0.0, 1.0);
        glow_pulse = 1.0 + 0.45 * max(wave_b, 0.0) * ctx.motion;
    }

    let lum_curve = sqrt(lum_eff);
    let size_ctrl = 0.74 + 0.52 * ctx.param_a;
    let arm = clamp((0.11 + 0.32 * lum_curve) * size_ctrl, 0.06, 0.44);
    let thick_raw = clamp((0.028 + 0.102 * (lum_eff * 0.65 + lum_curve * 0.35)) * size_ctrl * thick_pulse, 0.022, 0.148);
    let thick = min(thick_raw, arm * 0.38);

    let d_h = fx_shape_cross_box_sdf(p, vec2<f32>(arm, thick));
    let d_v = fx_shape_cross_box_sdf(p, vec2<f32>(thick, arm));
    let d_cross = min(d_h, d_v);

    let aa = clamp(1.05 / max(cell, 4.0), 0.012, 0.08);
    let cov = 1.0 - fx_sstep(-aa, aa, d_cross);

    let bg = mix(vec3<f32>(0.022, 0.025, 0.034), src * 0.11, ctx.color_mix * 0.55);
    let lum_boost = 1.08 + 0.28 * ctx.param_b;
    let mono_fg = ctx.tint * (0.35 + 0.80 * lum_eff);
    let color_fg = src * lum_boost;
    let fg_base = mix(mono_fg, color_fg, ctx.color_mix);

    let bright_mask = fx_sstep(0.50, 0.90, lum_eff);
    let spec_tint = mix(fg_base, vec3<f32>(1.0, 0.99, 0.96), 0.45);
    let core_cov = 1.0 - fx_sstep(-aa, aa, max(abs(p.x), abs(p.y)) - thick * 0.92);
    let fg = fg_base + spec_tint * (0.24 * core_cov * bright_mask * glow_pulse);

    let halo_tight = 1.0 - fx_sstep(0.0, 0.055 + 0.03 * ctx.param_c, max(d_cross, 0.0));
    let halo_outer = 1.0 - fx_sstep(0.0, 0.16 + 0.08 * ctx.param_c, max(d_cross, 0.0));
    let glow = spec_tint * (halo_tight * 0.32 + halo_outer * halo_outer * 0.16) * bright_mask * glow_pulse * (0.65 + 0.70 * ctx.param_b);

    return fx_soft_shoulder(mix(bg, fg, cov) + glow);
}
