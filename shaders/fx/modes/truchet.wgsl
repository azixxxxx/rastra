// MIT - Rastra v2.3.0 FX Mode 64: `truchet` (Geometric Truchet Quarter-Arc Mosaic)
// Adaptive gradient-guided Truchet weave with cylindrical bevel shading, Oklab color harmony,
// illuminated shadow filigree, and continuous boundary-seamless traveling light pulses.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.68, 14.0),
        10.0 * ctx.px_scale,
        76.0 * ctx.px_scale
    );
    let grid = ctx.uv * ctx.res / cell_px;
    let cid = floor(grid);
    let f = grid - cid;

    let cell_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell_px / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
    let nb = fx_neighborhood(cell_uv, ctx.res);
    let cell_rgb = fx_sample_rgb(cell_uv, ctx.chroma);
    let local_rgb = mix(cell_rgb, ctx.rgb, 0.62);
    let lum = clamp(ctx.luma * 0.85 + fx_luma(cell_rgb) * 0.15, 0.0, 1.0);

    // Choose quarter-arc orientation: follow local image contours when coherent,
    // blend into deterministic Truchet maze in smooth areas.
    let align_gain = 0.45 + 0.55 * ctx.param_c;
    let dir_signal = nb.tangent.x * nb.tangent.y * nb.coherence * 2.4 * align_gain;
    let cell_rand = fx_hash21(cid + vec2<f32>(19.37, 47.13)) - 0.5;
    let flip = (dir_signal + cell_rand * (1.0 - 0.72 * nb.coherence * align_gain)) > 0.0;

    // Unified tile coordinates where both arcs are centered at (0,0) and (1,1).
    let q = vec2<f32>(select(f.x, 1.0 - f.x, flip), f.y);
    let v0 = q;
    let v1 = vec2<f32>(1.0, 1.0) - q;
    let r0 = length(v0);
    let r1 = length(v1);
    let d0 = abs(r0 - 0.5);
    let d1 = abs(r1 - 0.5);

    let use_arc0 = d0 <= d1;
    let d_arc = select(d1, d0, use_arc0);
    let r_sel = select(r1, r0, use_arc0);
    let v_sel = select(v1, v0, use_arc0);

    // Continuous arc-length parameter across cell boundaries via checkerboard parity.
    let s_hv = 1.0 - fx_atan2_safe(v_sel.y, v_sel.x) / (0.5 * FX_PI);
    let is_odd = fract((cid.x + cid.y) * 0.5) > 0.25;
    let s_cont = select(s_hv, 2.0 - s_hv, is_odd);

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    var pulse = 0.0;
    var pulse_hi = 0.0;
    var breathe = 0.0;
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let wave_a = s_cont * FX_PI - phase * 2.7 + ctx.uv.x * 2.6 + ctx.uv.y * 1.9;
        let wave_b = s_cont * FX_TAU - phase * 4.4 - ctx.uv.x * 1.7 + ctx.uv.y * 3.1;
        pulse = fx_pow_safe(0.5 + 0.5 * sin(wave_a), 3.2) * ctx.motion;
        pulse_hi = fx_pow_safe(0.5 + 0.5 * sin(wave_b), 5.0) * ctx.motion;
        breathe = sin(phase * 1.9 + ctx.uv.x * 4.0 - ctx.uv.y * 3.2 + lum * 2.4) * 0.032 * ctx.motion
            + pulse * 0.036;
    }

    // Adaptive luminance-modulated ribbon half-width (hairline weave in shadows, lush in highlights).
    let width_scale = 0.78 + 0.44 * ctx.param_a;
    let tonal = clamp(fx_pow_safe(lum, 0.72) + nb.local_contrast * 0.16, 0.0, 1.0);
    let half_w = clamp((0.088 + 0.145 * tonal) * width_scale + breathe, 0.068, 0.275);
    let aa = clamp(1.15 / max(cell_px, 8.0), 0.008, 0.065);

    let ribbon_cov = 1.0 - fx_sstep(half_w - aa, half_w + aa, d_arc);

    // Cylindrical cross-section profile & directional studio specular shading.
    let u = clamp(d_arc / max(half_w, 1e-4), 0.0, 1.0);
    let cyl = sqrt(max(1.0 - u * u, 0.0));
    let rad_dir = fx_norm_safe(v_sel, vec2<f32>(0.70710678, 0.70710678));
    let world_rad = vec2<f32>(select(rad_dir.x, -rad_dir.x, flip), rad_dir.y) * select(-1.0, 1.0, use_arc0);
    let signed_off = select(-1.0, 1.0, r_sel >= 0.5) * u;
    let surf_n = normalize(vec3<f32>(world_rad.x * signed_off, world_rad.y * signed_off, max(cyl, 0.15)));
    let light_dir = normalize(vec3<f32>(-0.48, -0.62, 0.62));
    let n_dot_l = clamp(dot(surf_n, light_dir), 0.0, 1.0);

    let depth_amt = 0.55 + 0.45 * ctx.param_b;
    let rim_groove = 1.0 - fx_sstep(0.68, 0.99, u) * 0.34 * depth_amt;
    let spec = fx_pow_safe(clamp(n_dot_l * 0.72 + cyl * 0.34, 0.0, 1.0), 6.5) * (0.42 + 0.38 * depth_amt);
    let sheen = (0.58 + 0.48 * cyl) * (0.72 + 0.36 * n_dot_l) * rim_groove;

    // Harmonious Oklab palette: deep recessed mosaic bed + illuminated woven ribbons.
    let bed_tint = fx_mix_oklab(vec3<f32>(0.032, 0.038, 0.052), local_rgb * 0.24, 0.38 + 0.42 * ctx.color_mix);
    let tile_edge = min(min(f.x, 1.0 - f.x), min(f.y, 1.0 - f.y));
    let bed_bevel = 0.90 + 0.10 * fx_sstep(0.0, 0.12, tile_edge);
    let shadow_ao = 1.0 - (1.0 - fx_sstep(half_w, half_w + 0.11, d_arc)) * 0.48 * depth_amt;
    let bg_col = bed_tint * bed_bevel * shadow_ao;

    // Lift dark-area ribbons into illuminated hairline filigree so shadows stay crisply woven.
    let shadow_lift = (1.0 - fx_sstep(0.0, 0.42, lum)) * 0.24;
    let tinted_src = fx_mix_oklab(
        ctx.tint * (0.28 + 0.72 * lum),
        local_rgb,
        0.35 + 0.65 * ctx.color_mix
    );
    let ribbon_base = clamp(
        tinted_src * (0.86 + 0.34 * tonal) + fx_mix_oklab(ctx.tint, vec3<f32>(0.82, 0.88, 0.96), 0.45) * shadow_lift,
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
    let hi_col = fx_mix_oklab(ribbon_base, vec3<f32>(0.99, 0.97, 0.94), 0.62);
    var ribbon_col = ribbon_base * sheen + hi_col * spec * (0.65 + 0.35 * tonal);

    // Apply gliding light pulses along the interconnected Truchet curves.
    if (ctx.motion > 0.0001) {
        let core_mask = 1.0 - fx_sstep(0.15, 0.95, u);
        let pulse_col = fx_mix_oklab(hi_col, vec3<f32>(1.0, 0.96, 0.88), 0.55);
        let energy = (pulse * 0.58 + pulse_hi * 0.34) * (0.45 + 0.55 * core_mask);
        ribbon_col = ribbon_col + pulse_col * energy;
    }

    let pulse_halo = select(
        vec3<f32>(0.0),
        fx_mix_oklab(ribbon_base, vec3<f32>(1.0, 0.95, 0.86), 0.5)
            * (1.0 - fx_sstep(half_w, half_w + 0.13, d_arc))
            * (pulse * 0.24 + pulse_hi * 0.14),
        ctx.motion > 0.0001
    );

    let out_col = mix(bg_col + pulse_halo, ribbon_col, ribbon_cov);
    return fx_soft_shoulder(out_col);
}
