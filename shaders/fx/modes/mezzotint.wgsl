// MIT - Rastra v2.3.0 FX Mode 47: `mezzotint`
// Classic velvet intaglio mezzotint print: anisotropic rocker-grain stipple & contour-following
// drypoint micro-strokes carved from velvety charcoal/sepia ink to luminous burnished highlights.

fn mezzotint_rot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn mezzotint_rocker_grain(
    p: vec2<f32>,
    tangent: vec2<f32>,
    normal: vec2<f32>,
    coherence: f32,
    contour_amt: f32,
    flow_shift: vec2<f32>
) -> vec2<f32> {
    let pf = p + flow_shift;

    // Crossed copperplate rocker passes (+28 deg and -32 deg) with anisotropic tooth stretch.
    let r1 = mezzotint_rot(pf, 0.8829476, 0.4694716);
    let pass1 = fx_vnoise2(r1 * vec2<f32>(0.14, 1.18) + vec2<f32>(3.1, 7.4));

    let r2 = mezzotint_rot(pf, 0.8480481, -0.5299193);
    let pass2 = fx_vnoise2(r2 * vec2<f32>(0.16, 1.14) + vec2<f32>(11.7, 2.9));

    // Fine vertical-diagonal third rocker pass for velvety cross-hatch burr.
    let r3 = mezzotint_rot(pf, 0.1391731, 0.9902681);
    let pass3 = fx_vnoise2(r3 * vec2<f32>(0.20, 1.28) + vec2<f32>(17.3, 13.1));

    // Contour-aligned drypoint micro-strokes following local image tangent.
    let ct_uv = vec2<f32>(dot(pf, tangent) * 0.12, dot(pf, normal) * 1.16);
    let drypoint = fx_vnoise2(ct_uv + vec2<f32>(5.9, 23.7));

    // Plate-anchored fine velvety stipple burr pits (polynomial sin-free hash, no static boiling).
    let stipple_hi = fx_hash21(floor(p * 1.35));
    let stipple_mid = fx_vnoise2(pf * 0.78 + vec2<f32>(29.1, 14.3));

    let crossed = pass1 * 0.41 + pass2 * 0.37 + pass3 * 0.22;
    let c_blend = clamp(contour_amt * (0.28 + 0.72 * coherence), 0.0, 0.75);
    let aniso = mix(crossed, drypoint, c_blend);
    let grain = clamp(aniso * 0.63 + stipple_mid * 0.22 + stipple_hi * 0.15, 0.0, 1.0);
    return vec2<f32>(grain, stipple_hi);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let motion = select(0.0, clamp(ctx.motion, 0.0, 1.0), ctx.motion > 0.0001);
    let phase = fx_motion_phase(motion, ctx.speed);

    // Resolution-normalized plate coordinates scaled by density/scale.
    let pitch = clamp(ctx.scale * (80.0 / max(ctx.density, 16.0)), 0.45, 2.5);
    let plate_px = (ctx.uv * ctx.res) / max(ctx.px_scale * pitch, 0.5);

    // Adaptive shadow lift (sqrt(luma) + local neighborhood contrast) so dark photos keep
    // velvety texture and legible silhouettes without crushing to flat black.
    let lum = clamp(ctx.luma, 0.0, 1.0);
    let lift_amt = 0.56 + 0.24 * ctx.param_b;
    let lifted = mix(lum, sqrt(lum), lift_amt);
    let local_carve = clamp(nb.local_contrast * 1.95, -0.26, 0.30);
    let edge_rim = fx_sstep(0.025, 0.24, nb.edge) * (0.10 + 0.14 * nb.coherence);
    let tone_base = clamp(
        lifted * 0.90 + 0.065 + local_carve + edge_rim * (0.42 + 0.58 * lifted),
        0.0,
        1.0
    );

    // Smart image-aware motion: bit-exact zero when motion == 0.0.
    var flow_shift = vec2<f32>(0.0, 0.0);
    var shimmer_lift = 0.0;
    var sheen_boost = 0.0;
    if (motion > 0.0) {
        let mid_hi = fx_sstep(0.12, 0.82, tone_base);
        let drift_dir = nb.tangent * (0.75 + 0.25 * nb.coherence);
        let sway = vec2<f32>(sin(phase * 0.85), cos(phase * 0.72));
        flow_shift = (drift_dir * (phase * 1.9) + sway * 1.35) * motion * (0.35 + 0.65 * mid_hi);

        let warp = fx_vnoise2(ctx.uv * 4.2 + vec2<f32>(phase * 0.22, -phase * 0.15)) * 0.75;
        let sweep = ctx.uv.x * 2.5 + ctx.uv.y * 1.35 + warp;
        let raking = 0.5 + 0.5 * sin(sweep * 2.75 - phase * 1.65);
        let counter_wave = 0.5 + 0.5 * sin((ctx.uv.x * 1.7 - ctx.uv.y * 2.2) * 3.1 + phase * 1.15);

        shimmer_lift = ((raking - 0.45) * 0.20 + (counter_wave - 0.5) * 0.07) * motion * (0.30 + 0.70 * mid_hi);
        sheen_boost = raking * counter_wave * motion * (0.28 * mid_hi + 0.42 * nb.saliency);
    }

    let contour_amt = 0.28 + 0.58 * ctx.param_c;
    let grain_pair = mezzotint_rocker_grain(
        plate_px,
        nb.tangent,
        nb.normal,
        nb.coherence,
        contour_amt,
        flow_shift
    );
    let rocker = grain_pair.x;
    let stipple_hi = grain_pair.y;

    // Cotton-rag paper fiber tooth (low frequency, purely spatial).
    let rag_a = fx_vnoise2(plate_px * vec2<f32>(0.042, 0.078) + vec2<f32>(4.7, 9.2));
    let rag_b = fx_vnoise2(plate_px * vec2<f32>(0.13, 0.055) + vec2<f32>(21.4, 3.8));
    let rag_tooth = rag_a * 0.65 + rag_b * 0.35;

    // Burnishing curve: dense velvety burr in shadows/midtones, smoothly opening in highlights.
    let tone_lit = clamp(tone_base + shimmer_lift, 0.0, 1.0);
    let burnish_open = 1.0 - 0.68 * fx_sstep(0.66, 0.98, tone_lit);
    let grain_strength = (0.42 + 0.34 * ctx.param_a) * burnish_open;
    let carved = clamp(tone_lit + (rocker - 0.5) * grain_strength * 1.32, 0.0, 1.0);
    let burr_tone = fx_sstep(0.07, 0.93, carved);

    // Preserve fine velvety burr relief in deep shadows and delicate rag paper texture in lights.
    let shadow_velvet = (stipple_hi - 0.5) * 0.075 * (1.0 - tone_lit);
    let paper_relief = (rag_tooth - 0.5) * 0.055 * (0.35 + 0.65 * tone_lit);
    let ink_val = clamp(mix(burr_tone, carved, 0.34) + shadow_velvet + paper_relief, 0.0, 1.0);

    // Classic warm charcoal/sepia velvet ink -> luminous burnished cream paper (Oklab).
    let ink_dark = vec3<f32>(0.042, 0.036, 0.034);
    let ink_mid = vec3<f32>(0.27, 0.215, 0.18);
    let paper_cream = vec3<f32>(0.96, 0.915, 0.835);

    let mono_lo = fx_mix_oklab(ink_dark, ink_mid, fx_sstep(0.0, 0.50, ink_val));
    let mono_col = fx_mix_oklab(mono_lo, paper_cream, fx_sstep(0.36, 1.0, ink_val));

    // Hand-tinted intaglio / a la poupee color harmony when color_mix > 0.
    let src_soft = mix(ctx.rgb, nb.mean_rgb, 0.25);
    let tint_dark = clamp(mix(ink_dark, src_soft * 0.24, 0.52), vec3<f32>(0.02), vec3<f32>(0.26));
    let tint_mid = clamp(mix(ink_mid, src_soft * 0.86, 0.70), vec3<f32>(0.05), vec3<f32>(0.90));
    let tint_hi = fx_mix_oklab(
        paper_cream,
        clamp(src_soft * 1.12 + vec3<f32>(0.14), vec3<f32>(0.0), vec3<f32>(1.0)),
        0.34
    );
    let tinted_lo = fx_mix_oklab(tint_dark, tint_mid, fx_sstep(0.0, 0.50, ink_val));
    let tinted_col = fx_mix_oklab(tinted_lo, tint_hi, fx_sstep(0.36, 1.0, ink_val));

    var col = fx_mix_oklab(mono_col, tinted_col, ctx.color_mix * 0.78);

    // Luminous burnished highlight luster & animated raking gallery sheen.
    let burnish_glow = fx_sstep(0.68, 0.98, ink_val) * (0.04 + 0.06 * nb.saliency);
    let sheen_tint = fx_mix_oklab(paper_cream, vec3<f32>(1.0, 0.96, 0.88), 0.5);
    col = fx_soft_shoulder(col + sheen_tint * (burnish_glow + sheen_boost * 0.22));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
