// MIT - Rastra v2.3.0 FX Mode 58: `lattice`
// Architectural interwoven diagonal metal-and-glass trellis with authentic over/under
// weave depth shading, cast crossing shadows, luminance/coherence strand modulation,
// and diagonal traveling light pulses when `ctx.motion > 0.0`.

fn fx_lattice_strand_color(
    base_rgb: vec3<f32>,
    tint: vec3<f32>,
    color_mix: f32,
    luma: f32,
    coherence: f32,
    s_norm: f32,
    height: f32,
    pulse: f32,
    param_b: f32
) -> vec3<f32> {
    let s_clamped = clamp(s_norm, -1.0, 1.0);
    let dome = sqrt(max(1.0 - s_clamped * s_clamped, 0.0));
    let ridge = fx_pow_safe(dome, 2.8);
    let bevel = clamp(0.62 + 0.38 * (-s_clamped * 0.55 + dome * 0.85), 0.22, 1.28);
    let weave_ao = 0.64 + 0.36 * (0.5 + 0.5 * height);

    // Metallic-glass body tinted by source photo and user tint
    let metal_tint = mix(tint * (0.36 + 0.78 * luma), base_rgb * (1.02 + 0.28 * param_b), color_mix);
    let glass_mix = clamp((0.06 + 0.22 * luma) + ridge * (0.08 + 0.22 * luma), 0.0, 0.55);
    let glass_core = mix(metal_tint, vec3<f32>(0.90, 0.95, 1.0), glass_mix);

    // Crisp rim reflection along strand edges + bright specular core sheen
    let rim = fx_sstep(0.68, 0.93, abs(s_clamped)) * (0.08 + 0.14 * luma + 0.16 * coherence);
    let sheen_strength = (0.10 + 0.36 * luma + 0.26 * coherence) * (0.65 + 0.70 * param_b);
    let sheen_col = mix(tint, vec3<f32>(1.0, 0.98, 0.95), 0.52);

    var col = glass_core * bevel * weave_ao;
    col = col + sheen_col * (ridge * sheen_strength + rim) * weave_ao;

    // Luminous traveling light pulse along the strand core
    let pulse_col = mix(tint, vec3<f32>(0.92, 0.97, 1.0), 0.42);
    col = col + pulse_col * pulse * (0.45 + 0.55 * dome);
    return col;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let cell_px = max(12.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density * 0.72, 12.0));
    let pitch = max(cell_px, 10.0);

    // Orthogonal +45 deg and -45 deg diagonal lattice coordinates
    let px = ctx.uv * ctx.res;
    let inv_sqrt2 = 0.70710678;
    let u = (px.x + px.y) * inv_sqrt2 / pitch;
    let v = (px.x - px.y) * inv_sqrt2 / pitch;

    let iu = floor(u + 0.5);
    let iv = floor(v + 0.5);
    let du = u - iu;
    let dv = v - iv;

    // Sample image at the nearest lattice crossing to anchor architectural color tone
    let cross_px = vec2<f32>(iu + iv, iu - iv) * (pitch * inv_sqrt2);
    let cross_uv = clamp(cross_px / ctx.res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let cross_rgb = fx_sample_rgb(cross_uv, ctx.chroma);
    let strand_rgb = mix(nb.rgb, cross_rgb, 0.25);
    let local_luma = clamp(mix(nb.luma, fx_luma(cross_rgb), 0.25), 0.0, 1.0);

    // Edge-tangent alignment so strands along strong contours swell and gleam
    let dir_a = vec2<f32>(inv_sqrt2, -inv_sqrt2);
    let dir_b = vec2<f32>(inv_sqrt2, inv_sqrt2);
    let align_a = abs(dot(nb.tangent, dir_a)) * nb.coherence;
    let align_b = abs(dot(nb.tangent, dir_b)) * nb.coherence;

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0
    var breath_a = 0.0;
    var breath_b = 0.0;
    var pulse_a = 0.0;
    var pulse_b = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let seed_a = fx_hash21(vec2<f32>(iu + 11.3, 3.7));
        let seed_b = fx_hash21(vec2<f32>(iv + 23.1, 7.9));

        // Subtle undulating strand-width breathing wave
        breath_a = sin(phase * 1.9 + v * 0.42 + seed_a * FX_TAU) * 0.048 * ctx.motion;
        breath_b = sin(phase * 1.9 - u * 0.42 + seed_b * FX_TAU) * 0.048 * ctx.motion;

        // Traveling luminous light pulses along the +45 and -45 woven strands
        let wave_a = 0.5 + 0.5 * sin(v * 0.72 - phase * 2.6 + seed_a * FX_TAU);
        let wave_b = 0.5 + 0.5 * sin(u * 0.72 + phase * 2.3 + seed_b * FX_TAU);
        let sharp_a = fx_pow_safe(wave_a, 4.0);
        let sharp_b = fx_pow_safe(wave_b, 4.0);
        let energy = 0.45 + 0.55 * local_luma + 0.35 * nb.coherence;
        pulse_a = sharp_a * energy * 0.85 * ctx.motion;
        pulse_b = sharp_b * energy * 0.85 * ctx.motion;
    }

    // Strand half-widths modulated by luminance, edge alignment, param_a, and breathing wave
    let width_bias = 0.76 + 0.48 * ctx.param_a;
    let base_w = (0.145 + 0.145 * sqrt(local_luma)) * width_bias;
    let w_a = clamp(base_w + 0.045 * align_a + breath_a, 0.10, 0.37);
    let w_b = clamp(base_w + 0.045 * align_b + breath_b, 0.10, 0.37);

    // Anti-aliased strand coverage
    let aa = clamp(1.35 / pitch, 0.015, 0.085);
    let cov_a = 1.0 - fx_sstep(w_a - aa, w_a + aa, abs(du));
    let cov_b = 1.0 - fx_sstep(w_b - aa, w_b + aa, abs(dv));

    // Authentic over/under weave parity and 3D undulation height
    let parity = (iu + iv) - 2.0 * floor((iu + iv) * 0.5);
    let a_over = parity < 0.5;
    let h_a = cos((v - iu) * FX_PI);
    let h_b = -cos((u - iv) * FX_PI);

    // Softly recessed tinted glass backdrop inside the diamond apertures
    let bg_base = mix(nb.mean_rgb, nb.rgb, 0.60);
    let bg_recess = bg_base * (0.28 + 0.24 * local_luma) + ctx.tint * (0.025 + 0.025 * (1.0 - local_luma));
    // Subtle diamond aperture vignette and cast shadow from both strands onto the recessed glass
    let sh_bg_a = 1.0 - fx_sstep(w_a * 0.75, w_a + 0.20, abs(du - 0.06));
    let sh_bg_b = 1.0 - fx_sstep(w_b * 0.75, w_b + 0.20, abs(dv - 0.06));
    let bg_shadow = 1.0 - clamp(max(sh_bg_a, sh_bg_b) * (0.52 + 0.20 * ctx.param_c), 0.0, 0.72);
    let backdrop = bg_recess * bg_shadow;

    // Shade both strands with cylindrical bevel, metallic sheen, and weave undulation
    let col_a = fx_lattice_strand_color(
        strand_rgb,
        ctx.tint,
        ctx.color_mix,
        local_luma,
        clamp(nb.coherence + align_a * 0.5, 0.0, 1.0),
        du / max(w_a, 0.02),
        h_a,
        pulse_a,
        ctx.param_b
    );
    let col_b = fx_lattice_strand_color(
        strand_rgb,
        ctx.tint,
        ctx.color_mix,
        local_luma,
        clamp(nb.coherence + align_b * 0.5, 0.0, 1.0),
        dv / max(w_b, 0.02),
        h_b,
        pulse_b,
        ctx.param_b
    );

    // Cast soft drop-shadow from the top strand onto the bottom strand at every crossing
    let shadow_strength = 0.58 + 0.24 * ctx.param_c;
    let cast_a_on_b = 1.0 - (1.0 - fx_sstep(w_a * 0.55, w_a + 0.20, abs(du - 0.05))) * shadow_strength;
    let cast_b_on_a = 1.0 - (1.0 - fx_sstep(w_b * 0.55, w_b + 0.20, abs(dv - 0.05))) * shadow_strength;

    // Composite bottom strand, then top strand over it with drop shadow
    var out_col = backdrop;
    if (a_over) {
        let b_shaded = col_b * cast_a_on_b;
        out_col = mix(out_col, b_shaded, cov_b);
        out_col = mix(out_col, col_a, cov_a);
    } else {
        let a_shaded = col_a * cast_b_on_a;
        out_col = mix(out_col, a_shaded, cov_a);
        out_col = mix(out_col, col_b, cov_b);
    }

    return clamp(fx_soft_shoulder(out_col), vec3<f32>(0.0), vec3<f32>(1.0));
}
