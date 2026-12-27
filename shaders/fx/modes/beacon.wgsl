// MIT - Rastra v2.3.0 FX Mode 84: `beacon`
// Iconic rotating optical radar / sonar phosphor beacon with exponential trailing decay,
// delicate concentric range reticles, hairline cardinal crosshairs, and fluorescent contour returns.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5);
    let r = length(p);
    let px_w = ctx.px_scale / max(ctx.res.y, 1.0);

    // Angle around center (clockwise in screen-Y-down coordinates).
    let theta = fx_atan2_safe(p.y, p.x);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let base_angle = -0.62;
    let sweep_angle = base_angle + phase * (0.95 + 0.55 * ctx.motion);

    // Angular lag behind the leading scan ray in [0, TAU).
    let raw_diff = sweep_angle - theta;
    let lag = raw_diff - floor(raw_diff / FX_TAU) * FX_TAU;

    // Leading scan ray geometry (pixel-accurate core + optical halo).
    let ray_dir = vec2<f32>(cos(sweep_angle), sin(sweep_angle));
    let along = dot(p, ray_dir);
    let perp = abs(p.x * (-ray_dir.y) + p.y * ray_dir.x);
    let forward_mask = fx_sstep(0.0, 0.016, along);
    let ray_core = (1.0 - fx_sstep(px_w * 0.55, px_w * 2.2, perp)) * forward_mask;
    let ray_halo = exp(-perp / max(px_w * 11.0, 0.0025)) * forward_mask;

    // Smooth exponential trailing phosphor decay behind the leading ray.
    let aa_rad = clamp(2.2 * ctx.px_scale / max(r * ctx.res.y, 14.0), 0.004, 0.09);
    let trail_edge = 1.0 - fx_sstep(FX_TAU - aa_rad * 2.4, FX_TAU, lag);
    let decay_k = mix(2.7, 1.15, ctx.param_a);
    let radial_atten = 1.0 - 0.24 * fx_sstep(0.35, 1.05, r);
    let trail = exp(-lag * decay_k) * trail_edge * radial_atten;
    let trail_persist = exp(-lag * (decay_k * 0.42)) * trail_edge * radial_atten;

    // Subtle expanding sonar ping ring active only when motion > 0.0.
    let ping_phase = fract(phase * 0.26);
    let ping_r = ping_phase * 0.92;
    let ping_fade = (1.0 - ping_phase) * fx_sstep(0.0, 0.08, ping_phase);
    let ping_ring = (1.0 - fx_sstep(px_w * 1.0, px_w * 5.0, abs(r - ping_r))) * ping_fade * ctx.motion;

    // Concentric range reticle rings, 30-degree ticks, hairline cardinal crosshairs, and center hub.
    let ring_step = mix(0.185, 0.115, ctx.param_c);
    let ring_idx = max(floor(r / ring_step + 0.5), 1.0);
    let ring_d = abs(r - ring_idx * ring_step);
    let ring_line = (1.0 - fx_sstep(px_w * 0.42, px_w * 1.45, ring_d)) * fx_sstep(0.045, 0.085, r);

    let tick_ang = abs(fract((theta / FX_TAU) * 12.0 + 0.5) - 0.5) * (FX_TAU / 12.0) * max(r, 0.01);
    let tick_band = 1.0 - fx_sstep(px_w * 2.8, px_w * 6.0, ring_d);
    let tick_mark = (1.0 - fx_sstep(px_w * 0.42, px_w * 1.35, tick_ang)) * tick_band * fx_sstep(0.09, 0.13, r);

    let axis_d = min(abs(p.x), abs(p.y));
    let crosshair = (1.0 - fx_sstep(px_w * 0.38, px_w * 1.28, axis_d)) * fx_sstep(0.026, 0.055, r);
    let hub_ring = 1.0 - fx_sstep(px_w * 0.48, px_w * 1.55, abs(r - 0.020));
    let hub_pip = 1.0 - fx_sstep(px_w * 1.1, px_w * 2.8, r);
    let reticle = clamp(ring_line * 0.80 + tick_mark * 0.65 + crosshair * 0.68 + hub_ring * 0.90, 0.0, 1.0);

    // Image-aware contour & bright-object radar return extraction.
    let contour = clamp(fx_sstep(0.016, 0.135, nb.edge) * (0.52 + 0.48 * nb.coherence), 0.0, 1.0);
    let bright_obj = clamp(fx_sstep(0.42, 0.90, nb.luma) * 0.60 + nb.saliency * 0.78, 0.0, 1.0);
    let local_pop = fx_sstep(0.01, 0.14, max(nb.local_contrast, 0.0));
    let radar_return = clamp(contour * 0.88 + bright_obj * 0.58 + local_pop * 0.32, 0.0, 1.0);

    // Phosphor-emerald / cyan / source-tinted fluorescence palette.
    let phos_emerald = vec3<f32>(0.14, 0.96, 0.60);
    let phos_cyan = vec3<f32>(0.22, 0.94, 0.98);
    let phos_hot = vec3<f32>(0.80, 1.00, 0.92);
    let src_vivid = clamp(mix(vec3<f32>(ctx.luma), ctx.rgb, 1.28) * 1.12, vec3<f32>(0.0), vec3<f32>(1.0));
    let beam_tint = mix(
        mix(phos_emerald, phos_cyan, 0.32),
        clamp(src_vivid * 0.58 + phos_emerald * 0.56, vec3<f32>(0.0), vec3<f32>(1.0)),
        ctx.color_mix * 0.58
    );
    let contour_tint = mix(
        mix(phos_emerald, phos_cyan, 0.52),
        clamp(src_vivid * 0.68 + phos_cyan * 0.48, vec3<f32>(0.0), vec3<f32>(1.0)),
        ctx.color_mix * 0.62
    );

    // Rich readable dark-graded scene (~38-48% adaptive lifted base so wallpaper stays legible).
    let dark_floor = vec3<f32>(0.035, 0.085, 0.080);
    let graded_src = mix(
        vec3<f32>(nb.luma) * vec3<f32>(0.54, 0.94, 0.80),
        ctx.rgb * vec3<f32>(0.76, 0.98, 0.90),
        0.38 + 0.52 * ctx.color_mix
    );
    let adaptive_gain = 0.40 + 0.10 * fx_sstep(0.14, 0.84, nb.luma);
    let base_scene = dark_floor + graded_src * adaptive_gain;

    // Beam-illuminated scene revival inside the sweep wedge.
    let lit_scene = mix(
        ctx.rgb * vec3<f32>(0.84, 1.06, 0.98) + beam_tint * 0.14,
        src_vivid * 0.92 + beam_tint * 0.22,
        0.45
    );
    let glow_gain = 0.72 + 0.58 * ctx.param_b;

    var col = mix(base_scene, lit_scene, clamp(trail * 0.72, 0.0, 1.0));

    // Volumetric phosphor sweep wash.
    col = col + beam_tint * (trail * 0.28 * glow_gain);

    // Fluorescent contour & bright-object returns (ambient etch + trailing persistence + hot ray hit).
    let contour_energy = (0.08 + trail_persist * 0.68 + trail * 0.48 + ray_halo * 0.52 + ping_ring * 0.38) * glow_gain;
    col = col + contour_tint * (radar_return * contour_energy);
    col = col + phos_hot * (contour * (ray_core * 0.52 + ray_halo * 0.22) * glow_gain);

    // Crisp leading scan ray + optical halo + sonar ping ring.
    col = col + beam_tint * (ray_halo * 0.30 * glow_gain);
    col = col + phos_hot * (ray_core * 0.72);
    col = col + phos_cyan * (ping_ring * (0.20 + 0.38 * radar_return));

    // Delicate reticle HUD illuminated by the passing sweep + center beacon pip.
    let reticle_alpha = 0.15 + trail * 0.46 + ray_halo * 0.28;
    col = col + mix(phos_emerald, phos_cyan, 0.42) * (reticle * reticle_alpha);
    col = col + phos_hot * (hub_pip * 0.85);

    return fx_soft_shoulder(col);
}
