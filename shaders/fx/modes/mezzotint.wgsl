// MIT - Rastra v2.4.0 FX Mode 47: `mezzotint`
// Crisp velvet intaglio mezzotint print with sharp copperplate rocker burr, `px_scale`-locked
// micro-pits, luminous burnished cotton highlights (`fx_paper_substrate`), vibrant `a la poupee`
// color harmony, drypoint edge accent, and bit-exact static freeze (`9` mode taps).

fn mezzotint_rot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn mezzotint_rocker_grain(
    p: vec2<f32>,
    px: vec2<f32>,
    px_scale: f32,
    tangent: vec2<f32>,
    normal: vec2<f32>,
    coherence: f32,
    contour_amt: f32,
    flow_shift: vec2<f32>
) -> vec2<f32> {
    let pf = p + flow_shift;

    // Crossed copperplate rocker passes (+28 deg, -32 deg, +82 deg) shaped into crisp burr teeth.
    let r1 = mezzotint_rot(pf, 0.8829476, 0.4694716);
    let pass1 = fx_sstep(0.24, 0.76, fx_vnoise2(r1 * vec2<f32>(0.18, 1.32) + vec2<f32>(3.1, 7.4)));

    let r2 = mezzotint_rot(pf, 0.8480481, -0.5299193);
    let pass2 = fx_sstep(0.24, 0.76, fx_vnoise2(r2 * vec2<f32>(0.20, 1.26) + vec2<f32>(11.7, 2.9)));

    let r3 = mezzotint_rot(pf, 0.1391731, 0.9902681);
    let pass3 = fx_sstep(0.24, 0.76, fx_vnoise2(r3 * vec2<f32>(0.24, 1.38) + vec2<f32>(17.3, 13.1)));

    // Contour-aligned drypoint micro-strokes following local image tangent.
    let ct_uv = vec2<f32>(dot(pf, tangent) * 0.16, dot(pf, normal) * 1.28);
    let drypoint = fx_sstep(0.24, 0.76, fx_vnoise2(ct_uv + vec2<f32>(5.9, 23.7)));

    // Resolution-consistent crisp micro-pit burr (>= 1.5 physical px, zero sub-pixel TV static!).
    let grain_cell = max(1.65 * px_scale, 1.0);
    let stipple_hi = fx_hash21(floor(px / grain_cell) + vec2<f32>(7.1, 13.3));
    let stipple_mid = fx_sstep(0.28, 0.72, fx_vnoise2(pf * 0.92 + vec2<f32>(29.1, 14.3)));

    let crossed = pass1 * 0.41 + pass2 * 0.37 + pass3 * 0.22;
    let c_blend = clamp(contour_amt * (0.28 + 0.72 * coherence), 0.0, 0.75);
    let aniso = mix(crossed, drypoint, c_blend);
    let grain = clamp(aniso * 0.58 + stipple_mid * 0.24 + stipple_hi * 0.18, 0.0, 1.0);
    return vec2<f32>(grain, stipple_hi);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // 9 total mode taps always (skips ctx.rgb auto-tap so chroma > 0 never exceeds 10 taps).
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let motion = select(0.0, clamp(ctx.motion, 0.0, 1.0), ctx.motion > 0.0001);
    let phase = fx_motion_phase(motion, ctx.speed);

    let pitch = clamp(ctx.scale * (80.0 / max(ctx.density, 16.0)), 0.45, 2.4);
    let px = ctx.uv * ctx.res;
    let plate_px = px / max(ctx.px_scale * pitch, 0.5);

    // Balanced adaptive exposure keeps deep velvety black burr intact while preserving dark silhouettes.
    let exposed = mix(nb.rgb, fx_adaptive_exposure(nb.rgb, nb.mean_luma), 0.65);
    let lum_exp = clamp(fx_luma(exposed), 0.0, 1.0);
    let local_carve = clamp(nb.local_contrast * (1.55 + 0.45 * ctx.param_b), -0.24, 0.28);
    let edge_rim = fx_sstep(0.025, 0.18, nb.edge) * (0.11 + 0.14 * nb.coherence);
    let tone_base = clamp(
        lum_exp + local_carve + edge_rim * (0.35 + 0.65 * lum_exp),
        0.0,
        1.0
    );

    // Smart image-aware motion: bit-exact zero when motion == 0.0.
    var flow_shift = vec2<f32>(0.0, 0.0);
    var shimmer_lift = 0.0;
    var sheen_boost = 0.0;
    if (motion > 0.0) {
        let mid_hi = fx_sstep(0.10, 0.80, tone_base);
        let drift_dir = nb.tangent * (0.75 + 0.25 * nb.coherence);
        let sway = vec2<f32>(sin(phase * 0.85), cos(phase * 0.72));
        flow_shift = (drift_dir * (phase * 1.9) + sway * 1.35) * motion * (0.35 + 0.65 * mid_hi);

        let warp = fx_vnoise2(ctx.uv * 4.2 + vec2<f32>(phase * 0.22, -phase * 0.15)) * 0.75;
        let sweep = ctx.uv.x * 2.5 + ctx.uv.y * 1.35 + warp;
        let raking = 0.5 + 0.5 * sin(sweep * 2.75 - phase * 1.65);
        let counter_wave = 0.5 + 0.5 * sin((ctx.uv.x * 1.7 - ctx.uv.y * 2.2) * 3.1 + phase * 1.15);

        shimmer_lift = ((raking - 0.45) * 0.22 + (counter_wave - 0.5) * 0.08) * motion * (0.30 + 0.70 * mid_hi);
        sheen_boost = raking * counter_wave * motion * (0.28 * mid_hi + 0.42 * nb.saliency);
    }

    let contour_amt = 0.30 + 0.58 * ctx.param_c;
    let grain_pair = mezzotint_rocker_grain(
        plate_px,
        px,
        ctx.px_scale,
        nb.tangent,
        nb.normal,
        nb.coherence,
        contour_amt,
        flow_shift
    );
    let rocker = grain_pair.x;
    let stipple_hi = grain_pair.y;

    // Burnished warm cotton paper via shared `fx_paper_substrate`.
    let paper_cream = fx_paper_substrate(ctx.uv, vec3<f32>(0.968, 0.935, 0.860), 0.36);

    // Rich crisp burnishing curve: deep velvety burr in shadows, clean burnished cotton highlights.
    let tone_lit = clamp(tone_base + shimmer_lift, 0.0, 1.0);
    let burnish_open = 1.0 - 0.78 * fx_sstep(0.64, 0.96, tone_lit);
    let grain_strength = (0.44 + 0.34 * ctx.param_a) * burnish_open;
    let carved = clamp(tone_lit + (rocker - 0.5) * grain_strength * 1.25, 0.0, 1.0);
    let burr_tone = fx_sstep(0.08, 0.86, carved);

    let shadow_velvet = (stipple_hi - 0.5) * 0.055 * (1.0 - tone_lit);
    let ink_val = clamp(mix(burr_tone, carved, 0.24) + shadow_velvet, 0.0, 1.0);

    // Deep velvety charcoal-sepia ink -> luminous warm ochre/cream burnish.
    let ink_dark = vec3<f32>(0.020, 0.018, 0.018);
    let ink_mid = vec3<f32>(0.22, 0.172, 0.132);
    let paper_lab = fx_srgb_to_oklab(paper_cream);
    let ink_dark_lab = fx_srgb_to_oklab(ink_dark);
    let ink_mid_lab = fx_srgb_to_oklab(ink_mid);

    let t_lo = fx_sstep(0.0, 0.46, ink_val);
    let t_hi = fx_sstep(0.36, 1.0, ink_val);
    let mono_lo_lab = mix(ink_dark_lab, ink_mid_lab, t_lo);
    let mono_lab = mix(mono_lo_lab, paper_lab, t_hi);

    // Vibrant `a la poupee` intaglio color harmony preserving rich source saturation.
    let src_soft = mix(exposed, nb.mean_rgb, 0.18);
    let src_lab = fx_srgb_to_oklab(src_soft);
    let vivid_src = fx_oklab_to_srgb(vec3<f32>(src_lab.x, src_lab.y * 1.26, src_lab.z * 1.26));

    let tint_dark = clamp(mix(ink_dark, vivid_src * 0.20, 0.42), vec3<f32>(0.012), vec3<f32>(0.20));
    let tint_mid = clamp(mix(ink_mid, vivid_src * 0.94, 0.82), vec3<f32>(0.04), vec3<f32>(0.96));
    let tint_hi_lab = mix(
        paper_lab,
        fx_srgb_to_oklab(clamp(vivid_src * 1.12 + vec3<f32>(0.12), vec3<f32>(0.0), vec3<f32>(1.0))),
        0.34
    );
    let tinted_lo_lab = mix(fx_srgb_to_oklab(tint_dark), fx_srgb_to_oklab(tint_mid), t_lo);
    let tinted_lab = mix(tinted_lo_lab, tint_hi_lab, t_hi);

    var col = fx_oklab_to_srgb(mix(mono_lab, tinted_lab, clamp(ctx.color_mix * 0.90, 0.0, 1.0)));

    let burnish_glow = fx_sstep(0.70, 0.98, ink_val) * (0.028 + 0.045 * nb.saliency);
    let sheen_tint = fx_oklab_to_srgb(mix(paper_lab, fx_srgb_to_oklab(vec3<f32>(1.0, 0.95, 0.85)), 0.5));
    col = fx_soft_shoulder(col + sheen_tint * (burnish_glow + sheen_boost * 0.20));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
