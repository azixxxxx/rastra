// MIT - Rastra v2.4.0 FX Mode 88: `lofi` (35mm Kodak Portra / CineStill Analog Film)
// Razor-sharp native luma with gentle chroma-only dye-cloud rolloff (ZERO luma blur!),
// deep clean cinema shadows (ZERO milky gray wash!), CineStill crimson-amber highlight halation,
// and organic luma-weighted 35mm micro-grain (5 taps chroma=0, 7 taps chroma>0).

fn lofi_rgb_to_yiq(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        0.299 * c.r + 0.587 * c.g + 0.114 * c.b,
        0.595716 * c.r - 0.274453 * c.g - 0.321263 * c.b,
        0.211456 * c.r - 0.522591 * c.g + 0.311135 * c.b
    );
}

fn lofi_yiq_to_rgb(yiq: vec3<f32>) -> vec3<f32> {
    return clamp(
        vec3<f32>(
            yiq.x + 0.9563 * yiq.y + 0.6210 * yiq.z,
            yiq.x - 0.2721 * yiq.y - 0.6474 * yiq.z,
            yiq.x - 1.1070 * yiq.y + 1.7046 * yiq.z
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;

    // Sliders: FADE = param_a, WARM = param_b, SOFT = param_c.
    let fade_ctrl = clamp(ctx.param_a, 0.0, 1.0);
    let warm_ctrl = clamp(ctx.param_b, 0.0, 1.0);
    let soft_ctrl = clamp(ctx.param_c, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let is_moving = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_moving);
    let frame_24 = select(0.0, fx_step_wrap(floor(phase * 24.0)), is_moving);

    // 1. Subtle 24fps analog gate weave ONLY when motion > 0 (integer-gentle, never touching ctx.rgb!).
    var uv = ctx.uv;
    if (is_moving) {
        let weave_x = (fx_hash21(vec2<f32>(frame_24 * 0.73, 19.1)) - 0.5) * 1.35 + sin(phase * 1.85) * 0.85;
        let weave_y = (fx_hash21(vec2<f32>(frame_24 * 1.17, 41.7)) - 0.5) * 1.10 + cos(phase * 1.25) * 0.55;
        let weave_off = vec2<f32>(weave_x, weave_y) * (ctx.px_scale * ctx.motion) * inv_res;
        uv = clamp(ctx.uv + weave_off, vec2<f32>(0.0), vec2<f32>(1.0));
    }

    // Tap 1 (or 1..3 when chroma > 0): single center sample (ctx.rgb unused -> FX_MODE_NEEDS_CTX_RGB = false!).
    let base_rgb = fx_sample_rgb(uv, ctx.chroma);
    let base_yiq = lofi_rgb_to_yiq(base_rgb);

    // Taps +4: symmetric horizontal chroma dye-cloud & CineStill halation taps
    // (total 5 taps at chroma=0, 7 taps at chroma>0, both static and moving!).
    let chroma_rad = 0.85 + 1.35 * soft_ctrl;
    let step_in = (1.15 * chroma_rad * ctx.px_scale) * inv_res.x;
    let step_out = (2.60 * chroma_rad * ctx.px_scale) * inv_res.x;
    let drift_lag = select(0.0, sin(phase * 1.6 + uv.y * 5.0) * 0.75 * ctx.px_scale * ctx.motion * inv_res.x, is_moving);
    let cx = clamp(uv.x + drift_lag, 0.0, 1.0);

    let s_m2 = fx_sample(vec2<f32>(clamp(cx - step_out, 0.0, 1.0), uv.y));
    let s_m1 = fx_sample(vec2<f32>(clamp(cx - step_in, 0.0, 1.0), uv.y));
    let s_p1 = fx_sample(vec2<f32>(clamp(cx + step_in, 0.0, 1.0), uv.y));
    let s_p2 = fx_sample(vec2<f32>(clamp(cx + step_out, 0.0, 1.0), uv.y));

    let iq_m2 = lofi_rgb_to_yiq(s_m2);
    let iq_m1 = lofi_rgb_to_yiq(s_m1);
    let iq_p1 = lofi_rgb_to_yiq(s_p1);
    let iq_p2 = lofi_rgb_to_yiq(s_p2);

    // STRICT ANTI-BLUR: keep luma 100% razor-sharp with subtle optical 35mm micro-acutance!
    // Soften ONLY the I/Q chroma channels (authentic 35mm dye-cloud softness without losing sharpness).
    let y_neigh = (iq_m1.x + iq_p1.x) * 0.5;
    let acutance = clamp((base_yiq.x - y_neigh) * 0.14, -0.05, 0.05);
    let y_crisp = clamp(base_yiq.x + acutance, 0.0, 1.0);
    let iq_blur = (iq_m2.yz + iq_p2.yz) * 0.13 + (iq_m1.yz + iq_p1.yz) * 0.23 + base_yiq.yz * 0.28;
    let chroma_mix = clamp(0.24 + 0.58 * soft_ctrl, 0.0, 0.84);
    var col = lofi_yiq_to_rgb(vec3<f32>(y_crisp, mix(base_yiq.yz, iq_blur, chroma_mix)));

    // 2. Authentic CineStill 800T crimson-amber halation strictly on high-contrast bright peaks (zero sky fog!).
    let hi_c = fx_bright_pass(base_rgb, 0.62);
    let hi_outer = (fx_bright_pass(s_m2, 0.62) + fx_bright_pass(s_p2, 0.62)) * 0.5;
    let hal_diff = max(hi_outer - hi_c, vec3<f32>(0.0));
    let hal_tint = mix(vec3<f32>(1.00, 0.42, 0.16), vec3<f32>(1.00, 0.28, 0.10), warm_ctrl);
    col = col + hal_diff * hal_tint * (0.28 + 0.46 * soft_ctrl);

    // 3. Rich Kodak Portra film tone: crisp shadow anchor (ZERO flat gray toe on DARK!) + warm golden rolloff.
    let pre_lum = fx_luma(col);
    col = mix(col, vec3<f32>(pre_lum), 0.08 * (0.5 + fade_ctrl));

    // Gentle punchy filmic S-curve preserving full dynamic range and deep blacks.
    let t = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
    let s_curve = t * t * (vec3<f32>(3.0) - 2.0 * t);
    let contrast_mix = mix(0.24, 0.10, fade_ctrl);
    let shaped = mix(t, s_curve, contrast_mix);

    // Subtle multiplicative warmth & vintage cream highlight ceiling (fade lifts darks ONLY slightly when FADE > 0.65).
    let ceil_rgb = vec3<f32>(1.0, 1.0 - 0.032 * fade_ctrl, 1.0 - 0.085 * fade_ctrl - 0.055 * warm_ctrl);
    let hi_fade_toe = max(fade_ctrl - 0.60, 0.0) * 0.035;
    col = vec3<f32>(hi_fade_toe * 1.05, hi_fade_toe * 0.85, hi_fade_toe * 0.95) + shaped * ceil_rgb;

    // Multiplicative Portra split toning: cool-neutral shadows (never additive fog!), golden mids & warm highlights.
    let lum = fx_luma(col);
    let sh_mask = 1.0 - fx_sstep(0.04, 0.44, lum);
    let mid_mask = fx_sstep(0.14, 0.52, lum) * (1.0 - fx_sstep(0.56, 0.90, lum));
    let hi_mask = fx_sstep(0.56, 0.94, lum);
    col = mix(col, col * vec3<f32>(0.96, 0.97, 1.05), sh_mask * (0.24 + 0.42 * warm_ctrl));
    col = col + vec3<f32>(0.030, 0.015, -0.018) * (mid_mask * (0.35 + 0.65 * warm_ctrl));
    col = col + vec3<f32>(0.024, 0.010, -0.018) * (hi_mask * (0.35 + 0.65 * warm_ctrl));

    // 4. Subtle edge light-leak blush gated by scene light (zero fog over midnight black sky!).
    let leak_drift = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 0.72) * 0.16, cos(phase * 0.54) * 0.12) * ctx.motion,
        is_moving
    );
    let leak_breath = select(1.0, 1.0 + sin(phase * 1.45 + 0.6) * 0.38 * ctx.motion, is_moving);
    let leak_dist = length((uv - (vec2<f32>(0.04, 0.08) + leak_drift)) * vec2<f32>(1.20, 0.96));
    let leak_veil = fx_vnoise2(uv * vec2<f32>(2.4, 1.8) + leak_drift * 2.0 + vec2<f32>(1.7, 3.1));
    let leak_fall = (1.0 - fx_sstep(0.02, 0.52, leak_dist)) * (0.55 + 0.45 * leak_veil);
    let leak_col = mix(vec3<f32>(1.0, 0.46, 0.18), vec3<f32>(0.90, 0.26, 0.30), fx_sstep(0.14, 0.50, leak_dist));
    let leak_gate = 0.08 + 0.92 * fx_sstep(0.04, 0.36, lum);
    col = col + leak_col * (leak_fall * (0.042 + 0.038 * warm_ctrl) * leak_breath * leak_gate) * (vec3<f32>(1.0) - clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)) * 0.45);

    // 5. Organic 24fps projector flicker when motion is active.
    if (is_moving) {
        let bulb_wave = sin(phase * 2.35) * 0.040 + sin(phase * 5.20 + 1.1) * 0.020;
        let shutter_jit = (fx_hash21(vec2<f32>(frame_24 * 1.37, 91.3)) - 0.5) * 0.042;
        let flicker = (bulb_wave + shutter_jit) * ctx.motion;
        col = col * (1.0 + flicker) + vec3<f32>(max(flicker, 0.0) * 0.20, max(flicker, 0.0) * 0.10, 0.0) * leak_gate;
    }

    // 6. Crisp luma-weighted 35mm organic micro-grain (strongest in midtones, clean in pure black & white).
    let grain_cell = floor(uv * res / max(1.0, ctx.px_scale));
    let grain_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(frame_24 * 17.3, frame_24 * 31.7), is_moving);
    let g_fine = fx_hash21(grain_cell + grain_seed) - 0.5;
    let g_chroma = fx_hash21(grain_cell + grain_seed + vec2<f32>(113.7, 71.3)) - 0.5;
    let mid_bell = fx_sstep(0.04, 0.32, lum) * (1.0 - fx_sstep(0.72, 0.98, lum));
    let grain_str = (0.022 + 0.032 * soft_ctrl) * (0.18 + 0.82 * mid_bell);
    col = col + vec3<f32>(g_fine + g_chroma * 0.14, g_fine, g_fine - g_chroma * 0.12) * grain_str;

    // 7. Restrained optical darkroom vignette (dark-safe: never crushes night corners to black!).
    let vc = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.08, 0.96);
    let vig_t = fx_sstep(0.22, 0.84, dot(vc, vc));
    let vig_str = (0.08 + 0.20 * fade_ctrl) * mix(0.22, 1.0, fx_sstep(0.05, 0.35, lum));
    col = col * (1.0 - vig_t * vig_str);

    // Optional warm monochrome darkroom print via ctx.color_mix.
    let out_lum = fx_luma(col);
    let sepia_mono = out_lum * vec3<f32>(1.04, 0.95, 0.85);
    col = mix(sepia_mono, col, ctx.color_mix);
    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
