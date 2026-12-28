// MIT - Rastra v2.4.0 FX Mode 62: `specimen` (Swiss Editorial & CV Tracking Specimen Lab)
// Tracks 6-10 salient targets across DETAIL, DARK, and BRIGHT via relaxed local-contrast 3x3 NMS,
// crisp L-bracketed target frames, outer Swiss crosshairs, coordinate badges (`x:NNN y:NNN`),
// telemetry links, and delicate specimen grid ticks over razor-sharp photography.
// UI sliders: GRID / MARKS / TONE.
// Tap budget: 1 prelude (`ctx.rgb`) + 9 macro-cell probes = 10 taps total.

fn specimen_digit_bits(code: u32) -> u32 {
    let c = min(code, 12u);
    var p = 0x04100410u;
    switch c >> 1u {
        case 0u: { p = 0x24927b6fu; }
        case 1u: { p = 0x72cf73e7u; }
        case 2u: { p = 0x79cf5bc9u; }
        case 3u: { p = 0x724979efu; }
        case 4u: { p = 0x7bcf7befu; }
        case 5u: { p = 0x5a925aadu; }
        default: { p = 0x04100410u; }
    }
    return select(p & 65535u, p >> 16u, (c & 1u) != 0u);
}

fn specimen_label_mask(p_px: vec2<f32>, origin_px: vec2<f32>, bit_px: f32, x_val: u32, y_val: u32) -> f32 {
    let rel = (p_px - origin_px) / max(bit_px, 0.5);
    var out = 0.0;
    if (rel.x >= 0.0 && rel.y >= 0.0 && rel.x < 44.0 && rel.y < 5.0) {
        let slot = u32(floor(rel.x * 0.25));
        let lx = rel.x - f32(slot) * 4.0;
        if (lx < 3.0 && slot != 5u) {
            let is_y = slot >= 6u;
            let s = select(slot, slot - 6u, is_y);
            let v = min(select(x_val, y_val, is_y), 999u);
            var code = 12u;
            if (s == 0u) { code = select(10u, 11u, is_y); }
            else if (s == 2u) { code = (v / 100u) % 10u; }
            else if (s == 3u) { code = (v / 10u) % 10u; }
            else if (s == 4u) { code = v % 10u; }
            let bit_idx = (4u - min(u32(floor(rel.y)), 4u)) * 3u + (2u - min(u32(floor(lx)), 2u));
            out = f32((specimen_digit_bits(code) >> bit_idx) & 1u);
        }
    }
    return out;
}

fn specimen_round_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn specimen_dotted_link(lctx: vec4<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let len = length(ab);
    var out = 0.0;
    if (len >= 4.0) {
        let pxs = lctx.z;
        let line = 1.0 - fx_sstep(0.55 * pxs, 1.15 * pxs, fx_seg_dist(lctx.xy, a, b));
        out = line * step(fract((dot(lctx.xy - a, ab) / len + lctx.w) / (7.0 * pxs)), 0.44);
    }
    return out;
}

struct SpecimenCell {
    pos: vec2<f32>,
    rgb: vec3<f32>,
};

struct SpecimenRow {
    p0: vec2<f32>,
    p1: vec2<f32>,
    p2: vec2<f32>,
    c0: vec3<f32>,
    c1: vec3<f32>,
    c2: vec3<f32>,
};

fn specimen_cell(cid: vec2<f32>, cell_px: f32, inv_res: vec2<f32>) -> SpecimenCell {
    let h = fx_hash22(cid + vec2<f32>(11.7, 29.3));
    let pos = (cid + vec2<f32>(0.5, 0.5) + (h - vec2<f32>(0.5, 0.5)) * vec2<f32>(0.18, 0.14)) * cell_px;
    let rgb = fx_sample(clamp(pos * inv_res, vec2<f32>(0.0), vec2<f32>(1.0)));
    return SpecimenCell(pos, rgb);
}

fn specimen_row(base_id: vec2<f32>, dy: f32, cell_px: f32, inv_res: vec2<f32>) -> SpecimenRow {
    let a = specimen_cell(base_id + vec2<f32>(-1.0, dy), cell_px, inv_res);
    let b = specimen_cell(base_id + vec2<f32>(0.0, dy), cell_px, inv_res);
    let c = specimen_cell(base_id + vec2<f32>(1.0, dy), cell_px, inv_res);
    return SpecimenRow(a.pos, b.pos, c.pos, a.rgb, b.rgb, c.rgb);
}

fn specimen_score(c: vec3<f32>, pos: vec2<f32>, mean_rgb: vec3<f32>, mean_luma: f32) -> f32 {
    let pk = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let sat = pk - mn;
    let l = fx_luma(c);
    let dev = length(c - mean_rgb);
    let contrast_pk = max(l - mean_luma, 0.0);
    return dev * 0.92 + sat * 0.44 + contrast_pk * 0.32 + fx_hash21(pos * 0.013) * 0.032;
}

fn specimen_row_scores(r: SpecimenRow, mean_rgb: vec3<f32>, mean_luma: f32) -> vec3<f32> {
    return vec3<f32>(
        specimen_score(r.c0, r.p0, mean_rgb, mean_luma),
        specimen_score(r.c1, r.p1, mean_rgb, mean_luma),
        specimen_score(r.c2, r.p2, mean_rgb, mean_luma)
    );
}

fn specimen_fan2(lctx: vec4<f32>, c: vec2<f32>, b0: vec2<f32>, k0: bool, b1: vec2<f32>, k1: bool) -> f32 {
    var m = 0.0;
    if (k0) { m = max(m, specimen_dotted_link(lctx, c, b0)); }
    if (k1) { m = max(m, specimen_dotted_link(lctx, c, b1)); }
    return m;
}

fn specimen_fan_row(lctx: vec4<f32>, c: vec2<f32>, r: SpecimenRow, s: vec3<f32>, thr: f32) -> f32 {
    var m = specimen_fan2(lctx, c, r.p0, s.x > thr, r.p2, s.z > thr);
    if (s.y > thr) { m = max(m, specimen_dotted_link(lctx, c, r.p1)); }
    return m;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    let px = ctx.uv * ctx.res;
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    // UI sliders: param_a = GRID, param_b = MARKS, param_c = TONE.
    let cols = clamp(
        floor(mix(7.0, 14.0, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8) + 0.5),
        6.0,
        16.0
    );
    let cell_px = ctx.res.x / cols;
    let base_id = floor(px / cell_px);

    // 3x3 macro-cell saliency probe (9 taps + 1 prelude ctx.rgb = 10 taps total).
    let r0 = specimen_row(base_id, -1.0, cell_px, inv_res);
    let r1 = specimen_row(base_id, 0.0, cell_px, inv_res);
    let r2 = specimen_row(base_id, 1.0, cell_px, inv_res);

    let mean_rgb = (r0.c0 + r0.c1 + r0.c2 + r1.c0 + r1.c1 + r1.c2 + r2.c0 + r2.c1 + r2.c2) * 0.11111111;
    let mean_luma = fx_luma(mean_rgb);

    // Local-contrast saliency scores + relaxed 3x3 NMS => tracks 6-10 salient regions on DETAIL/DARK/BRIGHT.
    let s0 = specimen_row_scores(r0, mean_rgb, mean_luma);
    let s1 = specimen_row_scores(r1, mean_rgb, mean_luma);
    let s2 = specimen_row_scores(r2, mean_rgb, mean_luma);

    let max_n = max(max(max(s0.x, s0.y), max(s0.z, s1.x)), max(max(s1.z, s2.x), max(s2.y, s2.z)));
    let thr = mix(0.115, 0.036, ctx.param_b);
    let s4 = s1.y;
    let near_max = s4 + 1e-4 >= max_n;
    let relaxed = (s4 >= 0.84 * max_n) && (s4 > thr * 1.25) && (fx_hash21(base_id + vec2<f32>(5.3, 19.7)) > 0.44);
    let is_winner = (s4 > thr) && (near_max || relaxed);

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    var pulse = 1.0;
    var dash_off = 0.0;
    var scan_trail = 0.0;
    var scan_line = 0.0;
    var coord_shift: u32 = 0u;
    if (has_m) {
        pulse = 1.0 + 0.07 * sin(phase * 2.4 + (base_id.x * 0.7 + base_id.y * 1.1)) * m;
        dash_off = -phase * 28.0 * pxs * m;
        let delta_s = fract(fract(phase * 0.24 + 0.15) - ctx.uv.x + 1.0);
        scan_trail = (1.0 - fx_sstep(0.0, 0.24, delta_s)) * fx_sstep(0.0, 0.004, delta_s) * m;
        scan_line = (1.0 - fx_sstep(0.0, 1.5 * pxs * inv_res.x, min(delta_s, 1.0 - delta_s))) * m;
        coord_shift = u32(floor(fract(phase * 0.55) * 9.0));
    }

    let p4 = r1.p1;
    var hud_mask = 0.0;
    var keyline_mask = 0.0;
    var box_tint_mask = 0.0;
    if (is_winner) {
        let h_box = fx_hash22(base_id + vec2<f32>(37.1, 7.9));
        let cell_min = base_id * cell_px;
        let cell_max = (base_id + vec2<f32>(1.0, 1.0)) * cell_px;

        // Strictly fit bit_px, outer ticks, box frame, and coordinate badge inside own macro-cell
        // with guaranteed low <= high clamp bounds at all resolutions (including tiny 160x90 QA thumbnails).
        let show_lbl = cell_px >= 48.0 * pxs;
        let max_bit = max((cell_px - 6.0 * pxs) / 45.0, 0.5);
        let bit_px = min(clamp((1.85 + 0.50 * ctx.param_b) * pxs, 1.0, 2.8 * pxs), max_bit);
        let lbl_w = 44.0 * bit_px;
        let lbl_h = 5.0 * bit_px;
        let arm_hi = max(cell_px * 0.09, 0.5);
        let arm_lo = min(2.5 * pxs, arm_hi);
        let outer_arm = clamp((3.5 + 3.5 * ctx.param_b) * pxs, arm_lo, arm_hi);
        let pad_x = min(outer_arm + 2.5 * pxs, cell_px * 0.22);
        let pad_top = select(pad_x, min(lbl_h + 6.5 * pxs, cell_px * 0.32), show_lbl);
        let pad_bot = min(outer_arm + 2.5 * pxs, cell_px * 0.22);

        let max_hx = max(min(p4.x - (cell_min.x + pad_x), (cell_max.x - pad_x) - p4.x), 2.0);
        let max_hy = max(min(p4.y - (cell_min.y + pad_top), (cell_max.y - pad_bot) - p4.y), 2.0);
        let box_scale = (0.28 + 0.07 * h_box.x) * (0.85 + 0.24 * ctx.param_b) * pulse;
        let half_ext = vec2<f32>(
            min(cell_px * box_scale, max_hx),
            min(cell_px * box_scale * (0.76 + 0.20 * h_box.y), max_hy)
        );
        let min_he = min(half_ext.x, half_ext.y);
        let cr_hi = max(min_he * 0.32, 0.5);
        let cr_lo = min(2.0, cr_hi);
        let corner_r = clamp(4.0 * pxs, cr_lo, cr_hi);
        let stroke_w = clamp((1.05 + 0.70 * ctx.param_b) * pxs, 0.90 * pxs, 2.05 * pxs);

        let rel_p = px - p4;
        let sd_box = specimen_round_box(rel_p, half_ext, corner_r);
        let d_box = abs(sd_box);
        box_tint_mask = (1.0 - fx_sstep(-0.5, 0.5, sd_box)) * 0.14;
        let box_thin = (1.0 - fx_sstep(stroke_w * 0.60 - 0.45, stroke_w * 0.60 + 0.45, d_box)) * 0.74;

        // Crisp heavier Swiss L-corner brackets on all 4 corners of the specimen frame.
        let c_len = min(max(min_he * 0.42, 1.0), 16.0 * pxs);
        let in_corner = step(half_ext.x - c_len, abs(rel_p.x)) + step(half_ext.y - c_len, abs(rel_p.y));
        let box_bracket = (1.0 - fx_sstep(stroke_w * 1.30 - 0.46, stroke_w * 1.30 + 0.46, d_box)) * step(1.5, in_corner);
        let box_line = max(box_thin, box_bracket);
        let box_key = (1.0 - fx_sstep(stroke_w * 1.30 + 0.35, stroke_w * 1.30 + 2.2 * pxs, d_box)) * (1.0 - box_line);

        // Center Swiss reticle crosshair `+` + outer side ticks (clamped inside cell).
        let ch_hi = max(min_he * 0.65, 1.0);
        let ch_lo = min(3.0 * pxs, ch_hi);
        let ch_arm = clamp((4.2 + 3.2 * ctx.param_b) * pxs, ch_lo, ch_hi);
        let ch_h = (1.0 - fx_sstep(0.42 * pxs, 0.95 * pxs, abs(rel_p.y))) * (1.0 - fx_sstep(ch_arm - 0.5, ch_arm + 0.5, abs(rel_p.x)));
        let ch_v = (1.0 - fx_sstep(0.42 * pxs, 0.95 * pxs, abs(rel_p.x))) * (1.0 - fx_sstep(ch_arm - 0.5, ch_arm + 0.5, abs(rel_p.y)));
        let tick_lr = (1.0 - fx_sstep(0.42 * pxs, 0.95 * pxs, abs(rel_p.y)))
            * fx_sstep(half_ext.x + 1.0 * pxs, half_ext.x + 2.0 * pxs, abs(rel_p.x))
            * (1.0 - fx_sstep(half_ext.x + outer_arm, half_ext.x + outer_arm + 1.0 * pxs, abs(rel_p.x)));
        let tick_tb = (1.0 - fx_sstep(0.42 * pxs, 0.95 * pxs, abs(rel_p.x)))
            * fx_sstep(half_ext.y + 1.0 * pxs, half_ext.y + 2.0 * pxs, abs(rel_p.y))
            * (1.0 - fx_sstep(half_ext.y + outer_arm, half_ext.y + outer_arm + 1.0 * pxs, abs(rel_p.y)))
            * step(0.0, rel_p.y);
        let reticle = max(max(ch_h, ch_v) * 0.92, max(tick_lr, tick_tb) * 0.88);

        // Clamp coordinate badge cleanly inside cell horizontal/vertical bounds + normalized 0..999 coordinates!
        var lbl = 0.0;
        var lbl_bg = 0.0;
        if (show_lbl) {
            let lx_min = cell_min.x + 2.5 * pxs;
            let lx_max = max(lx_min, cell_max.x - lbl_w - 2.5 * pxs);
            let ly_min = cell_min.y + 2.0 * pxs;
            let label_origin = vec2<f32>(
                clamp(p4.x - half_ext.x, lx_min, lx_max),
                max(p4.y - half_ext.y - lbl_h - 3.5 * pxs, ly_min)
            );
            let nx = u32(clamp(floor(p4.x * inv_res.x * 999.0), 0.0, 999.0));
            let ny = u32(clamp(floor(p4.y * inv_res.y * 999.0), 0.0, 999.0));
            lbl = specimen_label_mask(px, label_origin, bit_px, min(nx + coord_shift, 999u), ny);
            lbl_bg = 1.0 - fx_sstep(-0.5, 0.5, specimen_round_box(px - (label_origin + vec2<f32>(lbl_w * 0.5, lbl_h * 0.5)), vec2<f32>(lbl_w * 0.5 + 1.5 * bit_px, lbl_h * 0.5 + 1.4 * bit_px), 1.8 * pxs));
        }

        hud_mask = max(max(box_line, reticle), lbl);
        keyline_mask = max(box_key * 0.85, lbl_bg * (1.0 - lbl) * 0.86);
    }

    // Subtle Swiss editorial corner registration ticks + delicate specimen hairlines on the macro grid.
    let g_off = abs(fract(px / cell_px + 0.5) - 0.5) * cell_px;
    let reg_arm = 4.5 * pxs;
    let reg_h = (1.0 - fx_sstep(0.36 * pxs, 0.88 * pxs, g_off.y)) * (1.0 - fx_sstep(reg_arm - 0.5, reg_arm + 0.5, g_off.x));
    let reg_v = (1.0 - fx_sstep(0.36 * pxs, 0.88 * pxs, g_off.x)) * (1.0 - fx_sstep(reg_arm - 0.5, reg_arm + 0.5, g_off.y));
    let grid_reg = max(reg_h, reg_v) * 0.42 * fx_sstep(0.014, 0.09, ctx.luma + mean_luma * 0.65);

    // Selective dotted telemetry links between high-saliency tracked targets.
    let link_thr = max(thr * 1.35, 0.10);
    let lctx = vec4<f32>(px.x, px.y, pxs, dash_off);
    let a1 = s0.y > link_thr;
    let a3 = s1.x > link_thr;
    let a5 = s1.z > link_thr;
    let a7 = s2.y > link_thr;
    var link_mask = 0.0;
    if (s4 > link_thr) {
        link_mask = max(
            max(specimen_fan_row(lctx, p4, r0, s0, link_thr), specimen_fan_row(lctx, p4, r2, s2, link_thr)),
            specimen_fan2(lctx, p4, r1.p0, a3, r1.p2, a5)
        );
    }
    if (a1) { link_mask = max(link_mask, specimen_fan2(lctx, r0.p1, r1.p0, a3, r1.p2, a5)); }
    if (a7) { link_mask = max(link_mask, specimen_fan2(lctx, r2.p1, r1.p0, a3, r1.p2, a5)); }

    let total_hud = clamp(max(max(max(hud_mask, link_mask * 0.85), scan_line * 0.72), grid_reg), 0.0, 1.0);

    // TONE (`param_c`) drives BOTH editorial specimen plate grade AND HUD telemetry palette
    // (0.0 = cool ice-cyan, 0.5 = Swiss specimen lime, 1.0 = warm archival amber-gold) while honoring ctx.color_mix.
    let hi_bg = fx_sstep(0.58, 0.84, ctx.luma);
    let mid_mask = fx_sstep(0.035, 0.14, ctx.luma) * (1.0 - fx_sstep(0.84, 0.96, ctx.luma));
    let desat_amt = mix(0.0, 0.52, ctx.param_c) * mid_mask;
    let grade_tint = mix(vec3<f32>(0.95, 1.00, 1.04), vec3<f32>(1.04, 1.00, 0.93), ctx.param_c);
    let mono_plate = ctx.tint * clamp(ctx.luma * 1.06, 0.0, 1.0);
    let color_plate = mix(ctx.rgb, vec3<f32>(ctx.luma) * grade_tint, desat_amt);
    let plate_tone = mix(mono_plate, color_plate, ctx.color_mix);

    // Dual-polarity HUD ink responsive to TONE + ctx.color_mix.
    let tone_lo = mix(vec3<f32>(0.34, 0.92, 1.00), vec3<f32>(0.42, 0.98, 0.36), clamp(ctx.param_c * 2.0, 0.0, 1.0));
    let tone_hi = mix(vec3<f32>(0.42, 0.98, 0.36), vec3<f32>(1.00, 0.78, 0.24), clamp((ctx.param_c - 0.5) * 2.0, 0.0, 1.0));
    let palette_hud = select(tone_lo, tone_hi, ctx.param_c >= 0.5);
    let active_hud = mix(ctx.tint, palette_hud, ctx.color_mix * 0.85 + 0.15);
    let bright_hud = mix(vec3<f32>(0.04, 0.34, 0.44), mix(vec3<f32>(0.05, 0.44, 0.16), vec3<f32>(0.48, 0.28, 0.04), clamp((ctx.param_c - 0.5) * 2.0, 0.0, 1.0)), clamp(ctx.param_c * 2.0, 0.0, 1.0));
    let hud_col = clamp(mix(active_hud, mix(ctx.tint * 0.38, bright_hud, ctx.color_mix), hi_bg * 0.78) * (1.0 + 0.32 * scan_trail), vec3<f32>(0.0), vec3<f32>(1.0));
    let glow_rgb = active_hud * clamp(0.36 * hud_mask + 0.16 * link_mask + 0.24 * scan_trail, 0.0, 0.52) * (1.0 - hi_bg * 0.92);

    var base = mix(plate_tone, mix(plate_tone, hud_col, 0.18), box_tint_mask * (1.0 - hi_bg * 0.55));
    base = mix(base, base * 0.16, keyline_mask * (0.48 + 0.42 * fx_sstep(0.38, 0.80, ctx.luma)));
    let blended = mix(base, hud_col, total_hud);
    let out_col = blended + (vec3<f32>(1.0) - blended) * glow_rgb * (1.0 - 0.78 * total_hud);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
