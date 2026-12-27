// MIT - Rastra v2.3.0 FX Mode 61: `schematic` (Luminous Constellation Node-and-Chord Overlay)
// Glowing vertex pips and razor-thin hairline chords floating directly over the sharp original
// photograph via fx_adaptive_exposure + fx_overlay_composite (zero opaque blue cyanotype wash).

fn schematic_site(cell_id: vec2<f32>, cell_px: f32, motion: f32, phase: f32) -> vec2<f32> {
    let h = fx_hash22(cell_id + vec2<f32>(17.3, 41.9));
    var off = (h - vec2<f32>(0.5, 0.5)) * 0.66;
    if (motion > 0.0001) {
        let ang = h.x * FX_TAU + phase * (1.5 + 1.1 * h.y);
        off = off + vec2<f32>(cos(ang), sin(ang)) * (0.16 * motion);
    }
    return (cell_id + vec2<f32>(0.5, 0.5) + off) * cell_px;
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
    let pair_act = min(sa, sb);
    if (pair_act < 0.08) {
        return vec2<f32>(0.0, 0.0);
    }
    let ab = b - a;
    let len = length(ab);
    if (len < 1.0 || len > max_dist) {
        return vec2<f32>(0.0, 0.0);
    }
    let d = fx_seg_dist(px, a, b);
    let fade = (1.0 - fx_sstep(max_dist * 0.72, max_dist, len)) * pair_act;
    let line = (1.0 - fx_sstep(half_w - 0.55, half_w + 0.55, d)) * fade;
    var pulse = 0.0;
    if (motion > 0.0001) {
        let u = clamp(dot(px - a, ab) / max(len * len, 1.0), 0.0, 1.0);
        let w = 0.5 + 0.5 * sin(u * FX_TAU * 1.5 - phase * 4.2 + (a.x + b.y) * 0.03);
        let w2 = w * w;
        pulse = w2 * w2 * motion * fade;
    }
    let glow = (1.0 / (1.0 + 1.6 * d * d)) * fade * (0.30 + 0.85 * pulse);
    return vec2<f32>(line * (1.0 + 0.60 * pulse), glow);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.42, 10.0),
        34.0 * ctx.px_scale,
        104.0 * ctx.px_scale
    );
    let px = ctx.uv * ctx.res;
    let base_id = floor(px / cell_px);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Evaluate 3x3 constellation cell sites (exact 9 texture taps total).
    var sites: array<vec2<f32>, 9>;
    var sals: array<f32, 9>;
    var sum_luma = 0.0;
    var min_node_d = 1e6;
    var win_sal = 0.0;
    var win_col = vec3<f32>(0.96, 0.98, 1.0);
    var idx: u32 = 0u;

    let sal_lo = mix(0.24, 0.08, ctx.param_b);
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let cid = base_id + vec2<f32>(f32(dx), f32(dy));
            let s_px = schematic_site(cid, cell_px, ctx.motion, phase);
            let s_uv = clamp(s_px * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
            let c_site = fx_sample(s_uv);
            let l_site = fx_luma(c_site);
            sum_luma = sum_luma + l_site;

            let pk = max(c_site.r, max(c_site.g, c_site.b));
            let sal = fx_sstep(sal_lo, sal_lo + 0.34, max(l_site, 0.72 * pk));
            sites[idx] = s_px;
            sals[idx] = sal;

            let d_nd = length(px - s_px);
            if (d_nd < min_node_d) {
                min_node_d = d_nd;
                win_sal = sal;
                win_col = c_site;
            }
            idx = idx + 1u;
        }
    }

    let mean_luma = clamp(sum_luma * 0.11111111, 0.0, 1.0);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    // Seamless chord evaluation via compact loops: 8 radial chords + 4 corner diagonals.
    let max_dist = cell_px * (1.30 + 0.24 * ctx.param_a);
    let half_w = clamp((0.68 + 0.40 * ctx.param_a) * ctx.px_scale, 0.55, 1.85 * ctx.px_scale);
    var chord_cov = 0.0;
    var chord_glow = 0.0;

    for (var i: u32 = 0u; i < 9u; i = i + 1u) {
        if (i != 4u) {
            let r = schematic_chord(px, sites[4], sites[i], sals[4], sals[i], max_dist, half_w, phase, ctx.motion);
            chord_cov = max(chord_cov, r.x);
            chord_glow = chord_glow + r.y;
        }
    }
    var pair_a = array<u32, 4>(1u, 1u, 3u, 5u);
    var pair_b = array<u32, 4>(3u, 5u, 7u, 7u);
    for (var k: u32 = 0u; k < 4u; k = k + 1u) {
        let ia = pair_a[k];
        let ib = pair_b[k];
        let r = schematic_chord(px, sites[ia], sites[ib], sals[ia], sals[ib], max_dist, half_w, phase, ctx.motion);
        chord_cov = max(chord_cov, r.x);
        chord_glow = chord_glow + r.y;
    }

    // Crisp luminous vertex node pips + travelling constellation energy wave when animated.
    var node_pulse = 1.0;
    var sweep_glow = 0.0;
    if (ctx.motion > 0.0001) {
        let nh = fx_hash21(base_id + vec2<f32>(7.1, 23.9)) * FX_TAU;
        node_pulse = 1.0 + 0.55 * (0.5 + 0.5 * sin(phase * 3.4 + nh)) * ctx.motion;
        let scan_pos = fract(phase * 0.28 + 0.12);
        let d_scan = abs(fract(ctx.uv.x * 0.85 + ctx.uv.y * 0.15 - scan_pos + 0.5) - 0.5);
        sweep_glow = (1.0 - fx_sstep(0.0, 0.16, d_scan)) * ctx.motion * (0.35 + 0.65 * win_sal);
    }
    let node_r = (2.3 + 1.4 * ctx.param_b) * ctx.px_scale;
    let node_core = (1.0 - fx_sstep(node_r - 0.6, node_r + 0.6, min_node_d)) * win_sal;
    let node_ring = (1.0 - fx_sstep(-0.6, 0.6, abs(min_node_d - node_r * 2.1) - 0.55 * ctx.px_scale)) * fx_sstep(0.50, 0.90, win_sal) * 0.58;
    let node_halo = exp(-(min_node_d * min_node_d) / max(36.0 * ctx.px_scale * ctx.px_scale, 1.0)) * win_sal * node_pulse;

    let mask = clamp(max(max(chord_cov * 0.88, node_core), node_ring), 0.0, 1.0);

    // Pearl-white luminous constellation tinted gently by local source hue; dark keyline ink on bright clouds.
    let pearl = vec3<f32>(0.96, 0.98, 1.0);
    let pos_ink = clamp(mix(pearl, mix(pearl, win_col * 1.15 + vec3<f32>(0.25), 0.45), ctx.color_mix * 0.65), vec3<f32>(0.0), vec3<f32>(1.0));
    let hi_bg = fx_sstep(0.56, 0.84, fx_luma(src_exp));
    let ink_col = mix(pos_ink, src_exp * 0.14, hi_bg * 0.90);

    let glow_rgb = pos_ink * clamp(node_halo * 0.62 + chord_glow * 0.28 + sweep_glow * 0.22, 0.0, 0.65) * (1.0 - hi_bg * 0.85);
    let bg_keep = mix(0.86, 0.97, ctx.param_c);
    let composed = fx_overlay_composite(src_exp, mask, ink_col, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
