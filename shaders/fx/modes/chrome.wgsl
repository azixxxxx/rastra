// MIT - Rastra v2.3.0 FX Mode 75: `chrome`
// Liquid mirror-polished studio chrome: smooth 3D luminance/gradient relief normal,
// cyclic solarized S-curve chrome bands, cool-silver / sky-blue / warm-amber studio
// horizon environment map, crisp specular edge catchlights, and orbiting studio light.

fn chrome_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn chrome_pow4(x: f32) -> f32 {
    let x2 = x * x;
    return x2 * x2;
}

fn chrome_pow16(x: f32) -> f32 {
    let x4 = chrome_pow4(x);
    let x8 = x4 * x4;
    return x8 * x8;
}

fn chrome_env_map(dir: vec3<f32>, band_offset: f32, warmth: f32) -> vec3<f32> {
    let y = clamp(dir.y + band_offset, -1.0, 1.0);
    let az = fx_atan2_safe(dir.x, dir.z);

    // High-contrast luxury studio cyclorama:
    // smoked titanium nadir -> warm champagne-amber bounce -> dark obsidian horizon line
    // -> razor-bright silver-white softbox strip -> cool steel sky-blue dome -> platinum zenith.
    let nadir = vec3<f32>(0.09, 0.11, 0.16);
    let amber_low = mix(vec3<f32>(0.42, 0.31, 0.22), vec3<f32>(0.86, 0.56, 0.28), warmth);
    let horizon_dark = vec3<f32>(0.04, 0.06, 0.09);
    let silver_strip = vec3<f32>(0.97, 0.98, 1.00);
    let sky_blue = mix(vec3<f32>(0.24, 0.46, 0.74), vec3<f32>(0.32, 0.54, 0.80), 1.0 - warmth * 0.4);
    let zenith = vec3<f32>(0.84, 0.89, 0.96);

    var env = nadir;
    env = mix(env, amber_low, fx_sstep(-0.78, -0.14, y));
    env = mix(env, horizon_dark, fx_sstep(-0.14, -0.02, y));
    env = mix(env, silver_strip, fx_sstep(0.01, 0.12, y));
    env = mix(env, sky_blue, fx_sstep(0.18, 0.46, y));
    env = mix(env, zenith, fx_sstep(0.64, 0.96, y));

    // Orbiting studio softbox panels for crisp curved specular bands across relief.
    let strip_cool = fx_sstep(0.42, 0.95, cos(az - 0.55))
        * fx_sstep(0.04, 0.24, y)
        * (1.0 - fx_sstep(0.44, 0.78, y));
    let strip_warm = fx_sstep(0.46, 0.96, cos(az + 2.10))
        * fx_sstep(-0.52, -0.14, y)
        * (1.0 - fx_sstep(-0.04, 0.12, y));
    let rim_band = fx_sstep(0.60, 0.97, cos(az * 2.0 + 0.85))
        * (1.0 - fx_sstep(0.04, 0.22, abs(y - 0.10)));

    env = env + vec3<f32>(0.34, 0.40, 0.48) * strip_cool;
    env = env + mix(vec3<f32>(0.22, 0.16, 0.10), vec3<f32>(0.42, 0.27, 0.12), warmth) * strip_warm;
    env = env + vec3<f32>(0.28, 0.30, 0.34) * rim_band;
    return env;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);

    // 8-tap isotropic wide height kernel for silky liquid-metal bevels without 8-bit gradient banding.
    let wide_r = (3.4 + 2.6 * (1.0 - ctx.param_b)) * ctx.px_scale * clamp(ctx.scale, 0.5, 2.0);
    let sw = vec2<f32>(wide_r) / ctx.res;
    let sd = sw * 0.70710678;

    let wl = fx_luma(fx_sample(ctx.uv + vec2<f32>(-sw.x, 0.0)));
    let wr = fx_luma(fx_sample(ctx.uv + vec2<f32>(sw.x, 0.0)));
    let wu = fx_luma(fx_sample(ctx.uv + vec2<f32>(0.0, -sw.y)));
    let wd = fx_luma(fx_sample(ctx.uv + vec2<f32>(0.0, sw.y)));
    let wtl = fx_luma(fx_sample(ctx.uv + vec2<f32>(-sd.x, -sd.y)));
    let wtr = fx_luma(fx_sample(ctx.uv + vec2<f32>(sd.x, -sd.y)));
    let wbl = fx_luma(fx_sample(ctx.uv + vec2<f32>(-sd.x, sd.y)));
    let wbr = fx_luma(fx_sample(ctx.uv + vec2<f32>(sd.x, sd.y)));

    let luma_wide = ((wl + wr + wu + wd) * 2.0 + (wtl + wtr + wbl + wbr) + nb.mean_luma * 4.0) * 0.0625;
    let wide_gx = ((wr - wl) * 2.0 + (wtr - wtl) + (wbr - wbl)) * 0.1875;
    let wide_gy = ((wd - wu) * 2.0 + (wbl - wtl) + (wbr - wtr)) * 0.1875;
    let wide_grad = vec2<f32>(wide_gx, wide_gy);

    // Sculpt smooth 3D relief normal with subtle cylindrical studio-panel curvature
    // so flat dark regions gleam like polished gunmetal/titanium instead of flat black.
    let relief = 2.8 + 2.2 * ctx.param_a;
    let detail = 1.5 + 1.4 * ctx.param_b;
    let g_total = nb.grad * detail + wide_grad * relief;
    let panel_curve = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(0.52, 0.42);
    let n3 = chrome_norm3(
        vec3<f32>(-g_total.x - panel_curve.x, -g_total.y - panel_curve.y, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );

    // Perspective view vector and mirror reflection vector.
    let v3 = chrome_norm3(
        vec3<f32>((0.5 - ctx.uv.x) * 0.36, (0.5 - ctx.uv.y) * 0.36, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let ndv = clamp(dot(n3, v3), 0.0, 1.0);
    let r_raw = n3 * (2.0 * ndv) - v3;

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0;
    // when ctx.motion > 0.0, studio lighting & reflections smoothly orbit across the metallic relief.
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, ctx.time * (0.80 + 0.50 * ctx.motion), has_motion);
    let env_yaw = select(0.0, phase * 1.05, has_motion);
    let env_pitch = select(0.0, sin(phase * 0.70) * 0.12 * ctx.motion, has_motion);
    let band_shift = select(0.0, phase * 0.75 * ctx.motion, has_motion);

    let cy = cos(env_yaw);
    let sy = sin(env_yaw);
    let r_rot = vec3<f32>(
        r_raw.x * cy + r_raw.z * sy,
        r_raw.y,
        -r_raw.x * sy + r_raw.z * cy
    );

    // Cyclic solarized S-curve chrome bands mapped over smoothed luminance + reflection angle.
    let smooth_luma = mix(nb.mean_luma, luma_wide, 0.65);
    let band_freq = (2.2 + 2.0 * ctx.param_a) * FX_PI;
    let wave_primary = sin(smooth_luma * band_freq + r_rot.y * 1.85 + band_shift);
    let wave_harm = sin(smooth_luma * band_freq * 1.75 - r_rot.x * 1.25 - band_shift * 0.55);
    let band_s = fx_sstep(-0.78, 0.78, wave_primary * 0.78 + wave_harm * 0.22);

    // Keep dark regions anchored near the sleek gunmetal/horizon band while mid-to-bright
    // regions sweep richly across the silver softbox, sky-blue dome, and warm-amber bounce.
    let band_amp = mix(0.32, 0.78, fx_sstep(0.04, 0.45, smooth_luma + nb.edge * 1.8));
    let band_offset = (band_s - 0.52) * band_amp + env_pitch;

    // Sample luxury cool-silver / sky-blue / warm-amber studio environment map.
    let env_col = chrome_env_map(r_rot, band_offset, ctx.param_c);

    // Gleaming gunmetal/titanium floor for dark regions -> full mirror chrome on lit surfaces.
    let tonal_weight = mix(0.28, 1.0, fx_sstep(0.02, 0.68, smooth_luma + 0.14 * band_s));
    let gunmetal_sheen = vec3<f32>(0.10, 0.13, 0.18) * (0.45 + 0.55 * (1.0 - ndv));
    let metallic_base = env_col * tonal_weight + gunmetal_sheen * (1.0 - tonal_weight * 0.75);

    // Dual orbiting studio key & warm rim specular lights (multiplication-only specular).
    let key_ang = 0.68 + env_yaw * 0.90;
    let rim_ang = -2.20 + env_yaw * 0.65;
    let l1 = chrome_norm3(
        vec3<f32>(cos(key_ang) * 0.74, 0.56 + env_pitch * 0.45, sin(key_ang) * 0.42 + 0.74),
        vec3<f32>(0.4, 0.6, 0.7)
    );
    let l2 = chrome_norm3(
        vec3<f32>(cos(rim_ang) * 0.80, -0.34 - env_pitch * 0.35, sin(rim_ang) * 0.40 + 0.66),
        vec3<f32>(-0.5, -0.3, 0.8)
    );
    let h1 = chrome_norm3(l1 + v3, vec3<f32>(0.0, 0.0, 1.0));
    let h2 = chrome_norm3(l2 + v3, vec3<f32>(0.0, 0.0, 1.0));

    let s1_16 = chrome_pow16(max(dot(n3, h1), 0.0));
    let spec_cool = s1_16 * s1_16;
    let spec_warm = chrome_pow16(max(dot(n3, h2), 0.0));

    // Crisp specular edge catchlights aligned with the orbiting key light.
    let light_2d = fx_norm_safe(vec2<f32>(l1.x, -l1.y), vec2<f32>(0.6, -0.8));
    let edge_align = 0.32 + 0.68 * max(dot(nb.normal, light_2d), 0.0);
    let edge_catch = fx_sstep(0.022, 0.19, nb.edge) * edge_align * (0.62 + 0.58 * ctx.param_b);

    // Grazing-angle metallic Fresnel sheen.
    let f0 = 1.0 - ndv;
    let fresnel = f0 * f0 * f0;

    // Graceful source color reflection via ctx.color_mix (preserves pure silver catchlights).
    let src_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let src_norm = ctx.rgb / max(src_peak, 0.08);
    let src_chroma = fx_sstep(0.06, 0.32, src_peak - min(ctx.rgb.r, min(ctx.rgb.g, ctx.rgb.b)));
    let color_tint = mix(
        vec3<f32>(1.0),
        mix(vec3<f32>(0.90, 0.94, 1.0), src_norm, 0.85),
        ctx.color_mix * (0.32 + 0.60 * src_chroma)
    );

    var col = metallic_base * color_tint;
    col = mix(col, mix(col, ctx.rgb * 1.12, 0.30), ctx.color_mix * 0.42);
    col = col + vec3<f32>(0.96, 0.98, 1.00) * (spec_cool * (0.85 + 0.55 * ctx.param_b) + edge_catch * 0.68);
    col = col + mix(vec3<f32>(0.85, 0.72, 0.54), vec3<f32>(1.00, 0.76, 0.46), ctx.param_c) * (spec_warm * 0.40);
    col = col + vec3<f32>(0.64, 0.78, 0.94) * (fresnel * 0.22);

    return fx_soft_shoulder(col);
}
