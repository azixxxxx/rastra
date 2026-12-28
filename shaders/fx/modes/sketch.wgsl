// MIT - Rastra v2.4.0 FX Mode 50: `sketch` (Razor-Sharp Charcoal & Graphite Pencil Sketch)
// Single 3x3 chromatic+luma Scharr stencil (`9` total mode taps always, static & anim, even chroma > 0!)
// hand-drawn graphite/charcoal stroke ridges (ZERO blurry fur/scuff wash!), canonicalized
// tangent steering, deep velvet charcoal shadows, clean ivory sketchbook paper.

fn sketch_pencil_strokes(
    p: vec2<f32>,
    dir: vec2<f32>,
    spacing: f32,
    dark: f32,
    thr_lo: f32,
    stroke_w: f32,
    tooth: f32,
    seed: vec2<f32>
) -> f32 {
    let perp = vec2<f32>(-dir.y, dir.x);
    let along = dot(p, dir);
    let across = dot(p, perp);

    // Subtle organic pencil wobble + hand-pressure breaks along each stroke.
    let wob = (fx_vnoise2(vec2<f32>(along * 0.018, across * 0.012) + seed) - 0.5) * 0.52;
    let u = across / max(spacing, 2.5) + wob;
    let lid = floor(u);
    let dist = abs(fract(u) - 0.5) * 2.0;

    // Individual graphite stroke pressure & dash-length modulation.
    let pres = fx_vnoise2(vec2<f32>(along * 0.024 + lid * 1.73, lid * 2.41) + seed * 1.3);
    let line_jit = (fx_hash21(vec2<f32>(lid + seed.x, floor(along * 0.012) + seed.y)) - 0.5) * 0.08;
    let act = fx_sstep(thr_lo + line_jit, thr_lo + 0.16 + line_jit, dark);

    let nib = 0.72 + 0.48 * pres;
    let width = clamp(act * (0.26 + 0.34 * dark) * stroke_w * nib, 0.0, 0.86);
    // Razor-sharp 1 px analytical pencil-stroke ridge coverage modulated by paper tooth.
    let cov = clamp(0.5 + (width - dist) * spacing * 0.5, 0.0, 1.0);
    let bite = clamp(0.76 + 0.36 * tooth + 0.18 * dark, 0.0, 1.0);
    return cov * bite * fx_sstep(0.02, 0.12, act);
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let has_motion = ctx.motion > 0.0001;
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_motion);
    let boil_step = select(0.0, fx_step_wrap(floor(phase * 9.0)), has_motion);
    let boil_seed = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 7.31, boil_step * 13.17), has_motion);

    let line_weight = 0.78 + 0.62 * ctx.param_a;
    let shade_amt = 0.65 + 0.70 * ctx.param_b;
    let tooth_amt = 0.40 + 0.65 * ctx.param_c;
    let inv_res = vec2<f32>(1.0, 1.0) / max(ctx.res, vec2<f32>(1.0, 1.0));
    let stroke_scale = max(ctx.px_scale * max(ctx.scale, 0.40), 0.40);
    let p_px = ctx.uv * ctx.res / stroke_scale;

    // Organic hand-drawn line boil UV displacement when motion > 0 (zero when static).
    var boil_uv_off = vec2<f32>(0.0, 0.0);
    if (has_motion) {
        boil_uv_off = vec2<f32>(
            fx_snoise(p_px * 0.022 + boil_seed),
            fx_snoise(p_px * 0.022 + boil_seed + vec2<f32>(37.4, 19.2))
        ) * (2.6 * ctx.px_scale * ctx.motion) * inv_res;
    }
    let uv_s = clamp(ctx.uv + boil_uv_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));

    // Single 3x3 stencil (`9` total mode taps always; skips ctx.rgb auto-tap so chroma > 0 stays <= 9!).
    let st = vec2<f32>(1.30 * max(1.0, ctx.px_scale)) * inv_res;
    let c_mc = fx_sample(uv_s);
    let c_tl = fx_sample(uv_s + vec2<f32>(-st.x, -st.y));
    let c_tc = fx_sample(uv_s + vec2<f32>(0.0, -st.y));
    let c_tr = fx_sample(uv_s + vec2<f32>(st.x, -st.y));
    let c_ml = fx_sample(uv_s + vec2<f32>(-st.x, 0.0));
    let c_mr = fx_sample(uv_s + vec2<f32>(st.x, 0.0));
    let c_bl = fx_sample(uv_s + vec2<f32>(-st.x, st.y));
    let c_bc = fx_sample(uv_s + vec2<f32>(0.0, st.y));
    let c_br = fx_sample(uv_s + vec2<f32>(st.x, st.y));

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
    let gx = (3.0 * (tr - tl + br - bl) + 10.0 * (mr - ml)) * 0.03125;
    let gy = (3.0 * (bl - tl + br - tr) + 10.0 * (bc - tc)) * 0.03125;
    let grad = vec2<f32>(gx, gy);
    let luma_edge = length(grad);
    let normal = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);
    let rms = clamp((abs(tl - br) + abs(tr - bl) + abs(ml - mr) + abs(tc - bc)) * 0.5, 0.0, 1.0);
    let coherence = clamp(luma_edge / max(rms * 0.65 + 0.0001, luma_edge), 0.0, 1.0) * fx_sstep(0.015, 0.09, luma_edge);

    let gx_rgb = c_mr - c_ml;
    let gy_rgb = c_bc - c_tc;
    let chroma_edge = sqrt(max(dot(gx_rgb, gx_rgb) + dot(gy_rgb, gy_rgb), 0.0)) * 0.52;

    // Balanced exposure keeping deep charcoal darks rich while lifting dark silhouettes cleanly.
    let exposed = mix(c_mc, fx_adaptive_exposure(c_mc, mean_luma), 0.42);
    let exp_luma = fx_luma(exposed);
    let dark_boost = mix(2.10, 1.0, fx_sstep(0.05, 0.42, mean_luma));

    // Analytic hand-drawn contour wobble along canonicalized tangent (zero sign-flip seams!).
    let tan_fix = select(-tangent, tangent, tangent.x + tangent.y >= 0.0);
    let wob_mod = 1.0 + fx_snoise(vec2<f32>(dot(p_px, tan_fix) * 0.055, dot(p_px, normal) * 0.045) + boil_seed * 0.6) * 0.18;
    let raw_edge = max(luma_edge * 1.95, chroma_edge * 0.95);
    let adapted_edge = raw_edge * dark_boost * line_weight * wob_mod;

    // Clean bright ivory sketchbook paper via `fx_paper_substrate` + crisp micro-tooth.
    let paper_boil = select(vec2<f32>(0.0, 0.0), vec2<f32>(boil_step * 4.13, boil_step * 2.71), has_motion);
    let paper_tooth = clamp(
        fx_vnoise2(p_px * 0.42 + paper_boil) * 0.72 + fx_ign(floor(p_px * 1.5)) * 0.28,
        0.0,
        1.0
    );
    var paper_col = fx_paper_substrate(ctx.uv, vec3<f32>(0.972, 0.955, 0.916), clamp(0.42 * tooth_amt, 0.0, 1.0));

    let vc = ctx.uv - vec2<f32>(0.5, 0.5);
    paper_col = paper_col * (1.0 - clamp(dot(vc, vc) * 0.10, 0.0, 0.07));

    // Razor-crisp expressive charcoal contours (narrow crisp edge window!).
    let pressure = 0.88 + 0.12 * paper_tooth;
    let contour = clamp(fx_sstep(0.058, 0.125, adapted_edge) * pressure, 0.0, 1.0);

    // Directional graphite/charcoal shading steered along canonicalized local tangent.
    let artist_dir = vec2<f32>(0.819152, -0.573576);
    let steer_w = fx_sstep(0.04, 0.28, coherence) * 0.65;
    let stroke_dir = fx_norm_safe(mix(artist_dir, tan_fix, steer_w), artist_dir);
    let cross_dir = fx_norm_safe(stroke_dir * 0.45 + vec2<f32>(-stroke_dir.y, stroke_dir.x) * 0.89, vec2<f32>(0.45, 0.89));
    let third_dir = vec2<f32>(-0.258819, -0.965926);

    let drift = select(
        vec2<f32>(0.0, 0.0),
        stroke_dir * (phase * 10.5 * ctx.motion) + vec2<f32>(boil_step * 2.9, boil_step * 1.7),
        has_motion
    );
    let p_hatch = p_px + drift;

    // Clean bright highlights stay pristine sketchbook paper; shadows build up to deep rich charcoal!
    let tone_luma = clamp(exp_luma * 0.82 + mean_luma * 0.18, 0.0, 1.0);
    let dark = clamp(1.0 - tone_luma, 0.0, 1.0);
    let highlight_guard = 1.0 - fx_sstep(0.74, 0.90, tone_luma);

    let base_sp = clamp(6.4 * (80.0 / max(ctx.density, 28.0)), 4.2, 10.5);
    let t1 = sketch_pencil_strokes(p_hatch, stroke_dir, base_sp, dark, 0.14, line_weight * 0.85, paper_tooth, vec2<f32>(1.7, 3.3));
    let t2 = sketch_pencil_strokes(p_hatch, cross_dir, base_sp * 0.92, dark, 0.40, line_weight * 0.92, paper_tooth, vec2<f32>(19.4, 7.1));
    let t3 = sketch_pencil_strokes(p_hatch, third_dir, base_sp * 0.85, dark, 0.66, line_weight * 0.98, paper_tooth, vec2<f32>(31.8, 14.2));

    // Deep charcoal core tone fills darkest shadows solidly with paper-tooth micro-texture!
    let charcoal_mass = fx_sstep(0.74, 0.97, dark) * (0.72 + 0.28 * paper_tooth);
    let hatch_comb = 1.0 - (1.0 - t1 * 0.72) * (1.0 - t2 * 0.78) * (1.0 - t3 * 0.82);
    let shading = clamp(max(hatch_comb * shade_amt, charcoal_mass * 0.94) * highlight_guard, 0.0, 0.94);

    // Subtle chalk-rim relief on dark-on-dark edges so nocturnal buildings separate crisply from night sky!
    let dark_scene = 1.0 - fx_sstep(0.05, 0.24, mean_luma);
    let rim_lift = fx_sstep(0.032, 0.095, luma_edge) * fx_sstep(0.008, 0.045, mc - mean_luma) * dark_scene;
    let ink_density = clamp(max(shading, contour * 0.98) * (1.0 - rim_lift * 0.75), 0.0, 0.98);

    // Rich deep charcoal-graphite core + delicate optional colored-pencil tint.
    let cinfo = fx_color_info(exposed);
    let charcoal_core = vec3<f32>(0.045, 0.044, 0.052);
    let graphite_mid = vec3<f32>(0.135, 0.132, 0.146);
    let base_graphite = mix(graphite_mid, charcoal_core, clamp(contour + fx_sstep(0.60, 0.92, dark), 0.0, 1.0));

    let pencil_pigment = clamp(exposed * 0.52 + vec3<f32>(0.035, 0.032, 0.038), vec3<f32>(0.0), vec3<f32>(1.0));
    let stroke_col = mix(
        base_graphite,
        mix(base_graphite, pencil_pigment, 0.42),
        ctx.color_mix * fx_sstep(0.06, 0.35, cinfo.chroma) * (1.0 - contour * 0.60)
    );

    let wash_tint = mix(
        vec3<f32>(1.0),
        clamp(exposed * 0.42 + vec3<f32>(0.58, 0.57, 0.56), vec3<f32>(0.0), vec3<f32>(1.0)),
        0.12 * ctx.color_mix * fx_sstep(0.10, 0.45, cinfo.chroma) * highlight_guard
    );
    let tinted_paper = paper_col * wash_tint;

    return clamp(mix(tinted_paper, stroke_col, ink_density), vec3<f32>(0.0), vec3<f32>(1.0));
}
