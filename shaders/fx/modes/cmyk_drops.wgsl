// MIT - Rastra v2.3.0 FX Mode 42: `cmyk_drops` (`CMYK DROPS`)
// Bold organic subtractive CMYK ink-drop screen on warm archival paper (`fx_paper_substrate`)
// with classic 15/75/0/45 deg rosette angles, varied drop radii, deep black K ink,
// and bit-exact static freeze (`<= 4` mode taps).

fn cmyk_rot2(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x - p.y * cs.y, p.x * cs.y + p.y * cs.x);
}

fn cmyk_rot2_inv(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x + p.y * cs.y, -p.x * cs.y + p.y * cs.x);
}

// High-contrast subtractive CMYK separation preserving deep black K and clean cream highlights.
fn cmyk_decompose(rgb_in: vec3<f32>, k_strength: f32) -> vec4<f32> {
    let raw = clamp(rgb_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let l_raw = fx_luma(raw);
    let exp_rgb = fx_adaptive_exposure(raw, l_raw);
    let l_exp = fx_luma(exp_rgb);

    // Vivid chroma lift + crisp graphic S-curve so inks separate cleanly without grey smog.
    let boosted = clamp(mix(vec3<f32>(l_exp), exp_rgb, 1.42), vec3<f32>(0.0), vec3<f32>(1.0));
    let curved = vec3<f32>(
        fx_sstep(0.05, 0.90, boosted.r),
        fx_sstep(0.05, 0.90, boosted.g),
        fx_sstep(0.05, 0.90, boosted.b)
    );

    // Keep bright highlights clean open cream paper.
    let hi_cut = 1.0 - fx_sstep(0.84, 0.96, l_raw);

    let c0 = clamp(1.0 - curved.r, 0.0, 1.0);
    let m0 = clamp(1.0 - curved.g, 0.0, 1.0);
    let y0 = clamp(1.0 - curved.b, 0.0, 1.0);
    let k_raw = min(c0, min(m0, y0));

    // Bold dense black K plate with balanced UCR so chromatic pools stay vivid.
    let k = clamp(fx_pow_safe(k_raw, 1.02) * (0.88 + 0.32 * k_strength), 0.0, 0.96) * hi_cut;
    let ucr = k * 0.52;
    let inv_u = 1.0 / max(1.0 - ucr, 0.28);
    let c = clamp((c0 - ucr) * inv_u, 0.0, 0.96) * hi_cut;
    let m = clamp((m0 - ucr) * inv_u, 0.0, 0.96) * hi_cut;
    let y = clamp((y0 - ucr) * inv_u, 0.0, 0.96) * hi_cut;
    return vec4<f32>(c, m, y, k);
}

// Evaluate one rotated organic CMYK ink-drop plate (1 texture tap per plate).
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
    let jitter = (h2 - vec2<f32>(0.5, 0.5)) * (0.24 * (0.65 + 0.70 * bleed));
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

    // Zero extra texture taps during animation: harmonic drop-size pulse gated by ink density.
    var ink_mod = ink;
    if (motion > 0.0001) {
        let ink_gate = fx_sstep(0.02, 0.14, ink);
        let h_m = fx_hash21(cid + plate_seed * 1.7);
        let wave = sin(phase * 2.1 + (cid.x * 0.24 - cid.y * 0.19) + h_m * FX_TAU);
        ink_mod = clamp(ink + wave * 0.22 * motion * ink_gate * (0.35 + 0.65 * ink), 0.0, 0.98);
    }

    // Multi-scale organic drop radius variance + hand-spattered liquid contour wobble.
    let h_var = fx_hash21(cid + plate_seed + vec2<f32>(9.1, 3.7));
    let var_r = 0.70 + 0.54 * h_var;
    let ang = fx_atan2_safe(local.y, local.x);
    let h_ang = fx_hash21(cid + plate_seed + vec2<f32>(19.3, 7.1)) * FX_TAU;
    let organic = (sin(ang * 2.0 + h_ang) * 0.036 + cos(ang * 3.0 - h_ang * 1.3) * 0.022) * (0.50 + 0.85 * bleed);
    let fiber = (fx_vnoise2(px * 0.24 + plate_seed) - 0.5) * (0.026 * (0.35 + bleed));

    let rad = clamp(sqrt(max(ink_mod, 0.0)) * 0.49 * var_r * dot_gain, 0.0, 0.57);
    let dist = length(local) - (rad + organic + fiber);

    let aa = clamp((0.92 + 0.38 * bleed) / max(cell, 4.0), 0.015, 0.085);
    let core = (1.0 - fx_sstep(-aa, aa, dist)) * fx_sstep(0.02, 0.07, ink_mod);
    let halo_w = aa * (1.7 + 1.4 * bleed);
    let halo = (1.0 - fx_sstep(-aa * 0.4, halo_w, dist)) * fx_sstep(0.04, 0.12, ink_mod);

    // Subtle capillary pigment rim concentration along the edge of each ink blob.
    let rim = fx_sstep(-aa * 2.2, -aa * 0.15, dist) * core * (0.12 * (0.4 + bleed));
    return vec2<f32>(clamp(core + rim, 0.0, 1.0), clamp(halo, 0.0, 1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let px = ctx.uv * res;

    // 2.5x larger bold organic ink drops (~25 px at 720p default).
    let cell = clamp(
        res.x * ctx.scale / max(ctx.density * 0.48, 10.0),
        12.0 * ctx.px_scale,
        68.0 * ctx.px_scale
    );
    let dot_gain = 0.84 + 0.36 * ctx.param_a;
    let bleed = ctx.param_b;
    let k_strength = ctx.param_c;

    // Classic CMYK rosette angles: C = 15 deg, M = 75 deg, Y = 0 deg, K = 45 deg.
    let cs_c = vec2<f32>(0.96592583, 0.25881905);
    let cs_m = vec2<f32>(0.25881905, 0.96592583);
    let cs_y = vec2<f32>(1.0, 0.0);
    let cs_k = vec2<f32>(0.70710678, 0.70710678);

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(m, ctx.speed);
    let reg_static = cell * (0.05 + 0.08 * bleed);
    let reg_anim = cell * (0.20 * m);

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

    // Warm archival cream paper via shared `fx_paper_substrate`.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.96, 0.925, 0.84), 0.45);

    // Punchy subtractive screenprint ink transmittances.
    let ink_c = vec3<f32>(0.02, 0.72, 0.94);
    let ink_m = vec3<f32>(0.96, 0.14, 0.38);
    let ink_y = vec3<f32>(1.00, 0.84, 0.04);
    let ink_k = vec3<f32>(0.045, 0.042, 0.050);

    let cov_c = clamp(p_c.x * 0.95 + p_c.y * (0.14 * (0.35 + bleed)), 0.0, 1.0);
    let cov_m = clamp(p_m.x * 0.95 + p_m.y * (0.14 * (0.35 + bleed)), 0.0, 1.0);
    let cov_y = clamp(p_y.x * 0.95 + p_y.y * (0.14 * (0.35 + bleed)), 0.0, 1.0);
    let cov_k = clamp(p_k.x * 0.96 + p_k.y * (0.10 * (0.35 + bleed)), 0.0, 1.0);

    var col_cmyk = paper;
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_y, cov_y);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_c, cov_c);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_m, cov_m);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_k, cov_k);

    // Rich dark trapping where chromatic ink blobs overlap.
    let overlap = (p_c.y * p_m.y + p_m.y * p_y.y + p_c.y * p_y.y) * (0.06 * (0.35 + bleed));
    col_cmyk = col_cmyk * clamp(1.0 - overlap, 0.84, 1.0);

    // Monochrome archival fallback when color_mix < 1.0.
    let mono_ink = clamp(cov_k * 0.80 + (cov_c + cov_m + cov_y) * 0.24, 0.0, 0.96);
    let col_mono = paper * mix(vec3<f32>(1.0), ink_k * (0.60 + 0.40 * ctx.tint), mono_ink);

    return clamp(mix(col_mono, col_cmyk, ctx.color_mix), vec3<f32>(0.0), vec3<f32>(1.0));
}
