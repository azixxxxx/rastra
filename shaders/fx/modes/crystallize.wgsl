// MIT - Rastra v2.3.0 FX Mode 76: `crystallize` (Bold Voronoi Crystal Facets & Stained Glass)
// Single-pass `fx_voronoi_crisp` polygonal crystal facets with vivid flat color blocks,
// zero muddy default grout, smooth stained-glass lead cames via `param_c`, and <= 3 taps.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let res = ctx.res;
    let inv_res = vec2<f32>(1.0, 1.0) / res;

    // Bold gallery-scale crystal facet pitch.
    let base_cell = res.x * ctx.scale * 2.55 / max(ctx.density, 12.0);
    let max_cell = min(res.x, res.y) * 0.24;
    let cell_px = clamp(base_cell, 16.0 * ctx.px_scale, max(18.0 * ctx.px_scale, max_cell));

    // Bit-exact static when ctx.motion == 0.0; smooth crystal mesh glide + light sweep when > 0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);
    let drift_cell = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(phase * 0.72) * 0.42 + cos(phase * 0.41) * 0.16, cos(phase * 0.58) * 0.36) * m,
        has_motion
    );

    let p = (ctx.uv * res) / cell_px + drift_cell;
    let jitter = clamp(0.76 + 0.24 * ctx.param_b, 0.0, 1.0);
    let facet = fx_voronoi_crisp(p, jitter);

    // Sample pure facet color at the Voronoi site (1 tap, or 3 with subtle internal refraction).
    let site_px = (facet.site - drift_cell) * cell_px;
    let site_uv = fx_mirror_uv(site_px * inv_res);
    let facet_rand = fx_hash22(facet.id + vec2<f32>(17.3, 41.7));
    let facet_hash = fx_hash21(facet.id + vec2<f32>(53.1, 11.9));

    var raw_c = fx_sample_rgb(site_uv, ctx.chroma);
    if (ctx.param_b > 0.62 && ctx.chroma <= 0.0001) {
        let tilt_dir = fx_norm_safe(facet_rand - vec2<f32>(0.5), vec2<f32>(0.7071, 0.7071));
        let refr_off = tilt_dir * ((ctx.param_b - 0.62) * 0.45 * cell_px) * inv_res;
        let c_r = fx_sample(fx_mirror_uv(site_uv + refr_off)).r;
        let c_b = fx_sample(fx_mirror_uv(site_uv - refr_off)).b;
        raw_c = mix(raw_c, vec3<f32>(c_r, raw_c.g, c_b), 0.35);
    }

    // Adaptive exposure + Oklab chroma lift for bold vivid jewel-like flat facets.
    let exp_c = fx_adaptive_exposure(raw_c, fx_luma(raw_c));
    let lab = fx_srgb_to_oklab(exp_c);
    let lead_amt = fx_sstep(0.56, 0.92, ctx.param_c);
    let chroma_boost = mix(1.16, 1.32, lead_amt);
    let vivid = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * chroma_boost, lab.z * chroma_boost));

    let mono_col = ctx.tint * (0.16 + 0.88 * fx_luma(exp_c));
    var col = fx_mix_oklab(mono_col, vivid, ctx.color_mix);

    // Clean flat plane tilt + directional light catchlight (no bubbly muddy pebble shading).
    let light_ang = -2.20 + select(0.0, phase * 0.95 * m, has_motion);
    let light_xy = vec2<f32>(cos(light_ang), sin(light_ang));
    let tilt_2d = (facet_rand - vec2<f32>(0.5, 0.5)) * 2.0;
    let plane_align = dot(tilt_2d, light_xy);
    let tilt_mod = (facet_hash - 0.5) * (0.14 + 0.16 * ctx.param_a)
        + plane_align * (0.08 + 0.10 * ctx.param_a);

    // Subtle internal stained-glass jewel radial glow when lead cames are active.
    let d_site = length(p - facet.site);
    let jewel_grad = mix(1.0, 1.07 - 0.16 * clamp(d_site, 0.0, 1.0), lead_amt);
    col = col * (1.0 + tilt_mod) * jewel_grad;

    // Sweeping studio crystal facet glint when motion > 0.
    var sweep_glint = 0.0;
    if (has_motion) {
        let sweep_coord = dot(ctx.uv, vec2<f32>(2.4, 1.5)) * FX_PI - phase * 1.75 + facet_hash * 1.4;
        let band = 0.5 + 0.5 * sin(sweep_coord);
        sweep_glint = fx_pow_safe(band, 5.0) * m;
        col = col + mix(vec3<f32>(0.96, 0.98, 1.0), col + vec3<f32>(0.32), 0.35) * (sweep_glint * 0.24);
    }

    // Pixel-accurate facet boundary distance from single-pass bisector.
    let edge_px = facet.edge * cell_px;

    // Default (param_c <= 0.56): zero muddy dark grout — only a razor-thin 0.9px crisp bevel glint.
    let hairline = 1.0 - fx_sstep(0.0, 1.15 * ctx.px_scale, edge_px);
    let crisp_glint = hairline * (1.0 - lead_amt) * (0.06 + 0.07 * max(plane_align, 0.0) + 0.14 * sweep_glint);
    col = col + mix(vec3<f32>(0.95, 0.97, 1.0), col + vec3<f32>(0.25), 0.45) * crisp_glint;

    // Stained-glass mode (param_c > 0.56): smoothly introduces bold opaque jet-black lead cames.
    if (lead_amt > 0.001) {
        let lead_w = mix(1.25, 2.75, lead_amt) * ctx.px_scale;
        let lead_mask = (1.0 - fx_sstep(lead_w - 0.6, lead_w + 0.6, edge_px)) * lead_amt;
        let solder_bevel = (1.0 - fx_sstep(lead_w, lead_w + 1.1 * ctx.px_scale, edge_px))
            * (1.0 - lead_mask) * lead_amt;
        col = col * (1.0 - solder_bevel * 0.24);
        col = mix(col, vec3<f32>(0.020, 0.022, 0.026), lead_mask);
    }

    return fx_soft_shoulder(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
