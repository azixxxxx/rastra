// MIT - Rastra v2.4.0 FX Mode 42: `cmyk_drops` (`CMYK DROPS`)
// Crisp subtractive CMYK rosette halftone (`C=15 deg, M=75 deg, Y=0 deg, K=45 deg`)
// on clean warm archival paper (`fx_paper_substrate`) with 1 px analytical AA coverage,
// zero cell-edge clipping, deep black K solid trapping, and bit-exact static freeze (`4` mode taps).

fn cmyk_rot2(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x - p.y * cs.y, p.x * cs.y + p.y * cs.x);
}

fn cmyk_rot2_inv(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x + p.y * cs.y, -p.x * cs.y + p.y * cs.x);
}

// High-contrast subtractive CMYK separation with crisp highlights and readable dark rosettes.
fn cmyk_decompose(rgb_in: vec3<f32>, k_strength: f32) -> vec4<f32> {
    let raw = clamp(rgb_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let l_raw = fx_luma(raw);
    let exp_rgb = mix(raw, fx_adaptive_exposure(raw, l_raw), 0.55);
    let l_exp = fx_luma(exp_rgb);

    // Vivid chroma lift + crisp graphic S-curve so process inks separate cleanly without grey fog.
    let boosted = clamp(mix(vec3<f32>(l_exp), exp_rgb, 1.38), vec3<f32>(0.0), vec3<f32>(1.0));
    let curved = vec3<f32>(
        mix(boosted.r, fx_sstep(0.03, 0.93, boosted.r), 0.65),
        mix(boosted.g, fx_sstep(0.03, 0.93, boosted.g), 0.65),
        mix(boosted.b, fx_sstep(0.03, 0.93, boosted.b), 0.65)
    );

    // Keep bright highlights clean open archival cream paper.
    let hi_cut = 1.0 - fx_sstep(0.86, 0.97, l_raw);

    let c0 = clamp(1.0 - curved.r, 0.0, 1.0);
    let m0 = clamp(1.0 - curved.g, 0.0, 1.0);
    let y0 = clamp(1.0 - curved.b, 0.0, 1.0);
    let k_raw = min(c0, min(m0, y0));

    // Balanced UCR: deep black K in shadows while keeping chromatic rosette legible in dark scenes.
    let shadow_gate = mix(0.84, 1.0, fx_sstep(0.05, 0.28, l_raw));
    let k = clamp(fx_pow_safe(k_raw, 1.08) * (0.86 + 0.30 * k_strength) * shadow_gate, 0.0, 0.98) * hi_cut;
    let ucr = k * 0.50;
    let inv_u = 1.0 / max(1.0 - ucr, 0.30);
    let c = clamp((c0 - ucr) * inv_u, 0.0, 0.98) * hi_cut;
    let m = clamp((m0 - ucr) * inv_u, 0.0, 0.98) * hi_cut;
    let y = clamp((y0 - ucr) * inv_u, 0.0, 0.98) * hi_cut;
    return vec4<f32>(c, m, y, k);
}

// Evaluate one rotated CMYK ink-drop plate (1 texture tap per plate, 1 px analytical AA).
fn cmyk_plate(
    px: vec2<f32>,
    res: vec2<f32>,
    cell: f32,
    cs: vec2<f32>,
    plate_offset: vec2<f32>,
    plate_seed: vec2<f32>,
    channel_idx: i32,
    k_strength: f32,
    dot_gain: f32,
    bleed: f32,
    motion: f32,
    phase: f32,
) -> vec2<f32> {
    let rpx = cmyk_rot2(px + plate_offset, cs);
    let g = rpx / cell;
    let cid = floor(g);
    let h2 = fx_hash22(cid + plate_seed);
    // Restrained organic jitter (<= 0.09 cell) prevents cell-boundary square clipping!
    let jitter = (h2 - vec2<f32>(0.5, 0.5)) * (0.06 + 0.06 * bleed);
    let local = (g - cid) - vec2<f32>(0.5, 0.5) - jitter;

    let center_px = cmyk_rot2_inv((cid + vec2<f32>(0.5, 0.5)) * cell, cs) - plate_offset;
    let center_uv = clamp(center_px / res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let src = fx_sample(center_uv);
    let cmyk = cmyk_decompose(src, k_strength);

    var ink = cmyk.x;
    if (channel_idx == 1) {
        ink = cmyk.y;
    } else if (channel_idx == 2) {
        ink = cmyk.z;
    } else if (channel_idx == 3) {
        ink = cmyk.w;
    }

    var ink_mod = ink;
    if (motion > 0.0001) {
        let ink_gate = fx_sstep(0.02, 0.14, ink);
        let h_m = fx_hash21(cid + plate_seed * 1.7);
        let wave = sin(phase * 2.1 + (cid.x * 0.24 - cid.y * 0.19) + h_m * FX_TAU);
        ink_mod = clamp(ink + wave * 0.20 * motion * ink_gate * (0.35 + 0.65 * ink), 0.0, 0.99);
    }

    // Subtle organic ink-drop character without destroying rosette geometry or clipping cell edges.
    let h_var = fx_hash21(cid + plate_seed + vec2<f32>(9.1, 3.7));
    let var_r = 0.91 + 0.18 * h_var;
    let ang = fx_atan2_safe(local.y, local.x);
    let h_ang = fx_hash21(cid + plate_seed + vec2<f32>(19.3, 7.1)) * FX_TAU;
    let organic = (sin(ang * 2.0 + h_ang) * 0.016 + cos(ang * 3.0 - h_ang * 1.3) * 0.010) * (0.35 + 0.65 * bleed);

    // Linear area-mapped halftone dot radius (`sqrt(ink * gain)`): C/M/Y smoothly swell to round
    // overlap without square cell contours; only deep K traps to solid black at >88% density.
    let area = clamp(ink_mod * dot_gain, 0.0, 1.0);
    let cmy_swell = select(fx_sstep(0.84, 0.99, ink_mod) * 0.14, 0.0, channel_idx == 3);
    let rad = clamp(sqrt(area) * 0.485 * var_r + cmy_swell, 0.0, 0.62);
    let d_px = (length(local) - (rad + organic)) * cell;

    // Razor-sharp 1 px analytical anti-aliased edge + K-only solid shadow trapping above 88% ink.
    let solid = select(0.0, fx_sstep(0.86, 0.98, ink_mod), channel_idx == 3);
    let dot_cov = clamp(0.5 - d_px, 0.0, 1.0) * fx_sstep(0.015, 0.055, ink_mod);
    let core = max(dot_cov, solid);
    let halo_px = 0.85 + 0.95 * bleed;
    let halo = max(clamp(0.5 - d_px / max(halo_px, 0.85), 0.0, 1.0) * fx_sstep(0.04, 0.12, ink_mod), solid);

    return vec2<f32>(clamp(core, 0.0, 1.0), clamp(halo, 0.0, 1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let px = ctx.uv * res;

    // Crisp, readable rosette screen pitch (~12-13 px at 720p default, scalable via density/scale).
    let cell = clamp(
        res.x * ctx.scale / max(ctx.density * 1.15, 24.0),
        7.0 * ctx.px_scale,
        26.0 * ctx.px_scale
    );
    let dot_gain = 0.85 + 0.35 * ctx.param_a;
    let bleed = ctx.param_b;
    let k_strength = ctx.param_c;

    // Canonical offset-printing CMYK rosette angles: C = 15 deg, M = 75 deg, Y = 0 deg, K = 45 deg.
    let cs_c = vec2<f32>(0.96592583, 0.25881905);
    let cs_m = vec2<f32>(0.25881905, 0.96592583);
    let cs_y = vec2<f32>(1.0, 0.0);
    let cs_k = vec2<f32>(0.70710678, 0.70710678);

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    let reg_static = cell * (0.03 + 0.05 * bleed);
    let reg_anim = cell * (0.18 * m);

    let off_c = vec2<f32>(reg_static * 0.80, -reg_static * 0.45)
        + select(vec2<f32>(0.0), vec2<f32>(sin(phase * 1.30), cos(phase * 1.10)) * reg_anim, m > 0.0);
    let off_m = vec2<f32>(-reg_static * 0.70, reg_static * 0.55)
        + select(vec2<f32>(0.0), vec2<f32>(-sin(phase * 1.30 + 0.9), -cos(phase * 1.15 + 0.6)) * reg_anim, m > 0.0);
    let off_y = vec2<f32>(reg_static * 0.35, reg_static * 0.75)
        + select(vec2<f32>(0.0), vec2<f32>(cos(phase * 1.05 + 1.8), -sin(phase * 1.25 + 1.2)) * (reg_anim * 0.85), m > 0.0);
    let off_k = vec2<f32>(-reg_static * 0.22, -reg_static * 0.24)
        + select(vec2<f32>(0.0), vec2<f32>(-cos(phase * 0.95 + 2.4), sin(phase * 1.00 + 2.1)) * (reg_anim * 0.50), m > 0.0);

    let p_c = cmyk_plate(px, res, cell, cs_c, off_c, vec2<f32>(3.1, 7.3), 0, k_strength, dot_gain, bleed, m, phase);
    let p_m = cmyk_plate(px, res, cell, cs_m, off_m, vec2<f32>(11.7, 2.9), 1, k_strength, dot_gain, bleed, m, phase);
    let p_y = cmyk_plate(px, res, cell, cs_y, off_y, vec2<f32>(17.3, 13.1), 2, k_strength, dot_gain, bleed, m, phase);
    let p_k = cmyk_plate(px, res, cell, cs_k, off_k, vec2<f32>(23.9, 5.7), 3, k_strength, dot_gain, bleed, m, phase);

    // Clean warm archival cream cotton stock via shared `fx_paper_substrate`.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.97, 0.945, 0.885), 0.36);

    // Punchy subtractive process ink transmittances with deep archival K black.
    let ink_c = vec3<f32>(0.015, 0.70, 0.93);
    let ink_m = vec3<f32>(0.94, 0.11, 0.38);
    let ink_y = vec3<f32>(1.00, 0.85, 0.03);
    let ink_k = vec3<f32>(0.022, 0.020, 0.026);

    let halo_w = 0.06 * (0.35 + bleed);
    let cov_c = clamp(p_c.x * 0.98 + p_c.y * halo_w, 0.0, 1.0);
    let cov_m = clamp(p_m.x * 0.98 + p_m.y * halo_w, 0.0, 1.0);
    let cov_y = clamp(p_y.x * 0.98 + p_y.y * halo_w, 0.0, 1.0);
    let cov_k = clamp(p_k.x * 1.00 + p_k.y * (halo_w * 0.75), 0.0, 1.0);

    var col_cmyk = paper;
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_y, cov_y);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_c, cov_c);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_m, cov_m);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_k, cov_k);

    // Crisp dark ink trapping where chromatic dots overlap.
    let overlap = (p_c.x * p_m.x + p_m.x * p_y.x + p_c.x * p_y.x) * (0.05 * (0.35 + bleed));
    col_cmyk = col_cmyk * clamp(1.0 - overlap, 0.86, 1.0);

    // Monochrome archival fallback when color_mix < 1.0.
    let mono_ink = clamp(cov_k * 0.84 + (cov_c + cov_m + cov_y) * 0.22, 0.0, 0.98);
    let col_mono = paper * mix(vec3<f32>(1.0), ink_k * (0.60 + 0.40 * ctx.tint), mono_ink);

    return clamp(mix(col_mono, col_cmyk, ctx.color_mix), vec3<f32>(0.0), vec3<f32>(1.0));
}
