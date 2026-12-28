// MIT - Rastra v2.4.0 FX Mode 75: `chrome` (Sculpted Liquid-Mercury Studio Chrome)
// 6-tap denoised hex-ring normal reconstruction (7 taps chroma=0 / 9 taps chroma>0 <= 10),
// full-surface studio HDRI cyclorama reflection, obsidian dark-scene depth guard,
// crisp horizon specular bands, and sliders: CYCLE (param_a), RELIEF (param_b), MIX (param_c).

fn chrome_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn chrome_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn chrome_studio_env(r: vec3<f32>, lum_curve: f32, cycle_k: f32, phase_shift: f32) -> vec3<f32> {
    let y = clamp(r.y, -1.0, 1.0);
    let xz = fx_norm_safe(vec2<f32>(r.x, r.z), vec2<f32>(0.0, 1.0));

    // High-contrast studio chrome cyclorama: obsidian floor -> razor silver horizon -> cool steel dome.
    let obsidian = vec3<f32>(0.022, 0.028, 0.042);
    let gunmetal = vec3<f32>(0.115, 0.135, 0.175);
    let steel = vec3<f32>(0.54, 0.61, 0.70);
    let mercury = vec3<f32>(0.93, 0.96, 1.00);

    // Combine surface reflection elevation with tone-mapped metallic curvature bands (CYCLE).
    // Damp wave oscillation in bright highlights and monotonically lift brights into silver dome
    // so solar discs & bright skies never invert into dark obsidian bullseyes.
    let hi_protect = fx_sstep(0.70, 0.96, lum_curve);
    let band_freq = (1.5 + 2.2 * cycle_k) * FX_PI;
    let wave = cos(lum_curve * band_freq + y * 2.4 + r.x * 0.85 + phase_shift) * (1.0 - 0.82 * hi_protect);
    let base_hy = y + wave * 0.34 + (lum_curve - 0.44) * 0.54;
    let horizon_y = clamp(mix(base_hy, max(base_hy, 0.22 + 0.62 * hi_protect), hi_protect), -1.0, 1.0);

    var env = obsidian;
    env = mix(env, gunmetal, fx_sstep(-0.82, -0.22, horizon_y));
    // Smooth wide obsidian horizon crease right below the bright studio horizon (zero 8-bit stepping).
    env = mix(env, obsidian * 0.78, fx_sstep(-0.26, -0.04, horizon_y) * (1.0 - fx_sstep(-0.02, 0.10, horizon_y)));
    // Liquid-silver studio horizon band.
    env = mix(env, mercury, fx_sstep(-0.02, 0.20, horizon_y));
    // Cool sculpted steel upper dome transitioning into crisp overhead softbox.
    env = mix(env, steel, fx_sstep(0.26, 0.58, horizon_y) * (1.0 - 0.55 * hi_protect));
    env = mix(env, mercury * 0.98, fx_sstep(0.66, 0.94, horizon_y));

    // Directional studio softbox reflector strips (trig-free dot products).
    let p_key = vec2<f32>(0.8387, 0.5446);
    let p_rim = vec2<f32>(-0.5446, 0.8387);
    let key_box = fx_sstep(0.32, 0.88, dot(xz, p_key))
        * fx_sstep(0.06, 0.34, horizon_y)
        * (1.0 - fx_sstep(0.58, 0.88, horizon_y));
    let rim_box = fx_sstep(0.38, 0.92, dot(xz, p_rim))
        * (1.0 - fx_sstep(0.06, 0.30, abs(horizon_y - 0.12)));

    env = env + vec3<f32>(0.38, 0.43, 0.50) * key_box;
    env = env + vec3<f32>(0.26, 0.32, 0.40) * rim_box;
    return clamp(env, vec3<f32>(0.0), vec3<f32>(1.35));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / ctx.res;
    let r_px = (1.30 + 0.65 * (1.0 - ctx.param_b)) * ctx.px_scale * clamp(ctx.scale, 0.55, 1.85);
    let rad = vec2<f32>(r_px) * inv_res;

    // 6-tap isotropic hex ring around center (reuses ctx.rgb/ctx.luma -> 7/9 taps <= 10).
    let d0 = vec2<f32>(1.0, 0.0);
    let d1 = vec2<f32>(0.5, 0.8660254);
    let d2 = vec2<f32>(-0.5, 0.8660254);
    let d3 = vec2<f32>(-1.0, 0.0);
    let d4 = vec2<f32>(-0.5, -0.8660254);
    let d5 = vec2<f32>(0.5, -0.8660254);

    let l0 = ctx.luma;
    let l1 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d0 * rad)));
    let l2 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d1 * rad)));
    let l3 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d2 * rad)));
    let l4 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d3 * rad)));
    let l5 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d4 * rad)));
    let l6 = fx_luma(fx_sample(fx_mirror_uv(ctx.uv + d5 * rad)));

    let l_mean = (l0 * 2.0 + l1 + l2 + l3 + l4 + l5 + l6) * 0.125;

    // Bilateral-damped isotropic hex gradient (smooths 1px window static on DARK while keeping crisp edges).
    let df1 = l1 - l0;
    let df2 = l2 - l0;
    let df3 = l3 - l0;
    let df4 = l4 - l0;
    let df5 = l5 - l0;
    let df6 = l6 - l0;
    let w1 = 0.35 + 0.65 * exp(-df1 * df1 * 18.0);
    let w2 = 0.35 + 0.65 * exp(-df2 * df2 * 18.0);
    let w3 = 0.35 + 0.65 * exp(-df3 * df3 * 18.0);
    let w4 = 0.35 + 0.65 * exp(-df4 * df4 * 18.0);
    let w5 = 0.35 + 0.65 * exp(-df5 * df5 * 18.0);
    let w6 = 0.35 + 0.65 * exp(-df6 * df6 * 18.0);

    let g_raw = (d0 * (df1 * w1) + d1 * (df2 * w2) + d2 * (df3 * w3)
        + d3 * (df4 * w4) + d4 * (df5 * w5) + d5 * (df6 * w6)) * 0.33333334;
    let g_gain = clamp(0.32 / max(l_mean, 0.16), 1.0, 2.0);
    var g = g_raw * g_gain;
    let g_len = length(g);
    let g_cap = 0.52 + 0.72 * ctx.param_b;
    g = g * min(1.0, g_cap / max(g_len, 1e-5));

    let edge_mask = fx_sstep(0.015, 0.14, g_len);
    let dg = fx_sstep(0.045, 0.20, l0);
    let dg_mean = fx_sstep(0.055, 0.24, l_mean);

    // Gate sub-threshold 1/255 8-bit gradient steps before normal reconstruction (mirror-smooth water/sky!).
    let g_clean = g * (0.06 + 0.94 * fx_sstep(0.010, 0.038, g_len));

    // 3D liquid-mercury surface normal driven by RELIEF (param_b).
    let relief_k = 3.2 + 7.2 * ctx.param_b;
    let n3 = chrome_norm3(vec3<f32>(-g_clean.x * relief_k, -g_clean.y * relief_k, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let v3 = chrome_norm3(
        vec3<f32>((0.5 - ctx.uv.x) * 0.28, (0.5 - ctx.uv.y) * 0.28, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let ndv = clamp(dot(n3, v3), 0.05, 1.0);
    let r_raw = chrome_norm3(n3 * (2.0 * ndv) - v3, vec3<f32>(0.0, 0.0, 1.0));

    // Bit-exact static when ctx.motion == 0.0; smooth orbiting studio HDRI when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let yaw = select(0.0, phase * (0.95 + 0.90 * ctx.param_a) * ctx.motion, has_motion);
    let band_shift = select(0.0, phase * (1.15 + 0.85 * ctx.param_a) * ctx.motion, has_motion);

    let cy = cos(yaw);
    let sy = sin(yaw);
    let r_rot = vec3<f32>(
        r_raw.x * cy + r_raw.z * sy,
        r_raw.y,
        -r_raw.x * sy + r_raw.z * cy
    );

    // Full-surface studio chrome reflection: smoothed luma on smooth gradients, crisp l0 on edges.
    let lum_detail = clamp(mix(l_mean, l0, 0.22 + 0.48 * edge_mask), 0.0, 1.0);
    let env_raw = chrome_studio_env(r_rot, lum_detail, ctx.param_a, band_shift);

    // Schlick Fresnel (conductor F0 = 0.62..0.98) for authentic chrome grazing sheen.
    let om = 1.0 - ndv;
    let om2 = om * om;
    let fresnel = clamp(0.62 + 0.38 * (om2 * om2 * om), 0.0, 1.0);

    // Preserve dark midnight obsidian floor while lighting up contours & lit surfaces like liquid silver.
    let dark_att = mix(0.055, 1.0, max(dg_mean, max(dg * 0.85, edge_mask * 0.72)));
    let hi_tame = 1.0 - 0.28 * fx_sstep(0.76, 0.97, l_mean);
    let chrome_env = env_raw * (0.48 + 0.52 * fresnel) * dark_att;

    // Dual crisp studio specular catchlights (squaring only).
    let key_ang = 0.76 + yaw * 0.80;
    let l_key = chrome_norm3(
        vec3<f32>(cos(key_ang) * 0.72, 0.56, sin(key_ang) * 0.38 + 0.72),
        vec3<f32>(0.4, 0.6, 0.7)
    );
    let h_key = chrome_norm3(l_key + v3, vec3<f32>(0.0, 0.0, 1.0));
    let sp16 = chrome_pow16(clamp(dot(n3, h_key), 0.0, 1.0));
    let spec = (sp16 * sp16 * 1.15 + sp16 * 0.18) * (0.35 + 0.75 * ctx.param_b)
        * (0.12 + 0.88 * max(dg, edge_mask)) * hi_tame;

    // Subtle metallic source-hue reflection tint so colorful subjects feel chrome-plated, not dead gray.
    let src = ctx.rgb;
    let src_pk = max(src.r, max(src.g, src.b));
    let src_hue = clamp(src / max(src_pk, 0.12), vec3<f32>(0.0), vec3<f32>(1.25));
    let metal_tint = mix(vec3<f32>(0.95, 0.97, 1.0), mix(vec3<f32>(0.92, 0.95, 1.0), src_hue, 0.42), ctx.color_mix * 0.65);

    // Crisp micro-detail anchoring gated above 8-bit gradient noise keeps typography sharp & gradients silky!
    let l_diff = l0 - l_mean;
    let micro_gate = fx_sstep(0.009, 0.032, abs(l_diff));
    let micro_d = clamp(l_diff * (1.35 + 0.85 * ctx.param_b), -0.35, 0.35) * micro_gate;
    let chrome_col = clamp(chrome_env * metal_tint + vec3<f32>(micro_d * (0.42 + 0.58 * dg_mean)), vec3<f32>(0.0), vec3<f32>(1.4))
        + vec3<f32>(0.96, 0.985, 1.0) * (spec + edge_mask * fresnel * 0.16 * dark_att * hi_tame);

    // MIX (param_c): 0.0 -> source, 0.5 -> bold iconic liquid chrome (~76%), 1.0 -> 100% pure chrome.
    let mix_amt = clamp(fx_pow_safe(clamp(ctx.param_c, 0.0, 1.0), 0.42), 0.0, 1.0);
    let out_col = mix(src, chrome_col, mix_amt);
    return fx_soft_shoulder(clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.4)));
}
