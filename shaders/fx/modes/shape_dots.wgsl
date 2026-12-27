// MIT - Rastra v2.3.0 FX Mode 34: `shape_dots` (DOTS — Luminous Orthogonal Dot Matrix)
// Orthogonal 0-deg anti-aliased LED dot matrix with sqrt(luma) radius scaling,
// subtle darkened photo backdrop, cross-cell warm highlight bloom halo (fx_soft_shoulder),
// and image-aware travelling luminance wave + radius breathing when ctx.motion > 0.0.

fn fx_dots_cell_halo(
    p: vec2<f32>,
    offset: vec2<f32>,
    cid: vec2<f32>,
    cell: f32,
    res: vec2<f32>,
    chroma: f32,
) -> vec3<f32> {
    let n_uv = (cid + offset + vec2<f32>(0.5, 0.5)) * cell / res;
    let n_col = fx_sample_rgb(n_uv, chroma);
    let n_lum = clamp(fx_luma(n_col), 0.0, 1.0);
    let hi = fx_sstep(0.54, 0.96, n_lum);
    let d = p - offset;
    let d2 = dot(d, d);
    let falloff = exp(-d2 * 4.2);
    let warm = mix(n_col, n_col * vec3<f32>(1.0, 0.94, 0.80) + vec3<f32>(0.16, 0.12, 0.05), 0.42);
    return warm * (hi * falloff);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(4.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res;

    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let base_lum = clamp(fx_luma(src), 0.0, 1.0);
    let color_vivid = clamp(
        max(src.r, max(src.g, src.b)) - min(src.r, min(src.g, src.b)),
        0.0,
        1.0
    );

    // Subtle darkened version of the continuous photo behind the dot grid.
    let bg_strength = 0.10 + 0.20 * ctx.param_c;
    let photo_bg = ctx.rgb * bg_strength;
    let dark_floor = vec3<f32>(0.018, 0.021, 0.028);
    let darkened_bg = mix(dark_floor, max(dark_floor, photo_bg), 0.35 + 0.65 * ctx.color_mix);

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var eff_lum = base_lum;
    var radius_mod = 1.0;
    var shimmer_gain = 1.0;
    var halo_pulse = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let salient = clamp(
            0.38 + 0.68 * fx_sstep(0.08, 0.85, base_lum) + 0.32 * color_vivid,
            0.0,
            1.40
        );
        let wave_coord = center_uv.x * 7.2 - center_uv.y * 4.0 + sin(center_uv.y * 4.6 + phase * 0.7) * 0.45;
        let travel = sin(wave_coord - phase * 2.6);
        let cell_ph = fx_hash21(cid + vec2<f32>(17.3, 41.9)) * FX_TAU;
        let sparkle = sin(phase * 3.3 + cell_ph);
        let breath = (travel * 0.70 + sparkle * 0.30) * ctx.motion * salient;

        eff_lum = clamp(base_lum + breath * 0.24, 0.0, 1.0);
        radius_mod = clamp(1.0 + breath * 0.34, 0.62, 1.38);
        shimmer_gain = clamp(1.0 + (travel * 0.62 + sparkle * 0.38) * 0.52 * ctx.motion * salient, 0.52, 1.72);
        halo_pulse = clamp(1.0 + (0.25 + 0.75 * travel) * 0.62 * ctx.motion * salient, 0.70, 1.95);
    }

    // Crisp anti-aliased circle whose radius scales cleanly with sqrt(luma).
    let size_scale = 0.78 + 0.44 * ctx.param_a;
    let radius = clamp((0.065 + 0.365 * sqrt(eff_lum) * size_scale) * radius_mod, 0.04, 0.46);
    let aa = clamp(1.15 / max(cell, 4.0), 0.012, 0.085);
    let dist = length(p);
    let dot_mask = 1.0 - fx_sstep(radius - aa, radius + aa, dist);

    // Luminous LED dot core: clean midtone separation + warm highlight lift on brightest dots.
    let hi_dot = fx_sstep(0.52, 0.96, eff_lum);
    let inner = clamp(1.0 - (dist / max(radius, 0.04)) * 0.52, 0.0, 1.0);
    let core_glow = 1.0 + (0.16 + 0.24 * hi_dot) * inner * inner;
    let warm_core = mix(
        src,
        src * vec3<f32>(1.04, 0.99, 0.88) + vec3<f32>(0.14, 0.11, 0.05),
        hi_dot * 0.48
    );
    let mono_dot = ctx.tint * (0.38 + 0.82 * eff_lum);
    let glowing_dot_color = mix(mono_dot, warm_core * (1.06 + 0.22 * ctx.param_b), ctx.color_mix)
        * core_glow
        * shimmer_gain;

    // Warm highlight bloom halo (self + 4 cardinal neighbors) for seamless LED glow on bright peaks.
    let bloom_gain = (0.28 + 0.46 * ctx.param_b) * halo_pulse;
    let self_halo_falloff = exp(-dot(p, p) * 4.2);
    let self_warm = mix(
        src,
        src * vec3<f32>(1.0, 0.94, 0.80) + vec3<f32>(0.16, 0.12, 0.05),
        0.42
    );
    var halo = self_warm * (hi_dot * self_halo_falloff);
    halo = halo + fx_dots_cell_halo(p, vec2<f32>(1.0, 0.0), cid, cell, ctx.res, ctx.chroma);
    halo = halo + fx_dots_cell_halo(p, vec2<f32>(-1.0, 0.0), cid, cell, ctx.res, ctx.chroma);
    halo = halo + fx_dots_cell_halo(p, vec2<f32>(0.0, 1.0), cid, cell, ctx.res, ctx.chroma);
    halo = halo + fx_dots_cell_halo(p, vec2<f32>(0.0, -1.0), cid, cell, ctx.res, ctx.chroma);
    let tinted_halo = mix(ctx.tint * fx_luma(halo), halo, ctx.color_mix) * bloom_gain;

    let composed = mix(darkened_bg, glowing_dot_color, dot_mask) + tinted_halo * (1.0 - dot_mask * 0.55);
    return fx_soft_shoulder(composed);
}
