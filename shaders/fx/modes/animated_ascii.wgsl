// MIT - Rastra v2.3.0 FX Mode 33: `animated_ascii`
// Crisp 5x7 typographic ASCII grid with vivid ink-backed color and smart luminance/edge wave motion.

fn fx_ascii_bit(glyph_idx: u32, col: u32, row: u32) -> f32 {
    let bits = fx_glyph_row(min(glyph_idx, 9u) * 7u + min(row, 6u));
    let mask = (bits >> (4u - min(col, 4u))) & 1u;
    return f32(mask);
}

fn fx_ascii_sample_glyph(glyph_idx: u32, local: vec2<f32>) -> vec2<f32> {
    let gx = (local.x - 0.12) / 0.76 * 5.0;
    let gy = (local.y - 0.10) / 0.80 * 7.0;
    if (gx < 0.0 || gx >= 5.0 || gy < 0.0 || gy >= 7.0) {
        return vec2<f32>(0.0, 0.0);
    }
    let col = u32(floor(gx));
    let row = u32(floor(gy));
    let core = fx_ascii_bit(glyph_idx, col, row);

    let sub = fract(vec2<f32>(gx, gy)) - vec2<f32>(0.5, 0.5);
    let inset = 1.0 - fx_sstep(0.38, 0.50, max(abs(sub.x), abs(sub.y)));
    let crisp = core * (0.86 + 0.14 * inset);

    var halo = core;
    if (col > 0u) {
        halo = max(halo, fx_ascii_bit(glyph_idx, col - 1u, row) * 0.42);
    }
    if (col < 4u) {
        halo = max(halo, fx_ascii_bit(glyph_idx, col + 1u, row) * 0.42);
    }
    if (row > 0u) {
        halo = max(halo, fx_ascii_bit(glyph_idx, col, row - 1u) * 0.42);
    }
    if (row < 6u) {
        halo = max(halo, fx_ascii_bit(glyph_idx, col, row + 1u) * 0.42);
    }
    return vec2<f32>(crisp, halo);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_mult = mix(0.68, 1.42, ctx.param_c);
    let cell_w = clamp(
        (ctx.res.x * ctx.scale / max(ctx.density, 16.0)) * cell_mult,
        7.0 * ctx.px_scale,
        36.0 * ctx.px_scale
    );
    let cell_size = vec2<f32>(cell_w, cell_w * 1.38);
    let grid = (ctx.uv * ctx.res) / cell_size;
    let cid = floor(grid);
    let local = grid - cid;

    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_size / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
    let q = (cell_size * 0.28) / ctx.res;
    let c0 = fx_sample_rgb(cell_uv, ctx.chroma);
    let c1 = fx_sample_rgb(cell_uv + vec2<f32>(q.x, q.y), ctx.chroma);
    let c2 = fx_sample_rgb(cell_uv + vec2<f32>(-q.x, q.y), ctx.chroma);
    let c3 = fx_sample_rgb(cell_uv + vec2<f32>(q.x, -q.y), ctx.chroma);
    let c4 = fx_sample_rgb(cell_uv + vec2<f32>(-q.x, -q.y), ctx.chroma);
    let cell_rgb = (c0 * 2.0 + c1 + c2 + c3 + c4) * 0.16666667;
    let cell_luma = clamp(fx_luma(cell_rgb), 0.0, 1.0);

    // Cell-scale Sobel-like edge strength for smart edge-aware glyph density & motion.
    let step_uv = cell_size / ctx.res;
    let l_l = fx_luma(fx_sample(cell_uv - vec2<f32>(step_uv.x, 0.0)));
    let l_r = fx_luma(fx_sample(cell_uv + vec2<f32>(step_uv.x, 0.0)));
    let l_u = fx_luma(fx_sample(cell_uv - vec2<f32>(0.0, step_uv.y)));
    let l_d = fx_luma(fx_sample(cell_uv + vec2<f32>(0.0, step_uv.y)));
    let cell_edge = clamp(length(vec2<f32>(l_r - l_l, l_d - l_u)) * 1.65, 0.0, 1.0);

    // Tone-mapped luminance into 10-level ASCII density ramp: ` .:-=+*#%@`.
    let tone = clamp(fx_pow_safe(cell_luma, 0.86) + cell_edge * 0.14, 0.0, 1.0);
    var glyph_f = clamp(tone * 9.35, 0.0, 9.0);
    var pulse = 1.0;

    if (ctx.motion > 0.0001) {
        let m = ctx.motion;
        let t = ctx.time;
        let wave_amp = 0.55 + 0.90 * ctx.param_a;
        let activity = clamp(cell_luma * 0.65 + cell_edge * 1.45, 0.0, 1.0);
        let calm_gate = fx_sstep(0.06, 0.34, activity);

        let wave_coord = cid.x * 0.13 - cid.y * 0.21 + cell_luma * 4.2 + cell_edge * 2.8;
        let scan_wave = 0.5 + 0.5 * sin(wave_coord - t * 2.75);
        let wave_crest = fx_sstep(0.52, 0.98, scan_wave);

        let cell_seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let rate = (1.8 + 6.0 * activity) * wave_amp;
        let tick = floor(t * rate + cell_seed * 13.0 + scan_wave * 2.4);
        let rnd = fx_hash21(cid + vec2<f32>(tick * 1.37, tick * 2.91)) * 2.0 - 1.0;

        let base_glyph = glyph_f;
        let shift = (rnd * (0.95 + 1.85 * activity) + wave_crest * 1.45 * activity) * calm_gate * m * wave_amp;
        let min_glyph = select(0.0, 1.0, cell_luma > 0.05 || cell_edge > 0.12);
        let lo_bound = max(min_glyph, base_glyph - 2.1);
        let hi_bound = min(9.0, base_glyph + 2.6);
        glyph_f = clamp(base_glyph + shift, lo_bound, hi_bound);

        let brightness_wave = (0.34 * wave_crest + 0.14 * (scan_wave - 0.5)) * (0.22 + 0.78 * activity);
        pulse = 1.0 + brightness_wave * m * wave_amp;
    }

    let glyph_idx = u32(clamp(floor(glyph_f + 0.5), 0.0, 9.0));
    let glyph = fx_ascii_sample_glyph(glyph_idx, local);
    let glyph_mask = glyph.x;
    let glyph_halo = glyph.y;

    // Deep ink-tinted dark background & vivid color foreground (ASCII Magic v2 palette feel).
    let chroma_boost = mix(vec3<f32>(cell_luma), cell_rgb, 1.24);
    let glow_gain = 1.08 + 0.42 * ctx.param_b;
    let vivid_photo = clamp(chroma_boost * glow_gain + vec3<f32>(0.025 * cell_edge), vec3<f32>(0.0), vec3<f32>(1.35));
    let mono_ink = ctx.tint * (0.28 + 0.92 * tone) * glow_gain;
    let fg_base = mix(mono_ink, vivid_photo, ctx.color_mix) * pulse;

    let ink_base = vec3<f32>(0.018, 0.022, 0.032);
    let dark_bg = mix(ink_base, cell_rgb * 0.17, 0.45 + 0.35 * ctx.color_mix);
    let glow_bg = mix(dark_bg, fg_base * 0.32, glyph_halo * (0.14 + 0.28 * ctx.param_b));

    let out_col = mix(glow_bg, fg_base, glyph_mask);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
