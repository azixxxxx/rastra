// MIT - Rastra v2.3.0 FX Mode 78: `marble`
// Luxury Italian polished veined marble & liquid stone marbling:
// 2-stage domain-warped fBM swirl, sweeping anti-aliased mineral fracture veins
// (Nero Marquina gold/ivory on dark stone, Carrara/Calacatta slate/violet on light stone),
// and hand-polished lacquer specular sheen.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let freq = clamp(1.75 / max(ctx.scale, 0.25), 0.65, 5.5);
    let p0 = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * freq;

    // 100% bit-exact static when ctx.motion == 0.0; smooth viscous liquid-stone flow when > 0.0.
    let flow_t = fx_motion_phase(ctx.motion, ctx.speed) * (0.34 + 0.26 * ctx.motion);

    // Stage 1 & Stage 2 smooth domain-warped fBM swirl.
    let drift1 = vec2<f32>(flow_t * 0.38, -flow_t * 0.24);
    let q = vec2<f32>(
        fx_fbm(p0 + vec2<f32>(1.7, 9.2) + drift1),
        fx_fbm(p0 + vec2<f32>(8.3, 2.8) - drift1 * 0.85)
    );

    let drift2 = vec2<f32>(-flow_t * 0.32, flow_t * 0.42);
    let r = vec2<f32>(
        fx_fbm(p0 * 1.15 + q * 1.85 + vec2<f32>(3.4, 5.1) + drift2),
        fx_fbm(p0 * 1.15 + q * 1.85 + vec2<f32>(6.9, 1.3) - drift2 * 0.75)
    );

    // Fluid organic stone swirl displacement keeping focal silhouettes recognizable.
    let swirl_vec = (r - vec2<f32>(0.5, 0.5)) * 1.2 + (q - vec2<f32>(0.5, 0.5)) * 0.5;
    let warp_amp = 0.022 + 0.032 * ctx.param_a;
    let uv_off = vec2<f32>(swirl_vec.x / max(aspect, 0.5), swirl_vec.y) * warp_amp;
    let warped_uv = clamp(ctx.uv + uv_off, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let warped_rgb = fx_sample_rgb(warped_uv, ctx.chroma);
    let lum = fx_luma(warped_rgb);

    // Sweeping geological strata & crisp anti-aliased sinusoidal mineral fracture veins.
    let strata_noise = fx_fbm(p0 * 1.25 + r * 1.9 + vec2<f32>(flow_t * 0.22, -flow_t * 0.16));
    let vein_coord = p0.x * 2.55 + p0.y * 1.45 + (q.x - q.y) * 1.55 + r.x * 2.35
        + strata_noise * 1.25 + flow_t * 0.65;
    let sin_main = abs(sin(vein_coord * FX_PI * 0.78));
    let main_vein = 1.0 - fx_sstep(0.022, 0.115, sin_main);
    let main_halo = 1.0 - fx_sstep(0.0, 0.38, sin_main);

    // Secondary crossing mineral hairline veins (smoothly gated to avoid sub-pixel aliasing).
    let vein_coord2 = -p0.x * 1.35 + p0.y * 2.35 + (r.y - q.x) * 1.85 + strata_noise * 1.45 - flow_t * 0.45;
    let sin_fine = abs(sin(vein_coord2 * FX_PI * 0.92));
    let fine_gate = 0.35 + 0.65 * fx_sstep(0.30, 0.78, q.y);
    let fine_vein = (1.0 - fx_sstep(0.018, 0.095, sin_fine)) * fine_gate;

    let vein_core = clamp(main_vein + fine_vein * 0.58, 0.0, 1.0);
    let vein_broad = clamp(main_halo * 0.58 + fine_vein * 0.32, 0.0, 1.0);
    let shimmer = 0.5 + 0.5 * sin(vein_coord * 2.4 + flow_t * 3.0 + r.x * 4.5);

    // Sculpted stone base: Nero Marquina dark obsidian lift + Carrara/Calacatta banding.
    let dark_stone = 1.0 - fx_sstep(0.16, 0.62, lum);
    let is_light = fx_sstep(0.28, 0.72, lum);
    let strata_band = (sin(vein_coord * FX_PI * 0.39) * 0.5 + 0.5 - 0.5) * 0.14;
    let stone_cloud = (strata_noise - 0.5) * 0.18 + (r.x - 0.5) * 0.10 + strata_band;
    let nero_lift = vec3<f32>(0.068, 0.070, 0.084) * (0.42 + 0.58 * strata_noise) * dark_stone;
    var stone = clamp(warped_rgb * (1.0 + stone_cloud) + nero_lift, vec3<f32>(0.0), vec3<f32>(1.0));

    let mono_stone = vec3<f32>(lum) * mix(vec3<f32>(0.94, 0.93, 0.91), ctx.tint, 0.45);
    stone = mix(mono_stone, stone, ctx.color_mix);

    // Mineral vein coloration: warm gold/ivory/quartz on dark stone, deep slate/violet on light stone.
    let dark_halo = vec3<f32>(0.56, 0.46, 0.32);
    let dark_core = mix(vec3<f32>(0.90, 0.75, 0.45), vec3<f32>(0.99, 0.96, 0.88), shimmer * 0.65);
    let light_halo = vec3<f32>(0.44, 0.43, 0.54);
    let light_core = mix(vec3<f32>(0.22, 0.20, 0.34), vec3<f32>(0.36, 0.30, 0.46), shimmer * 0.50);

    let halo_col = mix(dark_halo, light_halo, is_light);
    let core_col = mix(dark_core, light_core, is_light);
    let vein_str = 0.45 + 0.55 * ctx.param_b;

    stone = mix(stone, halo_col, clamp(vein_broad * 0.34 * vein_str, 0.0, 0.75));
    stone = mix(stone, core_col, clamp(vein_core * (0.64 + 0.24 * dark_stone) * vein_str, 0.0, 0.92));

    // Hand-polished lacquer specular sheen from smooth marbled stone relief.
    let eps = 0.08;
    let sp = p0 * 1.45 + r * 1.75 + vec2<f32>(flow_t * 0.24, -flow_t * 0.18);
    let h0 = fx_vnoise2(sp) - vein_core * 0.16;
    let hx = fx_vnoise2(sp + vec2<f32>(eps, 0.0)) - vein_core * 0.16;
    let hy = fx_vnoise2(sp + vec2<f32>(0.0, eps)) - vein_core * 0.16;
    let grad2 = vec2<f32>(hx - h0, hy - h0) / eps;
    let surf_n = normalize(vec3<f32>(-grad2.x * 0.32, -grad2.y * 0.32, 1.0));

    let light_dir = normalize(vec3<f32>(
        -0.44 + sin(flow_t * 0.75) * 0.14,
        -0.50 + cos(flow_t * 0.55) * 0.10,
        0.74
    ));
    let half_v = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let ndoth = clamp(dot(surf_n, half_v), 0.0, 1.0);
    let ndotl = clamp(dot(surf_n, light_dir), 0.0, 1.0);

    let spec_tight = fx_pow_safe(ndoth, 32.0);
    let spec_coat = fx_pow_safe(ndoth, 7.0);
    let lacquer_str = 0.38 + 0.62 * ctx.param_c;
    let sheen_col = mix(vec3<f32>(0.96, 0.95, 0.92), vec3<f32>(1.0, 0.92, 0.76), vein_core * 0.65);
    let spec = sheen_col * (spec_tight * (0.28 + 0.22 * vein_core) + spec_coat * 0.085) * lacquer_str;

    let out_col = fx_soft_shoulder(stone * (0.91 + 0.15 * ndotl) + spec);
    return clamp(out_col, vec3<f32>(0.0), vec3<f32>(1.0));
}
