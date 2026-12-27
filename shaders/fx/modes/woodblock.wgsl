// MIT - Rastra v2.3.0 FX Mode 53: `woodblock` (Ukiyo-e & Linocut Woodblock Print)
// Bold hand-cut Sumi keyblock silhouettes (`omohan`) + clean 4-tone mineral ukiyo-e flats
// on warm handmade washi (`fx_paper_substrate`), restrained chisel gouges confined to
// shadows (`<= 10` mode taps, cut from 14!).

fn wb_mineral_pigment(rgb: vec3<f32>, tone_step: f32) -> vec3<f32> {
    let ci = fx_color_info(rgb);
    let ang = ci.hue * FX_TAU;

    // Canonical ukiyo-e mineral pigments: vermilion (shu), ochre (ki), pine sage, prussian indigo, plum.
    let p_vermilion = vec3<f32>(0.80, 0.26, 0.18);
    let p_ochre = vec3<f32>(0.86, 0.65, 0.26);
    let p_sage = vec3<f32>(0.28, 0.54, 0.42);
    let p_indigo = vec3<f32>(0.15, 0.32, 0.56);
    let p_plum = vec3<f32>(0.54, 0.30, 0.48);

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

    let neutral_stone = mix(vec3<f32>(0.34, 0.37, 0.43), vec3<f32>(0.90, 0.85, 0.76), tone_step);
    let chroma_w = fx_sstep(0.03, 0.20, ci.chroma);

    let orig_lifted = clamp(rgb * (1.0 / max(ci.luma, 0.18)) * (0.44 + 0.44 * tone_step), vec3<f32>(0.0), vec3<f32>(1.0));
    let muted_orig = mix(vec3<f32>(0.46 + 0.36 * tone_step), orig_lifted, 0.74);
    let harmonized = fx_mix_oklab(muted_orig, mineral_hue, 0.56);
    let pigmented = mix(neutral_stone, harmonized, chroma_w);

    let lift = 0.68 + 0.44 * tone_step;
    return clamp(pigmented * lift, vec3<f32>(0.10), vec3<f32>(0.96));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let t = fx_motion_phase(m, ctx.speed);

    // Single 9-tap neighborhood + 1 kento registration tap = 10 mode taps max (cut from 14!).
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let exposed = fx_adaptive_exposure(nb.rgb, nb.mean_luma);
    let tone_raw = clamp(fx_luma(exposed) + nb.local_contrast * 0.42, 0.0, 1.0);

    // Warm handmade washi paper via shared `fx_paper_substrate`.
    let paper_col = fx_paper_substrate(ctx.uv, vec3<f32>(0.955, 0.920, 0.845), 0.48);

    // Restrained sakura woodgrain fiber field (mokume) for subtle baren rub & shadow carving.
    let grain_drift = select(vec2<f32>(0.0, 0.0), vec2<f32>(t * 0.20 * m, sin(t * 0.65) * 0.07 * m), m > 0.0);
    let grain_macro = fx_fbm(vec2<f32>(p_asp.x * 1.9, p_asp.y * 12.5) + grain_drift);
    let grain_micro = fx_vnoise2(vec2<f32>(p_asp.x * 8.5, p_asp.y * 48.0) + grain_drift * 1.3);
    let wood_warp = (grain_macro - 0.5) * (0.065 + 0.045 * ctx.param_b);

    // Directional chisel gouges strictly confined to deep shadows & shadow transitions (no zebra skies!).
    let grain_dir = fx_norm_safe(vec2<f32>(1.0, (grain_macro - 0.5) * 0.34), vec2<f32>(1.0, 0.0));
    let tan_aligned = select(-nb.tangent, nb.tangent, dot(nb.tangent, grain_dir) >= 0.0);
    let carve_dir = fx_norm_safe(mix(grain_dir, tan_aligned, clamp(nb.coherence * 0.68, 0.0, 0.68)), grain_dir);
    let carve_perp = vec2<f32>(-carve_dir.y, carve_dir.x);

    let base_freq = clamp((ctx.density * 0.72) / max(ctx.scale, 0.25), 28.0, 110.0) * (0.78 + 0.42 * ctx.param_a);
    let contour_wave = select(
        0.0,
        sin(t * 1.65 + dot(p_asp, carve_perp) * 14.0 + grain_macro * FX_TAU) * 0.34 * m,
        m > 0.0
    );
    let slide_along = select(0.0, t * 0.52 * m, m > 0.0);

    let y_groove = (p_asp.y + wood_warp) * base_freq + contour_wave;
    let groove_row = floor(y_groove);
    let groove_frac = abs(fract(y_groove) - 0.5) * 2.0;
    let dash_len = fx_vnoise2(vec2<f32>((p_asp.x * base_freq * 0.13) + slide_along, groove_row * 1.37 + 4.2));

    let tone_breath = select(0.0, sin(t * 1.30 + (p_asp.x * 2.8 - p_asp.y * 2.2) + grain_macro * 3.5) * 0.075 * m, m > 0.0);
    let tone = clamp(tone_raw + tone_breath, 0.0, 1.0);

    // Shadow-only carved gouge mask: flat skies & bright mineral blocks stay crisp and un-striped!
    let shadow_zone = 1.0 - fx_sstep(0.16, 0.48, tone);
    let aa_g = clamp(0.09 + 0.03 * ctx.px_scale, 0.07, 0.16);
    let cut_w = clamp(0.24 + (1.0 - tone) * 0.46 + (dash_len - 0.5) * 0.24, 0.08, 0.82);
    let groove_ink = fx_sstep(cut_w - aa_g, cut_w + aa_g, groove_frac);

    // Deepest shadows hold solid Sumi ink with occasional crisp carved white chisel flicks.
    let deep_ink_mass = 1.0 - fx_sstep(0.03, 0.22, tone);
    let shadow_flick = (1.0 - fx_sstep(0.06, 0.22, groove_frac)) * fx_sstep(0.56, 0.80, dash_len) * deep_ink_mass;
    let ink_body = clamp(shadow_zone * groove_ink * 0.86 + deep_ink_mass * 0.72 - shadow_flick * 0.78, 0.0, 1.0);

    // Bold hand-cut Sumi keyblock silhouettes (`omohan`) from Scharr edges.
    let edge_jitter = (grain_micro - 0.5) * 0.018;
    let key_edge = fx_sstep(0.036 + edge_jitter, 0.125 + edge_jitter, nb.edge);
    let key_ink = clamp(max(ink_body, key_edge * 0.98), 0.0, 1.0);

    // 4-tone mineral ukiyo-e color woodblocks with subtle hand-pressed kento registration shift (1 tap).
    let reg_px = (1.6 + 2.2 * ctx.param_c) * ctx.px_scale;
    let reg_motion = select(
        vec2<f32>(1.0, -0.65),
        vec2<f32>(cos(t * 1.15) * 1.45, sin(t * 0.95) * 1.15) * (0.45 + 0.95 * m) + vec2<f32>(0.55, -0.35),
        m > 0.0
    );
    let reg_uv = clamp(ctx.uv + (reg_motion * reg_px) / max(ctx.res, vec2<f32>(1.0, 1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let reg_rgb = fx_sample(reg_uv);
    let block_rgb = fx_adaptive_exposure(mix(nb.mean_rgb, reg_rgb, 0.65), nb.mean_luma);
    let block_luma = fx_luma(block_rgb);

    // Crisp 4-tone flat mineral blocks.
    let q_scaled = block_luma * 3.0;
    let q_idx = floor(q_scaled);
    let q_frac = fx_sstep(0.44, 0.56, q_scaled - q_idx);
    let tone_flat = clamp((q_idx + q_frac) / 3.0, 0.0, 1.0);
    let pigment_col = wb_mineral_pigment(block_rgb, tone_flat);

    // Subtle warm sakura baren woodgrain rub (+/- 7% texture, never loud stripes).
    let baren_grain = 0.94 + 0.12 * (grain_macro * 0.65 + grain_micro * 0.35);
    let pigment_on_paper = clamp(paper_col * mix(vec3<f32>(1.0), pigment_col * baren_grain, 0.86), vec3<f32>(0.0), vec3<f32>(1.0));

    let paper_show = clamp(fx_sstep(0.76, 0.94, tone) * (1.0 - key_edge) + shadow_flick * 0.55, 0.0, 1.0);
    let colored_substrate = mix(pigment_on_paper, paper_col, paper_show * 0.82);
    let substrate = mix(paper_col, colored_substrate, ctx.color_mix);

    // Rich charcoal Sumi ink keyblock overprint.
    let sumi_ink = vec3<f32>(0.072, 0.064, 0.060) + vec3<f32>(0.022, 0.019, 0.016) * (grain_micro * 0.6 + grain_macro * 0.4);
    let final_col = mix(substrate, sumi_ink, key_ink * (0.90 + 0.08 * ctx.param_b));

    return clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
