// MIT - Rastra v2.3.0 FX Mode 82: `watercolor`
// Luminous wet-on-wet gallery watercolor painting on textured cold-press cotton
// paper (#F7F3EA): edge-preserving multi-tap wash smoothing with wet-paper UV
// wobble, organic capillary pigment pooling ("cauliflowers" / wet-edge rings),
// mineral granulation settling into paper troughs, adaptive translucent
// ultramarine/Payne's-grey shadow washes, and smart image-aware pigment bloom.

fn fx_wc_paper(p_aspect: vec2<f32>, tex_scale: f32) -> vec2<f32> {
    let coarse = fx_fbm(p_aspect * (15.0 * tex_scale) + vec2<f32>(4.2, 9.1));
    let pits = fx_voronoi(p_aspect * (44.0 * tex_scale) + vec2<f32>(13.7, 2.9)).x;
    let fine = fx_fbm(
        vec2<f32>(p_aspect.x * 78.0, p_aspect.y * 62.0) * tex_scale
        + vec2<f32>(21.5, 11.3)
    );
    let pit_val = clamp(1.0 - pits * 1.18, 0.0, 1.0);
    let height = clamp(coarse * 0.44 + pit_val * 0.30 + fine * 0.26, 0.0, 1.0);
    let fiber = (fine - 0.5) * 0.62 + (coarse - 0.5) * 0.38;
    return vec2<f32>(height, fiber);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let tex_scale = clamp(0.85 + 0.45 * ctx.scale, 0.5, 2.2);

    // Controls: param_a = wash wetness & capillary pooling, param_b = paper tooth
    // & mineral granulation, param_c = translucent wash lift & paper warmth.
    let wet_amt = 0.72 + 0.68 * ctx.param_a;
    let tooth_amt = 0.68 + 0.78 * ctx.param_b;
    let lift_amt = 0.55 + 0.70 * ctx.param_c;

    // Cold-press cotton paper height field & subtle directional relief.
    let paper_info = fx_wc_paper(p_aspect, tex_scale);
    let paper_h = paper_info.x;
    let paper_fiber = paper_info.y;
    let paper_h_dx = fx_wc_paper(p_aspect + vec2<f32>(0.0020, 0.0014), tex_scale).x;
    let paper_relief = clamp((paper_h - paper_h_dx) * 4.4, -0.42, 0.42);

    // Smart image-aware motion: 100% bit-exact static when ctx.motion == 0.0.
    // When active, wet watercolor pigment gently blooms/bleeds along capillary
    // wash borders and granulation eddies drift smoothly.
    var eddy_uv = vec2<f32>(0.0, 0.0);
    var gran_drift = vec2<f32>(0.0, 0.0);
    var wash_bloom_wave = 0.0;
    var rim_bleed_pulse = 0.0;
    var pool_shift = vec2<f32>(0.0, 0.0);
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let curl = fx_curl2(p_aspect * 2.2 + vec2<f32>(phase * 0.34, -phase * 0.25));
        let flow_a = fx_fbm(p_aspect * 2.5 + vec2<f32>(phase * 0.38, -phase * 0.27));
        let flow_b = fx_fbm(
            p_aspect * 4.0
            + vec2<f32>(-phase * 0.32 + flow_a * 1.05, phase * 0.28 - flow_a * 0.85)
        );
        let bleed_wave = sin(phase * 1.45 + flow_a * 4.6 + p_aspect.x * 2.3 - p_aspect.y * 1.6);

        eddy_uv = (curl * 0.0072 + vec2<f32>(flow_b - 0.5, flow_a - 0.5) * 0.0095) * ctx.motion;
        gran_drift = vec2<f32>(phase * 0.48, -phase * 0.32) * ctx.motion;
        pool_shift = vec2<f32>(phase * 0.38, phase * 0.26) * ctx.motion;
        wash_bloom_wave = ((flow_b - 0.5) * 1.55 + bleed_wave * 0.55) * (0.42 * ctx.motion);
        rim_bleed_pulse = (0.5 + 0.5 * bleed_wave) * (0.72 * ctx.motion);
    }

    // Wet-paper UV wobble driven by 2-scale fBM + motion eddy.
    let wob_coarse = vec2<f32>(
        fx_fbm(p_aspect * (4.2 * tex_scale) + vec2<f32>(1.7, 3.3) + pool_shift * 0.55) - 0.5,
        fx_fbm(p_aspect * (4.2 * tex_scale) + vec2<f32>(9.4, 6.1) - pool_shift * 0.45) - 0.5
    );
    let wob_fine = vec2<f32>(
        fx_fbm(p_aspect * (13.5 * tex_scale) + vec2<f32>(15.2, 4.7) + pool_shift * 0.35) - 0.5,
        fx_fbm(p_aspect * (13.5 * tex_scale) + vec2<f32>(3.8, 17.9) - pool_shift * 0.30) - 0.5
    );
    let px_step = vec2<f32>(max(1.0, ctx.px_scale)) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let wobble_px = (wob_coarse * 5.8 + wob_fine * 2.6) * wet_amt * px_step;
    let wuv = clamp(ctx.uv + wobble_px + eddy_uv, vec2<f32>(0.0), vec2<f32>(1.0));

    // Analyze local edges at wobbled UV for capillary pooling & edge-aware wash.
    let nb = fx_neighborhood(wuv, ctx.res);
    let c0 = fx_sample_rgb(wuv, ctx.chroma);

    // Edge-preserving 8-tap bilateral watercolor wash smoothing (2 rotated rings).
    let r1 = px_step * (3.1 * wet_amt);
    let r2 = px_step * (6.8 * wet_amt);
    var offs = array<vec2<f32>, 8>(
        vec2<f32>(r1.x * 0.92, r1.y * 0.38),
        vec2<f32>(-r1.x * 0.38, r1.y * 0.92),
        vec2<f32>(-r1.x * 0.92, -r1.y * 0.38),
        vec2<f32>(r1.x * 0.38, -r1.y * 0.92),
        vec2<f32>(r2.x * 0.71, r2.y * 0.71),
        vec2<f32>(-r2.x * 0.71, r2.y * 0.71),
        vec2<f32>(-r2.x * 0.71, -r2.y * 0.71),
        vec2<f32>(r2.x * 0.71, -r2.y * 0.71)
    );

    var wash_acc = c0 * 1.35;
    var wash_w = 1.35;
    var wide_acc = vec3<f32>(0.0, 0.0, 0.0);
    let sigma_inv = 11.5;

    for (var i = 0; i < 8; i = i + 1) {
        let sc = fx_sample(wuv + offs[i]);
        let diff = sc - c0;
        let d2 = dot(diff, diff);
        let spatial_w = select(0.58, 0.96, i < 4);
        let w = spatial_w * exp(-d2 * sigma_inv);
        wash_acc = wash_acc + sc * w;
        wash_w = wash_w + w;
        wide_acc = wide_acc + sc * 0.125;
    }

    let wash_rgb = clamp(wash_acc / max(wash_w, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
    let wash_luma = fx_luma(wash_rgb);
    let bleed_diff = length(wash_rgb - wide_acc);

    // Macro wet-on-wet water-load blooms & organic backrun rings across the sheet.
    let water_load = fx_fbm(p_aspect * 2.4 + vec2<f32>(6.7, 14.2) + pool_shift * 0.75);
    let backrun_band = 1.0 - abs(water_load - 0.52) * 5.2;
    let backrun_rim = clamp(backrun_band, 0.0, 1.0);
    let wash_density = clamp(
        0.78 + (water_load - 0.5) * 0.42 + wash_bloom_wave,
        0.42,
        1.24
    );

    // Perceptual Oklab pigment preparation: boost transparent pigment chroma
    // and adaptively lift shadows so dark areas stay luminous over paper.
    let lab = fx_srgb_to_oklab(wash_rgb);
    let shadow_weight = 1.0 - fx_sstep(0.06, 0.54, nb.mean_luma);
    let lift_gamma = mix(0.84, 0.65, shadow_weight);
    let l_curved = fx_pow_safe(clamp(lab.x, 0.0, 1.0), lift_gamma);
    let l_floor = 0.24 + 0.08 * lift_amt;
    let l_lifted = clamp(mix(l_floor, 0.97, l_curved), 0.21, 0.99);

    let chroma_gain = (1.20 + 0.24 * ctx.param_a) * (0.45 + 0.55 * ctx.color_mix);
    let lifted_rgb = fx_oklab_to_srgb(
        vec3<f32>(l_lifted, lab.y * chroma_gain, lab.z * chroma_gain)
    );

    // Rich layered Ultramarine & Payne's-grey shadow glaze over toothy paper
    // (prevents flat opaque black in dark skies, silhouettes, and deep shadows).
    let ultramarine = vec3<f32>(0.110, 0.220, 0.460);
    let paynes_grey = vec3<f32>(0.170, 0.232, 0.312);
    let indigo_mix = fx_fbm(p_aspect * 3.4 + vec2<f32>(18.1, 4.9) + pool_shift * 0.55);
    let shadow_pigment = fx_mix_oklab(
        ultramarine,
        paynes_grey,
        clamp(0.35 + (indigo_mix - 0.5) * 0.78, 0.0, 1.0)
    );
    let dark_mask = 1.0 - fx_sstep(0.04, 0.46, wash_luma);
    let pigment_rgb = fx_mix_oklab(
        lifted_rgb,
        shadow_pigment,
        dark_mask * (0.58 + 0.14 * (1.0 - ctx.color_mix))
    );

    // Cold-press cotton paper base (#F7F3EA) with subtle warmth control.
    let paper_base = vec3<f32>(0.968627, 0.952941, 0.917647);
    let paper_warm = vec3<f32>(0.980392, 0.956863, 0.901961);
    let paper_tint = mix(paper_base, paper_warm, clamp(0.28 + 0.52 * ctx.param_c, 0.0, 1.0));
    let paper_lit = clamp(
        paper_tint * (1.0 + paper_fiber * (0.075 * tooth_amt) + paper_relief * (0.085 * tooth_amt)),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );

    // Translucent watercolor glaze on paper: bright highlights reserve bare paper,
    // midtones and shadows layer translucent pigment transmittance over #F7F3EA.
    let hi_reserve = fx_sstep(0.76, 0.96, wash_luma);
    let base_coverage = clamp(
        (1.0 - hi_reserve * 0.86) * (0.80 + 0.19 * wash_density),
        0.08,
        0.96
    );
    let pigment_filter = mix(vec3<f32>(1.0), pigment_rgb, base_coverage);
    var col = paper_lit * pigment_filter;

    // Preserve luminous translucent glow on bright colorful washes.
    let vivid = clamp(
        max(wash_rgb.r, max(wash_rgb.g, wash_rgb.b))
        - min(wash_rgb.r, min(wash_rgb.g, wash_rgb.b)),
        0.0,
        1.0
    );
    col = mix(col, fx_mix_oklab(col, pigment_rgb, 0.36), vivid * 0.46 * ctx.color_mix);

    // Capillary pigment pooling ("cauliflowers" / wet-edge rings) along edges
    // and macro wet-on-wet backrun borders.
    let edge_signal = clamp(
        nb.edge * 2.25 + bleed_diff * 1.65 + abs(nb.local_contrast) * 0.90,
        0.0,
        1.0
    );
    let cauli_n = fx_fbm(
        p_aspect * (9.0 * tex_scale)
        + wob_coarse * 2.6
        + pool_shift * 0.95
    );
    let ring_shape = fx_sstep(0.09, 0.54, edge_signal) * (0.60 + 0.72 * cauli_n);
    let macro_cauli = backrun_rim * (0.14 + 0.14 * cauli_n) * (1.0 - hi_reserve * 0.75);
    let pool_strength = clamp(
        (ring_shape * 0.48 + macro_cauli) * wet_amt + ring_shape * rim_bleed_pulse * 0.26,
        0.0,
        0.76
    );
    let pool_pigment = clamp(
        pigment_rgb * vec3<f32>(0.50, 0.54, 0.65) + shadow_pigment * 0.08,
        vec3<f32>(0.04),
        vec3<f32>(0.92)
    );
    col = fx_mix_oklab(col, col * (vec3<f32>(0.48) + pool_pigment * 0.62), pool_strength);

    // Organic mineral granulation settling into cold-press paper troughs.
    let trough = fx_sstep(0.06, 0.64, 0.64 - paper_h);
    let ridge = fx_sstep(0.55, 0.90, paper_h);
    let gran_floc = fx_fbm(p_aspect * (24.0 * tex_scale) + gran_drift + vec2<f32>(7.3, 19.1));
    let gran_mask = trough * (0.42 + 0.58 * gran_floc) * (1.0 - hi_reserve * 0.80);
    let gran_depth = clamp(gran_mask * (0.42 * tooth_amt) * (0.68 + 0.52 * dark_mask), 0.0, 0.48);
    let gran_tint = mix(pigment_rgb * 0.66, shadow_pigment * 0.80, 0.46);
    col = fx_mix_oklab(col, col * (vec3<f32>(0.72) + gran_tint * 0.30), gran_depth);

    // Subtle bare-paper tooth peeking through on dry paper peaks.
    let dry_tooth = ridge * (0.105 * tooth_amt) * (0.32 + 0.68 * fx_sstep(0.18, 0.85, wash_luma));
    col = mix(col, paper_lit, clamp(dry_tooth, 0.0, 0.16));

    // Organic feathered wash thinning near the outer sheet border.
    let centered = (ctx.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let border_noise = fx_fbm(p_aspect * 5.2 + vec2<f32>(12.3, 2.7));
    let edge_dist = mix(length(centered * vec2<f32>(0.90, 0.94)), max(abs(centered.x), abs(centered.y)), 0.55);
    let border_bleed = fx_sstep(0.92, 1.08, edge_dist + (border_noise - 0.5) * 0.14);
    col = fx_mix_oklab(col, paper_lit * 0.97, border_bleed * 0.24);

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
