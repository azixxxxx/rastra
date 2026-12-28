// MIT - Rastra v2.4.0 FX Mode 90: `scanline` (Sony PVM / Trinitron Precision CRT Scanlines)
// Full-resolution native UV sampling (zero vertical downsampling or blur), integer-row phased
// phosphor scanlines (works cleanly down to 2px pitch with zero phase cancellation), dark-safe
// shadow protection, energy-neutral Trinitron RGB aperture grille, and highlight-only bloom
// (3 taps chroma=0, 5 taps chroma>0).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;

    // Sliders: PITCH = param_a, DEPTH = param_b, GLOW = param_c.
    // Compensate default ctx.scale (0.75) so PITCH smoothly spans 7..2 px across [0.0..1.0] (4px at 0.5).
    let scale_norm = clamp(ctx.scale / 0.75, 0.65, 2.5);
    let raw_pitch = mix(7.0, 2.0, clamp(ctx.param_a, 0.0, 1.0)) * max(ctx.px_scale, 0.95) * scale_norm;
    let pitch_px = max(2.0, floor(raw_pitch + 0.5));
    let depth_amt = clamp(0.28 + 0.62 * ctx.param_b, 0.0, 0.92);
    let glow_amt = clamp(0.20 + 0.80 * ctx.param_c, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    // Tap 1 (or 1..3 when chroma > 0): sample native full-resolution ctx.uv (ZERO vertical blur!).
    let base = fx_sample_rgb(ctx.uv, ctx.chroma);
    let lum = fx_luma(base);

    // Taps +2: horizontal highlight-only phosphor bloom (total 3 taps at chroma=0, 5 taps at chroma>0).
    let dx = (1.75 * max(ctx.px_scale, 0.85)) * inv_res.x;
    let h_l = fx_bright_pass(fx_sample(vec2<f32>(clamp(ctx.uv.x - dx, 0.0, 1.0), ctx.uv.y)), 0.44);
    let h_r = fx_bright_pass(fx_sample(vec2<f32>(clamp(ctx.uv.x + dx, 0.0, 1.0), ctx.uv.y)), 0.44);

    // Integer physical row index prevents half-pixel phase cancellation at pitch_px == 2.0!
    // At pitch=2: even rows -> row_f=0.0 (dy=1.0 gap), odd rows -> row_f=0.5 (dy=0.0 peak).
    let y_idx = floor(ctx.uv.y * res.y);
    let scan_coord = y_idx / pitch_px;
    let row_idx = floor(scan_coord);
    let row_f = scan_coord - row_idx;
    let dy = abs(row_f - 0.5) * 2.0; // 0.0 at beam center, 1.0 at inter-scanline gap

    // Luminance-adaptive CRT beam profile: bright phosphors bloom slightly wider; darks stay razor-tight.
    let beam_exp = mix(2.35, 1.40, fx_sstep(0.10, 0.90, lum));
    let beam_core = clamp(1.0 - fx_pow_safe(clamp(dy, 0.0, 1.0), beam_exp), 0.0, 1.0);

    // Dark-safe scanline depth: protect deep midnight sky (luma < 0.05) from crossing the 0.015 crush
    // threshold while giving neon lights, midtones & bright scenes crisp Sony PVM dark raster gaps
    // and luminous energy-compensated active phosphor peaks!
    let sky_guard = fx_sstep(0.024, 0.11, lum);
    let eff_depth = depth_amt * mix(0.32, 1.0, sky_guard);
    let peak_gain = 1.0 + depth_amt * mix(0.80, 0.36, fx_sstep(0.25, 0.90, lum));
    let trough_floor = mix(0.82, max(1.0 - eff_depth * 0.84, 0.22), sky_guard);
    let scan_mul = mix(trough_floor, peak_gain, beam_core);

    var col = base * scan_mul;
    // Subtle CRT cathode phosphor scan-line presence on dark active beams (gaps remain pure dark).
    col = col + vec3<f32>(0.006, 0.009, 0.013) * (beam_core * (0.45 + 0.55 * glow_amt) * (1.0 - sky_guard * 0.75));

    // Highlight-only horizontal phosphor bloom gated to bright scanline peaks (zero hazy gray wash).
    let hi_peak = fx_bright_pass(base, 0.46);
    let h_bleed = ((h_l + h_r) * 0.44 + hi_peak * 0.22) * (0.42 * glow_amt) * (0.30 + 0.70 * beam_core);
    col = col + h_bleed;

    // Crisp energy-neutral Sony Trinitron vertical RGB aperture grille (mean = 1.0 across triad).
    let triad_px = max(1.0, floor(ctx.px_scale + 0.5));
    let sub_idx = u32(floor(ctx.uv.x * res.x / triad_px)) % 3u;
    let triad_mask = vec3<f32>(
        select(0.86, 1.28, sub_idx == 0u),
        select(0.86, 1.28, sub_idx == 1u),
        select(0.86, 1.28, sub_idx == 2u)
    );
    let grille_str = (0.18 + 0.34 * glow_amt) * mix(0.30, 1.0, sky_guard) * (1.0 - 0.32 * fx_sstep(0.65, 0.96, lum));
    col = col * mix(vec3<f32>(1.0), triad_mask, grille_str);

    // Rolling CRT refresh bar + subtle interlaced field shimmer when ctx.motion > 0.
    if (has_motion) {
        let bar_pos = fract(ph * 0.38);
        let raw_dy = ctx.uv.y - bar_pos;
        let wrap_dy = raw_dy - floor(raw_dy + 0.5);
        let lead = exp(-(wrap_dy * wrap_dy) / (2.0 * 0.045 * 0.045));
        let trail_d = max(-wrap_dy, 0.0);
        let trail = exp(-trail_d * 6.5) * (1.0 - fx_sstep(-0.004, 0.02, wrap_dy));
        let env = clamp(lead * 0.85 + trail * 0.50, 0.0, 1.0);
        let row_parity = row_idx - floor(row_idx * 0.5) * 2.0;
        let field_mod = 1.0 + sin(ph * 8.4 + row_parity * FX_PI + ctx.uv.y * 10.0) * 0.09 * ctx.motion;
        let bar_tint = mix(base, vec3<f32>(0.82, 0.94, 1.0), 0.24);
        col = col * (field_mod + env * 0.42 * ctx.motion) + bar_tint * (lead * 0.14 * ctx.motion * (0.35 + 0.65 * beam_core));
    }

    let mono_phosphor = vec3<f32>(fx_luma(col)) * vec3<f32>(0.92, 0.98, 1.0);
    col = mix(mono_phosphor, col, ctx.color_mix);
    return fx_soft_shoulder(col);
}
