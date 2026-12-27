// MIT - Rastra v2.3.0 FX Mode 42: `cmyk_drops` (`CMYK DROPS`)
// Subtractive CMYK halftone ink-drop screen on warm archival paper (#F7F3EA)
// with classic 15/75/0/45 deg rosette angles, organic drop SDFs, adaptive exposure,
// and image-aware plate-registration breathing + contrast-driven drop pulse.

fn cmyk_rot2(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x - p.y * cs.y, p.x * cs.y + p.y * cs.x);
}

fn cmyk_rot2_inv(p: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * cs.x + p.y * cs.y, -p.x * cs.y + p.y * cs.x);
}

// Adaptive exposure + vibrant chroma lift so dark/twilight scenes stay crisp and colorful on paper.
fn cmyk_decompose(rgb_in: vec3<f32>, k_strength: f32) -> vec4<f32> {
    let rgb = clamp(rgb_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let l0 = fx_luma(rgb);
    let l_lifted = clamp(fx_pow_safe(l0, 0.70) * 0.86 + 0.11, 0.08, 1.0);
    let gain = l_lifted / max(l0, 0.045);
    let rgb_scaled = clamp(rgb * min(gain, 3.2), vec3<f32>(0.0), vec3<f32>(1.0));
    let sat_boost = 1.28 + 0.22 * (1.0 - l0);
    let col_exp = clamp(
        mix(vec3<f32>(l_lifted), rgb_scaled, sat_boost),
        vec3<f32>(0.04),
        vec3<f32>(1.0)
    );

    let c0 = 1.0 - col_exp.r;
    let m0 = 1.0 - col_exp.g;
    let y0 = 1.0 - col_exp.b;
    let k_raw = min(c0, min(m0, y0));

    // Partial GCR/UCR keeps deep shadows rich without flooding dark blues/midtones with black mud.
    let k = clamp(fx_pow_safe(k_raw, 1.38) * (0.62 + 0.26 * k_strength), 0.0, 0.88);
    let ucr = k * 0.64;
    let inv_u = 1.0 / max(1.0 - ucr, 0.24);
    let c = clamp((c0 - ucr) * inv_u, 0.0, 0.94);
    let m = clamp((m0 - ucr) * inv_u, 0.0, 0.94);
    let y = clamp((y0 - ucr) * inv_u, 0.0, 0.94);
    return vec4<f32>(c, m, y, k);
}

// Evaluate one rotated CMYK ink-drop plate; returns vec2(core_coverage, bleed_halo).
fn cmyk_plate(
    px: vec2<f32>,
    res: vec2<f32>,
    cell: f32,
    cs: vec2<f32>,
    plate_offset: vec2<f32>,
    plate_seed: vec2<f32>,
    channel_idx: i32,
    chroma: f32,
    k_strength: f32,
    dot_gain: f32,
    bleed: f32,
    motion: f32,
    phase: f32,
) -> vec2<f32> {
    let rpx = cmyk_rot2(px + plate_offset, cs);
    let g = rpx / cell;
    let cid = floor(g);
    let jitter = (fx_hash22(cid + plate_seed) - vec2<f32>(0.5, 0.5)) * (0.075 * (0.5 + bleed));
    let local = (g - cid) - vec2<f32>(0.5, 0.5) - jitter;

    let center_px = cmyk_rot2_inv((cid + vec2<f32>(0.5, 0.5)) * cell, cs) - plate_offset;
    let center_uv = clamp(center_px / res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let src = fx_sample_rgb(center_uv, chroma);
    let cmyk = cmyk_decompose(src, k_strength);

    var ink = cmyk.x;
    if (channel_idx == 1) {
        ink = cmyk.y;
    } else if (channel_idx == 2) {
        ink = cmyk.z;
    } else if (channel_idx == 3) {
        ink = cmyk.w;
    }

    // Image-aware pulse: bright/high-contrast regions breathe more strongly when motion > 0.
    // Gate by `ink` so pure paper highlights (e.g. moon/specular) never spawn stray dots.
    var ink_mod = ink;
    if (motion > 0.0001) {
        let step_uv = vec2<f32>(cell * 0.75) / res;
        let lum_c = fx_luma(src);
        let lum_r = fx_luma(fx_sample(center_uv + vec2<f32>(step_uv.x, 0.0)));
        let lum_d = fx_luma(fx_sample(center_uv + vec2<f32>(0.0, step_uv.y)));
        let local_edge = clamp((abs(lum_c - lum_r) + abs(lum_c - lum_d)) * 3.2, 0.0, 1.0);
        let hi_weight = clamp(0.32 + 0.45 * fx_sstep(0.35, 0.90, lum_c) + 0.55 * local_edge, 0.25, 1.25);
        let ink_gate = fx_sstep(0.02, 0.14, ink);
        let h = fx_hash21(cid + plate_seed * 1.7);
        let wave = sin(phase * 2.0 + (cid.x * 0.18 - cid.y * 0.14) + h * FX_TAU);
        ink_mod = clamp(ink + wave * 0.15 * motion * hi_weight * ink_gate * (0.35 + 0.65 * ink), 0.0, 0.96);
    }

    // Organic ink-drop radial wobble + paper-capillary micro-edge.
    let ang = fx_atan2_safe(local.y, local.x);
    let h_ang = fx_hash21(cid + plate_seed + vec2<f32>(19.3, 7.1)) * FX_TAU;
    let organic = (sin(ang * 2.0 + h_ang) * 0.022 + cos(ang * 3.0 - h_ang * 1.3) * 0.014) * (0.45 + bleed);
    let fiber = (fx_vnoise2(px * 0.42 + plate_seed) - 0.5) * (0.032 * (0.35 + bleed));

    let rad = clamp(sqrt(max(ink_mod, 0.0)) * 0.515 * dot_gain, 0.0, 0.545);
    let dist = length(local) - (rad + organic + fiber);

    let aa = clamp((1.05 + 0.75 * bleed) / max(cell, 4.0), 0.018, 0.11);
    let core = (1.0 - fx_sstep(-aa, aa, dist)) * fx_sstep(0.015, 0.055, ink_mod);
    let halo_w = aa * (1.8 + 1.6 * bleed);
    let halo = (1.0 - fx_sstep(-aa * 0.5, halo_w, dist)) * fx_sstep(0.03, 0.10, ink_mod);

    // Subtle coffee-ring pigment concentration near the drop rim.
    let rim = fx_sstep(-aa * 2.4, -aa * 0.2, dist) * core * (0.10 * (0.4 + bleed));
    return vec2<f32>(clamp(core + rim, 0.0, 1.0), clamp(halo, 0.0, 1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let px = ctx.uv * res;
    let cell = clamp(res.x * ctx.scale / max(ctx.density * 1.42, 24.0), 4.0 * ctx.px_scale, 28.0 * ctx.px_scale);
    let dot_gain = 0.80 + 0.40 * ctx.param_a;
    let bleed = ctx.param_b;
    let k_strength = ctx.param_c;

    // Classic CMYK rosette angles: C = 15 deg, M = 75 deg, Y = 0 deg, K = 45 deg.
    let cs_c = vec2<f32>(0.96592583, 0.25881905);
    let cs_m = vec2<f32>(0.25881905, 0.96592583);
    let cs_y = vec2<f32>(1.0, 0.0);
    let cs_k = vec2<f32>(0.70710678, 0.70710678);

    // Subtle press registration micro-offsets (static craft + animated harmonic breathing).
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let m = ctx.motion;
    let reg_static = cell * (0.04 + 0.06 * bleed);
    let reg_anim = cell * (0.17 * m);

    let off_c = vec2<f32>(reg_static * 0.7, -reg_static * 0.4)
        + select(vec2<f32>(0.0), vec2<f32>(sin(phase * 1.30), cos(phase * 1.10)) * reg_anim, m > 0.0001);
    let off_m = vec2<f32>(-reg_static * 0.6, reg_static * 0.5)
        + select(vec2<f32>(0.0), vec2<f32>(-sin(phase * 1.30 + 0.9), -cos(phase * 1.15 + 0.6)) * reg_anim, m > 0.0001);
    let off_y = vec2<f32>(reg_static * 0.3, reg_static * 0.7)
        + select(vec2<f32>(0.0), vec2<f32>(cos(phase * 1.05 + 1.8), -sin(phase * 1.25 + 1.2)) * (reg_anim * 0.85), m > 0.0001);
    let off_k = vec2<f32>(-reg_static * 0.2, -reg_static * 0.2)
        + select(vec2<f32>(0.0), vec2<f32>(-cos(phase * 0.95 + 2.4), sin(phase * 1.00 + 2.1)) * (reg_anim * 0.45), m > 0.0001);

    let p_c = cmyk_plate(px, res, cell, cs_c, off_c, vec2<f32>(3.1, 7.3), 0, ctx.chroma, k_strength, dot_gain, bleed, m, phase);
    let p_m = cmyk_plate(px, res, cell, cs_m, off_m, vec2<f32>(11.7, 2.9), 1, ctx.chroma, k_strength, dot_gain, bleed, m, phase);
    let p_y = cmyk_plate(px, res, cell, cs_y, off_y, vec2<f32>(17.3, 13.1), 2, ctx.chroma, k_strength, dot_gain, bleed, m, phase);
    let p_k = cmyk_plate(px, res, cell, cs_k, off_k, vec2<f32>(23.9, 5.7), 3, ctx.chroma, k_strength, dot_gain, bleed, m, phase);

    // Warm archival cotton paper (#F7F3EA) with fine tactile tooth.
    let paper_base = vec3<f32>(0.96862745, 0.95294118, 0.91764706);
    let tooth_fine = (fx_vnoise2(px * 0.38) - 0.5) * 0.026;
    let tooth_broad = (fx_fbm(px * 0.045) - 0.5) * 0.022;
    let paper = clamp(paper_base + vec3<f32>(tooth_fine + tooth_broad) * (0.65 + 0.5 * k_strength), vec3<f32>(0.88), vec3<f32>(1.0));

    // Vibrant process ink transmittances (subtractive overprint).
    let ink_c = vec3<f32>(0.04, 0.76, 0.94);
    let ink_m = vec3<f32>(0.94, 0.08, 0.55);
    let ink_y = vec3<f32>(0.99, 0.89, 0.06);
    let ink_k = vec3<f32>(0.11, 0.10, 0.13);

    // Core ink + subtle capillary bleed overlap halo.
    let cov_c = clamp(p_c.x * 0.92 + p_c.y * (0.14 * (0.4 + bleed)), 0.0, 1.0);
    let cov_m = clamp(p_m.x * 0.92 + p_m.y * (0.14 * (0.4 + bleed)), 0.0, 1.0);
    let cov_y = clamp(p_y.x * 0.92 + p_y.y * (0.14 * (0.4 + bleed)), 0.0, 1.0);
    let cov_k = clamp(p_k.x * 0.90 + p_k.y * (0.10 * (0.4 + bleed)), 0.0, 1.0);

    var col_cmyk = paper;
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_y, cov_y);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_c, cov_c);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_m, cov_m);
    col_cmyk = col_cmyk * mix(vec3<f32>(1.0), ink_k, cov_k);

    // Subtle ink-bleed trapping where two chromatic inks overlap.
    let overlap = (p_c.y * p_m.y + p_m.y * p_y.y + p_c.y * p_y.y) * (0.045 * (0.3 + bleed));
    col_cmyk = col_cmyk * clamp(1.0 - overlap, 0.88, 1.0);

    // Monochrome archival print fallback when color_mix < 1.0.
    let mono_ink = clamp(cov_k * 0.72 + (cov_c + cov_m + cov_y) * 0.22, 0.0, 0.94);
    let col_mono = paper * mix(vec3<f32>(1.0), ink_k * (0.65 + 0.35 * ctx.tint), mono_ink);

    return clamp(mix(col_mono, col_cmyk, ctx.color_mix), vec3<f32>(0.0), vec3<f32>(1.0));
}
