// MIT - Rastra v2.3.0 FX Mode 49: `risograph`
// Authentic 3-plate Japanese Risograph stencil print:
// Fluorescent Pink (#FF48B0), Risograph Cobalt Blue (#0078BF), and Sunflower Yellow (#FFE800)
// soy inks overprinted subtractively on warm toothy cream stock (#F6F2E9), with physical
// plate misregistration, stochastic soy-ink grain, adaptive tonal lift, and smart edge motion.

fn riso_rot2(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

// Adaptive tonal lift so dark photos keep vibrant graphic contrast on cream paper.
fn riso_lift_rgb(rgb: vec3<f32>, punch: f32) -> vec3<f32> {
    let gamma = mix(0.84, 0.66, punch);
    let lifted = vec3<f32>(
        fx_pow_safe(clamp(rgb.r, 0.0, 1.0), gamma),
        fx_pow_safe(clamp(rgb.g, 0.0, 1.0), gamma),
        fx_pow_safe(clamp(rgb.b, 0.0, 1.0), gamma)
    );
    let lum = fx_luma(lifted);
    let sat_boost = mix(1.18, 1.48, punch);
    let vivid = clamp(mix(vec3<f32>(lum), lifted, sat_boost), vec3<f32>(0.0), vec3<f32>(1.0));
    // Gentle S-curve for poster-like Risograph tonal separation
    return vec3<f32>(
        mix(vivid.r, fx_sstep(0.04, 0.96, vivid.r), 0.38),
        mix(vivid.g, fx_sstep(0.04, 0.96, vivid.g), 0.38),
        mix(vivid.b, fx_sstep(0.04, 0.96, vivid.b), 0.38)
    );
}

// Separate lifted RGB into 3 soy-ink spot plates: vec3(pink, blue, yellow).
fn riso_separate_plates(rgb: vec3<f32>, detail: f32) -> vec3<f32> {
    let c = clamp(1.0 - rgb.r, 0.0, 1.0);
    let m = clamp(1.0 - rgb.g, 0.0, 1.0);
    let y = clamp(1.0 - rgb.b, 0.0, 1.0);
    let lum = fx_luma(rgb);
    let dark = clamp(1.0 - lum, 0.0, 1.0);
    let highlight_cut = 1.0 - fx_sstep(0.84, 0.985, lum);

    // Blue acts as the primary graphic key plate so deep shadows read rich cobalt/indigo.
    let cool_bias = clamp(rgb.b - rgb.r, 0.0, 1.0);
    let warm_bias = clamp(rgb.r - rgb.b, 0.0, 1.0);
    let green_bias = clamp(rgb.g - max(rgb.r, rgb.b) * 0.85, 0.0, 1.0);

    var blue_ink = clamp(c * 0.78 + dark * 0.44 + cool_bias * 0.30 - warm_bias * 0.22 - detail * 0.30, 0.0, 1.0);
    var pink_ink = clamp(m * 0.86 + warm_bias * 0.36 + dark * 0.16 - green_bias * 0.35 - cool_bias * 0.18 - detail * 0.22, 0.0, 1.0);
    var yellow_ink = clamp(y * 0.92 + warm_bias * 0.24 + green_bias * 0.42 - cool_bias * 0.42 - dark * 0.26 - detail * 0.16, 0.0, 1.0);

    // Prevent muddy 3-ink buildup in deep shadows while preserving vibrant overprints.
    let shadow_clean = fx_sstep(0.55, 0.95, dark);
    yellow_ink = yellow_ink * (1.0 - shadow_clean * 0.45);
    pink_ink = pink_ink * (1.0 - shadow_clean * 0.18);

    // Keep brightest highlights clean cream paper stock.
    blue_ink = clamp(blue_ink * highlight_cut, 0.0, 1.0);
    pink_ink = clamp(pink_ink * highlight_cut, 0.0, 1.0);
    yellow_ink = clamp(yellow_ink * highlight_cut, 0.0, 1.0);

    return vec3<f32>(pink_ink, blue_ink, yellow_ink);
}

// Organic stochastic soy-ink grain + subtle stencil screen for one ink drum.
fn riso_plate_coverage(
    density: f32,
    px: vec2<f32>,
    angle: f32,
    seed: vec2<f32>,
    grain_amt: f32,
    shimmer_phase: f32,
    edge_boost: f32
) -> f32 {
    if (density <= 0.002) {
        return 0.0;
    }
    let rp = riso_rot2(px, angle) + seed;
    let cell_px = rp * mix(0.95, 0.58, grain_amt);

    // Fine soy-ink stochastic stipple + medium banana-fiber master clumping
    let fine = fx_hash21(floor(cell_px) + seed * 0.37);
    let micro = fx_hash21(floor(cell_px * 0.5) + seed * 1.13);
    let clump = fx_fbm(cell_px * 0.095 + seed * 0.19);
    let screen = 0.5 + 0.5 * cos(cell_px.x * 1.55) * cos(cell_px.y * 1.55);

    var threshold = fine * 0.44 + micro * 0.20 + clump * 0.24 + screen * 0.12;
    if (shimmer_phase != 0.0) {
        let wave = sin(shimmer_phase * 2.4 + clump * FX_TAU + fine * 4.2);
        let shimmer = wave * (0.11 + 0.18 * edge_boost);
        threshold = fract(threshold + shimmer + 1.0);
    }

    // Soft stochastic halftone transfer so midtones show crisp Riso grain texture
    let band = mix(0.26, 0.14, grain_amt);
    let stipple = fx_sstep(threshold - band, threshold + band, density * 1.06);
    let base_ink = fx_sstep(0.03, 0.94, density);
    let grain_mix = mix(0.42, 0.72, grain_amt);
    return clamp(mix(base_ink, stipple, grain_mix) * fx_sstep(0.015, 0.08, density), 0.0, 1.0);
}

// Subtractive soy-ink overprint with subtle semi-opaque pigment scatter.
fn riso_overprint(base: vec3<f32>, ink: vec3<f32>, cov: f32, opacity: f32) -> vec3<f32> {
    let c = clamp(cov, 0.0, 1.0);
    let mult = base * mix(vec3<f32>(1.0), ink, c);
    let surf = mix(base, ink, c * opacity);
    return clamp(mix(mult, surf, 0.16), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let nb = fx_neighborhood(ctx.uv, ctx.res);
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let px = ctx.uv * ctx.res / max(ctx.px_scale, 0.5);

    let punch = clamp(ctx.param_c, 0.0, 1.0);
    let grain_amt = clamp(ctx.param_b, 0.0, 1.0);
    let reg_px = ctx.px_scale * (1.8 + 2.4 * clamp(ctx.param_a, 0.0, 1.0));

    // Organic sheet skew (static) + smart image-aware drum micro-shift when motion > 0
    let skew_x = sin(ctx.uv.y * 4.5 + 0.4) * 0.45 * ctx.px_scale;
    let skew_y = cos(ctx.uv.x * 3.8 - 0.7) * 0.35 * ctx.px_scale;
    let edge_w = fx_sstep(0.02, 0.18, nb.edge);

    var m_pink = vec2<f32>(0.0, 0.0);
    var m_blue = vec2<f32>(0.0, 0.0);
    var m_yellow = vec2<f32>(0.0, 0.0);
    var shimmer_p = 0.0;
    var shimmer_b = 0.0;
    var shimmer_y = 0.0;
    var roller_mod = 0.0;

    if (ctx.motion > 0.0001) {
        let ph = ctx.time;
        let amp = ctx.motion * ctx.px_scale * (2.6 + 2.4 * edge_w);
        m_pink = vec2<f32>(sin(ph * 1.45 + 0.3), cos(ph * 1.15 - 0.8)) * amp;
        m_blue = vec2<f32>(cos(ph * 1.25 + 2.1), sin(ph * 1.55 + 1.0)) * amp;
        m_yellow = vec2<f32>(sin(ph * 1.35 + 4.2), cos(ph * 1.05 + 3.4)) * amp;
        shimmer_p = ph * 1.10 + 0.7;
        shimmer_b = ph * 0.95 + 2.3;
        shimmer_y = ph * 1.25 + 4.1;
        roller_mod = sin(ph * 1.6 + (ctx.uv.x * 3.2 - ctx.uv.y * 2.4)) * 0.065 * ctx.motion;
    }

    // Authentic 2-4 physical px per-drum misregistration offsets
    let off_pink = (vec2<f32>(0.92, -0.58) * reg_px + vec2<f32>(skew_x, skew_y) + m_pink) * inv_res;
    let off_blue = (vec2<f32>(-0.84, 0.74) * reg_px - vec2<f32>(skew_x, skew_y) + m_blue) * inv_res;
    let off_yellow = (vec2<f32>(0.42, 0.96) * reg_px + vec2<f32>(-skew_y, skew_x) + m_yellow) * inv_res;

    let rgb_pink = riso_lift_rgb(fx_sample_rgb(ctx.uv + off_pink, ctx.chroma), punch);
    let rgb_blue = riso_lift_rgb(fx_sample_rgb(ctx.uv + off_blue, ctx.chroma), punch);
    let rgb_yellow = riso_lift_rgb(fx_sample_rgb(ctx.uv + off_yellow, ctx.chroma), punch);

    let detail = clamp(nb.local_contrast, -0.35, 0.35);
    let sep_pink = riso_separate_plates(rgb_pink, detail);
    let sep_blue = riso_separate_plates(rgb_blue, detail);
    let sep_yellow = riso_separate_plates(rgb_yellow, detail);

    // Slight key-plate edge crispness on cobalt blue + roller pressure breathing
    let d_pink = clamp(sep_pink.x + roller_mod, 0.0, 1.0);
    let d_blue = clamp(sep_blue.y + edge_w * 0.14 - roller_mod * 0.7, 0.0, 1.0);
    let d_yellow = clamp(sep_yellow.z + roller_mod * 0.85, 0.0, 1.0);

    // Warm toothy cream paper stock (#F6F2E9) with organic fiber grain
    let paper_base = vec3<f32>(0.9647, 0.9490, 0.9137);
    let paper_fbm = fx_fbm(px * 0.045 + vec2<f32>(3.1, 7.4));
    let paper_tooth = fx_hash21(floor(px) + vec2<f32>(19.3, 41.7));
    let paper_var = (paper_fbm - 0.5) * 0.045 + (paper_tooth - 0.5) * 0.030;
    let paper = clamp(paper_base + vec3<f32>(paper_var, paper_var * 0.96, paper_var * 0.88), vec3<f32>(0.0), vec3<f32>(1.0));

    // Per-drum stochastic ink coverage (rotated screen angles: 15, 75, 45 deg)
    let cov_yellow = riso_plate_coverage(d_yellow, px, 0.785398, vec2<f32>(17.3, 53.1), grain_amt, shimmer_y, edge_w);
    let cov_pink = riso_plate_coverage(d_pink, px, 0.261799, vec2<f32>(71.9, 13.7), grain_amt, shimmer_p, edge_w);
    let cov_blue = riso_plate_coverage(d_blue, px, 1.308997, vec2<f32>(43.1, 89.3), grain_amt, shimmer_b, edge_w);

    // Paper tooth slightly modulates ink absorption (micro-dropouts in dry soy ink)
    let tooth_bite = 1.0 - (paper_tooth - 0.5) * 0.10;

    // Official Riso spot ink colors:
    // Sunflower Yellow #FFE800, Fluorescent Pink #FF48B0, Risograph Cobalt Blue #0078BF
    let ink_yellow = vec3<f32>(1.0, 0.9098, 0.0);
    let ink_pink = vec3<f32>(1.0, 0.2824, 0.6902);
    let ink_blue = vec3<f32>(0.0, 0.4706, 0.7490);

    // Subtractive overprint order: Yellow -> Fluorescent Pink -> Cobalt Blue
    var out_col = paper;
    out_col = riso_overprint(out_col, ink_yellow, cov_yellow * tooth_bite * 0.94, 0.82);
    out_col = riso_overprint(out_col, ink_pink, cov_pink * tooth_bite * 0.94, 0.86);
    out_col = riso_overprint(out_col, ink_blue, cov_blue * tooth_bite * 0.96, 0.84);

    // Respect color_mix when user dials toward monochrome/tinted Risograph (2-ink + tint)
    if (ctx.color_mix < 0.999) {
        let mono_ink = mix(vec3<f32>(0.0, 0.4706, 0.7490), ctx.tint, 0.65);
        let mono_cov = clamp((cov_blue * 0.65 + cov_pink * 0.35) * tooth_bite, 0.0, 1.0);
        let mono_print = riso_overprint(paper, mono_ink, mono_cov, 0.85);
        out_col = mix(mono_print, out_col, ctx.color_mix);
    }

    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
