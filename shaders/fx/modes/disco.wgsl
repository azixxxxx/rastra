// MIT - Rastra v2.4.0 FX Mode 32: `disco` (Razor-Sharp Beveled Mirrorball Facet Mosaic)
// 100% tile-coherent beveled glass mirror tiles (zero un-tiled ghosting, zero bright-sky whiteout),
// obsidian smoked-mirror darks, crisp pixel-exact seams, and contrast-gated 4-point star glints.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_scale = mix(0.75, 1.35, ctx.param_c);
    let cell = clamp(
        (ctx.res.x * ctx.scale / max(ctx.density * 0.85, 12.0)) * cell_scale,
        8.0 * ctx.px_scale,
        72.0 * ctx.px_scale
    );
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let local = g - cid;
    let p = local - vec2<f32>(0.5, 0.5);
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // Coherent per-tile mirror facet tilt normal (sin-free polynomial hash).
    let h2 = fx_hash22(cid + vec2<f32>(11.3, 27.9));
    let tilt = (h2 - vec2<f32>(0.5, 0.5)) * (0.26 + 0.30 * ctx.param_b);
    let normal_tile = normalize(vec3<f32>(tilt.x, tilt.y, 1.0));

    // 5-tap tile-coherent stencil (center tile + 4 cardinal neighbor tiles; ZERO continuous-image ghosting!).
    let src_center = fx_sample_rgb(center_uv, ctx.chroma);
    let n_l = fx_sample(clamp(center_uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_r = fx_sample(clamp(center_uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_u = fx_sample(clamp(center_uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_d = fx_sample(clamp(center_uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let center_luma = fx_luma(src_center);
    let raw_peak = max(src_center.r, max(src_center.g, src_center.b));
    let local_mean = clamp(
        center_luma * 0.36 + (fx_luma(n_l) + fx_luma(n_r) + fx_luma(n_u) + fx_luma(n_d)) * 0.16,
        0.0,
        1.0
    );
    let local_contrast = clamp(
        length(src_center - (n_l + n_r + n_u + n_d) * 0.25),
        0.0,
        1.0
    );

    // Gate exposure & specular near pure black so obsidian mirrorball shadows stay sleek smoked glass.
    let dark_gate = fx_sstep(0.045, 0.18, raw_peak);
    let tile_base = mix(src_center * 0.94, fx_adaptive_exposure(src_center, local_mean), dark_gate * 0.72);
    let tile_luma = fx_luma(tile_base);
    let vivid = clamp(max(tile_base.r, max(tile_base.g, tile_base.b)) - min(tile_base.r, min(tile_base.g, tile_base.b)), 0.0, 1.0);

    // Razor-sharp 1-pixel AA seams and clean architectural beveled mirror edges.
    let aa = clamp(0.56 / max(cell, 4.0), 0.006, 0.042);
    let grout_half = 0.032;
    let edge_dist = 0.5 - max(abs(p.x), abs(p.y));
    let facet_mask = fx_sstep(grout_half - aa, grout_half + aa, edge_dist);
    let bevel_band = fx_sstep(grout_half, grout_half + 0.048, edge_dist)
        * (1.0 - fx_sstep(grout_half + 0.055, grout_half + 0.135, edge_dist));
    let bevel_dir = clamp(-(p.x + p.y) * 1.55, -1.0, 1.0);

    // Crisp diagonal glass reflection sheen across each mirror facet.
    let diag = clamp(0.5 + (p.x * 0.72 - p.y * 0.68) * 0.85 + dot(tilt, p) * 0.55, 0.0, 1.0);
    let glass_sheen = mix(0.88, 1.16, diag);

    // Bit-exact static when ctx.motion == 0.0; rotating mirror sweep + twinkle when > 0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let sweep_ang = 0.68 + select(0.0, phase * 1.65, has_motion);
    let l_dir1 = normalize(vec3<f32>(cos(sweep_ang) * 0.84, sin(sweep_ang) * 0.70, 0.72));
    let l_dir2 = normalize(vec3<f32>(cos(-sweep_ang * 0.72 + 2.15) * 0.76, sin(-sweep_ang * 0.72 + 2.15) * 0.76, 0.68));
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
    let h1 = normalize(l_dir1 + view_dir);
    let h2_vec = normalize(l_dir2 + view_dir);

    let ndh1 = max(dot(normal_tile, h1), 0.0);
    let ndh2 = max(dot(normal_tile, h2_vec), 0.0);
    let spec1 = fx_pow_safe(ndh1, 32.0);
    let spec2 = fx_pow_safe(ndh2, 22.0);

    let tile_phase = fx_hash21(cid + vec2<f32>(43.1, 19.7)) * FX_TAU;
    let sweep_proj = ctx.uv.x * cos(sweep_ang * 0.55) + ctx.uv.y * sin(sweep_ang * 0.55);
    let sweep_wave = select(0.5, 0.5 + 0.5 * cos(sweep_proj * 8.5 - phase * 2.8 + tile_phase * 0.30), has_motion);
    let twinkle_wave = select(0.5, 0.5 + 0.5 * sin(phase * 3.8 + tile_phase), has_motion);
    let sweep_sharp = fx_pow_safe(sweep_wave, 3.0);
    let twinkle_sharp = fx_pow_safe(twinkle_wave, 4.0);

    // Reserve highlight headroom on flat bright skies so bright wallpapers never bleach into white mush!
    let flat_bright = fx_sstep(0.60, 0.90, local_mean) * (1.0 - fx_sstep(0.04, 0.18, local_contrast)) * (1.0 - vivid * 0.65);
    let hi_headroom = 1.0 - flat_bright * 0.68;
    let hi_weight = fx_sstep(0.28, 0.86, tile_luma);
    let contrast_boost = fx_sstep(0.04, 0.22, local_contrast);
    let spec_weight = clamp((0.14 + 0.72 * hi_weight + 0.65 * contrast_boost) * dark_gate * hi_headroom, 0.0, 1.25);

    let static_spec = (spec1 * 0.88 + spec2 * 0.45) * spec_weight;
    let anim_spec = (
        spec1 * (0.62 + 1.35 * sweep_sharp)
        + spec2 * (0.45 + 1.10 * twinkle_sharp)
        + 0.38 * sweep_sharp * twinkle_sharp
    ) * (0.18 + 1.05 * spec_weight);
    let spec_energy = mix(static_spec, anim_spec, m) * (0.55 + 0.85 * ctx.param_a);

    // Refined prismatic shimmer strictly on lit mirror speculars (zero rainbow noise on black voids or pale skies).
    let irid_t = fract(
        h2.x * 1.45
        + diag * 0.36
        + dot(normal_tile.xy, l_dir1.xy) * 0.70
        + select(0.0, phase * 0.26, has_motion)
    );
    let irid_col = vec3<f32>(
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.00)),
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.33)),
        0.58 + 0.42 * cos(FX_TAU * (irid_t + 0.67))
    );
    let irid_mix = (0.20 + 0.34 * ctx.param_b) * (1.0 - flat_bright * 0.75);
    let spec_tint = fx_mix_oklab(vec3<f32>(1.0, 0.99, 0.97), irid_col, irid_mix);

    // Crisp 4-point diagonal star glint strictly inside high-contrast or peak specular facets.
    let glint_off = vec2<f32>(cos(sweep_ang), sin(sweep_ang)) * (0.04 + 0.11 * m);
    let gp = p - glint_off;
    let cross_arm = exp(-abs(gp.x + gp.y) * 24.0) * exp(-abs(gp.x - gp.y) * 5.0)
        + exp(-abs(gp.x - gp.y) * 24.0) * exp(-abs(gp.x + gp.y) * 5.0);
    let core_dot = exp(-dot(gp, gp) * 32.0);
    let glint = clamp(core_dot + cross_arm * 0.62, 0.0, 1.40) * fx_sstep(0.36, 0.96, spec_energy);

    // Sharp beveled glass mirror edge: bright top-left catchlight, recessed bottom-right shadow.
    let mono_base = ctx.tint * (0.14 + 0.88 * tile_luma);
    let facet_albedo = fx_mix_oklab(mono_base, tile_base, ctx.color_mix);
    let ambient_tilt = clamp(0.88 + 0.22 * dot(normal_tile, l_dir1), 0.72, 1.14);
    let beam_mod = 1.0 + select(
        0.0,
        ((sweep_wave - 0.5) * 0.38 * (0.35 + 0.65 * fx_sstep(0.08, 0.80, tile_luma))
            + (twinkle_wave - 0.5) * 0.24 * spec_weight) * m * dark_gate,
        has_motion
    );

    let bevel_hi = max(bevel_dir, 0.0) * bevel_band * (0.28 * (0.35 + 0.65 * tile_luma) * dark_gate * hi_headroom);
    let bevel_lo = max(-bevel_dir, 0.0) * bevel_band * 0.24;

    let facet_lit = facet_albedo * glass_sheen * ambient_tilt * beam_mod * (1.0 - bevel_lo)
        + vec3<f32>(0.96, 0.985, 1.0) * bevel_hi
        + spec_tint * (spec_energy * 0.62 + glint * 0.78)
        + irid_col * (glint * 0.16 * hi_weight * (1.0 - flat_bright * 0.8));

    // Luminance-adaptive mirror grout: sleek obsidian on darks, refined silver-graphite on bright skies.
    let dark_grout = vec3<f32>(0.012, 0.014, 0.020) + tile_base * 0.10;
    let bright_grout = mix(tile_base * 0.56, vec3<f32>(0.24, 0.28, 0.34), 0.35);
    let grout_col = mix(dark_grout, bright_grout, fx_sstep(0.55, 0.90, tile_luma));
    var out_col = mix(grout_col, max(facet_lit, vec3<f32>(0.0)), facet_mask);

    // Subtle tile-coherent highlight spill across seams ONLY from blazing isolated neighbor peaks (zero ghosting!).
    let pl = max(n_l.r, max(n_l.g, n_l.b));
    let pr = max(n_r.r, max(n_r.g, n_r.b));
    let pu = max(n_u.r, max(n_u.g, n_u.b));
    let pd = max(n_d.r, max(n_d.g, n_d.b));
    let dl_e = max(p.x + 0.5, 0.0);
    let dr_e = max(0.5 - p.x, 0.0);
    let du_e = max(p.y + 0.5, 0.0);
    let dd_e = max(0.5 - p.y, 0.0);
    let spill_l = fx_sstep(0.76, 0.98, pl) * fx_sstep(0.08, 0.26, pl - local_mean) * exp(-(dl_e * dl_e) * 18.0);
    let spill_r = fx_sstep(0.76, 0.98, pr) * fx_sstep(0.08, 0.26, pr - local_mean) * exp(-(dr_e * dr_e) * 18.0);
    let spill_u = fx_sstep(0.76, 0.98, pu) * fx_sstep(0.08, 0.26, pu - local_mean) * exp(-(du_e * du_e) * 18.0);
    let spill_d = fx_sstep(0.76, 0.98, pd) * fx_sstep(0.08, 0.26, pd - local_mean) * exp(-(dd_e * dd_e) * 18.0);
    let tile_spill = (n_l * spill_l + n_r * spill_r + n_u * spill_u + n_d * spill_d) * (0.28 + 0.32 * ctx.param_a);
    out_col = out_col + tile_spill;

    return clamp(fx_soft_shoulder(out_col), vec3<f32>(0.0), vec3<f32>(1.0));
}
