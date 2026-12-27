// MIT - Rastra v2.3.0 FX Mode 41: `led_matrix`
// Crisp square LED panel matrix with matte PCB/bezel housing, recessed circular lens aperture,
// glowing RGB phosphor sub-diode triplets, soft radial bloom halo, perceptual shadow lift,
// and image-aware scanline refresh shimmer & brightness-driven diode pulse.

fn fx_led_cell_color(center_uv: vec2<f32>, cell_uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    let d = cell_uv * 0.28;
    let c0 = fx_sample_rgb(center_uv, chroma);
    let c1 = fx_sample_rgb(center_uv + vec2<f32>(-d.x, -d.y), chroma);
    let c2 = fx_sample_rgb(center_uv + vec2<f32>(d.x, -d.y), chroma);
    let c3 = fx_sample_rgb(center_uv + vec2<f32>(-d.x, d.y), chroma);
    let c4 = fx_sample_rgb(center_uv + vec2<f32>(d.x, d.y), chroma);
    let avg = (c0 * 2.0 + c1 + c2 + c3 + c4) * 0.16666667;
    let peak = max(c0, max(max(c1, c2), max(c3, c4)));
    // Preserve crisp pinpoint lights (stars, windows) while anti-aliasing edges.
    return mix(avg, peak, 0.28);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Square LED module pitch driven by density, scale, and physical resolution.
    let cell = max(6.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let cell_uv = vec2<f32>(cell, cell) / ctx.res;
    let grid_pos = ctx.uv * ctx.res / cell;
    let cid = floor(grid_pos);
    let local = (grid_pos - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // Sample cell RGB + cardinal neighbors for optical bloom bleed across bezels.
    let src = fx_led_cell_color(center_uv, cell_uv, ctx.chroma);
    let n_l = fx_sample(center_uv - vec2<f32>(cell_uv.x, 0.0));
    let n_r = fx_sample(center_uv + vec2<f32>(cell_uv.x, 0.0));
    let n_u = fx_sample(center_uv - vec2<f32>(0.0, cell_uv.y));
    let n_d = fx_sample(center_uv + vec2<f32>(0.0, cell_uv.y));
    let neigh_avg = (n_l + n_r + n_u + n_d) * 0.25;

    let lum_raw = clamp(fx_luma(src), 0.0, 1.0);
    let neigh_lum = clamp(fx_luma(neigh_avg), 0.0, 1.0);
    let local_peak = fx_sstep(0.01, 0.22, max(lum_raw - neigh_lum, 0.0));
    let vivid = clamp(max(src.r, max(src.g, src.b)) - min(src.r, min(src.g, src.b)), 0.0, 1.0);
    let saliency = clamp(fx_sstep(0.18, 0.85, lum_raw) * (0.45 + 0.55 * local_peak) + vivid * 0.35, 0.0, 1.0);

    // Perceptual shadow lift so dark photos stay legible with warm diode structure.
    let lifted_lum = fx_pow_safe(lum_raw, 0.74);
    let lift_gain = (lifted_lum + 0.045) / max(lum_raw + 0.045, 0.045);
    let lifted_rgb = clamp(src * mix(1.0, lift_gain, 0.72), vec3<f32>(0.0), vec3<f32>(1.35));
    let mono_rgb = ctx.tint * (0.08 + 1.08 * lifted_lum);
    var diode_rgb = mix(mono_rgb, lifted_rgb, ctx.color_mix);

    // Subtle saturation boost for crisp LED phosphor richness.
    let d_lum = fx_luma(diode_rgb);
    diode_rgb = max(mix(vec3<f32>(d_lum), diode_rgb, 1.18), vec3<f32>(0.0));

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    var pulse_gain = 1.0;
    var scan_boost = 0.0;
    var scan_glow = 0.0;
    var halo_pulse = 1.0;
    var pwm_rgb = vec3<f32>(1.0, 1.0, 1.0);
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let cell_hash = fx_hash21(cid + vec2<f32>(11.3, 27.9));
        let row_hash = fx_hash21(vec2<f32>(cid.y, 5.17));

        // Multiplexed LED refresh scanline wave traveling smoothly down the matrix.
        let scan_pos = fract(cid.y * 0.032 - phase * 0.29);
        let scan_d = min(scan_pos, 1.0 - scan_pos) * 3.4;
        let scan_band = exp(-(scan_d * scan_d));
        let row_shimmer = 0.5 + 0.5 * sin(cid.y * 0.45 - phase * 2.1 + row_hash * FX_TAU);

        // Brightness-driven diode pulse traveling smoothly across bright/salient cells.
        let wave = sin((cid.x * 0.12 + cid.y * 0.09) - phase * 1.85 + cell_hash * 2.2);
        let shimmer = sin(phase * 2.75 + cell_hash * FX_TAU);
        let active_weight = 0.48 + 0.52 * saliency;

        pulse_gain = 1.0 + ctx.motion * active_weight * (wave * 0.36 + shimmer * 0.18);
        scan_boost = ctx.motion * (scan_band * 0.55 + row_shimmer * 0.16) * (0.38 + 0.62 * lifted_lum);
        scan_glow = ctx.motion * scan_band * 0.085 * (0.35 + 0.65 * lifted_lum);
        halo_pulse = 1.0 + ctx.motion * (0.45 * scan_band + 0.28 * max(wave, 0.0)) * active_weight;

        // Subtle RGB PWM multiplexing phase ripple across sub-diodes.
        let pwm_ph = phase * 3.3 + cid.y * 0.27 + cell_hash * FX_TAU;
        let pwm_amp = 0.12 * ctx.motion * active_weight;
        pwm_rgb = vec3<f32>(
            1.0 + pwm_amp * sin(pwm_ph),
            1.0 + pwm_amp * sin(pwm_ph + 2.0943951),
            1.0 + pwm_amp * sin(pwm_ph + 4.1887902)
        );
    }

    diode_rgb = max(
        diode_rgb * pwm_rgb * pulse_gain + diode_rgb * scan_boost + (ctx.tint * 0.35 + diode_rgb * 0.65) * scan_glow,
        vec3<f32>(0.0)
    );

    // Physical LED module geometry (anti-aliased to pixel pitch).
    let aa = clamp(1.15 / max(cell, 4.0), 0.015, 0.12);
    let r = length(local);
    let sq_dist = max(abs(local.x), abs(local.y));

    // Dark matte PCB & square module housing with subtle seam and recessed bezel bevel.
    let seam_mask = 1.0 - fx_sstep(0.455 - aa, 0.485 + aa, sq_dist);
    let lens_r = mix(0.32, 0.42, ctx.param_a);
    let aperture_mask = 1.0 - fx_sstep(lens_r - aa, lens_r + aa, r);
    let rim_ring = fx_sstep(lens_r - aa * 1.4, lens_r + aa * 0.5, r)
        * (1.0 - fx_sstep(lens_r + 0.02, lens_r + 0.085, r));

    // Subtle directional top-left catch-light on matte bezel lip.
    let dir_n = fx_norm_safe(local, vec2<f32>(0.0, -1.0));
    let bevel_spec = max(dot(dir_n, vec2<f32>(-0.7071, -0.7071)), 0.0);
    let pcb_gap = vec3<f32>(0.016, 0.018, 0.023);
    let bezel_matte = vec3<f32>(0.044, 0.048, 0.056)
        + vec3<f32>(0.024, 0.026, 0.032) * bevel_spec * rim_ring;
    let housing = mix(pcb_gap, bezel_matte, seam_mask);

    // Recessed lens cavity with subtle warm standby phosphor glow so dark cells stay readable.
    let standby_warm = vec3<f32>(0.068, 0.052, 0.042) * (1.0 - lifted_lum * 0.65);
    let cavity_bg = vec3<f32>(0.024, 0.022, 0.026) + standby_warm * (1.0 - fx_sstep(0.0, lens_r, r));

    // RGB sub-diode phosphor triplets arranged in a tight triangular delta inside the circular lens.
    let triad_scale = lens_r * 0.44;
    let p_r = vec2<f32>(-0.8660254, 0.5) * triad_scale;
    let p_g = vec2<f32>(0.0, -1.0) * triad_scale;
    let p_b = vec2<f32>(0.8660254, 0.5) * triad_scale;

    let sub_sigma2 = max(lens_r * lens_r * 0.135, 0.004);
    let d_r = local - p_r;
    let d_g = local - p_g;
    let d_b = local - p_b;
    let sub_r = exp(-dot(d_r, d_r) / sub_sigma2);
    let sub_g = exp(-dot(d_g, d_g) / sub_sigma2);
    let sub_b = exp(-dot(d_b, d_b) / sub_sigma2);

    // Crisp sub-diode phosphor emission weighted by each channel's energy.
    let phosphor_triad = vec3<f32>(
        diode_rgb.r * (0.28 + 1.38 * sub_r),
        diode_rgb.g * (0.28 + 1.38 * sub_g),
        diode_rgb.b * (0.28 + 1.38 * sub_b)
    );

    // Cohesive luminous circular core dome for smooth tonal legibility.
    let core_falloff = exp(-(r * r) / max(lens_r * lens_r * 0.58, 0.01));
    let core_dome = diode_rgb * (0.38 + 1.15 * core_falloff);

    // Blend between unified luminous diode and explicit RGB phosphor triplets (param_b).
    let triad_mix = mix(0.28, 0.82, ctx.param_b);
    let diode_emit = mix(core_dome, phosphor_triad, triad_mix);

    // Tiny acrylic lens specular glint on top-left of the dome.
    let glint_d = local - vec2<f32>(-0.32, -0.34) * lens_r;
    let lens_glint = exp(-dot(glint_d, glint_d) / max(lens_r * lens_r * 0.045, 0.0015))
        * (0.08 + 0.14 * lifted_lum);

    let inside_lens = cavity_bg + diode_emit + vec3<f32>(lens_glint);
    var col = mix(housing, inside_lens, aperture_mask);

    // Soft radial bloom halo spilling across bezel and neighboring cells (param_c).
    let bloom_strength = mix(0.22, 0.62, ctx.param_c) * halo_pulse;
    let halo_sigma2 = mix(0.14, 0.28, ctx.param_c);
    let self_halo = exp(-(r * r) / halo_sigma2) * (0.45 + 0.55 * (1.0 - aperture_mask * 0.5));
    let bleed_halo = exp(-(r * r) / 0.42) * 0.22;

    // Subtle warm glow floor on halo so dark areas maintain tactile LED depth.
    let halo_col = diode_rgb * self_halo * bloom_strength
        + neigh_avg * bleed_halo * bloom_strength * (0.55 + 0.45 * neigh_lum);

    col = col + halo_col;
    return fx_soft_shoulder(col);
}
