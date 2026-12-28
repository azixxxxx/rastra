// MIT - Rastra v2.4.0 FX Mode 93: `polar` (Razor-Sharp Little-Planet Stereographic Polar Warp)
// 5-tap Catmull-Rom bicubic stereographic projection with anti-ringing clarity, continuous
// mirrored azimuth seam, singularity-free 3-tap pole AA, and chroma dispersion (<= 10 taps, 0 pre-taps).
// Sliders: param_a = ZOOM, param_b = CURVE, param_c = ROTATE.

fn polar_mirror_u(a: f32) -> f32 {
    let w = fract(a);
    let m = 1.0 - abs(w * 2.0 - 1.0);
    return clamp(m, 0.001, 0.999);
}

fn polar_bicubic5(uv: vec2<f32>, tex_size: vec2<f32>, clarity: f32) -> vec3<f32> {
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

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0, 1.0));
    let c = ctx.uv - vec2<f32>(0.5, 0.5);
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let p = vec2<f32>(c.x * aspect, c.y);
    let r = length(p);

    // Bit-exact static when ctx.motion == 0.0; smooth azimuth rotation + horizon breathing when active.
    let has_motion = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let az_spin = select(0.0, phase * 0.09 * ctx.motion, has_motion);
    let zoom_breathe = select(0.0, sin(phase * 0.90) * 0.055 * ctx.motion, has_motion);

    let base_zoom = clamp(0.56 * clamp(ctx.scale, 0.4, 2.5) * (0.72 + 0.56 * ctx.param_a) + zoom_breathe, 0.22, 1.15);
    let curve = 0.82 + 0.36 * ctx.param_b;
    let az_base = (ctx.param_c - 0.5) + 0.25;

    let lat_n = (2.0 / FX_PI) * atan(r / max(base_zoom, 1e-4));
    let lat_shaped = fx_pow_safe(clamp(lat_n, 0.0, 1.0), curve);
    let v_coord = clamp(1.0 - lat_shaped * 1.02, 0.001, 0.999);

    let theta = fx_atan2_safe(p.y, p.x);
    let a = fract((theta + FX_PI) / FX_TAU + az_base + az_spin);
    let u_coord = polar_mirror_u(a);
    let polar_uv = vec2<f32>(u_coord, v_coord);

    // 5-tap Catmull-Rom bicubic lookup with extra inner-ring clarity where polar projection magnifies.
    let inner_clarity = 0.34 + 0.10 * (1.0 - fx_sstep(0.0, 0.45, r));
    let c_g = polar_bicubic5(polar_uv, tex_size, inner_clarity);
    var col = c_g;

    // Optional radial chroma dispersion outside the pole cap (2 taps when ctx.chroma > 0).
    let disp_px = 2.0 * ctx.chroma * ctx.px_scale * fx_sstep(0.05, 0.45, r);
    if (disp_px > 0.08) {
        let disp_v = disp_px / max(ctx.res.y, 1.0);
        let r_s = fx_sample(fx_mirror_uv(vec2<f32>(u_coord, v_coord + disp_v))).r;
        let b_s = fx_sample(fx_mirror_uv(vec2<f32>(u_coord, v_coord - disp_v))).b;
        let ca_w = clamp((disp_px - 0.08) / 0.35, 0.0, 1.0);
        col = mix(c_g, vec3<f32>(r_s, c_g.g, b_s), ca_w);
    }

    // Tight 3-tap azimuth-independent pole cap (eliminates central pole aliasing; <= 10 static / 8 dynamic taps).
    let pole_w = 1.0 - fx_sstep(0.0, 0.038, r);
    if (pole_w > 0.0001) {
        let v_pole = clamp(mix(v_coord, 0.978, pole_w * 0.55), 0.001, 0.999);
        let p0 = fx_sample(fx_mirror_uv(vec2<f32>(0.1667, v_pole)));
        let p1 = fx_sample(fx_mirror_uv(vec2<f32>(0.5000, v_pole)));
        let p2 = fx_sample(fx_mirror_uv(vec2<f32>(0.8333, v_pole)));
        let pole_avg = (p0 + p1 + p2) * 0.33333334;
        col = mix(col, pole_avg, pole_w * pole_w);
    }

    let lum = fx_luma(col);
    let hi_boost = fx_sstep(0.68, 0.96, lum) * 0.10;
    col = fx_soft_shoulder(col * (1.0 + hi_boost));

    let vig_gate = fx_sstep(0.03, 0.25, lum);
    let outer_vig = 1.0 - 0.06 * fx_sstep(0.72, 1.25, r) * vig_gate;
    col = col * outer_vig;

    let mono = ctx.tint * fx_luma(col);
    col = mix(mono, col, clamp(ctx.color_mix, 0.0, 1.0));
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
