// MIT - Rastra v2.4.0 FX Mode 33: `animated_ascii` (SOTA Procedural Vector SDF ASCII Wave)
// Razor-sharp vector SDF glyphs in output-pixel space (1-pixel AA, zero blurry bitmaps),
// Acerola-style directional Sobel edge glyphs (|, -, /, \), open-counter density ramp,
// clean jet-black void floor, and unified dual-polarity with inverted ink density on bright skies.

fn fx_ascii_vec_glyph(
    glyph_id: i32,
    p: vec2<f32>,
    rx: f32,
    ry: f32,
    sw: f32
) -> f32 {
    // Edge directional glyphs: 10='|', 11='-', 12='/', 13='\'
    // Density ramp glyphs: 1='.', 2=':', 3='-', 4='=', 5='+', 6='x', 7='*', 8='#', 9='@'
    var d = 100.0;
    if (glyph_id == 1) {
        d = length(p - vec2<f32>(0.0, ry * 0.42)) - sw * 1.25;
    } else if (glyph_id == 2) {
        let d1 = length(p - vec2<f32>(0.0, -ry * 0.36));
        let d2 = length(p - vec2<f32>(0.0, ry * 0.36));
        d = min(d1, d2) - sw * 1.15;
    } else if (glyph_id == 3 || glyph_id == 11) {
        let ex = select(rx * 0.72, rx * 0.92, glyph_id == 11);
        d = fx_seg_dist(p, vec2<f32>(-ex, 0.0), vec2<f32>(ex, 0.0)) - sw;
    } else if (glyph_id == 4) {
        let ex = rx * 0.78;
        let dy = ry * 0.28;
        let d1 = fx_seg_dist(p, vec2<f32>(-ex, -dy), vec2<f32>(ex, -dy));
        let d2 = fx_seg_dist(p, vec2<f32>(-ex, dy), vec2<f32>(ex, dy));
        d = min(d1, d2) - sw;
    } else if (glyph_id == 5) {
        let d1 = fx_seg_dist(p, vec2<f32>(-rx * 0.80, 0.0), vec2<f32>(rx * 0.80, 0.0));
        let d2 = fx_seg_dist(p, vec2<f32>(0.0, -ry * 0.68), vec2<f32>(0.0, ry * 0.68));
        d = min(d1, d2) - sw;
    } else if (glyph_id == 6) {
        let ex = rx * 0.72;
        let ey = ry * 0.64;
        let d1 = fx_seg_dist(p, vec2<f32>(-ex, -ey), vec2<f32>(ex, ey));
        let d2 = fx_seg_dist(p, vec2<f32>(-ex, ey), vec2<f32>(ex, -ey));
        d = min(d1, d2) - sw;
    } else if (glyph_id == 7) {
        let ex = rx * 0.72;
        let ey = ry * 0.56;
        let d1 = fx_seg_dist(p, vec2<f32>(-ex, -ey), vec2<f32>(ex, ey));
        let d2 = fx_seg_dist(p, vec2<f32>(-ex, ey), vec2<f32>(ex, -ey));
        let d3 = fx_seg_dist(p, vec2<f32>(0.0, -ry * 0.78), vec2<f32>(0.0, ry * 0.78));
        d = min(min(d1, d2), d3) - sw * 0.92;
    } else if (glyph_id == 8) {
        let vx = rx * 0.36;
        let hy = ry * 0.30;
        let dv1 = fx_seg_dist(p, vec2<f32>(-vx, -ry * 0.80), vec2<f32>(-vx, ry * 0.80));
        let dv2 = fx_seg_dist(p, vec2<f32>(vx, -ry * 0.80), vec2<f32>(vx, ry * 0.80));
        let dh1 = fx_seg_dist(p, vec2<f32>(-rx * 0.82, -hy), vec2<f32>(rx * 0.82, -hy));
        let dh2 = fx_seg_dist(p, vec2<f32>(-rx * 0.82, hy), vec2<f32>(rx * 0.82, hy));
        d = min(min(dv1, dv2), min(dh1, dh2)) - sw * 0.88;
    } else if (glyph_id == 9) {
        // Open-counter typographic '@' / nested geometric target (never a muddy solid block).
        let r_out = min(rx * 0.86, ry * 0.76);
        let r_in = r_out * 0.42;
        let outer = abs(length(p) - r_out) - sw * 0.92;
        let inner = abs(length(p) - r_in) - sw * 0.85;
        let stem = fx_seg_dist(p, vec2<f32>(r_in, -r_in * 0.5), vec2<f32>(r_out * 0.92, r_in * 0.7)) - sw * 0.85;
        d = min(min(outer, inner), stem);
    } else if (glyph_id == 10) {
        d = fx_seg_dist(p, vec2<f32>(0.0, -ry * 0.92), vec2<f32>(0.0, ry * 0.92)) - sw;
    } else if (glyph_id == 12) {
        d = fx_seg_dist(p, vec2<f32>(-rx * 0.84, ry * 0.84), vec2<f32>(rx * 0.84, -ry * 0.84)) - sw;
    } else if (glyph_id == 13) {
        d = fx_seg_dist(p, vec2<f32>(-rx * 0.84, -ry * 0.84), vec2<f32>(rx * 0.84, ry * 0.84)) - sw;
    }
    return d;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_mult = mix(0.76, 1.52, ctx.param_c);
    let cell_w = clamp(
        (ctx.res.x * ctx.scale / max(ctx.density, 16.0)) * cell_mult,
        8.0 * ctx.px_scale,
        34.0 * ctx.px_scale
    );
    let cell_size = vec2<f32>(cell_w, cell_w * 1.38);
    let grid = (ctx.uv * ctx.res) / cell_size;
    let cid = floor(grid);
    let local = grid - cid;
    let p_px = (local - vec2<f32>(0.5, 0.5)) * cell_size;

    // 5-tap cell stencil (1 chroma center + 4 diagonal taps for Sobel gradient & mean_luma).
    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_size / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
    let q = (cell_size * 0.35) / ctx.res;
    let c0 = fx_sample_rgb(cell_uv, ctx.chroma);
    let c1 = fx_sample(clamp(cell_uv + vec2<f32>(-q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c2 = fx_sample(clamp(cell_uv + vec2<f32>(q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c3 = fx_sample(clamp(cell_uv + vec2<f32>(-q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c4 = fx_sample(clamp(cell_uv + vec2<f32>(q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(c0);
    let l1 = fx_luma(c1);
    let l2 = fx_luma(c2);
    let l3 = fx_luma(c3);
    let l4 = fx_luma(c4);
    let mean_luma = clamp(l0 * 0.36 + (l1 + l2 + l3 + l4) * 0.16, 0.0, 1.0);
    let gx = (l2 + l4) - (l1 + l3);
    let gy = (l3 + l4) - (l1 + l2);
    let cell_edge = clamp(length(vec2<f32>(gx, gy)) * 0.70710678, 0.0, 1.0);
    let cell_rgb = c0 * 0.50 + (c1 + c2 + c3 + c4) * 0.125;

    // Pure-black void preservation (no muddy purple lift on black backgrounds).
    let raw_cell_peak = max(cell_rgb.r, max(cell_rgb.g, cell_rgb.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let cell_exp = mix(cell_rgb, fx_adaptive_exposure(cell_rgb, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);
    let e_gate = fx_sstep(0.03, 0.16, cell_edge);
    let drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

    // Unified dual-polarity: bright plateaus use inverted ink density (lighter sky -> airy dots, darker contours -> dense glyphs).
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));
    let vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.18 * e_gate);

    let pos_density = clamp(drive * 8.6 + 0.8, 1.0, 9.0);
    let neg_density = clamp((1.05 - mean_luma * 0.88) * 6.5 + e_gate * 3.2, 1.0, 8.0);
    var glyph_f = mix(pos_density, neg_density, is_bright_bg);
    var pulse = 1.0;

    if (ctx.motion > 0.0001) {
        let m = ctx.motion;
        let t = ctx.time;
        let wave_amp = 0.58 + 0.85 * ctx.param_a;
        let activity = clamp(drive * 0.62 + e_gate * 0.78, 0.0, 1.0);
        let calm_gate = fx_sstep(0.05, 0.30, activity);

        let wave_coord = cid.x * 0.14 - cid.y * 0.22 + drive * 4.2 + e_gate * 2.4;
        let scan_wave = 0.5 + 0.5 * sin(wave_coord - t * 2.8);
        let wave_crest = fx_sstep(0.48, 0.96, scan_wave);

        let cell_seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let rate = (2.0 + 6.0 * activity) * wave_amp;
        let tick = fx_step_wrap(floor(t * rate + cell_seed * 13.0 + scan_wave * 2.4));
        let rnd = fx_hash21(cid + vec2<f32>(tick * 1.37, tick * 2.91)) * 2.0 - 1.0;

        let base_g = glyph_f;
        let shift = (rnd * (1.2 + 1.8 * activity) + wave_crest * 1.6 * activity) * calm_gate * m * wave_amp;
        glyph_f = clamp(base_g + shift, max(1.0, base_g - 2.2), min(9.0, base_g + 2.4));
        pulse = 1.0 + (0.38 * wave_crest + 0.14 * (scan_wave - 0.5)) * (0.25 + 0.75 * activity) * m * wave_amp;
    }

    // Select directional edge glyph (|, -, /, \) on strong coherent edges, else crisp density ramp glyph.
    var glyph_id = i32(clamp(floor(glyph_f + 0.5), 1.0, 9.0));
    if (cell_edge > 0.14) {
        // Edge tangent runs perpendicular to gradient (gx, gy): t = (-gy, gx).
        let tx = -gy;
        let ty = gx;
        let atx = abs(tx);
        let aty = abs(ty);
        if (aty > atx * 2.25) {
            glyph_id = 10; // '|'
        } else if (atx > aty * 2.25) {
            glyph_id = 11; // '-'
        } else if (tx * ty < 0.0) {
            glyph_id = 12; // '/'
        } else {
            glyph_id = 13; // '\'
        }
    }

    let rx = cell_size.x * 0.36;
    let ry = cell_size.y * 0.35;
    let sw_hi = min(1.35 * ctx.px_scale, cell_w * 0.13);
    let sw = clamp(0.56 * ctx.px_scale + 0.032 * cell_w, min(0.48, sw_hi), sw_hi);

    // Razor-sharp 1-pixel SDF vector coverage (zero blurry bitmap blocks!).
    let d_px = fx_ascii_vec_glyph(glyph_id, p_px, rx, ry, sw);
    let glyph_mask = (1.0 - fx_sstep(-0.46, 0.46, d_px)) * vis;

    // Dual-polarity typographic ink: vivid luminous on dark/mid, refined deep-slate ink on bright skies.
    let chroma_pop = max(mix(vec3<f32>(l_exp), cell_exp, 1.30), vec3<f32>(0.0));
    let pos_photo = clamp(mix(chroma_pop * (1.14 + 0.32 * ctx.param_b) * pulse, vec3<f32>(1.0, 0.99, 0.96), fx_sstep(0.66, 0.94, drive) * 0.34), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_mono = clamp(ctx.tint * (0.42 + 0.80 * drive) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_ink = mix(pos_mono, pos_photo, ctx.color_mix);
    let neg_ink = clamp(mix(cell_exp * 0.22, vec3<f32>(0.06, 0.09, 0.15), 0.52), vec3<f32>(0.03), vec3<f32>(0.26));

    let bg_keep = mix(0.84, 0.94, ctx.param_b * 0.4 + 0.3);
    let base_photo = clamp(src_exp * mix(bg_keep, 0.96, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), glyph_mask * 0.94), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = glyph_mask * mix(0.62, 0.42, fx_sstep(0.76, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    var col = mix(pos_comp, neg_comp, is_bright_bg);

    // Tight bounded micro-glow ONLY on high-drive luminous dark/midtone glyphs (zero bright-sky haze).
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell_w, 0.48 * cell_w, length(p_px));
    let glow_rgb = pos_ink
        * (0.26 * fx_sstep(0.48, 0.88, drive) / (1.0 + 3.4 * d_out * d_out))
        * (0.45 + 0.65 * ctx.param_b)
        * pulse
        * bound_fade
        * (1.0 - is_bright_bg)
        * (1.0 - glyph_mask * 0.88);
    col = col + (vec3<f32>(1.0) - col) * clamp(glow_rgb, vec3<f32>(0.0), vec3<f32>(0.42));

    return fx_soft_shoulder(col);
}
