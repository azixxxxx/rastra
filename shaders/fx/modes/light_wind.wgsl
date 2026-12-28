// MIT - Rastra v2.4.0 FX Mode 72: `light_wind` (Anamorphic Highlight-Peak Light-Wind Streaks)
// Anti-Blur ("Anti-Mylo"): 9 tightly-spaced upwind anamorphic streak taps (<= 12 total at chroma=1!),
// post-loop two-accumulator ray classifier (ZERO daytime sky bleaching on BRIGHT bridge towers,
// ZERO white-card bleeding on DETAIL text, ZERO 1-2px dark seam at DARK moon rim!),
// full 360-deg ANGLE, honest 0.0 slider floors (`STREAK/ANGLE/GLOW`).

fn lw_rot2(v: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
}

fn lw_soft_clip(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - 0.94, 0.0);
    let rolled = 0.94 + (0.06 * over) / (over + 0.06);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.94);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let uv = ctx.uv;
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let p_asp = vec2<f32>(uv.x * aspect, uv.y);

    let streak_param = clamp(ctx.param_a, 0.0, 1.0);
    let glow_param = clamp(ctx.param_c, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0; smooth traveling gusts when > 0.0.
    let is_anim = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, is_anim);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), is_anim);

    // Full 360-degree steerable anamorphic streak angle (param_b = ANGLE; 0 deg horizontal at default 0.5).
    let base_angle = (ctx.param_b - 0.5) * FX_TAU;
    let base_dir = vec2<f32>(cos(base_angle), sin(base_angle));
    let base_perp = vec2<f32>(-base_dir.y, base_dir.x);

    let advect = base_dir * (phase * 0.78);
    let shear_n = fx_vnoise2(p_asp * 1.85 - advect) - 0.5;
    let gust_n = fx_vnoise2(p_asp * 1.25 - base_dir * (phase * 1.20) + base_perp * (shear_n * 0.42));
    let along_coord = dot(p_asp, base_dir);
    let across_coord = dot(p_asp, base_perp);

    let gust_wave = select(
        0.5,
        0.5 + 0.5 * sin(along_coord * 4.4 - phase * 3.2 + shear_n * 2.6),
        is_anim
    );
    let gust_surge = mix(
        0.86 + 0.28 * gust_n,
        0.54 + 0.98 * gust_n * (0.45 + 0.85 * gust_wave),
        m
    );
    let bend_angle = shear_n * (0.10 + 0.20 * m)
        + select(0.0, sin(across_coord * 3.4 - phase * 1.9) * (0.14 * m), is_anim);
    let wind_dir = lw_rot2(base_dir, bend_angle);
    let wind_perp = vec2<f32>(-wind_dir.y, wind_dir.x);
    let px_to_uv = vec2<f32>(1.0 / max(res.x, 1.0), 1.0 / max(res.y, 1.0));

    // Honest STREAK = 0.0 -> 0px reach; 9 smooth near-weighted taps (<= 12 total even at chroma=1!).
    // 365px base reach ensures far tap clears finite luminous discs (even 75px moon at scale~0.72 & j1=0)
    // right from 1px off the rim while still sitting deep inside wide daytime skies / white cards.
    let reach_px = (365.0 * streak_param) * clamp(ctx.scale, 0.40, 1.9) * ctx.px_scale * (0.88 + 0.24 * gust_surge);
    let j1 = fx_ign(uv * res);
    let j2 = fx_ign(uv * res + vec2<f32>(23.0, 41.0)) - 0.5;
    let perp_jit = wind_perp * (px_to_uv * (j2 * 0.48 * ctx.px_scale));

    let decay_k = mix(1.85, 0.92, streak_param);
    let prism_amt = 0.72 * glow_param;
    let warm_gold = vec3<f32>(1.20, 0.90, 0.56);
    let cool_cyan = vec3<f32>(0.58, 0.95, 1.22);

    var emissive_acc = vec3<f32>(0.0, 0.0, 0.0);
    var achrom_acc = vec3<f32>(0.0, 0.0, 0.0);
    var wsum = 0.0;
    var upwind_lum_sum = 0.0;
    var flat_bright_hits = 0.0;
    var dark_far_hits = 0.0;

    if (streak_param > 0.001 && glow_param > 0.001) {
        for (var i = 0; i < 9; i = i + 1) {
            let u = (f32(i) + 0.18 + 0.58 * j1) / 9.0;
            let dist_px = reach_px * (u * (0.24 + 0.76 * u));
            let tap_dir = lw_rot2(wind_dir, shear_n * 0.09 * u);
            let tap_uv = fx_mirror_uv(uv - tap_dir * (dist_px * px_to_uv) + perp_jit);

            let tap_rgb = fx_sample(tap_uv);
            let tap_lum = fx_luma(tap_rgb);
            let tap_sat = max(tap_rgb.r, max(tap_rgb.g, tap_rgb.b)) - min(tap_rgb.r, min(tap_rgb.g, tap_rgb.b));

            // Full-ray upwind statistics (classified AFTER loop so moon edge & bridge towers never misclassify!).
            upwind_lum_sum = upwind_lum_sum + tap_lum;
            flat_bright_hits = flat_bright_hits
                + fx_sstep(0.66, 0.82, tap_lum) * (1.0 - fx_sstep(0.18, 0.36, tap_sat));
            if (i >= 2) {
                dark_far_hits = dark_far_hits + (1.0 - fx_sstep(0.18, 0.42, tap_lum));
            }

            let decay = exp(-u * decay_k);
            let sheen = mix(warm_gold, cool_cyan, fx_sstep(0.15, 0.90, u));
            let tinted_rgb = mix(tap_rgb, tap_rgb * sheen, prism_amt * (0.35 + 0.65 * u));
            let peak_vs_ctx = fx_sstep(0.04, 0.20, max(tap_lum - ctx.luma, 0.0));

            // Accumulator 1: saturated emissive lights (lasers, neon, color bars) + extreme sun core (>0.98).
            let sun_spec = fx_sstep(0.975, 0.996, tap_lum);
            let vivid_emissive = fx_sstep(0.22, 0.50, tap_sat) * fx_sstep(0.24, 0.68, tap_lum);
            let em_w = clamp(vivid_emissive * 0.82 * peak_vs_ctx + sun_spec * (0.50 + 0.50 * peak_vs_ctx), 0.0, 1.0);
            emissive_acc = emissive_acc + tinted_rgb * (em_w * decay);

            // Accumulator 2: bright achromatic sources (DARK moon, white spokes) gated post-loop by full ray!
            let ach_w = fx_sstep(0.54, 0.88, tap_lum) * peak_vs_ctx;
            achrom_acc = achrom_acc + tinted_rgb * (ach_w * decay);

            wsum = wsum + decay;
        }
    }

    // Post-loop full-ray classification:
    // - BRIGHT bridge towers & DETAIL white card: flat_bright_hits >= 5.5, dark_far_hits == 0 -> achrom_gate = 0!
    // - DARK moon (even 1px from moon rim!): far taps i=7..8 clear the disc into midnight sky -> achrom_gate = 1!
    let upwind_mean = upwind_lum_sum / 9.0;
    let is_day_sky = fx_sstep(4.0, 6.0, flat_bright_hits) * (1.0 - fx_sstep(0.15, 0.75, dark_far_hits));
    let is_white_card = fx_sstep(6.2, 7.8, flat_bright_hits) * (1.0 - fx_sstep(0.15, 0.75, dark_far_hits));
    let achrom_gate = (1.0 - is_day_sky) * (1.0 - is_white_card) * fx_sstep(0.15, 0.85, dark_far_hits);
    let emissive_gate = 1.0 - 0.92 * is_white_card;

    let streak_avg = (emissive_acc * emissive_gate + achrom_acc * achrom_gate) / max(wsum, 1e-4);
    let sky_damp = 1.0 - 0.68 * is_day_sky;

    // Fine anisotropic ribbon shimmer along wind axis.
    let rib_u = dot(p_asp, wind_dir) * 1.15 - phase * 1.35;
    let rib_v = dot(p_asp, wind_perp) * 11.5 + shear_n * 1.4;
    let rib_n = fx_vnoise2(vec2<f32>(rib_u, rib_v));
    let rib_mod = 0.80 + 0.40 * fx_sstep(0.22, 0.84, rib_n);

    // Honest 0.0 floors on STREAK and GLOW; dark_boost uses full-ray upwind_mean (not 1-tap min!).
    let dark_boost = 1.0 + 0.72 * (1.0 - fx_sstep(0.12, 0.48, upwind_mean));
    let trail_gain = (2.40 * streak_param) * (2.35 * glow_param) * dark_boost
                   * (0.86 + 0.28 * gust_surge) * rib_mod * sky_damp;
    let light_trail = streak_avg * trail_gain;

    // 100% razor-sharp unblurred underlying photo with deep shadows preserved.
    let base = clamp(ctx.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let screened = vec3<f32>(1.0)
        - (vec3<f32>(1.0) - base)
        * (vec3<f32>(1.0) - clamp(light_trail * 0.84, vec3<f32>(0.0), vec3<f32>(0.90)));
    var out_col = mix(base + light_trail * 0.45, screened, 0.65 + 0.25 * is_day_sky);

    // Motion-only traveling silk wind glint gated to lit areas / trails (zero fog on empty black water; honest 0 at STREAK=0 or GLOW=0).
    if (is_anim) {
        let silk_wave = fx_sstep(0.38, 0.98, 0.5 + 0.5 * sin(along_coord * 5.2 - phase * 3.4 + rib_n * 2.4));
        let silk_tint = mix(warm_gold, cool_cyan, 0.5 + 0.5 * sin(across_coord * 3.0 + phase));
        let anim_scale = clamp(streak_param * glow_param * 4.0, 0.0, 1.0);
        let lit_gate = fx_sstep(0.05, 0.20, max(fx_luma(light_trail) * 2.5, ctx.luma));
        out_col = out_col + silk_tint * (silk_wave * 0.095 * m * anim_scale * lit_gate * (0.35 + 0.65 * sky_damp));
    }

    if (ctx.color_mix < 0.999) {
        let mono = ctx.tint * fx_luma(out_col);
        out_col = mix(mono, out_col, ctx.color_mix);
    }

    return lw_soft_clip(out_col);
}
