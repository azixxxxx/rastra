// MIT - Rastra v2.3.0 FX Mode 61: `schematic` (CAD Engineering Blueprint Schematic)
// Precision cyanotype blueprint with adaptive shadow lift, crisp multi-tier technical
// contours, tonal diagonal cross-hatching, two-tier millimeter drafting grid with corner
// ticks, and smart CAD scanner sweep + luminous contour trace pulse when `ctx.motion > 0`.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res / max(ctx.px_scale, 0.5);

    // Tunable studio parameters with balanced defaults at 0.5.
    let line_gain = mix(0.75, 1.45, ctx.param_a);
    let hatch_gain = mix(0.45, 1.35, ctx.param_b);
    let grid_gain = mix(0.35, 1.35, ctx.param_c);

    // Adaptive shadow lift so dark subjects remain legible on cyanotype paper.
    let lum_raw = clamp(nb.luma, 0.0, 1.0);
    let lum_lift = clamp(fx_pow_safe(lum_raw, 0.76) * 0.84 + 0.12, 0.0, 1.0);
    let mean_lift = clamp(fx_pow_safe(clamp(nb.mean_luma, 0.0, 1.0), 0.76) * 0.84 + 0.12, 0.0, 1.0);

    // Blueprint cyanotype paper base (#0B2A5B -> #123C7A) with subtle paper fiber & radial falloff.
    let bp_deep = vec3<f32>(0.0431, 0.1647, 0.3569);
    let bp_mid = vec3<f32>(0.0706, 0.2353, 0.4784);
    let bp_light = vec3<f32>(0.118, 0.345, 0.625);

    let centered = ctx.uv - vec2<f32>(0.5, 0.5);
    let radial = clamp(1.0 - dot(centered, centered) * 0.62, 0.55, 1.0);
    let paper_grain = (fx_vnoise2(px * 0.18) - 0.5) * 0.032 + (fx_vnoise2(px * 0.045) - 0.5) * 0.024;
    let tone_band = clamp(lum_lift * 0.78 + mean_lift * 0.22, 0.0, 1.0);

    var paper = mix(bp_deep, bp_mid, clamp(tone_band * 0.82 + 0.18, 0.0, 1.0));
    paper = mix(paper, bp_light, fx_sstep(0.58, 0.96, tone_band) * 0.52);
    paper = paper * radial + vec3<f32>(paper_grain * 0.6, paper_grain * 0.85, paper_grain);

    // Softly tint the cyanotype background with source color via `ctx.color_mix`.
    let src_lifted = clamp(ctx.rgb * (0.45 + 0.55 * lum_lift) + vec3<f32>(0.04, 0.08, 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    let src_bp_tint = mix(paper, src_lifted * vec3<f32>(0.42, 0.68, 0.96), 0.42);
    paper = mix(paper, src_bp_tint, ctx.color_mix * 0.68);

    // Two-tier orthogonal millimeter drafting grid + corner/intersection tick marks.
    let grid_scale = clamp(ctx.scale * (90.0 / max(ctx.density, 20.0)), 0.55, 2.2);
    let minor_step = 16.0 * grid_scale;
    let major_step = minor_step * 5.0;

    let minor_f = fract(px / minor_step);
    let minor_d = min(minor_f, vec2<f32>(1.0, 1.0) - minor_f) * minor_step;
    let minor_line = max(1.0 - fx_sstep(0.45, 1.25, minor_d.x), 1.0 - fx_sstep(0.45, 1.25, minor_d.y));

    let major_f = fract(px / major_step);
    let major_d = min(major_f, vec2<f32>(1.0, 1.0) - major_f) * major_step;
    let major_line = max(1.0 - fx_sstep(0.55, 1.55, major_d.x), 1.0 - fx_sstep(0.55, 1.55, major_d.y));

    // Precision '+' registration crosshairs at major grid intersections.
    let cross_arm = 4.5 * grid_scale;
    let cross_h = (1.0 - fx_sstep(0.5, 1.35, major_d.y)) * (1.0 - fx_sstep(cross_arm * 0.7, cross_arm, major_d.x));
    let cross_v = (1.0 - fx_sstep(0.5, 1.35, major_d.x)) * (1.0 - fx_sstep(cross_arm * 0.7, cross_arm, major_d.y));
    let major_cross = max(cross_h, cross_v);
    let node_dist = length(major_d);
    let node_dot = 1.0 - fx_sstep(1.2, 2.6, node_dist);

    // Subtle CAD border frame and millimeter ruler ticks near viewport edges.
    let edge_px = min(px, ctx.res / max(ctx.px_scale, 0.5) - px);
    let border_frame = max(
        1.0 - fx_sstep(0.6, 1.6, abs(edge_px.x - 14.0)),
        1.0 - fx_sstep(0.6, 1.6, abs(edge_px.y - 14.0))
    ) * step(13.0, min(edge_px.x, edge_px.y));
    let tick_zone_x = 1.0 - fx_sstep(14.0, 22.0, edge_px.y);
    let tick_zone_y = 1.0 - fx_sstep(14.0, 22.0, edge_px.x);
    let ruler_ticks = max(
        (1.0 - fx_sstep(0.45, 1.25, minor_d.x)) * tick_zone_x,
        (1.0 - fx_sstep(0.45, 1.25, minor_d.y)) * tick_zone_y
    ) * step(14.0, min(edge_px.x, edge_px.y));

    // Shadow-adaptive Scharr edge extraction so dark details stay crisp.
    let norm_denom = max(nb.mean_luma * 0.62 + 0.20, 0.20);
    let edge_adapt = mix(nb.edge, nb.edge / norm_denom * 0.52, 0.48) * line_gain;
    let primary_edge = fx_sstep(0.052, 0.165, edge_adapt);
    let crisp_core = fx_sstep(0.115, 0.26, edge_adapt);
    let detail_edge = fx_sstep(0.022, 0.085, edge_adapt + abs(nb.local_contrast) * 0.42);

    // Thin secondary iso-luminance contour lines (topographic CAD elevation bands).
    let iso_levels = 7.0;
    let iso_val = tone_band * iso_levels;
    let iso_dist = abs(fract(iso_val) - 0.5);
    let iso_slope = max(nb.edge * iso_levels * 1.4, 0.035);
    let iso_line = (1.0 - fx_sstep(0.012, 0.045 + iso_slope * 0.14, iso_dist))
        * fx_sstep(0.015, 0.075, nb.edge + nb.rms_contrast * 0.35)
        * (1.0 - primary_edge * 0.75);

    // Fine diagonal architectural hatching in deep tonal bands.
    let hatch_period = 5.5 * clamp(grid_scale, 0.75, 1.4);
    let d_pos = abs(fract((px.x + px.y) / hatch_period) - 0.5) * hatch_period;
    let d_neg = abs(fract((px.x - px.y) / hatch_period) - 0.5) * hatch_period;
    let hatch_45 = 1.0 - fx_sstep(0.45, 1.15, d_pos);
    let hatch_135 = 1.0 - fx_sstep(0.45, 1.15, d_neg);

    let shadow_band1 = 1.0 - fx_sstep(0.24, 0.54, tone_band);
    let shadow_band2 = 1.0 - fx_sstep(0.10, 0.30, tone_band);
    let hatch_mask = clamp(hatch_45 * shadow_band1 * 0.65 + hatch_135 * shadow_band2 * 0.52, 0.0, 1.0)
        * hatch_gain * (1.0 - primary_edge * 0.88);

    // Compose static engineering schematic layers.
    let grid_col = vec3<f32>(0.24, 0.56, 0.86);
    let major_col = vec3<f32>(0.42, 0.78, 0.98);
    let hatch_col = vec3<f32>(0.26, 0.62, 0.90);
    let contour_cyan = vec3<f32>(0.46, 0.88, 1.0);
    let ink_white = mix(vec3<f32>(0.90, 0.97, 1.0), clamp(ctx.rgb * 0.42 + vec3<f32>(0.68, 0.86, 0.98), vec3<f32>(0.0), vec3<f32>(1.0)), ctx.color_mix * 0.45);

    var col = paper;
    col = mix(col, grid_col, minor_line * 0.16 * grid_gain);
    col = mix(col, major_col, major_line * 0.30 * grid_gain);
    col = mix(col, ink_white, major_cross * 0.44 * grid_gain);
    col = mix(col, major_col, clamp(border_frame * 0.42 + ruler_ticks * 0.36, 0.0, 0.55) * grid_gain);
    col = mix(col, hatch_col, hatch_mask * 0.28);

    // Layer secondary contours, detail lines, and razor-sharp primary CAD outlines.
    col = mix(col, contour_cyan, iso_line * 0.34);
    col = mix(col, contour_cyan, detail_edge * 0.36 * (1.0 - primary_edge * 0.5));
    col = mix(col, mix(contour_cyan, ink_white, 0.55), primary_edge * 0.88);
    col = mix(col, vec3<f32>(0.96, 0.99, 1.0), crisp_core * 0.94);

    // Subtle specular blueprint highlight lift on bright subject regions.
    col = col + vec3<f32>(0.06, 0.14, 0.22) * fx_sstep(0.68, 0.96, tone_band) * (0.35 + 0.65 * nb.saliency);

    // Smart image-aware CAD scanner sweep & luminous blueprint trace pulse (bit-exact static when motion == 0).
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let m = ctx.motion;

        // Clean angled CAD scanner sweep travelling across the schematic.
        let scan_coord = ctx.uv.x * 0.84 + ctx.uv.y * 0.16;
        let sweep_head = fract(phase * 0.24 + 0.12);
        let delta_scan = fract(sweep_head - scan_coord + 1.0);
        let beam_core = (1.0 - fx_sstep(0.0, 0.011, delta_scan)) + (1.0 - fx_sstep(0.0, 0.008, 1.0 - delta_scan));
        let beam_trail = (1.0 - fx_sstep(0.0, 0.24, delta_scan)) * fx_sstep(0.0, 0.005, delta_scan);

        // Luminous trace pulse flowing along technical contours.
        let contour_arg = px.x * 0.042 + px.y * 0.028 - phase * 4.2 + nb.luma * FX_PI;
        let contour_wave = 0.5 + 0.5 * sin(contour_arg);
        let trace_pulse = fx_sstep(0.45, 0.98, contour_wave) * clamp(primary_edge + detail_edge * 0.55 + iso_line * 0.4, 0.0, 1.0);

        // Pulsing registration nodes at major grid intersections synchronized with the scanner & contours.
        let node_id = floor(px / major_step + vec2<f32>(0.5, 0.5));
        let node_phase = fx_hash21(node_id + vec2<f32>(11.3, 27.9)) * FX_TAU;
        let node_pulse = (0.35 + 0.65 * (0.5 + 0.5 * sin(phase * 3.1 + node_phase))) * (0.45 + 0.55 * beam_trail);
        let active_nodes = max(major_cross * 0.75, node_dot) * node_pulse;

        let scan_cyan = vec3<f32>(0.34, 0.86, 1.0);
        let pulse_white = vec3<f32>(0.84, 0.97, 1.0);

        // Apply scanner sweep glow, energized contours, and active drafting nodes.
        col = col + scan_cyan * (beam_trail * 0.19 * (0.55 + 0.45 * major_line + 0.65 * primary_edge) * m);
        col = col + pulse_white * (beam_core * (0.34 + 0.45 * primary_edge + 0.35 * major_line) * m);
        col = col + mix(scan_cyan, pulse_white, 0.45) * (trace_pulse * (0.36 + 0.48 * beam_trail) * m);
        col = col + pulse_white * (active_nodes * 0.52 * grid_gain * m);
    }

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
