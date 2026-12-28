// MIT - Rastra v2.4.0 FX Mode 73: `prism` (Optical Cauchy 5-Band Spectral Prism & Glass Facets)
// Anti-Blur ("Anti-Mylo"): razor-sharp luminance core (`ctx.rgb`), 2D checkerboard anti-aliasing damper
// (ZERO false orange/green tinting on neutral gray grids!), normalized 5-band Cauchy spectral dispersion,
// radiant DARK spectral caustics around moons/lasers/lights, honest 0.0 slider floors (`SPREAD/FACET/GLOW`),
// 8 mode taps total (<= 11 even at chroma=1).

fn pr_soft_clip(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - 0.94, 0.0);
    let rolled = 0.94 + (0.06 * over) / (over + 0.06);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.94);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);

    let spread = clamp(ctx.param_a, 0.0, 1.0);
    let facet_amt = clamp(ctx.param_b, 0.0, 1.0);
    let glow_amt = clamp(ctx.param_c, 0.0, 1.0);

    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
    let radial = length(p);

    // Prism axis rotation (static when motion == 0.0; silky optical sweep when motion > 0.0).
    let sweep = select(0.0, (phase * 0.72 + sin(phase * 0.95) * 0.30) * m, has_motion);
    let prism_ang = -0.42 + (facet_amt - 0.5) * 1.35 + sweep;
    let prism_axis = vec2<f32>(cos(prism_ang), sin(prism_ang));

    // Sleek architectural optical glass prism facets (0 texture taps, honest 0.0 at FACET=0.0).
    let facet_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(cos(phase * 0.41), sin(phase * 0.33)) * (0.48 * m),
        has_motion
    );
    let freq = (2.2 + 3.0 * facet_amt) / clamp(ctx.scale, 0.45, 2.2);
    let q = p * freq + facet_drift;
    let facet = fx_voronoi_crisp(q, 0.78);
    let cell_px = ctx.res.y / max(freq, 0.5);
    let line_w = clamp(1.30 * ctx.px_scale / max(cell_px, 1.0), 0.0025, 0.020);
    let bevel_w = clamp(11.0 * ctx.px_scale / max(cell_px, 1.0), 0.015, 0.095);
    let facet_env = fx_sstep(0.0, 0.14, facet_amt);
    let f_line = (1.0 - fx_sstep(0.0, line_w, facet.edge)) * facet_env;
    let f_bevel = (1.0 - fx_sstep(0.0, bevel_w, facet.edge)) * facet_env;
    let facet_n = fx_norm_safe(q - facet.site, fx_norm_safe(p, prism_axis));
    let facet_light = 0.30 + 0.70 * (0.5 + 0.5 * dot(facet_n, vec2<f32>(-0.70710678, -0.70710678)));

    // 4 axial 1px taps: exact native-grid gradient + Laplacian 2D-checkerboard anti-aliasing guard.
    let st = vec2<f32>(1.0) / ctx.res;
    let c_l = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(st.x, 0.0)));
    let c_r = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(st.x, 0.0)));
    let c_u = fx_sample(fx_mirror_uv(ctx.uv - vec2<f32>(0.0, st.y)));
    let c_d = fx_sample(fx_mirror_uv(ctx.uv + vec2<f32>(0.0, st.y)));

    let l_c = ctx.luma;
    let l_l = fx_luma(c_l);
    let l_r = fx_luma(c_r);
    let l_u = fx_luma(c_u);
    let l_d = fx_luma(c_d);
    let mean_l = (l_c * 2.0 + l_l + l_r + l_u + l_d) * (1.0 / 6.0);
    let gx = (l_r - l_l) * 0.5;
    let gy = (l_d - l_u) * 0.5;
    let edge = sqrt(gx * gx + gy * gy);
    let color_edge = (length(c_r - c_l) + length(c_d - c_u)) * 0.35;

    // High-frequency 1px/2px checkerboard & chromatic-grid guard (handles both neutral gray & R/C checkerboards!).
    let osc_x = abs(l_l + l_r - 2.0 * l_c);
    let osc_y = abs(l_u + l_d - 2.0 * l_c);
    let lap_abs = abs(l_l + l_r + l_u + l_d - 4.0 * l_c);
    let osc_rgb_x = length(c_l + c_r - ctx.rgb * 2.0);
    let osc_rgb_y = length(c_u + c_d - ctx.rgb * 2.0);
    let hf_luma = max(min(osc_x, osc_y), max(lap_abs - edge * 2.2, 0.0) * 0.55);
    let hf_chroma = min(osc_rgb_x, osc_rgb_y) * fx_sstep(0.22, 0.45, mean_l);
    let hf_grid = max(hf_luma, hf_chroma * 0.50);
    let neutral_hf_guard = 1.0 - 0.97 * fx_sstep(0.035, 0.16, hf_grid);

    let edge_m = fx_sstep(0.022, 0.14, max(edge, color_edge * 0.75)) * neutral_hf_guard;
    let peak = fx_sstep(0.45, 0.88, l_c) * fx_sstep(0.02, 0.16, max(l_c - mean_l, 0.0));
    let dark_scene = 1.0 - fx_sstep(0.08, 0.30, mean_l);
    let hi_scene = fx_sstep(0.56, 0.88, mean_l);
    let energy_env = fx_sstep(0.025, 0.26, max(mean_l, edge * 2.8));

    // Gate dispersion cleanly to structural edges, highlights, glass bevels, and dark-scene light sources.
    let disp_gate = clamp(
        edge_m * 0.95
        + peak * 0.90
        + dark_scene * 0.85
        + f_bevel * (0.45 + 0.55 * energy_env) * neutral_hf_guard,
        0.0,
        1.0
    );

    // 5-band Cauchy spectral dispersion (lambda = 400, 475, 550, 625, 700 nm; weights sum to (1,1,1)).
    let radial_dir = fx_norm_safe(p, prism_axis);
    let disp_dir_p = fx_norm_safe(
        mix(prism_axis, radial_dir * 0.65 + facet_n * 0.35, 0.35 + 0.45 * facet_amt),
        prism_axis
    );
    let breathe = select(1.0, 1.0 + 0.26 * sin(phase * 1.45 + radial * 2.2) * m, has_motion);
    let dark_fan_boost = 1.0 + 0.85 * dark_scene;
    let disp_px = (26.0 * spread + 5.0 * ctx.chroma) * ctx.px_scale * (0.55 + 0.55 * radial) * breathe * dark_fan_boost;
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));
    let disp_uv = disp_dir_p * inv_res * (disp_px * disp_gate);
    let bevel_uv = facet_n * inv_res * ((5.0 * facet_amt) * ctx.px_scale * f_bevel * (0.35 + 0.65 * energy_env) * neutral_hf_guard);
    let spec_vec = disp_uv + bevel_uv;

    // 4 spectral taps (+ reused center ctx.rgb = 8 mode taps total, <= 11 even at chroma=1).
    let s0 = fx_sample(fx_mirror_uv(ctx.uv + spec_vec * 1.000000));
    let s1 = fx_sample(fx_mirror_uv(ctx.uv + spec_vec * 0.382563));
    let s3 = fx_sample(fx_mirror_uv(ctx.uv - spec_vec * 0.253305));
    let s4 = fx_sample(fx_mirror_uv(ctx.uv - spec_vec * 0.429646));

    let w0 = vec3<f32>(0.06, 0.02, 0.42);
    let w1 = vec3<f32>(0.00, 0.16, 0.44);
    let w2 = vec3<f32>(0.12, 0.56, 0.14);
    let w3 = vec3<f32>(0.36, 0.24, 0.00);
    let w4 = vec3<f32>(0.46, 0.02, 0.00);

    let spec = s0 * w0 + s1 * w1 + ctx.rgb * w2 + s3 * w3 + s4 * w4;
    let delta = spec - ctx.rgb;
    let dl = fx_luma(delta);
    let dchroma = delta - vec3<f32>(dl);

    // Anti-Blur core: tack-sharp luminance + pure spectral chroma dispersion (honest 0.0 at SPREAD=0).
    let mean_c = (c_l + c_r + c_u + c_d) * 0.25;
    let crisp_core = clamp(ctx.rgb + (ctx.rgb - mean_c) * (0.18 * fx_sstep(0.0, 0.15, max(spread, facet_amt))), vec3<f32>(0.0), vec3<f32>(1.0));
    let chroma_gain = (2.40 * spread) * clamp(0.25 + 0.75 * ctx.color_mix, 0.0, 1.0) * (1.0 - 0.30 * hi_scene) * neutral_hf_guard;
    var col = crisp_core
            + dchroma * chroma_gain
            + vec3<f32>(max(dl, 0.0)) * (0.30 * spread) * (1.0 - 0.55 * hi_scene) * neutral_hf_guard;

    // Spectral optical facet bevel glints (subtle iridescent catch on DARK, honest 0.0 at FACET=0 or GLOW=0).
    let sp_ang = facet_n.x * 2.4 + facet_n.y * 1.8 + facet.id.x * 1.3 + select(0.0, phase * 0.9 * m, has_motion);
    let sp_rgb = vec3<f32>(
        0.55 + 0.45 * sin(sp_ang),
        0.55 + 0.45 * sin(sp_ang - 2.0943951),
        0.55 + 0.45 * sin(sp_ang - 4.1887902)
    );
    let dark_facet_vis = max(0.18 * dark_scene * facet_light, energy_env);
    let facet_glint = f_line * facet_light * dark_facet_vis * (1.45 * glow_amt) * (1.0 - 0.52 * hi_scene) * neutral_hf_guard;
    col = col + sp_rgb * (facet_glint * 0.42);

    // Radiant highlight-gated spectral rainbow caustics (vivid rainbow fans on DARK moon/lasers, 0 on flat sky!).
    let bp_thr = clamp(mix(0.32, 0.84, hi_scene), 0.30, 0.86);
    let bp_c = fx_bright_pass(ctx.rgb, bp_thr);
    let bspec = fx_bright_pass(s0, bp_thr) * w0
              + fx_bright_pass(s1, bp_thr) * w1
              + bp_c * w2
              + fx_bright_pass(s3, bp_thr) * w3
              + fx_bright_pass(s4, bp_thr) * w4;
    let caustic = max(bspec - bp_c, vec3<f32>(0.0));
    let dark_caustic_boost = 1.0 + 1.45 * dark_scene;
    let caustic_gain = (2.10 * glow_amt) * dark_caustic_boost * (0.30 + 0.70 * ctx.color_mix) * (1.0 - 0.48 * hi_scene) * neutral_hf_guard;
    col = col + caustic * caustic_gain;

    // Motion-only subtle prismatic shimmer wave for guaranteed live response (0.0 when motion == 0.0).
    if (has_motion) {
        let wave_p = dot(p, prism_axis) * 6.5 - phase * 2.6 + facet.edge * 4.0;
        let anim_scale = max(spread, max(facet_amt, glow_amt));
        let shimmer = fx_sstep(0.35, 0.98, 0.5 + 0.5 * sin(wave_p)) * (0.052 * m * anim_scale) * (0.35 + 0.65 * energy_env);
        col = col + sp_rgb * shimmer;
    }

    if (ctx.color_mix < 0.999) {
        let mono = ctx.tint * fx_luma(col);
        col = mix(mono, col, ctx.color_mix);
    }

    return pr_soft_clip(col);
}
