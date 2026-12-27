// MIT - Rastra v2.3.0 FX Mode 57: `iso_extrude` (Isometric 3D Extruded Prism Mosaic)
// Crisp architectural 3D isometric column mosaic with back-to-front painter's occlusion,
// sleek low-profile quiet skies, bold silhouette extrusion (<= 10 taps), 12% bright headroom,
// 3 sculpted lit faces, perimeter hairlines on bright tops, and harmonic elevation waves.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell_px = clamp(
        ctx.res.x * ctx.scale / max(ctx.density * 0.70, 10.0),
        12.0 * ctx.px_scale,
        72.0 * ctx.px_scale
    );
    let wh = cell_px * 0.64;
    let hh = wh * 0.57735027;
    let inv_wh = 1.0 / max(wh, 1.0);
    let inv_hh = 1.0 / max(hh, 1.0);

    let px = ctx.uv * ctx.res;
    let lx = px.x * inv_wh;
    let ly = px.y * inv_hh;

    // Strictly bit-exact static when ctx.motion == 0.0.
    let has_motion = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_motion);
    let phase = fx_motion_phase(ctx.motion, ctx.speed);

    let height_gain = mix(0.72, 1.28, ctx.param_a);
    let bevel_gain = mix(0.65, 1.35, ctx.param_b);
    let sat_boost = 1.08 + 0.28 * ctx.param_c;

    // Architectural prism inset so all 3 isometric faces & valleys read crisply.
    let prism_r = 0.88;

    let rim_ang = -2.3561945 + select(0.0, sin(phase * 0.95) * 0.72 * m, has_motion);
    let rim_dir = vec2<f32>(cos(rim_ang), sin(rim_ang));

    // Deep architectural valley floor tinted subtly by local scene color.
    let valley_base = mix(
        vec3<f32>(0.016, 0.020, 0.032),
        ctx.rgb * 0.16 + vec3<f32>(0.012, 0.015, 0.026),
        ctx.color_mix
    );
    var acc_col = valley_base;

    // Tightened painter's pass: max column height <= 2.75 => s_off in [-1, 4] (6 rows, <= 9 typical / <= 12 worst-case taps).
    let s_base = i32(floor(ly));
    for (var s_off = -1; s_off <= 4; s_off = s_off + 1) {
        let s = s_base + s_off;
        let parity = f32(s & 1);
        let k_start = i32(floor((lx - parity) * 0.5)) * 2 + (s & 1);

        for (var k_idx = 0; k_idx < 2; k_idx = k_idx + 1) {
            let k = k_start + k_idx * 2;
            let dx = lx - f32(k);
            let px_horiz = (abs(dx) - prism_r) * wh;

            // Fast horizontal & vertical reject BEFORE texture sampling (`d_sil_px >= px_horiz >= 3.2` skips both AO and coverage).
            if (px_horiz >= 3.2) {
                continue;
            }
            let dy = ly - f32(s);
            if (dy < -3.9 || dy > 1.20) {
                continue;
            }

            let ci = f32((s + k) >> 1);
            let cj = f32((s - k) >> 1);
            let col_id = vec2<f32>(ci, cj);

            let base_px = vec2<f32>(f32(k) * wh, f32(s) * hh);
            let col_uv = clamp(base_px / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
            let src = fx_sample(col_uv);
            let lum_raw = clamp(fx_luma(src), 0.0, 1.0);

            let h_seed = fx_hash21(col_id + vec2<f32>(19.3, 47.7));
            let h_seed2 = fx_hash21(col_id + vec2<f32>(83.1, 11.9));

            // Sleek low floor (0.10) in dark quiet skies; bold 3D extrusion on bright silhouettes.
            let lum_curve = lum_raw * 0.70 + fx_pow_safe(lum_raw, 1.55) * 0.30;
            let base_h = (0.10 + lum_curve * 2.35) * height_gain + (h_seed - 0.5) * 0.09;

            var wave_h = 0.0;
            var rim_sweep = 0.0;
            if (has_motion) {
                let w1 = sin(phase * 1.85 - (col_uv.x * 5.4 + col_uv.y * 3.2) + h_seed * 0.72);
                let w2 = cos(phase * 1.22 + (col_uv.x * 2.6 - col_uv.y * 4.4) + lum_raw * 2.15);
                let wave = w1 * 0.68 + w2 * 0.32;
                wave_h = wave * (0.45 + 0.55 * lum_raw) * 0.68 * m;
                rim_sweep = fx_sstep(0.15, 0.95, 0.5 + 0.5 * w1) * (0.32 + 0.68 * lum_raw) * m;
            }
            let h = clamp(base_h + wave_h, 0.10, 2.75);

            // Exact pixel-space signed distance to the 6-sided isometric prism silhouette.
            let px_top = -(dy + h + prism_r - abs(dx)) * (wh * 0.5);
            let px_bot = (dy - (prism_r - abs(dx))) * (wh * 0.5);
            let d_sil_px = max(px_horiz, max(px_top, px_bot));

            if (d_sil_px > -0.7 && d_sil_px < 3.2) {
                let drop_ao = (1.0 - fx_sstep(0.0, 3.2, max(d_sil_px, 0.0))) * (0.28 * bevel_gain);
                acc_col = acc_col * (1.0 - drop_ao);
            }

            if (d_sil_px > 0.85) {
                continue;
            }

            // Adaptive exposure reserves 12% bright headroom so white wallpapers never clip flat.
            let exp_src = fx_adaptive_exposure(src, lum_raw);
            let lum = fx_luma(exp_src);

            let lab = fx_srgb_to_oklab(exp_src);
            let rich_rgb = fx_oklab_to_srgb(vec3<f32>(
                clamp(lab.x * 1.01 + 0.005, 0.0, 1.0),
                lab.y * sat_boost,
                lab.z * sat_boost
            ));
            let dark_mask = 1.0 - fx_sstep(0.02, 0.24, lum);
            let shadow_stone = vec3<f32>(0.055, 0.068, 0.108) * (0.90 + 0.20 * h_seed2);
            let lifted_rgb = mix(rich_rgb, max(rich_rgb, shadow_stone), dark_mask * 0.72);

            let mono_col = mix(shadow_stone, ctx.tint * (0.24 + 0.84 * lum), 0.74);
            let micro_var = 1.0 + (h_seed2 - 0.5) * (0.04 + 0.045 * ctx.param_c);
            let albedo = mix(mono_col, lifted_rgb, ctx.color_mix) * micro_var;

            // Face classification in pixel space.
            let y_ridge = -h + prism_r - abs(dx);
            let d_ridge_px = (dy - y_ridge) * (wh * 0.5);
            let d_center_px = dx * wh;

            let is_wall = fx_sstep(-0.55, 0.55, d_ridge_px);
            let is_right = fx_sstep(-0.55, 0.55, d_center_px);

            // --- Face 0: Sunlit Top Diamond (capped <= 1.12x + crisp hairline on bright tops) ---
            let top_local = vec2<f32>(dx, dy + h);
            let top_edge_px = (prism_r - (abs(top_local.x) + abs(top_local.y))) * (wh * 0.5);
            let top_grad = clamp(dot(top_local, rim_dir) * 0.50 + 0.5, 0.0, 1.0);
            let top_base = albedo * vec3<f32>(1.12, 1.11, 1.09) * (0.94 + 0.12 * top_grad);
            let top_bounce = vec3<f32>(0.024, 0.032, 0.052) * (0.35 + 0.65 * dark_mask);

            let bevel_w = clamp(1.25 * ctx.px_scale * bevel_gain, 0.85, 2.5);
            let top_rim_band = 1.0 - fx_sstep(0.0, bevel_w, max(top_edge_px, 0.0));
            let top_dir = fx_norm_safe(top_local, vec2<f32>(0.0, -1.0));
            let top_rim_lit = clamp(dot(top_dir, rim_dir) * 0.58 + 0.52, 0.16, 1.0);
            let ridge_bevel = 1.0 - fx_sstep(0.0, bevel_w * 1.1, abs(d_ridge_px));
            let spec_col = mix(albedo + vec3<f32>(0.32), vec3<f32>(0.96, 0.98, 1.0), 0.55);

            var top_col = top_base
                + top_bounce
                + spec_col * (top_rim_band * top_rim_lit * 0.22 * bevel_gain)
                + spec_col * (ridge_bevel * (0.14 + 0.10 * (1.0 - is_right)) * bevel_gain)
                + spec_col * (rim_sweep * (0.16 + 0.24 * top_rim_band));

            // Crisp 0.84x outer perimeter hairline on bright tops so white diamonds stay razor-distinct.
            let bright_top = fx_sstep(0.68, 0.88, lum_raw);
            let top_hairline = (1.0 - fx_sstep(0.0, 1.15 * ctx.px_scale, max(top_edge_px, 0.0))) * bright_top;
            top_col = top_col * (1.0 - top_hairline * 0.16);

            // --- Faces 1 & 2: Left Mid-Lit Wall & Right Cool Shaded Wall ---
            let wall_t = clamp((dy - y_ridge) / max(h, 0.05), 0.0, 1.0);
            let valley_ao = 1.0 - (0.40 * bevel_gain) * fx_sstep(0.14, 1.0, wall_t);
            let outer_crease = 1.0 - 0.18 * (1.0 - fx_sstep(0.0, bevel_w * 1.1, abs(px_horiz)));

            let left_col = albedo * vec3<f32>(0.76, 0.77, 0.81) * valley_ao * outer_crease
                + vec3<f32>(0.012, 0.016, 0.028) * dark_mask * valley_ao;
            let right_col = albedo * vec3<f32>(0.38, 0.43, 0.55) * valley_ao * outer_crease
                + vec3<f32>(0.008, 0.012, 0.024) * (0.30 + 0.70 * dark_mask) * valley_ao;

            var wall_col = mix(left_col, right_col, is_right);

            let center_bevel = 1.0 - fx_sstep(0.0, bevel_w * 0.95, abs(d_center_px));
            wall_col = wall_col + spec_col * (center_bevel * 0.15 * bevel_gain * (1.0 - 0.35 * wall_t));

            let wall_lip = (1.0 - fx_sstep(0.0, bevel_w * 1.1, max(d_ridge_px, 0.0))) * (1.0 - 0.48 * is_right);
            wall_col = wall_col + spec_col * (wall_lip * 0.11 * bevel_gain);

            let prism_col = mix(top_col, wall_col, is_wall);
            let cov = 1.0 - fx_sstep(-0.65, 0.65, d_sil_px);
            acc_col = mix(acc_col, prism_col, cov);
        }
    }

    return fx_soft_shoulder(clamp(acc_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
