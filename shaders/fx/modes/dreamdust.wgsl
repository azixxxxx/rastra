// MIT - Rastra v2.4.0 FX Mode 69: `dreamdust` (Clustered Cinema Bokeh Motes & Micro-Glint Sparkles)
// Anti-Blur ("Anti-Mylo"): sparse organically clustered cinema bokeh orbs & pinpoint sparkles
// (zero uniform snow carpet over empty black sky/water!), honest 0.0 slider floors
// (`param_a = DUST`, `param_b = HAZE`, `param_c = SPARK`), 100% crisp `ctx.rgb` base (6 mode taps).

fn dd_soft_clip(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - 0.94, 0.0);
    let rolled = 0.94 + (0.06 * over) / (over + 0.06);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.94);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn dd_bokeh_layer(
    px: vec2<f32>,
    cell_px: f32,
    drift_px: vec2<f32>,
    phase: f32,
    anim: f32,
    seed: vec2<f32>,
    density_thr: f32,
    size_px: f32,
    spark_gain: f32,
    haze_gain: f32
) -> vec3<f32> {
    let p_grid = (px + drift_px) / max(cell_px, 4.0);
    let base_cell = floor(p_grid);
    let local = p_grid - base_cell;

    var disc_acc = 0.0;
    var core_acc = 0.0;
    var halo_acc = 0.0;

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let off = vec2<f32>(f32(i), f32(j));
            let cid = base_cell + off;
            let h2 = fx_hash22(cid + seed);
            let h3 = fx_hash21(cid * 1.41 + seed + vec2<f32>(19.3, 41.7));

            if (h3 >= density_thr) {
                let h4 = fx_hash21(cid * 2.17 + seed + vec2<f32>(7.1, 83.9));
                let c_phase = h4 * FX_TAU;

                let sway = vec2<f32>(
                    sin(phase * (1.3 + 0.8 * h2.x) + c_phase),
                    cos(phase * (1.0 + 0.7 * h2.y) + c_phase * 1.2)
                ) * (0.20 * anim);

                let center = off + vec2<f32>(0.18, 0.18) + h2 * 0.64 + sway;
                let d_px = (local - center) * cell_px;
                let r2 = dot(d_px, d_px);
                let max_r = size_px * 3.0;

                if (r2 <= max_r * max_r) {
                    let r = sqrt(max(r2, 1e-6));
                    let rad = size_px * (0.55 + 0.65 * h4);
                    let twinkle = mix(
                        0.72 + 0.28 * h4,
                        0.24 + 1.00 * (0.5 + 0.5 * sin(phase * (3.0 + 2.6 * h3) + c_phase)),
                        anim
                    );

                    // Translucent cinema bokeh orb with subtle bright optical rim + crisp star core.
                    let rim = 0.62 + 0.38 * fx_sstep(rad * 0.45, rad * 0.90, r);
                    let disc = (1.0 - fx_sstep(rad * 0.72, rad * 1.08, r)) * rim;
                    let core = 1.0 - fx_sstep(rad * 0.10, rad * 0.38, r);
                    let h_inv = 1.0 / (1.0 + r2 / max(rad * rad * 2.6, 0.25));
                    let halo = h_inv * h_inv;

                    disc_acc = disc_acc + disc * twinkle;
                    core_acc = core_acc + core * twinkle * spark_gain;
                    halo_acc = halo_acc + halo * twinkle * haze_gain;
                }
            }
        }
    }

    return vec3<f32>(
        clamp(disc_acc, 0.0, 1.5),
        clamp(core_acc, 0.0, 1.4),
        clamp(halo_acc, 0.0, 1.2)
    );
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let is_anim = ctx.motion > 0.0001;
    let anim = select(0.0, ctx.motion, is_anim);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);

    let dust_param = clamp(ctx.param_a, 0.0, 1.0);
    let haze_param = clamp(ctx.param_b, 0.0, 1.0);
    let spark_param = clamp(ctx.param_c, 0.0, 1.0);

    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let d_diag = vec2<f32>(4.0 * max(1.0, ctx.px_scale)) * inv_res;

    // 4 diagonal taps + 2 upwind plume taps = 6 mode taps total (<= 9 even at chroma=1).
    let s_tl = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(-d_diag.x, -d_diag.y)));
    let s_tr = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>( d_diag.x, -d_diag.y)));
    let s_bl = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(-d_diag.x,  d_diag.y)));
    let s_br = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>( d_diag.x,  d_diag.y)));

    let drift_uv = vec2<f32>(-14.0 * ctx.px_scale, 7.0 * ctx.px_scale) * inv_res;
    let s_up1 = fx_sample(fx_mirror_uv(ctx.uv + drift_uv));
    let s_up2 = fx_sample(fx_mirror_uv(ctx.uv + drift_uv * 2.1 + vec2<f32>(1.4 * ctx.px_scale * inv_res.x, -1.4 * ctx.px_scale * inv_res.y)));

    let l_tl = fx_luma(s_tl);
    let l_tr = fx_luma(s_tr);
    let l_bl = fx_luma(s_bl);
    let l_br = fx_luma(s_br);
    let mean_l = (ctx.luma * 2.0 + l_tl + l_tr + l_bl + l_br) * (1.0 / 6.0);
    let min_l = min(min(l_tl, l_tr), min(l_bl, l_br));

    let hi_scene = fx_sstep(0.46, 0.84, mean_l);
    let dark_scene = 1.0 - fx_sstep(0.08, 0.28, mean_l);
    let sky_field = fx_sstep(0.66, 0.86, min_l);

    // Highlight-only restrained atmosphere bloom (never clouds darks or diffuse bright sky).
    let bloom_thr = clamp(mix(0.46, 0.90, sky_field), 0.44, 0.92);
    let peak_c = fx_sstep(0.03, 0.16, max(ctx.luma - mean_l, 0.0));
    let local_bloom = fx_bright_pass(ctx.rgb, bloom_thr) * (peak_c * 0.36)
        + (fx_bright_pass(s_tl, bloom_thr) * fx_sstep(0.025, 0.14, max(l_tl - mean_l, 0.0))
         + fx_bright_pass(s_tr, bloom_thr) * fx_sstep(0.025, 0.14, max(l_tr - mean_l, 0.0))
         + fx_bright_pass(s_bl, bloom_thr) * fx_sstep(0.025, 0.14, max(l_bl - mean_l, 0.0))
         + fx_bright_pass(s_br, bloom_thr) * fx_sstep(0.025, 0.14, max(l_br - mean_l, 0.0))) * 0.16;

    // Organic swirling stardust streams: leaves clean empty dark pauses (zero uniform carpet!).
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let plume_drift = vec2<f32>(-phase * 0.32, phase * 0.20);
    let plume_lo = fx_vnoise2(p_asp * 1.85 + plume_drift);
    let plume_hi = fx_vnoise2(p_asp * 3.80 - plume_drift * 0.7 + vec2<f32>(7.3, 2.9));
    let plume_w = plume_lo * 0.65 + plume_hi * 0.35;
    let sparse_cluster = fx_sstep(0.38, 0.76, plume_w);

    // Luminous contour & highlight emission mask (anchors motes to lights, silhouettes & streams).
    let edge_diag = (length(s_tr - s_bl) + length(s_tl - s_br)) * 0.5;
    let edge_trail = max(length(s_up1 - ctx.rgb), length(s_up2 - s_up1)) * 0.75;
    let hi_anchor = fx_sstep(0.24, 0.76, max(ctx.luma, max(fx_luma(s_up1), fx_luma(s_up2))));
    let emit_energy = ((edge_diag * 1.40 + edge_trail * 1.20) * hi_anchor + fx_luma(local_bloom) * 2.50)
                    * (0.40 + 0.90 * fx_sstep(0.28, 0.78, plume_w));
    let salience = fx_sstep(0.14, 0.46, emit_energy);

    // On DARK scenes, float luminous golden bokeh streams strictly inside organic clusters (leaves dark pauses!).
    let dark_stream = dark_scene * sparse_cluster * 0.96;
    let motion_floor = 0.48 * anim * (0.45 + 0.55 * sparse_cluster) * (1.0 - 0.30 * sky_field);
    let emit_mask = clamp(max(max(salience, dark_stream), motion_floor), 0.0, 1.0);

    // Cinema bokeh orbs (cell_a ~ 54px, cell_b ~ 30px -> luminous drifting clusters, never dense static!).
    let px = ctx.uv * ctx.res;
    let sc = clamp(ctx.scale, 0.45, 2.0);
    let cell_a = clamp(54.0 * ctx.px_scale * sc, 28.0, 92.0);
    let cell_b = clamp(30.0 * ctx.px_scale * sc, 16.0, 52.0);
    let size_a = (5.6 + 5.6 * dust_param) * ctx.px_scale;
    let size_b = (2.2 + 2.4 * dust_param) * ctx.px_scale;
    let drift_a = vec2<f32>(46.0, -26.0) * (phase * ctx.px_scale);
    let drift_b = vec2<f32>(74.0, -42.0) * (phase * ctx.px_scale);

    let dens_a = clamp(0.76 - 0.38 * dust_param, 0.28, 0.90);
    let dens_b = clamp(0.76 - 0.36 * dust_param, 0.28, 0.90);
    let spark_gain = 1.85 * spark_param;
    let haze_gain = 1.45 * haze_param;

    // Honest DUST = 0.0 floor: skip particle loops completely when dust_param == 0 or outside clusters!
    let dust_presence = fx_sstep(0.0, 0.08, dust_param) * (1.65 * dust_param);
    var lay_a = vec3<f32>(0.0, 0.0, 0.0);
    var lay_b = vec3<f32>(0.0, 0.0, 0.0);
    if (emit_mask > 0.01 && dust_presence > 0.001) {
        lay_a = dd_bokeh_layer(px, cell_a, drift_a, phase, anim, vec2<f32>(11.3, 27.9), dens_a, size_a, spark_gain, haze_gain);
        lay_b = dd_bokeh_layer(px, cell_b, drift_b, phase, anim, vec2<f32>(53.1, 89.7), dens_b, size_b, spark_gain, haze_gain);
    }

    let mote_disc = clamp((lay_a.x * 0.92 + lay_b.x * 0.55) * emit_mask * dust_presence, 0.0, 1.0);
    let mote_core = clamp((lay_a.y * 0.85 + lay_b.y * 0.85) * emit_mask * dust_presence, 0.0, 1.0);
    let mote_halo = clamp((lay_a.z * 0.65 + lay_b.z * 0.45) * emit_mask * dust_presence, 0.0, 1.0);

    // Warm champagne-gold & amber ember palette anchored cleanly to source hue.
    let amber_gold = vec3<f32>(1.00, 0.72, 0.28);
    let champagne = vec3<f32>(1.00, 0.94, 0.76);
    let gold = mix(amber_gold, champagne, 0.35 + 0.48 * spark_param);
    let dust_col = fx_mix_oklab(
        mix(ctx.tint, max(ctx.rgb, s_up1), ctx.color_mix * 0.28),
        gold,
        clamp(0.72 + 0.22 * spark_param, 0.0, 0.94)
    );

    // 100% unblurred crisp base with full dynamic range preserved (no dark crushing).
    let base = clamp(ctx.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let dark_boost = 1.0 + 0.65 * dark_scene;
    let halo_col = dust_col * (mote_halo * 0.62 * dark_boost * (1.0 - 0.68 * hi_scene));
    let haze_col = local_bloom * ((0.95 * haze_param) * (1.0 - 0.65 * sky_field));
    let glow = halo_col + haze_col;

    let screened = vec3<f32>(1.0)
        - (vec3<f32>(1.0) - base)
        * (vec3<f32>(1.0) - clamp(glow, vec3<f32>(0.0), vec3<f32>(0.84)));

    // Translucent soft bokeh orbs + crisp glints (honest 0.0 at SPARK=0 / DUST=0).
    let core_col = mix(dust_col, vec3<f32>(1.00, 0.98, 0.90), mote_core * 0.60);
    let bright_glint_scale = (1.0 - 0.45 * sky_field) * dark_boost;
    var out_col = screened
        + core_col * (mote_core * 0.62 * bright_glint_scale)
        + dust_col * (mote_disc * 0.34 * bright_glint_scale);

    // Motion-only warm atmospheric shimmer inside luminous areas (strictly 0.0 when motion == 0.0).
    if (is_anim) {
        let wave_g = fx_sstep(0.32, 0.98, 0.5 + 0.5 * sin(phase * 2.2 + p_asp.x * 2.8 - p_asp.y * 2.2));
        let anim_gain = max(dust_param, max(haze_param, spark_param));
        out_col = out_col + dust_col * (wave_g * 0.092 * anim * anim_gain * (0.45 + 0.55 * sparse_cluster) * (1.0 - 0.40 * sky_field));
    }

    return dd_soft_clip(out_col);
}
