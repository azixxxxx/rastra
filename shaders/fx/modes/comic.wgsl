// MIT - Rastra v2.3.0 FX Mode 43: `comic` (Graphic-Novel Cel-Shading + Ben-Day Halftone + India-Ink Outlines)

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = ctx.uv * ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let nb = fx_neighborhood(ctx.uv, ctx.res);

    // 1. Edge-preserving 5-tap bilateral pre-smoothing for crisp cel-shaded fills
    let r_wide = 2.0 * ctx.px_scale * inv_res;
    let s0 = fx_sample(ctx.uv + vec2<f32>(r_wide.x, 0.0));
    let s1 = fx_sample(ctx.uv - vec2<f32>(r_wide.x, 0.0));
    let s2 = fx_sample(ctx.uv + vec2<f32>(0.0, r_wide.y));
    let s3 = fx_sample(ctx.uv - vec2<f32>(0.0, r_wide.y));

    let w0 = 1.0 / (1.0 + dot(s0 - ctx.rgb, s0 - ctx.rgb) * 36.0);
    let w1 = 1.0 / (1.0 + dot(s1 - ctx.rgb, s1 - ctx.rgb) * 36.0);
    let w2 = 1.0 / (1.0 + dot(s2 - ctx.rgb, s2 - ctx.rgb) * 36.0);
    let w3 = 1.0 / (1.0 + dot(s3 - ctx.rgb, s3 - ctx.rgb) * 36.0);
    let w_mean = 1.0 / (1.0 + dot(nb.mean_rgb - ctx.rgb, nb.mean_rgb - ctx.rgb) * 24.0);
    let w_sum = 1.4 + w0 + w1 + w2 + w3 + w_mean;
    let smooth_rgb = (ctx.rgb * 1.4 + s0 * w0 + s1 * w1 + s2 * w2 + s3 * w3 + nb.mean_rgb * w_mean) / w_sum;

    // Chromatic edge detection so vivid adjacent colors also get bold India-ink lines
    let gx_col = s0 - s1;
    let gy_col = s2 - s3;
    let chroma_edge = sqrt(max(dot(gx_col, gx_col) + dot(gy_col, gy_col), 0.0)) * 0.52;

    // 2. Smart motion phase (100% bit-exact static when ctx.motion == 0.0)
    let is_anim = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // 3. Perceptual Oklab cel-shading with vibrant hue preservation & lifted shadow floor
    let lab = fx_srgb_to_oklab(smooth_rgb);
    let bands = mix(4.0, 7.0, ctx.param_a);

    var anim_l_shift = 0.0;
    if (is_anim) {
        let diag_wave = sin(phase * 2.2 + (ctx.uv.x * 5.0 - ctx.uv.y * 3.5) * FX_PI);
        anim_l_shift = diag_wave * 0.032 * ctx.motion;
    }

    let l_in = clamp(lab.x + anim_l_shift, 0.0, 1.0);
    let l_scaled = l_in * bands;
    let l_floor = floor(l_scaled);
    let l_frac = l_scaled - l_floor;
    let l_step = l_floor + fx_sstep(0.39, 0.61, l_frac);
    let q_l_raw = l_step / bands;

    // Never crush dark shadows to dead black: lift deep shadows into rich comic ink tone
    let q_l = clamp(0.10 + q_l_raw * 0.88, 0.08, 0.98);

    // Boost chroma perceptually in midtones for vibrant graphic-novel pop
    let mid_chroma_env = fx_sstep(0.05, 0.28, q_l) * (1.0 - fx_sstep(0.84, 0.99, q_l) * 0.45);
    let sat_boost = mix(1.18, 1.48, ctx.param_c) * (0.85 + 0.30 * mid_chroma_env);
    let warm_hi = fx_sstep(0.68, 0.96, q_l) * 0.012;
    let cool_lo = (1.0 - fx_sstep(0.10, 0.44, q_l)) * 0.014;
    let cel_lab = vec3<f32>(
        q_l,
        lab.y * sat_boost + warm_hi * 0.4 - cool_lo * 0.2,
        lab.z * sat_boost + warm_hi - cool_lo
    );
    var cel_rgb = fx_oklab_to_srgb(cel_lab);

    // Duotone / monochrome comic print blend when color_mix < 1.0
    let ink_duo = mix(ctx.tint * 0.16, mix(ctx.tint, vec3<f32>(1.0, 0.98, 0.93), 0.72), q_l);
    cel_rgb = mix(ink_duo, cel_rgb, ctx.color_mix);

    // 4. 45-degree Ben-Day halftone dot screen in midtone shadows
    let dot_pitch = max(6.5 * ctx.px_scale, 9.2 * ctx.px_scale * ctx.scale);
    var dot_shift = vec2<f32>(0.0, 0.0);
    var dot_pulse = 0.0;
    if (is_anim) {
        dot_shift = vec2<f32>(phase * 2.1, phase * 1.15) * dot_pitch * 0.45 * ctx.motion;
        dot_pulse = sin(phase * 3.1 + (ctx.uv.x * 7.0 + ctx.uv.y * 5.0) * FX_PI) * 0.08 * ctx.motion;
    }
    let rot_px = vec2<f32>(px.x + px.y, px.y - px.x) * 0.70710678 + dot_shift;
    let cell_uv = fract(rot_px / dot_pitch) - vec2<f32>(0.5, 0.5);
    let dot_dist = length(cell_uv);
    let dot_aa = clamp(1.25 / dot_pitch, 0.035, 0.14);

    // Midtone shadow mask: strongest in shadows & lower midtones, fades cleanly in bright highlights
    let shadow_band = fx_sstep(0.06, 0.22, lab.x) * (1.0 - fx_sstep(0.56, 0.78, lab.x));
    let dot_rad = clamp((0.72 - lab.x) * 0.56 + dot_pulse, 0.06, 0.42);
    let dot_cov = (1.0 - fx_sstep(dot_rad - dot_aa, dot_rad + dot_aa, dot_dist)) * shadow_band;
    let dot_strength = mix(0.32, 0.62, ctx.param_b) * dot_cov;
    let benday_ink = vec3<f32>(0.07, 0.075, 0.125);
    cel_rgb = mix(cel_rgb, cel_rgb * 0.42 + benday_ink * 0.22, dot_strength);

    // Subtle warm paper Ben-Day highlight dots in upper midtones
    let hi_band = fx_sstep(0.58, 0.74, lab.x) * (1.0 - fx_sstep(0.84, 0.96, lab.x));
    let hi_cell = fract((rot_px + vec2<f32>(dot_pitch * 0.5, dot_pitch * 0.5)) / dot_pitch) - vec2<f32>(0.5, 0.5);
    let hi_rad = clamp((lab.x - 0.54) * 0.48 + dot_pulse * 0.6, 0.04, 0.30);
    let hi_dot = (1.0 - fx_sstep(hi_rad - dot_aa, hi_rad + dot_aa, length(hi_cell))) * hi_band;
    cel_rgb = mix(cel_rgb, vec3<f32>(1.0, 0.985, 0.94), hi_dot * mix(0.10, 0.26, ctx.param_b));

    // 5. Crisp warm-white specular comic highlights
    let hi_sal = fx_highlight_saliency(ctx.uv, ctx.res);
    let spec_score = nb.luma + hi_sal * 0.34 + max(nb.local_contrast, 0.0) * 0.40;
    let spec_mask = fx_sstep(0.76, 0.87, spec_score) * fx_sstep(0.58, 0.78, nb.luma);
    let warm_white = vec3<f32>(1.0, 0.988, 0.945);
    cel_rgb = mix(cel_rgb, warm_white, spec_mask * mix(0.62, 0.90, ctx.param_c));

    // 6. Bold anti-aliased India-ink outlines (Scharr luma edge + chromatic edge)
    let edge_mag = max(nb.edge * 1.65, chroma_edge * 0.92);
    let ink_lo = mix(0.115, 0.055, ctx.param_a);
    let ink_hi = ink_lo + 0.065;
    let outline = fx_sstep(ink_lo, ink_hi, edge_mag);
    let india_ink = vec3<f32>(0.032, 0.036, 0.054);

    var out_col = mix(cel_rgb, india_ink, outline * 0.94);

    // 7. Smart animated graphic speed-lines & ink energy ripples along salient outlines
    if (is_anim) {
        // Ink energy ripples traveling along high-saliency edges
        let along = dot(px, nb.tangent) * (0.045 / ctx.px_scale);
        let across = dot(px, nb.normal) * (0.14 / ctx.px_scale);
        let ink_ripple = 0.5 + 0.5 * sin(along - phase * 5.2 + sin(across + phase * 2.4));
        let edge_halo = fx_sstep(ink_lo * 0.45, ink_hi * 1.15, edge_mag) * (1.0 - outline * 0.55);
        let ripple_pop = fx_sstep(0.62, 0.94, ink_ripple) * edge_halo * (0.35 + 0.65 * nb.saliency) * ctx.motion;
        out_col = mix(out_col, warm_white, ripple_pop * 0.55);

        // Subtle graphic comic speed-lines radiating from image center in high-motion mode
        let centered = ctx.uv - vec2<f32>(0.5, 0.5);
        let rad = length(centered);
        let ang = fx_atan2_safe(centered.y, centered.x);
        let ray_id = floor((ang / FX_TAU + 0.5) * 96.0);
        let ray_h = fx_hash21(vec2<f32>(ray_id, 19.3));
        let ray_streak = sin(ang * 96.0 + ray_h * FX_TAU);
        let ray_pulse = 0.5 + 0.5 * sin(rad * 18.0 - phase * 6.5 + ray_h * FX_TAU);
        let periph = fx_sstep(0.28, 0.68, rad);
        let speed_line = fx_sstep(0.84, 0.97, ray_streak) * fx_sstep(0.45, 0.92, ray_pulse) * periph * ctx.motion;
        let line_col = mix(india_ink, warm_white, fx_sstep(0.42, 0.68, q_l));
        out_col = mix(out_col, line_col, speed_line * 0.34);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
