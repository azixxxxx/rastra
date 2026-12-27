// MIT - Rastra v2.3.0 FX Mode 55: `flow_field` (FLOW FIELD)
// Painterly generative Line Integral Convolution (LIC) & glowing flow-field streamlines
// with hybrid image-contour tangent + smooth curl-noise advection and smart image-aware motion.

fn ff_stream_potential(p: vec2<f32>) -> f32 {
    // Smooth sweeping streamfunction blending low-frequency value noise with organic fBM
    let base = fx_vnoise2(p);
    let detail = fx_fbm(p * 1.15 + vec2<f32>(4.2, -3.1));
    return base * 0.65 + detail * 0.35;
}

fn ff_curl_smooth(p: vec2<f32>) -> vec2<f32> {
    let e = 0.085;
    let f0 = ff_stream_potential(p);
    let fx_d = ff_stream_potential(p + vec2<f32>(e, 0.0)) - f0;
    let fy_d = ff_stream_potential(p + vec2<f32>(0.0, e)) - f0;
    return fx_norm_safe(vec2<f32>(fy_d, -fx_d), vec2<f32>(1.0, 0.0));
}

fn ff_local_field(
    uv: vec2<f32>,
    inv_res: vec2<f32>,
    aspect: f32,
    field_freq: f32,
    curl_drift: vec2<f32>,
    curl_blend: f32,
    fallback_dir: vec2<f32>
) -> vec2<f32> {
    let p_curl = vec2<f32>(uv.x * aspect, uv.y) * field_freq + curl_drift;
    let curl_dir = ff_curl_smooth(p_curl);

    let st = inv_res * 1.75;
    let l_c = fx_luma(fx_sample(uv));
    let l_x = fx_luma(fx_sample(uv + vec2<f32>(st.x, 0.0)));
    let l_y = fx_luma(fx_sample(uv + vec2<f32>(0.0, st.y)));
    let grad = vec2<f32>(l_x - l_c, l_y - l_c);
    let g_len = length(grad);
    let n_dir = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let raw_tan = vec2<f32>(-n_dir.y, n_dir.x);
    let aligned_tan = select(raw_tan, -raw_tan, dot(raw_tan, curl_dir) < 0.0);

    let edge_w = fx_sstep(0.006, 0.055, g_len) * (1.0 - curl_blend * 0.50);
    let blended = mix(curl_dir, aligned_tan, clamp(edge_w, 0.0, 0.94));
    return fx_norm_safe(blended, fallback_dir);
}

fn ff_seed_noise(p: vec2<f32>) -> vec2<f32> {
    // Dual-scale sin-free noise: x = broad silk ribbon, y = crisp luminous micro-thread
    let n_broad = fx_vnoise2(p);
    let n_fine = fx_vnoise2(p * 2.25 + vec2<f32>(19.7, 37.3));
    let n_spark = fx_vnoise2(p * 4.1 + vec2<f32>(73.1, 11.9));
    let ribbon = n_broad * 0.68 + n_fine * 0.32;
    let thread = n_fine * 0.52 + n_spark * 0.48;
    return vec2<f32>(ribbon, thread);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let inv_res = vec2<f32>(1.0 / max(ctx.res.x, 1.0), 1.0 / max(ctx.res.y, 1.0));

    let motion_on = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), motion_on);
    let m_amt = select(0.0, ctx.motion, motion_on);

    // 9-tap image structure analysis for contour tangent, coherence, and saliency
    let nb = fx_neighborhood(ctx.uv, ctx.res);

    let scale_clamped = clamp(ctx.scale, 0.45, 2.2);
    let field_freq = (1.65 + 1.35 * ctx.param_a) / scale_clamped;
    let grain_freq = clamp(ctx.density * 1.45, 88.0, 195.0) / clamp(ctx.scale, 0.55, 1.9);
    let curl_blend = clamp(0.24 + 0.52 * ctx.param_a, 0.14, 0.84);
    let glow_gain = 0.78 + 0.68 * ctx.param_b;
    let reach_px = (2.35 + 1.55 * ctx.param_c) * ctx.px_scale;

    let curl_drift = vec2<f32>(phase * 0.14 * m_amt, -phase * 0.09 * m_amt);
    let p0_asp = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    let curl0 = ff_curl_smooth(p0_asp * field_freq + curl_drift);
    let tan0 = select(nb.tangent, -nb.tangent, dot(nb.tangent, curl0) < 0.0);
    let tan_w0 = clamp(nb.coherence * (0.96 - curl_blend * 0.45), 0.0, 0.94);
    let dir0 = fx_norm_safe(mix(curl0, tan0, tan_w0), curl0);

    // Coherent per-streamline seed advection (preserves razor-sharp LIC during animation)
    let seed_shift = dir0 * (phase * 1.65 * m_amt);
    let seed0 = ff_seed_noise(p0_asp * grain_freq - seed_shift);

    // Center accumulation (step 0)
    var w_sum = 1.0;
    var col_acc = ctx.rgb;
    var lic_ribbon_acc = seed0.x;
    var lic_thread_acc = seed0.y;
    var pulse_acc = 0.0;

    // 8-step bidirectional advection (16 steps + center = 17-tap LIC)
    let step_uv = vec2<f32>(reach_px * inv_res.x, reach_px * inv_res.y);

    var pf = ctx.uv;
    var df = dir0;
    var pb = ctx.uv;
    var db = -dir0;

    for (var i = 1; i <= 8; i = i + 1) {
        let fi = f32(i);
        let t_norm = fi / 9.0;
        let w = 0.5 + 0.5 * cos(t_norm * FX_PI);

        // Forward streamline step
        pf = clamp(pf + df * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));
        let vf = ff_local_field(pf, inv_res, aspect, field_freq, curl_drift, curl_blend, df);
        df = select(vf, -vf, dot(vf, df) < 0.0);
        let cf = fx_sample(pf);
        let pf_asp = vec2<f32>(pf.x * aspect, pf.y);
        let sf = ff_seed_noise(pf_asp * grain_freq - seed_shift);

        // Backward streamline step
        pb = clamp(pb + db * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));
        let vb = ff_local_field(pb, inv_res, aspect, field_freq, curl_drift, curl_blend, db);
        db = select(vb, -vb, dot(vb, db) < 0.0);
        let cb = fx_sample(pb);
        let pb_asp = vec2<f32>(pb.x * aspect, pb.y);
        let sb = ff_seed_noise(pb_asp * grain_freq - seed_shift);

        col_acc = col_acc + (cf + cb) * w;
        lic_ribbon_acc = lic_ribbon_acc + (sf.x + sb.x) * w;
        lic_thread_acc = lic_thread_acc + (sf.y + sb.y) * w;

        // Traveling luminous pulse packets gliding along streamlines when motion > 0
        if (motion_on) {
            let wave_f = 0.5 + 0.5 * sin(fi * 0.68 - phase * 3.2 + sf.x * FX_TAU);
            let wave_b = 0.5 + 0.5 * sin(-fi * 0.68 - phase * 3.2 + sb.x * FX_TAU);
            let pw = (fx_pow_safe(wave_f, 3.2) * sf.y + fx_pow_safe(wave_b, 3.2) * sb.y) * w;
            pulse_acc = pulse_acc + pw;
        }

        w_sum = w_sum + 2.0 * w;
    }

    let inv_w = 1.0 / max(w_sum, 1e-5);
    let brushed_rgb = col_acc * inv_w;
    let lic_ribbon = lic_ribbon_acc * inv_w;
    let lic_thread = lic_thread_acc * inv_w;
    let pulse_energy = select(0.0, clamp(pulse_acc * inv_w * 2.6 * m_amt, 0.0, 1.0), motion_on);

    // Sculpt sleek silky ribbons and crisp luminous streamlines
    let ribbon_sculpt = fx_sstep(0.32, 0.68, lic_ribbon);
    let thread_core = fx_sstep(0.50, 0.72, lic_thread);
    let thread_fine = fx_pow_safe(thread_core, 1.55);
    let groove_dark = 1.0 - fx_sstep(0.28, 0.52, lic_ribbon);

    // Preserve crisp local color identity blended with painterly brushed ribbons
    let base_col = mix(brushed_rgb, ctx.rgb, 0.24);
    let base_luma = fx_luma(base_col);

    // Adaptive shadow lift: velvety dark-wallpaper depth with luminous silk currents
    let shadow_mask = 1.0 - fx_sstep(0.04, 0.38, base_luma);
    let base_lab = fx_srgb_to_oklab(base_col);
    let lifted_lab = vec3<f32>(
        clamp(base_lab.x + shadow_mask * (0.045 + 0.095 * ribbon_sculpt), 0.0, 1.0),
        base_lab.y * (1.14 + 0.20 * shadow_mask),
        base_lab.z * (1.14 + 0.20 * shadow_mask)
    );
    let lifted_rgb = fx_oklab_to_srgb(lifted_lab);

    // Painterly ink troughs & brushed silk highlights
    let trough_mod = mix(1.0, 0.66, groove_dark * (0.78 - 0.22 * shadow_mask));
    let crest_mod = 1.0 + (ribbon_sculpt - 0.5) * 0.38;
    var out_col = lifted_rgb * trough_mod * crest_mod;

    // Luminous streamline thread color: harmonious boosted local chroma + subtle tint
    let chroma_boost = clamp(base_col * 1.52 + vec3<f32>(0.035, 0.055, 0.095), vec3<f32>(0.0), vec3<f32>(1.0));
    let silk_ink = mix(
        vec3<f32>(0.22, 0.56, 0.80) * 0.55 + ctx.tint * 0.45,
        chroma_boost,
        clamp(0.48 + 0.44 * ctx.color_mix, 0.0, 1.0)
    );
    let contour_boost = 1.0 + nb.coherence * 0.90 + nb.saliency * 0.45;
    let thread_strength = (thread_fine * (0.26 + 0.32 * shadow_mask) + pulse_energy * (0.34 + 0.30 * thread_core)) * glow_gain * contour_boost;

    out_col = out_col + silk_ink * thread_strength;

    // Contour-hugging luminous rim filament on strong image edges
    let edge_filament = fx_sstep(0.032, 0.15, nb.edge) * (0.42 + 0.58 * thread_core);
    out_col = out_col + mix(silk_ink, vec3<f32>(0.92, 0.96, 1.0), 0.32) * (edge_filament * 0.24 * glow_gain);

    // Subtle contrast boost + highlight-preserving shoulder
    out_col = (out_col - vec3<f32>(0.5)) * 1.10 + vec3<f32>(0.5);
    out_col = fx_soft_shoulder(out_col);

    // Respect color_mix for tintable palette/monochrome styling
    let mono_col = ctx.tint * clamp(fx_luma(out_col) * 1.12, 0.0, 1.0);
    return clamp(mix(mono_col, out_col, ctx.color_mix), vec3<f32>(0.0), vec3<f32>(1.0));
}
