// MIT - Rastra v2.3.0 FX Mode 62: `specimen` (CV Tracking Boxes & Coordinate HUD Overlay)
// Sharp vibrant original photography overlaid with rounded luminous lime-green CV tracking
// bounding boxes (3x3 non-maximum suppression), monospace `x:NNN y:NNN` labels, and dotted links.

fn specimen_label_mask(p_px: vec2<f32>, origin_px: vec2<f32>, bit_px: f32, x_val: u32, y_val: u32) -> f32 {
    let rel = (p_px - origin_px) / max(bit_px, 0.5);
    if (rel.x < 0.0 || rel.y < 0.0 || rel.x >= 44.0 || rel.y >= 5.0) {
        return 0.0;
    }
    let slot = u32(floor(rel.x * 0.25));
    let lx = rel.x - f32(slot) * 4.0;
    if (lx >= 3.0 || slot == 5u) {
        return 0.0;
    }
    let xv = min(x_val, 999u);
    let yv = min(y_val, 999u);
    var code = 12u;
    if (slot == 0u) { code = 10u; }
    else if (slot == 2u) { code = (xv / 100u) % 10u; }
    else if (slot == 3u) { code = (xv / 10u) % 10u; }
    else if (slot == 4u) { code = xv % 10u; }
    else if (slot == 6u) { code = 11u; }
    else if (slot == 8u) { code = (yv / 100u) % 10u; }
    else if (slot == 9u) { code = (yv / 10u) % 10u; }
    else if (slot == 10u) { code = yv % 10u; }
    var g = array<u32, 13>(
        31599u, 9362u, 29671u, 29391u, 23497u,
        31183u, 31215u, 29257u, 31727u, 31695u,
        23213u, 23186u, 1040u
    );
    let bit_idx = (4u - min(u32(floor(rel.y)), 4u)) * 3u + (2u - min(u32(floor(lx)), 2u));
    return f32((g[code] >> bit_idx) & 1u);
}

fn specimen_round_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn specimen_dotted_link(px: vec2<f32>, a: vec2<f32>, b: vec2<f32>, pxs: f32, dash_off: f32) -> f32 {
    let ab = b - a;
    let len = length(ab);
    if (len < 4.0) {
        return 0.0;
    }
    let line = 1.0 - fx_sstep(0.75 * pxs, 1.45 * pxs, fx_seg_dist(px, a, b));
    return line * step(fract((dot(px - a, ab) / len + dash_off) / (7.5 * pxs)), 0.44);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    let px = ctx.uv * ctx.res;
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    let cols = clamp(floor(mix(4.0, 7.0, clamp(ctx.density / 120.0, 0.0, 1.0)) / clamp(ctx.scale, 0.55, 1.8) + 0.5), 3.0, 7.0);
    let cell_px = ctx.res.x / cols;
    let base_id = floor(px / cell_px);

    // 3x3 macro-cell saliency probe (exact 9 texture taps total).
    var centers: array<vec2<f32>, 9>;
    var colors: array<vec3<f32>, 9>;
    var mean_rgb = vec3<f32>(0.0);
    var idx: u32 = 0u;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let cid = base_id + vec2<f32>(f32(dx), f32(dy));
            let h = fx_hash22(cid + vec2<f32>(11.7, 29.3));
            let c_px = (cid + vec2<f32>(0.5, 0.54) + (h - vec2<f32>(0.5, 0.5)) * vec2<f32>(0.14, 0.10)) * cell_px;
            let c_rgb = fx_sample(clamp(c_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0)));
            centers[idx] = c_px;
            colors[idx] = c_rgb;
            mean_rgb = mean_rgb + c_rgb;
            idx = idx + 1u;
        }
    }
    mean_rgb = mean_rgb * 0.11111111;
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, clamp(fx_luma(mean_rgb), 0.0, 1.0), 0.45));

    // Per-cell saliency scores for strict 3x3 non-maximum suppression.
    var scores: array<f32, 9>;
    var max_n = 0.0;
    for (var i: u32 = 0u; i < 9u; i = i + 1u) {
        let c = colors[i];
        let sat = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
        let sc = fx_luma(c) * 0.30 + sat * 0.52 + length(c - mean_rgb) * 0.82 + fx_hash21(centers[i] * 0.013) * 0.04;
        scores[i] = sc;
        if (i != 4u) {
            max_n = max(max_n, sc);
        }
    }

    let thr = mix(0.28, 0.12, ctx.param_b);
    let s4 = scores[4];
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

    let c4 = centers[4];
    var hud_mask = 0.0;
    var keyline_mask = 0.0;
    if (is_winner) {
        let h_box = fx_hash22(base_id + vec2<f32>(37.1, 7.9));
        let box_scale = (0.31 + 0.08 * h_box.x) * (0.84 + 0.30 * ctx.param_a) * pulse;
        let half_ext = vec2<f32>(cell_px * box_scale, cell_px * box_scale * (0.76 + 0.22 * h_box.y));
        let corner_r = clamp(10.0 * pxs, 4.0, min(half_ext.x, half_ext.y) * 0.45);
        let stroke_w = clamp(1.65 * pxs, 1.2, 2.8 * pxs);

        let d_box = abs(specimen_round_box(px - c4, half_ext, corner_r));
        let box_line = 1.0 - fx_sstep(stroke_w - 0.6, stroke_w + 0.6, d_box);
        let box_key = (1.0 - fx_sstep(stroke_w + 0.4, stroke_w + 2.2 * pxs, d_box)) * (1.0 - box_line);
        let pip = 1.0 - fx_sstep(1.8 * pxs, 2.8 * pxs, length(px - c4));

        let bit_px = clamp(2.2 * pxs, 1.6, 3.4 * pxs);
        let label_origin = vec2<f32>(c4.x - half_ext.x, c4.y - half_ext.y - 5.0 * bit_px - 5.0 * pxs);
        let lbl = specimen_label_mask(px, label_origin, bit_px, u32(clamp(floor(c4.x), 0.0, 999.0)) + coord_shift, u32(clamp(floor(c4.y), 0.0, 999.0)));
        let lbl_bg = 1.0 - fx_sstep(-0.6, 0.6, specimen_round_box(px - (label_origin + vec2<f32>(22.0 * bit_px, 2.5 * bit_px)), vec2<f32>(23.5 * bit_px, 4.0 * bit_px), 2.5 * pxs));

        hud_mask = max(max(box_line, pip), lbl);
        keyline_mask = max(box_key, lbl_bg * (1.0 - lbl) * 0.78);
    }

    // Selective dotted connectors strictly between high-saliency tracked nodes (zero sky web clutter).
    let link_thr = max(thr * 1.45, 0.34);
    var link_mask = 0.0;
    var pa = array<u32, 12>(4u, 4u, 4u, 4u, 4u, 4u, 4u, 4u, 1u, 1u, 3u, 5u);
    var pb = array<u32, 12>(0u, 1u, 2u, 3u, 5u, 6u, 7u, 8u, 3u, 5u, 7u, 7u);
    for (var k: u32 = 0u; k < 12u; k = k + 1u) {
        let ia = pa[k];
        let ib = pb[k];
        if (scores[ia] > link_thr && scores[ib] > link_thr) {
            link_mask = max(link_mask, specimen_dotted_link(px, centers[ia], centers[ib], pxs, dash_off));
        }
    }

    let total_hud = clamp(max(max(hud_mask, link_mask * 0.78), scan_line * 0.72), 0.0, 1.0);
    let lime_hud = mix(ctx.tint, vec3<f32>(0.46, 0.98, 0.34), 0.76);
    let hud_col = clamp(lime_hud * (1.0 + 0.35 * scan_trail), vec3<f32>(0.0), vec3<f32>(1.0));
    let glow_rgb = lime_hud * clamp(0.32 * hud_mask + 0.24 * scan_trail, 0.0, 0.55);

    var base = src_exp * mix(0.92, 0.99, ctx.param_c);
    base = mix(base, base * 0.18, keyline_mask * (0.45 + 0.42 * fx_sstep(0.42, 0.82, fx_luma(src_exp))));
    let out_col = mix(base, hud_col, total_hud) + (vec3<f32>(1.0) - mix(base, hud_col, total_hud)) * glow_rgb * (1.0 - 0.75 * total_hud);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
