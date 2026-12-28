// MIT - Rastra v2.4.0 FX Mode 96: `smudge` (Crisp Tactile Impasto / Palette-Knife Smudge)
// Replaces blurry multi-tap vertical barcode averaging with coherent directional palette-knife
// slab displacement + 5-tap Catmull-Rom bicubic clarity, 2 cross-stroke bristle edge taps,
// analytical impasto ridge lighting, and pure black-floor preservation (<= 9 taps, 0 pre-taps).
// Sliders: param_a = LENGTH, param_b = SWAY, param_c = ANGLE.

fn smudge_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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

    let c_tc = fx_sample(fx_mirror_uv(vec2<f32>(p12.x, p0.y)));
    let c_ml = fx_sample(fx_mirror_uv(vec2<f32>(p0.x, p12.y)));
    let c_mc = fx_sample(fx_mirror_uv(p12));
    let c_mr = fx_sample(fx_mirror_uv(vec2<f32>(p3.x, p12.y)));
    let c_bc = fx_sample(fx_mirror_uv(vec2<f32>(p12.x, p3.y)));

    let wt_tc = w12.x * w0.y;
    let wt_ml = w0.x * w12.y;
    let wt_mc = w12.x * w12.y;
    let wt_mr = w3.x * w12.y;
    let wt_bc = w12.x * w3.y;
    let w_sum = max(wt_tc + wt_ml + wt_mc + wt_mr + wt_bc, 1e-5);
    let acc = (c_tc * wt_tc + c_ml * wt_ml + c_mc * wt_mc + c_mr * wt_mr + c_bc * wt_bc) / w_sum;

    let nb_avg = (c_tc + c_ml + c_mr + c_bc) * 0.25;
    let mn = min(c_mc, min(min(c_tc, c_bc), min(c_ml, c_mr)));
    let mx = max(c_mc, max(max(c_tc, c_bc), max(c_ml, c_mr)));
    let subpx = 4.0 * f * (vec2<f32>(1.0, 1.0) - f);
    let blur_k = max(subpx.x, subpx.y);
    let dark_floor = vec3<f32>(
        fx_sstep(0.04, 0.16, mn.r),
        fx_sstep(0.04, 0.16, mn.g),
        fx_sstep(0.04, 0.16, mn.b)
    );
    let lo_b = mn - (mx - mn) * (0.24 * blur_k * dark_floor);
    let hi_b = mx + (mx - mn) * (0.24 * blur_k);
    let sharp = acc + (acc - nb_avg) * (clarity * blur_k);
    return clamp(clamp(sharp, lo_b, hi_b), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Analytical palette-knife stroke profile: broad coherent blade slabs + subtle bristle micro-grooves.
fn smudge_stroke_len(perp_c: f32, par_c: f32, drift: f32, base_px: f32) -> f32 {
    let slab = fx_vnoise2(vec2<f32>(perp_c * 0.72, par_c * 0.42 - drift * 0.60) + vec2<f32>(4.7, 9.3));
    let taper = fx_vnoise2(vec2<f32>(perp_c * 1.65, par_c * 0.28 - drift * 0.85) + vec2<f32>(23.4, 5.1));
    let bristle = fx_vnoise2(vec2<f32>(perp_c * 3.40, par_c * 0.22 - drift * 0.55) + vec2<f32>(17.1, 2.9));
    // Sculpted S-curve concentrates drag into expressive knife ribbons with crisp clean shoulders.
    let shaped = fx_sstep(0.16, 0.86, slab * 0.72 + taper * 0.28);
    return base_px * (0.18 + 0.96 * shaped) * (0.92 + 0.16 * bristle);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / res;
    let px = ctx.uv * res;

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // ANGLE (`param_c`): 0.5 = classic vertical impasto pull, 0.0 / 1.0 = +/-90 deg.
    let flow_wobble = select(0.0, sin(phase * 1.15) * 0.24 * m_amt, has_motion);
    let angle = (ctx.param_c - 0.5) * FX_PI + flow_wobble;
    let dir = vec2<f32>(sin(angle), cos(angle));
    let perp = vec2<f32>(dir.y, -dir.x);

    let scale_f = clamp(ctx.scale, 0.45, 2.2);
    let cell_px = max(20.0 * ctx.px_scale * scale_f, 8.0);
    let cell_par_px = max(84.0 * ctx.px_scale * scale_f, 32.0);
    let perp_c = dot(px, perp) / cell_px;
    let par_c = dot(px, dir) / cell_par_px;
    let flow_drift = select(0.0, phase * 1.10 * m_amt, has_motion);

    let bristle_n = fx_vnoise2(vec2<f32>(perp_c * 3.40, par_c * 0.22 - flow_drift * 0.55) + vec2<f32>(17.1, 2.9));
    let sway_n = fx_vnoise2(vec2<f32>(perp_c * 0.62 + flow_drift * 0.40, par_c * 0.80 - flow_drift * 0.30) + vec2<f32>(11.4, 6.2)) - 0.5;

    let breathe = 1.0 + select(0.0, 0.42 * sin(phase * 1.65 + perp_c * 0.85) * m_amt, has_motion);
    let base_px = (18.0 + 56.0 * ctx.param_a) * ctx.px_scale * scale_f * breathe;
    let drag_px = min(smudge_stroke_len(perp_c, par_c, flow_drift, base_px), 132.0 * ctx.px_scale);
    let sway_px = (3.0 + 13.0 * ctx.param_b) * ctx.px_scale
        * (sway_n + select(0.0, 0.48 * sin(phase * 2.0 + par_c * 3.6 + perp_c * 0.8) * m_amt, has_motion));

    // Coherent palette-knife warp coordinate + 5-tap Catmull-Rom bicubic fetch.
    let uv_src = fx_mirror_uv(ctx.uv + (-dir * drag_px + perp * sway_px) * inv_res);
    var col = smudge_bicubic5(uv_src, tex_size, 0.30);

    // 2 cross-stroke bristle edge taps: crisp pigment edge retention without double-unsharp haloing.
    let b_step = perp * (1.35 * ctx.px_scale * inv_res);
    let c_p = fx_sample(fx_mirror_uv(uv_src + b_step));
    let c_m = fx_sample(fx_mirror_uv(uv_src - b_step));
    let edge_hp = col - (c_p + c_m) * 0.5;
    let edge_diff = fx_luma(abs(c_p - c_m));
    let edge_gate = fx_sstep(0.02, 0.16, edge_diff);
    let b_gain = (0.12 + 0.08 * bristle_n) * edge_gate;
    let lo_c = min(col, min(c_p, c_m));
    let hi_c = max(col, max(c_p, c_m));
    col = clamp(col + edge_hp * b_gain, lo_c, hi_c);

    // Analytical impasto paint-ridge relief lighting (0 texture taps; strictly gated by pigment edge activity
    // with ZERO flat-sky floor so smooth skies/water remain silky-clean without vertical blinds).
    let eps = 0.28;
    let l_plus = smudge_stroke_len(perp_c + eps, par_c, flow_drift, base_px);
    let l_minus = smudge_stroke_len(perp_c - eps, par_c, flow_drift, base_px);
    let ridge = clamp((l_plus - l_minus) / max(2.0 * eps * cell_px, 1.0), -0.45, 0.45);
    let bristle_groove = (bristle_n - 0.5) * 0.07;
    let lum_c = fx_luma(col);
    let dark_gate = fx_sstep(0.04, 0.42, lum_c);
    let paint_activity = fx_sstep(0.015, 0.14, edge_diff + abs(lum_c - fx_luma(c_p)) * 0.65);
    col = clamp(col * (1.0 + (ridge * 0.24 + bristle_groove) * dark_gate * paint_activity), vec3<f32>(0.0), vec3<f32>(1.0));

    let ridge_spec = fx_pow_safe(clamp(ridge * 2.1, 0.0, 1.0), 2.2) * dark_gate * paint_activity;
    let sheen_tint = mix(col * 0.72 + ctx.tint * 0.28, vec3<f32>(0.97, 0.985, 1.0), 0.38);
    col = clamp(col + sheen_tint * (ridge_spec * (0.09 + 0.06 * ctx.param_b)), vec3<f32>(0.0), vec3<f32>(1.0));

    // Optional cross-stroke chromatic pigment split (2 taps only when ctx.chroma > 0; max 9 taps total).
    let disp_px = 1.8 * ctx.chroma * ctx.px_scale * (0.40 + 0.60 * bristle_n);
    if (disp_px > 0.08) {
        let disp_uv = (perp * disp_px) * inv_res;
        let r_s = fx_sample(fx_mirror_uv(uv_src + disp_uv)).r;
        let b_s = fx_sample(fx_mirror_uv(uv_src - disp_uv)).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = vec3<f32>(mix(col.r, r_s, ca_w), col.g, mix(col.b, b_s, ca_w));
    }

    // Lush oil-pigment chroma retention without adaptive exposure washout.
    let lum_f = fx_luma(col);
    let sat = max(col.r, max(col.g, col.b)) - min(col.r, min(col.g, col.b));
    let sat_gain = 1.0 + 0.12 * fx_sstep(0.04, 0.22, sat);
    col = clamp(vec3<f32>(lum_f) + (col - vec3<f32>(lum_f)) * sat_gain, vec3<f32>(0.0), vec3<f32>(1.0));

    let mono = ctx.tint * fx_luma(col);
    col = mix(mono, col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(fx_soft_shoulder(col), vec3<f32>(0.0), vec3<f32>(1.0));
}
