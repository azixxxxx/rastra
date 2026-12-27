// MIT - Rastra v2.3.0 FX Mode 75: `chrome` (Sculpted Liquid-Silver Mercury Contour Ribbons)
// 8-tap dual-scale contour relief on quiet deep studio slate with trig-free studio panels,
// obsidian horizon creases for bright-scene legibility, and smooth orbiting studio sheen.

fn chrome_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn chrome_height(c: vec3<f32>) -> f32 {
    let lum = fx_luma(c);
    let pk = max(c.r, max(c.g, c.b));
    return lum * 0.82 + pk * 0.18;
}

fn chrome_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn chrome_env_silver(r_rot: vec3<f32>, band_offset: f32, warmth: f32) -> vec3<f32> {
    let y = clamp(r_rot.y + band_offset, -1.0, 1.0);
    let xz = fx_norm_safe(vec2<f32>(r_rot.x, r_rot.z), vec2<f32>(0.0, 1.0));

    // Pure liquid-mercury studio cyclorama: obsidian -> graphite -> cool mercury -> blazing silver.
    let obsidian = vec3<f32>(0.035, 0.048, 0.075);
    let graphite = vec3<f32>(0.165, 0.205, 0.275);
    let mercury = vec3<f32>(0.76, 0.82, 0.90);
    let silver = vec3<f32>(0.97, 0.985, 1.00);

    var env = obsidian;
    env = mix(env, graphite, fx_sstep(-0.72, -0.18, y));
    env = mix(env, obsidian * 0.85, fx_sstep(-0.16, -0.02, y));
    env = mix(env, silver, fx_sstep(0.01, 0.14, y));
    env = mix(env, mercury, fx_sstep(0.22, 0.56, y));
    env = mix(env, silver * 0.94, fx_sstep(0.68, 0.96, y));

    // Trig-free studio softbox strips via normalized xz dot products against fixed panels.
    let p_key = vec2<f32>(0.84, 0.54);
    let p_rim = vec2<f32>(-0.52, 0.85);
    let key_strip = fx_sstep(0.45, 0.95, dot(xz, p_key))
        * fx_sstep(-0.10, 0.22, y)
        * (1.0 - fx_sstep(0.48, 0.82, y));
    let rim_strip = fx_sstep(0.50, 0.96, dot(xz, p_rim))
        * (1.0 - fx_sstep(0.05, 0.28, abs(y - 0.08)));

    env = env + vec3<f32>(0.32, 0.36, 0.42) * key_strip;
    env = env + vec3<f32>(0.24, 0.28, 0.34) * rim_strip;

    // Optional warm champagne metallic bounce only when param_c > 0.65.
    let warm_amt = fx_sstep(0.65, 1.0, warmth);
    if (warm_amt > 0.001) {
        let warm_band = fx_sstep(-0.58, -0.14, y) * (1.0 - fx_sstep(-0.04, 0.14, y));
        env = env + vec3<f32>(0.34, 0.23, 0.12) * (warm_band * warm_amt);
    }
    return env;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let fine_step = vec2<f32>(1.30 * ctx.px_scale) / ctx.res;
    let wide_r = (4.6 + 2.0 * (1.0 - ctx.param_b)) * ctx.px_scale * clamp(ctx.scale, 0.5, 2.0);
    let wide_step = vec2<f32>(wide_r * 0.70710678) / ctx.res;

    // 4 fine axial + 4 wide diagonal taps (8 mode taps total, reusing ctx.rgb as center).
    let c_l = fx_sample(ctx.uv - vec2<f32>(fine_step.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(fine_step.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, fine_step.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, fine_step.y));

    let w_tl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, -wide_step.y));
    let w_tr = fx_sample(ctx.uv + vec2<f32>(wide_step.x, -wide_step.y));
    let w_bl = fx_sample(ctx.uv + vec2<f32>(-wide_step.x, wide_step.y));
    let w_br = fx_sample(ctx.uv + vec2<f32>(wide_step.x, wide_step.y));

    let hl = chrome_height(c_l);
    let hr = chrome_height(c_r);
    let hu = chrome_height(c_u);
    let hd = chrome_height(c_d);
    let htl = chrome_height(w_tl);
    let htr = chrome_height(w_tr);
    let hbl = chrome_height(w_bl);
    let hbr = chrome_height(w_br);

    let grad_fine = vec2<f32>(hr - hl, hd - hu) * 0.5;
    let d_main = hbr - htl;
    let d_cross = hbl - htr;
    let grad_wide = vec2<f32>(d_main - d_cross, d_main + d_cross) * 0.35355339;

    let mean_luma = (
        ctx.luma * 4.0
        + (fx_luma(c_l) + fx_luma(c_r) + fx_luma(c_u) + fx_luma(c_d)) * 2.0
        + fx_luma(w_tl) + fx_luma(w_tr) + fx_luma(w_bl) + fx_luma(w_br)
    ) * 0.0625;

    let edge = length(grad_fine) * 1.35 + length(grad_wide) * 2.65;
    let ribbon_mask = fx_sstep(0.012, 0.120, edge);
    let crest_mask = fx_sstep(0.040, 0.24, edge);

    // Sculpted 3D contour relief normal (no fake sky/panel curvature on flat backgrounds).
    let g_total = grad_fine * (1.6 + 1.4 * ctx.param_b) + grad_wide * (3.2 + 2.4 * ctx.param_a);
    let n3 = chrome_norm3(vec3<f32>(-g_total.x, -g_total.y, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let v3 = chrome_norm3(
        vec3<f32>((0.5 - ctx.uv.x) * 0.24, (0.5 - ctx.uv.y) * 0.24, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let ndv = clamp(dot(n3, v3), 0.0, 1.0);
    let r_raw = n3 * (2.0 * ndv) - v3;

    // Smart motion: 100% bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let env_yaw = select(0.0, phase * (1.15 + 0.55 * ctx.motion), has_motion);
    let band_shift = select(0.0, phase * 0.95 * ctx.motion, has_motion);

    let cy = cos(env_yaw);
    let sy = sin(env_yaw);
    let r_rot = vec3<f32>(
        r_raw.x * cy + r_raw.z * sy,
        r_raw.y,
        -r_raw.x * sy + r_raw.z * cy
    );

    // Smooth silver ribbon modulation driven by contour relief and luminance.
    let band_freq = (2.1 + 1.8 * ctx.param_a) * FX_PI;
    let wave = sin(mean_luma * band_freq + r_rot.y * 2.0 + band_shift);
    let band_offset = (fx_sstep(-0.75, 0.75, wave) - 0.48) * 0.52;
    let env_col = chrome_env_silver(r_rot, band_offset, ctx.param_c);

    // Dual orbiting studio specular catchlights (squaring only, zero pow()).
    let key_ang = 0.72 + env_yaw * 0.85;
    let l1 = chrome_norm3(
        vec3<f32>(cos(key_ang) * 0.74, 0.58, sin(key_ang) * 0.40 + 0.72),
        vec3<f32>(0.4, 0.6, 0.7)
    );
    let h1 = chrome_norm3(l1 + v3, vec3<f32>(0.0, 0.0, 1.0));
    let spec16 = chrome_pow16(max(dot(n3, h1), 0.0));
    let spec_mercury = spec16 * spec16 * (0.95 + 0.55 * ctx.param_b);

    // Quiet matte deep studio slate field preserving subject tonal hierarchy cleanly.
    let adapted = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let slate_lo = vec3<f32>(0.078, 0.102, 0.155);
    let slate_hi = vec3<f32>(0.155, 0.195, 0.275);
    let slate_sweep = select(
        0.0,
        (0.5 + 0.5 * sin(ctx.uv.x * 4.2 - ctx.uv.y * 2.4 + phase * 1.45)) * 0.095 * ctx.motion,
        has_motion
    );
    let quiet_slate = mix(slate_lo, slate_hi, fx_sstep(0.16, 0.90, mean_luma))
        + adapted * (0.11 + 0.14 * ctx.color_mix)
        + vec3<f32>(0.55, 0.64, 0.78) * slate_sweep;

    // Bright-scene obsidian crease framing so silver ribbons stay razor-legible on bright inputs.
    let dark_crease = fx_sstep(0.52, 0.90, mean_luma) * (1.0 - fx_sstep(0.02, 0.18, abs(r_rot.y + 0.08)));
    let silver_ribbon = mix(env_col, vec3<f32>(0.06, 0.08, 0.12), dark_crease * 0.62);

    // Optional subtle source tinting inside the liquid silver ribbons.
    let src_pk = max(adapted.r, max(adapted.g, adapted.b));
    let src_hue = adapted / max(src_pk, 0.12);
    let ribbon_tint = mix(vec3<f32>(1.0), mix(vec3<f32>(0.90, 0.94, 1.0), src_hue, 0.45), ctx.color_mix * 0.26);
    let silver_final = silver_ribbon * ribbon_tint;

    let ribbon_mix = ribbon_mask * (0.80 + 0.20 * crest_mask);
    var col = mix(quiet_slate, silver_final, ribbon_mix);
    col = col + vec3<f32>(0.96, 0.985, 1.0) * (spec_mercury * (0.35 + 0.85 * ribbon_mask) + crest_mask * 0.34);

    return fx_soft_shoulder(col);
}
