// MIT - Rastra v2.3.0 FX Mode 67: `vitrine` (Architectural Museum Glass Vitrine)
// Sleek 0px Bauhaus rectangular glass panels with physical mitered chamfer bevels,
// Snell UV refraction + RGB prism edge dispersion, diagonal gallery glass specular
// sheen sweep, ultra-subtle cool-mint plate glass tint, and razor-thin dark mullions.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Sleek monumental architectural vitrine panes scaled by pixel density and user scale.
    let base_cell = max(8.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 10.0));
    let pane_w = clamp(base_cell * 15.0, 128.0 * ctx.px_scale, 560.0 * ctx.px_scale);
    let pane_h = clamp(pane_w * 1.24, 156.0 * ctx.px_scale, 660.0 * ctx.px_scale);
    let pane_size = vec2<f32>(pane_w, pane_h);

    // Centered architectural vitrine grid (hero showcase pane centered on canvas).
    let centered_px = (ctx.uv - vec2<f32>(0.5, 0.5)) * ctx.res;
    let grid_pos = centered_px / pane_size + vec2<f32>(0.5, 0.5);
    let pane_id = floor(grid_pos);
    let local_uv = fract(grid_pos);
    let local_px = (local_uv - vec2<f32>(0.5, 0.5)) * pane_size;
    let half_pane = pane_size * 0.5;
    let dist_edge = half_pane - abs(local_px);
    let min_d = min(dist_edge.x, dist_edge.y);

    // Subtle per-pane glass plate tolerances (sin-free polynomial hash).
    let pane_hash = fx_hash22(pane_id + vec2<f32>(19.3, 47.1));
    let pane_tilt = (pane_hash - vec2<f32>(0.5, 0.5)) * 0.08;

    // Sharp 0px Bauhaus mullion seam + physical chamfered bevel geometry.
    let aa = max(1.0, 1.15 * ctx.px_scale);
    let seam_w = mix(1.4, 3.0, ctx.param_c) * ctx.px_scale;
    let bevel_w = clamp(min(pane_w, pane_h) * mix(0.075, 0.145, ctx.param_a), 11.0 * ctx.px_scale, 44.0 * ctx.px_scale);
    let bevel_end = seam_w + bevel_w;

    // 1.0 inside glass pane, 0.0 in razor-thin dark architectural mullion seam.
    let pane_mask = fx_sstep(seam_w - aa * 0.55, seam_w + aa * 0.55, min_d);
    // Normalized position across chamfer: 0.0 at outer seam edge, 1.0 at inner bevel ridge.
    let bevel_u = clamp((min_d - seam_w) / max(bevel_w, 1.0), 0.0, 1.0);
    let bevel_mask = pane_mask * (1.0 - fx_sstep(bevel_end - aa * 0.65, bevel_end + aa * 0.65, min_d));

    // Crisp 45-degree mitered chamfer normal pointing outward toward nearest pane edge.
    let miter_t = fx_sstep(-aa * 0.85, aa * 0.85, dist_edge.y - dist_edge.x);
    let sx = select(-1.0, 1.0, local_px.x >= 0.0);
    let sy = select(-1.0, 1.0, local_px.y >= 0.0);
    let raw_bevel_n = mix(vec2<f32>(0.0, sy), vec2<f32>(sx, 0.0), miter_t);
    let bevel_n = fx_norm_safe(raw_bevel_n, vec2<f32>(0.0, -1.0));

    // Razor-thin inner bevel ridge line where flat glass meets angled chamfer.
    let ridge_dist = abs(min_d - bevel_end);
    let ridge_line = (1.0 - fx_sstep(0.0, aa * 1.45, ridge_dist)) * pane_mask;
    // Crisp 45-degree corner miter crease line inside the bevel.
    let miter_dist = abs(dist_edge.x - dist_edge.y);
    let miter_line = (1.0 - fx_sstep(0.0, aa * 1.25, miter_dist)) * bevel_mask;

    // Physical refraction: bend UV along chamfer normal + subtle per-pane plate parallax.
    let bevel_profile = (1.0 - bevel_u * 0.40) * bevel_mask;
    let refract_px = (10.5 + 14.5 * ctx.param_a) * ctx.px_scale * bevel_profile;
    let plate_shift_px = pane_tilt * (7.0 * ctx.px_scale) * pane_mask;
    let uv_base = ctx.uv - (bevel_n * refract_px + plate_shift_px) / ctx.res;

    // Smart motion phase: 100% bit-exact static when ctx.motion == 0.0.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let motion_active = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let prism_shimmer = 1.0 + select(
        0.0,
        0.26 * sin(phase * 1.85 + pane_hash.x * FX_TAU + (ctx.uv.x - ctx.uv.y) * 4.2) * motion_active,
        ctx.motion > 0.0001
    );

    // Delicate RGB prism edge dispersion along the chamfered bevel + user chroma.
    let disp_px = ((3.4 + 4.8 * ctx.param_a) * bevel_profile * prism_shimmer + ctx.chroma * 5.0) * ctx.px_scale;
    let disp_vec = (bevel_n * disp_px) / ctx.res;

    let sample_r = fx_sample(uv_base + disp_vec * 1.08).r;
    let sample_g = fx_sample(uv_base).g;
    let sample_b = fx_sample(uv_base - disp_vec * 1.12).b;
    let refracted_rgb = vec3<f32>(sample_r, sample_g, sample_b);
    let ref_luma = fx_luma(refracted_rgb);
    let sal = fx_highlight_saliency(clamp(uv_base, vec2<f32>(0.0), vec2<f32>(1.0)), ctx.res);

    // Apply color_mix cleanly while preserving crisp museum glass optics.
    let mono_art = ctx.tint * (0.14 + 0.90 * ref_luma);
    var glass_col = fx_mix_oklab(mono_art, refracted_rgb, ctx.color_mix);

    // Ultra-subtle cool-mint museum float glass tint (richer emerald-mint inside thick chamfer edge).
    let tint_amt = mix(0.20, 0.54, ctx.param_c);
    let flat_glass_tint = mix(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.925, 0.994, 0.974), tint_amt);
    let thick_bevel_tint = mix(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.78, 0.985, 0.935), clamp(tint_amt * 1.35, 0.0, 0.85));
    glass_col = glass_col * mix(flat_glass_tint, thick_bevel_tint, bevel_mask * (1.0 - bevel_u * 0.45));

    // Preserve deep gallery blacks on dark wallpapers with subtle top-to-bottom showcase depth.
    let showcase_depth = mix(1.01, 0.95, local_uv.y);
    glass_col = glass_col * showcase_depth;

    // Gallery lighting direction (glides smoothly when ctx.motion > 0.0; bit-exact static at 0.0).
    let sweep_shift = select(0.0, phase * 0.46 * motion_active, ctx.motion > 0.0001);
    let light_ang = -2.32 + select(0.0, sin(phase * 0.72) * 0.40 * motion_active, ctx.motion > 0.0001);
    let light_dir = vec2<f32>(cos(light_ang), sin(light_ang));

    // Crisp diagonal gallery glass specular sheen sweep across panes (with per-pane seam break).
    let diag_coord = (ctx.uv.x * 0.88 + ctx.uv.y * 0.52)
        + dot(pane_tilt, vec2<f32>(0.65, -0.45))
        - sweep_shift;
    let band_phase = fract(diag_coord * 1.18 + 0.16);
    let band_dist1 = abs(band_phase - 0.34);
    let band_dist2 = abs(band_phase - 0.465);
    let sheen_main = (1.0 - fx_sstep(0.012, 0.115, band_dist1)) * 0.78;
    let sheen_sub = (1.0 - fx_sstep(0.005, 0.042, band_dist2)) * 0.54;
    let sheen_razor = (1.0 - fx_sstep(0.001, 0.014, abs(band_phase - 0.26))) * 0.46;

    // Minimal glass-edge Fresnel so dark artwork stays deep and never looks milky.
    let pane_fresnel = (1.0 - local_uv.y) * 0.022 + fx_pow_safe(abs(local_uv.x - 0.5) * 2.0, 3.0) * 0.016;
    let sheen_strength = mix(0.45, 1.35, ctx.param_b);
    let band_energy = sheen_main + sheen_sub + sheen_razor;
    let flat_sheen = band_energy * (0.14 + 0.075 * motion_active) * sheen_strength
        + pane_fresnel * sheen_strength;

    let sheen_col = vec3<f32>(0.88, 0.99, 0.97);
    glass_col = glass_col + sheen_col * flat_sheen * (1.0 - bevel_mask * 0.40);

    // Physical bevel chamfer shading + sweep-synchronized prismatic glint.
    let ndl = dot(bevel_n, light_dir);
    let bevel_hi = max(ndl, 0.0);
    let bevel_lo = max(-ndl, 0.0);

    // Glint travels along the beveled frames in sync with the gliding gallery reflection sweep.
    let bevel_glint = clamp(band_energy * 0.85 + 0.18 * (0.5 + 0.5 * cos(diag_coord * FX_TAU)), 0.0, 1.35);

    // Delicate prismatic spectrum on lit chamfer facets.
    let prism_t = fract(bevel_u * 1.15 + ndl * 0.35 + pane_hash.x * 0.45 + sweep_shift * 0.85);
    let prism_col = vec3<f32>(
        0.58 + 0.42 * cos(FX_TAU * (prism_t + 0.00)),
        0.62 + 0.38 * cos(FX_TAU * (prism_t + 0.33)),
        0.66 + 0.34 * cos(FX_TAU * (prism_t + 0.67))
    );

    let bevel_spec = (bevel_hi * 0.24 + bevel_hi * bevel_glint * (0.28 + 0.24 * motion_active) + (0.04 + 0.12 * sal) * bevel_glint)
        * bevel_mask * sheen_strength;
    let bevel_shadow = bevel_lo * (0.30 + 0.14 * (1.0 - bevel_u)) * bevel_mask;

    glass_col = glass_col * (1.0 - bevel_shadow);
    glass_col = glass_col + mix(sheen_col, prism_col, 0.40) * bevel_spec;

    // Crisp inner bevel ridge catchlight & subtle 45-degree miter corner glint.
    let ridge_spec = (0.16 + 0.36 * bevel_hi + 0.26 * bevel_glint) * ridge_line * sheen_strength;
    let miter_spec = (0.12 + 0.22 * abs(ndl) + 0.16 * bevel_glint) * miter_line * sheen_strength;
    glass_col = glass_col + vec3<f32>(0.90, 0.995, 0.98) * (ridge_spec + miter_spec);

    // Razor-thin inner ambient-occlusion shadow right next to the dark mullion seam.
    let seam_ao_w = (4.0 + 2.8 * ctx.param_c) * ctx.px_scale;
    let seam_ao = 1.0 - 0.36 * (1.0 - fx_sstep(seam_w, seam_w + seam_ao_w, min_d));
    glass_col = glass_col * seam_ao;

    // Razor-thin dark anodized architectural mullion seam.
    let mullion_col = mix(vec3<f32>(0.014, 0.020, 0.024), refracted_rgb * 0.10, 0.22);
    let combined = mix(mullion_col, glass_col, pane_mask);

    return clamp(fx_soft_shoulder(combined), vec3<f32>(0.0), vec3<f32>(1.0));
}
