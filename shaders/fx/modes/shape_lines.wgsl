// MIT - Rastra v2.4.0 FX Mode 38: `shape_lines` (Razor-Sharp Architectural Hairline Ribbon Overlay)
// Fine variable-width engraved ribbons over intact photography with 1-pixel SDF AA,
// airy crisp dark-slate hairlines on bright skies (zero grey venetian-blind washout!),
// and luminous color-rich ribbons on dark/vibrant regions.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let raw_pitch = ctx.res.x * ctx.scale / max(ctx.density, 12.0);
    let pitch = clamp(raw_pitch * 0.52, 4.5 * ctx.px_scale, 22.0 * ctx.px_scale);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    let px_y = ctx.uv.y * ctx.res.y;
    var y_coord = px_y;
    var motion_phase = 0.0;

    if (ctx.motion > 0.0001) {
        motion_phase = fx_motion_phase(ctx.motion, ctx.speed);
        let py_cont = px_y / pitch;
        let wave1 = sin(ctx.uv.x * FX_TAU * 2.0 - motion_phase * 2.0 + py_cont * 0.34);
        let wave2 = sin(ctx.uv.x * FX_TAU * 3.8 + motion_phase * 1.25 - py_cont * 0.21);
        let ripple = (wave1 * 0.74 + wave2 * 0.26) * (0.38 + 0.62 * ctx.luma);
        y_coord = px_y + ripple * pitch * 0.24 * ctx.motion;
    }

    let row = floor(y_coord / pitch);
    let local_y_px = (fract(y_coord / pitch) - 0.5) * pitch;

    // 5-tap stencil: line center (chroma) + 2 vertical taps + 2 horizontal taps for mean & contrast.
    let line_y = clamp((row + 0.5) * pitch * inv_res.y, 0.0, 1.0);
    let dy_tap = 0.28 * pitch * inv_res.y;
    let dx_tap = 0.35 * pitch * inv_res.x;
    let c_mid = fx_sample_rgb(vec2<f32>(ctx.uv.x, line_y), ctx.chroma);
    let c_up = fx_sample(vec2<f32>(ctx.uv.x, clamp(line_y - dy_tap, 0.0, 1.0)));
    let c_dn = fx_sample(vec2<f32>(ctx.uv.x, clamp(line_y + dy_tap, 0.0, 1.0)));
    let c_lt = fx_sample(vec2<f32>(clamp(ctx.uv.x - dx_tap, 0.0, 1.0), line_y));
    let c_rt = fx_sample(vec2<f32>(clamp(ctx.uv.x + dx_tap, 0.0, 1.0), line_y));

    let src = c_mid * 0.56 + (c_up + c_dn) * 0.22;
    let l0 = fx_luma(c_mid);
    let l_up = fx_luma(c_up);
    let l_dn = fx_luma(c_dn);
    let l_lt = fx_luma(c_lt);
    let l_rt = fx_luma(c_rt);
    let mean_luma = clamp(l0 * 0.36 + (l_up + l_dn + l_lt + l_rt) * 0.16, 0.0, 1.0);
    let edge = clamp(length(vec2<f32>(l_rt - l_lt, l_dn - l_up)) * 0.70710678, 0.0, 1.0);

    let raw_line_peak = max(src.r, max(src.g, src.b));
    let raw_px_peak = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b));
    let line_exp = mix(src, fx_adaptive_exposure(src, mean_luma), fx_sstep(0.04, 0.18, raw_line_peak) * 0.68);
    let src_exp = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mix(ctx.luma, mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.54);

    let l_exp = fx_luma(line_exp);
    let p_exp = max(line_exp.r, max(line_exp.g, line_exp.b));
    let vivid = clamp(p_exp - min(line_exp.r, min(line_exp.g, line_exp.b)), 0.0, 1.0);
    let e_gate = fx_sstep(0.025, 0.16, edge);
    let drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);
    let vis = fx_sstep(0.065, 0.24, max(raw_line_peak, l0) + 0.14 * e_gate);

    var pulse_w_px = 0.0;
    var pulse_glow = 0.0;
    if (ctx.motion > 0.0001) {
        let row_h = fx_hash21(vec2<f32>(row, 19.37));
        let bright_gate = fx_sstep(0.08, 0.56, drive);
        let p1 = 0.5 + 0.5 * sin((ctx.uv.x * 2.4 - motion_phase * (0.65 + 0.35 * row_h) + row_h * 4.1) * FX_TAU);
        let p2 = 0.5 + 0.5 * sin((ctx.uv.x * 5.2 - motion_phase * (1.05 + 0.45 * row_h) + row * 0.31) * FX_TAU);
        let primary = p1 * p1 * bright_gate;
        let shimmer = p2 * p2 * fx_sstep(0.24, 0.84, drive);
        pulse_w_px = (0.09 * primary + 0.04 * shimmer) * pitch * ctx.motion;
        pulse_glow = (0.42 * primary + 0.20 * shimmer) * ctx.motion;
    }

    // Unified dual-polarity: crisp dark-slate engraved hairlines on bright skies, luminous ribbons on dark/mid.
    let is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));
    let size_gain = 0.60 + 0.76 * ctx.param_a;
    let raw_half_w = (0.50 * ctx.px_scale + 0.24 * pitch * fx_pow_safe(drive, 0.90) * size_gain) + pulse_w_px;
    // Keep bright skies & snow airy with razor-thin 0.65px architectural hairlines (never thick chunky stripes!).
    let half_w_px = clamp(mix(raw_half_w, 0.68 * ctx.px_scale, is_bright_bg), 0.45 * ctx.px_scale, pitch * 0.34);
    let d_px = abs(local_y_px) - half_w_px;
    let cov = (1.0 - fx_sstep(-0.45, 0.45, d_px)) * vis;

    let boost = 1.02 + 0.42 * ctx.param_b;
    let chroma_pop = max(mix(vec3<f32>(l_exp), line_exp, 1.24), vec3<f32>(0.0));
    let pos_photo = clamp(chroma_pop * boost, vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_tint = clamp(ctx.tint * (0.42 + 0.80 * drive) * boost, vec3<f32>(0.0), vec3<f32>(1.0));
    var pos_ink = mix(pos_tint, pos_photo, ctx.color_mix);
    if (pulse_glow > 0.0001) {
        pos_ink = clamp(pos_ink + mix(pos_ink, vec3<f32>(1.0, 0.98, 0.94), 0.35) * pulse_glow, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let neg_ink = clamp(mix(line_exp * 0.24, vec3<f32>(0.07, 0.11, 0.18), 0.48), vec3<f32>(0.04), vec3<f32>(0.32));

    let bg_keep = mix(0.86, 0.95, ctx.param_c);
    let base_photo = clamp(src_exp * mix(bg_keep, 0.98, is_bright_bg), vec3<f32>(0.0), vec3<f32>(1.0));
    let pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), cov * 0.88), vec3<f32>(0.0), vec3<f32>(1.0));
    let neg_alpha = cov * mix(0.36, 0.24, fx_sstep(0.76, 0.98, mean_luma));
    let neg_comp = mix(base_photo, neg_ink, neg_alpha);
    var col = mix(pos_comp, neg_comp, is_bright_bg);

    let d_out = max(d_px, 0.0);
    let halo = pos_ink
        * (0.24 * fx_sstep(0.52, 0.88, drive) / (1.0 + 3.0 * d_out * d_out))
        * (0.55 + 0.65 * ctx.param_b)
        * (1.0 - is_bright_bg)
        * (1.0 - cov * 0.85);
    col = col + (vec3<f32>(1.0) - col) * clamp(halo, vec3<f32>(0.0), vec3<f32>(0.42));

    return fx_soft_shoulder(col);
}
