// MIT - Rastra v2.4.0 FX Mode 53: `woodblock` (Ukiyo-e & Linocut Woodblock Relief Print)
// Bold hand-cut Sumi keyblock silhouettes (`omohan`) + vibrant luminous 4-tone mineral ukiyo-e
// flats on clean handmade washi (`fx_paper_substrate`), razor-sharp 1 px analytical chisel
// gouges (ZERO 3-11 px blurry zebra stripes!), and bit-exact static freeze (`10` mode taps).

fn wb_mineral_pigment(rgb: vec3<f32>, tone_step: f32) -> vec3<f32> {
    let ci = fx_color_info(rgb);
    let ang = ci.hue * FX_TAU;

    // Luminous canonical ukiyo-e mineral pigments: vermilion (shu), ochre (ki), pine verdigris,
    // Hokusai Prussian blue (bero-ai), and mineral plum.
    let p_vermilion = vec3<f32>(0.88, 0.26, 0.16);
    let p_ochre = vec3<f32>(0.94, 0.72, 0.24);
    let p_sage = vec3<f32>(0.26, 0.62, 0.42);
    let p_indigo = vec3<f32>(0.12, 0.44, 0.76);
    let p_plum = vec3<f32>(0.64, 0.26, 0.50);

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

    // Clean luminous neutral stone -> sunlit washi for achromatic grays (zero muddy brown smog!).
    let neutral_stone = mix(vec3<f32>(0.36, 0.40, 0.46), vec3<f32>(0.95, 0.92, 0.86), tone_step);
    let chroma_w = fx_sstep(0.015, 0.11, ci.chroma);

    let orig_lifted = clamp(rgb * (1.0 / max(ci.luma, 0.16)) * (0.48 + 0.48 * tone_step), vec3<f32>(0.0), vec3<f32>(1.0));
    let clean_orig = mix(vec3<f32>(0.50 + 0.46 * tone_step), orig_lifted, 0.84);
    let harmonized = fx_mix_oklab(clean_orig, mineral_hue, 0.42);
    let pigmented = mix(neutral_stone, harmonized, chroma_w);

    // Preserve sunlit sky brightness while keeping shadows rich mineral tones.
    let lift = 0.72 + 0.36 * tone_step;
    return clamp(pigmented * lift, vec3<f32>(0.10), vec3<f32>(0.98));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let t = fx_motion_phase(m, ctx.speed);

    // Single 9-tap neighborhood + 1 kento registration tap = 10 mode taps max.
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let raw_l = fx_luma(nb.rgb);
    let exposed = mix(nb.rgb, fx_adaptive_exposure(nb.rgb, nb.mean_luma), 0.38);
    let tone_raw = clamp(mix(raw_l, fx_luma(exposed), 0.50) + nb.local_contrast * 0.38, 0.0, 1.0);

    // Clean warm handmade washi paper via shared `fx_paper_substrate`.
    let paper_col = fx_paper_substrate(ctx.uv, vec3<f32>(0.972, 0.945, 0.885), 0.40);

    // Crisp sakura woodgrain fiber field (mokume) for subtle baren rub & carved shadow gouges.
    let grain_drift = select(vec2<f32>(0.0, 0.0), vec2<f32>(t * 0.20 * m, sin(t * 0.65) * 0.07 * m), m > 0.0);
    let grain_macro = fx_fbm(vec2<f32>(p_asp.x * 1.9, p_asp.y * 12.5) + grain_drift);
    let grain_micro = fx_vnoise2(vec2<f32>(p_asp.x * 8.5, p_asp.y * 48.0) + grain_drift * 1.3);
    let wood_warp = (grain_macro - 0.5) * (0.055 + 0.040 * ctx.param_b);

    // Directional chisel gouges strictly confined to shadow reliefs (clean crisp sky flats!).
    let grain_dir = fx_norm_safe(vec2<f32>(1.0, (grain_macro - 0.5) * 0.34), vec2<f32>(1.0, 0.0));
    let tan_aligned = select(-nb.tangent, nb.tangent, dot(nb.tangent, grain_dir) >= 0.0);
    let carve_dir = fx_norm_safe(mix(grain_dir, tan_aligned, clamp(nb.coherence * 0.65, 0.0, 0.65)), grain_dir);
    let carve_perp = vec2<f32>(-carve_dir.y, carve_dir.x);

    let base_freq = clamp((ctx.density * 0.78) / max(ctx.scale, 0.25), 32.0, 115.0) * (0.78 + 0.42 * ctx.param_a);
    let contour_wave = select(
        0.0,
        sin(t * 1.65 + dot(p_asp, carve_perp) * 14.0 + grain_macro * FX_TAU) * 0.34 * m,
        m > 0.0
    );
    let slide_along = select(0.0, t * 0.52 * m, m > 0.0);

    let y_groove = (p_asp.y + wood_warp) * base_freq + contour_wave;
    let groove_row = floor(y_groove);
    let groove_frac = abs(fract(y_groove) - 0.5) * 2.0;
    let dash_len = fx_vnoise2(vec2<f32>((p_asp.x * base_freq * 0.14) + slide_along, groove_row * 1.37 + 4.2));

    let tone_breath = select(0.0, sin(t * 1.30 + (p_asp.x * 2.8 - p_asp.y * 2.2) + grain_macro * 3.5) * 0.075 * m, m > 0.0);
    let tone = clamp(tone_raw + tone_breath, 0.0, 1.0);

    // Razor-sharp 1 px analytical carved chisel relief (d(groove_frac)/d(px_y) = 2 * base_freq / res.y).
    let shadow_zone = 1.0 - fx_sstep(0.14, 0.42, tone);
    let groove_grad = max(2.0 * base_freq / max(ctx.res.y, 1.0), 1e-4);
    let cut_w = clamp(0.24 + (1.0 - tone) * 0.44 + (dash_len - 0.5) * 0.24, 0.08, 0.80);
    let groove_ink = clamp(0.5 + (groove_frac - cut_w) / groove_grad, 0.0, 1.0);

    // Deepest shadows hold solid Sumi ink with razor-crisp carved white chisel flicks!
    let deep_ink_mass = 1.0 - fx_sstep(0.02, 0.20, tone);
    let flick_band = clamp(0.5 + (0.14 - groove_frac) / groove_grad, 0.0, 1.0);
    let shadow_flick = flick_band * fx_sstep(0.58, 0.78, dash_len) * deep_ink_mass;
    let ink_body = clamp(shadow_zone * groove_ink * 0.90 + deep_ink_mass * 0.78 - shadow_flick * 0.82, 0.0, 1.0);

    // Bold razor-sharp hand-cut Sumi keyblock silhouettes (`omohan`) from Scharr edges.
    let edge_jitter = (grain_micro - 0.5) * 0.014;
    let dark_edge_gain = mix(1.85, 1.0, fx_sstep(0.05, 0.28, nb.mean_luma));
    let key_edge = fx_sstep(0.042 + edge_jitter, 0.102 + edge_jitter, nb.edge * dark_edge_gain);
    let key_ink = clamp(max(ink_body, key_edge * 0.99), 0.0, 1.0);

    // Crisp 4-tone mineral ukiyo-e color woodblocks with subtle hand-pressed kento shift (zero 3x3 blur!).
    let reg_px = (1.4 + 2.0 * ctx.param_c) * ctx.px_scale;
    let reg_motion = select(
        vec2<f32>(1.0, -0.65),
        vec2<f32>(cos(t * 1.15) * 1.45, sin(t * 0.95) * 1.15) * (0.45 + 0.95 * m) + vec2<f32>(0.55, -0.35),
        m > 0.0
    );
    let reg_uv = clamp(ctx.uv + (reg_motion * reg_px) / max(ctx.res, vec2<f32>(1.0, 1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let reg_rgb = fx_sample(reg_uv);
    let block_raw = mix(nb.rgb, reg_rgb, 0.32);
    let block_rgb = mix(block_raw, fx_adaptive_exposure(block_raw, nb.mean_luma), 0.28);
    let block_luma = fx_luma(block_rgb);

    // Crisp flat 4-tone mineral woodblock planes (sharp transitions, zero blurry pastel halos!).
    let q_scaled = block_luma * 3.0;
    let q_idx = floor(q_scaled);
    let q_frac = fx_sstep(0.46, 0.54, q_scaled - q_idx);
    let tone_flat = clamp((q_idx + q_frac) / 3.0, 0.0, 1.0);
    let pigment_col = wb_mineral_pigment(block_rgb, tone_flat);

    // Subtle warm sakura baren woodgrain rub (+/- 5% texture, crisp woodcut feel).
    let baren_grain = 0.96 + 0.09 * (grain_macro * 0.65 + grain_micro * 0.35);
    let pigment_on_paper = clamp(paper_col * mix(vec3<f32>(1.0), pigment_col * baren_grain, 0.90), vec3<f32>(0.0), vec3<f32>(1.0));

    let paper_show = clamp(fx_sstep(0.88, 0.97, raw_l) * (1.0 - key_edge) + shadow_flick * 0.65, 0.0, 1.0);
    let colored_substrate = mix(pigment_on_paper, paper_col, paper_show * 0.88);
    let substrate = mix(paper_col, colored_substrate, ctx.color_mix);

    // Rich deep charcoal Sumi ink keyblock overprint + carved highlight rim on dark scenes!
    let dark_scene = 1.0 - fx_sstep(0.05, 0.22, nb.mean_luma);
    let rim_cut = fx_sstep(0.032, 0.095, nb.edge) * fx_sstep(0.008, 0.045, nb.local_contrast) * dark_scene;
    let sumi_ink = vec3<f32>(0.042, 0.038, 0.036) + vec3<f32>(0.018, 0.016, 0.014) * (grain_micro * 0.6 + grain_macro * 0.4);
    let final_col = mix(substrate, sumi_ink, clamp(key_ink * (0.94 + 0.06 * ctx.param_b) * (1.0 - rim_cut * 0.80), 0.0, 1.0));

    return clamp(final_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
