// MIT - Rastra v2.3.0 FX Mode 37: `shape_diamond` (DIAMOND — Faceted Jewel Grid)
// Orthogonal grid of faceted L1 diamonds scaled by sqrt(luma) with inner jewel bevel
// shading, highlight glint, and luminous diagonal wave shimmer when ctx.motion > 0.

fn fx_diamond_sample_cell(center_uv: vec2<f32>, step_uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    let c0 = fx_sample_rgb(center_uv, chroma);
    let q = step_uv * 0.24;
    let c1 = fx_sample(center_uv + vec2<f32>(-q.x, -q.y));
    let c2 = fx_sample(center_uv + vec2<f32>(q.x, -q.y));
    let c3 = fx_sample(center_uv + vec2<f32>(-q.x, q.y));
    let c4 = fx_sample(center_uv + vec2<f32>(q.x, q.y));
    return c0 * 0.52 + (c1 + c2 + c3 + c4) * 0.12;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(5.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let local = (g - cid) - vec2<f32>(0.5, 0.5);

    let step_uv = vec2<f32>(cell, cell) / ctx.res;
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * step_uv;
    let src = fx_diamond_sample_cell(center_uv, step_uv, ctx.chroma);
    let base_lum = clamp(fx_luma(src), 0.0, 1.0);

    // Smart image-aware motion: bit-exact static when ctx.motion == 0.0.
    var lum = base_lum;
    var radius_mod = 1.0;
    var glint_boost = 0.0;
    var light_dir = vec2<f32>(-0.68, -0.73);

    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let diag = (cid.x * 0.85 + cid.y * 0.65) * 0.24;
        let cell_h = fx_hash21(cid + vec2<f32>(17.3, 41.9));
        let wave = sin(phase * 2.2 - diag + base_lum * 2.5);
        let shimmer = sin(phase * 3.1 - diag * 1.35 + cell_h * FX_TAU);
        let lum_weight = 0.30 + 0.70 * base_lum;

        radius_mod = 1.0 + wave * 0.26 * lum_weight * ctx.motion;
        lum = clamp(base_lum + wave * 0.14 * lum_weight * ctx.motion, 0.0, 1.0);
        glint_boost = fx_sstep(0.30, 0.98, shimmer) * (0.30 + 0.70 * base_lum) * ctx.motion;

        let sway = sin(phase * 1.4 - diag * 0.5) * 0.32 * ctx.motion;
        let cs = cos(sway);
        let sn = sin(sway);
        light_dir = vec2<f32>(
            light_dir.x * cs - light_dir.y * sn,
            light_dir.x * sn + light_dir.y * cs
        );
    }

    // Exact L1 diamond metric: abs(local.x) + abs(local.y) <= radius (inscribed in [-0.5, 0.5]^2).
    let size_gain = 0.80 + 0.40 * ctx.param_a;
    let radius = clamp((0.08 + 0.41 * sqrt(lum) * size_gain) * radius_mod, 0.04, 0.495);
    let l1 = abs(local.x) + abs(local.y);
    let aa = clamp(1.25 / max(cell, 4.0), 0.012, 0.095);
    let cov = 1.0 - fx_sstep(radius - aa, radius + aa, l1);

    // Subtle inner jewel facet bevel shading: flat crown table + 4 directional slopes.
    let r_norm = l1 / max(radius, 0.001);
    let table_r = 0.44;
    let bevel_mask = fx_sstep(table_r - 0.10, table_r + 0.10, r_norm);
    let ridge_aa = clamp(1.50 / max(cell, 4.0), 0.024, 0.14);
    let sx = fx_sstep(-ridge_aa, ridge_aa, local.x) * 2.0 - 1.0;
    let sy = fx_sstep(-ridge_aa, ridge_aa, local.y) * 2.0 - 1.0;
    let facet_n = vec2<f32>(sx, sy) * 0.70710678;
    let ndl = dot(facet_n, light_dir);

    let bevel_amt = 0.22 + 0.28 * ctx.param_b;
    let table_lift = (1.0 - bevel_mask) * (0.10 + 0.08 * ctx.param_b);
    let bevel_shade = bevel_mask * (ndl * bevel_amt);
    let rim_dark = fx_sstep(0.76, 1.02, r_norm) * 0.14;
    let crown_edge = (1.0 - fx_sstep(0.0, 0.14, abs(r_norm - table_r))) * max(ndl, 0.0);
    let facet_mul = clamp(1.0 + table_lift + bevel_shade - rim_dark, 0.58, 1.38);

    // Vivid cell color with gentle chroma lift + soft highlight glint.
    let src_lum_v = vec3<f32>(base_lum, base_lum, base_lum);
    let vivid_src = clamp(mix(src_lum_v, src, 1.18 + 0.20 * ctx.param_b), vec3<f32>(0.0), vec3<f32>(1.0));
    let mono_col = ctx.tint * (0.38 + 0.82 * lum);
    let jewel_base = mix(mono_col, vivid_src * (1.02 + 0.22 * lum), ctx.color_mix);

    let glint_col = mix(vec3<f32>(1.0, 0.99, 0.96), vivid_src + vec3<f32>(0.35), 0.35);
    let static_glint = crown_edge * (0.14 + 0.22 * base_lum) * (0.65 + 0.70 * ctx.param_b);
    let dynamic_glint = glint_boost * (0.24 + 0.42 * (1.0 - bevel_mask * 0.45) + 0.34 * max(ndl, 0.0));
    let fg = fx_soft_shoulder(jewel_base * facet_mul + glint_col * (static_glint + dynamic_glint));

    // Deep contrast ground with subtle recessed halo around bright gems.
    let ground_depth = 0.85 + 0.30 * ctx.param_c;
    let bg_base = mix(vec3<f32>(0.016, 0.019, 0.027), src * 0.095, ctx.color_mix * 0.42) / ground_depth;
    let halo = (1.0 - fx_sstep(radius, radius + 0.22, l1)) * base_lum * base_lum * 0.14;
    let bg = bg_base + vivid_src * halo;

    return clamp(mix(bg, fg, cov), vec3<f32>(0.0), vec3<f32>(1.0));
}
