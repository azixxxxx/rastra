// MIT - Rastra v2.4.0 FX Mode 31: `lego` (Razor-Sharp 3D ABS Plastic LEGO Brick Mosaic)
// Molded ABS bricks with subpixel-crisp bevels & stud shoulders, authentic recessed top
// injection ring, pure obsidian dark-baseplate preservation, and adaptive bright-sky seams.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let target_cell = ctx.res.x * ctx.scale / max(ctx.density * 0.50, 12.0);
    let cell = clamp(target_cell, 12.0 * ctx.px_scale, 84.0 * ctx.px_scale);

    let grid = ctx.uv * ctx.res / cell;
    let cid = floor(grid);
    let p = (grid - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // 5-tap brick stencil (center + 4 diagonal sub-brick taps) -> filtered color, mean_luma, edge.
    let tap_off = vec2<f32>(0.26 * cell) / ctx.res;
    let c0 = fx_sample_rgb(center_uv, ctx.chroma);
    let c1 = fx_sample(center_uv + vec2<f32>(-tap_off.x, -tap_off.y));
    let c2 = fx_sample(center_uv + vec2<f32>(tap_off.x, -tap_off.y));
    let c3 = fx_sample(center_uv + vec2<f32>(-tap_off.x, tap_off.y));
    let c4 = fx_sample(center_uv + vec2<f32>(tap_off.x, tap_off.y));

    let brick_avg = c0 * 0.40 + (c1 + c2 + c3 + c4) * 0.15;
    let l0 = fx_luma(c0);
    let l1 = fx_luma(c1);
    let l2 = fx_luma(c2);
    let l3 = fx_luma(c3);
    let l4 = fx_luma(c4);
    let mean_luma = l0 * 0.40 + (l1 + l2 + l3 + l4) * 0.15;
    let edge = length(vec2<f32>((l2 + l4) - (l1 + l3), (l3 + l4) - (l1 + l2))) * 0.70710678;

    // Gate adaptive exposure near pure black so obsidian dark baseplates stay sleek black ABS.
    let raw_peak = max(brick_avg.r, max(brick_avg.g, brick_avg.b));
    let dark_gate = fx_sstep(0.035, 0.16, raw_peak);
    let exposed_src = mix(brick_avg * 0.96, fx_adaptive_exposure(brick_avg, mean_luma), dark_gate);
    let luma = fx_luma(exposed_src);
    let h_seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));

    // ABS plastic Oklab chroma enrichment while preserving photographic tone.
    let lab = fx_srgb_to_oklab(exposed_src);
    let sat_boost = 1.12 + 0.32 * ctx.param_c;
    let vivid_rgb = fx_oklab_to_srgb(vec3<f32>(
        clamp(lab.x * 1.01 + 0.004 * dark_gate, 0.0, 1.0),
        lab.y * sat_boost,
        lab.z * sat_boost
    ));
    let mono_brick = clamp(ctx.tint * (0.14 + 0.92 * luma), vec3<f32>(0.0), vec3<f32>(1.0));
    let base_col = fx_mix_oklab(mono_brick, vivid_rgb, ctx.color_mix);

    // Strictly bit-exact static when ctx.motion == 0.0.
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let saliency = clamp(abs(l0 - mean_luma) * 2.2 + edge * 1.4 + luma * 0.35, 0.0, 1.0);
    let light_angle = -2.3561945 + select(0.0, sin(phase * 0.95) * 0.88 * m, m > 0.0);
    let light_xy = vec2<f32>(cos(light_angle), sin(light_angle));
    let light_dir = normalize(vec3<f32>(light_xy.x, light_xy.y, 0.82));

    let ripple_raw = select(
        0.0,
        sin(phase * 1.90 - (cid.x * 0.22 + cid.y * 0.15) + h_seed * 1.6 + luma * 2.4),
        m > 0.0
    );
    let ripple = ripple_raw * m * (0.35 + 0.65 * saliency);
    let stud_height = 1.0 + 0.42 * ripple;

    let glint_wave = select(
        0.0,
        fx_pow_safe(0.5 + 0.5 * sin(phase * 1.60 - (ctx.uv.x * 4.4 + ctx.uv.y * 2.8) + luma * 1.5), 4.0) * m,
        m > 0.0
    );

    // Subpixel-crisp AA width in brick-local coordinates (1.0 px transition, zero blur).
    let aa = clamp(0.62 / max(cell, 4.0), 0.008, 0.045);
    let bevel_strength = 0.72 + 0.64 * ctx.param_b;

    // 1. Brick perimeter, crisp adaptive seam (0.482), and razor-sharp molded bevel frame.
    let ax = abs(p.x);
    let ay = abs(p.y);
    let edge_d = max(ax, ay);
    let mortar_inner = 0.482;
    let bevel_inner = 0.414;

    let inside_brick = 1.0 - fx_sstep(mortar_inner - aa, mortar_inner + aa, edge_d);
    let bevel_band = fx_sstep(bevel_inner - aa, bevel_inner + aa, edge_d) * inside_brick;

    let bx = sign(p.x) * fx_sstep(bevel_inner - aa, mortar_inner, ax);
    let by = sign(p.y) * fx_sstep(bevel_inner - aa, mortar_inner, ay);
    let bevel_n2 = fx_norm_safe(vec2<f32>(bx, by), vec2<f32>(0.0, -1.0));
    let bevel_n = normalize(vec3<f32>(bevel_n2 * (0.68 * bevel_strength), 0.74));
    let bevel_ndotl = clamp(dot(bevel_n, light_dir), 0.0, 1.0);
    let bevel_h = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let bevel_spec = fx_pow_safe(clamp(dot(bevel_n, bevel_h), 0.0, 1.0), 34.0) * (0.38 * bevel_strength);

    let flat_ndotl = clamp(light_dir.z, 0.0, 1.0);
    let brick_var = (h_seed - 0.5) * 0.030;
    let face_shade = 0.79 + 0.23 * flat_ndotl + brick_var + ripple * 0.16;
    let bevel_shade = 0.44 + 0.80 * bevel_ndotl + ripple * 0.12;
    var shade = mix(face_shade, bevel_shade, bevel_band);
    var spec = bevel_spec * bevel_band;

    // 2. Crisp 3D cylindrical central stud + tight projected contact shadow.
    let r_stud = mix(0.27, 0.33, ctx.param_a);
    let stud_center = light_xy * (0.022 * ripple);
    let sp = p - stud_center;
    let r = length(sp);
    let d_stud = r - r_stud;
    let stud_mask = 1.0 - fx_sstep(-aa, aa, d_stud);

    // Projected contact shadow & tight base ambient occlusion ring.
    let shadow_off = -light_xy * (0.105 * stud_height);
    let d_shadow = length(sp - shadow_off) - (r_stud * 1.01);
    let cast_shadow = (1.0 - fx_sstep(-0.025, 0.075 + aa, d_shadow)) * (1.0 - stud_mask);
    let base_ao = (1.0 - fx_sstep(0.0, 0.062 + aa, max(d_stud, 0.0))) * (1.0 - stud_mask);

    shade = shade * (1.0 - cast_shadow * 0.46 - base_ao * 0.26);

    // Stud cylindrical wall & crisp top cap with recessed injection micro-ring.
    let cap_r = r_stud - 0.042;
    let is_wall = fx_sstep(cap_r - aa, cap_r + aa, r) * stud_mask;
    let radial = fx_norm_safe(sp, vec2<f32>(0.0, -1.0));
    let wall_n = normalize(vec3<f32>(radial * (0.90 * bevel_strength), 0.44));
    let cap_n = normalize(vec3<f32>(sp * 0.52, 1.0));
    let stud_n = normalize(mix(cap_n, wall_n, is_wall));

    let stud_ndotl = clamp(dot(stud_n, light_dir), 0.0, 1.0);
    let stud_h = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let stud_spec_cap = fx_pow_safe(clamp(dot(cap_n, stud_h), 0.0, 1.0), 46.0) * 0.30;
    let stud_spec_rim = fx_pow_safe(clamp(dot(wall_n, stud_h), 0.0, 1.0), 28.0) * 0.54;
    let stud_spec = mix(stud_spec_cap, stud_spec_rim, is_wall) * bevel_strength;

    // Crisp top-left crescent specular rim on the stud shoulder + subtle recessed inner ring.
    let crescent_ring = (1.0 - fx_sstep(0.0, 0.036 + aa, abs(r - cap_r))) * stud_mask;
    let crescent = crescent_ring * fx_sstep(0.20, 0.88, dot(radial, light_xy));
    let inner_ring = (1.0 - fx_sstep(0.0, 0.022 + aa, abs(r - cap_r * 0.54))) * (1.0 - is_wall) * stud_mask;
    let rim_lit = clamp(dot(radial, light_xy) * 0.5 + 0.5, 0.0, 1.0);
    let stud_shade = mix(0.87 + 0.23 * stud_ndotl, 0.34 + 0.96 * stud_ndotl, is_wall)
        + ripple * 0.18
        + crescent_ring * (rim_lit - 0.42) * 0.22
        + inner_ring * (rim_lit - 0.48) * 0.10;

    shade = mix(shade, stud_shade, stud_mask);
    spec = mix(spec, stud_spec, stud_mask);

    // Sweeping plastic specular glint across bricks during motion.
    let glint_boost = glint_wave * (0.35 + 0.65 * saliency) * (0.40 + 0.60 * (stud_mask + bevel_band * 0.5));
    spec = spec + glint_boost * 0.46;

    // 3. Combine diffuse ABS plastic + crisp specular + dark-aware subtle rim + thin adaptive seam.
    let spec_scale = mix(0.45, 1.0, dark_gate);
    let spec_tint = mix(vec3<f32>(1.0, 0.995, 0.98), base_col + vec3<f32>(0.32), 0.14);
    let crescent_add = vec3<f32>(1.0, 0.995, 0.98) * (crescent * (0.34 + 0.26 * ctx.param_b) * spec_scale);
    let lit_brick = base_col * shade + spec_tint * (spec * spec_scale) + crescent_add;

    // Luminance-adaptive micro-seam (sleek dark gap on darks, refined light seam on bright skies).
    let mortar_col = mix(base_col * 0.38, base_col * 0.70, fx_sstep(0.48, 0.86, luma));

    let out_col = mix(mortar_col, lit_brick, inside_brick);
    return fx_soft_shoulder(out_col);
}
