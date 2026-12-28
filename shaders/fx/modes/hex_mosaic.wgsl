// MIT - Rastra v2.4.0 FX Mode 40: `hex_mosaic` (Razor-Sharp Architectural Honeycomb Mosaic)
// Precision-cut hexagonal porcelain tiles with pixel-exact AA, obsidian dark preservation,
// crisp micro-bevel catchlight, Oklab chroma clarity, and luminance-adaptive micro-grout.

fn fx_hex_dist(q: vec2<f32>) -> f32 {
    let a = abs(q);
    return max(a.x, dot(a, vec2<f32>(0.5, 0.8660254)));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = max(12.0 * ctx.px_scale, ctx.res.x * ctx.scale * 1.45 / max(ctx.density, 10.0));
    let p = (ctx.uv * ctx.res) / cell_px;

    // Two-lattice exact pointy-top honeycomb grid (isotropic in output pixel space).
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

    // 5-tap hex-interior stencil: clean anti-aliased tile color, mean_luma, and highlight saliency.
    let tap_off = vec2<f32>(0.26 * cell_px) / ctx.res;
    let c0 = fx_sample_rgb(center_uv, ctx.chroma);
    let c1 = fx_sample(center_uv + vec2<f32>(-tap_off.x, -tap_off.y));
    let c2 = fx_sample(center_uv + vec2<f32>(tap_off.x, -tap_off.y));
    let c3 = fx_sample(center_uv + vec2<f32>(-tap_off.x, tap_off.y));
    let c4 = fx_sample(center_uv + vec2<f32>(tap_off.x, tap_off.y));

    let hex_avg = c0 * 0.40 + (c1 + c2 + c3 + c4) * 0.15;
    let l0 = fx_luma(c0);
    let mean_luma = l0 * 0.40 + (fx_luma(c1) + fx_luma(c2) + fx_luma(c3) + fx_luma(c4)) * 0.15;
    let tile_sal = clamp(abs(l0 - mean_luma) * 3.0 + max(hex_avg.r, max(hex_avg.g, hex_avg.b)) * 0.35, 0.0, 1.0);

    // Preserve pure jet-black dark voids while lifting dim subjects cleanly.
    let raw_peak = max(hex_avg.r, max(hex_avg.g, hex_avg.b));
    let dark_gate = fx_sstep(0.035, 0.16, raw_peak);
    let src_exp = mix(hex_avg * 0.96, fx_adaptive_exposure(hex_avg, mean_luma), dark_gate);

    // Subtle Oklab chroma clarity for vibrant architectural ceramic glaze.
    let lab = fx_srgb_to_oklab(src_exp);
    let src = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * 1.07, lab.z * 1.07));
    let tile_luma = fx_luma(src);

    let h1 = fx_hash21(tile_id + vec2<f32>(17.3, 41.9));
    let h2 = fx_hash21(tile_id + vec2<f32>(73.1, 19.7));
    let glaze_amp = mix(0.0, 0.055, ctx.param_c);
    let glaze_luma = 1.0 + (h1 - 0.5) * 2.0 * glaze_amp;
    let glaze_warm = vec3<f32>(1.0 + (h2 - 0.5) * 0.025 * ctx.param_c, 1.0, 1.0 - (h2 - 0.5) * 0.025 * ctx.param_c);

    let mono_col = ctx.tint * (0.16 + 0.90 * tile_luma);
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

        breath = wave * 0.030 * img_drive * ctx.motion;
        wave_lift = wave * 0.12 * img_drive * ctx.motion;
        wave_spec = fx_sstep(0.12, 0.92, 0.5 + 0.5 * w_primary) * (0.08 + 0.16 * tile_luma + 0.24 * tile_sal) * ctx.motion;

        let ang = -2.277 + sin(phase * 0.85) * 0.52 * ctx.motion;
        light_dir = vec2<f32>(cos(ang), sin(ang));
    }

    let hex_dist = fx_hex_dist(gv);
    // Razor-sharp 1-pixel analytical AA across the hex perimeter.
    let aa = clamp(0.56 / max(cell_px, 4.0), 0.004, 0.032);
    let mortar_gap = mix(0.008, 0.046, ctx.param_a);
    let tile_edge = clamp(0.5 - mortar_gap + breath, 0.40, 0.494);

    let tile_mask = 1.0 - fx_sstep(tile_edge - aa, tile_edge + aa, hex_dist);

    // Crisp architectural ceramic micro-bevel catchlight (present even at default param_b = 0.5).
    let bevel_strength = mix(0.10, 0.58, ctx.param_b);
    let bevel_w = clamp(0.048 + 0.042 * ctx.param_b, 0.036, 0.095);
    let bevel_t = fx_sstep(tile_edge - bevel_w - aa, tile_edge - aa * 0.35, hex_dist);
    let dir = fx_norm_safe(gv, vec2<f32>(0.0, -1.0));
    let ndl = dot(dir, light_dir);

    let hi_rim = max(ndl, 0.0) * bevel_t * bevel_strength;
    let lo_rim = max(-ndl, 0.0) * bevel_t * bevel_strength;

    let radial_ratio = clamp(hex_dist / max(tile_edge, 0.1), 0.0, 1.0);
    let face_curve = 1.0 + (0.018 - 0.038 * radial_ratio * radial_ratio) * (0.35 + 0.65 * ctx.param_b);
    let specular_col = mix(tile_col, vec3<f32>(1.0, 0.995, 0.98), 0.60);

    tile_col = tile_col * face_curve * (1.0 + wave_lift - lo_rim * 0.28);
    tile_col = tile_col + specular_col * ((hi_rim * 0.30 + wave_spec * (0.45 + 0.55 * bevel_t)) * mix(0.45, 1.0, dark_gate));
    tile_col = fx_soft_shoulder(tile_col);

    // Luminance-adaptive precision micro-grout (deep graphite on darks, refined silver-mist on bright skies).
    let dark_seam = tile_col * 0.46;
    let bright_seam = mix(tile_col * 0.84, vec3<f32>(0.92, 0.95, 0.98), 0.22);
    let mortar_col = mix(dark_seam, bright_seam, fx_sstep(0.54, 0.88, tile_luma));
    let out_col = mix(mortar_col, tile_col, tile_mask);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
