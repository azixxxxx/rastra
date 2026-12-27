// MIT - Rastra v2.3.0 FX Mode 53: `woodblock` (Ukiyo-e & Linocut Woodblock Print)
// Warm handmade washi paper (#F2EAD8), horizontally stretched sakura woodgrain + contour-aligned
// chisel gouges, adaptive local tonal contrast for dark scenes, and 4-tone mineral ukiyo-e flats.

fn wb_mineral_pigment(rgb: vec3<f32>, tone_step: f32) -> vec3<f32> {
    let ci = fx_color_info(rgb);
    let ang = ci.hue * FX_TAU;

    // Canonical ukiyo-e mineral pigments: vermilion (shu), warm ochre (ki), pine sage, prussian indigo (bero-ai), plum.
    let p_vermilion = vec3<f32>(0.78, 0.28, 0.20);
    let p_ochre = vec3<f32>(0.83, 0.63, 0.29);
    let p_sage = vec3<f32>(0.30, 0.53, 0.42);
    let p_indigo = vec3<f32>(0.18, 0.34, 0.54);
    let p_plum = vec3<f32>(0.52, 0.32, 0.49);

    let w_v = max(0.0, cos(ang - 0.38));
    let w_o = max(0.0, cos(ang - 1.48));
    let w_s = max(0.0, cos(ang - 2.68));
    let w_i = max(0.0, cos(ang - 4.35));
    let w_p = max(0.0, cos(ang - 5.45));

    let w_v2 = w_v * w_v;
    let w_o2 = w_o * w_o;
    let w_s2 = w_s * w_s;
    let w_i2 = w_i * w_i;
    let w_p2 = w_p * w_p;
    let w_sum = max(w_v2 + w_o2 + w_s2 + w_i2 + w_p2, 1e-4);

    let mineral_hue = (
        p_vermilion * w_v2 +
        p_ochre * w_o2 +
        p_sage * w_s2 +
        p_indigo * w_i2 +
        p_plum * w_p2
    ) / w_sum;

    // Neutral areas remain warm mineral stone/washi-slate; chromatic areas pick up refined mineral ink.
    let neutral_stone = mix(vec3<f32>(0.36, 0.39, 0.44), vec3<f32>(0.88, 0.83, 0.74), tone_step);
    let chroma_w = fx_sstep(0.025, 0.19, ci.chroma);

    // Preserve original photo hue identity while harmonizing into muted mineral woodblock gamut.
    let orig_lifted = clamp(rgb * (1.0 / max(ci.luma, 0.18)) * (0.42 + 0.42 * tone_step), vec3<f32>(0.0), vec3<f32>(1.0));
    let muted_orig = mix(vec3<f32>(0.45 + 0.35 * tone_step), orig_lifted, 0.72);
    let harmonized = fx_mix_oklab(muted_orig, mineral_hue, 0.58);
    let pigmented = mix(neutral_stone, harmonized, chroma_w);

    // 4 crisp print-block tonal flats: keep dark indigo/vermilion rich, never muddy grey.
    let lift = 0.68 + 0.46 * tone_step;
    return clamp(pigmented * lift, vec3<f32>(0.12), vec3<f32>(0.96));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    // Smart image-aware motion phase (strictly 0.0 when ctx.motion == 0.0).
    let m = ctx.motion;
    let t = ctx.time;

    // 1. Local neighborhood + wider tonal ring for adaptive dark-scene contrast.
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let wide_r = vec2<f32>(18.0 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let w0 = fx_luma(fx_sample(ctx.uv + vec2<f32>(wide_r.x, wide_r.y * 0.5)));
    let w1 = fx_luma(fx_sample(ctx.uv + vec2<f32>(-wide_r.x * 0.5, wide_r.y)));
    let w2 = fx_luma(fx_sample(ctx.uv + vec2<f32>(-wide_r.x, -wide_r.y * 0.5)));
    let w3 = fx_luma(fx_sample(ctx.uv + vec2<f32>(wide_r.x * 0.5, -wide_r.y)));
    let wide_luma = (w0 + w1 + w2 + w3 + nb.mean_luma * 2.0) / 6.0;

    // Adaptive tone: perceptual lift + local contrast boost so dark images keep expressive carved gouges.
    let luma_lift = fx_pow_safe(clamp(nb.luma, 0.0, 1.0), 0.58);
    let local_rel = clamp(0.5 + (nb.luma - wide_luma) * 2.6, 0.0, 1.0);
    let tone_raw = clamp(mix(luma_lift, local_rel, 0.34) + nb.local_contrast * 0.52, 0.0, 1.0);

    // 2. Warm handmade washi paper (#F2EAD8) with organic mulberry fibers & laid lines.
    let washi_base = vec3<f32>(0.949, 0.918, 0.847);
    let paper_fine = fx_fbm(p_asp * 44.0 + vec2<f32>(3.1, 7.4));
    let paper_laid = fx_vnoise2(vec2<f32>(p_asp.x * 7.5, p_asp.y * 96.0));
    let paper_col = clamp(
        washi_base + vec3<f32>(0.024, 0.019, 0.013) * (paper_fine - 0.5)
            + vec3<f32>(0.014, 0.012, 0.008) * (paper_laid - 0.5),
        vec3<f32>(0.86, 0.82, 0.74),
        vec3<f32>(0.99, 0.97, 0.92)
    );

    // 3. Horizontally stretched sakura woodgrain fiber field (mokume).
    let grain_drift = select(vec2<f32>(0.0, 0.0), vec2<f32>(t * 0.18 * m, sin(t * 0.65) * 0.06 * m), m > 0.0001);
    let grain_macro = fx_fbm(vec2<f32>(p_asp.x * 1.9, p_asp.y * 13.5) + grain_drift);
    let grain_micro = fx_vnoise2(vec2<f32>(p_asp.x * 9.0, p_asp.y * 56.0) + grain_drift * 1.3);
    let wood_warp = (grain_macro - 0.5) * (0.075 + 0.055 * ctx.param_b);

    // 4. Contour-aligned directional chisel gouge lines.
    let grain_dir = fx_norm_safe(vec2<f32>(1.0, (grain_macro - 0.5) * 0.36), vec2<f32>(1.0, 0.0));
    let tan_aligned = select(-nb.tangent, nb.tangent, dot(nb.tangent, grain_dir) >= 0.0);
    let align_w = clamp(nb.coherence * 0.72, 0.0, 0.72);
    let carve_dir = fx_norm_safe(mix(grain_dir, tan_aligned, align_w), grain_dir);
    let carve_perp = vec2<f32>(-carve_dir.y, carve_dir.x);

    let base_freq = clamp((ctx.density * 0.82) / max(ctx.scale, 0.25), 32.0, 132.0) * (0.78 + 0.44 * ctx.param_a);

    // Smart motion: gentle woodgrain relief ripple along image contours.
    let contour_wave = select(
        0.0,
        sin(t * 1.65 + dot(p_asp, carve_perp) * 14.0 + grain_macro * FX_TAU) * 0.32 * m,
        m > 0.0001
    );
    let slide_along = select(0.0, t * 0.45 * m, m > 0.0001);

    // Primary horizontal woodgrain chisel grooves.
    let y_groove = (p_asp.y + wood_warp) * base_freq + contour_wave;
    let groove_row = floor(y_groove);
    let groove_frac = abs(fract(y_groove) - 0.5) * 2.0;
    let dash_len = fx_vnoise2(vec2<f32>((p_asp.x * base_freq * 0.13) + slide_along, groove_row * 1.37 + 4.2));
    let row_jitter = fx_hash21(vec2<f32>(groove_row, 19.7)) - 0.5;

    // Secondary contour-following chisel gouges near coherent edges.
    let c_across = dot(p_asp, carve_perp) * (base_freq * 0.70) + wood_warp * 10.0 + contour_wave * 0.75;
    let c_along = dot(p_asp, carve_dir) * (base_freq * 0.11) + slide_along * 1.1;
    let c_row = floor(c_across);
    let c_frac = abs(fract(c_across) - 0.5) * 2.0;
    let c_dash = fx_vnoise2(vec2<f32>(c_along, c_row * 2.13 + 11.4));

    let tone_breath = select(0.0, sin(t * 1.25 + (p_asp.x * 2.8 - p_asp.y * 2.2) + grain_macro * 3.5) * 0.065 * m, m > 0.0001);
    let tone = clamp(tone_raw + tone_breath, 0.0, 1.0);

    // Chromatic midtones stay cleaner so mineral pigment flats shine; dark shadows hold bold carved ink masses.
    let src_ci = fx_color_info(nb.mean_rgb);
    let pigment_clean = fx_sstep(0.16, 0.42, src_ci.chroma) * fx_sstep(0.24, 0.55, tone);
    let effective_tone = clamp(tone + pigment_clean * 0.22, 0.0, 1.0);

    let primary_cut_w = clamp(
        0.18 + effective_tone * 0.86 + (dash_len - 0.5) * 0.26 + row_jitter * 0.09,
        0.04,
        1.06
    );
    let aa_g = clamp(0.10 + 0.04 * ctx.px_scale, 0.08, 0.20);
    let primary_carved = 1.0 - fx_sstep(primary_cut_w - aa_g, primary_cut_w + aa_g, groove_frac);

    let contour_cut_w = clamp(
        0.14 + effective_tone * 0.82 + (c_dash - 0.5) * 0.32,
        0.03,
        1.04
    );
    let contour_carved = 1.0 - fx_sstep(contour_cut_w - aa_g, contour_cut_w + aa_g, c_frac);

    let carve_mask = mix(primary_carved, max(primary_carved * 0.68, contour_carved), clamp(nb.coherence * 0.82 + nb.edge * 1.35, 0.0, 0.90));

    // Highlight clearance & deep shadow ink massing with expressive white chisel flicks.
    let highlight_clear = fx_sstep(0.64, 0.88, effective_tone);
    let deep_ink_mass = 1.0 - fx_sstep(0.04, 0.28, tone);
    let shadow_flick = (1.0 - fx_sstep(0.05, 0.24, groove_frac)) * fx_sstep(0.50, 0.78, dash_len) * (0.45 + 0.55 * local_rel);
    let ink_body = clamp((1.0 - carve_mask) * (1.0 - highlight_clear) + deep_ink_mass * 0.36 - shadow_flick * 0.90, 0.0, 1.0);

    // 5. Crisp hand-cut Sumi Keyblock outlines (omohan) from Scharr edges.
    let edge_jitter = (grain_micro - 0.5) * 0.022;
    let key_edge = fx_sstep(0.045 + edge_jitter, 0.145 + edge_jitter, nb.edge);
    let key_ink = clamp(max(ink_body, key_edge * 0.97), 0.0, 1.0);

    // 6. Mineral ukiyo-e color woodblocks with subtle hand-pressed kento registration offset.
    let reg_px = (1.8 + 2.4 * ctx.param_c) * ctx.px_scale;
    let reg_motion = select(
        vec2<f32>(1.0, -0.65),
        vec2<f32>(cos(t * 1.1) * 1.35, sin(t * 0.9) * 1.05) * (0.45 + 0.90 * m) + vec2<f32>(0.55, -0.35),
        m > 0.0001
    );
    let reg_uv = clamp(ctx.uv + (reg_motion * reg_px) / max(ctx.res, vec2<f32>(1.0, 1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let reg_rgb = fx_sample_rgb(reg_uv, ctx.chroma * 0.45);
    let block_rgb = mix(nb.mean_rgb, reg_rgb, 0.70);
    let block_luma = fx_pow_safe(clamp(fx_luma(block_rgb), 0.0, 1.0), 0.60);

    // Quantize into 4 crisp flat pigment steps.
    let q_scaled = block_luma * 3.0;
    let q_idx = floor(q_scaled);
    let q_frac = fx_sstep(0.42, 0.58, q_scaled - q_idx);
    let tone_flat = clamp((q_idx + q_frac) / 3.0, 0.0, 1.0);

    let pigment_col = wb_mineral_pigment(block_rgb, tone_flat);

    // Mokuhanga pigment soaked into damp washi paper with subtle woodgrain rub (baren).
    let baren_grain = 0.92 + 0.13 * (grain_macro * 0.65 + grain_micro * 0.35);
    let pigment_on_paper = clamp(paper_col * mix(vec3<f32>(1.0), pigment_col * baren_grain, 0.84), vec3<f32>(0.0), vec3<f32>(1.0));

    // Carved highlights and bright chisel flicks reveal crisp warm washi paper (#F2EAD8).
    let paper_show = clamp(fx_sstep(0.70, 0.92, tone) * (1.0 - key_edge) + shadow_flick * 0.52, 0.0, 1.0);
    let colored_substrate = mix(pigment_on_paper, paper_col, paper_show * 0.78);
    let substrate = mix(paper_col, colored_substrate, ctx.color_mix);

    // 7. Overprint warm charcoal Sumi ink keyblock (#191614) with subtle woodgrain texture.
    let sumi_ink = vec3<f32>(0.095, 0.084, 0.078) + vec3<f32>(0.028, 0.024, 0.021) * (grain_micro * 0.6 + grain_macro * 0.4);
    let final_col = mix(substrate, sumi_ink, key_ink * (0.88 + 0.10 * ctx.param_b));

    return clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
