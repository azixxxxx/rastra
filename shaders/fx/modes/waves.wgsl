// MIT - Rastra v2.3.0 FX Mode 83: `waves` (Tactile Diagonal Water-Glass Ripple Refraction)
// 1 dominant diagonal wave train + subtle harmonic refracted via fx_glass_refract,
// with scene-brightness-gated highlights so dark skies stay velvety clean (<= 3 mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.45, 2.2);
    let freq = (6.0 + 9.0 * ctx.param_b) / scale_c;

    // Gentle single-octave phase drift keeps ripples organic without wobbling geometry into jelly.
    let drift = vec2<f32>(phase * 0.18, -phase * 0.12) * m_amt;
    let p_warp = (fx_vnoise2(p * 1.9 + drift + vec2<f32>(3.1, 7.4)) - 0.5) * 0.72;

    // 1 dominant graceful 30-degree diagonal wave + subtle secondary harmonic.
    let d1 = vec2<f32>(0.8660254, 0.5000000);
    let d2 = vec2<f32>(-0.4226183, 0.9063078);

    let th1 = dot(p, d1) * freq + p_warp - phase * 2.25 * m_amt;
    let th2 = dot(p, d2) * (freq * 1.48) - p_warp * 0.45 - phase * 1.60 * m_amt;

    let h1 = sin(th1) + 0.24 * sin(2.0 * th1 + 0.35);
    let dh1 = cos(th1) + 0.48 * cos(2.0 * th1 + 0.35);
    let h2 = sin(th2);
    let dh2 = cos(th2);

    let height = h1 * 0.84 + h2 * 0.16;
    let grad = d1 * (dh1 * 0.84) + d2 * (dh2 * 0.22);

    // Optical refraction via shared fx_glass_refract (internally mirrored UV, <= 3 taps).
    let bend_scale = 0.48 + 0.46 * ctx.param_a;
    let normal_2d = -grad * bend_scale;
    let ior = clamp(1.30 + 0.42 * ctx.param_a, 1.05, 1.92);
    let disp = clamp(0.28 * ctx.param_c + 0.62 * ctx.chroma, 0.0, 1.0);

    // Subtle macro wave flow offset paired with physical glass refraction for crisp visible undulation.
    let pre_off = vec2<f32>(grad.x / max(aspect, 0.5), grad.y) * (0.0045 + 0.0085 * ctx.param_a);
    let ref_col = fx_glass_refract(fx_mirror_uv(ctx.uv + pre_off), normal_2d, ior, disp);

    // Scene-brightness-gated wave crest catchlights & trough relief (zero fake white blobs on dark sky).
    let ref_luma = fx_luma(ref_col);
    let adapted = fx_adaptive_exposure(ref_col, ref_luma);
    let crest = fx_sstep(0.05, 0.96, height);
    let trough = fx_sstep(0.05, 0.96, -height);

    let n3 = normalize(vec3<f32>(normal_2d.x * 0.65, normal_2d.y * 0.65, 1.0));
    let h_key = normalize(vec3<f32>(0.26, -0.34, 1.90));
    let ndh = max(dot(n3, h_key), 0.0);
    let ndh2 = ndh * ndh;
    let ndh4 = ndh2 * ndh2;
    let ndh16 = ndh4 * ndh4 * ndh4 * ndh4;
    let ndh32 = ndh16 * ndh16;

    // Gate highlight sheen strictly by scene brightness while keeping bright flat skies crystal-clear.
    let bright_gate = 0.08 + 0.92 * fx_sstep(0.08, 0.62, ref_luma);
    let hi_tame = 1.0 - 0.55 * fx_sstep(0.68, 0.95, ref_luma);
    let relief = 1.0 - 0.08 * trough * hi_tame + 0.055 * crest * bright_gate * hi_tame;
    let sheen_gain = (0.28 + 0.45 * ctx.param_c) * bright_gate * hi_tame;
    let warm_glint = mix(vec3<f32>(0.90, 0.96, 1.0), vec3<f32>(1.0, 0.96, 0.88), 0.35 + 0.35 * ref_luma);
    let glint = warm_glint * (ndh32 * 0.42) * (0.35 + 0.65 * crest) * sheen_gain;

    let lit = adapted * relief + glint;
    let out_col = mix(ref_col, lit, 0.40 + 0.60 * ctx.color_mix);
    return fx_soft_shoulder(out_col);
}
