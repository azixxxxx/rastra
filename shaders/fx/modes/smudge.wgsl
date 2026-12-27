// MIT - Rastra v2.3.0 FX Mode 96: `smudge`
// Silky long directional wet-paint pigment melt trails (28-95px) with organic curl sway,
// pigment-preserving Oklab chroma, and clean background preservation (<= 8 mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0) / res;
    let px = ctx.uv * res;

    // Bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m_amt = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Axis controlled by param_c: 0.5 = vertical melt (Ref #51), rotatable +/-90 deg with gentle animated flow wobble.
    let flow_wobble = select(0.0, sin(phase * 1.15) * 0.24 * m_amt, has_motion);
    let angle = (ctx.param_c - 0.5) * FX_PI + flow_wobble;
    let dir = vec2<f32>(sin(angle), cos(angle));
    let perp = vec2<f32>(dir.y, -dir.x);

    let scale_f = clamp(ctx.scale, 0.45, 2.2);
    let perp_coord = dot(px, perp) / max(18.0 * ctx.px_scale * scale_f, 8.0);
    let par_coord = dot(px, dir) / max(96.0 * ctx.px_scale * scale_f, 36.0);

    // Single smooth per-column brush-finger length & organic lateral sway (zero heavy curl loops).
    let flow_drift = select(0.0, phase * 1.15 * m_amt, has_motion);
    let finger_n = fx_vnoise2(vec2<f32>(perp_coord * 1.15, par_coord * 0.35 - flow_drift * 0.65) + vec2<f32>(4.7, 9.3));
    let fine_n = fx_vnoise2(vec2<f32>(perp_coord * 3.1, par_coord * 0.55 - flow_drift * 0.95) + vec2<f32>(17.1, 2.9));
    let sway_n = fx_vnoise2(vec2<f32>(perp_coord * 0.85 + flow_drift * 0.45, par_coord * 1.10 - flow_drift * 0.35) + vec2<f32>(11.4, 6.2)) - 0.5;

    let breathe = 1.0 + select(0.0, 0.58 * sin(phase * 1.75 + finger_n * FX_TAU) * m_amt, has_motion);
    let melt_px = (42.0 + 84.0 * ctx.param_a) * ctx.px_scale * scale_f * (0.48 + 0.96 * (finger_n * 0.68 + fine_n * 0.32)) * breathe;
    let sway_px = (6.0 + 13.0 * ctx.param_b) * ctx.px_scale * (sway_n + select(0.0, 0.55 * sin(phase * 2.1 + par_coord * 3.8 + perp_coord * 0.9) * m_amt, has_motion));

    // IGN half-step jitter keeps long melt trails buttery smooth with zero ghost stepping.
    let jit = (fx_ign(px) - 0.5) * (0.65 / 8.0);

    let self_luma = fx_luma(ctx.rgb);
    let self_vivid = max(ctx.rgb.r, max(ctx.rgb.g, ctx.rgb.b)) - min(ctx.rgb.r, min(ctx.rgb.g, ctx.rgb.b));
    let bright_bg = fx_sstep(0.55, 0.86, self_luma) * (1.0 - fx_sstep(0.10, 0.32, self_vivid));

    // 8 upstream streamline taps + reused ctx.rgb = 8 mode taps total!
    var melt_acc = vec3<f32>(0.0);
    var melt_w = 0.0;
    var mean_l = self_luma;
    var peak_col = ctx.rgb;
    var trail_head = self_luma;
    var trail_tail = self_luma;

    for (var i = 1; i <= 8; i = i + 1) {
        let u = clamp((f32(i) / 8.0) + jit, 0.02, 1.0);
        let lat = sin(u * FX_PI) * sway_px;
        let off_px = -dir * (u * melt_px) + perp * lat;
        let tap_uv = fx_mirror_uv(ctx.uv + off_px * inv_res);
        let tap = fx_sample(tap_uv);

        let t_luma = fx_luma(tap);
        let t_max = max(tap.r, max(tap.g, tap.b));
        let t_min = min(tap.r, min(tap.g, tap.b));
        let t_vivid = t_max - t_min;
        let t_diff = length(tap - ctx.rgb);
        mean_l = mean_l + t_luma;

        if (i == 1) {
            trail_head = t_luma;
        }
        if (i == 8) {
            trail_tail = t_luma;
        }

        // Dark-scene pigment pull: vivid/luminous upstream petals stream cleanly over dark backgrounds.
        let dark_pull = fx_sstep(0.14, 0.66, t_vivid * 0.90 + t_luma * 0.72);
        // Bright-scene pigment pull: vivid or higher-contrast features stream over bright backgrounds.
        let bright_pull = fx_sstep(0.08, 0.50, t_vivid * 1.15 + t_diff * 0.82);
        let pull = mix(dark_pull, bright_pull, bright_bg);

        let decay = 1.0 - 0.62 * u;
        let w = pull * decay * (0.35 + 0.95 * t_vivid + 0.35 * fx_sstep(0.30, 0.85, t_luma));
        melt_acc = melt_acc + tap * w;
        melt_w = melt_w + w;
        if (t_vivid + t_luma * 0.5 > (max(peak_col.r, max(peak_col.g, peak_col.b)) - min(peak_col.r, min(peak_col.g, peak_col.b))) + fx_luma(peak_col) * 0.5) {
            peak_col = mix(peak_col, tap, 0.45 * decay);
        }
    }
    mean_l = mean_l / 9.0;

    // Combine crisp background with silky pigment melt ribbon.
    let trail_rgb = select(ctx.rgb, melt_acc / max(melt_w, 1e-5), melt_w > 1e-4);
    let trail_cov = clamp(fx_sstep(0.12, 1.45, melt_w) * (0.78 + 0.22 * ctx.param_a), 0.0, 0.94);

    // Keep quiet dark backgrounds deep & crisp when upstream has no luminous pigment.
    var smeared = mix(ctx.rgb, mix(trail_rgb, peak_col, 0.22 * trail_cov), trail_cov);
    smeared = fx_adaptive_exposure(smeared, mean_l);

    // Preserve lush wet-paint Oklab chroma so smeared pigments never turn muddy grey.
    let lab = fx_srgb_to_oklab(smeared);
    let ch = length(lab.yz);
    let ch_gain = clamp(1.0 + (0.14 + 0.14 * ctx.param_b) * fx_sstep(0.02, 0.15, ch), 1.0, 1.28);
    let vivid = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * ch_gain, lab.z * ch_gain));

    // Delicate wet-paint silk sheen along pigment flow transitions.
    let slope = clamp(trail_head - trail_tail, -0.45, 0.45);
    let relief = slope * (0.09 + 0.10 * ctx.param_b) * trail_cov;
    let oil_col = fx_soft_shoulder(vivid + vec3<f32>(relief));

    let mono_oil = ctx.tint * fx_luma(oil_col);
    return clamp(mix(mono_oil, oil_col, clamp(ctx.color_mix, 0.0, 1.0)), vec3<f32>(0.0), vec3<f32>(1.0));
}
