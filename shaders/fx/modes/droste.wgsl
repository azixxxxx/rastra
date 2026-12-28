// MIT - Rastra v2.4.0 FX Mode 54: `droste` (Razor-Sharp Conformal Escher Spiral)
// 5-tap Catmull-Rom bicubic resampling ("Anti-Mylo"), Jacobian-analytic 1px seam AA,
// pure dark-sky preservation (zero milky lift), and full UI slider mapping (TWIST/SCALE/ZOOM).
// Tap budget: 0 prelude (`ctx.rgb`/`ctx.luma` unused) + 5 bicubic + 1 seam + 1 center (r<0.02) + 2 lip (chroma>0.01) <= 9 taps.

fn droste_sample_bicubic(uv: vec2<f32>, res: vec2<f32>) -> vec3<f32> {
    let tc = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res;
    let tex1 = floor(tc - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = tc - tex1;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = vec2<f32>(1.0) + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);

    let w12 = w1 + w2;
    let off12 = w2 / max(w12, vec2<f32>(1e-5));
    let inv = vec2<f32>(1.0) / res;

    let tc0 = (tex1 - vec2<f32>(1.0)) * inv;
    let tc3 = (tex1 + vec2<f32>(2.0)) * inv;
    let tc12 = (tex1 + off12) * inv;

    let cc = fx_sample(tc12);
    let ct = fx_sample(vec2<f32>(tc12.x, tc0.y));
    let cb = fx_sample(vec2<f32>(tc12.x, tc3.y));
    let cl = fx_sample(vec2<f32>(tc0.x, tc12.y));
    let cr = fx_sample(vec2<f32>(tc3.x, tc12.y));

    let wc = w12.x * w12.y;
    let wt = w12.x * w0.y;
    let wb = w12.x * w3.y;
    let wl = w0.x * w12.y;
    let wr = w3.x * w12.y;
    let wsum = max(wc + wt + wb + wl + wr, 1e-4);

    let bic = (cc * wc + ct * wt + cb * wb + cl * wl + cr * wr) / wsum;
    // Zero-tap unsharp clarity vs bilinear center + ringing clamp for razor-sharp nested text & cables.
    let sharp = bic + (bic - cc) * 0.58;
    let lo = max(cc - vec3<f32>(0.36), vec3<f32>(0.0));
    let hi = min(cc + vec3<f32>(0.36), vec3<f32>(1.0));
    return clamp(sharp, lo, hi);
}

fn droste_annulus_uv(
    u_rel: f32,
    v_ang: f32,
    r1: f32,
    log_ratio: f32,
    inv_aspect: f32,
) -> vec2<f32> {
    let r_map = r1 * exp(clamp(u_rel, 0.0, 1.0) * log_ratio);
    let z_map = vec2<f32>(cos(v_ang), sin(v_ang)) * r_map;
    let raw_uv = vec2<f32>(z_map.x * inv_aspect + 0.5, z_map.y + 0.5);
    return fx_mirror_uv(raw_uv);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let inv_aspect = 1.0 / max(aspect, 0.001);

    // UI sliders: param_a = TWIST, param_b = SCALE, param_c = ZOOM.
    let r1 = mix(0.22, 0.38, ctx.param_b);
    let r2 = mix(0.86, 0.94, 1.0 - ctx.param_b * 0.20);
    let log_r1 = log(max(r1, 1e-5));
    let log_ratio = log(max(r2 / max(r1, 1e-4), 1.35));

    // Period-preserving integer spiral branches + smooth continuous rotation from TWIST.
    let branches = select(1.0, 2.0, ctx.param_a > 0.78);
    let twist_sign = select(1.0, -1.0, ctx.param_a < 0.22);
    let beta = twist_sign * branches * log_ratio / FX_TAU;
    let rot_offset = (ctx.param_a - 0.5) * 1.45;

    // Static zoom & optical scale controlled cleanly by ZOOM + ctx.scale.
    let p_scale = clamp(ctx.scale * mix(0.95, 1.65, ctx.param_c), 0.55, 2.60);
    let p = (ctx.uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(aspect, 1.0) / p_scale;
    let r = length(p);
    let log_r = log(max(r, 1e-5));
    // Guard p == (0,0) BEFORE calling fx_atan2_safe (WGSL select evaluates both operands).
    let p_ang_x = select(p.x, 1.0, dot(p, p) < 1e-10);
    let theta = fx_atan2_safe(p.y, p_ang_x);

    // Bit-exact static when ctx.motion == 0.0; smooth continuous inward spiral zoom when > 0.
    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);
    let zoom_static = (ctx.param_c - 0.5) * 0.85 * log_ratio;
    let zoom_anim = select(0.0, phase * (0.50 + 0.55 * m) * log_ratio, has_m);
    let zoom_shift = zoom_static + zoom_anim;

    let wx = log_r - zoom_shift;
    let wy = theta + rot_offset;

    let u_prime = wx + beta * wy;
    let v_prime = wy - beta * wx;

    let layer_f = (u_prime - log_r1) / log_ratio;
    let u_rel = fract(layer_f);

    // 5-tap Catmull-Rom bicubic primary fetch (razor-sharp text, cables, and nested rings).
    let main_uv = droste_annulus_uv(u_rel, v_prime, r1, log_ratio, inv_aspect);
    var col = droste_sample_bicubic(main_uv, res);

    // Analytic Jacobian 1.0px seam AA (replaces wide blurry circular seam band).
    let du_dpx = sqrt(1.0 + beta * beta) / max(r * res.y * p_scale * log_ratio, 1e-4);
    let aa_u = clamp(1.05 * du_dpx, 0.0018, 0.032);
    let radial_dir = fx_norm_safe(p, vec2<f32>(1.0, 0.0));

    if (u_rel < aa_u) {
        let prev_uv = droste_annulus_uv(1.0 - (aa_u - u_rel) * 0.5, v_prime, r1, log_ratio, inv_aspect);
        let prev_col = fx_sample(prev_uv);
        let blend = fx_sstep(0.0, aa_u, u_rel);
        col = mix(prev_col, col, 0.5 + 0.5 * blend);
    } else if (u_rel > 1.0 - aa_u) {
        let next_uv = droste_annulus_uv((u_rel - (1.0 - aa_u)) * 0.5, v_prime, r1, log_ratio, inv_aspect);
        let next_col = fx_sample(next_uv);
        let blend = fx_sstep(1.0 - aa_u, 1.0, u_rel);
        col = mix(col, next_col, 0.5 * blend);
    } else if (ctx.chroma > 0.01 && u_rel < 0.055) {
        let lip_w = (1.0 - fx_sstep(0.012, 0.055, u_rel)) * ctx.chroma;
        let disp_vec = vec2<f32>(radial_dir.x * inv_aspect, radial_dir.y) * (0.0028 + 0.006 * ctx.chroma);
        let cr = fx_sample(fx_mirror_uv(main_uv + disp_vec)).r;
        let cb = fx_sample(fx_mirror_uv(main_uv - disp_vec)).b;
        col = mix(col, vec3<f32>(cr, col.g, cb), lip_w * 0.55);
    }

    // Dual-guarded tone: preserve pure obsidian blacks (l < 0.04) and full bright highlights (l > 0.72).
    let lum = fx_luma(col);
    let dark_guard = fx_sstep(0.04, 0.16, lum);
    let hi_bg = fx_sstep(0.62, 0.88, lum);

    // Crisp micro optical aperture hairline (1.2px physical width) & delicate outer turn depth (suppressed at r -> 0).
    let dist_seam_px = min(u_rel, 1.0 - u_rel) / max(du_dpx, 1e-5);
    let rim_line = (1.0 - fx_sstep(0.35 * ctx.px_scale, 1.45 * ctx.px_scale, dist_seam_px)) * dark_guard * fx_sstep(0.012, 0.032, r);
    let outer_shadow = fx_sstep(0.90, 1.0, u_rel) * dark_guard;
    col = col * (1.0 - outer_shadow * 0.14);

    let bright_rim = mix(col + vec3<f32>(0.18), vec3<f32>(0.94, 0.97, 1.0), 0.35);
    let dark_rim = col * 0.76;
    let rim_col = mix(bright_rim, dark_rim, hi_bg * 0.85);
    col = mix(col, rim_col, rim_line * mix(0.28, 0.22, hi_bg));

    // Tightened center singularity blend (zero lifted gray hole on dark scenes).
    let center_blend = 1.0 - fx_sstep(0.003, 0.016, r);
    if (center_blend > 0.001) {
        let center_src = fx_sample(vec2<f32>(0.5, 0.5));
        col = mix(col, center_src, center_blend * 0.65);
    }

    let mono = ctx.tint * clamp(fx_luma(col) * 1.06, 0.0, 1.0);
    col = fx_mix_oklab(mono, col, ctx.color_mix);
    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
