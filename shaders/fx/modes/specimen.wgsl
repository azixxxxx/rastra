// MIT - Rastra v2.3.0 FX Mode 62: `specimen` (CV Tracking Boxes & Coordinate HUD Overlay)
// Sharp vibrant original photography overlaid with rounded luminous lime-green CV tracking
// bounding boxes (3x3 non-maximum suppression), monospace `x:NNN y:NNN` labels, and dotted links.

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
        let line = 1.0 - fx_sstep(0.75 * pxs, 1.45 * pxs, fx_seg_dist(lctx.xy, a, b));
        out = line * step(fract((dot(lctx.xy - a, ab) / len + lctx.w) / (7.5 * pxs)), 0.44);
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
    let pos = (cid + vec2<f32>(0.5, 0.54) + (h - vec2<f32>(0.5, 0.5)) * vec2<f32>(0.14, 0.10)) * cell_px;
    let rgb = fx_sample(clamp(pos * inv_res, vec2<f32>(0.0), vec2<f32>(1.0)));
    return SpecimenCell(pos, rgb);
}

fn specimen_row(base_id: vec2<f32>, dy: f32, cell_px: f32, inv_res: vec2<f32>) -> SpecimenRow {
    let a = specimen_cell(base_id + vec2<f32>(-1.0, dy), cell_px, inv_res);
    let b = specimen_cell(base_id + vec2<f32>(0.0, dy), cell_px, inv_res);
    let c = specimen_cell(base_id + vec2<f32>(1.0, dy), cell_px, inv_res);
    return SpecimenRow(a.pos, b.pos, c.pos, a.rgb, b.rgb, c.rgb);
}

fn specimen_score(c: vec3<f32>, pos: vec2<f32>, mean_rgb: vec3<f32>) -> f32 {
    let sat = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
    return fx_luma(c) * 0.30 + sat * 0.52 + length(c - mean_rgb) * 0.82 + fx_hash21(pos * 0.013) * 0.04;
}

fn specimen_row_scores(r: SpecimenRow, mean_rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        specimen_score(r.c0, r.p0, mean_rgb),
        specimen_score(r.c1, r.p1, mean_rgb),
        specimen_score(r.c2, r.p2, mean_rgb)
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

    let cols = clamp(floor(mix(4.0, 7.0, clamp(ctx.density / 120.0, 0.0, 1.0)) / clamp(ctx.scale, 0.55, 1.8) + 0.5), 3.0, 7.0);
    let cell_px = ctx.res.x / cols;
    let base_id = floor(px / cell_px);

    // 3x3 macro-cell saliency probe (exact 9 texture taps, zero local stack arrays).
    let r0 = specimen_row(base_id, -1.0, cell_px, inv_res);
    let r1 = specimen_row(base_id, 0.0, cell_px, inv_res);
    let r2 = specimen_row(base_id, 1.0, cell_px, inv_res);

    let mean_rgb = (r0.c0 + r0.c1 + r0.c2 + r1.c0 + r1.c1 + r1.c2 + r2.c0 + r2.c1 + r2.c2) * 0.11111111;
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, clamp(fx_luma(mean_rgb), 0.0, 1.0), 0.45));

    // Per-cell saliency scores for strict 3x3 non-maximum suppression.
    let s0 = specimen_row_scores(r0, mean_rgb);
    let s1 = specimen_row_scores(r1, mean_rgb);
    let s2 = specimen_row_scores(r2, mean_rgb);

    let max_n = max(max(max(s0.x, s0.y), max(s0.z, s1.x)), max(max(s1.z, s2.x), max(s2.y, s2.z)));
    let thr = mix(0.28, 0.12, ctx.param_b);
    let s4 = s1.y;
    let is_winner = (s4 >= max_n) && (s4 > thr);

    var pulse = 1.0;
    var dash_off = 0.0;
    var scan_trail = 0.0;
    var scan_line = 0.0;
    var coord_shift: u32 = 0u;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        pulse = 1.0 + 0.08 * sin(phase * 2.4 + (base_id.x * 0.7 + base_id.y * 1.1)) * ctx.motion;
        dash_off = -phase * 28.0 * pxs * ctx.motion;
        let delta_s = fract(fract(phase * 0.24 + 0.15) - ctx.uv.x + 1.0);
        scan_trail = (1.0 - fx_sstep(0.0, 0.24, delta_s)) * fx_sstep(0.0, 0.004, delta_s) * ctx.motion;
        scan_line = (1.0 - fx_sstep(0.0, 1.6 * pxs * inv_res.x, min(delta_s, 1.0 - delta_s))) * ctx.motion;
        coord_shift = u32(floor(fract(phase * 0.55) * 9.0));
    }

    let p4 = r1.p1;
    var hud_mask = 0.0;
    var keyline_mask = 0.0;
    if (is_winner) {
        let h_box = fx_hash22(base_id + vec2<f32>(37.1, 7.9));
        let box_scale = (0.31 + 0.08 * h_box.x) * (0.84 + 0.30 * ctx.param_a) * pulse;
        let half_ext = vec2<f32>(cell_px * box_scale, cell_px * box_scale * (0.76 + 0.22 * h_box.y));
        let corner_r = clamp(10.0 * pxs, 4.0, min(half_ext.x, half_ext.y) * 0.45);
        let stroke_w = clamp(1.65 * pxs, 1.2, 2.8 * pxs);

        let d_box = abs(specimen_round_box(px - p4, half_ext, corner_r));
        let box_line = 1.0 - fx_sstep(stroke_w - 0.6, stroke_w + 0.6, d_box);
        let box_key = (1.0 - fx_sstep(stroke_w + 0.4, stroke_w + 2.2 * pxs, d_box)) * (1.0 - box_line);
        let pip = 1.0 - fx_sstep(1.8 * pxs, 2.8 * pxs, length(px - p4));

        let bit_px = clamp(2.2 * pxs, 1.6, 3.4 * pxs);
        let label_origin = vec2<f32>(p4.x - half_ext.x, p4.y - half_ext.y - 5.0 * bit_px - 5.0 * pxs);
        let lbl = specimen_label_mask(px, label_origin, bit_px, u32(clamp(floor(p4.x), 0.0, 999.0)) + coord_shift, u32(clamp(floor(p4.y), 0.0, 999.0)));
        let lbl_bg = 1.0 - fx_sstep(-0.6, 0.6, specimen_round_box(px - (label_origin + vec2<f32>(22.0 * bit_px, 2.5 * bit_px)), vec2<f32>(23.5 * bit_px, 4.0 * bit_px), 2.5 * pxs));

        hud_mask = max(max(box_line, pip), lbl);
        keyline_mask = max(box_key, lbl_bg * (1.0 - lbl) * 0.78);
    }

    // Selective dotted connectors strictly between high-saliency tracked nodes (zero sky web clutter).
    let link_thr = max(thr * 1.45, 0.34);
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

    let total_hud = clamp(max(max(hud_mask, link_mask * 0.78), scan_line * 0.72), 0.0, 1.0);
    let lime_hud = mix(ctx.tint, vec3<f32>(0.46, 0.98, 0.34), 0.76);
    let hud_col = clamp(lime_hud * (1.0 + 0.35 * scan_trail), vec3<f32>(0.0), vec3<f32>(1.0));
    let glow_rgb = lime_hud * clamp(0.32 * hud_mask + 0.24 * scan_trail, 0.0, 0.55);

    var base = src_exp * mix(0.92, 0.99, ctx.param_c);
    base = mix(base, base * 0.18, keyline_mask * (0.45 + 0.42 * fx_sstep(0.42, 0.82, fx_luma(src_exp))));
    let blended = mix(base, hud_col, total_hud);
    let out_col = blended + (vec3<f32>(1.0) - blended) * glow_rgb * (1.0 - 0.75 * total_hud);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
