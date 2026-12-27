// MIT - Rastra v2.3.0 FX Mode 52: `warhol`
// Andy Warhol 2x2 pop-art silkscreen grid with punchy flat ink layers, true jet-black
// keyplate shadows, `fx_adaptive_exposure` tonal mapping, `fx_paper_substrate` margin,
// and bit-exact static freeze (`9` mode taps static, `10` animated).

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
    // Deep jet-black Warhol keyplate anchor (`s0` luma < 0.035) + punchy flat pop-art layers.
    var s0 = vec3<f32>(0.018, 0.020, 0.055);
    var s1 = vec3<f32>(0.10, 0.28, 0.88);
    var s2 = vec3<f32>(0.96, 0.12, 0.56);
    var s3 = vec3<f32>(1.00, 0.94, 0.12);

    if (q_idx == 1) {
        // Q1: jet-obsidian / electric-teal / coral / warm-cream
        s0 = vec3<f32>(0.014, 0.032, 0.042);
        s1 = vec3<f32>(0.02, 0.74, 0.78);
        s2 = vec3<f32>(0.98, 0.32, 0.24);
        s3 = vec3<f32>(0.99, 0.96, 0.82);
    } else if (q_idx == 2) {
        // Q2: jet-plum / violet / blazing-orange / electric-mint
        s0 = vec3<f32>(0.032, 0.012, 0.048);
        s1 = vec3<f32>(0.46, 0.10, 0.58);
        s2 = vec3<f32>(1.00, 0.46, 0.06);
        s3 = vec3<f32>(0.44, 0.99, 0.72);
    } else if (q_idx == 3) {
        // Q3: jet-crimson / scarlet / canary-gold / cyan
        s0 = vec3<f32>(0.040, 0.010, 0.020);
        s1 = vec3<f32>(0.90, 0.08, 0.20);
        s2 = vec3<f32>(1.00, 0.80, 0.08);
        s3 = vec3<f32>(0.16, 0.95, 1.00);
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
    var ink = vec3<f32>(0.018, 0.020, 0.048);
    if (q_idx == 1) {
        ink = vec3<f32>(0.012, 0.032, 0.042);
    } else if (q_idx == 2) {
        ink = vec3<f32>(0.032, 0.012, 0.046);
    } else if (q_idx == 3) {
        ink = vec3<f32>(0.038, 0.010, 0.020);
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

    let exposed = fx_adaptive_exposure(src_col, nb.mean_luma);
    let cinfo = fx_color_info(exposed);

    // Spatial silkscreen mesh tooth (100% static when motion == 0.0).
    let grain_px = floor(ctx.uv * ctx.res / max(ctx.px_scale * 1.25, 1.0));
    let g1 = fx_hash21(grain_px + vec2<f32>(f32(q_idx) * 37.3, 19.7));
    let g2 = fx_hash21(floor(grain_px * 0.5) + vec2<f32>(71.1, f32(q_idx) * 23.9));
    let silk_grain = (g1 * 0.65 + g2 * 0.35) - 0.5;

    // Punchy flat screenprint tone curve separating darks, chromatic midtones, and bright highlights cleanly.
    let perc_l = cinfo.oklab.x;
    let local_boost = clamp(nb.local_contrast * 0.48, -0.20, 0.24);
    let chroma_sep = -cinfo.chroma * 0.18 * fx_sstep(0.45, 0.85, perc_l) + cinfo.chroma * 0.12 * (1.0 - fx_sstep(0.30, 0.65, perc_l));
    let raw_tone = clamp(perc_l * 0.98 + local_boost + chroma_sep + silk_grain * 0.025, 0.0, 1.0);
    let tone = fx_sstep(0.10, 0.94, raw_tone);

    // Crisp flat silkscreen layer separation (`edge_soft` 0.11 -> 0.025).
    let edge_soft = mix(0.11, 0.025, ctx.param_a);
    var col = warhol_palette_sample(q_idx, tone, edge_soft, hue_angle);

    // Bold black keyplate registration outlines + deep shadow reinforcement.
    let ink_strength = mix(0.68, 0.98, ctx.param_b);
    let contour = fx_sstep(0.036, 0.155, nb.edge) * (0.62 + 0.38 * nb.coherence);
    let key_shadow = 1.0 - fx_sstep(0.04, 0.18, raw_tone);
    let ink_col = warhol_ink_color(q_idx, hue_angle);
    col = mix(col, ink_col, clamp(max(contour * ink_strength, key_shadow * 0.92), 0.0, 0.96));

    // Dry silkscreen mesh bite.
    col = clamp(col * (1.0 + silk_grain * 0.055), vec3<f32>(0.0), vec3<f32>(1.0));

    // Archival paper border via `fx_paper_substrate` + crisp dark keyline.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.95, 0.93, 0.88), 0.45);
    let keyline = fx_sstep(border_px - 1.2, border_px - 0.2, edge_px) * (1.0 - fx_sstep(border_px + 0.2, border_px + 1.4, edge_px));
    let inside = fx_sstep(border_px - 0.6, border_px + 0.6, edge_px);
    var out_col = mix(paper, col, inside);
    out_col = mix(out_col, ink_col, keyline * 0.78);

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
