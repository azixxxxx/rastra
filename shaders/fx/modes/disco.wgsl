// MIT - Rastra v2.3.0 FX Mode 32: `disco` (Smart Image-Aware Mirrorball Mosaic)
// Sleek beveled mirrorball facets with narrow dark glass seams, coherent reflection tilt,
// blazing optical highlight bloom spilling across seams, and rotating light sweeps.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.85, 12.0),
        8.0 * ctx.px_scale,
        72.0 * ctx.px_scale
    );
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let local = g - cid;
    let p = local - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // Coherent per-tile mirror facet tilt normal (sin-free polynomial hash).
    let h2 = fx_hash22(cid + vec2<f32>(11.3, 27.9));
    let tilt = (h2 - vec2<f32>(0.5, 0.5)) * (0.28 + 0.32 * ctx.param_a);
    let normal_tile = normalize(vec3<f32>(tilt.x, tilt.y, 1.0));

    // 1 center tile tap (+ 5 taps in fx_local_bloom below = 6 mode taps / 8 total).
    let src_center = fx_sample_rgb(center_uv, ctx.chroma);
    let center_luma = fx_luma(src_center);
    let local_mean = mix(ctx.luma, center_luma, 0.55);
    let local_contrast = length(ctx.rgb - src_center);

    // Adaptive exposure keeps dark mirror reflections rich while reserving highlight headroom.
    let tile_base = fx_adaptive_exposure(src_center, local_mean);
    let tile_luma = fx_luma(tile_base);

    // Narrow crisp dark mirror seams (0.032..0.055 at default) with output-pixel AA.
    let aa = clamp(0.95 / cell, 0.010, 0.080);
    let grout_half = clamp(0.032 + 0.032 * ctx.param_c, 0.022, 0.075);
    let edge_dist = 0.5 - max(abs(p.x), abs(p.y));
    let facet_mask = fx_sstep(grout_half - aa * 0.55, grout_half + aa * 0.75, edge_dist);
    let bevel_band = fx_sstep(grout_half, grout_half + 0.075, edge_dist)
        * (1.0 - fx_sstep(grout_half + 0.075, grout_half + 0.175, edge_dist));
    let bevel_dir = clamp(-(p.x + p.y) * 1.50, -1.0, 1.0);

    // Crisp diagonal glass reflection sheen across each mirror tile.
    let diag = clamp(0.5 + (p.x * 0.72 - p.y * 0.68) * 0.90 + dot(tilt, p) * 0.60, 0.0, 1.0);
    let glass_sheen = mix(0.84, 1.24, diag);

    // Bit-exact static when ctx.motion == 0.0; rotating mirror sweep + twinkle when > 0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let sweep_ang = 0.68 + select(0.0, phase * 1.65, has_motion);
    let l_dir1 = normalize(vec3<f32>(cos(sweep_ang) * 0.84, sin(sweep_ang) * 0.70, 0.70));
    let l_dir2 = normalize(vec3<f32>(cos(-sweep_ang * 0.72 + 2.15) * 0.76, sin(-sweep_ang * 0.72 + 2.15) * 0.76, 0.66));
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
    let h1 = normalize(l_dir1 + view_dir);
    let h2_vec = normalize(l_dir2 + view_dir);

    let ndh1 = max(dot(normal_tile, h1), 0.0);
    let ndh2 = max(dot(normal_tile, h2_vec), 0.0);
    let spec1 = fx_pow_safe(ndh1, 22.0);
    let spec2 = fx_pow_safe(ndh2, 16.0);

    let tile_phase = fx_hash21(cid + vec2<f32>(43.1, 19.7)) * FX_TAU;
    let sweep_proj = ctx.uv.x * cos(sweep_ang * 0.55) + ctx.uv.y * sin(sweep_ang * 0.55);
    let sweep_wave = select(0.5, 0.5 + 0.5 * cos(sweep_proj * 8.5 - phase * 2.8 + tile_phase * 0.30), has_motion);
    let twinkle_wave = select(0.5, 0.5 + 0.5 * sin(phase * 3.8 + tile_phase), has_motion);
    let sweep_sharp = fx_pow_safe(sweep_wave, 3.0);
    let twinkle_sharp = fx_pow_safe(twinkle_wave, 4.0);

    // Highlight weighting: blazing mirror highlights on bright facets, deep glassy darks.
    let hi_weight = fx_sstep(0.32, 0.86, tile_luma);
    let spec_weight = clamp(0.18 + 0.88 * hi_weight + 0.55 * fx_sstep(0.04, 0.25, local_contrast), 0.0, 1.35);

    let static_spec = (spec1 * 0.92 + spec2 * 0.52) * spec_weight;
    let anim_spec = (
        spec1 * (0.65 + 1.40 * sweep_sharp)
        + spec2 * (0.50 + 1.20 * twinkle_sharp)
        + 0.42 * sweep_sharp * twinkle_sharp
    ) * (0.22 + 1.15 * spec_weight);
    let spec_energy = mix(static_spec, anim_spec, m) * (0.68 + 0.72 * ctx.param_b);

    // Subtle rainbow prismatic glint on specular peaks.
    let irid_t = fract(
        h2.x * 1.45
        + diag * 0.38
        + dot(normal_tile.xy, l_dir1.xy) * 0.75
        + select(0.0, phase * 0.26, has_motion)
    );
    let irid_col = vec3<f32>(
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.00)),
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.33)),
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.67))
    );
    let spec_tint = fx_mix_oklab(vec3<f32>(1.0, 0.985, 0.96), irid_col, 0.36 + 0.30 * ctx.param_b);

    // Crisp 4-point diagonal star glint inside blazing mirror tiles.
    let glint_off = vec2<f32>(cos(sweep_ang), sin(sweep_ang)) * (0.04 + 0.12 * m);
    let gp = p - glint_off;
    let cross_arm = exp(-abs(gp.x + gp.y) * 18.0) * exp(-abs(gp.x - gp.y) * 4.0)
        + exp(-abs(gp.x - gp.y) * 18.0) * exp(-abs(gp.x + gp.y) * 4.0);
    let core_dot = exp(-dot(gp, gp) * 24.0);
    let glint = clamp(core_dot + cross_arm * 0.58, 0.0, 1.50) * fx_sstep(0.30, 1.02, spec_energy);

    // Sharp beveled glass edge: bright top-left catchlight, recessed bottom-right shadow.
    let mono_base = ctx.tint * (0.14 + 0.90 * tile_luma);
    let facet_albedo = fx_mix_oklab(mono_base, tile_base, ctx.color_mix);
    let ambient_tilt = clamp(0.86 + 0.26 * dot(normal_tile, l_dir1), 0.68, 1.18);
    let beam_mod = 1.0 + select(
        0.0,
        ((sweep_wave - 0.5) * 0.44 * (0.38 + 0.62 * fx_sstep(0.08, 0.80, tile_luma))
            + (twinkle_wave - 0.5) * 0.28 * spec_weight) * m,
        has_motion
    );

    let bevel_hi = max(bevel_dir, 0.0) * bevel_band * (0.26 * (0.40 + 0.60 * tile_luma));
    let bevel_lo = max(-bevel_dir, 0.0) * bevel_band * 0.22;

    let facet_lit = facet_albedo * glass_sheen * ambient_tilt * beam_mod * (1.0 - bevel_lo)
        + vec3<f32>(0.95, 0.98, 1.0) * bevel_hi
        + spec_tint * (spec_energy * 0.72 + glint * 0.82)
        + irid_col * (glint * 0.20 * hi_weight);

    let grout_col = vec3<f32>(0.012, 0.014, 0.020) + tile_base * 0.08;
    var out_col = mix(grout_col, max(facet_lit, vec3<f32>(0.0)), facet_mask);

    // Blazing optical highlight bloom spilling cleanly across mirror seams (4 outer taps + reused ctx.rgb).
    let bloom_thr = clamp(0.40 + 0.42 * local_mean, 0.34, 0.84);
    let contrast_gate = 0.08 + 0.92 * fx_sstep(0.015, 0.16, local_contrast);
    var bloom_center = ctx.rgb;
    if (ctx.chroma > 0.0001) {
        bloom_center = fx_sample(ctx.uv);
    }
    let bloom_raw = fx_local_bloom_c(ctx.uv, bloom_center, 5.2, bloom_thr);
    let bloom_glare = bloom_raw * (0.48 + 0.62 * ctx.param_b) * (0.16 + 0.84 * contrast_gate);
    out_col = out_col + bloom_glare * (1.0 + select(0.0, 0.25 * sweep_sharp * m, has_motion));

    return clamp(fx_soft_shoulder(out_col), vec3<f32>(0.0), vec3<f32>(1.0));
}
