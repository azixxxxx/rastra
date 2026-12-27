// MIT - Rastra v2.3.0 FX Mode 56: `forms` (Luminous Starburst & Geometric Glyph Matrix)
// Bold luminous 8-spoke asterisk/starburst & geometric glyphs gated cleanly on luminance
// so dark quiet skies stay pure velvety void, with refined dark glyphs on bright white skies.

fn forms_rot2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let ca = cos(a);
    let sa = sin(a);
    return vec2<f32>(p.x * ca - p.y * sa, p.x * sa + p.y * ca);
}

fn forms_taper_spoke(p: vec2<f32>, arm: f32, half_w: f32) -> f32 {
    let x = clamp(abs(p.x), 0.0, arm);
    let w = half_w * (1.20 - 0.58 * (x / max(arm, 1.0)));
    let dx = max(abs(p.x) - arm, 0.0);
    let dy = max(abs(p.y) - w, 0.0);
    return length(vec2<f32>(dx, dy)) + min(max(abs(p.x) - arm, abs(p.y) - w), 0.0);
}

fn forms_starburst_8(p: vec2<f32>, arm: f32, half_w: f32) -> f32 {
    let d_h = forms_taper_spoke(p, arm, half_w);
    let d_v = forms_taper_spoke(vec2<f32>(p.y, p.x), arm, half_w);
    let p45 = vec2<f32>(p.x + p.y, p.y - p.x) * 0.70710678;
    let d_d1 = forms_taper_spoke(p45, arm * 0.92, half_w * 0.92);
    let d_d2 = forms_taper_spoke(vec2<f32>(p45.y, p45.x), arm * 0.92, half_w * 0.92);
    return min(min(d_h, d_v), min(d_d1, d_d2));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let raw_cell = ctx.res.x * ctx.scale / max(ctx.density * 0.44, 9.0);
    let cell = clamp(raw_cell, 16.0 * ctx.px_scale, 84.0 * ctx.px_scale);
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p_raw_px = ((g - cid) - vec2<f32>(0.5, 0.5)) * cell;
    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap cell probe (1 chroma center + 4 diagonal sub-cell taps).
    let q = step_uv * 0.32;
    let c0 = fx_sample_rgb(center_uv, ctx.chroma);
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
    let edge = clamp(length(vec2<f32>((l2 + l4) - (l1 + l3), (l3 + l4) - (l1 + l2))) * 0.70710678, 0.0, 1.0);
    let cell_rgb = c0 * 0.48 + (c1 + c2 + c3 + c4) * 0.13;

    let cell_exp = fx_adaptive_exposure(cell_rgb, mean_luma);
    let src_exp = fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45));

    let l_exp = fx_luma(cell_exp);
    let max_rgb = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
    let e_gate = fx_sstep(0.03, 0.18, edge);
    let base_drive = clamp(max(l_exp, 0.65 * max_rgb) + 0.16 * e_gate, 0.0, 1.0);

    let h0 = fx_hash21(cid + vec2<f32>(3.17, 11.41));
    let h1 = fx_hash21(cid + vec2<f32>(27.83, 5.19));

    var drive = base_drive;
    var anim_rot = 0.0;
    var anim_scale = 1.0;
    var pulse = 1.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_pos = cid.x * 0.22 + cid.y * 0.17 + h0 * FX_TAU;
        let w1 = sin(phase * 1.65 + wave_pos);
        let w2 = cos(phase * 1.15 - cid.x * 0.15 + cid.y * 0.21 + h1 * FX_TAU);
        let act = 0.38 + 0.62 * clamp(base_drive + e_gate * 0.5, 0.0, 1.0);

        drive = clamp(base_drive + w1 * 0.20 * ctx.motion * act, 0.0, 1.0);
        anim_scale = 1.0 + w1 * 0.22 * ctx.motion * act;
        anim_rot = w2 * (FX_PI * 0.36) * ctx.motion * act;
        pulse = 1.0 + 0.35 * max(w1, 0.0) * ctx.motion * act;
    }

    // Strict dark-sky suppression: quiet dark space stays pure clean void (Ref #25!).
    let vis = fx_sstep(0.22, 0.48, drive + 0.08 * e_gate);
    let size_mul = (0.80 + 0.44 * ctx.param_a) * anim_scale;
    let rad_px = clamp((0.20 + 0.25 * sqrt(drive)) * size_mul * cell, 3.0, 0.45 * cell);
    let stroke_px = clamp((0.95 + 0.72 * drive * (0.6 + 0.8 * ctx.param_a)) * ctx.px_scale, 0.80, 2.6 * ctx.px_scale);
    let q_px = forms_rot2(p_raw_px, floor(h1 * 4.0) * (FX_PI * 0.125) + anim_rot);

    // Dominant hero 8-spoke starburst / asterisk plus select complementary geometric rosettes.
    var d_px = 100.0;
    if (h0 < 0.74 || drive > 0.46) {
        d_px = forms_starburst_8(q_px, rad_px, stroke_px);
    } else if (h0 < 0.88) {
        let d_h = forms_taper_spoke(q_px, rad_px * 0.94, stroke_px * 1.08);
        let d_v = forms_taper_spoke(vec2<f32>(q_px.y, q_px.x), rad_px * 0.94, stroke_px * 1.08);
        d_px = min(d_h, d_v);
    } else {
        let d_diam = (abs(q_px.x) + abs(q_px.y) - rad_px * 0.92) * 0.70710678;
        d_px = abs(d_diam) - stroke_px;
    }

    let src_l = fx_luma(src_exp);
    let hi_bg = fx_sstep(0.56, 0.84, src_l);
    let cov = (1.0 - fx_sstep(-0.65, 0.65, d_px)) * vis * mix(1.0, 0.56, hi_bg);

    // Vibrant Oklab chroma-boosted luminous starburst color.
    let lab = fx_srgb_to_oklab(cell_exp);
    let chroma_boost = 1.28 + 0.36 * ctx.param_b;
    let vivid_rgb = fx_oklab_to_srgb(vec3<f32>(clamp(lab.x * 1.10 + 0.14, 0.20, 0.98), lab.y * chroma_boost, lab.z * chroma_boost));
    let mono_rgb = ctx.tint * (0.45 + 0.78 * drive);
    let pos_ink = clamp(mix(mono_rgb, vivid_rgb, ctx.color_mix) * pulse, vec3<f32>(0.0), vec3<f32>(1.0));

    // Adaptive backing: pure velvety dark stage on dark scenes, clean airy photo on bright clouds.
    let dark_keep = mix(0.10, 0.55, ctx.param_c);
    let bg_keep = mix(dark_keep, mix(0.86, 0.95, ctx.param_c), hi_bg);
    let glyph_ink = mix(pos_ink, src_exp * 0.16, hi_bg * 0.90);

    let d_out = max(d_px, 0.0);
    let bound_fade = 1.0 - fx_sstep(0.34 * cell, 0.48 * cell, length(p_raw_px));
    let halo = pos_ink
        * (0.40 * fx_sstep(0.36, 0.82, drive) / (1.0 + 1.5 * d_out * d_out))
        * (0.65 + 0.70 * ctx.param_b)
        * bound_fade
        * (1.0 - hi_bg * 0.85);

    let composed = fx_overlay_composite(src_exp, cov, glyph_ink, halo, bg_keep);
    return fx_soft_shoulder(composed);
}
