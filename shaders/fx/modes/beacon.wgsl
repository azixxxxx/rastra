// MIT - Rastra v2.4.0 FX Mode 84: `beacon` (Precision Tactical Radar Sweep Beacon)
// Razor-sharp unblurred photograph with hairline polar range rings, rotating phosphor sweep beam,
// exponential angular decay wake, and crisp 4-tap edge-detected target pings (5 taps chroma=0, 7 taps chroma>0).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;
    let min_dim = max(min(res.x, res.y), 1.0);
    let px_u = 1.0 / min_dim;

    // Sliders: SWEEP = param_a, EDGE = param_b, DECAY = param_c.
    let sweep_str = clamp(0.32 + 0.95 * ctx.param_a, 0.15, 1.30);
    let edge_gain = clamp(0.45 + 1.25 * ctx.param_b, 0.15, 1.70);
    let decay_len = clamp(0.32 + 0.68 * ctx.param_c, 0.15, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Aspect-corrected polar coordinates centered at (0.5, 0.5).
    let p = (px - 0.5 * res) * px_u;
    let r = length(p);
    let ang = fx_atan2_safe(p.y, p.x); // [-PI, PI]
    let radar_r = 0.465;

    // Taps 1-4: tight +/-1.25px cross around ctx.rgb for sharp target silhouette & peak detection
    // (total 5 taps at chroma=0, 7 taps at chroma>0).
    let st = (1.25 * ctx.px_scale) * inv_res;
    let c_l = fx_sample(ctx.uv - vec2<f32>(st.x, 0.0));
    let c_r = fx_sample(ctx.uv + vec2<f32>(st.x, 0.0));
    let c_u = fx_sample(ctx.uv - vec2<f32>(0.0, st.y));
    let c_d = fx_sample(ctx.uv + vec2<f32>(0.0, st.y));

    let l_c = ctx.luma;
    let l_mean = (fx_luma(c_l) + fx_luma(c_r) + fx_luma(c_u) + fx_luma(c_d)) * 0.25;
    let gx = fx_luma(c_r) - fx_luma(c_l);
    let gy = fx_luma(c_d) - fx_luma(c_u);
    let grad = sqrt(gx * gx + gy * gy);
    let col_edge = length(c_r - c_l) + length(c_d - c_u);
    let edge_mag = clamp((grad * 2.4 + col_edge * 0.65) * edge_gain, 0.0, 1.0);
    let peak_sal = fx_sstep(0.035, 0.24, max(l_c - l_mean, 0.0)) * fx_sstep(0.22, 0.82, l_c);

    // Crisp unblurred base image: preserve full shadow depth on DARK and crisp contrast on BRIGHT.
    let is_bright = fx_sstep(0.50, 0.80, l_mean);
    let dark_grade = ctx.rgb * vec3<f32>(0.90, 0.97, 1.00);
    let bright_grade = ctx.rgb * vec3<f32>(0.96, 0.98, 1.00);
    var col = mix(dark_grade, bright_grade, is_bright);

    // Rotating clockwise radar sweep angle (static rests cleanly at -0.68 rad for dramatic framing).
    let base_ang = -0.68 + (ctx.param_a - 0.5) * 0.90;
    let sweep_ang = base_ang + select(0.0, ph * 1.45 * ctx.motion, has_motion);
    // Angular distance behind the sweep head in [0, TAU).
    let raw_d = sweep_ang - ang;
    let lag = raw_d - floor(raw_d / FX_TAU) * FX_TAU;

    // Hairline razor-sharp leading sweep beam + smooth exponential phosphor wake.
    let in_scope = 1.0 - fx_sstep(radar_r - px_u * 1.2, radar_r + px_u * 1.2, r);
    let beam_w = max(px_u * 1.8 / max(r, 0.03), 0.005);
    let beam_lead = (1.0 - fx_sstep(0.0, beam_w * 2.3, min(lag, FX_TAU - lag))) * in_scope * fx_sstep(0.012, 0.03, r);
    let decay_k = mix(4.6, 1.35, decay_len);
    let wake = exp(-lag * decay_k) * in_scope * fx_sstep(0.01, 0.05, r);
    // Outer soft angular sweep spill for full-frame edge targets (moon/skyline corners).
    let outer_wake = exp(-lag * (decay_k * 1.35)) * (1.0 - fx_sstep(radar_r, 0.88, r));

    // Polar reticle: 4 concentric hairline range rings + cardinal crosshairs + outer degree ticks.
    let line_px = max(1.0, 1.15 * ctx.px_scale) * px_u;
    let ring_step = radar_r * 0.25;
    let r_mod = abs(fract(r / ring_step + 0.5) - 0.5) * ring_step;
    let rings = (1.0 - fx_sstep(line_px * 0.45, line_px * 1.25, r_mod)) * in_scope * fx_sstep(0.03, 0.06, r);
    let outer_rim = 1.0 - fx_sstep(line_px * 0.65, line_px * 1.60, abs(r - radar_r));

    // Cardinal axes with clean center cutout so center subject stays unobstructed.
    let axis_d = min(abs(p.x), abs(p.y));
    let axes = (1.0 - fx_sstep(line_px * 0.4, line_px * 1.15, axis_d)) * in_scope * fx_sstep(0.045, 0.085, r);

    // 36 precision outer compass ticks (every 10 degrees).
    let tick_ang = abs(fract((ang / FX_TAU + 0.5) * 36.0 + 0.5) - 0.5) / 36.0 * FX_TAU * max(r, 0.01);
    let on_tick_r = fx_sstep(radar_r - 0.020, radar_r - 0.015, r) * (1.0 - fx_sstep(radar_r - 0.001, radar_r + 0.002, r));
    let ticks = (1.0 - fx_sstep(line_px * 0.45, line_px * 1.2, tick_ang)) * on_tick_r;

    // Sharp edge-detected target pings illuminated by the radar sweep wake.
    let target_sig = clamp(edge_mag * 0.84 + peak_sal * 1.00, 0.0, 1.0);
    let active_wake = max(wake, outer_wake * 0.55);
    let wake_ping = target_sig * (0.20 + 0.80 * active_wake) * sweep_str;
    let fresh_ping = target_sig * beam_lead * 1.25 * sweep_str;

    // Outer rim pulse exactly where the sweep beam intersects the bezel.
    let rim_ping = outer_rim * (0.40 + 0.60 * exp(-lag * 5.5));

    // Dual-polarity tactical phosphor colors: luminous cyan-emerald on DARK, crisp deep teal on BRIGHT.
    let phosphor_hi = mix(vec3<f32>(0.08, 0.98, 0.74), vec3<f32>(0.22, 0.90, 1.00), 0.32);
    let phosphor_core = vec3<f32>(0.80, 1.00, 0.95);
    let dark_ink = vec3<f32>(0.04, 0.24, 0.30);

    // Localized phosphor sweep cone strictly inside the active radar sector (zero global fog!).
    let wake_tint = mix(phosphor_hi * 0.30, vec3<f32>(-0.11, -0.03, -0.02), is_bright);
    let pulse_ring = select(
        0.0,
        (1.0 - fx_sstep(0.0, 0.028, abs(r - fract(ph * 0.42) * 0.72))) * (1.0 - fx_sstep(0.45, 0.72, r)) * ctx.motion,
        has_motion
    );
    let sweep_field = wake * sweep_str * (0.45 + 0.55 * (r / radar_r)) + outer_wake * 0.32 * sweep_str + pulse_ring * 0.28;
    col = clamp(col + wake_tint * sweep_field, vec3<f32>(0.0), vec3<f32>(1.0));

    // Crisp target edge pings & peak flares (lights up neon skyline, lasers, moon & bridge cables!).
    let ping_col = mix(phosphor_hi, dark_ink, is_bright * 0.78);
    let ping_mask = clamp(wake_ping * 0.68 + fresh_ping * 0.80, 0.0, 0.92);
    col = mix(col, mix(ping_col, phosphor_core, clamp(fresh_ping + peak_sal * active_wake * 0.6, 0.0, 1.0) * (1.0 - is_bright)), ping_mask * fx_sstep(0.14, 0.50, target_sig));

    // Crisp hairline HUD reticle + sweep line via dual-polarity overlay.
    let hud_mask = clamp(
        max(
            max(rings * 0.48, axes * 0.32),
            max(max(outer_rim * 0.68, ticks * 0.60), max(beam_lead * 0.95, rim_ping * 0.88))
        ) * clamp(0.68 + 0.32 * sweep_str, 0.5, 1.0),
        0.0,
        1.0
    );
    let hud_ink = mix(
        mix(phosphor_hi, phosphor_core, beam_lead),
        dark_ink,
        fx_sstep(0.46, 0.76, fx_luma(col))
    );
    let beam_glow = phosphor_hi * (beam_lead * 0.34 * (1.0 - is_bright));
    var out_col = fx_overlay_composite(col, hud_mask, hud_ink, beam_glow, 1.0);

    let mono_col = vec3<f32>(fx_luma(out_col)) * mix(vec3<f32>(0.62, 1.0, 0.88), ctx.tint, 0.45);
    out_col = mix(mono_col, out_col, ctx.color_mix);
    return fx_soft_shoulder(out_col);
}
