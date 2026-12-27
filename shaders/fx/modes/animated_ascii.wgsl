// MIT - Rastra v2.3.0 FX Mode 33: `animated_ascii`
// Crisp counter-preserving 5x7 typographic ASCII overlay with dual-polarity legibility,
// adaptive exposure photo preservation, distance-weighted highlight halo, and edge-wave motion.

fn fx_ascii_row_bit(row_bits: u32, col: u32) -> f32 {
    return f32((row_bits >> (4u - min(col, 4u))) & 1u);
}

fn fx_ascii_sample_glyph(glyph_idx: u32, local: vec2<f32>, cell_size: vec2<f32>) -> vec2<f32> {
    let gx = (local.x - 0.13) / 0.74 * 5.0;
    let gy = (local.y - 0.10) / 0.80 * 7.0;
    var out = vec2<f32>(0.0, 0.0);
    if (gx >= -0.35 && gx < 5.35 && gy >= -0.35 && gy < 7.35) {
        let in_bounds = gx >= 0.0 && gx < 5.0 && gy >= 0.0 && gy < 7.0;
        let col_i = clamp(i32(floor(gx)), 0, 4);
        let row_i = clamp(i32(floor(gy)), 0, 6);
        let col = u32(col_i);
        let row = u32(row_i);

        let bit_px = vec2<f32>(cell_size.x * 0.74 / 5.0, cell_size.y * 0.80 / 7.0);
        let sub = fract(vec2<f32>(gx, gy)) - vec2<f32>(0.5, 0.5);
        let sub_px = abs(sub) * bit_px;
        let half_bit = bit_px * 0.46;
        let edge_d = max(sub_px.x - half_bit.x, sub_px.y - half_bit.y);
        let aa_bit = clamp(0.55, 0.35, min(bit_px.x, bit_px.y) * 0.45);

        let g = fx_glyph_pack(glyph_idx);
        let row_bits = fx_unpack_row(g, row);
        let core_bit = select(0.0, fx_ascii_row_bit(row_bits, col), in_bounds);
        let crisp = core_bit * (1.0 - fx_sstep(-aa_bit, aa_bit, edge_d));

        // Distance-weighted analytic halo from nearest active axial neighbor bit (preserves open counters).
        var min_d2 = select(9.0, 0.0, core_bit > 0.5);
        let fsub = fract(vec2<f32>(gx, gy));
        if (core_bit < 0.5) {
            if (col_i > 0 && fx_ascii_row_bit(row_bits, u32(col_i - 1)) > 0.5) {
                let dx = fsub.x + 0.08;
                min_d2 = min(min_d2, dx * dx);
            }
            if (col_i < 4 && fx_ascii_row_bit(row_bits, u32(col_i + 1)) > 0.5) {
                let dx = (1.0 - fsub.x) + 0.08;
                min_d2 = min(min_d2, dx * dx);
            }
            if (row_i > 0 && fx_ascii_row_bit(fx_unpack_row(g, u32(row_i - 1)), col) > 0.5) {
                let dy = fsub.y + 0.08;
                min_d2 = min(min_d2, dy * dy);
            }
            if (row_i < 6 && fx_ascii_row_bit(fx_unpack_row(g, u32(row_i + 1)), col) > 0.5) {
                let dy = (1.0 - fsub.y) + 0.08;
                min_d2 = min(min_d2, dy * dy);
            }
        }
        let halo = exp(-min_d2 * 2.8) * (1.0 - crisp);
        out = vec2<f32>(crisp, halo);
    }
    return out;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_mult = mix(0.75, 1.55, ctx.param_c);
    let cell_w = clamp(
        (ctx.res.x * ctx.scale / max(ctx.density, 16.0)) * cell_mult,
        8.0 * ctx.px_scale,
        36.0 * ctx.px_scale
    );
    let cell_size = vec2<f32>(cell_w, cell_w * 1.38);
    let grid = (ctx.uv * ctx.res) / cell_size;
    let cid = floor(grid);
    let local = grid - cid;

    // 5-tap cell stencil (1 chroma center + 4 diagonal taps for mean_luma & edge).
    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_size / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
    let q = (cell_size * 0.34) / ctx.res;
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
    let cell_edge = clamp(length(vec2<f32>((l2 + l4) - (l1 + l3), (l3 + l4) - (l1 + l2))) * 0.70710678, 0.0, 1.0);
    let cell_rgb = c0 * 0.44 + (c1 + c2 + c3 + c4) * 0.14;

    let cell_exp = fx_adaptive_exposure(cell_rgb, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    let l_exp = fx_luma(cell_exp);
    let p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.025, 0.16, cell_edge);
    let drive = clamp(max(l_exp, 0.62 * p_exp) + 0.14 * e_gate, 0.0, 1.0);
    let vis = fx_sstep(0.04, 0.22, drive + 0.08 * e_gate);

    // 10-level ASCII density ramp: ` .:-=+*#%@`.
    var glyph_f = clamp(drive * 9.25, 0.0, 9.0);
    var pulse = 1.0;

    if (ctx.motion > 0.0001) {
        let m = ctx.motion;
        let t = ctx.time;
        let wave_amp = 0.58 + 0.85 * ctx.param_a;
        let activity = clamp(drive * 0.65 + e_gate * 0.75, 0.0, 1.0);
        let calm_gate = fx_sstep(0.05, 0.30, activity);

        let wave_coord = cid.x * 0.14 - cid.y * 0.22 + drive * 4.2 + e_gate * 2.4;
        let scan_wave = 0.5 + 0.5 * sin(wave_coord - t * 2.8);
        let wave_crest = fx_sstep(0.48, 0.96, scan_wave);

        let cell_seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let rate = (2.0 + 6.0 * activity) * wave_amp;
        let tick = floor(t * rate + cell_seed * 13.0 + scan_wave * 2.4);
        let rnd = fx_hash21(cid + vec2<f32>(tick * 1.37, tick * 2.91)) * 2.0 - 1.0;

        let base_glyph = glyph_f;
        let shift = (rnd * (1.1 + 1.9 * activity) + wave_crest * 1.6 * activity) * calm_gate * m * wave_amp;
        let min_glyph = select(0.0, 1.0, drive > 0.06 || e_gate > 0.15);
        glyph_f = clamp(base_glyph + shift, max(min_glyph, base_glyph - 2.3), min(9.0, base_glyph + 2.8));

        pulse = 1.0 + (0.42 * wave_crest + 0.16 * (scan_wave - 0.5)) * (0.25 + 0.75 * activity) * m * wave_amp;
    }

    let glyph_idx = u32(clamp(floor(glyph_f + 0.5), 0.0, 9.0));
    let glyph = fx_ascii_sample_glyph(glyph_idx, local, cell_size);
    let glyph_mask = glyph.x * vis;
    let glyph_halo = glyph.y * vis;

    // Dual-polarity glyph ink: glowing vivid marks on dark/midtones, dark graphic ink on bright plateaus.
    let chroma_pop = max(mix(vec3<f32>(l_exp), cell_exp, 1.28), vec3<f32>(0.0));
    let pos_photo = clamp(chroma_pop * (1.10 + 0.34 * ctx.param_b) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_mono = clamp(ctx.tint * (0.35 + 0.85 * drive) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_ink = mix(pos_mono, pos_photo, ctx.color_mix);

    let hi_bg = fx_sstep(0.56, 0.84, fx_luma(src_exp)) * (1.0 - e_gate * 0.45);
    let neg_ink = src_exp * 0.14;
    let glyph_ink = mix(pos_ink, neg_ink, hi_bg * 0.88);

    // Highlight-gated analytic glow halo (suppressed on bright white plateaus).
    let halo_gate = fx_sstep(0.42, 0.86, drive) * (1.0 - hi_bg * 0.85);
    let glow_rgb = pos_ink * glyph_halo * halo_gate * (0.32 + 0.48 * ctx.param_b) * pulse;

    let bg_keep = mix(0.84, 0.94, ctx.param_b * 0.5 + 0.25);
    let composed = fx_overlay_composite(src_exp, glyph_mask, glyph_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
