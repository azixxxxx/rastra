// MIT - Rastra v2.3.0 FX Mode 62: `specimen`
// Swiss scientific archival specimen & botanical/laboratory contact sheet.
// Muted editorial laboratory film grade, precision modular grid with registration
// crosshairs, perimeter vernier calibration rulers, salient corner focus markers,
// and smart motion optical inspection loupe + telemetry scan-line sweep.

fn specimen_grade(rgb: vec3<f32>, luma: f32, color_mix: f32, grade_amt: f32, tint: vec3<f32>) -> vec3<f32> {
    let lab = fx_srgb_to_oklab(rgb);
    let chroma = clamp(length(lab.yz) * 3.1, 0.0, 1.0);
    // Preserve vibrant focal accents while muting background tones into cool lab film.
    let focal_keep = mix(0.28, 0.94, fx_sstep(0.14, 0.55, chroma));
    let sat_scale = mix(0.22, focal_keep, clamp(color_mix, 0.0, 1.0));
    let muted_lab = vec3<f32>(lab.x, lab.y * sat_scale, lab.z * sat_scale);
    let muted_rgb = fx_oklab_to_srgb(muted_lab);

    // Editorial film tone curve: clean shadow lift + gentle midtone S-curve + matte highlight rolloff.
    let shadow_floor = vec3<f32>(0.072, 0.084, 0.098);
    let highlight_ceil = vec3<f32>(0.935, 0.948, 0.956);
    let s_curve = muted_rgb * muted_rgb * (vec3<f32>(3.0) - muted_rgb * 2.0);
    let shaped = mix(muted_rgb, s_curve, 0.24 * grade_amt);
    let lifted = mix(shadow_floor, highlight_ceil, clamp(shaped, vec3<f32>(0.0), vec3<f32>(1.0)));

    // Cool archival laboratory split-tone: slate-cyan shadows, crisp alabaster highlights.
    let shadow_w = 1.0 - fx_sstep(0.10, 0.58, luma);
    let hi_w = fx_sstep(0.55, 0.95, luma);
    let cool_tone = lifted
        + vec3<f32>(-0.012, 0.004, 0.022) * shadow_w * grade_amt
        + vec3<f32>(0.010, 0.008, 0.000) * hi_w * grade_amt;

    // Subtle tint harmonization without overwhelming the archival aesthetic.
    let tinted = mix(cool_tone, cool_tone * mix(vec3<f32>(1.0), tint, 0.22), 0.35);
    return clamp(mix(rgb, tinted, clamp(0.68 + 0.30 * grade_amt, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn specimen_crosshair(delta_px: vec2<f32>, arm_px: f32, half_w: f32, aa: f32) -> f32 {
    let ax = abs(delta_px.x);
    let ay = abs(delta_px.y);
    let h_bar = (1.0 - fx_sstep(arm_px - aa, arm_px + aa, ax)) * (1.0 - fx_sstep(half_w - aa, half_w + aa, ay));
    let v_bar = (1.0 - fx_sstep(arm_px - aa, arm_px + aa, ay)) * (1.0 - fx_sstep(half_w - aa, half_w + aa, ax));
    return max(h_bar, v_bar);
}

fn specimen_corner_brackets(p: vec2<f32>, half_box: f32, leg: f32, thick: f32, aa: f32) -> f32 {
    let q = abs(p);
    let on_x = 1.0 - fx_sstep(thick - aa, thick + aa, abs(q.x - half_box));
    let span_x = (1.0 - fx_sstep(half_box + thick, half_box + thick + aa, q.y))
        * fx_sstep(half_box - leg - aa, half_box - leg + aa, q.y);
    let on_y = 1.0 - fx_sstep(thick - aa, thick + aa, abs(q.y - half_box));
    let span_y = (1.0 - fx_sstep(half_box + thick, half_box + thick + aa, q.x))
        * fx_sstep(half_box - leg - aa, half_box - leg + aa, q.x);
    return max(on_x * span_x, on_y * span_y);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let pxs = max(1.0, ctx.px_scale);
    let px = ctx.uv * res;
    let min_dim = min(res.x, res.y);
    let aa = 0.85 * pxs;

    let overlay_amt = 0.55 + 0.45 * ctx.param_a;
    let grade_amt = 0.55 + 0.45 * ctx.param_b;
    let marker_amt = 0.45 + 0.55 * ctx.param_c;

    // Smart motion state: strictly zero when ctx.motion == 0.0.
    let m = ctx.motion;
    let ph = ctx.time;
    let has_m = m > 0.0001;

    // Inspection loupe center (glides smoothly along a scientific Lissajous trajectory when animated).
    let loupe_uv = select(
        vec2<f32>(-2.0, -2.0),
        vec2<f32>(
            0.5 + 0.28 * sin(ph * 0.62 + 0.45) + 0.08 * cos(ph * 1.15),
            0.5 + 0.23 * cos(ph * 0.48 + 0.85) + 0.06 * sin(ph * 0.96)
        ),
        has_m
    );
    let loupe_px = loupe_uv * res;
    let loupe_r = min_dim * (0.145 + 0.025 * ctx.param_c);
    let d_loupe = length(px - loupe_px);
    let in_loupe = select(0.0, (1.0 - fx_sstep(loupe_r - aa, loupe_r + aa, d_loupe)) * m, has_m);

    // Subtle optical magnification inside the active inspection loupe (bit-exact identity when static).
    var sample_uv = ctx.uv;
    if (in_loupe > 0.001) {
        let rel = ctx.uv - loupe_uv;
        let radial = clamp(d_loupe / max(loupe_r, 1.0), 0.0, 1.0);
        let mag = 1.0 - 0.14 * in_loupe * (1.0 - radial * radial * 0.55);
        sample_uv = clamp(loupe_uv + rel * mag, vec2<f32>(0.0), vec2<f32>(1.0));
    }

    let nb = fx_neighborhood(sample_uv, res);
    let src_rgb = select(ctx.rgb, fx_sample_rgb(sample_uv, ctx.chroma), in_loupe > 0.001);
    let src_luma = fx_luma(src_rgb);

    // 1. Editorial archival laboratory film grading + crisp local micro-contrast.
    var col = specimen_grade(src_rgb, src_luma, ctx.color_mix, grade_amt, ctx.tint);
    col = clamp(col + vec3<f32>(nb.local_contrast * (0.28 + 0.22 * in_loupe)), vec3<f32>(0.0), vec3<f32>(1.0));

    // Subtle optical loupe / contact-sheet edge contrast vignette.
    let centered = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(res.x / max(min_dim, 1.0), res.y / max(min_dim, 1.0));
    let vig_r = dot(centered, centered);
    let edge_vig = clamp(1.0 - vig_r * (0.14 + 0.08 * grade_amt), 0.72, 1.0);
    col = col * edge_vig;

    // Subtle archival paper grain micro-texture (purely spatial, zero temporal flicker).
    let paper_grain = (fx_vnoise2(px / (2.2 * pxs)) - 0.5) * 0.018 * grade_amt;
    col = clamp(col + vec3<f32>(paper_grain), vec3<f32>(0.0), vec3<f32>(1.0));

    // 2. Perimeter archival contact-sheet frame & optical calibration margin.
    let margin = clamp(min_dim * 0.044, 18.0 * pxs, 46.0 * pxs);
    let dist_l = px.x;
    let dist_r = res.x - px.x;
    let dist_t = px.y;
    let dist_b = res.y - px.y;
    let min_edge = min(min(dist_l, dist_r), min(dist_t, dist_b));
    let in_margin = 1.0 - fx_sstep(margin - aa, margin + aa, min_edge);

    // Darken/harmonize the perimeter calibration strip into a crisp Swiss archival mat.
    let mat_col = mix(vec3<f32>(0.095, 0.106, 0.120), vec3<f32>(0.88, 0.895, 0.905), 0.12);
    col = mix(col, mix(col * 0.42, mat_col, 0.68), in_margin * 0.88 * overlay_amt);

    // Crisp inner perimeter border rule.
    let inner_frame_d = abs(min_edge - margin);
    let inner_frame_line = 1.0 - fx_sstep(0.65 * pxs, 0.65 * pxs + aa, inner_frame_d);

    // 3. Precision modular specimen grid (inside the specimen aperture).
    let inner_origin = vec2<f32>(margin, margin);
    let inner_size = max(res - vec2<f32>(margin * 2.0, margin * 2.0), vec2<f32>(16.0, 16.0));
    let cols_f = clamp(floor((4.0 + ctx.density * 0.03) / max(ctx.scale, 0.35) + 0.5), 3.0, 10.0);
    let cell_px = inner_size.x / cols_f;
    let rows_f = max(2.0, floor(inner_size.y / max(cell_px, 16.0) + 0.5));
    let cell_step = vec2<f32>(inner_size.x / cols_f, inner_size.y / rows_f);

    let g_pos = (px - inner_origin) / cell_step;
    let g_cell = floor(g_pos);
    let g_local = (g_pos - g_cell) * cell_step;
    let dist_to_v = min(g_local.x, cell_step.x - g_local.x);
    let dist_to_h = min(g_local.y, cell_step.y - g_local.y);
    let inside_aperture = fx_sstep(margin - aa, margin + aa, min_edge);

    let rule_v = 1.0 - fx_sstep(0.45 * pxs, 0.45 * pxs + aa, dist_to_v);
    let rule_h = 1.0 - fx_sstep(0.45 * pxs, 0.45 * pxs + aa, dist_to_h);
    let grid_line = max(rule_v, rule_h) * inside_aperture;

    // Registration crosshairs (`+`) at every modular grid vertex.
    let nearest_vtx = floor(g_pos + vec2<f32>(0.5, 0.5)) * cell_step + inner_origin;
    let vtx_delta = px - nearest_vtx;
    let cross_arm = 7.5 * pxs;
    let cross_mask = specimen_crosshair(vtx_delta, cross_arm, 0.72 * pxs, aa)
        * fx_sstep(margin - 10.0 * pxs, margin - 2.0 * pxs, min_edge);

    // 4. Optical calibration ruler ticks along all 4 perimeter edges.
    let tick_step = max(8.0 * pxs, cell_step.x / 10.0);
    let x_along = px.x - margin;
    let y_along = px.y - margin;
    let in_x_span = step(0.0, x_along) * step(x_along, inner_size.x);
    let in_y_span = step(0.0, y_along) * step(y_along, inner_size.y);

    let tx_idx = floor(x_along / tick_step + 0.5);
    let tx_dist = abs(x_along - tx_idx * tick_step);
    let tx_major = step(abs(tx_idx - floor(tx_idx / 5.0 + 0.5) * 5.0), 0.1);
    let tx_len = mix(margin * 0.28, margin * 0.56, tx_major);
    let tx_line = (1.0 - fx_sstep(0.48 * pxs, 0.48 * pxs + aa, tx_dist)) * in_x_span;
    let top_ticks = tx_line * (1.0 - fx_sstep(tx_len - aa, tx_len + aa, abs(margin - dist_t))) * step(dist_t, margin);
    let bot_ticks = tx_line * (1.0 - fx_sstep(tx_len - aa, tx_len + aa, abs(margin - dist_b))) * step(dist_b, margin);

    let ty_idx = floor(y_along / tick_step + 0.5);
    let ty_dist = abs(y_along - ty_idx * tick_step);
    let ty_major = step(abs(ty_idx - floor(ty_idx / 5.0 + 0.5) * 5.0), 0.1);
    let ty_len = mix(margin * 0.28, margin * 0.56, ty_major);
    let ty_line = (1.0 - fx_sstep(0.48 * pxs, 0.48 * pxs + aa, ty_dist)) * in_y_span;
    let left_ticks = ty_line * (1.0 - fx_sstep(ty_len - aa, ty_len + aa, abs(margin - dist_l))) * step(dist_l, margin);
    let right_ticks = ty_line * (1.0 - fx_sstep(ty_len - aa, ty_len + aa, abs(margin - dist_r))) * step(dist_r, margin);

    let ruler_ticks = max(max(top_ticks, bot_ticks), max(left_ticks, right_ticks));

    // Corner registration target rings in the 4 outer margin corners.
    let c_tl = px - vec2<f32>(margin * 0.5, margin * 0.5);
    let c_tr = px - vec2<f32>(res.x - margin * 0.5, margin * 0.5);
    let c_bl = px - vec2<f32>(margin * 0.5, res.y - margin * 0.5);
    let c_br = px - vec2<f32>(res.x - margin * 0.5, res.y - margin * 0.5);
    let c_d = min(min(length(c_tl), length(c_tr)), min(length(c_bl), length(c_br)));
    let c_ring = 1.0 - fx_sstep(0.6 * pxs, 0.6 * pxs + aa, abs(c_d - margin * 0.24));
    let c_dot = 1.0 - fx_sstep(1.3 * pxs, 1.3 * pxs + aa, c_d);
    let corner_marks = max(c_ring, c_dot) * in_margin;

    // 5. Micro-highlight focus markers on salient image corners (fx_neighborhood).
    let sub_step = max(32.0 * pxs, cell_step.x * 0.33333334);
    let sub_id = floor((px - inner_origin) / sub_step);
    let sub_center_px = inner_origin + (sub_id + vec2<f32>(0.5, 0.5)) * sub_step;
    let sub_center_uv = clamp(sub_center_px / res, vec2<f32>(0.0), vec2<f32>(1.0));
    let sub_nb = fx_neighborhood(sub_center_uv, res);
    // Probe 4 quadrant offsets inside the micro-cell so salient corners/highlights lock cleanly.
    let q_off = (sub_step * 0.28) / res;
    let q0 = fx_luma(fx_sample(sub_center_uv + vec2<f32>(q_off.x, q_off.y)));
    let q1 = fx_luma(fx_sample(sub_center_uv + vec2<f32>(-q_off.x, q_off.y)));
    let q2 = fx_luma(fx_sample(sub_center_uv + vec2<f32>(q_off.x, -q_off.y)));
    let q3 = fx_luma(fx_sample(sub_center_uv + vec2<f32>(-q_off.x, -q_off.y)));
    let q_max = max(max(q0, q1), max(q2, q3));
    let q_min = min(min(q0, q1), min(q2, q3));
    let cell_contrast = clamp(q_max - q_min, 0.0, 1.0);
    // Corner score: requires both local contrast/edge and diagonal/orthogonal discontinuity.
    let diag_diff = abs((q0 + q3) - (q1 + q2)) * 0.5;
    let corner_energy = clamp(
        sub_nb.edge * 1.9 * (0.45 + 0.55 * sub_nb.coherence)
        + sub_nb.saliency * 0.55
        + cell_contrast * 0.48
        + diag_diff * 0.65,
        0.0,
        1.0
    );
    let cell_gate = fx_sstep(0.46, 0.72, corner_energy);
    let sub_p = px - sub_center_px;
    let bracket_half = sub_step * 0.34;
    let bracket_mask = specimen_corner_brackets(sub_p, bracket_half, sub_step * 0.14, 0.72 * pxs, aa)
        * cell_gate * inside_aperture;
    let center_pip = (1.0 - fx_sstep(1.35 * pxs, 1.35 * pxs + aa, length(sub_p)))
        * fx_sstep(0.62, 0.86, corner_energy) * inside_aperture;

    // Subtle micro-highlight along crisp salient image edges.
    let edge_trace = fx_sstep(0.08, 0.26, nb.edge) * (0.35 + 0.65 * nb.coherence) * inside_aperture;

    // 6. Smart image-aware motion: telemetry scan-line sweep + optical inspection reticle + tick pulse.
    var scan_band = 0.0;
    var scan_line = 0.0;
    var reticle_line = 0.0;
    var reticle_accent = 0.0;
    var ruler_pulse = 0.0;
    var active_cell_glow = 0.0;

    if (has_m) {
        // Horizontal telemetry scan-line sweeping continuously left-to-right across the aperture.
        let scan_t = fract(ph * 0.14 + 0.18);
        let scan_x = margin + scan_t * inner_size.x;
        let dx_scan = px.x - scan_x;
        // Wrap-aware trailing distance behind the scan-line.
        let trail_dist = select(dx_scan + inner_size.x, dx_scan, dx_scan >= 0.0);
        let behind_dist = inner_size.x - trail_dist;
        let band_w = inner_size.x * 0.19;
        let trail = fx_pow_safe(clamp(1.0 - behind_dist / max(band_w, 1.0), 0.0, 1.0), 2.1);
        scan_band = trail * inside_aperture * m;
        scan_line = (1.0 - fx_sstep(0.85 * pxs, 0.85 * pxs + aa, abs(dx_scan))) * inside_aperture * m;

        // Vertical telemetry calibration pulse along top/bottom rulers at scan_x & loupe_px.
        let near_scan_x = 1.0 - fx_sstep(12.0 * pxs, 48.0 * pxs, abs(px.x - scan_x));
        let near_loupe_x = 1.0 - fx_sstep(10.0 * pxs, 42.0 * pxs, abs(px.x - loupe_px.x));
        let near_loupe_y = 1.0 - fx_sstep(10.0 * pxs, 42.0 * pxs, abs(px.y - loupe_px.y));
        let tick_wave = 0.5 + 0.5 * sin(ph * 2.6 + (px.x + px.y) * 0.025);
        ruler_pulse = clamp(
            (0.28 * tick_wave + 0.72 * max(near_scan_x, max(near_loupe_x, near_loupe_y))) * m,
            0.0,
            1.0
        );

        // Optical inspection reticle (outer calibrated ring, inner dashed ring, crisp cardinal ticks, axis guides).
        let lp = px - loupe_px;
        let outer_ring = 1.0 - fx_sstep(0.85 * pxs, 0.85 * pxs + aa, abs(d_loupe - loupe_r));
        let inner_ring = 1.0 - fx_sstep(0.55 * pxs, 0.55 * pxs + aa, abs(d_loupe - loupe_r * 0.64));
        let ang = fx_atan2_safe(lp.y, lp.x);
        let dash = fx_sstep(0.05, 0.22, sin(ang * 12.0 + ph * 1.4));
        let tick_span_x = fx_sstep(loupe_r + 1.5 * pxs - aa, loupe_r + 1.5 * pxs + aa, abs(lp.x))
            * (1.0 - fx_sstep(loupe_r + 9.5 * pxs - aa, loupe_r + 9.5 * pxs + aa, abs(lp.x)))
            * (1.0 - fx_sstep(0.75 * pxs, 0.75 * pxs + aa, abs(lp.y)));
        let tick_span_y = fx_sstep(loupe_r + 1.5 * pxs - aa, loupe_r + 1.5 * pxs + aa, abs(lp.y))
            * (1.0 - fx_sstep(loupe_r + 9.5 * pxs - aa, loupe_r + 9.5 * pxs + aa, abs(lp.y)))
            * (1.0 - fx_sstep(0.75 * pxs, 0.75 * pxs + aa, abs(lp.x)));
        let tick_ring = max(tick_span_x, tick_span_y);
        let l_cross = specimen_crosshair(lp, 9.0 * pxs, 0.65 * pxs, aa);
        let axis_x = (1.0 - fx_sstep(0.45 * pxs, 0.45 * pxs + aa, abs(lp.y)))
            * fx_sstep(loupe_r + 11.0 * pxs, loupe_r + 16.0 * pxs, abs(lp.x)) * inside_aperture * 0.42;
        let axis_y = (1.0 - fx_sstep(0.45 * pxs, 0.45 * pxs + aa, abs(lp.x)))
            * fx_sstep(loupe_r + 11.0 * pxs, loupe_r + 16.0 * pxs, abs(lp.y)) * inside_aperture * 0.42;

        reticle_line = clamp(max(max(outer_ring, inner_ring * dash * 0.7), max(tick_ring, max(axis_x, axis_y))) * m, 0.0, 1.0);
        reticle_accent = clamp(l_cross * m, 0.0, 1.0);

        // Active modular grid cell highlight under the inspection loupe.
        let loupe_cell = floor((loupe_px - inner_origin) / cell_step);
        let is_active_cell = step(abs(g_cell.x - loupe_cell.x), 0.1) * step(abs(g_cell.y - loupe_cell.y), 0.1);
        active_cell_glow = is_active_cell * inside_aperture * m;
    }

    // 7. Composite all Swiss archival layers cleanly.
    let chalk_ink = vec3<f32>(0.91, 0.94, 0.96);
    let slate_ink = vec3<f32>(0.10, 0.12, 0.14);
    let swiss_vermilion = vec3<f32>(0.94, 0.30, 0.22);
    let lab_cyan = vec3<f32>(0.52, 0.88, 0.94);

    // Adaptive contrast ink for hairlines over bright vs dark image areas.
    let adaptive_rule = mix(chalk_ink, slate_ink, fx_sstep(0.62, 0.86, fx_luma(col)));

    // Telemetry scan-line illumination & active cell lightbox lift.
    if (has_m) {
        let scan_tint = mix(lab_cyan, chalk_ink, 0.45);
        col = col + scan_tint * (scan_band * (0.16 + 0.34 * edge_trace));
        col = col + vec3<f32>(0.055, 0.072, 0.084) * active_cell_glow;
        // Subtle optical clarity lift inside the inspection loupe.
        col = mix(col, clamp(col * 1.14 + vec3<f32>(0.028, 0.038, 0.046), vec3<f32>(0.0), vec3<f32>(1.0)), in_loupe * 0.72);
    }

    // Fine salient edge optical trace.
    col = mix(col, clamp(col + lab_cyan * 0.16, vec3<f32>(0.0), vec3<f32>(1.0)), edge_trace * 0.38 * marker_amt);

    // Modular grid hairlines (brightened smoothly where the telemetry scan passes).
    let grid_alpha = (0.28 + 0.34 * scan_band + 0.22 * active_cell_glow) * overlay_amt;
    col = mix(col, adaptive_rule, clamp(grid_line * grid_alpha, 0.0, 0.85));

    // Inner perimeter frame rule & corner registration marks.
    col = mix(col, chalk_ink, inner_frame_line * 0.68 * overlay_amt);
    col = mix(col, chalk_ink, corner_marks * 0.72 * overlay_amt);

    // Perimeter optical calibration ruler ticks (with soft telemetry pulse when animated).
    let tick_col = mix(chalk_ink * 0.85, lab_cyan, ruler_pulse * 0.65);
    let tick_alpha = clamp((0.58 + 0.38 * ruler_pulse) * overlay_amt, 0.0, 0.96);
    col = mix(col, tick_col, ruler_ticks * tick_alpha);

    // Crisp registration crosshairs (`+`) at grid vertices.
    let cross_col = mix(chalk_ink, swiss_vermilion, clamp(0.18 + 0.55 * scan_band, 0.0, 0.75));
    col = mix(col, cross_col, cross_mask * (0.82 * overlay_amt));

    // Micro-highlight focus markers on salient image corners.
    let focus_col = mix(chalk_ink, swiss_vermilion, 0.62);
    col = mix(col, focus_col, bracket_mask * (0.76 * marker_amt));
    col = mix(col, swiss_vermilion, center_pip * (0.85 * marker_amt));

    // Active optical inspection reticle & telemetry scan-line hairline.
    if (has_m) {
        col = mix(col, lab_cyan, scan_line * 0.88);
        col = mix(col, chalk_ink, reticle_line * 0.88);
        col = mix(col, swiss_vermilion, reticle_accent * 0.92);
    }

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
