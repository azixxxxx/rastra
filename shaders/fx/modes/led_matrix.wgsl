// MIT - Rastra v2.3.0 FX Mode 41: `led_matrix` (Jet-Black PCB Incandescent LED Matrix)
// Deep pure black unlit PCB stage (0.015 bezel), glowing warm incandescent/source LED cores,
// optional RGB sub-diode triplets, tight cross-bezel bloom halo, and multiplexed refresh scan.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(7.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let cell_uv = vec2<f32>(cell, cell) / ctx.res;
    let grid_pos = ctx.uv * ctx.res / cell;
    let cid = floor(grid_pos);
    let local = (grid_pos - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap LED stencil (center chroma + 4 cardinal LED neighbors for local mean & cross-cell bloom).
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let n_l = fx_sample(clamp(center_uv - vec2<f32>(cell_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_r = fx_sample(clamp(center_uv + vec2<f32>(cell_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_u = fx_sample(clamp(center_uv - vec2<f32>(0.0, cell_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));
    let n_d = fx_sample(clamp(center_uv + vec2<f32>(0.0, cell_uv.y), vec2<f32>(0.0), vec2<f32>(1.0)));

    let l0 = fx_luma(src);
    let local_mean = clamp(l0 * 0.36 + (fx_luma(n_l) + fx_luma(n_r) + fx_luma(n_u) + fx_luma(n_d)) * 0.16, 0.0, 1.0);
    let exp_src = fx_adaptive_exposure(src, local_mean);

    let peak = max(exp_src.r, max(exp_src.g, exp_src.b));
    let l_exp = fx_luma(exp_src);
    // Clean black-stage diode gate: dark unlit voids stay pure jet-black PCB.
    let diode_gate = fx_sstep(0.045, 0.20, max(peak, l_exp * 1.1));

    // Warm incandescent amber/gold bias when mono, vivid luminous source color when color_mix high.
    let amber_warm = vec3<f32>(1.0, 0.64, 0.18);
    let tint_use = mix(amber_warm, ctx.tint, 0.45);
    let mono_rgb = tint_use * (0.15 + 1.15 * peak);
    let sat_src = max(mix(vec3<f32>(l_exp), exp_src, 1.24), vec3<f32>(0.0));
    let warm_src = mix(sat_src, sat_src * vec3<f32>(1.08, 0.94, 0.78), 0.24);
    var diode_rgb = mix(mono_rgb, warm_src, ctx.color_mix) * diode_gate;

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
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

    // Jet-black PCB housing & recessed circular LED lens aperture.
    let aa = clamp(1.10 / max(cell, 4.0), 0.015, 0.11);
    let r = length(local);
    let sq_dist = max(abs(local.x), abs(local.y));

    let seam_mask = 1.0 - fx_sstep(0.455 - aa, 0.485 + aa, sq_dist);
    let lens_r = mix(0.30, 0.40, ctx.param_a);
    let aperture_mask = 1.0 - fx_sstep(lens_r - aa, lens_r + aa, r);

    let pcb_gap = vec3<f32>(0.005, 0.006, 0.008);
    let bezel_matte = vec3<f32>(0.013, 0.014, 0.017);
    let housing = mix(pcb_gap, bezel_matte, seam_mask);

    // Hot incandescent diode core dome + optional RGB phosphor sub-triplets.
    let core_falloff = exp(-(r * r) / max(lens_r * lens_r * 0.48, 0.008));
    let hot_white = vec3<f32>(1.0, 0.94, 0.78);
    let hot_core = mix(diode_rgb, hot_white, fx_sstep(0.52, 0.94, peak) * core_falloff * 0.56);
    let core_dome = hot_core * (0.34 + 1.32 * core_falloff);

    let triad_scale = lens_r * 0.42;
    let sub_sigma2 = max(lens_r * lens_r * 0.14, 0.004);
    let dr = local - vec2<f32>(-0.8660254, 0.5) * triad_scale;
    let dg = local - vec2<f32>(0.0, -1.0) * triad_scale;
    let db = local - vec2<f32>(0.8660254, 0.5) * triad_scale;
    let phosphor_triad = vec3<f32>(
        diode_rgb.r * (0.26 + 1.44 * exp(-dot(dr, dr) / sub_sigma2)),
        diode_rgb.g * (0.26 + 1.44 * exp(-dot(dg, dg) / sub_sigma2)),
        diode_rgb.b * (0.26 + 1.44 * exp(-dot(db, db) / sub_sigma2))
    );

    let diode_emit = mix(core_dome, phosphor_triad, mix(0.14, 0.72, ctx.param_b));
    var col = mix(housing, vec3<f32>(0.009, 0.009, 0.012) + diode_emit, aperture_mask);

    // Tight incandescent optical bloom spilling across dark bezels from self & lit neighbors.
    let bloom_gain = mix(0.28, 0.68, ctx.param_c) * halo_pulse;
    let self_hi = fx_sstep(0.28, 0.88, peak);
    let self_halo = diode_rgb * (self_hi * exp(-(r * r) * 3.2) * (0.50 + 0.50 * (1.0 - aperture_mask * 0.6)));

    let pl = max(n_l.r, max(n_l.g, n_l.b));
    let pr = max(n_r.r, max(n_r.g, n_r.b));
    let pu = max(n_u.r, max(n_u.g, n_u.b));
    let pd = max(n_d.r, max(n_d.g, n_d.b));

    let dl = local + vec2<f32>(1.0, 0.0);
    let dr_n = local - vec2<f32>(1.0, 0.0);
    let du = local + vec2<f32>(0.0, 1.0);
    let dd = local - vec2<f32>(0.0, 1.0);

    let n_bloom = n_l * (fx_sstep(0.36, 0.90, pl) * exp(-dot(dl, dl) * 2.4))
                + n_r * (fx_sstep(0.36, 0.90, pr) * exp(-dot(dr_n, dr_n) * 2.4))
                + n_u * (fx_sstep(0.36, 0.90, pu) * exp(-dot(du, du) * 2.4))
                + n_d * (fx_sstep(0.36, 0.90, pd) * exp(-dot(dd, dd) * 2.4));

    let warm_n_bloom = mix(n_bloom, n_bloom * vec3<f32>(1.08, 0.92, 0.72), 0.30);
    col = col + (self_halo + warm_n_bloom * 0.65) * bloom_gain;
    return fx_soft_shoulder(col);
}
