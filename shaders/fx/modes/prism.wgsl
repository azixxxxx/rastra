// MIT - Rastra v2.3.0 FX Mode 73: `prism` (Studio Optical Glass Crystal Prism & 6-Wavelength Dispersion)

fn fx_prism_spectrum(t_in: f32) -> vec3<f32> {
    let t = fract(t_in);
    let r = 0.5 + 0.5 * cos(FX_TAU * (t + 0.00));
    let g = 0.5 + 0.5 * cos(FX_TAU * (t + 0.33));
    let b = 0.5 + 0.5 * cos(FX_TAU * (t + 0.67));
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
    let radial = length(p);

    // Prism orientation & smooth smart-motion tilt (100% static when ctx.motion == 0.0).
    let has_motion = ctx.motion > 0.0001;
    let m_phase = select(0.0, ctx.time, has_motion);
    let m_amt = select(0.0, ctx.motion, has_motion);
    let tilt_sweep = select(0.0, m_phase * 0.52 + sin(m_phase * 0.80) * 0.24, has_motion) * m_amt;
    let prism_ang = -0.46 + (ctx.param_c - 0.5) * 1.80 + tilt_sweep;
    let ca = cos(prism_ang);
    let sa = sin(prism_ang);

    // Large, sleek diagonal equilateral crystal prism facets (studio glass cut).
    let drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(m_phase * 0.38), cos(m_phase * 0.33)) * (0.14 * m_amt),
        has_motion
    );
    let rp = vec2<f32>(ca * p.x - sa * p.y, sa * p.x + ca * p.y) + drift;
    let facet_freq = clamp(1.15 + ctx.param_b * 1.65, 0.9, 3.2) / clamp(ctx.scale, 0.45, 2.5);
    let q = rp * facet_freq;

    // Skew into 60-degree triangular crystal lattice (two equilateral triangles per rhombus).
    let s = vec2<f32>(q.x - q.y * 0.57735027, q.y * 1.15470054);
    let cell = floor(s);
    let f = s - cell;
    let is_upper = step(1.0, f.x + f.y);
    let b0 = mix(f.x, 1.0 - f.x, is_upper);
    let b1 = mix(f.y, 1.0 - f.y, is_upper);
    let b2 = mix(1.0 - f.x - f.y, f.x + f.y - 1.0, is_upper);
    let min_bary = min(b0, min(b1, b2));

    // Per-facet optical normal & subtle refractive glass plane shift.
    let tri_id = cell * 2.0 + vec2<f32>(is_upper, 0.0);
    let h2 = fx_hash22(tri_id + vec2<f32>(11.3, 27.9));
    let facet_local = fx_norm_safe(h2 - vec2<f32>(0.5, 0.5), vec2<f32>(0.7071, 0.7071));
    let facet_dir = vec2<f32>(
        ca * facet_local.x + sa * facet_local.y,
        -sa * facet_local.x + ca * facet_local.y
    );

    // Subtle glass bevel rim & razor-thin specular facet seam (not a heavy wireframe).
    let bevel_px = max(1.0, ctx.px_scale) * facet_freq / max(min(ctx.res.x, ctx.res.y), 1.0);
    let bevel_rim = 1.0 - fx_sstep(bevel_px * 1.0, bevel_px * 10.0 + 0.022, min_bary);
    let bevel_line = 1.0 - fx_sstep(bevel_px * 0.4, bevel_px * 2.6 + 0.0032, min_bary);

    let refr_amp = (0.008 + 0.017 * ctx.param_a) * (0.76 + 0.48 * bevel_rim);
    let refr_uv_off = vec2<f32>(facet_dir.x / aspect, facet_dir.y) * refr_amp;
    let base_uv = clamp(ctx.uv + refr_uv_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    // Image-aware contour & highlight analysis on the refracted crystal plane.
    let nb = fx_neighborhood(base_uv, ctx.res);
    let radial_dir = fx_norm_safe(p, vec2<f32>(ca, sa));
    let prism_axis = vec2<f32>(ca, sa);
    let disp_dir_world = fx_norm_safe(
        prism_axis * 0.72 + facet_dir * 0.20 + radial_dir * (0.18 * radial),
        prism_axis
    );
    let disp_dir_uv = vec2<f32>(disp_dir_world.x / aspect, disp_dir_world.y);

    // True 6-wavelength spectral dispersion (Red/Orange/Yellow/Green/Cyan/Blue-Violet).
    // Normalized color-matching weights sum to exactly (1.0, 1.0, 1.0) so flat neutrals stay clean.
    let disp_span = (0.009 + 0.022 * ctx.param_a + 0.012 * ctx.chroma)
        * (0.68 + 0.30 * h2.x + 0.42 * bevel_rim + 0.24 * radial);

    var w_spec = array<vec3<f32>, 6>(
        vec3<f32>(0.42, 0.02, 0.00),
        vec3<f32>(0.34, 0.16, 0.00),
        vec3<f32>(0.18, 0.34, 0.02),
        vec3<f32>(0.00, 0.34, 0.14),
        vec3<f32>(0.00, 0.14, 0.38),
        vec3<f32>(0.06, 0.00, 0.46)
    );
    var t_spec = array<f32, 6>(-1.0, -0.6, -0.2, 0.2, 0.6, 1.0);

    var dispersed = vec3<f32>(0.0);
    var flare_acc = vec3<f32>(0.0);
    for (var i = 0; i < 6; i = i + 1) {
        let tap_uv = clamp(base_uv + disp_dir_uv * (disp_span * t_spec[i]), vec2<f32>(0.0), vec2<f32>(1.0));
        let tap_c = fx_sample(tap_uv);
        dispersed = dispersed + tap_c * w_spec[i];

        // Highlight-selective optical rainbow beam flare radiating from bright sources.
        let hi = fx_sstep(0.54, 0.94, fx_luma(tap_c));
        let beam_uv = clamp(base_uv + disp_dir_uv * (disp_span * t_spec[i] * 2.45), vec2<f32>(0.0), vec2<f32>(1.0));
        let beam_c = fx_sample(beam_uv);
        let beam_hi = fx_sstep(0.58, 0.96, fx_luma(beam_c));
        flare_acc = flare_acc + (tap_c * hi * 0.50 + beam_c * beam_hi * 0.50) * w_spec[i];
    }

    // Studio optical glass Fresnel sheen & gentle per-facet transmission clarity.
    let sheen_band = 0.5 + 0.5 * sin(rp.x * 2.2 + rp.y * 1.1 + h2.y * FX_TAU + m_phase * 1.10);
    let sheen_peak = sheen_band * sheen_band;
    let glass_grade = 0.95 + 0.08 * h2.y + 0.05 * sheen_peak;
    var col = dispersed * glass_grade;

    // Radiant prismatic caustics shimmering along bright contours & specular highlights.
    let edge_mask = fx_sstep(0.032, 0.22, nb.edge);
    let contour_light = fx_sstep(0.18, 0.78, nb.luma) * (0.45 + 0.55 * nb.coherence);
    let angle_align = abs(dot(nb.normal, disp_dir_world));
    let caustic_phase = dot(rp, vec2<f32>(1.25, -0.75))
        + h2.x * 0.80
        + angle_align * 0.45
        + m_phase * 0.46;
    let caustic_hue = fx_prism_spectrum(caustic_phase);
    let caustic_shimmer = 0.58 + 0.42 * sin(caustic_phase * FX_TAU * 1.4);
    let caustic_gain = (0.34 + 0.52 * ctx.param_a) * (0.35 + 0.65 * ctx.color_mix);
    let contour_caustic = caustic_hue
        * (edge_mask * contour_light * (0.55 + 0.45 * angle_align) + nb.saliency * 0.78)
        * caustic_shimmer
        * caustic_gain;

    // Directional razor-fine crystal facet catchlights: subtle in shadows, crisp specular on light.
    let edge_light = fx_sstep(0.14, 0.82, nb.luma) * 0.75 + sheen_peak * 0.38;
    let bevel_spec_hue = mix(vec3<f32>(0.97, 0.98, 1.0), fx_prism_spectrum(caustic_phase + 0.18), 0.55 * ctx.color_mix);
    let bevel_glint = bevel_line * (0.06 + 0.52 * edge_light) * (0.45 + 0.55 * ctx.param_b);
    let bevel_halo = bevel_rim * sheen_peak * (0.04 + 0.10 * nb.luma) * ctx.color_mix;

    // Combine base dispersed glass, spectral highlight flare, contour caustics & bevel catchlights.
    let sat_scale = 0.35 + 0.65 * ctx.color_mix;
    let mono_base = vec3<f32>(fx_luma(col)) * mix(vec3<f32>(1.0), ctx.tint, 0.45);
    col = mix(mono_base, col, clamp(0.25 + 0.75 * ctx.color_mix, 0.0, 1.0));
    col = col
        + flare_acc * ((0.26 + 0.36 * ctx.param_a) * sat_scale)
        + contour_caustic
        + bevel_spec_hue * (bevel_glint + bevel_halo);

    return fx_soft_shoulder(col);
}
