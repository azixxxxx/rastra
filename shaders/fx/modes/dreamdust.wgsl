// MIT - Rastra v2.3.0 FX Mode 69: `dreamdust` (Contour-Dissolving Golden Micro-Stardust)
// Cut 17 -> 6 mode taps: 4 diagonal bloom/edge taps + 2 upwind contour-dissolve taps;
// 2 fine parallax layers of sparkling 1-3px golden micro-particles anchored strictly to contours
// and glowing highlights (zero stock bokeh, zero 4-point clipart stars, zero milky haze).

fn dd_particle_layer(
    px: vec2<f32>,
    cell_px: f32,
    drift_px: vec2<f32>,
    phase: f32,
    anim: f32,
    seed: vec2<f32>,
    density_thr: f32,
    size_px: f32
) -> vec2<f32> {
    let p_grid = (px + drift_px) / max(cell_px, 4.0);
    let base_cell = floor(p_grid);
    let local = p_grid - base_cell;

    var core_acc = 0.0;
    var halo_acc = 0.0;

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let off = vec2<f32>(f32(i), f32(j));
            let cid = base_cell + off;
            let h2 = fx_hash22(cid + seed);
            let h3 = fx_hash21(cid * 1.41 + seed + vec2<f32>(19.3, 41.7));

            if (h3 < density_thr) {
                continue;
            }

            let h4 = fx_hash21(cid * 2.17 + seed + vec2<f32>(7.1, 83.9));
            let c_phase = h4 * FX_TAU;

            let sway = vec2<f32>(
                sin(phase * (1.4 + 0.8 * h2.x) + c_phase),
                cos(phase * (1.1 + 0.7 * h2.y) + c_phase * 1.2)
            ) * (0.16 * anim);

            let center = off + vec2<f32>(0.16, 0.16) + h2 * 0.68 + sway;
            let d_px = (local - center) * cell_px;
            let r2 = dot(d_px, d_px);
            let max_r = size_px * 3.4;
            if (r2 > max_r * max_r) {
                continue;
            }

            let r = sqrt(max(r2, 1e-6));
            let rad = size_px * (0.55 + 0.65 * h4);
            let twinkle = mix(
                0.76 + 0.24 * h4,
                0.22 + 1.05 * (0.5 + 0.5 * sin(phase * (3.6 + 3.0 * h3) + c_phase)),
                anim
            );

            // Crisp pinpoint ember core (1-3 px) + tight warm golden micro-sparkle halo.
            let ember = 1.0 - fx_sstep(rad * 0.32, rad * 1.15, r);
            let micro_halo = 1.0 / (1.0 + (r2 / max(rad * rad * 2.0, 0.25)));
            core_acc = core_acc + ember * twinkle;
            halo_acc = halo_acc + micro_halo * micro_halo * twinkle;
        }
    }

    return vec2<f32>(clamp(core_acc, 0.0, 1.4), clamp(halo_acc, 0.0, 1.2));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let anim = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), anim > 0.0);

    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let d_diag = vec2<f32>(3.6 * ctx.px_scale) * inv_res;
    let d_fine = vec2<f32>(1.5 * ctx.px_scale) * inv_res;

    // 4 diagonal taps for per-tap fx_bright_pass bloom + contour gradient + local mean (reusing ctx.rgb).
    let s_tl = fx_sample(ctx.uv + vec2<f32>(-d_diag.x, -d_diag.y));
    let s_tr = fx_sample(ctx.uv + vec2<f32>(d_diag.x, -d_diag.y));
    let s_bl = fx_sample(ctx.uv + vec2<f32>(-d_diag.x, d_diag.y));
    let s_br = fx_sample(ctx.uv + vec2<f32>(d_diag.x, d_diag.y));

    // 2 upwind contour-dissolve taps so micro-dust plumes organically off silhouettes (total = 6 mode taps!).
    let drift_uv = vec2<f32>(-13.0 * ctx.px_scale, 6.5 * ctx.px_scale) * inv_res;
    let s_up1 = fx_sample(fx_mirror_uv(ctx.uv + drift_uv));
    let s_up2 = fx_sample(fx_mirror_uv(ctx.uv + drift_uv * 2.2 + vec2<f32>(d_fine.x, -d_fine.y)));

    let mean_luma = (
        ctx.luma * 2.0
        + fx_luma(s_tl) + fx_luma(s_tr) + fx_luma(s_bl) + fx_luma(s_br)
    ) * 0.16666667;

    let hi_scene = fx_sstep(0.46, 0.86, mean_luma);
    let bloom_thr = clamp(0.42 + 0.34 * hi_scene, 0.36, 0.80);
    let local_bloom = fx_bright_pass(ctx.rgb, bloom_thr) * 0.36
        + (
            fx_bright_pass(s_tl, bloom_thr)
            + fx_bright_pass(s_tr, bloom_thr)
            + fx_bright_pass(s_bl, bloom_thr)
            + fx_bright_pass(s_br, bloom_thr)
        ) * 0.16;

    // Strict contour & highlight-dissolve emission mask modulated by organic swirling dust plumes
    // so quiet flat skies & solid interiors stay clean and unpolluted (zero uniform salt noise).
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let plume_drift = vec2<f32>(-phase * 0.42, phase * 0.24);
    let plume_wave = fx_vnoise2(p_asp * 4.2 + plume_drift);
    let plume_mod = 0.42 + 0.88 * fx_sstep(0.18, 0.84, plume_wave);

    let edge_diag = (length(s_tr - s_bl) + length(s_tl - s_br)) * 0.5;
    let edge_trail = max(length(s_up1 - ctx.rgb), length(s_up2 - s_up1)) * 0.80;
    let bloom_l = fx_luma(local_bloom);
    let trail_hi = max(fx_luma(fx_bright_pass(s_up1, bloom_thr * 0.92)), fx_luma(fx_bright_pass(s_up2, bloom_thr * 0.92)));

    let emit_raw = (edge_diag * 2.20 + edge_trail * 1.45 + bloom_l * 1.30 + trail_hi * 1.05) * plume_mod;
    let emit_mask = fx_sstep(0.16, 0.58, emit_raw);

    // 2 fine parallax stardust layers (1-3px sparkling golden micro-particles).
    let px = ctx.uv * ctx.res;
    let sc = clamp(ctx.scale, 0.45, 2.2);
    let cell_a = clamp(14.5 * ctx.px_scale * sc, 9.0, 26.0);
    let cell_b = clamp(9.0 * ctx.px_scale * sc, 6.0, 17.0);

    let drift_a = vec2<f32>(48.0, -28.0) * (phase * ctx.px_scale);
    let drift_b = vec2<f32>(78.0, -44.0) * (phase * ctx.px_scale);

    let density_bias = 0.22 * (1.0 - ctx.param_b);
    var lay_a = vec2<f32>(0.0, 0.0);
    var lay_b = vec2<f32>(0.0, 0.0);
    if (emit_mask > 0.0) {
        lay_a = dd_particle_layer(px, cell_a, drift_a, phase, anim, vec2<f32>(11.3, 27.9), 0.30 + density_bias, 2.45 * ctx.px_scale);
        lay_b = dd_particle_layer(px, cell_b, drift_b, phase, anim, vec2<f32>(53.1, 89.7), 0.38 + density_bias, 1.50 * ctx.px_scale);
    }

    let breath = 1.0 + select(0.0, (0.34 * sin(phase * 1.85 + p_asp.x * 2.6 - p_asp.y * 1.8)) * anim, anim > 0.0);
    let dust_str = (0.78 + 0.78 * ctx.param_b) * breath;
    let dust_core = clamp((lay_a.x * 0.92 + lay_b.x * 0.78) * emit_mask * dust_str, 0.0, 1.0);
    let dust_halo = clamp((lay_a.y * 0.62 + lay_b.y * 0.48) * emit_mask * dust_str, 0.0, 1.0);

    // Warm golden-amber ember tint anchored to exposed source hue.
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let src_anchor = mix(adapted, max(s_up1, adapted), 0.45);
    let amber_gold = vec3<f32>(1.00, 0.68, 0.22);
    let warm_pearl = vec3<f32>(1.00, 0.88, 0.60);
    let gold_tone = mix(amber_gold, warm_pearl, ctx.param_c * 0.50);
    let dust_col = fx_mix_oklab(
        mix(ctx.tint, src_anchor * 1.15, ctx.color_mix * 0.45),
        gold_tone,
        clamp(0.68 + 0.24 * ctx.param_c, 0.0, 0.94)
    );

    // Velvety darkroom mood on dark scenes; crisp airy photo preservation on bright scenes.
    let mood_breath = mix(1.0, 0.82 + 0.36 * (0.5 + 0.5 * sin(phase * 1.65 + plume_wave * 3.0)), anim);
    let mood_base = mix(adapted * vec3<f32>(0.76, 0.71, 0.68) * mood_breath, mix(adapted, ctx.rgb, 0.65), hi_scene);
    let bg_keep = mix(0.82, 0.96, hi_scene);

    // Deepen ember ink on high-key bright scenes so golden micro-sparks stay crisp on white.
    let ember_ink = mix(
        mix(dust_col, vec3<f32>(1.0, 0.95, 0.80), dust_core * 0.55),
        vec3<f32>(0.54, 0.30, 0.06),
        hi_scene * 0.72
    );
    let glow_rgb = gold_tone * (dust_halo * 0.48 * (1.0 - 0.55 * hi_scene))
        + local_bloom * ((0.30 + 0.26 * ctx.param_a) * breath * (1.0 - 0.50 * hi_scene));

    let comp = fx_overlay_composite(mood_base, dust_core, ember_ink, glow_rgb, bg_keep);
    return fx_soft_shoulder(comp);
}
