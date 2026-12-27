// MIT - Rastra v2.3.0 FX Mode 32: `disco` (Smart Image-Aware Mirrorball Mosaic)
// Glittering mirrorball tile mosaic with per-tile random tilt normals, crisp dark beveled grout,
// diagonal glass reflection gradient, iridescent specular highlights, and rotating light sweeps.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = clamp(
        ctx.res.x * ctx.scale / max(ctx.density, 12.0),
        6.0 * ctx.px_scale,
        72.0 * ctx.px_scale
    );
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let local = g - cid;
    let p = local - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // Per-tile random mirror facet tilt normal (sin-free polynomial hash).
    let h2 = fx_hash22(cid + vec2<f32>(11.3, 27.9));
    let tilt = (h2 - vec2<f32>(0.5, 0.5)) * (0.62 + 0.36 * ctx.param_a);
    let normal_tile = normalize(vec3<f32>(tilt.x, tilt.y, 1.0));

    // Mirror facet samples local image with subtle tilt-based reflection shift.
    let tile_uv = clamp(
        center_uv + (tilt * 0.36 + p * 0.24) * cell / ctx.res,
        vec2<f32>(0.0),
        vec2<f32>(1.0)
    );
    let src_center = fx_sample_rgb(center_uv, ctx.chroma);
    let src_tile = fx_sample_rgb(tile_uv, ctx.chroma);
    let tile_base = mix(src_center, src_tile, 0.42);
    let tile_luma = fx_luma(tile_base);
    let saliency = fx_highlight_saliency(center_uv, ctx.res);

    // Crisp dark beveled grout gap with pixel-scaled anti-aliasing.
    let aa = clamp(1.25 / cell, 0.014, 0.12);
    let grout_half = clamp(0.065 + 0.045 * ctx.param_c, 0.04, 0.14);
    let edge_dist = 0.5 - max(abs(p.x), abs(p.y));
    let facet_mask = fx_sstep(grout_half - aa * 0.6, grout_half + aa * 0.8, edge_dist);
    let bevel_band = fx_sstep(grout_half, grout_half + 0.085, edge_dist)
        * (1.0 - fx_sstep(grout_half + 0.085, grout_half + 0.19, edge_dist));
    let bevel_dir = clamp(-(p.x + p.y) * 1.45, -1.0, 1.0);

    // Diagonal reflection gradient across each glass mirror facet.
    let diag = clamp(0.5 + (p.x * 0.72 - p.y * 0.68) * 0.88 + dot(tilt, p) * 0.70, 0.0, 1.0);
    let glass_sheen = mix(0.80, 1.22, diag);

    // Smart image-aware motion: bit-exact static at motion == 0.0; rotating light sweep + twinkle when > 0.
    let m = ctx.motion;
    let phase = fx_motion_phase(m, ctx.speed);
    let sweep_ang = 0.68 + phase * 1.55;
    let l_dir1 = normalize(vec3<f32>(cos(sweep_ang) * 0.84, sin(sweep_ang) * 0.70, 0.70));
    let l_dir2 = normalize(vec3<f32>(cos(-sweep_ang * 0.72 + 2.15) * 0.76, sin(-sweep_ang * 0.72 + 2.15) * 0.76, 0.66));
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
    let h1 = normalize(l_dir1 + view_dir);
    let h2_vec = normalize(l_dir2 + view_dir);

    let ndh1 = max(dot(normal_tile, h1), 0.0);
    let ndh2 = max(dot(normal_tile, h2_vec), 0.0);
    let spec1 = fx_pow_safe(ndh1, 20.0);
    let spec2 = fx_pow_safe(ndh2, 16.0);

    let tile_phase = fx_hash21(cid + vec2<f32>(43.1, 19.7)) * FX_TAU;
    let sweep_proj = ctx.uv.x * cos(sweep_ang * 0.55) + ctx.uv.y * sin(sweep_ang * 0.55);
    let sweep_wave = 0.5 + 0.5 * cos(sweep_proj * 8.5 - phase * 2.8 + tile_phase * 0.30);
    let twinkle_wave = 0.5 + 0.5 * sin(phase * 3.6 + tile_phase);
    let sweep_sharp = fx_pow_safe(sweep_wave, 3.0);
    let twinkle_sharp = fx_pow_safe(twinkle_wave, 4.0);

    // Highlight & brightness saliency weighting: bright areas sparkle richly, dark areas stay moody.
    let bright_weight = fx_sstep(0.10, 0.84, tile_luma);
    let hi_weight = clamp(bright_weight * 0.65 + saliency * 0.90, 0.0, 1.30);

    let static_spec = (spec1 * 0.90 + spec2 * 0.55) * (0.18 + 0.95 * hi_weight);
    let anim_spec = (
        spec1 * (0.65 + 1.30 * sweep_sharp)
        + spec2 * (0.50 + 1.15 * twinkle_sharp)
        + 0.38 * sweep_sharp * twinkle_sharp
    ) * (0.20 + 1.15 * hi_weight);
    let spec_energy = mix(static_spec, anim_spec, m) * (0.65 + 0.70 * ctx.param_b);

    // Subtle rainbow iridescent dispersion on specular glints.
    let irid_t = fract(
        h2.x * 1.65
        + diag * 0.42
        + dot(normal_tile.xy, l_dir1.xy) * 0.85
        + select(0.0, phase * 0.24, m > 0.0001)
    );
    let irid_col = vec3<f32>(
        0.55 + 0.45 * cos(FX_TAU * (irid_t + 0.00)),
        0.55 + 0.45 * cos(FX_TAU * (irid_t + 0.33)),
        0.55 + 0.45 * cos(FX_TAU * (irid_t + 0.67))
    );
    let spec_tint = fx_mix_oklab(vec3<f32>(1.0, 0.98, 0.95), irid_col, 0.42 + 0.34 * ctx.param_b);

    // Crisp 4-point diagonal star glint inside high-energy sparkling tiles.
    let glint_off = vec2<f32>(cos(sweep_ang), sin(sweep_ang)) * (0.04 + 0.11 * m);
    let gp = p - glint_off;
    let cross_arm = exp(-abs(gp.x + gp.y) * 18.0) * exp(-abs(gp.x - gp.y) * 4.2)
        + exp(-abs(gp.x - gp.y) * 18.0) * exp(-abs(gp.x + gp.y) * 4.2);
    let core_dot = exp(-dot(gp, gp) * 26.0);
    let glint = clamp(core_dot + cross_arm * 0.55, 0.0, 1.45) * fx_sstep(0.28, 1.05, spec_energy);

    // Facet color with Oklab color_mix, subtle rotating sweep modulation, and bevel shading.
    let mono_base = ctx.tint * (0.12 + 0.92 * tile_luma);
    let facet_albedo = fx_mix_oklab(mono_base, tile_base, ctx.color_mix);
    let ambient_tilt = clamp(0.84 + 0.28 * dot(normal_tile, l_dir1), 0.65, 1.18);
    let beam_mod = 1.0 + select(
        0.0,
        ((sweep_wave - 0.5) * 0.38 * (0.35 + 0.65 * bright_weight)
            + (twinkle_wave - 0.5) * 0.24 * hi_weight) * m,
        m > 0.0001
    );
    let bevel_shade = bevel_band * bevel_dir * (0.11 + 0.22 * tile_luma);

    let facet_lit = facet_albedo * glass_sheen * ambient_tilt * beam_mod
        + vec3<f32>(bevel_shade)
        + spec_tint * (spec_energy * 0.68 + glint * 0.75)
        + irid_col * (glint * 0.22 * hi_weight);

    let facet_col = fx_soft_shoulder(max(facet_lit, vec3<f32>(0.0)));
    let grout_col = vec3<f32>(0.016, 0.018, 0.026) + tile_base * 0.09;

    return clamp(mix(grout_col, facet_col, facet_mask), vec3<f32>(0.0), vec3<f32>(1.0));
}
