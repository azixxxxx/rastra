// MIT - Rastra v2.4.0 FX Mode 57: `iso_extrude` (Crisp Architectural 3D Isometric Prism Mosaic)
// Tightened high-definition prism pitch (~42% finer default), pure obsidian dark valleys
// (zero slate-gray sky lift), crisp 0.9px beveled silhouettes, full bright highlight headroom,
// and exact UI slider mapping (HEIGHT / GRID / LIGHT).
// Tap budget: 0 prelude (`ctx.rgb`/`ctx.luma` unused) + <= 8 painter's column taps + <= 2 post-loop chroma taps = <= 10 total at ALL chroma values!

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let pxs = max(1.0, ctx.px_scale);
    // UI sliders: param_a = HEIGHT, param_b = GRID, param_c = LIGHT.
    let grid_cols = clamp(
        mix(52.0, 108.0, ctx.param_b) * (ctx.density / 64.0) / clamp(ctx.scale, 0.55, 1.8),
        30.0,
        148.0
    );
    let cell_px = clamp(ctx.res.x / grid_cols, 8.5 * pxs, 34.0 * pxs);
    let wh = cell_px * 0.64;
    let hh = wh * 0.57735027;
    let inv_wh = 1.0 / max(wh, 1.0);
    let inv_hh = 1.0 / max(hh, 1.0);

    let px = ctx.uv * ctx.res;
    let lx = px.x * inv_wh;
    let ly = px.y * inv_hh;

    let has_m = ctx.motion > 0.0001;
    let m = select(0.0, ctx.motion, has_m);
    let phase = select(0.0, fx_motion_phase(ctx.motion, ctx.speed), has_m);

    let height_gain = mix(0.58, 1.32, ctx.param_a);
    let light_ang = -2.28 + (ctx.param_c - 0.5) * 1.40 + select(0.0, sin(phase * 0.95) * 0.65 * m, has_m);
    let rim_dir = vec2<f32>(cos(light_ang), sin(light_ang));
    let light_gain = mix(0.72, 1.32, ctx.param_c);
    let bevel_gain = mix(0.75, 1.28, ctx.param_c);
    let sat_boost = 1.12 + 0.22 * ctx.param_c;

    let prism_r = 0.89;

    // Deep obsidian valley floor (never washes out dark scenes).
    var acc_col = vec3<f32>(0.010, 0.013, 0.022);
    var win_uv = ctx.uv;
    var win_luma = 0.0;
    var win_hit = false;

    // 4-row back-to-front painter's pass (`h <= 2.10` => covers all overlapping prisms within <= 8 taps).
    let s_base = i32(floor(ly));
    for (var s_off = 0; s_off <= 3; s_off = s_off + 1) {
        let s = s_base + s_off;
        let parity = f32(s & 1);
        let k_start = i32(floor((lx - parity) * 0.5)) * 2 + (s & 1);

        for (var k_idx = 0; k_idx < 2; k_idx = k_idx + 1) {
            let k = k_start + k_idx * 2;
            let dx = lx - f32(k);
            let px_horiz = (abs(dx) - prism_r) * wh;

            // Horizontal pre-reject BEFORE texture fetch.
            if (px_horiz >= 2.6 * pxs) {
                continue;
            }
            let dy = ly - f32(s);

            let ci = f32((s + k) >> 1);
            let cj = f32((s - k) >> 1);
            let col_id = vec2<f32>(ci, cj);

            let base_px = vec2<f32>(f32(k) * wh, f32(s) * hh);
            let col_uv = clamp(base_px / ctx.res, vec2<f32>(0.0), vec2<f32>(1.0));
            let src = fx_sample(col_uv);
            let lum_raw = clamp(fx_luma(src), 0.0, 1.0);
            let max_raw = max(src.r, max(src.g, src.b));
            let drive_raw = max(lum_raw, 0.78 * max_raw);

            let h_seed = fx_hash21(col_id + vec2<f32>(19.3, 47.7));
            let h_seed2 = fx_hash21(col_id + vec2<f32>(83.1, 11.9));

            // Flat obsidian ground on dark voids (0.06); bold architectural extrusion on illuminated structures.
            let lum_curve = drive_raw * 0.68 + fx_pow_safe(drive_raw, 1.45) * 0.32;
            let base_h = (0.06 + lum_curve * 1.88) * height_gain + (h_seed - 0.5) * 0.05 * fx_sstep(0.04, 0.18, drive_raw);

            var wave_h = 0.0;
            var rim_sweep = 0.0;
            if (has_m) {
                let w1 = sin(phase * 1.85 - (col_uv.x * 5.4 + col_uv.y * 3.2) + h_seed * 0.72);
                let w2 = cos(phase * 1.22 + (col_uv.x * 2.6 - col_uv.y * 4.4) + drive_raw * 2.15);
                let wave = w1 * 0.68 + w2 * 0.32;
                wave_h = wave * (0.35 + 0.65 * drive_raw) * 0.58 * m;
                rim_sweep = fx_sstep(0.15, 0.95, 0.5 + 0.5 * w1) * (0.28 + 0.72 * drive_raw) * m;
            }
            let h = clamp(base_h + wave_h, 0.06, 2.10);

            let px_top = -(dy + h + prism_r - abs(dx)) * (wh * 0.5);
            let px_bot = (dy - (prism_r - abs(dx))) * (wh * 0.5);
            let d_sil_px = max(px_horiz, max(px_top, px_bot));

            if (d_sil_px > -0.6 && d_sil_px < 2.6 * pxs) {
                let drop_ao = (1.0 - fx_sstep(0.0, 2.6 * pxs, max(d_sil_px, 0.0))) * (0.30 * bevel_gain);
                acc_col = acc_col * (1.0 - drop_ao);
            }

            if (d_sil_px > 0.70) {
                continue;
            }

            // Preserve pure dark blacks (no gray stone wash) & crisp sunlit whites (no 12% dim!).
            let dark_guard = fx_sstep(0.035, 0.16, drive_raw);
            let lab = fx_srgb_to_oklab(src);
            let rich_rgb = fx_oklab_to_srgb(vec3<f32>(
                clamp(lab.x * (1.0 + 0.04 * dark_guard), 0.0, 1.0),
                lab.y * mix(1.0, sat_boost, dark_guard),
                lab.z * mix(1.0, sat_boost, dark_guard)
            ));
            let mono_col = ctx.tint * (0.04 + 0.96 * lum_raw);
            let micro_var = 1.0 + (h_seed2 - 0.5) * (0.035 * dark_guard);
            let albedo = mix(mono_col, rich_rgb, ctx.color_mix) * micro_var;

            // Face classification in pixel space (crisp 0.8px transitions).
            let y_ridge = -h + prism_r - abs(dx);
            let d_ridge_px = (dy - y_ridge) * (wh * 0.5);
            let d_center_px = dx * wh;

            let is_wall = fx_sstep(-0.45, 0.45, d_ridge_px);
            let is_right = fx_sstep(-0.45, 0.45, d_center_px);

            // --- Face 0: Crisp Sunlit Top Diamond ---
            let top_local = vec2<f32>(dx, dy + h);
            let top_edge_px = (prism_r - (abs(top_local.x) + abs(top_local.y))) * (wh * 0.5);
            let top_grad = clamp(dot(top_local, rim_dir) * 0.48 + 0.5, 0.0, 1.0);
            let top_gain = mix(1.04, 1.12, light_gain * 0.5);
            let top_base = albedo * vec3<f32>(top_gain, top_gain * 0.995, top_gain * 0.985) * (0.95 + 0.10 * top_grad);

            let bevel_w = clamp(0.95 * pxs * bevel_gain, 0.70, 1.9 * pxs);
            let top_rim_band = 1.0 - fx_sstep(0.0, bevel_w, max(top_edge_px, 0.0));
            let top_dir = fx_norm_safe(top_local, vec2<f32>(0.0, -1.0));
            let top_rim_lit = clamp(dot(top_dir, rim_dir) * 0.58 + 0.50, 0.14, 1.0);
            let ridge_bevel = 1.0 - fx_sstep(0.0, bevel_w, abs(d_ridge_px));
            let spec_col = mix(albedo + vec3<f32>(0.28), vec3<f32>(0.97, 0.99, 1.0), 0.52);

            let hi_top = fx_sstep(0.68, 0.90, lum_raw);
            var top_col = top_base
                + spec_col * (top_rim_band * top_rim_lit * 0.24 * light_gain * dark_guard * (1.0 - hi_top * 0.75))
                + spec_col * (ridge_bevel * (0.16 + 0.10 * (1.0 - is_right)) * light_gain * dark_guard * (1.0 - hi_top * 0.75))
                + spec_col * (rim_sweep * (0.14 + 0.22 * top_rim_band) * dark_guard);

            // Subtle architectural perimeter keyline on bright tops so bright prisms read crisply without muddying sky.
            let top_hairline = (1.0 - fx_sstep(0.0, 0.95 * pxs, max(top_edge_px, 0.0))) * hi_top;
            top_col = top_col * (1.0 - top_hairline * 0.14);

            // --- Faces 1 & 2: Left Warm-Mid Wall & Right Deep-Cool Shaded Wall ---
            let wall_t = clamp((dy - y_ridge) / max(h, 0.05), 0.0, 1.0);
            let valley_ao = 1.0 - (0.36 * bevel_gain) * fx_sstep(0.14, 1.0, wall_t);
            let outer_crease = 1.0 - 0.22 * (1.0 - fx_sstep(0.0, bevel_w, abs(px_horiz)));

            let left_col = albedo * vec3<f32>(0.76, 0.77, 0.81) * valley_ao * outer_crease;
            let right_col = albedo * vec3<f32>(0.36, 0.42, 0.54) * valley_ao * outer_crease;
            var wall_col = mix(left_col, right_col, is_right);

            let center_bevel = 1.0 - fx_sstep(0.0, bevel_w * 0.90, abs(d_center_px));
            wall_col = wall_col + spec_col * (center_bevel * 0.18 * light_gain * dark_guard * (1.0 - 0.35 * wall_t));

            let wall_lip = (1.0 - fx_sstep(0.0, bevel_w, max(d_ridge_px, 0.0))) * (1.0 - 0.50 * is_right);
            wall_col = wall_col + spec_col * (wall_lip * 0.12 * light_gain * dark_guard);

            let prism_col = mix(top_col, wall_col, is_wall);
            let cov = 1.0 - fx_sstep(-0.50, 0.50, d_sil_px);
            acc_col = mix(acc_col, prism_col, cov);
            if (cov > 0.5) {
                win_uv = col_uv;
                win_luma = lum_raw;
                win_hit = true;
            }
        }
    }

    // Bounded post-loop chromatic dispersion on winning prism (+2 taps max => <= 10 taps total at ANY chroma!).
    if (ctx.chroma > 0.0001 && win_hit) {
        let ch_off = (win_uv - vec2<f32>(0.5, 0.5)) * (0.025 * ctx.chroma);
        let cr = fx_sample(win_uv + ch_off).r;
        let cb = fx_sample(win_uv - ch_off).b;
        let shade_gain = clamp(fx_luma(acc_col) / max(win_luma, 0.05), 0.25, 1.35);
        let disp_col = vec3<f32>(
            clamp(cr * shade_gain, 0.0, 1.0),
            acc_col.g,
            clamp(cb * shade_gain, 0.0, 1.0)
        );
        acc_col = mix(acc_col, disp_col, clamp(ctx.chroma, 0.0, 1.0) * 0.72);
    }

    return fx_soft_shoulder(clamp(acc_col, vec3<f32>(0.0), vec3<f32>(1.0)));
}
