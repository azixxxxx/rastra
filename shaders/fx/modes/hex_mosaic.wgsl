// MIT - Rastra v2.3.0 FX Mode 40: `hex_mosaic` (Architectural Honeycomb Tile Mosaic)
// Bold 1.45x clean flat-colored hexagons with 5-tap filtered exposure, brightness-adaptive
// micro-seams (zero harsh black chicken-wire on bright white skies), and optional ceramic bevel.

fn fx_hex_dist(q: vec2<f32>) -> f32 {
    let a = abs(q);
    return max(a.x, dot(a, vec2<f32>(0.5, 0.8660254)));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // 1.45x larger bold architectural hexagon pitch.
    let cell_px = max(12.0 * ctx.px_scale, ctx.res.x * ctx.scale * 1.45 / max(ctx.density, 10.0));
    let p = (ctx.uv * ctx.res) / cell_px;

    // Two-lattice exact pointy-top honeycomb grid (isotropic in pixel space).
    let r = vec2<f32>(1.0, 1.7320508);
    let h = r * 0.5;
    let ca = floor(p / r) * r + h;
    let cb = floor((p - h) / r) * r + r;
    let da = p - ca;
    let db = p - cb;
    let use_a = dot(da, da) < dot(db, db);
    let gv = select(db, da, use_a);
    let center_grid = select(cb, ca, use_a);

    let center_uv = clamp(center_grid * cell_px / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
    let tile_id = floor(center_grid * vec2<f32>(2.0, 1.1547005) + vec2<f32>(0.5, 0.5));

    // 5-tap hex-interior stencil: clean anti-aliased hex color, mean_luma, and highlight contrast.
    let tap_off = vec2<f32>(0.28 * cell_px) / ctx.res;
    let c0 = fx_sample_rgb(center_uv, ctx.chroma);
    let c1 = fx_sample(center_uv + vec2<f32>(-tap_off.x, -tap_off.y));
    let c2 = fx_sample(center_uv + vec2<f32>(tap_off.x, -tap_off.y));
    let c3 = fx_sample(center_uv + vec2<f32>(-tap_off.x, tap_off.y));
    let c4 = fx_sample(center_uv + vec2<f32>(tap_off.x, tap_off.y));

    let hex_avg = c0 * 0.36 + (c1 + c2 + c3 + c4) * 0.16;
    let l0 = fx_luma(c0);
    let mean_luma = l0 * 0.36 + (fx_luma(c1) + fx_luma(c2) + fx_luma(c3) + fx_luma(c4)) * 0.16;
    let tile_sal = clamp(abs(l0 - mean_luma) * 3.0 + max(hex_avg.r, max(hex_avg.g, hex_avg.b)) * 0.35, 0.0, 1.0);

    // Adaptive exposure keeps dark hexes sculpted and bright white skies clean.
    let src = fx_adaptive_exposure(hex_avg, mean_luma);
    let tile_luma = fx_luma(src);

    // Subtle handcrafted ceramic glaze variation (restrained at default for modernist flat clarity).
    let h1 = fx_hash21(tile_id + vec2<f32>(17.3, 41.9));
    let h2 = fx_hash21(tile_id + vec2<f32>(73.1, 19.7));
    let glaze_amp = mix(0.0, 0.055, ctx.param_c);
    let glaze_luma = 1.0 + (h1 - 0.5) * 2.0 * glaze_amp;
    let glaze_warm = vec3<f32>(1.0 + (h2 - 0.5) * 0.025 * ctx.param_c, 1.0, 1.0 - (h2 - 0.5) * 0.025 * ctx.param_c);

    let mono_col = ctx.tint * (0.20 + 0.88 * tile_luma);
    var tile_col = fx_mix_oklab(mono_col, src, ctx.color_mix) * glaze_luma * glaze_warm;

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    var breath = 0.0;
    var wave_lift = 0.0;
    var wave_spec = 0.0;
    var light_dir = vec2<f32>(-0.6499337, -0.7599909);

    if (has_motion) {
        let diag = center_uv.x * 4.4 + center_uv.y * 2.8;
        let w_primary = sin(phase * 1.85 - diag + h1 * 1.15);
        let w_secondary = cos(phase * 1.15 + center_uv.x * 2.1 - center_uv.y * 3.3 + h2 * 1.7);
        let wave = w_primary * 0.72 + w_secondary * 0.28;
        let img_drive = 0.48 + 0.52 * tile_luma + 0.40 * tile_sal;

        breath = wave * 0.032 * img_drive * ctx.motion;
        wave_lift = wave * 0.12 * img_drive * ctx.motion;
        wave_spec = fx_sstep(0.12, 0.92, 0.5 + 0.5 * w_primary) * (0.08 + 0.16 * tile_luma + 0.24 * tile_sal) * ctx.motion;

        let ang = -2.277 + sin(phase * 0.85) * 0.52 * ctx.motion;
        light_dir = vec2<f32>(cos(ang), sin(ang));
    }

    let hex_dist = fx_hex_dist(gv);
    let aa = clamp(1.05 / max(cell_px, 4.0), 0.005, 0.048);
    // Tight micro-seam gap (0.022 default instead of 0.066).
    let mortar_gap = mix(0.006, 0.048, ctx.param_a);
    let tile_edge = clamp(0.5 - mortar_gap + breath, 0.40, 0.494);

    let tile_mask = 1.0 - fx_sstep(tile_edge - aa, tile_edge + aa, hex_dist);

    // Optional delicate ceramic bevel (quadratic curve keeps default clean & flat like Ref #16).
    let bevel_strength = mix(0.0, 0.55, ctx.param_b * ctx.param_b);
    let bevel_w = clamp(0.060 + 0.045 * ctx.param_b, 0.045, 0.115);
    let bevel_t = fx_sstep(tile_edge - bevel_w - aa, tile_edge - aa * 0.4, hex_dist);
    let dir = fx_norm_safe(gv, vec2<f32>(0.0, -1.0));
    let ndl = dot(dir, light_dir);

    let hi_rim = max(ndl, 0.0) * bevel_t * bevel_strength;
    let lo_rim = max(-ndl, 0.0) * bevel_t * bevel_strength;

    let radial_ratio = clamp(hex_dist / max(tile_edge, 0.1), 0.0, 1.0);
    let face_curve = 1.0 + (0.02 - 0.045 * radial_ratio * radial_ratio) * (0.35 + 0.65 * ctx.param_b);
    let specular_col = mix(tile_col, vec3<f32>(1.0, 0.99, 0.97), 0.55);

    tile_col = tile_col * face_curve * (1.0 + wave_lift - lo_rim * 0.30);
    tile_col = tile_col + specular_col * (hi_rim * 0.28 + wave_spec * (0.45 + 0.55 * bevel_t));
    tile_col = fx_soft_shoulder(tile_col);

    // Luminance-adaptive micro-seam: crisp separation on dark tiles, airy seamless sky on bright tiles.
    let bright_seam = mix(tile_col * 0.94, vec3<f32>(0.98, 0.985, 0.99), 0.35);
    let mortar_col = mix(tile_col * 0.62, bright_seam, fx_sstep(0.65, 0.95, tile_luma));
    let out_col = mix(mortar_col, tile_col, tile_mask);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
