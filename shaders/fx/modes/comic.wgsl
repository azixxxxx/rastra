// MIT - Rastra v2.4.0 FX Mode 43: `comic` (Graphic-Novel Cel-Shading + Ben-Day Halftone + India-Ink Outlines)
// Single 3x3 stencil (`9` total mode taps always, even when chroma > 0!) computing bilateral smoothing,
// edges, and highlight saliency simultaneously; razor-sharp 1 px analytical 45-deg Ben-Day dots,
// crisp cel bands, rich noir dark shadows, and razor India-ink contours (bit-exact static).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let px = ctx.uv * ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));

    // Single 3x3 stencil (`9` total mode taps; avoids ctx.rgb chroma-3-tap inflation!).
    let st = vec2<f32>(1.35 * max(1.0, ctx.px_scale)) * inv_res;
    let c_mc = fx_sample(ctx.uv);
    let c_tl = fx_sample(ctx.uv + vec2<f32>(-st.x, -st.y));
    let c_tc = fx_sample(ctx.uv + vec2<f32>(0.0, -st.y));
    let c_tr = fx_sample(ctx.uv + vec2<f32>(st.x, -st.y));
    let c_ml = fx_sample(ctx.uv + vec2<f32>(-st.x, 0.0));
    let c_mr = fx_sample(ctx.uv + vec2<f32>(st.x, 0.0));
    let c_bl = fx_sample(ctx.uv + vec2<f32>(-st.x, st.y));
    let c_bc = fx_sample(ctx.uv + vec2<f32>(0.0, st.y));
    let c_br = fx_sample(ctx.uv + vec2<f32>(st.x, st.y));

    // Edge-preserving bilateral pre-smoothing with tighter range sigma to keep fine lines sharp.
    let w_tl = 0.65 / (1.0 + dot(c_tl - c_mc, c_tl - c_mc) * 48.0);
    let w_tc = 1.0 / (1.0 + dot(c_tc - c_mc, c_tc - c_mc) * 48.0);
    let w_tr = 0.65 / (1.0 + dot(c_tr - c_mc, c_tr - c_mc) * 48.0);
    let w_ml = 1.0 / (1.0 + dot(c_ml - c_mc, c_ml - c_mc) * 48.0);
    let w_mr = 1.0 / (1.0 + dot(c_mr - c_mc, c_mr - c_mc) * 48.0);
    let w_bl = 0.65 / (1.0 + dot(c_bl - c_mc, c_bl - c_mc) * 48.0);
    let w_bc = 1.0 / (1.0 + dot(c_bc - c_mc, c_bc - c_mc) * 48.0);
    let w_br = 0.65 / (1.0 + dot(c_br - c_mc, c_br - c_mc) * 48.0);
    let w_sum = 1.8 + w_tl + w_tc + w_tr + w_ml + w_mr + w_bl + w_bc + w_br;
    let smooth_rgb = (
        c_mc * 1.8 + c_tl * w_tl + c_tc * w_tc + c_tr * w_tr +
        c_ml * w_ml + c_mr * w_mr + c_bl * w_bl + c_bc * w_bc + c_br * w_br
    ) / w_sum;

    // Scharr luma gradient + chromatic gradient + saliency from the exact same 3x3 stencil.
    let tl = fx_luma(c_tl);
    let tc = fx_luma(c_tc);
    let tr = fx_luma(c_tr);
    let ml = fx_luma(c_ml);
    let mc = fx_luma(c_mc);
    let mr = fx_luma(c_mr);
    let bl = fx_luma(c_bl);
    let bc = fx_luma(c_bc);
    let br = fx_luma(c_br);

    let mean_luma = (tl + tr + bl + br + (tc + ml + mr + bc) * 2.0 + mc * 4.0) * 0.0625;
    let local_contrast = clamp(mc - mean_luma, -1.0, 1.0);
    let gx = (3.0 * (tr - tl + br - bl) + 10.0 * (mr - ml)) * 0.03125;
    let gy = (3.0 * (bl - tl + br - tr) + 10.0 * (bc - tc)) * 0.03125;
    let grad = vec2<f32>(gx, gy);
    let luma_edge = length(grad);
    let normal = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);

    let gx_col = c_mr - c_ml;
    let gy_col = c_bc - c_tc;
    let chroma_edge = sqrt(max(dot(gx_col, gx_col) + dot(gy_col, gy_col), 0.0)) * 0.56;

    let vivid_c = clamp(max(c_mc.r, max(c_mc.g, c_mc.b)) - min(c_mc.r, min(c_mc.g, c_mc.b)), 0.0, 1.0);
    let hi_sal = clamp(
        fx_sstep(0.56, 0.92, mc) * (0.34 + 0.66 * fx_sstep(0.025, 0.18, max(local_contrast, 0.0))) * (1.0 + 0.35 * vivid_c),
        0.0,
        1.0
    );

    // Smart motion phase: strictly 0.0 when ctx.motion == 0.0.
    let is_anim = ctx.motion > 0.0001;
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Balanced adaptive exposure preserving deep noir comic shadows without slate-gray washout.
    let exp_rgb = mix(smooth_rgb, fx_adaptive_exposure(smooth_rgb, mean_luma), 0.52);
    let lab = fx_srgb_to_oklab(exp_rgb);
    let bands = mix(3.2, 5.4, ctx.param_a);

    var anim_l_shift = 0.0;
    if (is_anim) {
        let diag_wave = sin(phase * 2.2 + (ctx.uv.x * 5.0 - ctx.uv.y * 3.5) * FX_PI);
        anim_l_shift = diag_wave * 0.038 * ctx.motion;
    }

    let l_in = clamp(lab.x + anim_l_shift, 0.0, 1.0);
    let l_scaled = l_in * bands;
    let l_floor = floor(l_scaled);
    let l_frac = l_scaled - l_floor;
    // Razor-crisp flat cel-shading step transitions.
    let l_step = l_floor + fx_sstep(0.47, 0.53, l_frac);
    let q_l = clamp(0.035 + (l_step / bands) * 0.945, 0.03, 0.985);

    // High-impact graphic-novel chroma boost.
    let mid_chroma_env = fx_sstep(0.05, 0.28, q_l) * (1.0 - fx_sstep(0.84, 0.99, q_l) * 0.38);
    let sat_boost = mix(1.28, 1.58, ctx.param_c) * (0.86 + 0.30 * mid_chroma_env);
    let warm_hi = fx_sstep(0.68, 0.96, q_l) * 0.012;
    let cool_lo = (1.0 - fx_sstep(0.10, 0.44, q_l)) * 0.014;
    let cel_lab = vec3<f32>(
        q_l,
        lab.y * sat_boost + warm_hi * 0.4 - cool_lo * 0.2,
        lab.z * sat_boost + warm_hi - cool_lo
    );
    var cel_rgb = fx_oklab_to_srgb(cel_lab);

    let ink_duo = mix(ctx.tint * 0.14, mix(ctx.tint, vec3<f32>(1.0, 0.98, 0.93), 0.72), q_l);
    cel_rgb = mix(ink_duo, cel_rgb, ctx.color_mix);

    // Razor-sharp 1 px analytical 45-degree Ben-Day halftone dots in midtone shadows.
    let dot_pitch = clamp(10.5 * ctx.px_scale * max(ctx.scale, 0.55), 7.0 * ctx.px_scale, 18.0 * ctx.px_scale);
    var dot_shift = vec2<f32>(0.0, 0.0);
    var dot_pulse = 0.0;
    if (is_anim) {
        dot_shift = vec2<f32>(phase * 2.2, phase * 1.2) * dot_pitch * 0.48 * ctx.motion;
        dot_pulse = sin(phase * 3.1 + (ctx.uv.x * 7.0 + ctx.uv.y * 5.0) * FX_PI) * 0.08 * ctx.motion;
    }
    let rot_px = vec2<f32>(px.x + px.y, px.y - px.x) * 0.70710678 + dot_shift;
    let cell_uv = fract(rot_px / dot_pitch) - vec2<f32>(0.5, 0.5);
    let dot_dist = length(cell_uv);

    let shadow_band = fx_sstep(0.10, 0.18, lab.x) * (1.0 - fx_sstep(0.66, 0.78, lab.x));
    let dot_area = clamp((0.80 - lab.x) * 0.85, 0.0, 1.0);
    let dot_rad = clamp(sqrt(dot_area) * 0.43 + dot_pulse, 0.08, 0.44);
    let dot_cov = clamp(0.5 + (dot_rad - dot_dist) * dot_pitch, 0.0, 1.0) * shadow_band;
    let dot_strength = mix(0.56, 0.86, ctx.param_b) * dot_cov;
    let benday_ink = vec3<f32>(0.028, 0.032, 0.060);
    cel_rgb = mix(cel_rgb, cel_rgb * 0.24 + benday_ink * 0.14, dot_strength);

    // Crisp warm highlight Ben-Day dots in upper midtones (1 px analytical AA).
    let hi_band = fx_sstep(0.62, 0.72, lab.x) * (1.0 - fx_sstep(0.84, 0.94, lab.x));
    let hi_cell = fract((rot_px + vec2<f32>(dot_pitch * 0.5, dot_pitch * 0.5)) / dot_pitch) - vec2<f32>(0.5, 0.5);
    let hi_rad = clamp((lab.x - 0.56) * 0.48 + dot_pulse * 0.6, 0.05, 0.30);
    let hi_dot = clamp(0.5 + (hi_rad - length(hi_cell)) * dot_pitch, 0.0, 1.0) * hi_band;
    cel_rgb = mix(cel_rgb, vec3<f32>(1.0, 0.985, 0.94), hi_dot * mix(0.16, 0.32, ctx.param_b));

    // Crisp warm-white specular comic pop.
    let spec_score = mc + hi_sal * 0.34 + max(local_contrast, 0.0) * 0.42;
    let spec_mask = fx_sstep(0.78, 0.86, spec_score) * fx_sstep(0.60, 0.78, mc);
    let warm_white = vec3<f32>(1.0, 0.988, 0.945);
    cel_rgb = mix(cel_rgb, warm_white, spec_mask * mix(0.65, 0.92, ctx.param_c));

    // Razor-crisp 1-2 px India-ink silhouette outlines (zero soft gray halo).
    let edge_mag = max(luma_edge * 2.05, chroma_edge * 1.20);
    let ink_lo = mix(0.115, 0.055, ctx.param_a);
    let ink_hi = ink_lo + 0.028;
    let outline = fx_sstep(ink_lo, ink_hi, edge_mag);
    let india_ink = vec3<f32>(0.018, 0.020, 0.028);

    var out_col = mix(cel_rgb, india_ink, outline * 0.98);

    // Animated graphic speed-lines & ink energy ripples when motion > 0.
    if (is_anim) {
        let along = dot(px, tangent) * (0.045 / ctx.px_scale);
        let across = dot(px, normal) * (0.14 / ctx.px_scale);
        let ink_ripple = 0.5 + 0.5 * sin(along - phase * 5.2 + sin(across + phase * 2.4));
        let edge_halo = fx_sstep(ink_lo * 0.45, ink_hi * 1.15, edge_mag) * (1.0 - outline * 0.55);
        let ripple_pop = fx_sstep(0.60, 0.92, ink_ripple) * edge_halo * (0.35 + 0.65 * hi_sal) * ctx.motion;
        out_col = mix(out_col, warm_white, ripple_pop * 0.58);

        let centered = ctx.uv - vec2<f32>(0.5, 0.5);
        let rad = length(centered);
        let ang = fx_atan2_safe(centered.y, centered.x);
        let ray_id = floor((ang / FX_TAU + 0.5) * 96.0);
        let ray_h = fx_hash21(vec2<f32>(ray_id, 19.3));
        let ray_streak = sin(ang * 96.0 + ray_h * FX_TAU);
        let ray_pulse = 0.5 + 0.5 * sin(rad * 18.0 - phase * 6.5 + ray_h * FX_TAU);
        let periph = fx_sstep(0.28, 0.68, rad);
        let speed_line = fx_sstep(0.84, 0.97, ray_streak) * fx_sstep(0.45, 0.92, ray_pulse) * periph * ctx.motion;
        let line_col = mix(india_ink, warm_white, fx_sstep(0.42, 0.68, q_l));
        out_col = mix(out_col, line_col, speed_line * 0.36);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
