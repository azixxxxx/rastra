// MIT - Rastra v2.4.0 FX Mode 41: `led_matrix` (Razor-Sharp Physical SMD LED Matrix)
// Pure jet-black matte PCB pitch spacing (zero milky bright-sky haze!), crisp 1-pixel
// circular SMD lens apertures, authentic RGB sub-diode mask, glass dome catchlight,
// and peak-contrast-only optical bloom with multiplexed refresh scan when motion > 0.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(7.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let cell_uv = vec2<f32>(cell, cell) / ctx.res;
    let grid_pos = ctx.uv * ctx.res / cell;
    let cid = floor(grid_pos);
    let local = (grid_pos - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap LED stencil (center chroma + 4 cardinal LED neighbors for local mean & isolated peak bloom).
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let n_l = fx_sample(clamp(center_uv - vec2<f32>(cell_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_r = fx_sample(clamp(center_uv + vec2<f32>(cell_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_u = fx_sample(clamp(center_uv - vec2<f32>(0.0, cell_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_d = fx_sample(clamp(center_uv + vec2<f32>(0.0, cell_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(src);
    let raw_peak = max(src.r, max(src.g, src.b));
    let local_mean = clamp(l0 * 0.36 + (fx_luma(n_l) + fx_luma(n_r) + fx_luma(n_u) + fx_luma(n_d)) * 0.16, 0.0, 1.0);

    // Preserve pure unlit jet-black diodes on black backdrops (zero purple noise halo).
    let dark_gate = fx_sstep(0.045, 0.18, raw_peak);
    let exp_src = mix(src * 0.85, fx_adaptive_exposure(src, local_mean), dark_gate * 0.78);

    let peak = max(exp_src.r, max(exp_src.g, exp_src.b));
    let l_exp = fx_luma(exp_src);
    let diode_gate = fx_sstep(0.055, 0.22, max(raw_peak, l0 * 1.08));

    // Crisp vivid LED color (slight saturation boost for physical diode purity).
    let amber_warm = vec3<f32>(1.0, 0.66, 0.20);
    let tint_use = mix(amber_warm, ctx.tint, 0.48);
    let mono_rgb = tint_use * (0.14 + 1.12 * peak);
    let sat_src = max(mix(vec3<f32>(l_exp), exp_src, 1.24), vec3<f32>(0.0));
    var diode_rgb = mix(mono_rgb, sat_src, ctx.color_mix) * diode_gate;

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    var pulse_gain = 1.0;
    var scan_boost = 0.0;
    var halo_pulse = 1.0;
    var pwm_rgb = vec3<f32>(1.0, 1.0, 1.0);
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let cell_hash = fx_hash21(cid + vec2<f32>(11.3, 27.9));
        let row_hash = fx_hash21(vec2<f32>(cid.y, 5.17));

        let scan_pos = fract(cid.y * 0.032 - phase * 0.30);
        let scan_d = min(scan_pos, 1.0 - scan_pos) * 3.4;
        let scan_band = exp(-(scan_d * scan_d));
        let row_shimmer = 0.5 + 0.5 * sin(cid.y * 0.45 - phase * 2.2 + row_hash * FX_TAU);

        let wave = sin((cid.x * 0.12 + cid.y * 0.09) - phase * 1.9 + cell_hash * 2.2);
        let shimmer = sin(phase * 2.8 + cell_hash * FX_TAU);
        let act = (0.42 + 0.58 * peak) * diode_gate;

        pulse_gain = 1.0 + ctx.motion * act * (wave * 0.38 + shimmer * 0.20);
        scan_boost = ctx.motion * (scan_band * 0.62 + row_shimmer * 0.18) * peak * diode_gate;
        halo_pulse = 1.0 + ctx.motion * (0.50 * scan_band + 0.32 * max(wave, 0.0)) * act;

        let pwm_ph = phase * 3.4 + cid.y * 0.27 + cell_hash * FX_TAU;
        let pwm_amp = 0.12 * ctx.motion * act;
        pwm_rgb = vec3<f32>(
            1.0 + pwm_amp * sin(pwm_ph),
            1.0 + pwm_amp * sin(pwm_ph + 2.0943951),
            1.0 + pwm_amp * sin(pwm_ph + 4.1887902)
        );
    }

    diode_rgb = max(diode_rgb * pwm_rgb * pulse_gain + diode_rgb * scan_boost, vec3<f32>(0.0));

    // Jet-black matte PCB housing & razor-sharp 1-pixel circular LED lens aperture.
    let aa = clamp(0.58 / max(cell, 4.0), 0.009, 0.062);
    let r = length(local);
    let sq_dist = max(abs(local.x), abs(local.y));

    let seam_mask = 1.0 - fx_sstep(0.455 - aa, 0.482 + aa, sq_dist);
    let lens_r = mix(0.29, 0.39, ctx.param_a);
    let aperture_mask = 1.0 - fx_sstep(lens_r - aa, lens_r + aa, r);
    // Crisp dark chamfer bezel ring framing each LED lens.
    let bezel_ring = (1.0 - fx_sstep(lens_r + 0.035 - aa, lens_r + 0.035 + aa, r)) * (1.0 - aperture_mask);

    let pcb_gap = vec3<f32>(0.006, 0.007, 0.010);
    let bezel_matte = vec3<f32>(0.016, 0.018, 0.022);
    let housing = mix(pcb_gap, bezel_matte, seam_mask) + vec3<f32>(0.018, 0.020, 0.026) * bezel_ring;

    // Crisp physical flat-topped LED emitter dome (zero soft bokeh fuzz!) + epoxy lens catchlight.
    let r_norm = clamp(r / max(lens_r, 0.05), 0.0, 1.0);
    let emitter_profile = 0.94 + 0.38 * (1.0 - r_norm * r_norm);
    let hot_center = 1.0 - fx_sstep(0.0, 0.62, r_norm);
    let hot_white = vec3<f32>(1.0, 0.97, 0.90);
    let emitter_col = mix(diode_rgb, hot_white, fx_sstep(0.60, 0.95, peak) * hot_center * 0.40);
    let dome_emit = emitter_col * emitter_profile;

    // Authentic crisp vertical RGB SMD sub-diode mask inside the circular aperture (param_c = MASK).
    let sub_x = clamp((local.x / max(lens_r, 0.05)) * 0.5 + 0.5, 0.0, 0.9999) * 3.0;
    let sub_i = floor(sub_x);
    let sub_f = fract(sub_x);
    let sub_aa = clamp(aa * 4.5, 0.04, 0.22);
    let sub_bar = fx_sstep(0.06, 0.06 + sub_aa, sub_f) * (1.0 - fx_sstep(0.94 - sub_aa, 0.94, sub_f));
    let sub_rgb_gate = vec3<f32>(
        select(0.24, 1.82, sub_i < 0.5),
        select(0.24, 1.82, sub_i >= 0.5 && sub_i < 1.5),
        select(0.24, 1.82, sub_i >= 1.5)
    ) * (0.32 + 0.68 * sub_bar);
    let triad_emit = dome_emit * sub_rgb_gate;

    // Tiny crisp top-left polycarbonate dome specular pinpoint (gives tactile physical LED craft).
    let gl_d = length(local - vec2<f32>(-0.28, -0.28) * lens_r);
    let lens_spec = (1.0 - fx_sstep(lens_r * 0.14 - aa, lens_r * 0.24 + aa, gl_d)) * (0.04 + 0.10 * diode_gate);

    let mask_amt = mix(0.12, 0.78, ctx.param_c);
    let diode_emit = mix(dome_emit, triad_emit, mask_amt) + vec3<f32>(lens_spec);
    let unlit_cavity = vec3<f32>(0.010, 0.011, 0.014);
    var col = mix(housing, unlit_cavity + diode_emit, aperture_mask);

    // Strictly bounded, peak-gated micro-bloom (param_b = BLOOM) that NEVER fogs uniform bright skies!
    let bloom_gain = mix(0.06, 0.42, ctx.param_b) * halo_pulse;
    let d_bezel = max(r - lens_r, 0.0);
    let tight_rim = exp(-(d_bezel * d_bezel) * 38.0) * (1.0 - aperture_mask);
    // Suppress diffuse fog on uniform bright plateaus while keeping sharp micro-glow around true peaks.
    let plateau_suppress = 1.0 - fx_sstep(0.52, 0.82, local_mean) * 0.78;
    let self_hi = fx_sstep(0.45, 0.94, peak) * plateau_suppress;
    let self_halo = diode_rgb * (self_hi * tight_rim * 0.55);

    // Neighbor bleed strictly for genuine isolated light peaks (bright > local_mean + 0.10).
    let pl = max(n_l.r, max(n_l.g, n_l.b));
    let pr = max(n_r.r, max(n_r.g, n_r.b));
    let pu = max(n_u.r, max(n_u.g, n_u.b));
    let pd = max(n_d.r, max(n_d.g, n_d.b));

    let dl = local + vec2<f32>(1.0, 0.0);
    let dr_n = local - vec2<f32>(1.0, 0.0);
    let du = local + vec2<f32>(0.0, 1.0);
    let dd = local - vec2<f32>(0.0, 1.0);

    let gl_n = fx_sstep(0.68, 0.96, pl) * fx_sstep(0.06, 0.24, pl - local_mean) * exp(-dot(dl, dl) * 5.2);
    let gr_n = fx_sstep(0.68, 0.96, pr) * fx_sstep(0.06, 0.24, pr - local_mean) * exp(-dot(dr_n, dr_n) * 5.2);
    let gu_n = fx_sstep(0.68, 0.96, pu) * fx_sstep(0.06, 0.24, pu - local_mean) * exp(-dot(du, du) * 5.2);
    let gd_n = fx_sstep(0.68, 0.96, pd) * fx_sstep(0.06, 0.24, pd - local_mean) * exp(-dot(dd, dd) * 5.2);
    let n_bloom = n_l * gl_n + n_r * gr_n + n_u * gu_n + n_d * gd_n;

    col = col + (self_halo + n_bloom * 0.42) * bloom_gain;
    return fx_soft_shoulder(col);
}
