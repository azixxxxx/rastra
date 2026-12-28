// MIT - Rastra v2.4.0 FX Mode 56: `forms` (Bauhaus / Swiss Geometric Glyph Matrix)
// Museum-grade crisp Bauhaus geometric forms (8-spoke starburst, circle-ring, Swiss cross,
// split diagonal arc, diamond) with 0.9px analytic SDF AA, zero dark-scene dimming, zero
// bright-sky gray washout. UI sliders: GRID / SHARP / MIX.
// Tap budget: 1 prelude (`ctx.rgb`) + 5 cell probes = 6 taps total.

fn forms_rot2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let ca = cos(a);
    let sa = sin(a);
    return vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
}

fn forms_taper_spoke(p: vec2<f32>, arm: f32, half_w: f32) -> f32 {
    let x = clamp(abs(p.x), 0.0, arm);
    let w = half_w * (1.16 - 0.50 * (x / max(arm, 1.0)));
    let dx = max(abs(p.x) - arm, 0.0);
    let dy = max(abs(p.y) - w, 0.0);
    return length(vec2<f32>(dx, dy)) + min(max(abs(p.x) - arm, abs(p.y) - w), 0.0);
}

fn forms_starburst_8(p: vec2<f32>, arm: f32, half_w: f32) -> f32 {
    let d_h = forms_taper_spoke(p, arm, half_w);
    let d_v = forms_taper_spoke(vec2<f32>(p.y, p.x), arm, half_w);
    let p45 = vec2<f32>(p.x + p.y, p.y - p.x) * 0.70710678;
    let d_d1 = forms_taper_spoke(p45, arm * 0.90, half_w * 0.90);
    let d_d2 = forms_taper_spoke(vec2<f32>(p45.y, p45.x), arm * 0.90, half_w * 0.90);
    return min(min(d_h, d_v), min(d_d1, d_d2));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    // UI sliders: param_a = GRID, param_b = SHARP, param_c = MIX.
    let cols = clamp(
        mix(18.0, 44.0, ctx.param_a) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        12.0,
        64.0
    );
    let cell = clamp(ctx.res.x / cols, 14.0 * pxs, 72.0 * pxs);
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell probe (+1 prelude = 6 taps total).
    let q = step_uv * 0.30;
    let c0 = fx_sample(center_uv);
    let c1 = fx_sample(clamp(center_uv + vec2<f32>(-q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c2 = fx_sample(clamp(center_uv + vec2<f32>(q.x, -q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c3 = fx_sample(clamp(center_uv + vec2<f32>(-q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let c4 = fx_sample(clamp(center_uv + vec2<f32>(q.x, q.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(c0);
    let l1 = fx_luma(c1);
    let l2 = fx_luma(c2);
    let l3 = fx_luma(c3);
    let l4 = fx_luma(c4);
    let mean_luma = clamp(l0 * 0.36 + (l1 + l2 + l3 + l4) * 0.16, 0.0, 1.0);
    let peak_luma = max(l0, max(max(l1, l2), max(l3, l4)));
    let edge = clamp(length(vec2<f32>((l2 + l4) - (l1 + l3), (l3 + l4) - (l1 + l2))) * 0.70710678, 0.0, 1.0);
    // Highlight-preserving cell color so 1px dark-scene neon lights trigger vibrant Bauhaus glyphs.
    let avg_rgb = c0 * 0.48 + (c1 + c2 + c3 + c4) * 0.13;
    let peak_rgb = max(c0, max(max(c1, c2), max(c3, c4)));
    let dark_cell = 1.0 - fx_sstep(0.06, 0.24, mean_luma);
    let cell_rgb = mix(avg_rgb, peak_rgb, dark_cell * 0.65);

    let max_rgb = max(cell_rgb.r, max(cell_rgb.g, cell_rgb.b));
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let base_drive = clamp(max(peak_luma, 0.78 * max_rgb) + 0.18 * e_gate, 0.0, 1.0);

    let h0 = fx_hash21(cid + vec2<f32>(3.17, 11.41));
    let h1 = fx_hash21(cid + vec2<f32>(27.83, 5.19));

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    var drive = base_drive;
    var anim_rot = 0.0;
    var anim_scale = 1.0;
    var pulse = 1.0;
    if (has_m) {
        let wave_pos = cid.x * 0.24 + cid.y * 0.18 + h0 * FX_TAU;
        let w1 = sin(phase * 1.75 + wave_pos);
        let w2 = cos(phase * 1.20 - cid.x * 0.16 + cid.y * 0.22 + h1 * FX_TAU);
        let act = 0.36 + 0.64 * clamp(base_drive + e_gate * 0.5, 0.0, 1.0);
        drive = clamp(base_drive + w1 * 0.18 * m * act, 0.0, 1.0);
        anim_scale = 1.0 + w1 * 0.20 * m * act;
        anim_rot = w2 * (FX_PI * 0.34) * m * act;
        pulse = 1.0 + 0.32 * max(w1, 0.0) * m * act;
    }

    // Strict dark-void gate: pure black sky stays obsidian; neon peaks & edges trigger crisp glyphs.
    let void_gate = fx_sstep(0.032, 0.11, max(peak_luma, 0.85 * max_rgb) + 0.12 * e_gate);
    let vis = fx_sstep(0.08, 0.32, drive + 0.10 * e_gate) * void_gate;

    // SHARP controls crisp stroke precision & AA tightness.
    let rad_px = clamp((0.21 + 0.22 * sqrt(drive)) * anim_scale * cell, 2.8 * pxs, 0.44 * cell);
    let stroke_px = clamp(mix(1.38, 0.72, ctx.param_b) * (0.72 + 0.45 * drive) * pxs, 0.65 * pxs, 2.1 * pxs);
    let aa_px = clamp(mix(0.56, 0.38, ctx.param_b), 0.35, 0.58);
    let q_px = forms_rot2(p_raw_px, floor(h1 * 4.0) * (FX_PI * 0.125) + anim_rot);

    // Rich Bauhaus geometric vocabulary: 8-spoke starburst, ring+dot, Swiss cross, diamond.
    var d_px = 100.0;
    if (h0 < 0.44) {
        d_px = forms_starburst_8(q_px, rad_px, stroke_px);
    } else if (h0 < 0.68) {
        let d_ring = abs(length(q_px) - rad_px * 0.84) - stroke_px * 0.92;
        let d_dot = length(q_px) - rad_px * 0.26;
        d_px = min(d_ring, d_dot);
    } else if (h0 < 0.85) {
        let d_h = forms_taper_spoke(q_px, rad_px * 0.92, stroke_px * 1.05);
        let d_v = forms_taper_spoke(vec2<f32>(q_px.y, q_px.x), rad_px * 0.92, stroke_px * 1.05);
        d_px = min(d_h, d_v);
    } else {
        let d_diam = (abs(q_px.x) + abs(q_px.y) - rad_px * 0.92) * 0.70710678;
        d_px = abs(d_diam) - stroke_px * 0.95;
    }

    // Preserve razor-sharp continuous base photo with ZERO dark dimming & ZERO bright sky graying.
    let src_l = ctx.luma;
    let hi_bg = fx_sstep(0.58, 0.84, src_l);
    let flat_bright = hi_bg * (1.0 - fx_sstep(0.025, 0.14, edge));
    let overlay_mix = mix(0.32, 1.0, ctx.param_c);
    // Suppress clutter over empty flat white sky while keeping crisp marks on structures/midtones.
    let bright_att = mix(1.0, 0.42, flat_bright);
    let cov = (1.0 - fx_sstep(-aa_px, aa_px, d_px)) * vis * bright_att * overlay_mix;

    // Vibrant Oklab luminous ink on dark/midtones; crisp architectural charcoal-indigo on bright plateaus.
    let lab = fx_srgb_to_oklab(cell_rgb);
    let chroma_boost = 1.24 + 0.34 * ctx.param_b;
    let vivid_rgb = fx_oklab_to_srgb(vec3<f32>(
        clamp(lab.x * 1.12 + 0.16, 0.26, 0.98),
        lab.y * chroma_boost,
        lab.z * chroma_boost
    ));
    let mono_rgb = ctx.tint * (0.50 + 0.72 * drive);
    let pos_ink = clamp(mix(mono_rgb, vivid_rgb, ctx.color_mix) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_ink = clamp(mix(ctx.rgb * 0.18, vec3<f32>(0.08, 0.12, 0.20), 0.55), vec3<f32>(0.04), vec3<f32>(0.28));
    let glyph_ink = mix(pos_ink, neg_ink, hi_bg * 0.92);

    // Tight crisp halo strictly on dark/midtone luminous glyphs (zero fog on bright skies or dark voids).
    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, length(p_raw_px));
    let halo_k = mix(1.8, 3.6, ctx.param_b);
    let halo = pos_ink
        * (0.34 * fx_sstep(0.34, 0.80, drive) / (1.0 + halo_k * d_out * d_out))
        * bound_fade
        * vis
        * overlay_mix
        * (1.0 - hi_bg * 0.92);

    let base_keep = mix(1.0, 0.98, hi_bg);
    let composed = fx_overlay_composite(ctx.rgb, cov, glyph_ink, halo, base_keep);
    return fx_soft_shoulder(composed);
}
