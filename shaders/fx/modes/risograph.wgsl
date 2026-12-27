// MIT - Rastra v2.3.0 FX Mode 49: `risograph`
// Authentic 3-plate Japanese Risograph stencil print with crisp rotated halftone dot screens
// (`15 / 75 / 45 deg`), Fluorescent Pink + Cobalt Blue + Sunflower Yellow soy inks,
// physical misregistration on `fx_paper_substrate` (`3` new mode taps, cut from 12!).

fn riso_rot2(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn riso_prepare_rgb(rgb: vec3<f32>, local_mean: f32, punch: f32) -> vec3<f32> {
    let exp_c = fx_adaptive_exposure(rgb, local_mean);
    let lum = fx_luma(exp_c);
    let sat_boost = mix(1.32, 1.62, punch);
    let vivid = clamp(mix(vec3<f32>(lum), exp_c, sat_boost), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec3<f32>(
        mix(vivid.r, fx_sstep(0.05, 0.94, vivid.r), 0.45),
        mix(vivid.g, fx_sstep(0.05, 0.94, vivid.g), 0.45),
        mix(vivid.b, fx_sstep(0.05, 0.94, vivid.b), 0.45)
    );
}

// Balanced 3-spot soy-ink separation: vec3(pink, blue, yellow).
fn riso_separate_plates(rgb: vec3<f32>, detail: f32) -> vec3<f32> {
    let c = clamp(1.0 - rgb.r, 0.0, 1.0);
    let m = clamp(1.0 - rgb.g, 0.0, 1.0);
    let y = clamp(1.0 - rgb.b, 0.0, 1.0);
    let lum = fx_luma(rgb);
    let dark = clamp(1.0 - lum, 0.0, 1.0);
    let hi_cut = 1.0 - fx_sstep(0.84, 0.97, lum);

    let cool_bias = clamp(rgb.b - rgb.r, 0.0, 1.0);
    let warm_bias = clamp(rgb.r - rgb.b, 0.0, 1.0);
    let green_bias = clamp(rgb.g - max(rgb.r, rgb.b) * 0.85, 0.0, 1.0);

    // Balanced shadow separation so dark scenes show vivid Pink + Cobalt + Yellow overprints, not flat denim!
    var blue_ink = clamp(c * 0.74 + dark * 0.28 + cool_bias * 0.34 - warm_bias * 0.26 - detail * 0.24, 0.0, 1.0);
    var pink_ink = clamp(m * 0.88 + warm_bias * 0.40 + dark * 0.24 - green_bias * 0.36 - cool_bias * 0.16 - detail * 0.20, 0.0, 1.0);
    var yellow_ink = clamp(y * 0.92 + warm_bias * 0.28 + green_bias * 0.46 - cool_bias * 0.38 - dark * 0.18 - detail * 0.14, 0.0, 1.0);

    let shadow_clean = fx_sstep(0.62, 0.96, dark);
    yellow_ink = yellow_ink * (1.0 - shadow_clean * 0.38);

    return vec3<f32>(
        clamp(pink_ink * hi_cut, 0.0, 1.0),
        clamp(blue_ink * hi_cut, 0.0, 1.0),
        clamp(yellow_ink * hi_cut, 0.0, 1.0)
    );
}

// Crisp rotated halftone dot screen (15/75/45 deg) + restrained dry soy-ink bite.
fn riso_plate_coverage(
    density: f32,
    px: vec2<f32>,
    screen_pitch: f32,
    angle: f32,
    seed: vec2<f32>,
    grain_amt: f32,
    shimmer_phase: f32,
    edge_boost: f32
) -> f32 {
    if (density <= 0.004) {
        return 0.0;
    }
    let rp = riso_rot2(px, angle) + seed;
    let g = rp / max(screen_pitch, 3.0);
    let cid = floor(g);
    let local = (g - cid) - vec2<f32>(0.5, 0.5);

    // Authentic area-mapped halftone dot radius with subtle dry soy-ink variation.
    let dry_tooth = fx_hash21(floor(rp * 0.65) + seed * 0.37) - 0.5;
    let clump = fx_vnoise2(cid * 0.35 + seed * 0.19) - 0.5;
    var dens_mod = density + (clump * 0.10 + dry_tooth * 0.12) * (0.35 + 0.65 * grain_amt);
    if (shimmer_phase != 0.0) {
        let wave = sin(shimmer_phase * 2.4 + (cid.x * 0.28 - cid.y * 0.22) + clump * FX_TAU);
        dens_mod = dens_mod + wave * (0.14 + 0.18 * edge_boost);
    }
    let d_clamped = clamp(dens_mod, 0.0, 1.0);

    // Dot screen up to 62% coverage, smooth solid fill transition above 82% so rotated halftone dots pop!
    let rad = sqrt(d_clamped) * 0.55;
    let aa = clamp(0.80 / max(screen_pitch, 3.0), 0.025, 0.14);
    let dot_cov = 1.0 - fx_sstep(rad - aa, rad + aa, length(local));
    let dry_bite = 1.0 - clamp((dry_tooth + 0.5) * 0.22 * grain_amt, 0.0, 0.24);
    let solid_fill = fx_sstep(0.80, 0.98, d_clamped);
    let screen_cov = max(dot_cov, solid_fill * 0.94);

    return clamp(screen_cov * dry_bite * fx_sstep(0.015, 0.075, density), 0.0, 1.0);
}

fn riso_overprint(base: vec3<f32>, ink: vec3<f32>, cov: f32, opacity: f32) -> vec3<f32> {
    let c = clamp(cov, 0.0, 1.0);
    let mult = base * mix(vec3<f32>(1.0), ink, c);
    let surf = mix(base, ink, c * opacity);
    return clamp(mix(mult, surf, 0.18), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let px = ctx.uv * ctx.res;

    let punch = clamp(ctx.param_c, 0.0, 1.0);
    let grain_amt = clamp(ctx.param_b, 0.0, 1.0);
    let reg_px = ctx.px_scale * (2.6 + 3.0 * clamp(ctx.param_a, 0.0, 1.0));
    let screen_pitch = clamp(7.2 * ctx.px_scale * max(ctx.scale, 0.50), 5.0 * ctx.px_scale, 13.5 * ctx.px_scale);

    // Sheet skew + bit-exact static motion gate.
    let skew_x = sin(ctx.uv.y * 4.5 + 0.4) * 0.50 * ctx.px_scale;
    let skew_y = cos(ctx.uv.x * 3.8 - 0.7) * 0.40 * ctx.px_scale;

    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let ph = fx_motion_phase(m, ctx.speed);

    var m_pink = vec2<f32>(0.0, 0.0);
    var m_blue = vec2<f32>(0.0, 0.0);
    var m_yellow = vec2<f32>(0.0, 0.0);
    var shimmer_p = 0.0;
    var shimmer_b = 0.0;
    var shimmer_y = 0.0;
    var roller_mod = 0.0;

    if (m > 0.0) {
        let amp = m * ctx.px_scale * 3.4;
        m_pink = vec2<f32>(sin(ph * 1.45 + 0.3), cos(ph * 1.15 - 0.8)) * amp;
        m_blue = vec2<f32>(cos(ph * 1.25 + 2.1), sin(ph * 1.55 + 1.0)) * amp;
        m_yellow = vec2<f32>(sin(ph * 1.35 + 4.2), cos(ph * 1.05 + 3.4)) * amp;
        shimmer_p = ph * 1.10 + 0.7;
        shimmer_b = ph * 0.95 + 2.3;
        shimmer_y = ph * 1.25 + 4.1;
        roller_mod = sin(ph * 1.6 + (ctx.uv.x * 3.2 - ctx.uv.y * 2.4)) * 0.075 * m;
    }

    // Only 3 new texture taps (reusing ctx.rgb for center)!
    let off_pink = (vec2<f32>(0.92, -0.58) * reg_px + vec2<f32>(skew_x, skew_y) + m_pink) * inv_res;
    let off_blue = (vec2<f32>(-0.84, 0.74) * reg_px - vec2<f32>(skew_x, skew_y) + m_blue) * inv_res;
    let off_yellow = (vec2<f32>(0.42, 0.96) * reg_px + vec2<f32>(-skew_y, skew_x) + m_yellow) * inv_res;

    let raw_pink = fx_sample(ctx.uv + off_pink);
    let raw_blue = fx_sample(ctx.uv + off_blue);
    let raw_yellow = fx_sample(ctx.uv + off_yellow);

    let lp = fx_luma(raw_pink);
    let lb = fx_luma(raw_blue);
    let ly = fx_luma(raw_yellow);
    let local_mean = (ctx.luma * 2.0 + lp + lb + ly) * 0.20;
    let detail = clamp(ctx.luma - local_mean, -0.35, 0.35);
    let edge_w = fx_sstep(0.03, 0.22, abs(lp - lb) + abs(ctx.luma - ly));

    let rgb_pink = riso_prepare_rgb(raw_pink, local_mean, punch);
    let rgb_blue = riso_prepare_rgb(raw_blue, local_mean, punch);
    let rgb_yellow = riso_prepare_rgb(raw_yellow, local_mean, punch);

    let sep_pink = riso_separate_plates(rgb_pink, detail);
    let sep_blue = riso_separate_plates(rgb_blue, detail);
    let sep_yellow = riso_separate_plates(rgb_yellow, detail);

    let d_pink = clamp(sep_pink.x + roller_mod, 0.0, 1.0);
    let d_blue = clamp(sep_blue.y + edge_w * 0.14 - roller_mod * 0.7, 0.0, 1.0);
    let d_yellow = clamp(sep_yellow.z + roller_mod * 0.85, 0.0, 1.0);

    // Warm toothy cream paper via shared `fx_paper_substrate`.
    let paper = fx_paper_substrate(ctx.uv, vec3<f32>(0.96, 0.935, 0.875), 0.50);

    // Crisp rotated halftone screens: 15 deg Pink, 75 deg Blue, 45 deg Yellow.
    let cov_yellow = riso_plate_coverage(d_yellow, px, screen_pitch, 0.785398, vec2<f32>(17.3, 53.1), grain_amt, shimmer_y, edge_w);
    let cov_pink = riso_plate_coverage(d_pink, px, screen_pitch, 0.261799, vec2<f32>(71.9, 13.7), grain_amt, shimmer_p, edge_w);
    let cov_blue = riso_plate_coverage(d_blue, px, screen_pitch, 1.308997, vec2<f32>(43.1, 89.3), grain_amt, shimmer_b, edge_w);

    // Official Risograph spot inks: Sunflower Yellow, Fluorescent Pink, Cobalt Blue.
    let ink_yellow = vec3<f32>(1.0, 0.9098, 0.0);
    let ink_pink = vec3<f32>(1.0, 0.2549, 0.6353);
    let ink_blue = vec3<f32>(0.0, 0.4510, 0.7686);

    var out_col = paper;
    out_col = riso_overprint(out_col, ink_yellow, cov_yellow * 0.95, 0.84);
    out_col = riso_overprint(out_col, ink_pink, cov_pink * 0.95, 0.88);
    out_col = riso_overprint(out_col, ink_blue, cov_blue * 0.96, 0.86);

    if (ctx.color_mix < 0.999) {
        let mono_ink = mix(ink_blue, ctx.tint, 0.65);
        let mono_cov = clamp(cov_blue * 0.68 + cov_pink * 0.32, 0.0, 1.0);
        let mono_print = riso_overprint(paper, mono_ink, mono_cov, 0.86);
        out_col = mix(mono_print, out_col, ctx.color_mix);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
