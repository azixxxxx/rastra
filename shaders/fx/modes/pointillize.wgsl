// MIT - Rastra v2.3.0 FX Mode 48: `pointillize` (Luminous Divisionist Pointillism)
// Deep jet-black gallery backdrop by default (warm Seurat linen canvas via param_c -> 1),
// crisp cleanly-separated jewel-like circular paint beads, ZERO texture fetches inside
// the 3x3 Voronoi site search (`5` mode taps total!).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    let px = ctx.uv * ctx.res;

    let cell = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.92, 16.0),
        6.0 * ctx.px_scale,
        32.0 * ctx.px_scale
    );

    // Deep jet-black gallery stage by default (Ref #59); sliding param_c -> 1 unlocks linen canvas.
    let dark_stage = vec3<f32>(0.012, 0.014, 0.020);
    let canvas_t = fx_sstep(0.65, 1.0, ctx.param_c);
    var ground = dark_stage;
    if (canvas_t > 0.0) {
        let linen_stage = fx_paper_substrate(ctx.uv, vec3<f32>(0.94, 0.91, 0.84), 0.42);
        ground = mix(dark_stage, linen_stage, canvas_t);
    }

    // Purely geometric 3x3 jittered bead search (ZERO texture samples inside loop!).
    let p = px / cell;
    let base = floor(p);
    var best_d2 = 100.0;
    var best_site = base + vec2<f32>(0.5, 0.5);
    var best_id = base;
    var best_rel = vec2<f32>(0.0, 0.0);

    for (var jy = -1; jy <= 1; jy = jy + 1) {
        for (var jx = -1; jx <= 1; jx = jx + 1) {
            let k = base + vec2<f32>(f32(jx), f32(jy));
            let h2 = fx_hash22(k + vec2<f32>(11.3, 27.9));
            var jitter = vec2<f32>(0.18, 0.18) + h2 * 0.64;
            if (m > 0.0) {
                let orbit_ang = phase * (1.6 + h2.x * 0.9) + h2.y * FX_TAU;
                jitter = clamp(jitter + vec2<f32>(cos(orbit_ang), sin(orbit_ang)) * (0.09 * m), vec2<f32>(0.12), vec2<f32>(0.88));
            }
            let site = k + jitter;
            let rel = p - site;
            let d2 = dot(rel, rel);
            if (d2 < best_d2) {
                best_d2 = d2;
                best_site = site;
                best_id = k;
                best_rel = rel;
            }
        }
    }

    // Sample texture ONLY at the winning site + 4 cardinal neighbors for local exposure (`5` taps total!).
    let site_uv = clamp(best_site * cell / ctx.res, vec2<f32>(0.0005), vec2<f32>(0.9995));
    let dab_raw = fx_sample_rgb(site_uv, ctx.chroma);
    let st = vec2<f32>(cell) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let l0 = fx_luma(fx_sample(site_uv + vec2<f32>(st.x, 0.0)));
    let l1 = fx_luma(fx_sample(site_uv - vec2<f32>(st.x, 0.0)));
    let l2 = fx_luma(fx_sample(site_uv + vec2<f32>(0.0, st.y)));
    let l3 = fx_luma(fx_sample(site_uv - vec2<f32>(0.0, st.y)));
    let mean_luma = fx_luma(dab_raw) * 0.36 + (l0 + l1 + l2 + l3) * 0.16;

    // Adaptive exposure + vibrant jewel-like Oklab chroma & warm/cool divisionist shift.
    let dab_exp = fx_adaptive_exposure(dab_raw, mean_luma);
    let dab_lum = fx_luma(dab_exp);
    let peak = max(dab_exp.r, max(dab_exp.g, dab_exp.b));
    let rnd = fx_hash22(best_id + vec2<f32>(53.1, 89.7));

    // Gate dark void dots cleanly on dark gallery stage so pure black space stays sleek!
    let dot_vis = mix(fx_sstep(0.03, 0.14, peak), 1.0, canvas_t);

    var rad = clamp((0.26 + 0.14 * ctx.param_a) * (0.72 + 0.36 * sqrt(clamp(dab_lum, 0.0, 1.0))) * (0.88 + 0.24 * rnd.x), 0.11, 0.42);
    var sep_amt = (0.20 + 0.34 * ctx.param_b) * (0.40 + 0.60 * ctx.color_mix);
    var lum_shim = 1.0;

    if (m > 0.0) {
        let dab_ph = rnd.x * FX_TAU + best_id.x * 0.37 + best_id.y * 0.53;
        let breath = sin(phase * 2.2 + dab_ph) * 0.20 * m;
        rad = clamp(rad * (1.0 + breath), 0.08, 0.44);
        let shimmer = sin(phase * 2.8 + dab_ph * 1.31 + dab_lum * 3.5) * m;
        lum_shim = 1.0 + shimmer * (0.22 + 0.16 * dab_lum);
        sep_amt = clamp(sep_amt + cos(phase * 2.4 + dab_ph) * 0.26 * m, 0.0, 0.85);
    }

    // Crisp separated circular bead SDF with output-pixel AA.
    let dist = length(best_rel);
    let aa = clamp(0.85 / max(cell, 4.0), 0.02, 0.09);
    let bead_cov = (1.0 - fx_sstep(rad - aa, rad + aa, dist)) * dot_vis;

    // Vivid Oklab chroma lift + warm/cool divisionism.
    let lab = fx_srgb_to_oklab(dab_exp);
    let jewel_base = fx_oklab_to_srgb(vec3<f32>(clamp(lab.x * 1.06, 0.0, 1.0), lab.y * 1.34, lab.z * 1.34));
    let warm_partner = clamp(jewel_base * vec3<f32>(1.16, 1.05, 0.84) + vec3<f32>(0.05, 0.025, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
    let cool_partner = clamp(jewel_base * vec3<f32>(0.84, 1.04, 1.18) + vec3<f32>(0.0, 0.02, 0.055), vec3<f32>(0.0), vec3<f32>(1.0));
    let partner = select(cool_partner, warm_partner, rnd.y > 0.5);
    let separated = fx_mix_oklab(jewel_base, partner, sep_amt);
    let mono_dab = ctx.tint * (0.20 + 0.88 * dab_lum);
    var dab_col = mix(mono_dab, separated, ctx.color_mix);

    // Crisp luminous glass-bead dome shading + tight highlight rim glow on dark gallery backdrop.
    let norm_r = clamp(dist / max(rad, 0.05), 0.0, 1.0);
    let dome = 0.86 + 0.22 * (1.0 - norm_r * norm_r);
    dab_col = fx_soft_shoulder(dab_col * (dome * lum_shim));

    let rim_glow = exp(-max(dist - rad, 0.0) * max(dist - rad, 0.0) * 18.0) * fx_sstep(0.42, 0.90, peak) * (1.0 - canvas_t) * 0.22;
    var col = mix(ground, dab_col, bead_cov);
    col = fx_soft_shoulder(col + dab_col * rim_glow * (1.0 - bead_cov));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
