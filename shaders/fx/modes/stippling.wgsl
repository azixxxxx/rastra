// MIT - Rastra v2.3.0 FX Mode 51: `stippling`
// Museum-grade archival pen-and-ink stippling on crisp bright cotton paper (`fx_paper_substrate`):
// 5-tap local exposure stencil (`4` new taps — cut from 36!), ZERO texture fetches inside
// stipple loops, dense near-black ink shadow packing, vibrant spot-color accent, bit-exact static.

fn stipple_rot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

// Purely analytic 3x3 jittered stipple lattice (ZERO texture taps inside loop!).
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
    let aa = clamp(0.82 / max(cell_px, 2.5), 0.04, 0.22);
    let effective_dark = clamp(darkness + edge_weight * 0.45, 0.0, 1.0);
    var cov = 0.0;

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let ofs = vec2<f32>(f32(i), f32(j));
            let nc = cid + ofs;
            let h2 = fx_hash22(nc + seed_off);
            let h_thr = fx_hash21(nc + seed_off + vec2<f32>(37.1, 91.7));
            let h_sz = fx_hash21(nc + seed_off + vec2<f32>(73.9, 19.3));

            var jitter = vec2<f32>(0.14, 0.14) + h2 * 0.72;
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
            let dot_act = fx_sstep(thr - 0.05, thr + 0.12, effective_dark);

            if (dot_act > 0.005) {
                let d_vec = ofs + jitter - f;
                let dist = length(d_vec);
                // Allow dense near-black packing in deep shadows (`r` up to 0.45 * cell).
                let shadow_pack = fx_sstep(0.62, 0.96, effective_dark) * 0.12;
                let organic_r = (0.16 + 0.25 * effective_dark + shadow_pack) * (0.82 + 0.34 * h_sz) * radius_mul * rad_mod;
                let r = min(organic_r * dot_act, 0.45);
                let dot_cov = (1.0 - fx_sstep(r - aa, r + aa, dist)) * (0.84 + 0.16 * dot_act);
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
    let st = vec2<f32>(1.5 * ctx.px_scale) / max(ctx.res, vec2<f32>(1.0, 1.0));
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
    let edge = length(vec2<f32>(lr - ll, ld - lu)) * 0.85;

    // Adaptive archival contrast: deep rich ink in shadows, pure open white paper in highlights.
    let exposed = fx_adaptive_exposure(ctx.rgb, mean_luma);
    let tone = clamp(fx_luma(exposed) + local_contrast * 0.30, 0.0, 1.0);
    let darkness = clamp(1.0 - fx_sstep(0.05, 0.86, tone), 0.0, 1.0);

    // Clean bright archival cotton paper via `fx_paper_substrate`.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.965, 0.945, 0.905), 0.42 + 0.35 * ctx.param_c);

    // Crisp multi-scale stipple spacing.
    let base_cell = clamp(
        (ctx.res.x / max(ctx.density * 2.05, 44.0)) * ctx.scale,
        3.6 * ctx.px_scale,
        15.0 * ctx.px_scale
    );
    let weight_mul = 0.78 + 0.48 * ctx.param_a;
    let edge_strength = fx_sstep(0.03, 0.20, edge) * (0.50 + 0.95 * ctx.param_b);

    // Layer 1: Primary archival stipple lattice (0 deg).
    let cov1 = stipple_layer_analytic(
        px,
        base_cell,
        1.0,
        0.0,
        vec2<f32>(11.3, 23.7),
        darkness,
        edge_strength * 0.35,
        0.04,
        0.72,
        weight_mul,
        m,
        phase
    );

    // Layer 2: Secondary rotated shadow-packing stipple lattice (37 deg), skipped on bright areas.
    var cov2 = 0.0;
    if (clamp(darkness + edge_strength * 0.65 * 0.45, 0.0, 1.0) > 0.15 - 0.18 * m) {
        cov2 = stipple_layer_analytic(
            px,
            base_cell * 0.72,
            0.7986355,
            0.6018150,
            vec2<f32>(53.1, 17.9),
            darkness,
            edge_strength * 0.65,
            0.20,
            0.66,
            weight_mul * 0.94,
            m,
            phase
        );
    }

    // Concentrated fine edge-contour stipple pass along silhouettes (zero texture taps).
    var cov_edge = 0.0;
    if (edge_strength > 0.02) {
        let edge_cell = max(base_cell * 0.48, 2.4 * ctx.px_scale);
        let eg = stipple_rot(px, 0.5446390, -0.8386706) / edge_cell;
        let ecid = floor(eg);
        let ef = eg - ecid;
        let eh = fx_hash22(ecid + vec2<f32>(131.7, 67.3));
        var ej = vec2<f32>(0.30, 0.30) + eh * 0.40;
        if (m > 0.0001) {
            let e_ang = phase * 2.6 + fx_hash21(ecid + vec2<f32>(7.7, 13.1)) * FX_TAU;
            ej = clamp(ej + vec2<f32>(cos(e_ang), sin(e_ang)) * (0.10 * m), vec2<f32>(0.22), vec2<f32>(0.78));
        }
        let edist = length(ef - ej);
        let er = clamp((0.18 + 0.18 * edge_strength) * weight_mul, 0.10, 0.34);
        let eaa = clamp(0.85 / max(edge_cell, 2.0), 0.05, 0.24);
        let ethr = fx_hash21(ecid + vec2<f32>(29.4, 103.8)) * 0.55;
        let eact = fx_sstep(ethr, ethr + 0.24, edge_strength);
        cov_edge = (1.0 - fx_sstep(er - eaa, er + eaa, edist)) * eact * (0.78 + 0.22 * edge_strength);
    }

    let raw_ink = 1.0 - (1.0 - cov1 * 0.94) * (1.0 - cov2 * 0.90) * (1.0 - cov_edge * 0.92);
    let ink_cov = clamp(raw_ink, 0.0, 0.98);

    // Rich deep India ink + vivid spot-color accent on chromatic subjects (like Ref #61).
    let base_ink = vec3<f32>(0.058, 0.056, 0.068);
    let c_max = max(exposed.r, max(exposed.g, exposed.b));
    let c_min = min(exposed.r, min(exposed.g, exposed.b));
    let chroma_sat = fx_sstep(0.14, 0.45, c_max - c_min);
    let spot_pigment = clamp((exposed / max(c_max, 0.12)) * (0.62 + 0.28 * fx_luma(exposed)), vec3<f32>(0.04), vec3<f32>(0.92));
    let ink_col = mix(base_ink, spot_pigment, ctx.color_mix * chroma_sat * 0.85);

    return clamp(mix(paper, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
