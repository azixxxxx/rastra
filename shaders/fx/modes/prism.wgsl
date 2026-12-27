// MIT - Rastra v2.3.0 FX Mode 73: `prism` (Pure 7-Wavelength Optical Spectral Dispersion)
// Zero wireframe grid lines: pure smooth optical wedge refraction + 7-wavelength radial
// spectral dispersion fan & highlight rainbow bloom (<= 8 taps total).

struct PrismAcc {
    dispersed: vec3<f32>,
    bloom: vec3<f32>,
};

fn prism_tap(
    acc: PrismAcc,
    base_uv: vec2<f32>,
    disp_vec: vec2<f32>,
    t: f32,
    w: vec3<f32>,
    bloom_thr: f32
) -> PrismAcc {
    let tap_c = fx_sample(fx_mirror_uv(base_uv + disp_vec * t));
    let hi_c = fx_bright_pass(tap_c, bloom_thr);
    return PrismAcc(acc.dispersed + tap_c * w, acc.bloom + hi_c * w);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 0.001);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0);
    let radial = length(p);

    // Smooth optical prism sweep when motion > 0; bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let angle_sweep = select(0.0, phase * 0.78 + sin(phase * 0.95) * 0.32, has_motion) * m;
    let prism_ang = -0.38 + (ctx.param_c - 0.5) * 2.20 + angle_sweep;
    let prism_axis = vec2<f32>(cos(prism_ang), sin(prism_ang));

    // Seamless invisible optical lens/wedge curve (ZERO triangle wireframe grid!).
    let radial_dir = fx_norm_safe(p, prism_axis);
    let wedge_proj = p.x * prism_axis.x + p.y * prism_axis.y;
    let wedge_curve = sin(wedge_proj * (1.85 / clamp(ctx.scale, 0.45, 2.5)) + select(0.0, phase * 0.45 * m, has_motion));
    let refr_amp = (0.008 + 0.016 * ctx.param_b) * (0.35 + 0.65 * radial);
    let base_uv = fx_mirror_uv(
        ctx.uv + vec2<f32>(
            (prism_axis.x * wedge_curve * 0.55 + radial_dir.x * radial * 0.45) * inv_aspect,
            prism_axis.y * wedge_curve * 0.55 + radial_dir.y * radial * 0.45
        ) * refr_amp
    );

    // Radial + directional optical dispersion fan axis.
    let radial_mix = mix(0.35, 0.85, ctx.param_b);
    let disp_dir_world = fx_norm_safe(
        prism_axis * (1.0 - radial_mix * 0.55) + radial_dir * (radial_mix * (0.45 + 0.75 * radial)),
        prism_axis
    );
    let disp_dir_uv = vec2<f32>(disp_dir_world.x * inv_aspect, disp_dir_world.y);

    // Lush wide optical rainbow dispersion span.
    let motion_breathe = select(1.0, 1.0 + 0.24 * sin(phase * 1.35) * m, has_motion);
    let disp_span = (0.024 + 0.048 * ctx.param_a + 0.022 * ctx.chroma)
        * (0.42 + 0.88 * radial)
        * motion_breathe;

    // 7-wavelength CIE-inspired spectral fan (center reuses anchor_c -> 7 taps total, zero local arrays).
    let anchor_c = fx_sample(base_uv);
    let bloom_thr = clamp(0.36 + 0.34 * fx_luma(anchor_c), 0.28, 0.80);
    let disp_vec = disp_dir_uv * disp_span;
    let w_mid = vec3<f32>(0.04, 0.34, 0.06);
    var p_acc = PrismAcc(anchor_c * w_mid, fx_bright_pass(anchor_c, bloom_thr) * w_mid);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, -1.0, vec3<f32>(0.36, 0.01, 0.00), bloom_thr);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, -0.6667, vec3<f32>(0.32, 0.11, 0.00), bloom_thr);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, -0.3333, vec3<f32>(0.22, 0.26, 0.00), bloom_thr);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, 0.3333, vec3<f32>(0.00, 0.22, 0.26), bloom_thr);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, 0.6667, vec3<f32>(0.00, 0.06, 0.38), bloom_thr);
    p_acc = prism_tap(p_acc, base_uv, disp_vec, 1.0, vec3<f32>(0.06, 0.00, 0.30), bloom_thr);
    let dispersed = p_acc.dispersed;
    let rainbow_bloom = p_acc.bloom;

    // Adaptive exposure keeps dark spectral fans radiant and bright crystal caustics clean.
    let exp_disp = fx_adaptive_exposure(dispersed, fx_luma(anchor_c));
    let exp_anchor = fx_adaptive_exposure(anchor_c, fx_luma(anchor_c));

    // Blend subtle crisp core clarity with full optical dispersion.
    let disp_mix = clamp(0.68 + 0.28 * ctx.param_a, 0.55, 0.96);
    var col = mix(exp_anchor, exp_disp, disp_mix);

    // Rich spectral saturation lift in Oklab for vivid prism purity.
    let lab = fx_srgb_to_oklab(col);
    let sat_boost = 1.14 + 0.22 * ctx.param_a;
    let vivid_col = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * sat_boost, lab.z * sat_boost));
    let mono_col = vec3<f32>(fx_luma(col)) * mix(vec3<f32>(1.0), ctx.tint, 0.45);
    col = fx_mix_oklab(mono_col, vivid_col, clamp(0.25 + 0.75 * ctx.color_mix, 0.0, 1.0));

    // Add silky spectral rainbow highlight bloom.
    let bloom_gain = (0.48 + 0.62 * ctx.param_a) * (0.35 + 0.65 * ctx.color_mix);
    col = col + rainbow_bloom * bloom_gain;

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
