// MIT - Rastra v2.3.0 FX Mode 60: `neon_grid` (Synthwave / Outrun Perspective Laser Grid)
fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let m_amt = select(0.0, ctx.motion, has_motion);

    let grid_strength = 0.58 + 0.42 * ctx.param_a;
    let horizon_y = mix(0.38, 0.62, ctx.param_b);
    let edge_strength = 0.55 + 0.70 * ctx.param_c;

    // Iconic synthwave palette: electric cyan, hot neon magenta, electric violet, deep midnight indigo.
    let col_cyan = vec3<f32>(0.08, 0.96, 1.00);
    let col_magenta = vec3<f32>(1.00, 0.14, 0.74);
    let col_violet = vec3<f32>(0.54, 0.20, 1.00);
    let col_indigo = vec3<f32>(0.055, 0.022, 0.115);

    // 1. Stylized neon-graded source imagery with adaptive shadow lift so dark scenes glow richly.
    let shadow_lift = (1.0 - fx_sstep(0.0, 0.42, nb.luma)) * 0.65;
    let grad_t = fx_sstep(0.12, 0.86, nb.luma);
    let hi_t = fx_sstep(0.76, 0.99, nb.luma);
    let split_mid = mix(
        mix(col_indigo * 1.4, col_violet * 0.95, fx_sstep(0.0, 0.48, nb.luma)),
        mix(col_magenta * 0.92, col_cyan * 1.02, fx_sstep(0.45, 0.90, nb.luma)),
        grad_t
    );
    let split_tone = mix(split_mid, vec3<f32>(0.90, 0.97, 1.00), hi_t * 0.75);
    let lifted_src = ctx.rgb * (0.90 + 0.18 * nb.saliency) + col_indigo * shadow_lift;
    let neon_grade = fx_mix_oklab(split_tone, lifted_src, mix(0.35, 0.78, ctx.color_mix));

    // Crisp luminous magenta/cyan/electric-violet rim highlights along Scharr edges.
    let edge_core = fx_sstep(0.022, 0.16, nb.edge) * (0.58 + 0.42 * nb.coherence);
    let rim_bias = 0.5 + 0.5 * (nb.normal.x * 0.65 - nb.normal.y * 0.35);
    let rim_base = mix(col_magenta, col_cyan, fx_sstep(0.18, 0.82, rim_bias));
    let rim_tri = mix(rim_base, col_violet, (1.0 - abs(rim_bias * 2.0 - 1.0)) * 0.40);
    let rim_col = mix(rim_tri, clamp(ctx.rgb * 1.35 + col_violet * 0.35, vec3<f32>(0.0), vec3<f32>(1.0)), ctx.color_mix * 0.42);

    // Travelling energy scan-pulse across the image when motion is enabled.
    let scan_y_pos = fract(0.22 + phase * 0.36);
    let scan_dy = abs(ctx.uv.y - scan_y_pos);
    let scan_wrap = min(scan_dy, 1.0 - scan_dy);
    let scan_band = select(0.0, (1.0 - fx_sstep(0.0, 0.14, scan_wrap)) * m_amt, has_motion);
    let scan_core = select(0.0, (1.0 - fx_sstep(0.0, 0.018, scan_wrap)) * m_amt, has_motion);
    let edge_pulse = 1.0 + scan_band * 1.75;
    let edge_glow = rim_col * (edge_core * edge_strength * 0.96 * edge_pulse);

    // 2. Atmospheric horizon glow & subtle synthwave sky wash.
    let h_dist = abs(ctx.uv.y - horizon_y);
    let x_center = 1.0 - fx_sstep(0.0, 0.68, abs(ctx.uv.x - 0.5));
    let horizon_beam = exp(-h_dist * 54.0);
    let horizon_halo = exp(-h_dist * 7.0);
    let horizon_col = mix(col_violet, mix(col_magenta, col_cyan, 0.28 + 0.25 * x_center), fx_sstep(0.0, 0.65, horizon_halo));
    let horizon_pulse = 1.0 + select(0.0, 0.22 * sin(phase * 2.4 + ctx.uv.x * 5.0) * m_amt, has_motion);
    let horizon_glow = horizon_col * (horizon_halo * 0.36 + horizon_beam * 0.78) * grid_strength * horizon_pulse;

    // 3. True perspective-projected glowing floor grid below horizon_y.
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let floor_mask = fx_sstep(horizon_y, horizon_y + 0.016, ctx.uv.y);
    let dy = max(ctx.uv.y - horizon_y, 0.0028);
    let persp_k = 0.58;
    let z = min(persp_k / dy, 160.0);

    // Grid frequency scales gracefully with density and scale.
    let grid_freq = clamp(ctx.density * 0.028 / max(ctx.scale, 0.25), 0.65, 3.6);
    let travel_z = select(0.0, phase * 3.2 * m_amt, has_motion);

    let u = (ctx.uv.x - 0.5) * aspect * z * grid_freq;
    let v = (z * 1.15 - travel_z) * grid_freq;

    // Analytic screen-space footprints for crisp, moire-free anti-aliasing into the horizon.
    let px_x = 1.0 / max(ctx.res.x, 1.0);
    let px_y = 1.0 / max(ctx.res.y, 1.0);
    let dz_dy = persp_k / (dy * dy);
    let fw_u = max(aspect * z * grid_freq * px_x + abs(ctx.uv.x - 0.5) * aspect * dz_dy * grid_freq * px_y, 0.001);
    let fw_v = max(1.15 * dz_dy * grid_freq * px_y, 0.001);

    let dist_u = abs(fract(u + 0.5) - 0.5);
    let dist_v = abs(fract(v + 0.5) - 0.5);

    let aa_u = 1.0 - fx_sstep(0.30, 0.82, fw_u);
    let aa_v = 1.0 - fx_sstep(0.30, 0.82, fw_v);
    let w_u = max(0.026, fw_u * 1.15);
    let w_v = max(0.026, fw_v * 1.15);

    let line_u = (1.0 - fx_sstep(w_u * 0.42, w_u * 1.50, dist_u)) * aa_u;
    let line_v = (1.0 - fx_sstep(w_v * 0.42, w_v * 1.50, dist_v)) * aa_v;
    let halo_u = (1.0 - fx_sstep(w_u * 0.50, max(0.16, fw_u * 4.2), dist_u)) * aa_u;
    let halo_v = (1.0 - fx_sstep(w_v * 0.50, max(0.16, fw_v * 4.2), dist_v)) * aa_v;

    // Subtle bloom halo along grid intersections.
    let node_d = length(vec2<f32>(dist_u, dist_v));
    let node_r = max(0.14, max(fw_u, fw_v) * 2.8);
    let node_glow = (1.0 - fx_sstep(0.015, node_r, node_d)) * min(aa_u, aa_v);

    // Receding horizon fog & travelling energy wave along perspective Z.
    let z_fade = (1.0 - fx_sstep(22.0, 110.0, z)) * floor_mask;
    let wave_z = select(0.0, 0.5 + 0.5 * sin(z * 1.35 - phase * 6.5), has_motion);
    let z_pulse = select(0.0, fx_sstep(0.68, 0.99, wave_z) * m_amt, has_motion);

    // Color the grid lines: magenta longitudinal tracks, electric cyan cross-ribs, hot white-cyan nodes.
    let u_col = mix(col_magenta, col_violet, fx_sstep(0.0, 14.0, z));
    let v_col = mix(col_cyan, col_magenta, fx_sstep(4.0, 26.0, z) * 0.65);
    let core_col = u_col * line_u + v_col * line_v;
    let halo_col = (u_col * halo_u + v_col * halo_v) * 0.36;
    let node_col = mix(col_cyan, vec3<f32>(1.0, 0.86, 1.0), 0.55) * (node_glow * (0.48 + 0.52 * z_pulse));

    // Integrated horizon sheet fills the far distance smoothly where lines sub-pixel merge.
    let far_sheet = (1.0 - min(aa_u, aa_v)) * floor_mask * exp(-dy * 14.0);
    let grid_energy = (core_col * (0.95 + 0.65 * z_pulse) + halo_col * (1.0 + 0.45 * z_pulse) + node_col) * z_fade
        + mix(col_magenta, col_cyan, 0.45) * (far_sheet * 0.38);

    // Subtle perspective floor grounding so neon lines stay crisp over bright bottom imagery.
    let floor_tint = mix(vec3<f32>(1.0), vec3<f32>(0.72, 0.64, 0.86), floor_mask * 0.45 * grid_strength);
    let scan_line_glow = mix(col_cyan, col_magenta, 0.5) * (scan_core * (0.14 + 0.72 * edge_core));

    var out_col = neon_grade * floor_tint
        + edge_glow
        + horizon_glow
        + grid_energy * (0.88 * grid_strength)
        + scan_line_glow;

    // Gentle highlight shoulder preserves vivid neon hue without clipping to flat white.
    out_col = fx_soft_shoulder(out_col);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
