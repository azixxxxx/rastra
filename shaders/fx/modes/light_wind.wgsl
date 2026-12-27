// MIT - Rastra v2.3.0 FX Mode 72: `light_wind` (LIGHT WIND — Poetic Luminous Wind Trails)
// Asymmetric 10-tap upwind curved streamline streaks weighted by highlights & glowing edges,
// prismatic golden-to-cyan sheen, silky atmospheric wind ribbons, and smooth gust surges.

fn lw_rot2(v: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let uv = ctx.uv;
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let p_asp = vec2<f32>(uv.x * aspect, uv.y);

    // 100% bit-exact static when ctx.motion == 0.0; smooth gust phase when motion > 0.0.
    let active_motion = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(active_motion, ctx.speed);

    // Neighborhood analysis for glowing edges & highlight saliency.
    let nb = fx_neighborhood(uv, res);

    // Base wind direction: gentle upward-right breeze at default param_b = 0.5.
    let base_angle = (ctx.param_b - 0.5) * 1.35 - 0.24;
    let base_dir = vec2<f32>(cos(base_angle), sin(base_angle));
    let base_perp = vec2<f32>(-base_dir.y, base_dir.x);

    // Curved wind-gust shear field via fBM, surging downwind when motion > 0.0.
    let advect = base_dir * (phase * 0.72);
    let shear_coord = p_asp * 2.1 - advect;
    let shear_n = fx_fbm(shear_coord) - 0.5;
    let gust_coord = p_asp * 1.35 - base_dir * (phase * 1.15) + base_perp * (shear_n * 0.52);
    let gust_n = fx_fbm(gust_coord);

    // Traveling luminous gust wave when motion > 0.0 (exact static 0.5 when motion == 0.0).
    let along_coord = dot(p_asp, base_dir);
    let across_coord = dot(p_asp, base_perp);
    let gust_wave = select(
        0.5,
        0.5 + 0.5 * sin(along_coord * 4.2 - phase * 2.85 + shear_n * 3.1),
        active_motion > 0.0
    );
    let gust_surge = mix(
        0.74 + 0.52 * gust_n,
        0.42 + 1.18 * gust_n * (0.45 + 0.85 * gust_wave),
        active_motion
    );

    // Gently curved local wind streamline direction.
    let bend_angle = shear_n * (0.50 + 0.42 * active_motion)
        + select(0.0, sin(across_coord * 4.2 - phase * 1.95) * 0.22 * active_motion, active_motion > 0.0);
    let wind_dir = lw_rot2(base_dir, bend_angle);
    let wind_perp = vec2<f32>(-wind_dir.y, wind_dir.x);

    // Upwind 10-tap exponentially decaying asymmetric streak along curved streamline.
    // Progressive quadratic step spacing keeps near-source highlights silky with zero stepping.
    let reach_px = (52.0 + 70.0 * ctx.param_a) * clamp(ctx.scale, 0.35, 2.2) * ctx.px_scale * (0.76 + 0.42 * gust_surge);
    let px_to_uv = vec2<f32>(1.0 / max(res.x, 1.0), 1.0 / max(res.y, 1.0));
    let base_step = (reach_px / 10.0) * px_to_uv;

    // Purely spatial IGN jitter (static at motion == 0.0) smooths tap intervals into silk.
    let j1 = fx_ign(uv * res);
    let j2 = fx_ign(uv * res + vec2<f32>(23.0, 41.0)) - 0.5;
    var walk_uv = uv - wind_dir * (base_step * (0.25 + 0.65 * j1))
        + wind_perp * (px_to_uv * (j2 * 1.4 * ctx.px_scale));
    var cur_dir = wind_dir;

    var streak_acc = vec3<f32>(0.0, 0.0, 0.0);
    var streak_wsum = 0.0;
    var edge_streak_acc = vec3<f32>(0.0, 0.0, 0.0);
    var prev_lum = nb.luma;

    let decay_k = mix(2.45, 1.72, ctx.param_a);
    let prism_amt = 0.38 + 0.56 * ctx.param_c;

    // Prismatic golden-to-cyan sheen endpoints.
    let warm_gold = vec3<f32>(1.18, 0.93, 0.58);
    let cool_cyan = vec3<f32>(0.48, 0.98, 1.22);

    for (var i = 1; i <= 10; i = i + 1) {
        let u = (f32(i) - 0.5 + 0.35 * j1) / 10.0;
        let decay = exp(-u * decay_k);

        let tap_rgb = fx_sample(walk_uv);
        let tap_lum = fx_luma(tap_rgb);
        let tap_max = max(tap_rgb.r, max(tap_rgb.g, tap_rgb.b));
        let tap_min = min(tap_rgb.r, min(tap_rgb.g, tap_rgb.b));
        let tap_sat = clamp(tap_max - tap_min, 0.0, 1.0);

        // Highlight & colorful light-source weight + smooth upwind edge contrast energy.
        let hi_w = fx_sstep(0.24, 0.88, tap_lum);
        let vivid_w = tap_sat * fx_sstep(0.10, 0.56, tap_lum);
        let step_edge = fx_sstep(0.04, 0.28, abs(tap_lum - prev_lum));
        let emit_w = clamp(hi_w * 0.96 + vivid_w * 0.60 + step_edge * 0.30, 0.0, 1.35);

        // Subtle golden near-source to cyan far-tail prismatic tint along the wind trail.
        let prism_tint = mix(warm_gold, cool_cyan, fx_sstep(0.10, 0.88, u));
        let tinted_tap = mix(tap_rgb, tap_rgb * prism_tint, prism_amt * (0.40 + 0.60 * u));

        let w = decay * (0.12 + 0.88 * emit_w);
        streak_acc = streak_acc + tinted_tap * w;
        streak_wsum = streak_wsum + decay;

        // Delicate glowing edge-streak component with prismatic sheen.
        edge_streak_acc = edge_streak_acc + tinted_tap * (decay * step_edge * (0.38 + 0.62 * tap_lum));

        prev_lum = tap_lum;

        // Curve streamline progressively upwind using wind-shear curvature & denser near-source spacing.
        let curve_step = (shear_n * 0.13 + (u - 0.45) * 0.045) * (1.0 + 0.52 * active_motion);
        cur_dir = lw_rot2(cur_dir, curve_step);
        let step_mult = 0.58 + 0.88 * u;
        walk_uv = walk_uv - cur_dir * (base_step * step_mult);
    }

    let streak_avg = streak_acc / max(streak_wsum, 0.001);
    let edge_trail = edge_streak_acc * 0.34;

    // Silky anisotropic atmospheric light-wind ribbons aligned to the curved streamline.
    let rib_u = dot(p_asp, wind_dir) * 1.05 - phase * 1.05;
    let rib_v = dot(p_asp, wind_perp) * 5.2 + shear_n * 2.1;
    let rib_f1 = fx_fbm(vec2<f32>(rib_u, rib_v));
    let rib_f2 = fx_fbm(vec2<f32>(rib_u * 1.68 - phase * 0.78 + 3.1, rib_v * 1.42 - 1.7));
    let rib_band = fx_sstep(0.38, 0.82, rib_f1 * 0.60 + rib_f2 * 0.40);
    let rib_fine = fx_sstep(0.52, 0.88, rib_f2);
    let ribbon_mask = (rib_band * 0.72 + rib_fine * 0.58) * (0.48 + 0.68 * gust_surge);

    // Anchor ribbons to scene light & edges so they feel optically bound to the wallpaper.
    let trail_lum = fx_luma(streak_avg);
    let scene_anchor = clamp(0.28 + 0.68 * trail_lum + 0.55 * nb.saliency + 0.44 * nb.edge, 0.0, 1.40);
    let rib_prism = mix(cool_cyan, warm_gold, fx_sstep(0.22, 0.82, rib_f1 * 0.7 + gust_wave * 0.3));
    let rib_color = mix(
        rib_prism,
        max(streak_avg, vec3<f32>(0.24, 0.30, 0.40)) * mix(cool_cyan, warm_gold, rib_f2),
        0.54
    );
    let ribbon_glow = rib_color * (ribbon_mask * scene_anchor * (0.24 + 0.28 * ctx.param_c));

    // Crisp local edge rim catching the wind with subtle golden/cyan directional sheen.
    let wind_align = abs(dot(nb.tangent, wind_dir));
    let edge_sheen_col = mix(warm_gold, cool_cyan, wind_align);
    let local_edge_glow = mix(nb.rgb, nb.rgb * edge_sheen_col + edge_sheen_col * 0.16, prism_amt)
        * (fx_sstep(0.04, 0.28, nb.edge) * (0.18 + 0.32 * nb.saliency + 0.24 * gust_surge));

    // Combine crisp underlying image with luminous upwind streaks and silky atmospheric glow.
    let trail_strength = (0.50 + 0.54 * ctx.param_a) * (0.78 + 0.38 * gust_surge);
    let total_light = streak_avg * trail_strength + edge_trail * (0.42 + 0.38 * ctx.param_c)
        + ribbon_glow + local_edge_glow;

    // Preserve crisp original image; blend light-wind smoothly via hybrid screen + additive lift.
    let base_rgb = ctx.rgb;
    let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - base_rgb) * (vec3<f32>(1.0) - clamp(total_light * 0.74, vec3<f32>(0.0), vec3<f32>(0.92)));
    let lifted = mix(base_rgb + total_light * 0.64, screened + total_light * 0.30, 0.55);

    // Honor ctx.color_mix & ctx.tint gracefully.
    let mono_luma = fx_luma(lifted);
    let tinted = ctx.tint * mono_luma * 1.12;
    let mixed = mix(tinted, lifted, ctx.color_mix);

    // Smooth highlight rolloff preserving hue and preventing dark scenes from washing out or crushing.
    return fx_soft_shoulder(mixed);
}
