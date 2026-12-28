// MIT - Rastra v2.4.0 FX Mode 61: `schematic` (Swiss Technical Blueprint & Constellation Overlay)
// Razor-thin 0.9px AA constellation chords, gradient-driven blueprint edge callouts (leader +
// tick), crisp node reticles over intact sharp photography, vivid DARK activation (zero lifted
// blacks!), and full BRIGHT dynamic range. UI sliders: EDGE / GRID / BLUE.
// Tap budget: 1 prelude (`ctx.rgb`) + 9 constellation cell sites = 10 taps total.

struct SchematicNode {
    pos: vec2<f32>,
    sal: f32,
    luma: f32,
    col: vec3<f32>,
};

struct SchematicBest {
    dist: f32,
    sal: f32,
    pos: vec2<f32>,
    col: vec3<f32>,
};

fn schematic_site(cell_id: vec2<f32>, cell_px: f32, motion: f32, phase: f32) -> vec2<f32> {
    let h = fx_hash22(cell_id + vec2<f32>(17.3, 41.9));
    var off = (h - vec2<f32>(0.5, 0.5)) * 0.64;
    if (motion > 0.0001) {
        let ang = h.x * FX_TAU + phase * (1.45 + 1.05 * h.y);
        off = off + vec2<f32>(cos(ang), sin(ang)) * (0.15 * motion);
    }
    return (cell_id + vec2<f32>(0.5, 0.5) + off) * cell_px;
}

fn schematic_eval_node(
    cid: vec2<f32>,
    cell_px: f32,
    inv_res: vec2<f32>,
    sal_lo: f32,
    motion: f32,
    phase: f32
) -> SchematicNode {
    let s_px = schematic_site(cid, cell_px, motion, phase);
    let s_uv = clamp(s_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
    let c_site = fx_sample(s_uv);
    let l_site = fx_luma(c_site);
    let pk = max(c_site.r, max(c_site.g, c_site.b));
    let sat = pk - min(c_site.r, min(c_site.g, c_site.b));
    let energy = max(l_site, 0.85 * pk) + 0.35 * sat;
    let sal = fx_sstep(sal_lo, sal_lo + 0.22, energy);
    return SchematicNode(s_px, sal, l_site, c_site);
}

fn schematic_pick_near(best: SchematicBest, px: vec2<f32>, n: SchematicNode) -> SchematicBest {
    let d_nd = length(px - n.pos);
    var out = best;
    if (d_nd < best.dist) {
        out = SchematicBest(d_nd, n.sal, n.pos, n.col);
    }
    return out;
}

fn schematic_chord(
    px: vec2<f32>,
    a: vec2<f32>,
    b: vec2<f32>,
    sa: f32,
    sb: f32,
    max_dist: f32,
    half_w: f32,
    phase: f32,
    motion: f32
) -> vec2<f32> {
    var out = vec2<f32>(0.0, 0.0);
    let pair_act = min(sa, sb);
    let ab = b - a;
    let len = length(ab);
    if (pair_act >= 0.06 && len >= 1.0 && len <= max_dist) {
        let d = fx_seg_dist(px, a, b);
        let fade = (1.0 - fx_sstep(max_dist * 0.72, max_dist, len)) * pair_act;
        let line = (1.0 - fx_sstep(half_w - 0.46, half_w + 0.46, d)) * fade;
        var pulse = 0.0;
        if (motion > 0.0001) {
            let u = clamp(dot(px - a, ab) / max(len * len, 1.0), 0.0, 1.0);
            let w = 0.5 + 0.5 * sin(u * FX_TAU * 1.5 - phase * 4.2 + (a.x + b.y) * 0.03);
            let w2 = w * w;
            pulse = w2 * w2 * motion * fade;
        }
        let glow = (1.0 / (1.0 + 1.8 * d * d)) * fade * (0.28 + 0.80 * pulse);
        out = vec2<f32>(line * (1.0 + 0.55 * pulse), glow);
    }
    return out;
}

fn schematic_acc_chord(
    acc: vec2<f32>,
    px: vec2<f32>,
    a: SchematicNode,
    b: SchematicNode,
    max_dist: f32,
    half_w: f32,
    phase: f32,
    motion: f32
) -> vec2<f32> {
    let r = schematic_chord(px, a.pos, b.pos, a.sal, b.sal, max_dist, half_w, phase, motion);
    return vec2<f32>(max(acc.x, r.x), acc.y + r.y);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    // UI sliders: param_a = EDGE, param_b = GRID, param_c = BLUE.
    let cols = clamp(
        mix(14.0, 32.0, ctx.param_b) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        10.0,
        42.0
    );
    let cell_px = clamp(ctx.res.x / cols, 26.0 * pxs, 96.0 * pxs);
    let px = ctx.uv * ctx.res;
    let base_id = floor(px / cell_px);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    // 3x3 constellation cell sites (9 taps + 1 prelude ctx.rgb = 10 taps total).
    let sal_lo = mix(0.085, 0.022, ctx.param_a);
    let n0 = schematic_eval_node(base_id + vec2<f32>(-1.0, -1.0), cell_px, inv_res, sal_lo, m, phase);
    let n1 = schematic_eval_node(base_id + vec2<f32>(0.0, -1.0), cell_px, inv_res, sal_lo, m, phase);
    let n2 = schematic_eval_node(base_id + vec2<f32>(1.0, -1.0), cell_px, inv_res, sal_lo, m, phase);
    let n3 = schematic_eval_node(base_id + vec2<f32>(-1.0, 0.0), cell_px, inv_res, sal_lo, m, phase);
    let n4 = schematic_eval_node(base_id, cell_px, inv_res, sal_lo, m, phase);
    let n5 = schematic_eval_node(base_id + vec2<f32>(1.0, 0.0), cell_px, inv_res, sal_lo, m, phase);
    let n6 = schematic_eval_node(base_id + vec2<f32>(-1.0, 1.0), cell_px, inv_res, sal_lo, m, phase);
    let n7 = schematic_eval_node(base_id + vec2<f32>(0.0, 1.0), cell_px, inv_res, sal_lo, m, phase);
    let n8 = schematic_eval_node(base_id + vec2<f32>(1.0, 1.0), cell_px, inv_res, sal_lo, m, phase);

    var best = SchematicBest(1e6, 0.0, vec2<f32>(0.0, 0.0), vec3<f32>(0.96, 0.98, 1.0));
    best = schematic_pick_near(best, px, n0);
    best = schematic_pick_near(best, px, n1);
    best = schematic_pick_near(best, px, n2);
    best = schematic_pick_near(best, px, n3);
    best = schematic_pick_near(best, px, n4);
    best = schematic_pick_near(best, px, n5);
    best = schematic_pick_near(best, px, n6);
    best = schematic_pick_near(best, px, n7);
    best = schematic_pick_near(best, px, n8);

    // Local gradient from the 9 already-sampled nodes (0 extra taps) for blueprint edge callouts.
    let gx = ((n2.luma + n5.luma + n8.luma) - (n0.luma + n3.luma + n6.luma)) * 0.25;
    let gy = ((n6.luma + n7.luma + n8.luma) - (n0.luma + n1.luma + n2.luma)) * 0.25;
    let edge_mag = length(vec2<f32>(gx, gy));
    let n_edge = fx_norm_safe(vec2<f32>(gx, gy), vec2<f32>(0.70710678, -0.70710678));
    let t_edge = vec2<f32>(-n_edge.y, n_edge.x);

    // Seamless chord evaluation: 8 radial chords + 4 corner diagonals.
    let max_dist = cell_px * (1.36 + 0.28 * ctx.param_a);
    let half_w = clamp((0.68 + 0.44 * ctx.param_a) * pxs, 0.56 * pxs, 1.45 * pxs);
    var ch = vec2<f32>(0.0, 0.0);
    ch = schematic_acc_chord(ch, px, n4, n0, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n1, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n2, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n3, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n5, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n6, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n7, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n4, n8, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n1, n3, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n1, n5, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n3, n7, max_dist, half_w, phase, m);
    ch = schematic_acc_chord(ch, px, n5, n7, max_dist, half_w, phase, m);

    let min_node_d = best.dist;
    let win_sal = best.sal;
    let win_col = best.col;
    let chord_cov = ch.x;
    let chord_glow = ch.y;

    var node_pulse = 1.0;
    var sweep_glow = 0.0;
    if (has_m) {
        let nh = fx_hash21(base_id + vec2<f32>(7.1, 23.9)) * FX_TAU;
        node_pulse = 1.0 + 0.55 * (0.5 + 0.5 * sin(phase * 3.4 + nh)) * m;
        let scan_pos = fract(phase * 0.28 + 0.12);
        let d_scan = abs(fract(ctx.uv.x * 0.85 + ctx.uv.y * 0.15 - scan_pos + 0.5) - 0.5);
        sweep_glow = (1.0 - fx_sstep(0.0, 0.16, d_scan)) * m * (0.35 + 0.65 * win_sal);
    }

    let node_r = (2.1 + 0.95 * ctx.param_b) * pxs;
    let node_core = (1.0 - fx_sstep(node_r - 0.46, node_r + 0.46, min_node_d)) * win_sal;
    let node_ring = (1.0 - fx_sstep(-0.46, 0.46, abs(min_node_d - node_r * 2.15) - 0.48 * pxs)) * fx_sstep(0.42, 0.85, win_sal) * 0.66;
    let node_halo = exp(-(min_node_d * min_node_d) / max(32.0 * pxs * pxs, 1.0)) * win_sal * node_pulse;

    // Blueprint edge callout leader + perpendicular dimension tick on salient edge nodes.
    let callout_gate = fx_sstep(0.38, 0.78, win_sal) * fx_sstep(0.035, 0.12, edge_mag) * mix(0.25, 1.0, ctx.param_a);
    let c_a = best.pos + n_edge * (node_r * 2.35);
    let c_b = best.pos + n_edge * (node_r * 2.35 + cell_px * 0.20);
    let d_lead = fx_seg_dist(px, c_a, c_b);
    let d_tick = fx_seg_dist(px, c_b - t_edge * (3.2 * pxs), c_b + t_edge * (3.2 * pxs));
    let callout = (1.0 - fx_sstep(0.35 * pxs, 0.95 * pxs, min(d_lead, d_tick))) * callout_gate;

    // Subtle Swiss architectural grid lines + registration `+` ticks at cell corners (gives DARK crisp blueprint presence!).
    let corner_px = abs(fract(px / cell_px + 0.5) - 0.5) * cell_px;
    let tick_arm = 4.5 * pxs;
    let tick_h = (1.0 - fx_sstep(0.38 * pxs, 0.90 * pxs, corner_px.y)) * (1.0 - fx_sstep(tick_arm - 0.5, tick_arm + 0.5, corner_px.x));
    let tick_v = (1.0 - fx_sstep(0.38 * pxs, 0.90 * pxs, corner_px.x)) * (1.0 - fx_sstep(tick_arm - 0.5, tick_arm + 0.5, corner_px.y));
    let grid_line = max(1.0 - fx_sstep(0.30 * pxs, 0.85 * pxs, corner_px.x), 1.0 - fx_sstep(0.30 * pxs, 0.85 * pxs, corner_px.y));
    let grid_vis = fx_sstep(0.015, 0.085, max(ctx.luma, win_sal * 0.45) + edge_mag * 0.8);
    let grid_tick = max(max(tick_h, tick_v) * 0.52, grid_line * 0.18) * grid_vis * mix(0.45, 1.0, ctx.param_b);

    let hi_bg = fx_sstep(0.58, 0.84, ctx.luma);
    let mask = clamp(max(max(max(chord_cov * 0.96, node_core), max(node_ring, callout * 0.92)), grid_tick) * mix(1.0, 0.78, hi_bg), 0.0, 1.0);

    // BLUE controls crisp Prussian-blueprint ink hue & subtle architectural grade (zero dark sky lift!).
    let blue = ctx.param_c;
    let pearl = vec3<f32>(0.94, 0.97, 1.0);
    let cyan_blue = vec3<f32>(0.36, 0.82, 1.0);
    let blue_ink = mix(pearl, cyan_blue, 0.22 + 0.78 * blue);
    let pos_ink = clamp(mix(blue_ink, mix(blue_ink, win_col * 1.15 + vec3<f32>(0.22), 0.42), ctx.color_mix * 0.60), vec3<f32>(0.0), vec3<f32>(1.0));
    let dark_blueprint_ink = mix(ctx.rgb * 0.14, vec3<f32>(0.05, 0.16, 0.36), 0.45 + 0.45 * blue);
    let ink_col = mix(pos_ink, dark_blueprint_ink, hi_bg * 0.92);

    // Subtle optional blueprint grade on midtones only (pure black & pure white preserved intact).
    let mid_mask = fx_sstep(0.05, 0.22, ctx.luma) * (1.0 - fx_sstep(0.76, 0.94, ctx.luma));
    let bp_grade = vec3<f32>(ctx.luma * 0.38, ctx.luma * 0.66, clamp(ctx.luma * 1.08 + 0.06, 0.0, 1.0));
    let base_photo = mix(ctx.rgb, mix(ctx.rgb, bp_grade, 0.32 * blue * mid_mask), fx_sstep(0.20, 1.0, blue));

    let glow_rgb = pos_ink * clamp(node_halo * 0.56 + chord_glow * 0.26 + sweep_glow * 0.22 + callout * 0.14, 0.0, 0.58) * (1.0 - hi_bg * 0.90);
    let bg_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(base_photo, mask, ink_col, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
