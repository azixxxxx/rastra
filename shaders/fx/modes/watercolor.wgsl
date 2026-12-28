// MIT - Rastra v2.4.0 FX Mode 82: `watercolor` (Physical Wet-on-Wet Watercolor & Cold-Press Paper)
// Zero milky dark-scene fog (killed l_floor=0.37, ultramarine fill, and adaptive exposure lift!),
// organic curl-warped wet-on-wet pigment clouds, crisp 6-tap bilateral hex wash (`FX_MODE_NEEDS_CTX_RGB = false` -> 8/10 taps <= 10),
// boundary-locked Beer-Lambert capillary dark wet-edge rims (zero stray loops on flat gray!),
// authentic cold-press cotton paper tooth, and sliders: WASH (param_a), EDGE (param_b), PAPER (param_c).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / max(res, vec2<f32>(1.0, 1.0));
    let aspect = res.x / max(res.y, 1.0);
    let p_aspect = vec2<f32>(ctx.uv.x * aspect, ctx.uv.y);
    // Irrational rotation breaks axis-aligned value-noise grid blocks completely.
    let p_rot = vec2<f32>(p_aspect.x * 0.80 - p_aspect.y * 0.60, p_aspect.x * 0.60 + p_aspect.y * 0.80);
    let tex_scale = clamp(0.85 + 0.45 * ctx.scale, 0.55, 2.0);

    let wash_k = 0.48 + 0.72 * ctx.param_a;
    let edge_k = 0.42 + 0.96 * ctx.param_b;
    let paper_k = clamp(ctx.param_c, 0.0, 1.0);

    // Bit-exact static when ctx.motion == 0.0; gentle capillary pigment bloom when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);

    var eddy_uv = vec2<f32>(0.0, 0.0);
    var pool_shift = vec2<f32>(0.0, 0.0);
    var wash_bloom_wave = 0.0;
    var rim_bleed_pulse = 0.0;
    if (has_motion) {
        let curl = fx_curl2(p_rot * 2.1 + vec2<f32>(phase * 0.34, -phase * 0.25));
        let flow_a = fx_vnoise2(p_rot * 2.6 + vec2<f32>(phase * 0.38, -phase * 0.27));
        let bleed_wave = sin(phase * 1.55 + flow_a * 4.8 + p_rot.x * 2.4 - p_rot.y * 1.7);
        eddy_uv = (curl * 0.0042 + vec2<f32>(flow_a - 0.5, 0.5 - flow_a) * 0.0044) * m;
        pool_shift = vec2<f32>(phase * 0.42, phase * 0.28) * m;
        wash_bloom_wave = ((flow_a - 0.5) * 1.25 + bleed_wave * 0.45) * (0.38 * m);
        rim_bleed_pulse = (0.5 + 0.5 * bleed_wave) * (0.55 * m);
    }

    // Sharp unwarped source anchor (1 tap chroma=0 / 3 taps chroma>0).
    let src0 = fx_sample_rgb(ctx.uv, ctx.chroma);
    let l_src0 = fx_luma(src0);

    // Organic curl-driven hand-painted brush wobble (zero grid blocks, restrained to preserve typography).
    let wob = fx_curl2(p_rot * (3.6 * tex_scale) + vec2<f32>(1.7, 3.3) + pool_shift * 0.50);
    let px_step = vec2<f32>(max(1.0, ctx.px_scale)) * inv_res;
    let wuv = fx_mirror_uv(ctx.uv + wob * (2.35 * wash_k) * px_step + eddy_uv);

    // Center wobbled sample + 6-tap hex bilateral wash ring (1 + 1 + 6 = 8 taps chroma=0 / 10 taps chroma>0 <= 10!).
    // HARD CONSTRAINT: watercolor is at 10/10 taps when chroma>0 — never add extra texture taps.
    let c0 = fx_sample(wuv);
    let l0 = fx_luma(c0);
    let r_wash = px_step * ((2.15 + 2.45 * ctx.param_a) * clamp(ctx.scale, 0.6, 1.8));

    let d0 = vec2<f32>(1.0, 0.0);
    let d1 = vec2<f32>(0.5, 0.8660254);
    let d2 = vec2<f32>(-0.5, 0.8660254);
    let d3 = vec2<f32>(-1.0, 0.0);
    let d4 = vec2<f32>(-0.5, -0.8660254);
    let d5 = vec2<f32>(0.5, -0.8660254);

    let s1 = fx_sample(fx_mirror_uv(wuv + d0 * r_wash));
    let s2 = fx_sample(fx_mirror_uv(wuv + d1 * r_wash));
    let s3 = fx_sample(fx_mirror_uv(wuv + d2 * r_wash));
    let s4 = fx_sample(fx_mirror_uv(wuv + d3 * r_wash));
    let s5 = fx_sample(fx_mirror_uv(wuv + d4 * r_wash));
    let s6 = fx_sample(fx_mirror_uv(wuv + d5 * r_wash));

    // Balanced bilateral wash (k_sig=10.5): melts flat regions into painterly wet-on-wet pools while respecting crisp contours!
    let k_sig = 10.5;
    let df1 = s1 - c0;
    let df2 = s2 - c0;
    let df3 = s3 - c0;
    let df4 = s4 - c0;
    let df5 = s5 - c0;
    let df6 = s6 - c0;
    let w1 = exp(-dot(df1, df1) * k_sig);
    let w2 = exp(-dot(df2, df2) * k_sig);
    let w3 = exp(-dot(df3, df3) * k_sig);
    let w4 = exp(-dot(df4, df4) * k_sig);
    let w5 = exp(-dot(df5, df5) * k_sig);
    let w6 = exp(-dot(df6, df6) * k_sig);

    let w_sum = 1.45 + w1 + w2 + w3 + w4 + w5 + w6;
    let wash_raw = (c0 * 1.45 + s1 * w1 + s2 * w2 + s3 * w3 + s4 * w4 + s5 * w5 + s6 * w6) / max(w_sum, 1e-4);
    let outer_mean = (s1 + s2 + s3 + s4 + s5 + s6) * 0.16666667;

    // Gradient & capillary boundary energy from the exact same 6 hex taps (0 extra taps!).
    let l1 = fx_luma(s1);
    let l2 = fx_luma(s2);
    let l3 = fx_luma(s3);
    let l4 = fx_luma(s4);
    let l5 = fx_luma(s5);
    let l6 = fx_luma(s6);
    let grad = (d0 * (l1 - l0) + d1 * (l2 - l0) + d2 * (l3 - l0)
        + d3 * (l4 - l0) + d4 * (l5 - l0) + d5 * (l6 - l0)) * 0.33333334;
    let edge_mag = length(grad);
    let bleed_diff = length(wash_raw - outer_mean);
    let edge_sharp = fx_sstep(0.030, 0.20, edge_mag + bleed_diff * 0.70);

    // Balanced detail anchor (30..38%) keeps typography legible while preserving unmistakable watercolor feel!
    var wash_rgb = mix(wash_raw, src0, edge_sharp * (0.28 + 0.10 * (1.0 - ctx.param_a)));
    wash_rgb = clamp(wash_rgb + (src0 - outer_mean) * (0.10 * edge_sharp), vec3<f32>(0.0), vec3<f32>(1.0));
    let wash_l = fx_luma(wash_rgb);

    // Organic curl-warped wet-on-wet pigment blotch & authentic cold-press cotton grain (zero square blocks!).
    let blotch_p = p_rot * (2.6 * tex_scale) + wob * 0.78 + vec2<f32>(6.7, 14.2) + pool_shift * 0.75;
    let blotch = fx_fbm(blotch_p);
    let p_gran = vec2<f32>(p_rot.x * 0.92 - p_rot.y * 0.39, p_rot.x * 0.39 + p_rot.y * 0.92);
    let gran = fx_fbm(p_gran * (16.0 * tex_scale) + vec2<f32>(13.7, 29.1));

    // Hand-painted translucent pigment wash islands in Oklab (ZERO artificial l_floor, ZERO dark-sky fog!).
    let lab = fx_srgb_to_oklab(wash_rgb);
    let bands = mix(3.2, 4.6, 1.0 - ctx.param_a * 0.5);
    let ls = clamp(lab.x + (blotch - 0.5) * 0.14, 0.0, 1.0) * bands;
    let l_fl = floor(ls);
    let l_soft = (l_fl + fx_sstep(0.26, 0.74, ls - l_fl)) / bands;
    let dg = fx_sstep(0.015, 0.095, max(l_src0, wash_l));
    let l_pooled = mix(lab.x, l_soft, (0.56 + 0.24 * ctx.param_a) * (1.0 - 0.65 * edge_sharp) * dg);

    let mid_m = fx_sstep(0.04, 0.18, l_pooled) * (1.0 - fx_sstep(0.74, 0.97, l_pooled));
    let chroma_gain = (1.22 + 0.34 * ctx.param_a) * (0.86 + 0.32 * mid_m);
    var pigment = fx_oklab_to_srgb(vec3<f32>(clamp(l_pooled, 0.0, 0.99), lab.y * chroma_gain, lab.z * chroma_gain));

    // Rich deep indigo-charcoal shadow depth on dark washes (multiplicative, NEVER pale milky blue!).
    let dark_wash = 1.0 - fx_sstep(0.04, 0.36, wash_l);
    pigment = pigment * mix(vec3<f32>(1.0), vec3<f32>(0.84, 0.90, 1.06), dark_wash * 0.52);

    // Warm cold-press cotton paper substrate (PAPER param_c).
    let paper_base = mix(vec3<f32>(0.972, 0.952, 0.906), vec3<f32>(0.986, 0.958, 0.878), 0.30 + 0.55 * paper_k);
    let paper_lit = fx_paper_substrate(ctx.uv, paper_base, clamp(0.38 + 0.62 * paper_k, 0.0, 1.0));

    // Translucent wet-on-wet watercolor glaze: visible organic pigment density pooling (+/- 18%) & cotton paper warmth!
    let hi_reserve = fx_sstep(0.70, 0.92, wash_l + (blotch - 0.5) * 0.10) * (1.0 - edge_sharp * 0.65);
    let paper_tint = mix(vec3<f32>(1.0), paper_lit, 0.58 + 0.42 * paper_k);
    let density_var = clamp(1.0 + (blotch - 0.5) * (0.36 + 0.18 * ctx.param_a) + wash_bloom_wave, 0.72, 1.24);
    let pigment_on_paper = pigment * paper_tint * mix(0.84, 1.14, clamp((density_var - 0.72) / 0.52, 0.0, 1.0));
    var col = mix(pigment_on_paper, paper_lit, hi_reserve * (0.44 + 0.36 * paper_k));

    // Organic pigment granulation settling into cold-press paper valleys (protects bright stars/moon on DARK!).
    let bright_peak = fx_sstep(0.36, 0.72, l_src0);
    let gran_mod = 1.0 - (gran - 0.5) * (0.20 + 0.24 * paper_k) * (0.28 + 0.72 * dg) * (1.0 - hi_reserve * 0.72) * (1.0 - bright_peak * 0.78);
    col = col * gran_mod;

    // Boundary-locked Beer-Lambert capillary dark wet-edge rims (EDGE param_b; ZERO stray loops on flat uniform gray!).
    let cauli = 0.72 + 0.52 * fx_vnoise2(p_rot * (9.5 * tex_scale) + wob * 1.8 + pool_shift * 0.85);
    let boundary = fx_sstep(0.018, 0.18, bleed_diff * 1.15 + edge_mag * 1.45) * cauli;
    let pool_str = clamp(
        boundary * (0.82 * edge_k + rim_bleed_pulse * 0.26),
        0.0,
        0.88
    );
    // Capillary pooling darkens & deepens pigment along real color boundaries while protecting emissive peaks on DARK!
    let deep_edge_pigment = clamp(pigment * pigment * 0.60 + pigment * 0.16, vec3<f32>(0.0), vec3<f32>(0.84));
    col = fx_mix_oklab(col, deep_edge_pigment, pool_str * (0.35 + 0.65 * dg) * (1.0 - bright_peak * 0.85));
    // Preserve crisp luminous highlight peaks on dark night scenes (moon/stars stay DR >= 0.62!).
    col = mix(col, src0, bright_peak * (1.0 - dg * 0.55) * 0.45);

    // Tactile cold-press cotton paper tooth in midtones & highlights (never lifts dark midnight skies!).
    let dry_tooth = fx_sstep(0.58, 0.90, gran) * (0.10 + 0.20 * paper_k) * fx_sstep(0.16, 0.56, wash_l);
    col = mix(col, paper_lit, clamp(dry_tooth, 0.0, 0.24));

    if (ctx.color_mix < 0.999) {
        let mono = ctx.tint * clamp(fx_luma(col), 0.0, 1.0);
        col = mix(mono, col, ctx.color_mix);
    }

    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}
