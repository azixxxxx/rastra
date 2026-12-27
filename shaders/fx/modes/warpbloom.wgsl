// MIT - Rastra v2.3.0 FX Mode 74: `warpbloom` (Hypnotic Liquid-Lens Warp & Chromatic Bloom)
// Smooth organic radial/harmonic ripple lens warping around bright focal areas and edges
// paired with a silky multi-ring wide-radius spectral bloom, subtle radial red/cyan prism
// fringe on the outer halo, sculptural shadow preservation, and soft shoulder rolloff.

fn wb_bloom_extract(c: vec3<f32>, thr: f32) -> vec3<f32> {
    let lum = fx_luma(c);
    let max_c = max(c.r, max(c.g, c.b));
    let min_c = min(c.r, min(c.g, c.b));
    let vivid = clamp(max_c - min_c, 0.0, 1.0);
    let lum_w = fx_sstep(thr, min(thr + 0.45, 0.98), lum);
    let sat_w = fx_sstep(0.28, 0.80, vivid) * fx_sstep(0.18, 0.65, lum);
    let weight = clamp(lum_w + sat_w * 0.48, 0.0, 1.30);
    let boosted = mix(c, c * (1.06 + 0.30 * vivid), 0.60);
    return boosted * weight;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let texel = vec2<f32>(1.0, 1.0) / ctx.res;
    let m = ctx.motion;
    let is_anim = m > 0.0001;
    let phase = fx_motion_phase(m, ctx.speed);

    // Image-aware highlight saliency and local edge structure.
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let hi_sal = fx_highlight_saliency(ctx.uv, ctx.res);

    // Aspect-corrected radial coordinates and smooth border guard to prevent frame tearing.
    let centered = ctx.uv - vec2<f32>(0.5, 0.5);
    let p_aspect = vec2<f32>(centered.x * aspect, centered.y);
    let r = length(p_aspect);
    let r_dir = fx_norm_safe(p_aspect, vec2<f32>(1.0, 0.0));
    let t_dir = vec2<f32>(-r_dir.y, r_dir.x);
    let angle = fx_atan2_safe(p_aspect.y, p_aspect.x);

    let bx = fx_sstep(0.0, 0.11, ctx.uv.x) * fx_sstep(0.0, 0.11, 1.0 - ctx.uv.x);
    let by = fx_sstep(0.0, 0.11, ctx.uv.y) * fx_sstep(0.0, 0.11, 1.0 - ctx.uv.y);
    let border_guard = bx * by;

    // Parameter mapping:
    // param_a: liquid-lens warp amplitude
    // param_b: wide-radius spectral bloom intensity & reach
    // param_c: outer halo red/cyan prism fringe & optical dispersion
    let warp_amp = (0.009 + 0.019 * ctx.param_a) * clamp(0.75 + 0.35 * ctx.scale, 0.5, 1.8);
    let bloom_gain = 0.68 + 0.82 * ctx.param_b;
    let prism_amt = 0.42 + 0.72 * ctx.param_c + 0.40 * ctx.chroma;
    let freq = clamp(9.5 + ctx.density * 0.06, 8.5, 20.0) / max(ctx.scale, 0.40);

    // Outward-pulsing concentric harmonic liquid ripples (100% bit-exact static when motion == 0.0).
    let ripple_phase = select(0.0, phase * 2.20, is_anim);
    let swirl_phase = select(0.0, phase * 1.10, is_anim);
    let pulse_env = 1.0 + select(0.0, 0.36 * sin(phase * 1.70 - r * 3.8) * m, is_anim);

    let wave_primary = sin(r * freq - ripple_phase);
    let wave_harmonic = cos(r * freq * 1.55 + angle * 2.0 - swirl_phase) * 0.40;
    let radial_env = fx_sstep(0.03, 0.24, r) * (1.0 - 0.18 * fx_sstep(0.68, 1.08, r));

    // Smooth low-frequency liquid-glass curl field gently amplified around bright focal areas.
    let curl_coord = p_aspect * (2.2 / max(ctx.scale, 0.45)) + vec2<f32>(
        select(0.0, cos(phase * 0.52) * 0.40 * m, is_anim),
        select(0.0, sin(phase * 0.46) * 0.40 * m, is_anim)
    );
    let curl_v = fx_curl2(curl_coord);
    let focal_weight = (0.48 + 0.68 * hi_sal + 0.30 * nb.coherence) * pulse_env;

    let disp_aspect = (
        r_dir * ((wave_primary + wave_harmonic) * radial_env * 0.82)
        + t_dir * (cos(r * freq * 0.80 - ripple_phase * 0.75) * radial_env * 0.26)
        + curl_v * (0.30 * focal_weight)
    ) * (warp_amp * border_guard);

    let disp_uv = vec2<f32>(disp_aspect.x / aspect, disp_aspect.y);
    let warped_uv = clamp(ctx.uv + disp_uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    // Subtle optical lens chromatic dispersion on warped core (crisp center, gentle edge prism).
    let radial_uv = vec2<f32>(r_dir.x / aspect, r_dir.y);
    let lens_disp = (radial_uv * (0.0010 + 0.0028 * r * r) + disp_uv * 0.18) * prism_amt * border_guard;
    let core_r = fx_sample(warped_uv + lens_disp).r;
    let core_g = fx_sample(warped_uv).g;
    let core_b = fx_sample(warped_uv - lens_disp).b;
    let warped_rgb = vec3<f32>(core_r, core_g, core_b);
    let warped_luma = fx_luma(warped_rgb);

    // Sculptural shadow preservation: keep dark regions deep and clean so bloom glows like cinema optics.
    let shadow_sculpt = mix(0.84, 1.03, fx_sstep(0.05, 0.46, warped_luma));
    let base_col = warped_rgb * shadow_sculpt;

    // Silky 32-tap Golden-Angle Vogel disk multi-ring bloom with spatial IGN phase jitter
    // (100% static when motion == 0.0; breathes smoothly in sync with highlights when motion > 0.0).
    let bloom_breath = 1.0 + select(
        0.0,
        (0.30 * sin(phase * 1.85 - r * 3.0) + 0.14 * cos(phase * 2.75 + angle)) * m * (0.50 + 0.50 * hi_sal),
        is_anim
    );
    let max_rad_px = (22.0 + 14.0 * ctx.param_b) * ctx.px_scale * (0.92 + 0.16 * bloom_breath);
    let bloom_thr = clamp(0.35 - 0.11 * ctx.param_b, 0.18, 0.46);

    let px = ctx.uv * ctx.res;
    let jitter_a = fx_ign(px) * FX_TAU;
    let jitter_r = (fx_ign(px + vec2<f32>(23.0, 41.0)) - 0.5) * 0.40;
    let rot_anim = select(0.0, phase * 0.28 * m, is_anim);
    let golden_angle = 2.39996323;

    var inner_acc = vec3<f32>(0.0, 0.0, 0.0);
    var inner_w = 0.0;
    var outer_acc = vec3<f32>(0.0, 0.0, 0.0);
    var outer_w = 0.0;

    // Radial red/cyan prism shift for the outer bloom halo.
    let prism_dir = radial_uv * (texel.x * 13.5 * ctx.px_scale * prism_amt * (0.38 + 0.90 * r));

    for (var i = 0; i < 32; i = i + 1) {
        let fi = f32(i);
        let frac = clamp((fi + 0.5 + jitter_r) / 32.0, 0.015, 1.0);
        let rad_norm = sqrt(frac);
        let rad_px = rad_norm * max_rad_px;
        let ang = fi * golden_angle + jitter_a + rot_anim;
        let dir = vec2<f32>(cos(ang), sin(ang));
        let tap_uv = warped_uv + dir * (texel * rad_px);

        let gauss_w = exp(-rad_norm * rad_norm * 2.35);
        if (i < 10) {
            let s = wb_bloom_extract(fx_sample(tap_uv), bloom_thr);
            inner_acc = inner_acc + s * gauss_w;
            inner_w = inner_w + gauss_w;
        } else {
            let f_shift = prism_dir * rad_norm + dir * (texel * rad_px * 0.12 * prism_amt);
            let sr = fx_sample(tap_uv + f_shift).r;
            let sg = fx_sample(tap_uv).g;
            let sb = fx_sample(tap_uv - f_shift).b;
            let s = wb_bloom_extract(vec3<f32>(sr, sg, sb), bloom_thr * 0.90);
            outer_acc = outer_acc + s * gauss_w;
            outer_w = outer_w + gauss_w;
        }
    }

    let inner_bloom = inner_acc / max(inner_w, 1e-4);
    let outer_bloom = outer_acc / max(outer_w, 1e-4);

    // Subtle red/cyan spectral split on the wide outer halo.
    let outer_prism = vec3<f32>(
        outer_bloom.r * (1.12 + 0.16 * prism_amt),
        outer_bloom.g * 0.98,
        outer_bloom.b * (1.10 + 0.16 * prism_amt)
    );
    let spectral_bloom = (inner_bloom * 0.64 + outer_prism * 0.92) * (bloom_gain * bloom_breath);

    // Subtle liquid-caustic shimmer along bright highlight edges.
    let caustic_wave = 0.5 + 0.5 * sin(r * freq * 1.25 - ripple_phase * 1.10 + angle);
    let edge_caustic = nb.edge * (0.28 + 0.72 * hi_sal) * (0.20 + 0.28 * caustic_wave) * (0.55 + 0.45 * ctx.param_a);
    let caustic_tint = mix(warped_rgb, vec3<f32>(1.0, 0.95, 0.90), 0.32);

    // Respect color_mix & tint via perceptual Oklab blend.
    let mono_col = ctx.tint * (0.08 + 0.95 * warped_luma);
    let graded_base = fx_mix_oklab(mono_col, base_col, ctx.color_mix);
    let graded_bloom = mix(ctx.tint * fx_luma(spectral_bloom) * 1.25, spectral_bloom, 0.35 + 0.65 * ctx.color_mix);

    let combined = graded_base + graded_bloom + caustic_tint * edge_caustic;
    return fx_soft_shoulder(combined);
}
