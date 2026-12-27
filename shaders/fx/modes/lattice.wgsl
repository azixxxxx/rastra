// MIT - Rastra v2.3.0 FX Mode 58: `lattice` (Selective Luminous Diagonal Wireframe Lattice)
// Razor-thin +-45 deg architectural wireframe lattice selectively gated onto bright/salient
// subject regions via fx_adaptive_exposure + fx_local_bloom + fx_overlay_composite.
// Dark quiet backgrounds stay clean and intact; bright skies get crisp etched dark hairlines.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let d_uv = vec2<f32>(1.5 * ctx.px_scale) * inv_res;

    // 4 diagonal taps around reused ctx.rgb for local mean & edge (+ 5 taps in fx_local_bloom = 9 taps).
    let l0 = ctx.luma;
    let l_tl = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(-d_uv.x, -d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_tr = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(d_uv.x, -d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_bl = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(-d_uv.x, d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));
    let l_br = fx_luma(fx_sample(clamp(ctx.uv + vec2<f32>(d_uv.x, d_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))));

    let mean_luma = clamp(l0 * 0.36 + (l_tl + l_tr + l_bl + l_br) * 0.16, 0.0, 1.0);
    let edge = clamp(length(vec2<f32>((l_tr + l_br) - (l_tl + l_bl), (l_bl + l_br) - (l_tl + l_tr))) * 0.70710678, 0.0, 1.0);

    let exposed = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let exp_l = fx_luma(exposed);
    let max_c = max(exposed.r, max(exposed.g, exposed.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);

    // Selective activation mask: dark quiet sky stays clean (vis -> 0).
    let drive = clamp(max(exp_l, 0.68 * max_c) + 0.22 * e_gate, 0.0, 1.0);
    let vis = fx_sstep(0.16, 0.52, drive);

    // Orthogonal +-45 deg wireframe lattice coordinates in output pixels.
    let pitch = clamp(ctx.res.x * ctx.scale / max(ctx.density * 0.72, 14.0), 14.0 * ctx.px_scale, 54.0 * ctx.px_scale);
    let px = ctx.uv * ctx.res;
    let inv_sqrt2 = 0.70710678;

    var u_shift = 0.0;
    var v_shift = 0.0;
    var sweep_energy = 0.0;
    var breath_px = 0.0;
    var phase = 0.0;
    if (ctx.motion > 0.0001) {
        phase = fx_motion_phase(ctx.motion, ctx.speed);
        u_shift = phase * 0.42 * ctx.motion;
        v_shift = -phase * 0.28 * ctx.motion;
        let sw = 0.5 + 0.5 * sin((ctx.uv.x * 5.2 + ctx.uv.y * 3.8) - phase * 2.8);
        let sw2 = sw * sw;
        sweep_energy = sw2 * ctx.motion;
        breath_px = sin(phase * 2.1 + ctx.uv.x * 6.0) * 0.35 * ctx.px_scale * ctx.motion;
    }

    let u = (px.x + px.y) * inv_sqrt2 / pitch + u_shift;
    let v = (px.x - px.y) * inv_sqrt2 / pitch + v_shift;

    let iu = floor(u + 0.5);
    let iv = floor(v + 0.5);
    let du_px = abs(u - iu) * pitch;
    let dv_px = abs(v - iv) * pitch;

    var pulse_a = 0.0;
    var pulse_b = 0.0;
    if (ctx.motion > 0.0001) {
        let seed_a = fx_hash21(vec2<f32>(iu + 11.3, 3.7));
        let seed_b = fx_hash21(vec2<f32>(iv + 23.1, 7.9));
        let wa = 0.5 + 0.5 * sin(v * 0.75 - phase * 2.8 + seed_a * FX_TAU);
        let wb = 0.5 + 0.5 * sin(u * 0.75 + phase * 2.4 + seed_b * FX_TAU);
        pulse_a = wa * wa * ctx.motion;
        pulse_b = wb * wb * ctx.motion;
    }

    // Razor-thin architectural wireframe lines + glowing diamond intersection nodes.
    let half_w_px = clamp((0.84 + 0.72 * ctx.param_a) * ctx.px_scale + breath_px, 0.55, 2.8 * ctx.px_scale);
    let wire_a = 1.0 - fx_sstep(half_w_px - 0.6, half_w_px + 0.6, du_px);
    let wire_b = 1.0 - fx_sstep(half_w_px - 0.6, half_w_px + 0.6, dv_px);
    let wire_mask = max(wire_a, wire_b);

    let d_node = length(vec2<f32>(du_px, dv_px));
    let node_sigma2 = max(6.0 * ctx.px_scale * ctx.px_scale, 1.0);
    let node_pip = 1.0 - fx_sstep(1.3 * ctx.px_scale, 2.5 * ctx.px_scale, d_node);
    let node_halo = exp(-(d_node * d_node) / node_sigma2);
    let total_mask = clamp(max(wire_mask, node_pip) * vis, 0.0, 1.0);

    // Local highlight bloom (4 outer taps + reused ctx.rgb center at chroma=0) gated by selective visibility.
    let bloom_thr = clamp(0.38 + 0.42 * mean_luma, 0.34, 0.84);
    var bloom_center = ctx.rgb;
    if (ctx.chroma > 0.0001) {
        bloom_center = fx_sample(ctx.uv);
    }
    let local_bloom = fx_local_bloom_c(ctx.uv, bloom_center, 3.2, bloom_thr);

    // Dual-polarity ink: luminous ice-cyan/source wireframe on dark, etched dark hairlines on bright clouds.
    let strand_pulse = wire_a * pulse_a + wire_b * pulse_b;
    let ice_cyan = vec3<f32>(0.62, 0.94, 1.0);
    let wire_base = mix(
        mix(ctx.tint, ice_cyan, 0.55),
        mix(exposed * 1.15, ice_cyan, 0.35),
        ctx.color_mix
    );
    let pos_ink = clamp(wire_base * (1.05 + 0.35 * ctx.param_b) + vec3<f32>(0.92, 0.97, 1.0) * (strand_pulse * 0.72 + node_pip * 0.38), vec3<f32>(0.0), vec3<f32>(1.0));

    let hi_bg = fx_sstep(0.56, 0.84, exp_l) * (1.0 - e_gate * 0.35);
    let wire_ink = mix(pos_ink, exposed * 0.14, hi_bg * 0.90);

    let d_wire = min(du_px, dv_px);
    let wire_halo = pos_ink * (0.30 / (1.0 + 1.5 * d_wire * d_wire) + node_halo * 0.42) * (0.60 + 0.70 * ctx.param_b);
    let glow_rgb = (wire_halo + local_bloom * (0.35 + 0.45 * ctx.param_b) + ice_cyan * (strand_pulse * 0.48 + sweep_energy * 0.24)) * vis * (1.0 - hi_bg * 0.85);

    let bg_keep = mix(0.86, 0.96, ctx.param_c);
    let composed = fx_overlay_composite(exposed, total_mask, wire_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(composed);
}
