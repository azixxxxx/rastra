// MIT - Rastra v2.4.0 FX Mode 70: `edge_glow` (Crisp Neon Filament Contours & Smooth 360-deg Aura)
// Anti-Blur ("Anti-Mylo"): 4 axial 1px edge taps + 4 IGN-rotated tight disk aura taps = 8 mode taps
// (<= 11 total even at chroma=1!), zero XXXX 4-corner ghosting, zero px_scale^2 bug,
// honest full-range sliders (`param_a = EDGE`, `param_b = AURA`, `param_c = BASE`).

fn eg_soft_clip(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - 0.94, 0.0);
    let rolled = 0.94 + (0.06 * over) / (over + 0.06);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.94);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn eg_pick_bright(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let sa = fx_luma(a) * 0.60 + (max(a.r, max(a.g, a.b)) - min(a.r, min(a.g, a.b))) * 0.80;
    let sb = fx_luma(b) * 0.60 + (max(b.r, max(b.g, b.b)) - min(b.r, min(b.g, b.b))) * 0.80;
    return select(a, b, sb > sa);
}

fn eg_neon_color(
    src_rgb: vec3<f32>,
    normal: vec2<f32>,
    uv: vec2<f32>,
    color_mix: f32,
    tint: vec3<f32>,
    edge_energy: f32
) -> vec3<f32> {
    let lab = fx_srgb_to_oklab(src_rgb);
    let ab = lab.yz;
    let ch = length(ab);
    let ab_dir = fx_norm_safe(ab, vec2<f32>(0.0, 1.0));

    let target_l = clamp(0.64 + 0.26 * edge_energy + lab.x * 0.10, 0.62, 0.94);
    let target_c = clamp(0.19 + ch * 0.92, 0.19, 0.31);
    let vivid = fx_oklab_to_srgb(vec3<f32>(target_l, ab_dir.x * target_c, ab_dir.y * target_c));

    let electric_cyan = vec3<f32>(0.06, 0.95, 1.00);
    let electric_violet = vec3<f32>(0.80, 0.26, 1.00);
    let fb_t = clamp(
        0.5 + 0.30 * dot(normal, vec2<f32>(0.70710678, 0.70710678))
            + 0.22 * sin((uv.x * 2.4 + uv.y * 1.6) * FX_PI),
        0.0,
        1.0
    );
    let fallback = fx_mix_oklab(electric_cyan, electric_violet, fb_t);
    let chroma_w = fx_sstep(0.024, 0.095, ch);
    let local_neon = fx_mix_oklab(fallback, vivid, chroma_w);

    let tint_neon = clamp(tint * 1.15 + vec3<f32>(0.03, 0.06, 0.10), vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(tint_neon, local_neon, clamp(color_mix, 0.0, 1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let px_step = max(1.0, ctx.px_scale);
    let px = inv_res * px_step;
    let edge_param = clamp(ctx.param_a, 0.0, 1.0);
    let aura_param = clamp(ctx.param_b, 0.0, 1.0);
    let base_param = clamp(ctx.param_c, 0.0, 1.0);

    // 1. 4 axial 1px taps (reuses ctx.rgb -> 4 taps) for razor-thin 1px edge filament.
    let c_l = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(px.x, 0.0)));
    let c_r = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(px.x, 0.0)));
    let c_u = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, px.y)));
    let c_d = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, px.y)));

    let l_c = ctx.luma;
    let l_l = fx_luma(c_l);
    let l_r = fx_luma(c_r);
    let l_u = fx_luma(c_u);
    let l_d = fx_luma(c_d);

    let gx = (l_r - l_l) * 0.5;
    let gy = (l_d - l_u) * 0.5;
    let lum_edge = sqrt(gx * gx + gy * gy);
    let col_gx = length(c_r - c_l) * 0.5;
    let col_gy = length(c_d - c_u) * 0.5;
    let col_edge = sqrt(col_gx * col_gx + col_gy * col_gy) * 0.72;
    let fine_edge = max(lum_edge * 1.15, col_edge);
    let normal = fx_norm_safe(vec2<f32>(gx, gy), vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);

    // 2. 4 IGN-rotated & radially-jittered tight disk aura taps (1.4..3.8px, single px_scale -> 8 mode taps!).
    // Smooth circular disk eliminates XXXX 4-corner star/window/checkerboard ghosting!
    let j_ang = fx_ign(ctx.uv * ctx.res) * 1.5707963;
    let j_rad = fx_ign(ctx.uv * ctx.res + vec2<f32>(19.0, 37.0));
    let aura_r = (1.4 + 2.4 * aura_param) * clamp(ctx.scale, 0.6, 1.5) * (0.55 + 0.65 * j_rad);
    let ca = cos(j_ang);
    let sa = sin(j_ang);
    let v0 = vec2<f32>(ca, sa) * px * aura_r;
    let v1 = vec2<f32>(-sa, ca) * px * aura_r;

    let h0 = fx_sample(fx_mirror_uv(ctx.uv + v0));
    let h1 = fx_sample(fx_mirror_uv(ctx.uv - v0));
    let h2 = fx_sample(fx_mirror_uv(ctx.uv + v1));
    let h3 = fx_sample(fx_mirror_uv(ctx.uv - v1));

    let lh0 = fx_luma(h0);
    let lh1 = fx_luma(h1);
    let lh2 = fx_luma(h2);
    let lh3 = fx_luma(h3);
    let h_min = min(min(lh0, lh1), min(lh2, lh3));
    let h_max = max(max(lh0, lh1), max(lh2, lh3));
    let h_mean = (lh0 + lh1 + lh2 + lh3) * 0.25;
    let h_span = h_max - h_min;

    // 2D checkerboard/grid damper: suppresses 1-2px checkerboard & fine 2D pattern mush.
    let osc_x = abs(l_l + l_r - 2.0 * l_c);
    let osc_y = abs(l_u + l_d - 2.0 * l_c);
    let hf_2d = min(osc_x, osc_y);
    let macro_struct = fx_sstep(0.08, 0.30, max(h_span, max(abs(h_max - l_c), abs(l_c - h_min))));
    let confetti_damp = (1.0 - 0.88 * fx_sstep(0.06, 0.22, hf_2d)) * (0.25 + 0.75 * macro_struct);

    let edge_clean = fine_edge * confetti_damp;

    // Razor-thin 1px core mask (param_a = EDGE).
    let thr = mix(0.20, 0.055, edge_param);
    let core_mask = fx_sstep(thr, thr + 0.15, edge_clean);
    let razor_core = fx_sstep(thr + 0.07, thr + 0.24, edge_clean);

    // Continuous inner (1px axial) + outer (IGN-disk) aura with 2-tap coherence gate:
    // silky 360-deg neon glow around moon/lasers/shapes/text, ZERO isolated 1px XXXX cloning!
    let in_exc = (max(l_l - l_c, 0.0) + max(l_r - l_c, 0.0) + max(l_u - l_c, 0.0) + max(l_d - l_c, 0.0)) * 0.25;
    let out_e0 = max(lh0 - l_c, 0.0);
    let out_e1 = max(lh1 - l_c, 0.0);
    let out_e2 = max(lh2 - l_c, 0.0);
    let out_e3 = max(lh3 - l_c, 0.0);
    let out_exc = (out_e0 + out_e1 + out_e2 + out_e3) * 0.25;
    let out_hits = fx_sstep(0.06, 0.22, out_e0) + fx_sstep(0.06, 0.22, out_e1)
                 + fx_sstep(0.06, 0.22, out_e2) + fx_sstep(0.06, 0.22, out_e3);
    let outer_coh = fx_sstep(0.85, 1.95, out_hits);
    let halo_energy = (in_exc * 1.15 + out_exc * 1.10 * outer_coh) * confetti_damp;
    let aura_lin = fx_sstep(0.07, 0.36, halo_energy);
    let aura_mask = aura_lin * aura_lin * (1.0 - 0.55 * core_mask);

    // Bit-exact static when ctx.motion == 0.0; crisp electric contour current when > 0.0.
    let is_anim = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, is_anim);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_uv = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let t_coord = dot(p_uv, tangent);
    let surge = select(0.5, 0.5 + 0.5 * sin(t_coord * 11.0 - phase * 4.2 + p_uv.x * 3.0), is_anim);
    let pulse_gain = mix(1.0, 0.45 + 1.15 * surge, m);
    let aura_breath = mix(1.0, 0.45 + 1.10 * (0.5 + 0.5 * sin(phase * 2.2 + p_uv.y * 3.6)), m);

    // Pick brightest vivid source on edge/aura for authentic neon colors.
    var core_src = eg_pick_bright(ctx.rgb, eg_pick_bright(c_l, c_r));
    core_src = eg_pick_bright(core_src, eg_pick_bright(c_u, c_d));
    let aura_src = eg_pick_bright(eg_pick_bright(h0, h1), eg_pick_bright(h2, h3));

    let mean_l = (l_c * 2.0 + l_l + l_r + l_u + l_d + h_mean * 2.0) * 0.125;
    let hi_key = fx_sstep(0.52, 0.86, mean_l);

    let neon_core = eg_neon_color(core_src, normal, ctx.uv, ctx.color_mix, ctx.tint, clamp(edge_clean * 2.4, 0.0, 1.0));
    let neon_aura = eg_neon_color(aura_src, normal, ctx.uv, ctx.color_mix, ctx.tint, clamp(halo_energy * 2.2, 0.0, 1.0));

    let hot_filament = mix(neon_core, vec3<f32>(0.97, 0.99, 1.00), clamp(razor_core * 0.40, 0.0, 0.65));
    let bright_filament = fx_mix_oklab(neon_core * 0.68, vec3<f32>(0.06, 0.24, 0.62), 0.28);

    // Honest full-range BASE slider (param_c: 0.0 -> 4% pitch darkroom, 0.5 -> crisp 76%/88%, 1.0 -> 100%).
    let base_curve = 0.04 + 0.96 * fx_pow_safe(base_param, 0.42);
    let base_hi = 0.04 + 0.96 * fx_pow_safe(base_param, 0.22);
    let base_scale = mix(base_curve, base_hi, hi_key);
    let base = clamp(ctx.rgb * base_scale, vec3<f32>(0.0), vec3<f32>(1.0));

    // Honest zero floor on EDGE (param_a = 0 -> 0) and AURA (param_b = 0 -> 0).
    let edge_str = (1.70 * edge_param) * pulse_gain;
    let core_alpha = clamp(core_mask * edge_str, 0.0, 0.95);
    let dark_neon = base + hot_filament * (core_alpha * (0.90 + 0.30 * razor_core));
    let bright_neon = mix(base, bright_filament, core_alpha * 0.88);
    var col = mix(dark_neon, bright_neon, hi_key * 0.80);

    // Silky continuous 360-deg neon halo (visible on DARK moon/lasers, DETAIL shapes, BRIGHT bridge).
    let aura_str = (1.45 * aura_param) * (0.35 + 0.65 * edge_param) * aura_breath * (1.0 - 0.55 * hi_key);
    let aura_rgb = neon_aura * (aura_mask * aura_str);
    col = vec3<f32>(1.0) - (vec3<f32>(1.0) - clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)))
        * (vec3<f32>(1.0) - clamp(aura_rgb, vec3<f32>(0.0), vec3<f32>(0.68)));

    // Motion-only subtle electric scan ripple (strictly 0.0 when motion == 0.0).
    if (is_anim) {
        let scan = fx_sstep(0.32, 0.98, 0.5 + 0.5 * sin((p_uv.x * 3.8 + p_uv.y * 2.6) - phase * 3.0));
        col = col + neon_core * (scan * 0.14 * m * (0.25 + 0.75 * edge_param) * (1.0 - 0.25 * hi_key));
    }

    return eg_soft_clip(col);
}
