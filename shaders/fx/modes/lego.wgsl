// MIT - Rastra v2.3.0 FX Mode 31: `lego` (3D ABS Plastic LEGO Brick Mosaic)
// Crisp square brick grid with anti-aliased raised bevels, recessed mortar seams,
// 3D cylindrical central studs with directional specular + cast contact shadows,
// and image-aware travelling light / breathing height ripple when `ctx.motion > 0.0`.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    // Physical-resolution-safe square brick grid driven by density, scale, and px_scale.
    let target_cell = ctx.res.x * ctx.scale / max(ctx.density * 0.72, 16.0);
    let cell = clamp(target_cell, 8.0 * ctx.px_scale, 72.0 * ctx.px_scale);

    let grid = ctx.uv * ctx.res / cell;
    let cid = floor(grid);
    let p = (grid - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = clamp((cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));

    // 9-tap neighborhood at brick center gives filtered color, luma, edge & saliency.
    let nb = fx_neighborhood(center_uv, ctx.res);
    var brick_src = mix(nb.rgb, nb.mean_rgb, 0.65);
    if (ctx.chroma > 0.0001) {
        let off = (center_uv - vec2<f32>(0.5, 0.5)) * (0.025 * ctx.chroma);
        brick_src = vec3<f32>(
            fx_sample(center_uv + off).r,
            brick_src.g,
            fx_sample(center_uv - off).b
        );
    }

    let luma = fx_luma(brick_src);
    let h_seed = fx_hash21(cid + vec2<f32>(17.3, 41.9));

    // ABS plastic hue/saturation enrichment while preserving photo readability.
    let lab = fx_srgb_to_oklab(brick_src);
    let sat_boost = 1.08 + 0.34 * ctx.param_c;
    let vivid_rgb = fx_oklab_to_srgb(vec3<f32>(
        clamp(lab.x * 1.02 + 0.015, 0.0, 1.0),
        lab.y * sat_boost,
        lab.z * sat_boost
    ));
    let mono_brick = clamp(ctx.tint * (0.18 + 0.92 * luma), vec3<f32>(0.0), vec3<f32>(1.0));
    let base_col = fx_mix_oklab(mono_brick, vivid_rgb, ctx.color_mix);

    // Strictly bit-exact static when ctx.motion == 0.0.
    let m = select(0.0, ctx.motion, ctx.motion > 0.0001);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    // Smart image-aware motion: travelling directional light + saliency-driven height ripple.
    let saliency = clamp(nb.saliency * 0.75 + nb.edge * 0.85 + luma * 0.30, 0.0, 1.0);
    let light_angle = -2.3561945 + select(0.0, sin(phase * 0.90) * 0.78 * m, m > 0.0);
    let light_xy = vec2<f32>(cos(light_angle), sin(light_angle));
    let light_dir = normalize(vec3<f32>(light_xy.x, light_xy.y, 0.82));

    let ripple_raw = select(
        0.0,
        sin(phase * 1.85 - (cid.x * 0.20 + cid.y * 0.14) + h_seed * 1.6 + luma * 2.4),
        m > 0.0
    );
    let ripple = ripple_raw * m * (0.30 + 0.70 * saliency);
    let stud_height = 1.0 + 0.38 * ripple;

    let glint_wave = select(
        0.0,
        fx_pow_safe(0.5 + 0.5 * sin(phase * 1.55 - (ctx.uv.x * 4.2 + ctx.uv.y * 2.6) + luma * 1.5), 4.0) * m,
        m > 0.0
    );

    // Anti-aliased pixel width in brick-local coordinates.
    let aa = clamp(1.15 / max(cell, 4.0), 0.012, 0.075);
    let bevel_strength = 0.65 + 0.70 * ctx.param_b;

    // 1. Brick perimeter, recessed mortar seam, and raised beveled frame.
    let ax = abs(p.x);
    let ay = abs(p.y);
    let edge_d = max(ax, ay);
    let mortar_inner = 0.455;
    let bevel_inner = 0.375;

    let inside_brick = 1.0 - fx_sstep(mortar_inner - aa, mortar_inner + aa, edge_d);
    let bevel_band = fx_sstep(bevel_inner - aa, bevel_inner + aa * 1.5, edge_d) * inside_brick;

    // Smooth 2D outward normal on the rectangular bevel frame.
    let bx = sign(p.x) * fx_sstep(bevel_inner - aa, mortar_inner, ax);
    let by = sign(p.y) * fx_sstep(bevel_inner - aa, mortar_inner, ay);
    let bevel_n2 = fx_norm_safe(vec2<f32>(bx, by), vec2<f32>(0.0, -1.0));
    let bevel_n = normalize(vec3<f32>(bevel_n2 * (0.62 * bevel_strength), 0.78));
    let bevel_ndotl = clamp(dot(bevel_n, light_dir), 0.0, 1.0);
    let bevel_h = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let bevel_spec = fx_pow_safe(clamp(dot(bevel_n, bevel_h), 0.0, 1.0), 22.0) * (0.36 * bevel_strength);

    // Base brick face shading with subtle per-brick micro-variation and height ripple.
    let flat_ndotl = clamp(light_dir.z, 0.0, 1.0);
    let brick_var = (h_seed - 0.5) * 0.045;
    let face_shade = 0.74 + 0.30 * flat_ndotl + brick_var + ripple * 0.14;
    let bevel_shade = 0.42 + 0.82 * bevel_ndotl + ripple * 0.10;
    var shade = mix(face_shade, bevel_shade, bevel_band);
    var spec = bevel_spec * bevel_band;

    // 2. 3D Cylindrical central stud SDF + cast contact shadow + ambient occlusion.
    let r_stud = mix(0.25, 0.315, ctx.param_a);
    let stud_center = light_xy * (0.022 * ripple);
    let sp = p - stud_center;
    let r = length(sp);
    let d_stud = r - r_stud;
    let stud_mask = 1.0 - fx_sstep(-aa, aa, d_stud);

    // Cast shadow projected away from the directional light onto the brick face.
    let shadow_off = -light_xy * (0.092 * stud_height);
    let d_shadow = length(sp - shadow_off) - (r_stud * 1.02);
    let cast_shadow = (1.0 - fx_sstep(-0.035, 0.095 + aa, d_shadow)) * (1.0 - stud_mask);
    let base_ao = (1.0 - fx_sstep(0.0, 0.075 + aa, max(d_stud, 0.0))) * (1.0 - stud_mask);

    shade = shade * (1.0 - cast_shadow * 0.40 - base_ao * 0.18);

    // Stud cylindrical wall & gently domed top cap normal.
    let cap_r = r_stud - 0.055;
    let is_wall = fx_sstep(cap_r - aa * 1.2, cap_r + aa * 1.2, r) * stud_mask;
    let radial = fx_norm_safe(sp, vec2<f32>(0.0, -1.0));
    let wall_n = normalize(vec3<f32>(radial * (0.86 * bevel_strength), 0.50));
    let cap_n = normalize(vec3<f32>(sp * 0.72, 1.0));
    let stud_n = normalize(mix(cap_n, wall_n, is_wall));

    let stud_ndotl = clamp(dot(stud_n, light_dir), 0.0, 1.0);
    let stud_h = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
    let stud_spec_cap = fx_pow_safe(clamp(dot(cap_n, stud_h), 0.0, 1.0), 28.0) * 0.34;
    let stud_spec_rim = fx_pow_safe(clamp(dot(wall_n, stud_h), 0.0, 1.0), 18.0) * 0.52;
    let stud_spec = mix(stud_spec_cap, stud_spec_rim, is_wall) * bevel_strength;

    // Subtle top-left molded chamfer highlight ring on the stud top edge.
    let rim_ring = (1.0 - fx_sstep(0.0, 0.038 + aa, abs(r - cap_r))) * stud_mask;
    let rim_lit = clamp(dot(radial, light_xy) * 0.5 + 0.5, 0.0, 1.0);
    let stud_shade = mix(0.84 + 0.28 * stud_ndotl, 0.36 + 0.96 * stud_ndotl, is_wall)
        + ripple * 0.18
        + rim_ring * (rim_lit - 0.35) * 0.22;

    shade = mix(shade, stud_shade, stud_mask);
    spec = mix(spec, stud_spec + rim_ring * rim_lit * 0.16 * bevel_strength, stud_mask);

    // Sweeping plastic specular glint across bright/salient bricks during motion.
    let glint_boost = glint_wave * (0.30 + 0.70 * saliency) * (0.38 + 0.62 * (stud_mask + bevel_band * 0.5));
    spec = spec + glint_boost * 0.42;

    // 3. Combine diffuse ABS plastic + crisp white dielectric specular + recessed dark mortar.
    let spec_tint = mix(vec3<f32>(1.0, 0.99, 0.97), base_col + vec3<f32>(0.35), 0.18);
    let lit_brick = base_col * shade + spec_tint * spec;
    let mortar_col = base_col * 0.16 + vec3<f32>(0.012, 0.014, 0.018);

    let out_col = mix(mortar_col, lit_brick, inside_brick);
    return fx_soft_shoulder(out_col);
}
