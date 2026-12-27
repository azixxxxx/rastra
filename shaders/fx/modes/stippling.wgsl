// MIT - Rastra v2.3.0 FX Mode 51: `stippling`
// Archival pen-and-ink weighted stippling on warm archival paper (#F5F1E8).
// Multi-layer jittered organic ink dots (fx_hash22) with adaptive sqrt(luma) lift,
// concentrated edge-contour stippling along nb.edge, subtle ink-tint color wash,
// and image-aware contour shimmer + paper-grain boil when ctx.motion > 0.0.

fn stipple_rot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn stipple_unrot(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(p.x * c + p.y * s, -p.x * s + p.y * c);
}

fn stipple_layer(
    px: vec2<f32>,
    res: vec2<f32>,
    cell_px: f32,
    ang_c: f32,
    ang_s: f32,
    seed_off: vec2<f32>,
    thr_lo: f32,
    thr_span: f32,
    radius_mul: f32,
    edge_weight: f32,
    motion: f32,
    phase: f32
) -> f32 {
    let rpx = stipple_rot(px, ang_c, ang_s);
    let g = rpx / cell_px;
    let cid = floor(g);
    let f = g - cid;
    let aa = clamp(0.85 / max(cell_px, 2.0), 0.04, 0.24);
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
                let orbit_ang = phase * (1.7 + h_sz * 1.1) + h_thr * FX_TAU;
                let boil_step = floor(phase * 5.0 + h_thr * 3.0);
                let reseed_j = fx_hash22(nc + seed_off + vec2<f32>(boil_step * 7.13, boil_step * 11.41)) - vec2<f32>(0.5, 0.5);
                let drift = vec2<f32>(cos(orbit_ang), sin(orbit_ang)) * (0.14 * motion) + reseed_j * (0.20 * motion);
                jitter = clamp(jitter + drift, vec2<f32>(0.08, 0.08), vec2<f32>(0.92, 0.92));
            }

            let dot_rot_px = (nc + jitter) * cell_px;
            let dot_uv = clamp(stipple_unrot(dot_rot_px, ang_c, ang_s) / res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
            let dot_rgb = fx_sample(dot_uv);
            let dot_luma = fx_luma(dot_rgb);
            // Adaptive sqrt(luma) lift so dark photos retain expressive stippled shading instead of solid black.
            let lifted = sqrt(clamp(dot_luma, 0.0, 1.0));
            let dark = clamp(1.0 - lifted, 0.0, 1.0);
            let effective_dark = clamp(dark + edge_weight * 0.42, 0.0, 1.0);

            if (motion > 0.0001) {
                let contour_wave = sin(phase * 2.2 + h_thr * FX_TAU + dark * 10.5);
                thr_mod = contour_wave * (0.20 * motion);
                rad_mod = clamp(1.0 + contour_wave * (0.24 * motion), 0.65, 1.32);
            }

            let thr = thr_lo + h_thr * thr_span + thr_mod;
            let dot_act = fx_sstep(thr - 0.06, thr + 0.14, effective_dark);

            if (dot_act > 0.005) {
                let d_vec = ofs + jitter - f;
                let dist = length(d_vec);
                let organic_r = (0.14 + 0.21 * effective_dark) * (0.80 + 0.36 * h_sz) * radius_mul * rad_mod;
                let r = min(organic_r * dot_act, 0.37);
                let dot_cov = (1.0 - fx_sstep(r - aa, r + aa, dist)) * (0.78 + 0.22 * dot_act);
                cov = max(cov, dot_cov);
            }
        }
    }
    return cov;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let px = ctx.uv * ctx.res;
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Base archival paper (#F5F1E8) with tactile cotton-rag fiber grain.
    let paper_base = vec3<f32>(0.9607843, 0.9450980, 0.9098039);
    var grain_off = vec2<f32>(0.0, 0.0);
    if (m > 0.0001) {
        let boil_idx = floor(phase * 7.5);
        grain_off = vec2<f32>(boil_idx * 17.3, boil_idx * 29.1);
    }
    let grain_uv = px / max(ctx.px_scale * 2.4, 1.2) + grain_off;
    let fiber_fine = fx_vnoise2(grain_uv * 0.95) - 0.5;
    let fiber_broad = fx_fbm(grain_uv * 0.14 + vec2<f32>(4.2, 8.7)) - 0.5;
    let paper_strength = 0.55 + 0.90 * ctx.param_c;
    let paper_grain = (fiber_fine * 0.042 + fiber_broad * 0.036) * paper_strength;
    var paper = clamp(
        paper_base + vec3<f32>(paper_grain * 1.02, paper_grain * 0.98, paper_grain * 0.86),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );

    // Subtle optional archival watercolor / ink-tint wash on the paper (chroma-weighted so dark areas stay warm #F5F1E8).
    if (ctx.color_mix > 0.001) {
        let c_max = max(nb.mean_rgb.r, max(nb.mean_rgb.g, nb.mean_rgb.b));
        let c_min = min(nb.mean_rgb.r, min(nb.mean_rgb.g, nb.mean_rgb.b));
        let chroma_w = fx_sstep(0.06, 0.36, c_max - c_min);
        let hue_norm = nb.mean_rgb / max(c_max, 0.08);
        let wash_tint = mix(vec3<f32>(1.0, 1.0, 1.0), clamp(hue_norm * 0.28 + vec3<f32>(0.76), vec3<f32>(0.78), vec3<f32>(1.02)), chroma_w);
        paper = mix(paper, clamp(paper * wash_tint, vec3<f32>(0.0), vec3<f32>(1.0)), ctx.color_mix * 0.65);
    }

    // Calibrate multi-layer cell spacing from density & scale.
    let base_cell = clamp(
        (ctx.res.x / max(ctx.density * 2.15, 42.0)) * ctx.scale,
        3.4 * ctx.px_scale,
        18.0 * ctx.px_scale
    );
    let weight_mul = 0.72 + 0.56 * ctx.param_a;
    let edge_strength = fx_sstep(0.025, 0.19, nb.edge) * (0.50 + 1.00 * ctx.param_b);

    // Layer 1: Primary archival stipple dots (0 deg, broadest structural shading).
    let cov1 = stipple_layer(
        px,
        ctx.res,
        base_cell,
        1.0,
        0.0,
        vec2<f32>(11.3, 23.7),
        0.05,
        0.74,
        weight_mul,
        edge_strength * 0.35,
        m,
        phase
    );

    // Layer 2: Secondary midtone/shadow stipple dots (37 deg, denser fill).
    let cov2 = stipple_layer(
        px,
        ctx.res,
        base_cell * 0.71,
        0.7986355,
        0.6018150,
        vec2<f32>(53.1, 17.9),
        0.18,
        0.72,
        weight_mul * 0.92,
        edge_strength * 0.55,
        m,
        phase
    );

    // Layer 3: Fine highlight-transition & deep-shadow micro-stippling (71 deg).
    let cov3 = stipple_layer(
        px,
        ctx.res,
        base_cell * 0.50,
        0.3255682,
        0.9455186,
        vec2<f32>(89.4, 41.2),
        0.34,
        0.62,
        weight_mul * 0.84,
        edge_strength * 0.90,
        m,
        phase
    );

    // Dedicated concentrated edge-contour stippling along nb.edge.
    var cov_edge = 0.0;
    if (edge_strength > 0.02) {
        let edge_cell = max(base_cell * 0.42, 2.2 * ctx.px_scale);
        let eg = stipple_rot(px, 0.5446390, -0.8386706) / edge_cell;
        let ecid = floor(eg);
        let ef = eg - ecid;
        let eh = fx_hash22(ecid + vec2<f32>(131.7, 67.3));
        var ej = vec2<f32>(0.34, 0.34) + eh * 0.32;
        if (m > 0.0001) {
            let e_ang = phase * 2.6 + fx_hash21(ecid + vec2<f32>(7.7, 13.1)) * FX_TAU;
            ej = clamp(ej + vec2<f32>(cos(e_ang), sin(e_ang)) * (0.10 * m), vec2<f32>(0.26), vec2<f32>(0.74));
        }
        let edist = length(ef - ej);
        let er = clamp((0.14 + 0.16 * edge_strength) * weight_mul, 0.08, 0.26);
        let eaa = clamp(0.85 / max(edge_cell, 2.0), 0.05, 0.26);
        let ethr = fx_hash21(ecid + vec2<f32>(29.4, 103.8)) * 0.65;
        let eact = fx_sstep(ethr, ethr + 0.25, edge_strength);
        cov_edge = (1.0 - fx_sstep(er - eaa, er + eaa, edist)) * eact * (0.72 + 0.28 * edge_strength);
    }

    // Combine stipple ink density organically (paper still breathes in shadows).
    let raw_ink = 1.0 - (1.0 - cov1 * 0.88) * (1.0 - cov2 * 0.84) * (1.0 - cov3 * 0.78) * (1.0 - cov_edge * 0.90);
    let ink_cov = clamp(raw_ink, 0.0, 0.96);

    // Rich archival India ink (warm charcoal-sepia) with optional subtle color-tint wash.
    let base_ink = vec3<f32>(0.105, 0.096, 0.088);
    let tinted_ink = mix(base_ink, clamp(ctx.rgb * 0.44 + vec3<f32>(0.035, 0.030, 0.028), vec3<f32>(0.02), vec3<f32>(0.42)), ctx.color_mix * 0.78);
    // Slight ink density pooling variation from paper fibers.
    let ink_col = clamp(tinted_ink + vec3<f32>(fiber_fine * 0.028), vec3<f32>(0.02), vec3<f32>(0.48));

    return clamp(mix(paper, ink_col, ink_cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
