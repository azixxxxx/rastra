// MIT - Rastra v2.4.0 FX Mode 51: `stippling`
// Museum-grade archival pen-and-ink stippling on spotless warm cotton rag (`fx_paper_substrate`):
// 5-tap local exposure stencil (`4` new taps), ZERO texture fetches inside stipple loops,
// razor-sharp 1 px analytical pure India-ink dots (zero muddy gray ghosts!), full-range
// tonal progression, dense velvet shadow packing, and bit-exact static freeze.

fn stipple_rot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

// Purely analytic 3x3 jittered stipple lattice (ZERO texture taps inside loop, 1 px analytical AA!).
fn stipple_layer_analytic(
    px: vec2<f32>,
    cell_px: f32,
    ang_c: f32,
    ang_s: f32,
    seed_off: vec2<f32>,
    darkness: f32,
    edge_weight: f32,
    thr_lo: f32,
    thr_span: f32,
    radius_mul: f32,
    motion: f32,
    phase: f32
) -> f32 {
    let rpx = stipple_rot(px, ang_c, ang_s);
    let g = rpx / cell_px;
    let cid = floor(g);
    let f = g - cid;
    let effective_dark = clamp(darkness + edge_weight * 0.48, 0.0, 1.0);
    var cov = 0.0;

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let ofs = vec2<f32>(f32(i), f32(j));
            let nc = cid + ofs;
            let h2 = fx_hash22(nc + seed_off);
            let h_thr = fx_hash21(nc + seed_off + vec2<f32>(37.1, 91.7));
            let h_sz = fx_hash21(nc + seed_off + vec2<f32>(73.9, 19.3));

            var jitter = vec2<f32>(0.15, 0.15) + h2 * 0.70;
            var thr_mod = 0.0;
            var rad_mod = 1.0;

            if (motion > 0.0001) {
                let orbit_ang = phase * (1.8 + h_sz * 1.1) + h_thr * FX_TAU;
                let boil_step = fx_step_wrap(floor(phase * 5.0 + h_thr * 3.0));
                let reseed_j = fx_hash22(nc + seed_off + vec2<f32>(boil_step * 7.13, boil_step * 11.41)) - vec2<f32>(0.5, 0.5);
                let drift = vec2<f32>(cos(orbit_ang), sin(orbit_ang)) * (0.14 * motion) + reseed_j * (0.18 * motion);
                jitter = clamp(jitter + drift, vec2<f32>(0.08, 0.08), vec2<f32>(0.92, 0.92));

                let contour_wave = sin(phase * 2.3 + h_thr * FX_TAU + effective_dark * 9.5);
                thr_mod = contour_wave * (0.18 * motion);
                rad_mod = clamp(1.0 + contour_wave * (0.24 * motion), 0.65, 1.34);
            }

            let thr = thr_lo + h_thr * thr_span + thr_mod;
            let dot_act = fx_sstep(thr - 0.03, thr + 0.09, effective_dark);

            if (dot_act > 0.005) {
                let d_vec = ofs + jitter - f;
                let dist = length(d_vec);
                // Dot radius grows smoothly with darkness; every dot prints at 100% pure crisp ink (no gray ghosts!).
                let shadow_pack = fx_sstep(0.64, 0.96, effective_dark) * 0.14;
                let organic_r = (0.14 + 0.25 * effective_dark + shadow_pack) * (0.84 + 0.32 * h_sz) * radius_mul * rad_mod;
                let r = min(organic_r * sqrt(dot_act), 0.48);
                let dot_cov = clamp(0.5 + (r - dist) * cell_px, 0.0, 1.0);
                cov = max(cov, dot_cov);
            }
        }
    }
    return cov;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = ctx.uv * ctx.res;
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);

    // 5-tap local exposure & edge stencil (reuses ctx.rgb + 4 cardinal taps = 4 new taps!).
    let st = vec2<f32>(1.35 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let cl = fx_sample(ctx.uv - vec2<f32>(st.x, 0.0));
    let cr = fx_sample(ctx.uv + vec2<f32>(st.x, 0.0));
    let cu = fx_sample(ctx.uv - vec2<f32>(0.0, st.y));
    let cd = fx_sample(ctx.uv + vec2<f32>(0.0, st.y));

    let ll = fx_luma(cl);
    let lr = fx_luma(cr);
    let lu = fx_luma(cu);
    let ld = fx_luma(cd);
    let mean_luma = ctx.luma * 0.36 + (ll + lr + lu + ld) * 0.16;
    let local_contrast = clamp(ctx.luma - mean_luma, -1.0, 1.0);
    let edge = length(vec2<f32>(lr - ll, ld - lu)) * 0.90;

    // Full-range archival tonal response: keeps light midtones (yellow sun, hills) finely stippled
    // while keeping pure sunlit highlights spotless white cotton rag (zero stray dust specks!).
    let raw_l = clamp(ctx.luma, 0.0, 1.0);
    let exposed = mix(ctx.rgb, fx_adaptive_exposure(ctx.rgb, mean_luma), 0.45);
    let tone = clamp(mix(raw_l, fx_luma(exposed), 0.55) + local_contrast * 0.28, 0.0, 1.0);
    let hi_clean = 1.0 - fx_sstep(0.84, 0.93, raw_l);
    let darkness = clamp((1.0 - fx_sstep(0.03, 0.92, tone)) * hi_clean, 0.0, 1.0);

    // Clean spotless bright archival cotton rag paper via `fx_paper_substrate`.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.975, 0.958, 0.922), 0.34 + 0.32 * ctx.param_c);

    // Crisp archival stipple spacing.
    let base_cell = clamp(
        (ctx.res.x / max(ctx.density * 2.15, 46.0)) * ctx.scale,
        3.4 * ctx.px_scale,
        14.0 * ctx.px_scale
    );
    let weight_mul = 0.80 + 0.46 * ctx.param_a;
    let edge_strength = fx_sstep(0.028, 0.16, edge) * (0.58 + 0.92 * ctx.param_b);

    // Layer 1: Primary archival stipple lattice (0 deg).
    let cov1 = stipple_layer_analytic(
        px,
        base_cell,
        1.0,
        0.0,
        vec2<f32>(11.3, 23.7),
        darkness,
        edge_strength * 0.38,
        0.02,
        0.78,
        weight_mul,
        m,
        phase
    );

    // Layer 2: Secondary rotated shadow-packing stipple lattice (37 deg), skipped on spotless highlights.
    var cov2 = 0.0;
    if (clamp(darkness + edge_strength * 0.65 * 0.48, 0.0, 1.0) > 0.14 - 0.18 * m) {
        cov2 = stipple_layer_analytic(
            px,
            base_cell * 0.72,
            0.7986355,
            0.6018150,
            vec2<f32>(53.1, 17.9),
            darkness,
            edge_strength * 0.68,
            0.18,
            0.68,
            weight_mul * 0.96,
            m,
            phase
        );
    }

    // Concentrated razor-sharp fine edge-contour stipple pass along silhouettes (1 px analytical AA).
    var cov_edge = 0.0;
    if (edge_strength > 0.02) {
        let edge_cell = max(base_cell * 0.46, 2.4 * ctx.px_scale);
        let eg = stipple_rot(px, 0.5446390, -0.8386706) / edge_cell;
        let ecid = floor(eg);
        let ef = eg - ecid;
        let eh = fx_hash22(ecid + vec2<f32>(131.7, 67.3));
        var ej = vec2<f32>(0.28, 0.28) + eh * 0.44;
        if (m > 0.0001) {
            let e_ang = phase * 2.6 + fx_hash21(ecid + vec2<f32>(7.7, 13.1)) * FX_TAU;
            ej = clamp(ej + vec2<f32>(cos(e_ang), sin(e_ang)) * (0.10 * m), vec2<f32>(0.20), vec2<f32>(0.80));
        }
        let edist = length(ef - ej);
        let er = clamp((0.18 + 0.20 * edge_strength) * weight_mul, 0.12, 0.38);
        let ethr = fx_hash21(ecid + vec2<f32>(29.4, 103.8)) * 0.50;
        let eact = fx_sstep(ethr, ethr + 0.20, edge_strength);
        cov_edge = clamp(0.5 + (er * sqrt(eact) - edist) * edge_cell, 0.0, 1.0) * fx_sstep(0.02, 0.12, eact);
    }

    // Deep solid ink packing in absolute blacks + subtle silhouette rim relief on dark scenes.
    let deep_solid = fx_sstep(0.92, 0.99, darkness) * 0.96;
    let raw_ink = max(1.0 - (1.0 - cov1) * (1.0 - cov2) * (1.0 - cov_edge), deep_solid);
    let dark_scene = 1.0 - fx_sstep(0.05, 0.24, mean_luma);
    let rim_lift = fx_sstep(0.032, 0.095, edge) * fx_sstep(0.008, 0.045, local_contrast) * dark_scene;
    let ink_cov = clamp(raw_ink * (1.0 - rim_lift * 0.78), 0.0, 0.99);

    // Rich deep archival India ink + clean spot-color accent on chromatic subjects.
    let base_ink = vec3<f32>(0.032, 0.030, 0.038);
    let c_max = max(exposed.r, max(exposed.g, exposed.b));
    let c_min = min(exposed.r, min(exposed.g, exposed.b));
    let chroma_sat = fx_sstep(0.14, 0.45, c_max - c_min);
    let spot_pigment = clamp((exposed / max(c_max, 0.12)) * (0.56 + 0.26 * fx_luma(exposed)), vec3<f32>(0.03), vec3<f32>(0.88));
    let ink_col = mix(base_ink, spot_pigment, ctx.color_mix * chroma_sat * 0.80);

    return clamp(mix(paper, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
