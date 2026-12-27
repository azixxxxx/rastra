// MIT - Rastra v2.3.0 FX Mode 74: `warpbloom` (Radial-Warped Golden-Amber Spectral Light-Burst)
// Cut 93 -> 10 mode taps: 3 warped chromatic core taps + 7 progressive radial highlight-burst
// march taps strictly gated via `fx_bright_pass`, zero sinusoidal jelly ripples, deep shadows.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let m = ctx.motion;
    let is_anim = m > 0.0001;
    let phase = select(0.0, fx_motion_phase(m, ctx.speed), is_anim);

    // Sweeping focal center with gentle motion drift (100% static when motion == 0.0).
    let focus_shift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(phase * 0.65) * 0.06, sin(phase * 0.52) * 0.045) * m,
        is_anim
    );
    let centered = ctx.uv - (vec2<f32>(0.5, 0.5) + focus_shift);
    let p_aspect = vec2<f32>(centered.x * aspect, centered.y);
    let r = length(p_aspect);
    let r_dir = fx_norm_safe(p_aspect, vec2<f32>(1.0, 0.0));

    let bx = fx_sstep(0.0, 0.09, ctx.uv.x) * fx_sstep(0.0, 0.09, 1.0 - ctx.uv.x);
    let by = fx_sstep(0.0, 0.09, ctx.uv.y) * fx_sstep(0.0, 0.09, 1.0 - ctx.uv.y);
    let border_guard = bx * by;

    // Sculptural radial + low-frequency curl optical warp (preserves crisp inner focal disk).
    let warp_amp = (0.045 + 0.075 * ctx.param_a) * clamp(0.75 + 0.35 * ctx.scale, 0.5, 1.8);
    let pulse_env = 1.0 + select(0.0, 0.28 * sin(phase * 1.45 - r * 2.4) * m, is_anim);
    let r_env = fx_sstep(0.14, 0.88, r);
    let r_curve = r_env * r_env;

    let curl_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(phase * 0.48) * 0.38, sin(phase * 0.42) * 0.38) * m,
        is_anim
    );
    let curl_v = fx_curl2(p_aspect * (1.45 / max(ctx.scale, 0.45)) + curl_drift);

    let warp_aspect = (r_dir * (r_curve * 0.88) + curl_v * (0.24 * (0.35 + 0.65 * r_env))) * (warp_amp * pulse_env * border_guard);
    let warp_uv = vec2<f32>(warp_aspect.x / aspect, warp_aspect.y);
    let warped_uv = fx_mirror_uv(ctx.uv - warp_uv);

    // 3 warped chromatic core taps (crisp center, sweeping optical dispersion along warp vector).
    let prism_amt = 0.38 + 0.65 * ctx.param_c + 0.45 * ctx.chroma;
    let radial_uv = vec2<f32>(r_dir.x / aspect, r_dir.y);
    let lens_disp = (radial_uv * (0.0022 + 0.0095 * r_curve) + warp_uv * 0.22) * (prism_amt * border_guard);
    let core_r = fx_sample(fx_mirror_uv(warped_uv + lens_disp)).r;
    let core_g = fx_sample(warped_uv).g;
    let core_b = fx_sample(fx_mirror_uv(warped_uv - lens_disp)).b;
    let warped_rgb = vec3<f32>(core_r, core_g, core_b);
    let warped_luma = fx_luma(warped_rgb);

    // 7-tap progressive radial highlight-burst march strictly gated via fx_bright_pass (total = 10 mode taps!).
    let bloom_gain = (0.95 + 0.95 * ctx.param_b) * (1.0 + select(0.0, 0.25 * sin(phase * 1.65) * m, is_anim));
    let ray_len = (0.085 + 0.135 * ctx.param_b) * clamp(ctx.scale, 0.5, 1.8) * (0.45 + 0.85 * fx_sstep(0.05, 0.72, r));
    let march_dir = vec2<f32>(
        (r_dir.x * 0.82 + curl_v.x * 0.22) / aspect,
        r_dir.y * 0.82 + curl_v.y * 0.22
    );

    // Adaptive bright-pass threshold: dramatic bursts on dark scenes, clean highlight-only rays on bright scenes.
    let hi_scene = fx_sstep(0.46, 0.88, warped_luma);
    let thr = clamp(0.32 + 0.46 * hi_scene - 0.10 * ctx.param_b, 0.22, 0.84);
    let jitter = fx_ign(ctx.uv * ctx.res);

    let spec_near = mix(vec3<f32>(1.32, 0.86, 0.38), vec3<f32>(1.10, 0.96, 0.78), hi_scene * 0.65);
    let spec_mid = mix(vec3<f32>(1.20, 0.42, 0.20), vec3<f32>(1.08, 0.80, 0.62), hi_scene * 0.65);
    let spec_far = mix(vec3<f32>(0.76, 0.26, 0.96), vec3<f32>(0.84, 0.88, 1.05), hi_scene * 0.60);

    var burst_acc = vec3<f32>(0.0, 0.0, 0.0);
    var burst_wsum = 0.0;

    for (var i = 0; i < 7; i = i + 1) {
        let u = (f32(i) + 0.35 + 0.55 * jitter) / 7.0;
        let step_t = u * (0.45 + 0.75 * u);
        let tap_uv = fx_mirror_uv(warped_uv - march_dir * (ray_len * step_t));
        let tap_rgb = fx_sample(tap_uv);
        let peak = fx_bright_pass(tap_rgb, thr);

        let decay = exp(-u * 1.55);
        let ramp_a = mix(spec_near, spec_mid, fx_sstep(0.05, 0.58, u));
        let spectral = mix(ramp_a, spec_far, fx_sstep(0.52, 1.0, u));
        let tinted = mix(peak, peak * spectral, clamp(0.55 + 0.40 * ctx.param_c, 0.0, 0.95));

        burst_acc = burst_acc + tinted * decay;
        burst_wsum = burst_wsum + decay;
    }

    let burst_atten = 1.0 - 0.48 * hi_scene;
    let burst = (burst_acc / max(burst_wsum, 1e-4)) * (bloom_gain * burst_atten * (0.72 + 0.42 * fx_sstep(0.08, 0.65, r)));

    // Deep velvety shadow sculpting on dark scenes; crisp exposure preservation on bright scenes.
    let shadow_sculpt = mix(0.68, 0.98, fx_sstep(0.04, 0.52, warped_luma));
    let adapted = fx_adaptive_exposure(warped_rgb, warped_luma);
    let base_col = mix(warped_rgb * shadow_sculpt, mix(adapted, warped_rgb, 0.45), hi_scene);

    let mono_col = ctx.tint * (0.06 + 0.94 * warped_luma);
    let graded_base = fx_mix_oklab(mono_col, base_col, ctx.color_mix);
    let graded_burst = mix(ctx.tint * fx_luma(burst) * 1.25, burst, 0.35 + 0.65 * ctx.color_mix);

    return fx_soft_shoulder(graded_base + graded_burst);
}
