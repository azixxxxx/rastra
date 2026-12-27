// MIT - Rastra v2.3.0 FX Mode 99: `zigzag` (Silky Luminous Liquid-Ribbon ZigZag Oscillation)
// Fixes the inverted radial fx_sstep(1.0, 0.08, ...) bug; replaces jagged sawtooth rings with
// full-frame wave-in-wave liquid-ribbon zigzag oscillation + seamless fx_mirror_uv (<= 3 mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, clamp(ctx.motion, 0.0, 1.0), has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.45, 2.2);
    let freq = (9.5 + 8.5 * ctx.param_b) / scale_c;
    let amp = (0.022 + 0.044 * ctx.param_a) * clamp(scale_c, 0.6, 1.8);

    // Diagonal silky ribbon basis (Ref #92 luminous flowing zigzag ribbons).
    let d_par = vec2<f32>(0.82, 0.57);
    let d_perp = vec2<f32>(-0.57, 0.82);

    // Wave-in-wave liquid-ribbon oscillation (C-infinity smooth across entire frame).
    let u_par = dot(p, d_par) * freq;
    let u_perp = dot(p, d_perp) * (freq * 1.45) - phase * 1.65 * m_amt;
    let inner_wave = sin(u_perp) * (1.20 + 1.00 * ctx.param_b);
    let zig_arg = u_par + inner_wave - phase * 1.10 * m_amt;

    let zig = sin(zig_arg);
    let dzig = cos(zig_arg);

    let off_p = (d_par * zig + d_perp * dzig * 0.36) * amp;
    let offset_uv = vec2<f32>(off_p.x / max(aspect, 0.5), off_p.y);
    let uv_base = fx_mirror_uv(ctx.uv + offset_uv);

    // Subtle prism spread concentrated on steep liquid-ribbon crests (3 mode taps total).
    let steep = clamp(abs(dzig), 0.0, 1.0);
    let prism_amt = (0.0032 + 0.0058 * ctx.param_c + 0.0085 * ctx.chroma) * (0.35 + 0.65 * steep);
    let prism_dir = vec2<f32>(d_par.x / max(aspect, 0.5), d_par.y) * prism_amt;

    let c_r = fx_sample(fx_mirror_uv(uv_base + prism_dir)).r;
    let c_g = fx_sample(uv_base).g;
    let c_b = fx_sample(fx_mirror_uv(uv_base - prism_dir)).b;
    let refracted = vec3<f32>(c_r, c_g, c_b);

    // Adaptive exposure + luminous liquid-ribbon crest sheen & sculpted silk troughs.
    let ref_luma = fx_luma(refracted);
    let adapted = fx_adaptive_exposure(refracted, ref_luma);
    let crest = fx_sstep(0.42, 0.98, zig);
    let trough = fx_sstep(0.38, 0.98, -zig);

    let sheen_gate = (0.22 + 0.78 * fx_sstep(0.06, 0.58, ref_luma)) * (1.0 - 0.65 * fx_sstep(0.66, 0.94, ref_luma));
    let crest_tint = mix(
        mix(vec3<f32>(0.55, 0.82, 1.0), adapted * 1.35 + vec3<f32>(0.10, 0.14, 0.22), 0.55),
        ctx.tint,
        0.22
    );
    let sheen = crest_tint * (crest * (0.09 + 0.12 * ctx.param_c) * sheen_gate);
    let trough_tame = 1.0 - 0.58 * fx_sstep(0.65, 0.94, ref_luma);
    let trough_shade = 1.0 - trough * (0.09 + 0.06 * ctx.param_a) * trough_tame;

    var col = adapted * trough_shade + sheen;
    let mono = ctx.tint * fx_luma(col);
    col = mix(mono, col, clamp(ctx.color_mix, 0.0, 1.0));
    return fx_soft_shoulder(col);
}
