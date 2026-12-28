// MIT - Rastra v2.4.0 FX Mode 58: `lattice` (Razor-Sharp Interlaced Architectural Wireframe Lattice)
// Crisp +-45 deg woven diagonal mesh with over/under depth parallax, glowing diamond nodes,
// vivid dark-skyline activation (zero lifted black sky!), and full bright-sky dynamic range.
// UI sliders: WEAVE / WIDTH / DEPTH.
// Tap budget: 1 prelude (`ctx.rgb`) + 4 diagonal edge probes + 4 local bloom = 9 taps total.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let d_uv = vec2<f32>(1.5 * pxs) * inv_res;

    // 4 diagonal taps around reused ctx.rgb (+4 in fx_local_bloom_c = 9 taps total).
    let l0 = ctx.luma;
    let c_tl = fx_sample(clamp(ctx.uv + vec2<f32>(-d_uv.x, -d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_tr = fx_sample(clamp(ctx.uv + vec2<f32>(d_uv.x, -d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_bl = fx_sample(clamp(ctx.uv + vec2<f32>(-d_uv.x, d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c_br = fx_sample(clamp(ctx.uv + vec2<f32>(d_uv.x, d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l_tl = fx_luma(c_tl);
    let l_tr = fx_luma(c_tr);
    let l_bl = fx_luma(c_bl);
    let l_br = fx_luma(c_br);

    let mean_luma = clamp(l0 * 0.36 + (l_tl + l_tr + l_bl + l_br) * 0.16, 0.0, 1.0);
    let peak_luma = max(l0, max(max(l_tl, l_tr), max(l_bl, l_br)));
    let edge = clamp(length(vec2<f32>((l_tr + l_br) - (l_tl + l_bl), (l_bl + l_br) - (l_tl + l_tr))) * 0.70710678, 0.0, 1.0);

    let max_c = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let e_gate = fx_sstep(0.020, 0.14, edge);
    // Catch dark-scene neon skylines & reflections cleanly while keeping empty midnight sky velvety dark.
    let drive = clamp(max(max(l0, peak_luma * 0.85), 0.72 * max_c) + 0.34 * e_gate, 0.0, 1.0);
    let void_gate = fx_sstep(0.020, 0.068, max(peak_luma, 0.80 * max_c) + 0.25 * e_gate);
    let vis = fx_sstep(0.045, 0.28, drive) * void_gate;

    // UI sliders: param_a = WEAVE, param_b = WIDTH, param_c = DEPTH.
    let weave_n = clamp(
        mix(28.0, 76.0, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        18.0,
        104.0
    );
    let pitch = clamp(ctx.res.x / weave_n, 11.0 * pxs, 46.0 * pxs);
    let ang = 0.78539816 + (ctx.param_a - 0.5) * 0.24;
    let ca = cos(ang);
    let sa = sin(ang);
    let px = ctx.uv * ctx.res;

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    var u_shift = 0.0;
    var v_shift = 0.0;
    var sweep_energy = 0.0;
    var breath_px = 0.0;
    if (has_m) {
        u_shift = phase * 0.44 * m;
        v_shift = -phase * 0.30 * m;
        let sw = 0.5 + 0.5 * sin((ctx.uv.x * 5.2 + ctx.uv.y * 3.8) - phase * 2.8);
        sweep_energy = sw * sw * m;
        breath_px = sin(phase * 2.1 + ctx.uv.x * 6.0) * 0.28 * pxs * m;
    }

    let u = (px.x * ca + px.y * sa) / pitch + u_shift;
    let v = (-px.x * sa + px.y * ca) / pitch + v_shift;

    let iu = floor(u + 0.5);
    let iv = floor(v + 0.5);
    let du_px = abs(u - iu) * pitch;
    let dv_px = abs(v - iv) * pitch;

    var pulse_a = 0.0;
    var pulse_b = 0.0;
    if (has_m) {
        let seed_a = fx_hash21(vec2<f32>(iu + 11.3, 3.7));
        let seed_b = fx_hash21(vec2<f32>(iv + 23.1, 7.9));
        let wa = 0.5 + 0.5 * sin(v * 0.75 - phase * 2.8 + seed_a * FX_TAU);
        let wb = 0.5 + 0.5 * sin(u * 0.75 + phase * 2.4 + seed_b * FX_TAU);
        pulse_a = wa * wa * m;
        pulse_b = wb * wb * m;
    }

    // Razor-thin 1.0px AA wireframe lines + over/under weave occlusion + crisp diamond nodes.
    let half_w_px = clamp((0.52 + 0.96 * ctx.param_b) * pxs + breath_px, 0.48 * pxs, 2.2 * pxs);
    let wire_a = 1.0 - fx_sstep(half_w_px - 0.48, half_w_px + 0.48, du_px);
    let wire_b = 1.0 - fx_sstep(half_w_px - 0.48, half_w_px + 0.48, dv_px);
    let a_over = fract((iu + iv) * 0.5) < 0.25;
    let under_shade = 1.0 - 0.28 * ctx.param_c * select(wire_a * (1.0 - wire_b), wire_b * (1.0 - wire_a), a_over);
    let wire_mask = max(wire_a, wire_b);

    // Subtle parallax shadow mesh layer controlled by DEPTH (zero extra texture taps).
    let depth = ctx.param_c;
    let shadow_off = vec2<f32>(1.4 + 2.4 * depth, 1.4 + 2.4 * depth) * pxs;
    let p_back = px - shadow_off;
    let ub = (p_back.x * ca + p_back.y * sa) / pitch + u_shift;
    let vb = (-p_back.x * sa + p_back.y * ca) / pitch + v_shift;
    let dub_px = abs(ub - floor(ub + 0.5)) * pitch;
    let dvb_px = abs(vb - floor(vb + 0.5)) * pitch;
    let back_hw = half_w_px * 0.72;
    let back_wire = max(
        1.0 - fx_sstep(back_hw - 0.48, back_hw + 0.48, dub_px),
        1.0 - fx_sstep(back_hw - 0.48, back_hw + 0.48, dvb_px)
    ) * (1.0 - wire_mask) * depth * 0.36;

    let d_node = length(vec2<f32>(du_px, dv_px));
    let node_r = (1.25 + 1.05 * ctx.param_b) * pxs;
    let node_pip = 1.0 - fx_sstep(node_r - 0.48, node_r + 0.48, d_node);
    let node_sigma2 = max((5.0 + 6.0 * depth) * pxs * pxs, 1.0);
    let node_halo = exp(-(d_node * d_node) / node_sigma2);

    let hi_bg = fx_sstep(0.58, 0.84, l0) * (1.0 - e_gate * 0.35);
    let total_mask = clamp(max(max(wire_mask, node_pip), back_wire) * vis * mix(1.0, 0.62, hi_bg), 0.0, 1.0);

    // Local highlight bloom (+4 taps, reusing ctx.rgb center -> 9 taps total).
    let bloom_thr = clamp(0.34 + 0.44 * mean_luma, 0.30, 0.84);
    let local_bloom = fx_local_bloom_c(ctx.uv, ctx.rgb, 2.4 + 1.8 * depth, bloom_thr);

    // Dual-polarity ink: luminous ice-cyan architectural wireframe on dark/midtones, crisp charcoal-teal on bright skies.
    let strand_pulse = wire_a * pulse_a + wire_b * pulse_b;
    let ice_cyan = vec3<f32>(0.54, 0.95, 1.0);
    let wire_base = mix(
        mix(ctx.tint, ice_cyan, 0.58),
        mix(ctx.rgb * 1.15 + vec3<f32>(0.10), ice_cyan, 0.44),
        ctx.color_mix
    );
    let pos_ink = clamp(
        wire_base * (1.08 + 0.28 * depth) * under_shade + vec3<f32>(0.92, 0.98, 1.0) * (strand_pulse * 0.65 + node_pip * 0.42),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
    let dark_wire = clamp(mix(ctx.rgb * 0.16, vec3<f32>(0.06, 0.18, 0.26), 0.58), vec3<f32>(0.03), vec3<f32>(0.28));
    let wire_ink = mix(pos_ink, dark_wire, hi_bg * 0.92);

    let d_wire = min(du_px, dv_px);
    let wire_halo = pos_ink * (0.28 / (1.0 + 1.8 * d_wire * d_wire) + node_halo * 0.44) * (0.45 + 0.75 * depth);
    let glow_rgb = (wire_halo + local_bloom * (0.28 + 0.42 * depth) + ice_cyan * (strand_pulse * 0.45 + sweep_energy * 0.22))
        * vis
        * (1.0 - hi_bg * 0.92);

    // Preserve 100% sharp base contrast on BOTH dark and bright scenes (zero sky dimming!).
    let base_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(ctx.rgb, total_mask, wire_ink, glow_rgb, base_keep);
    return fx_soft_shoulder(composed);
}
