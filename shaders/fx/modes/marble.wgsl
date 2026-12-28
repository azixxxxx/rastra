// MIT - Rastra v2.4.0 FX Mode 78: `marble` (Carrara & Nero Marquina Veined Marble)
// Jimenez 5-tap Catmull-Rom bicubic sampler on restrained curl flow (5 taps chroma=0 / 7 taps chroma>0 <= 10),
// authentic multi-scale mineral veining, zero melted soup blur, and sliders: VEINS (param_a), WARP (param_b), GLOSS (param_c).
// Tap budget: FX_MODE_NEEDS_CTX_RGB = false -> 5 taps (chroma=0) / 7 taps (chroma>0).

fn marble_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn marble_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn marble_pow8(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    return x4 * x4;
}

// 5-tap Catmull-Rom bicubic filter (exact DC gain = 1.0, sharp sub-pixel reconstruction, 5 fx_sample calls).
fn marble_bicubic5(uv: vec2<f32>, res: vec2<f32>) -> vec3<f32> {
    let inv = vec2<f32>(1.0, 1.0) / res;
    let sample_pos = uv * res;
    let tc = floor(sample_pos - vec2<f32>(0.5, 0.5)) + vec2<f32>(0.5, 0.5);
    let f = sample_pos - tc;
    let f2 = f * f;
    let f3 = f2 * f;

    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + vec2<f32>(1.0, 1.0);
    let w3 = 0.5 * (f3 - f2);
    let w2 = vec2<f32>(1.0, 1.0) - w0 - w1 - w3;
    let w12 = w1 + w2;

    let tc0 = (tc - vec2<f32>(1.0, 1.0)) * inv;
    let tc3 = (tc + vec2<f32>(2.0, 2.0)) * inv;
    let tc12 = (tc + w2 / max(w12, vec2<f32>(1e-5, 1e-5))) * inv;

    let wt_c = w12.x * w12.y;
    let wt_l = w0.x * w12.y;
    let wt_r = w3.x * w12.y;
    let wt_u = w12.x * w0.y;
    let wt_d = w12.x * w3.y;
    let wt_sum = max(wt_c + wt_l + wt_r + wt_u + wt_d, 1e-5);

    let c_cc = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc12.y)));
    let c_l = fx_sample(fx_mirror_uv(vec2<f32>(tc0.x, tc12.y)));
    let c_r = fx_sample(fx_mirror_uv(vec2<f32>(tc3.x, tc12.y)));
    let c_u = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc0.y)));
    let c_d = fx_sample(fx_mirror_uv(vec2<f32>(tc12.x, tc3.y)));
    let bic = (c_cc * wt_c + c_l * wt_l + c_r * wt_r + c_u * wt_u + c_d * wt_d) / wt_sum;
    let ring_avg = (c_l + c_r + c_u + c_d) * 0.25;
    // Subtle Jacobian-safe micro-clarity restoring crisp sub-pixel edges (0 extra taps).
    return clamp(bic + (c_cc - ring_avg) * 0.22, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let aspect = res.x / max(res.y, 1.0);
    let freq = clamp((1.35 + 1.15 * ctx.param_a) / max(ctx.scale, 0.45), 0.55, 4.0);
    let p0 = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * freq;

    // Bit-exact static when ctx.motion == 0.0; slow geological mineral drift when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let flow_t = select(0.0, fx_motion_phase(ctx.motion, ctx.speed) * (0.38 + 0.28 * ctx.motion), has_motion);
    let drift1 = vec2<f32>(flow_t * 0.32, -flow_t * 0.22);
    let drift2 = vec2<f32>(-flow_t * 0.26, flow_t * 0.34);

    // Restrained 2-step divergence-free curl flow (WARP param_b) preserving text & subject geometry!
    let q = fx_curl2(p0 * 1.25 + drift1);
    let r = fx_curl2(p0 * 2.10 + q * (1.10 + 0.60 * ctx.param_b) - drift2);
    let warp_amp = 0.0022 + 0.014 * ctx.param_b;
    let disp = (q * 0.38 + r * 0.68) * warp_amp;
    let uv_w = fx_mirror_uv(ctx.uv + vec2<f32>(disp.x / max(aspect, 0.5), disp.y));

    // 5-tap Catmull-Rom bicubic sample (+2 taps only when chroma > 0 -> 5/7 taps <= 10).
    var stone_rgb = marble_bicubic5(uv_w, res);
    if (ctx.chroma > 0.0001) {
        let ch_off = (uv_w - vec2<f32>(0.5, 0.5)) * (0.018 * ctx.chroma);
        let cr = fx_sample(fx_mirror_uv(uv_w + ch_off)).r;
        let cb = fx_sample(fx_mirror_uv(uv_w - ch_off)).b;
        stone_rgb = vec3<f32>(cr, stone_rgb.g, cb);
    }

    let lum0 = fx_luma(stone_rgb);
    let dg = fx_sstep(0.014, 0.085, lum0);

    // Authentic Carrara / Nero Marquina multi-scale mineral veining (VEINS param_a, 0 texture taps).
    let vein_coord = p0 * (1.85 + 1.35 * ctx.param_a) + q * 0.72 + r * 0.34;
    let fbm_primary = fx_fbm(vein_coord + vec2<f32>(2.4, 7.1));
    let fbm_fine = fx_fbm(vein_coord * 2.45 - q * 0.45 + vec2<f32>(11.3, 4.9));

    let ridge1 = clamp(1.0 - abs(fbm_primary * 2.0 - 1.0), 0.0, 1.0);
    let ridge2 = clamp(1.0 - abs(fbm_fine * 2.0 - 1.0), 0.0, 1.0);
    let vein_primary = marble_pow8(ridge1);
    let vein_fine = marble_pow8(ridge2) * ridge2 * ridge2;
    let vein_soft = fx_sstep(0.55, 0.92, ridge1) * 0.22;

    let vein_str = 0.04 + 0.96 * ctx.param_a;
    let vein_mask = clamp((vein_primary * 0.85 + vein_fine * 0.65) * vein_str, 0.0, 1.0);

    // Polarity-aware mineral color: dark charcoal/slate veins on bright Carrara, subtle warm gold-quartz veins on dark Nero!
    let is_bright = fx_sstep(0.14, 0.52, lum0);
    let carrara_vein = stone_rgb * vec3<f32>(0.34, 0.36, 0.40) + vec3<f32>(0.02, 0.022, 0.028);
    let nero_vein = mix(stone_rgb * 0.65, vec3<f32>(0.54, 0.46, 0.34), 0.45 * (0.35 + 0.65 * vein_primary));
    let vein_target = mix(nero_vein, carrara_vein, is_bright);

    // Gentle mineral cloud banding + razor-crisp veins (never washes out dark midnight skies).
    let cloud_mod = 1.0 + (fbm_primary - 0.5) * 0.14 * vein_str * (0.25 + 0.75 * dg) - vein_soft * 0.12 * is_bright;
    var col = stone_rgb * cloud_mod;
    let dark_vein_gate = mix(0.28 + 0.72 * dg, 1.0, is_bright);
    col = mix(col, vein_target, vein_mask * 0.72 * dark_vein_gate);

    // Subtle stone chroma polish without any adaptive-exposure fog.
    let lab = fx_srgb_to_oklab(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
    let mid_m = fx_sstep(0.05, 0.24, lab.x) * (1.0 - fx_sstep(0.78, 0.98, lab.x));
    col = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * (1.0 + 0.10 * mid_m), lab.z * (1.0 + 0.10 * mid_m)));

    if (ctx.color_mix < 0.999) {
        let mono = vec3<f32>(fx_luma(col)) * mix(vec3<f32>(0.97, 0.96, 0.94), ctx.tint, 0.38);
        col = mix(mono, col, ctx.color_mix);
    }

    // Polished stone lacquer sheen driven by vein curvature & GLOSS (param_c).
    let surf_n = marble_norm3(
        vec3<f32>(-r.y * 0.32 - q.y * 0.14, r.x * 0.32 + q.x * 0.14, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let light_dir = marble_norm3(
        vec3<f32>(
            -0.42 + select(0.0, sin(flow_t * 1.25) * 0.24, has_motion),
            -0.50 + select(0.0, cos(flow_t * 0.95) * 0.20, has_motion),
            0.76
        ),
        vec3<f32>(-0.4, -0.5, 0.7)
    );
    let half_v = marble_norm3(light_dir + vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let ndoth = clamp(dot(surf_n, half_v), 0.0, 1.0);
    let ndotl = clamp(dot(surf_n, light_dir), 0.0, 1.0);

    let sp16 = marble_pow16(ndoth);
    let sp32 = sp16 * sp16;
    let gloss = 0.22 + 0.88 * ctx.param_c;
    let hi_tame = 1.0 - 0.48 * fx_sstep(0.74, 0.96, lum0);
    let spec_gate = (0.08 + 0.92 * max(dg, vein_mask * 0.55)) * hi_tame;
    let sheen_tint = mix(vec3<f32>(0.96, 0.98, 1.0), vec3<f32>(1.0, 0.94, 0.82), 0.30 * vein_mask);
    let spec = sheen_tint * (sp32 * 0.44 + sp16 * 0.08) * gloss * spec_gate;

    return fx_soft_shoulder(clamp(col * (0.93 + 0.12 * ndotl) + spec, vec3<f32>(0.0), vec3<f32>(1.35)));
}
