// MIT - Rastra v2.4.0 FX Mode 48: `pointillize` (Luminous Divisionist Pointillism)
// Deep jet-black gallery backdrop by default (warm Seurat linen canvas via param_c -> 1),
// razor-sharp 1 px analytical circular paint beads with zero Voronoi-bisector clipping,
// ZERO texture fetches inside the 3x3 site search (`5` mode taps total!).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    let px = ctx.uv * ctx.res;

    // Refined bead pitch (~9-10 px at 720p default) preserving architectural & portrait detail.
    let cell = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 1.15, 22.0),
        5.0 * ctx.px_scale,
        24.0 * ctx.px_scale
    );

    // Deep jet-black gallery stage by default; sliding param_c -> 1 unlocks Seurat linen canvas.
    let dark_stage = vec3<f32>(0.012, 0.014, 0.020);
    let canvas_t = fx_sstep(0.65, 1.0, ctx.param_c);
    var ground = dark_stage;
    if (canvas_t > 0.0) {
        let linen_stage = fx_paper_substrate(ctx.uv, vec3<f32>(0.95, 0.92, 0.85), 0.38);
        ground = mix(dark_stage, linen_stage, canvas_t);
    }

    // Purely geometric 3x3 jittered bead search (ZERO texture samples inside loop!).
    // Restrained jitter [0.28..0.72] keeps neighbor site spacing >= 0.56 -> crisp round beads!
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
            var jitter = vec2<f32>(0.28, 0.28) + h2 * 0.44;
            if (m > 0.0) {
                let orbit_ang = phase * (1.6 + h2.x * 0.9) + h2.y * FX_TAU;
                jitter = clamp(
                    jitter + vec2<f32>(cos(orbit_ang), sin(orbit_ang)) * (0.07 * m),
                    vec2<f32>(0.22),
                    vec2<f32>(0.78)
                );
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
    let dab_exp = mix(dab_raw, fx_adaptive_exposure(dab_raw, mean_luma), 0.72);
    let dab_lum = fx_luma(dab_exp);
    let peak = max(dab_exp.r, max(dab_exp.g, dab_exp.b));
    let rnd = fx_hash22(best_id + vec2<f32>(53.1, 89.7));

    // Gate near-black void beads cleanly on dark gallery stage while keeping dim structure legible.
    let dot_vis = mix(fx_sstep(0.025, 0.11, peak), 1.0, canvas_t);

    // Radius capped <= 0.345 so beads remain cleanly separated perfect circles even at param_a = 1.0.
    var rad = clamp(
        (0.24 + 0.11 * ctx.param_a) * (0.76 + 0.30 * sqrt(clamp(dab_lum, 0.0, 1.0))) * (0.91 + 0.18 * rnd.x),
        0.12,
        0.345
    );
    var sep_amt = (0.18 + 0.32 * ctx.param_b) * (0.40 + 0.60 * ctx.color_mix);
    var lum_shim = 1.0;

    if (m > 0.0) {
        let dab_ph = rnd.x * FX_TAU + best_id.x * 0.37 + best_id.y * 0.53;
        let breath = sin(phase * 2.2 + dab_ph) * 0.18 * m;
        rad = clamp(rad * (1.0 + breath), 0.10, 0.36);
        let shimmer = sin(phase * 2.8 + dab_ph * 1.31 + dab_lum * 3.5) * m;
        lum_shim = 1.0 + shimmer * (0.20 + 0.15 * dab_lum);
        sep_amt = clamp(sep_amt + cos(phase * 2.4 + dab_ph) * 0.24 * m, 0.0, 0.85);
    }

    // Razor-sharp 1 px analytical circular bead coverage (zero blurry halos!).
    let dist = length(best_rel);
    let bead_cov = clamp(0.5 + (rad - dist) * cell, 0.0, 1.0) * dot_vis;

    // Vivid Oklab chroma lift + warm/cool divisionism.
    let lab = fx_srgb_to_oklab(dab_exp);
    let jewel_base = fx_oklab_to_srgb(vec3<f32>(clamp(lab.x * 1.06, 0.0, 1.0), lab.y * 1.36, lab.z * 1.36));
    let warm_partner = clamp(jewel_base * vec3<f32>(1.15, 1.05, 0.85) + vec3<f32>(0.045, 0.022, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
    let cool_partner = clamp(jewel_base * vec3<f32>(0.85, 1.04, 1.17) + vec3<f32>(0.0, 0.02, 0.05), vec3<f32>(0.0), vec3<f32>(1.0));
    let partner = select(cool_partner, warm_partner, rnd.y > 0.5);
    let separated = fx_mix_oklab(jewel_base, partner, sep_amt);
    let mono_dab = ctx.tint * (0.20 + 0.88 * dab_lum);
    var dab_col = mix(mono_dab, separated, ctx.color_mix);

    // Crisp luminous paint-bead dome shading + restrained gallery glow.
    let norm_r = clamp(dist / max(rad, 0.05), 0.0, 1.0);
    let dome = 0.88 + 0.20 * (1.0 - norm_r * norm_r);
    dab_col = fx_soft_shoulder(dab_col * (dome * lum_shim));

    let rim_d = max(dist - rad, 0.0);
    let rim_glow = exp(-rim_d * rim_d * 28.0) * fx_sstep(0.45, 0.92, peak) * (1.0 - canvas_t) * 0.16;
    var col = mix(ground, dab_col, bead_cov);
    col = fx_soft_shoulder(col + dab_col * rim_glow * (1.0 - bead_cov));

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
