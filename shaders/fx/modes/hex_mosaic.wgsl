// MIT - Rastra v2.3.0 FX Mode 40: `hex_mosaic` (Smart Image-Aware Honeycomb Ceramic Mosaic)

fn fx_hex_dist(q: vec2<f32>) -> f32 {
    let a = abs(q);
    return max(a.x, dot(a, vec2<f32>(0.5, 0.8660254)));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = max(7.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 10.0));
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

    // Exact hex-center color + highlight saliency for image-aware ceramic response.
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let tile_luma = fx_luma(src);
    let tile_sal = fx_highlight_saliency(center_uv, ctx.res);

    // Subtle handcrafted per-tile ceramic glaze variation.
    let h1 = fx_hash21(tile_id + vec2<f32>(17.3, 41.9));
    let h2 = fx_hash21(tile_id + vec2<f32>(73.1, 19.7));
    let glaze_amp = mix(0.025, 0.11, ctx.param_c);
    let glaze_luma = 1.0 + (h1 - 0.5) * 2.0 * glaze_amp;
    let glaze_warm = vec3<f32>(1.0 + (h2 - 0.5) * 0.045, 1.0, 1.0 - (h2 - 0.5) * 0.045);

    let mono_col = ctx.tint * (0.22 + 0.88 * tile_luma);
    var tile_col = mix(mono_col, src, ctx.color_mix) * glaze_luma * glaze_warm;

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    var breath = 0.0;
    var wave_lift = 0.0;
    var wave_spec = 0.0;
    var light_dir = vec2<f32>(-0.6499337, -0.7599909);

    if (ctx.motion > 0.0001) {
        let diag = center_uv.x * 4.4 + center_uv.y * 2.8;
        let w_primary = sin(phase * 1.75 - diag + h1 * 1.15);
        let w_secondary = cos(phase * 1.10 + center_uv.x * 2.1 - center_uv.y * 3.3 + h2 * 1.7);
        let wave = w_primary * 0.72 + w_secondary * 0.28;
        let img_drive = 0.42 + 0.58 * tile_luma + 0.45 * tile_sal;

        breath = wave * 0.028 * img_drive * ctx.motion;
        wave_lift = wave * 0.085 * img_drive * ctx.motion;
        wave_spec = fx_sstep(0.15, 0.92, 0.5 + 0.5 * w_primary) * (0.06 + 0.16 * tile_luma + 0.24 * tile_sal) * ctx.motion;

        let ang = -2.277 + sin(phase * 0.85) * 0.45 * ctx.motion;
        light_dir = vec2<f32>(cos(ang), sin(ang));
    }

    let hex_dist = fx_hex_dist(gv);
    let aa = clamp(1.15 / max(cell_px, 4.0), 0.006, 0.055);
    let mortar_gap = mix(0.028, 0.105, ctx.param_a);
    let tile_edge = clamp(0.5 - mortar_gap + breath, 0.32, 0.486);

    let tile_mask = 1.0 - fx_sstep(tile_edge - aa, tile_edge + aa, hex_dist);

    // Anti-aliased ceramic bevel highlight + shadow rim.
    let bevel_strength = mix(0.18, 0.82, ctx.param_b);
    let bevel_w = clamp(0.075 + 0.055 * ctx.param_b, 0.05, 0.14);
    let bevel_t = fx_sstep(tile_edge - bevel_w - aa, tile_edge - aa * 0.4, hex_dist);
    let dir = fx_norm_safe(gv, vec2<f32>(0.0, -1.0));
    let ndl = dot(dir, light_dir);

    let hi_rim = max(ndl, 0.0) * bevel_t * bevel_strength;
    let lo_rim = max(-ndl, 0.0) * bevel_t * bevel_strength;

    // Subtle pillowed glaze shading across tile face.
    let radial_ratio = clamp(hex_dist / max(tile_edge, 0.1), 0.0, 1.0);
    let face_curve = 1.04 - 0.09 * radial_ratio * radial_ratio;
    let specular_col = mix(tile_col, vec3<f32>(1.0, 0.99, 0.97), 0.55);

    tile_col = tile_col * face_curve * (1.0 + wave_lift - lo_rim * 0.38);
    tile_col = tile_col + specular_col * (hi_rim * 0.34 + wave_spec * (0.45 + 0.55 * bevel_t));
    tile_col = fx_soft_shoulder(tile_col);

    // Dark recessed mortar between hexagonal ceramic tiles.
    let mortar_col = mix(vec3<f32>(0.032, 0.035, 0.042), src * 0.18, 0.35 * ctx.color_mix);
    let out_col = mix(mortar_col, tile_col, tile_mask);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
