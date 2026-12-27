// MIT - Rastra v2.3.0 FX Mode 69: `dreamdust`
// Ethereal cinematic dream-haze, silky Orton pastel bloom halo, and 3 parallax layers
// of iridescent floating bokeh motes & 4-point star sparkles with smart image-aware motion.

fn dreamdust_iridescent(h: f32) -> vec3<f32> {
    let a = h * FX_TAU;
    let r = 0.84 + 0.16 * cos(a);
    let g = 0.78 + 0.18 * cos(a + 2.0943951);
    let b = 0.88 + 0.12 * cos(a + 4.1887902);
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn dreamdust_layer(
    uv_iso: vec2<f32>,
    grid_scale: f32,
    drift: vec2<f32>,
    phase: f32,
    anim: f32,
    layer_seed: vec2<f32>,
    density_thr: f32,
    size_scale: f32,
    star_ratio: f32,
    base_rgb: vec3<f32>,
    irid_amt: f32,
    tint: vec3<f32>,
    color_mix: f32
) -> vec3<f32> {
    let p_grid = uv_iso * grid_scale + drift;
    let cell_base = floor(p_grid);
    let local_base = p_grid - cell_base;

    var acc = vec3<f32>(0.0, 0.0, 0.0);

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let off = vec2<f32>(f32(i), f32(j));
            let cid = cell_base + off;
            let h2 = fx_hash22(cid + layer_seed);
            let h3 = fx_hash21(cid * 1.37 + layer_seed + vec2<f32>(19.3, 41.7));

            if (h3 < density_thr) {
                continue;
            }

            let h4 = fx_hash21(cid * 2.13 + layer_seed + vec2<f32>(7.1, 83.9));
            let cell_phase = h4 * FX_TAU;

            // Keep jitter inside [0.18, 0.82] so particles never clip outside the 3x3 neighborhood.
            let sway = vec2<f32>(
                sin(phase * (0.85 + 0.55 * h2.x) + cell_phase),
                cos(phase * (0.65 + 0.45 * h2.y) + cell_phase * 1.3)
            ) * (0.11 * anim);
            let center = off + vec2<f32>(0.18, 0.18) + h2 * 0.64 + sway;
            let d = local_base - center;
            let r2 = dot(d, d);

            if (r2 > 0.78) {
                continue;
            }

            let r = sqrt(max(r2, 1e-8));
            let twinkle = mix(
                1.0,
                0.42 + 0.58 * (0.5 + 0.5 * sin(phase * (2.2 + 2.4 * h3) + cell_phase)),
                anim
            );

            let is_star = h4 > (1.0 - star_ratio);
            var shape = 0.0;
            var core_hot = 0.0;

            if (is_star) {
                let ang = (h2.x - 0.5) * 0.45 + sin(phase * 0.6 + cell_phase) * 0.14 * anim;
                let ca = cos(ang);
                let sa = sin(ang);
                let dr = vec2<f32>(d.x * ca - d.y * sa, d.x * sa + d.y * ca);
                let ax = abs(dr.x);
                let ay = abs(dr.y);

                let spike_len = clamp((0.36 + 0.34 * h2.y) * size_scale, 0.16, 0.76);
                let spike_w = spike_len * 0.082;

                let sx = (1.0 - fx_sstep(0.0, spike_w, ay)) * (1.0 - fx_sstep(0.0, spike_len, ax));
                let sy = (1.0 - fx_sstep(0.0, spike_w, ax)) * (1.0 - fx_sstep(0.0, spike_len, ay));
                let diam = 1.0 - fx_sstep(0.0, spike_w * 2.4, ax + ay);
                let aura = 1.0 - fx_sstep(0.0, spike_len * 0.68, r);

                shape = max(sx * sx, sy * sy) * 0.96 + diam * 0.88 + aura * aura * 0.34;
                core_hot = diam * 0.80;
            } else {
                let rad = clamp((0.14 + 0.20 * h2.y) * size_scale, 0.07, 0.38);
                let disc = 1.0 - fx_sstep(rad * 0.22, rad, r);
                let rim = fx_sstep(rad * 0.60, rad * 0.90, r) * (1.0 - fx_sstep(rad * 0.90, rad * 1.12, r));
                let aura = 1.0 - fx_sstep(0.0, rad * 2.15, r);

                shape = disc * 0.50 + rim * 0.20 + aura * aura * 0.42;
                core_hot = disc * 0.34;
            }

            let hue_shift = fract(h2.x * 0.85 + h4 * 0.35 + phase * 0.08 * anim);
            let pearl = dreamdust_iridescent(hue_shift);
            let src_lifted = clamp(base_rgb * 1.18 + vec3<f32>(0.10, 0.09, 0.13), vec3<f32>(0.0), vec3<f32>(1.0));
            let base_hue = mix(tint, src_lifted, color_mix);
            let mote_col = fx_mix_oklab(base_hue, pearl, clamp(0.48 + 0.42 * irid_amt, 0.0, 0.92));
            let final_col = mix(mote_col, vec3<f32>(1.0, 0.98, 1.0), core_hot * 0.62);

            acc = acc + final_col * (shape * twinkle);
        }
    }

    return acc;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let anim = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let haze_strength = 0.55 + 0.70 * ctx.param_a;
    let dust_strength = 0.55 + 0.75 * ctx.param_b;
    let irid_strength = 0.35 + 0.65 * ctx.param_c;

    // Gentle breathing of dream halo radius & intensity when motion > 0.
    let breathe = 1.0 + 0.16 * sin(phase * 0.95) * anim;

    // Silky 16-tap Gaussian-weighted Vogel spiral disk bloom (ghost-free around stars & edges).
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let max_rad = (24.0 * ctx.px_scale * breathe) * inv_res;
    let ang_jitter = fx_ign(ctx.uv * ctx.res) * FX_TAU;

    var soft_acc = ctx.rgb * 0.18;
    var soft_w = 0.18;
    var hi_acc = ctx.rgb * (fx_sstep(0.36, 0.88, ctx.luma) * 0.18);
    var hi_w = 0.18;

    for (var k = 0; k < 16; k = k + 1) {
        let fk = f32(k) + 0.5;
        let rn = sqrt(fk / 16.0);
        let ang = fk * 2.39996323 + ang_jitter;
        let tap_off = vec2<f32>(cos(ang), sin(ang)) * (rn * max_rad);

        let s = fx_sample(ctx.uv + tap_off);
        let l = fx_luma(s);
        let gw = exp(-2.6 * rn * rn);
        let hw = exp(-2.1 * rn * rn);

        soft_acc = soft_acc + s * gw;
        soft_w = soft_w + gw;
        hi_acc = hi_acc + s * (fx_sstep(0.32, 0.86, l) * hw);
        hi_w = hi_w + hw;
    }

    soft_acc = soft_acc / max(soft_w, 1e-5);
    hi_acc = hi_acc / max(hi_w, 1e-5);

    // Harmonic pearlescent pastel tint derived from scene position & underlying color.
    let veil_flow = vec2<f32>(0.18, -0.14) * phase;
    let veil_noise = fx_fbm(ctx.uv * vec2<f32>(2.8, 2.2) + veil_flow);
    let irid_hue = fract(ctx.uv.x * 0.35 - ctx.uv.y * 0.25 + veil_noise * 0.45 + phase * 0.06 * anim);
    let pearl_pastel = dreamdust_iridescent(irid_hue);
    let harmonic_pastel = fx_mix_oklab(
        mix(ctx.tint, soft_acc, ctx.color_mix),
        pearl_pastel,
        clamp(0.42 + 0.35 * irid_strength, 0.0, 0.85)
    );

    // Orton-style dreamy lift: soft screen blend preserving shadow richness while lifting midtones/highlights.
    let orton_glow = fx_mix_oklab(soft_acc, harmonic_pastel, 0.38 * irid_strength);
    let orton_amt = clamp(0.26 * haze_strength * (0.55 + 0.45 * fx_sstep(0.08, 0.72, fx_luma(soft_acc))), 0.0, 0.55);
    let screen_lift = vec3<f32>(1.0) - (vec3<f32>(1.0) - ctx.rgb) * (vec3<f32>(1.0) - orton_glow * orton_amt);
    var col = mix(ctx.rgb, screen_lift, 0.88);

    // Wide highlight pastel bloom halo.
    let bloom_col = fx_mix_oklab(hi_acc, harmonic_pastel, 0.36 * irid_strength);
    col = col + bloom_col * (0.48 * haze_strength * breathe);

    // Subtle pearlescent atmospheric veil (ethereal glow in darks without muddying contrast).
    let radial = length((ctx.uv - vec2<f32>(0.5, 0.46)) * vec2<f32>(1.0, 0.85));
    let veil_mask = (0.35 + 0.65 * veil_noise) * (1.0 - 0.35 * fx_sstep(0.35, 0.95, radial));
    let shadow_guard = 0.55 + 0.45 * fx_sstep(0.05, 0.55, fx_luma(soft_acc));
    col = col + harmonic_pastel * (0.075 * haze_strength * veil_mask * shadow_guard);

    // Aspect-corrected coordinates for perfectly round bokeh motes & crisp 4-point star sparkles.
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let uv_iso = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let inv_scale = 1.0 / clamp(ctx.scale, 0.35, 2.5);

    // Local image saliency gently boosts stardust luminescence around glowing regions.
    let scene_glow = 0.68 + 0.52 * fx_sstep(0.20, 0.88, max(ctx.luma, fx_luma(soft_acc)));

    // Layer 0 (Far): fine delicate pinpoint stardust & distant sparkles.
    let drift0 = vec2<f32>(-0.24, 0.46) * phase;
    let dust0 = dreamdust_layer(
        uv_iso,
        15.0 * inv_scale,
        drift0,
        phase,
        anim,
        vec2<f32>(11.3, 27.9),
        0.58,
        0.82,
        0.52,
        soft_acc,
        irid_strength,
        ctx.tint,
        ctx.color_mix
    );

    // Layer 1 (Mid): medium luminous bokeh motes & crisp 4-point star sparkles.
    let drift1 = vec2<f32>(-0.42, 0.78) * phase;
    let dust1 = dreamdust_layer(
        uv_iso,
        9.0 * inv_scale,
        drift1,
        phase,
        anim,
        vec2<f32>(53.1, 89.7),
        0.64,
        0.96,
        0.44,
        soft_acc,
        irid_strength,
        ctx.tint,
        ctx.color_mix
    );

    // Layer 2 (Near): larger dreamy foreground bokeh orbs & occasional hero star glints.
    let drift2 = vec2<f32>(-0.68, 1.18) * phase;
    let dust2 = dreamdust_layer(
        uv_iso,
        5.0 * inv_scale,
        drift2,
        phase,
        anim,
        vec2<f32>(107.7, 17.3),
        0.74,
        1.10,
        0.28,
        soft_acc,
        irid_strength,
        ctx.tint,
        ctx.color_mix
    );

    let dust_total = (dust0 * 0.42 + dust1 * 0.62 + dust2 * 0.52) * dust_strength * scene_glow;
    col = col + dust_total;

    return fx_soft_shoulder(col);
}
