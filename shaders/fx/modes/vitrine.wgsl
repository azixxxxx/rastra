// MIT - Rastra v2.4.0 FX Mode 67: `vitrine` (Architectural Museum Display Vitrine Glass)
// Razor-sharp low-iron glass panes with integer-snapped static interior clarity + 5-tap
// Catmull-Rom bicubic sampling, 45-deg mitered chamfer bevel refraction + Cauchy edge
// dispersion (7 taps max, 0 pre-taps), hairline translucent miter seams, and dark-guarded sheen.
// Sliders: param_a = PANES, param_b = BEVEL, param_c = GLARE.

fn vitrine_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>) -> vec3<f32> {
    let ts = max(tex_size, vec2<f32>(1.0, 1.0));
    let inv = vec2<f32>(1.0, 1.0) / ts;
    let sp = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)) * ts;
    let tc = floor(sp - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sp - tc;
    let f2 = f * f;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = vec2<f32>(1.0, 1.0) + f2 * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f2 * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let off12 = w2 / max(w12, vec2<f32>(1e-5, 1e-5));

    let p0 = (tc - vec2<f32>(1.0, 1.0)) * inv;
    let p3 = (tc + vec2<f32>(2.0, 2.0)) * inv;
    let p12 = (tc + off12) * inv;

    let c_tc = fx_sample(vec2<f32>(p12.x, p0.y));
    let c_ml = fx_sample(vec2<f32>(p0.x, p12.y));
    let c_mc = fx_sample(p12);
    let c_mr = fx_sample(vec2<f32>(p3.x, p12.y));
    let c_bc = fx_sample(vec2<f32>(p12.x, p3.y));

    let wt_tc = w12.x * w0.y;
    let wt_ml = w0.x * w12.y;
    let wt_mc = w12.x * w12.y;
    let wt_mr = w3.x * w12.y;
    let wt_bc = w12.x * w3.y;
    let w_sum = max(wt_tc + wt_ml + wt_mc + wt_mr + wt_bc, 1e-5);
    let acc = c_tc * wt_tc + c_ml * wt_ml + c_mc * wt_mc + c_mr * wt_mr + c_bc * wt_bc;
    return clamp(acc / w_sum, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));

    // Architectural display pane grid driven by PANES (`param_a`).
    let dens_mod = clamp(mix(1.0, ctx.density / 72.0, 0.25), 0.75, 1.35);
    let pane_div = mix(2.5, 7.5, ctx.param_a) * dens_mod;
    let tile_px = clamp(
        (min(ctx.res.x, ctx.res.y) * clamp(ctx.scale, 0.55, 1.85)) / max(pane_div, 1.5),
        56.0 * ctx.px_scale,
        360.0 * ctx.px_scale
    );

    let centered_px = (ctx.uv - vec2<f32>(0.5, 0.5)) * ctx.res;
    let grid_pos = centered_px / tile_px + vec2<f32>(0.5, 0.5);
    let tile_id = floor(grid_pos);
    let local_uv = fract(grid_pos);
    let local_u = local_uv - vec2<f32>(0.5, 0.5);
    let local_px = local_u * tile_px;
    let half_tile = tile_px * 0.5;
    let dist_edge = vec2<f32>(half_tile, half_tile) - abs(local_px);
    let min_d = min(dist_edge.x, dist_edge.y);

    // Subtle per-pane glass-thickness parallax; snap static base shift to integer texels
    // so flat pane interiors remain 100% razor-sharp with zero sub-pixel resampling blur!
    let tile_hash = fx_hash22(tile_id + vec2<f32>(19.3, 47.1));
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let shift_anim = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(
            sin(phase * 1.05 + tile_hash.x * FX_TAU),
            cos(phase * 0.88 + tile_hash.y * FX_TAU)
        ) * (4.2 * ctx.px_scale * m),
        has_motion
    );
    let bevel_strength = 0.25 + 0.75 * ctx.param_b;
    let base_shift_tex = floor((tile_hash - vec2<f32>(0.5, 0.5)) * (6.0 * bevel_strength * ctx.px_scale) + vec2<f32>(0.5, 0.5));
    let uv_pane = fx_mirror_uv(ctx.uv + base_shift_tex / tex_size + shift_anim / ctx.res);

    // 45-degree mitered architectural chamfer bevel driven by BEVEL (`param_b`).
    let aa = max(0.85, 0.95 * ctx.px_scale);
    let bevel_w = clamp(mix(3.0, 15.0, ctx.param_b) * ctx.px_scale, 2.0, half_tile * 0.36);
    let bx_mask = 1.0 - fx_sstep(0.0, bevel_w, dist_edge.x);
    let by_mask = 1.0 - fx_sstep(0.0, bevel_w, dist_edge.y);
    let bevel_mask = max(bx_mask, by_mask);

    // Clean 45-deg diagonal miter selection at corners (zero cross-bar artifacts).
    let miter_x = fx_sstep(-aa, aa, dist_edge.y - dist_edge.x);
    let sx = select(-1.0, 1.0, local_u.x >= 0.0);
    let sy = select(-1.0, 1.0, local_u.y >= 0.0);
    let bevel_slope = mix(0.45, 0.84, ctx.param_b);
    let n_raw = vec2<f32>(sx * bx_mask * miter_x, sy * by_mask * (1.0 - miter_x)) * bevel_slope;
    let n_len = length(n_raw);
    let n_2d = select(vec2<f32>(0.0, 0.0), n_raw * (min(n_len, 0.90) / max(n_len, 1e-5)), n_len > 1e-5);
    let nz = sqrt(max(1.0 - dot(n_2d, n_2d), 0.10));
    let n_vec = vec3<f32>(n_2d.x, n_2d.y, nz);

    // Physical Snell refraction across the chamfered bevel + 5-tap bicubic clarity.
    let ior = mix(1.18, 1.60, ctx.param_b);
    let eta = 1.0 / ior;
    let n2_sq = dot(n_2d, n_2d);
    let ct = sqrt(max(0.0, 1.0 - eta * eta * n2_sq));
    let bend = max(0.0, ct - eta * nz);
    let refr_off = n_2d * (22.0 * ctx.px_scale * bend) / ctx.res;
    let uv_g = fx_mirror_uv(uv_pane - refr_off);

    // 5 taps (Catmull-Rom bicubic) + 2 taps (Cauchy R/B dispersion strictly on bevels) = 7 taps max.
    let c_g = vitrine_bicubic5(uv_g, tex_size);
    let disp_off = refr_off * (0.24 + 0.48 * ctx.chroma);
    let r_s = fx_sample(fx_mirror_uv(uv_g + disp_off)).r;
    let b_s = fx_sample(fx_mirror_uv(uv_g - disp_off)).b;
    let ca_w = clamp(bevel_mask * (0.58 + 0.42 * ctx.chroma), 0.0, 1.0);
    let refr_rgb = vec3<f32>(
        mix(c_g.r, r_s, ca_w),
        c_g.g,
        mix(c_g.b, b_s, ca_w)
    );

    // Preserve exact photographic black floor & dynamic range (zero milky adaptive lift!).
    let ref_luma = fx_luma(refr_rgb);
    let mono_col = ctx.tint * ref_luma;
    var col = fx_mix_oklab(mono_col, refr_rgb, ctx.color_mix);

    // Ultra-clean low-iron architectural crystal transmission tint.
    col = col * vec3<f32>(0.988, 0.997, 1.005);

    // Directional gallery lighting & Fresnel on chamfered bevels.
    let sweep_shift = select(0.0, phase * 0.48 * m, has_motion);
    let l_raw = vec3<f32>(-0.54 + select(0.0, sin(phase * 0.72) * 0.32 * m, has_motion), -0.62, 0.57);
    let l_key = l_raw * inverseSqrt(max(dot(l_raw, l_raw), 1e-6));
    let h_raw = l_key + vec3<f32>(0.0, 0.0, 1.0);
    let h_key = h_raw * inverseSqrt(max(dot(h_raw, h_raw), 1e-6));

    let ndh = max(dot(n_vec, h_key), 0.0);
    let bevel_spec = fx_pow_safe(ndh, 36.0) * bevel_mask;
    let bevel_shade = fx_sstep(-0.04, -0.58, dot(n_2d, l_key.xy)) * bevel_mask;

    // Subtle 3D chamfer shadow on unlit bevel facet (gives crisp glass depth on bright scenes too).
    col = col * (1.0 - bevel_shade * (0.16 + 0.14 * ctx.param_b));

    // Hairline dark architectural miter seam (1px optical joint — NEVER thick opaque white cage bars!).
    let seam_w = 1.05 * ctx.px_scale;
    let seam_groove = 1.0 - fx_sstep(seam_w * 0.30, seam_w + aa * 0.65, min_d);
    col = col * (1.0 - seam_groove * 0.52);

    // Fine internal glass-edge reflection hairline along lit bevels, dark-guarded for obsidian night skies.
    let glare_amt = mix(0.0, 1.25, ctx.param_c);
    let dark_guard_sheen = 0.20 + 0.80 * fx_sstep(0.03, 0.46, ref_luma);
    let dark_guard_edge = 0.36 + 0.64 * fx_sstep(0.03, 0.42, ref_luma);
    let q = clamp(1.0 - nz, 0.0, 1.0);
    let f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
    let fresnel = f0 + (1.0 - f0) * (q * q * q * q * q);

    let edge_hairline = (1.0 - fx_sstep(seam_w * 0.45, seam_w + 1.55 * ctx.px_scale, min_d))
        * (1.0 - seam_groove * 0.72);
    let lit_side = 0.38 + 0.62 * fx_sstep(-0.20, 0.55, dot(n_2d, l_key.xy));
    let rim_glint = (bevel_spec * (0.34 + 0.28 * glare_amt) + fresnel * bevel_mask * 0.16 * glare_amt)
        * dark_guard_edge;
    let hairline_glint = edge_hairline * lit_side * (0.18 + 0.20 * glare_amt) * dark_guard_edge;

    // Restrained diagonal gallery Fresnel sheen across each pane (unique slight per-pane angle).
    let pane_tilt = dot(tile_hash - vec2<f32>(0.5, 0.5), vec2<f32>(0.18, -0.14));
    let diag_coord = ctx.uv.x * 0.76 + ctx.uv.y * 0.48 + pane_tilt - sweep_shift;
    let sheen_wave = 0.5 + 0.5 * cos(diag_coord * FX_TAU);
    let sheen_band = fx_pow_safe(sheen_wave, 10.0);
    let sheen_col = vec3<f32>(0.88, 0.96, 1.0)
        * (sheen_band * (0.052 + 0.040 * m) * glare_amt * dark_guard_sheen * (1.0 - seam_groove * 0.85));

    let bevel_tint = mix(vec3<f32>(0.90, 0.97, 1.0), col * 1.18 + vec3<f32>(0.16), 0.25);
    col = col + bevel_tint * (rim_glint + hairline_glint) + sheen_col;

    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
