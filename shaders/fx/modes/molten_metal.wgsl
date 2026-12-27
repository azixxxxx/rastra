// MIT - Rastra v2.3.0 FX Mode 79: `molten_metal` (Sculptural Liquid Mercury & Molten Gold/Titanium)

fn molten_fbm2(p: vec2<f32>) -> f32 {
    let n0 = fx_vnoise2(p);
    let p1 = vec2<f32>(p.x * 1.82 - p.y * 0.78, p.x * 0.78 + p.y * 1.82) + vec2<f32>(4.1, 2.9);
    let n1 = fx_vnoise2(p1);
    return n0 * 0.66 + n1 * 0.34;
}

fn molten_height(p: vec2<f32>, flow: f32) -> f32 {
    let drift_a = vec2<f32>(flow * 0.34, -flow * 0.24);
    let drift_b = vec2<f32>(-flow * 0.27, flow * 0.39);
    let warp_x = fx_fbm(p * 0.78 + drift_a + vec2<f32>(1.7, 3.2)) - 0.5;
    let warp_y = fx_fbm(p * 0.78 + drift_b + vec2<f32>(6.4, 1.9)) - 0.5;
    let q = p + vec2<f32>(warp_x, warp_y) * 1.15;
    let ripple = molten_fbm2(q * 1.35 + vec2<f32>(flow * 0.22, flow * 0.16));
    let swell = sin(q.x * 2.35 + flow * 1.10) * cos(q.y * 2.05 - flow * 0.85) * 0.14;
    return ripple + swell;
}

fn molten_studio_env(r: vec3<f32>, warmth: f32, phase: f32) -> vec3<f32> {
    let ry = clamp(r.y, -1.0, 1.0);
    let rx = clamp(r.x, -1.0, 1.0);

    // Chrome-grade dark horizon crease flanked by bright studio softboxes.
    let horizon_band = 1.0 - fx_sstep(0.02, 0.26, abs(ry + 0.05));
    let upper_box = fx_sstep(0.14, 0.68, ry);
    let lower_bounce = fx_sstep(-0.10, -0.72, ry);
    let diag_bar = fx_sstep(0.58, 0.94, 0.5 + 0.5 * sin(rx * 4.2 + ry * 2.8 + phase * 0.95));

    let obsidian = vec3<f32>(0.07, 0.08, 0.11);
    let platinum = vec3<f32>(0.84, 0.89, 0.97);
    let titanium = vec3<f32>(0.42, 0.47, 0.56);
    let molten_gold = vec3<f32>(0.98, 0.71, 0.34);
    let deep_copper = vec3<f32>(0.44, 0.20, 0.09);

    let sky_metal = mix(platinum, molten_gold, warmth * 0.52);
    let ground_metal = mix(titanium, deep_copper, 0.35 + warmth * 0.55);
    let mid_metal = mix(titanium * 0.72, molten_gold * 0.58, warmth * 0.65);

    var env = mix(mid_metal, sky_metal, upper_box);
    env = mix(env, ground_metal, lower_bounce * 0.78);
    env = mix(env, obsidian, horizon_band * 0.72);
    env = env + mix(platinum, molten_gold, warmth * 0.45) * (diag_bar * 0.42);
    return env;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_view = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5);

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0.
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let flow = phase * (0.60 + 0.40 * ctx.motion);

    let density_fac = clamp(ctx.density / 80.0, 0.65, 1.85);
    let freq = clamp(2.55 / max(ctx.scale, 0.25), 1.0, 8.5) * density_fac;
    let p_fluid = p_view * freq + nb.grad * 0.28;

    // Central-difference gradient of viscous domain-warped fluid heightfield.
    let eps = 0.022;
    let h_l = molten_height(p_fluid - vec2<f32>(eps, 0.0), flow);
    let h_r = molten_height(p_fluid + vec2<f32>(eps, 0.0), flow);
    let h_u = molten_height(p_fluid - vec2<f32>(0.0, eps), flow);
    let h_d = molten_height(p_fluid + vec2<f32>(0.0, eps), flow);
    let fluid_grad = vec2<f32>((h_r - h_l) / (2.0 * eps), (h_d - h_u) / (2.0 * eps));

    // Combine image luminance relief with viscous liquid ripples into crisp surface normals.
    let wave_amp = (0.76 + 0.84 * ctx.param_a) * (0.80 + 0.32 * nb.luma);
    let relief_amp = 1.75 + 1.55 * ctx.param_a;
    let n_xy = -(fluid_grad * wave_amp + nb.grad * relief_amp);
    let n_raw = vec3<f32>(n_xy.x, n_xy.y, 1.0);
    let n = n_raw * inverseSqrt(max(dot(n_raw, n_raw), 1e-6));

    // Curved-mirror view vector & reflection vector.
    let v_raw = vec3<f32>(-p_view.x * 0.22, -p_view.y * 0.22, 1.0);
    let v = v_raw * inverseSqrt(max(dot(v_raw, v_raw), 1e-6));
    let ndotv = clamp(dot(n, v), 0.0, 1.0);
    let r = 2.0 * ndotv * n - v;

    // Liquid-reflected underlying scene sample.
    let warp_uv = clamp(ctx.uv + n.xy * (0.022 + 0.018 * ctx.param_a), vec2<f32>(0.0), vec2<f32>(1.0));
    let refl_src = fx_sample_rgb(warp_uv, clamp(ctx.chroma + 0.05, 0.0, 1.0));
    let src_mix = mix(ctx.rgb, refl_src, 0.72);
    let src_luma = fx_luma(src_mix);

    // High-gloss metallic Fresnel (Schlick approximation without raw pow).
    let om = 1.0 - ndotv;
    let om2 = om * om;
    let fresnel = clamp(0.18 + 0.82 * (om2 * om2 * om), 0.0, 1.0);

    // Studio environment reflection tinted by image palette & alloy warmth.
    let warmth = clamp(ctx.param_b, 0.0, 1.0);
    let env_col = molten_studio_env(r, warmth, phase);

    // Preserve dark-wallpaper gleam (dark gallium / obsidian mercury rather than flat black).
    let lifted_src = clamp(src_mix * 1.08 + vec3<f32>(0.08, 0.09, 0.12), vec3<f32>(0.0), vec3<f32>(1.0));
    let palette_tint = mix(vec3<f32>(0.78, 0.82, 0.89), lifted_src, ctx.color_mix);
    let body_weight = 0.34 + 0.56 * fx_sstep(0.02, 0.92, src_luma);
    let metal_base = env_col * palette_tint * (0.72 + 0.42 * body_weight);

    // Blend subtle refracted image core with high-gloss liquid reflection via Fresnel.
    let gallium_floor = mix(vec3<f32>(0.06, 0.07, 0.10), src_mix * 0.64, ctx.color_mix * 0.85);
    let bright_gleam = src_mix * fx_sstep(0.62, 0.98, src_luma) * 0.28;
    var col = mix(gallium_floor * 0.55 + metal_base * 0.72, metal_base * 1.18 + env_col * 0.16, fresnel) + bright_gleam;

    // Dual studio specular highlights: warm copper/gold key + cool platinum/mercury rim.
    let gloss = 0.65 + 0.75 * ctx.param_c;

    let l1_ang = 0.72 + phase * 0.52;
    let l1_raw = vec3<f32>(cos(l1_ang) * 0.74, sin(l1_ang) * 0.42 + 0.46, 0.80);
    let l1 = l1_raw * inverseSqrt(max(dot(l1_raw, l1_raw), 1e-6));
    let h1_raw = l1 + v;
    let h1 = h1_raw * inverseSqrt(max(dot(h1_raw, h1_raw), 1e-6));
    let ndoth1 = clamp(dot(n, h1), 0.0, 1.0);
    let spec1_broad = fx_pow_safe(ndoth1, 16.0);
    let spec1_sharp = fx_pow_safe(ndoth1, 88.0);

    let l2_ang = -2.35 - phase * 0.40;
    let l2_raw = vec3<f32>(cos(l2_ang) * 0.78, sin(l2_ang) * 0.44 - 0.30, 0.74);
    let l2 = l2_raw * inverseSqrt(max(dot(l2_raw, l2_raw), 1e-6));
    let h2_raw = l2 + v;
    let h2 = h2_raw * inverseSqrt(max(dot(h2_raw, h2_raw), 1e-6));
    let ndoth2 = clamp(dot(n, h2), 0.0, 1.0);
    let spec2_broad = fx_pow_safe(ndoth2, 20.0);
    let spec2_sharp = fx_pow_safe(ndoth2, 104.0);

    let warm_spec_col = mix(vec3<f32>(1.0, 0.73, 0.40), vec3<f32>(1.0, 0.84, 0.56), warmth);
    let cool_spec_col = vec3<f32>(0.76, 0.88, 1.0);

    let warm_spec = warm_spec_col * (spec1_broad * 0.34 + spec1_sharp * 0.92) * (0.72 + 0.48 * warmth);
    let cool_spec = cool_spec_col * (spec2_broad * 0.30 + spec2_sharp * 0.86) * (1.12 - 0.34 * warmth);

    // Crisp molten crest rim along image edges & grazing Fresnel angles.
    let edge_glint = fx_sstep(0.03, 0.24, nb.edge) * (0.20 + 0.45 * fresnel);
    let rim_col = mix(cool_spec_col, warm_spec_col, 0.45 + 0.35 * warmth) * mix(vec3<f32>(1.0), lifted_src, ctx.color_mix * 0.45);

    col = col + (warm_spec + cool_spec) * gloss + rim_col * edge_glint * 0.35;
    return fx_soft_shoulder(col);
}
