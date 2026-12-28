// MIT - Rastra v2.4.0 FX Mode 52: `warhol`
// Andy Warhol 2x2 pop-art silkscreen grid with evenly balanced 4-layer tonal separation
// (zero bright-scene s3 collapse!), crisp flat silkscreen edges (zero salt-and-pepper noise),
// jet-black keyplate outlines, `fx_paper_substrate` margin, and bit-exact static freeze (`9`/`10` taps).

fn warhol_rot_oklab(c: vec3<f32>, angle: f32) -> vec3<f32> {
    if (abs(angle) < 1e-6) {
        return c;
    }
    let lab = fx_srgb_to_oklab(c);
    let ca = cos(angle);
    let sa = sin(angle);
    let rot = vec3<f32>(
        lab.x,
        lab.y * ca - lab.z * sa,
        lab.y * sa + lab.z * ca
    );
    return fx_oklab_to_srgb(rot);
}

fn warhol_palette_sample(q_idx: i32, tone: f32, edge_soft: f32, hue_angle: f32) -> vec3<f32> {
    // Deep jet-black Warhol keyplate anchor (`s0`) + 3 punchy flat pop-art silkscreen layers.
    var s0 = vec3<f32>(0.016, 0.018, 0.048);
    var s1 = vec3<f32>(0.08, 0.28, 0.90);
    var s2 = vec3<f32>(0.97, 0.11, 0.56);
    var s3 = vec3<f32>(1.00, 0.93, 0.10);

    if (q_idx == 1) {
        // Q1: jet-obsidian / electric-teal / coral / warm-cream
        s0 = vec3<f32>(0.014, 0.030, 0.040);
        s1 = vec3<f32>(0.02, 0.72, 0.78);
        s2 = vec3<f32>(0.98, 0.30, 0.22);
        s3 = vec3<f32>(0.99, 0.96, 0.82);
    } else if (q_idx == 2) {
        // Q2: jet-plum / violet / blazing-orange / electric-mint
        s0 = vec3<f32>(0.030, 0.012, 0.046);
        s1 = vec3<f32>(0.46, 0.09, 0.60);
        s2 = vec3<f32>(1.00, 0.45, 0.05);
        s3 = vec3<f32>(0.42, 0.99, 0.72);
    } else if (q_idx == 3) {
        // Q3: jet-crimson / scarlet / canary-gold / electric-cyan
        s0 = vec3<f32>(0.038, 0.010, 0.020);
        s1 = vec3<f32>(0.90, 0.07, 0.19);
        s2 = vec3<f32>(1.00, 0.80, 0.06);
        s3 = vec3<f32>(0.14, 0.95, 1.00);
    }

    let scaled = clamp(tone, 0.0, 0.9999) * 3.0;
    let seg = i32(floor(scaled));
    let frac = scaled - floor(scaled);
    let blend = fx_sstep(0.5 - edge_soft, 0.5 + edge_soft, frac);

    var c_a = s0;
    var c_b = s1;
    if (seg == 1) {
        c_a = s1;
        c_b = s2;
    } else if (seg >= 2) {
        c_a = s2;
        c_b = s3;
    }

    let pop_col = fx_mix_oklab(c_a, c_b, blend);
    return warhol_rot_oklab(pop_col, hue_angle);
}

fn warhol_ink_color(q_idx: i32, hue_angle: f32) -> vec3<f32> {
    var ink = vec3<f32>(0.016, 0.018, 0.044);
    if (q_idx == 1) {
        ink = vec3<f32>(0.012, 0.030, 0.040);
    } else if (q_idx == 2) {
        ink = vec3<f32>(0.030, 0.012, 0.044);
    } else if (q_idx == 3) {
        ink = vec3<f32>(0.036, 0.010, 0.020);
    }
    return warhol_rot_oklab(ink, hue_angle * 0.45);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let grid = ctx.uv * 2.0;
    let qx = i32(clamp(floor(grid.x), 0.0, 1.0));
    let qy = i32(clamp(floor(grid.y), 0.0, 1.0));
    let q_idx = qx + qy * 2;
    let tile_uv = fract(grid);

    let q_res = max(ctx.res * 0.5, vec2<f32>(1.0, 1.0));
    let border_px = max(3.5, 4.5 * ctx.px_scale);
    let b_uv = vec2<f32>(border_px) / q_res;
    let inner_uv = clamp(
        (tile_uv - b_uv) / max(vec2<f32>(1.0, 1.0) - b_uv * 2.0, vec2<f32>(0.01, 0.01)),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0)
    );
    let dx_px = min(tile_uv.x, 1.0 - tile_uv.x) * q_res.x;
    let dy_px = min(tile_uv.y, 1.0 - tile_uv.y) * q_res.y;
    let edge_px = min(dx_px, dy_px);

    // Bit-exact static when ctx.motion == 0.0.
    let is_moving = ctx.motion > 0.0001;
    let m_phase = fx_motion_phase(ctx.motion, ctx.speed);
    let q_phase = f32(q_idx) * 1.35;
    var q_dir = 0.62;
    if (q_idx == 1) {
        q_dir = -0.54;
    } else if (q_idx == 2) {
        q_dir = 0.48;
    } else if (q_idx == 3) {
        q_dir = -0.72;
    }
    let hue_angle = select(
        0.0,
        (m_phase * q_dir + sin(m_phase * 0.7 + q_phase) * 0.30) * ctx.motion,
        is_moving
    );
    let reg_amp = select(0.0, 0.0052 * ctx.motion * (0.65 + 0.7 * ctx.param_c), is_moving);
    let reg_off = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(m_phase * 1.25 + q_phase), sin(m_phase * 0.95 + q_phase * 1.35)) * reg_amp,
        is_moving
    );

    let ink_uv = clamp(inner_uv - reg_off * 0.65, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let nb = fx_neighborhood(ink_uv, q_res);

    // Reuse nb.rgb when static (9 taps total static, 10 animated!).
    var src_col = nb.rgb;
    if (is_moving) {
        let color_uv = clamp(inner_uv + reg_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
        src_col = fx_sample(color_uv);
    }

    // Balanced 4-layer tonal separation: keeps pure darks (`raw_l <= 0.06`) anchored in jet-black `s0`
    // while lifting dim nocturnal skies (`raw_l 0.07..0.22`) cleanly into vibrant `s1` pop color!
    let raw_l = fx_luma(src_col);
    let cinfo = fx_color_info(src_col);
    let dark_w = 1.0 - fx_sstep(0.06, 0.24, nb.mean_luma);
    let sky_pop = fx_sstep(0.058, 0.110, raw_l) * 0.17 * dark_w;

    // Spatial silkscreen mesh tooth (2 px crisp screen grid, applied ONLY to ink fill, never fuzzing band edges!).
    let grain_px = floor(ctx.uv * ctx.res / max(ctx.px_scale * 2.0, 1.0));
    let g1 = fx_hash21(grain_px + vec2<f32>(f32(q_idx) * 37.3, 19.7));
    let g2 = fx_hash21(floor(grain_px * 0.5) + vec2<f32>(71.1, f32(q_idx) * 23.9));
    let silk_grain = (g1 * 0.65 + g2 * 0.35) - 0.5;

    // Evenly distributed 4-band silkscreen tone across full 0..1 range (s0<0.167, s1<0.50, s2<0.833, s3).
    let base_l = mix(raw_l, cinfo.oklab.x, 0.22) + sky_pop;
    let local_boost = clamp(nb.local_contrast * 0.36, -0.16, 0.18);
    // Subtle hue-contrast nudge separates saturated colorful shapes from neutral skies cleanly.
    let chroma_sep = -cinfo.chroma * 0.14 * fx_sstep(0.38, 0.82, base_l) + cinfo.chroma * 0.10 * (1.0 - fx_sstep(0.18, 0.45, base_l));
    let raw_tone = clamp(base_l + local_boost + chroma_sep, 0.0, 1.0);
    let tone = mix(raw_tone, fx_sstep(0.04, 0.96, raw_tone), mix(0.85, 0.25, dark_w));

    // Razor-crisp flat silkscreen layer separation (`edge_soft` 0.045 -> 0.010, zero noisy salt-and-pepper edges!).
    let edge_soft = mix(0.048, 0.010, ctx.param_a);
    var col = warhol_palette_sample(q_idx, tone, edge_soft, hue_angle);

    // Bold jet-black keyplate registration outlines + deep shadow anchor (keeps dark buildings crisp s0).
    let ink_strength = mix(0.72, 0.99, ctx.param_b);
    let contour = fx_sstep(0.042, 0.112, nb.edge) * (0.68 + 0.32 * nb.coherence);
    let key_shadow = 1.0 - fx_sstep(0.03, 0.11, raw_tone);
    let ink_col = warhol_ink_color(q_idx, hue_angle);
    col = mix(col, ink_col, clamp(max(contour * ink_strength, key_shadow * 0.94), 0.0, 0.97));

    // Cohesive dry silkscreen mesh tooth over flat ink fills.
    col = clamp(col * (1.0 + silk_grain * 0.045), vec3<f32>(0.0), vec3<f32>(1.0));

    // Archival paper border via `fx_paper_substrate` + crisp dark keyline.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.96, 0.94, 0.89), 0.40);
    let keyline = fx_sstep(border_px - 1.2, border_px - 0.2, edge_px) * (1.0 - fx_sstep(border_px + 0.2, border_px + 1.4, edge_px));
    let inside = fx_sstep(border_px - 0.6, border_px + 0.6, edge_px);
    var out_col = mix(paper, col, inside);
    out_col = mix(out_col, ink_col, keyline * 0.82);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
