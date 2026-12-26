// School 8 — Kernel 30: Nordic Fjord Mirror & Coastal Twilight (Nordic Fjord REWRITTEN)
// Fixed completely: zero floating grey box, aspect-invariant cliffs + serene mirror water.
fn k30_scene(p: vec2<f32>, horizon: f32, t: f32, sc: f32) -> vec3<f32> {
    let sky_t = clamp((horizon - p.y) / max(horizon + 0.5, 0.1), 0.0, 1.0);
    var col = rs_mix_oklab(K_C2, K_C0, rs_sstep(0.0, 1.0, sky_t));

    // Soft polar twilight glow along the horizon
    let hglow = exp(-abs(p.y - horizon) * 8.5) * exp(-abs(p.x) * 1.6);
    col = col + K_CA * hglow * K_P1.x;

    // Gentle high-altitude cirrus veil
    let cirrus = rs_fbm3(vec2<f32>(p.x * 1.4 * sc + t * 0.02, p.y * 4.2));
    col = col + K_C2 * rs_sstep(0.54, 0.88, cirrus) * (1.0 - sky_t) * 0.16;

    if (K_MODE == 0) {
        // Nordic Fjord: distant central glacial peak BEHIND flanking slate fjord walls!
        let ax = abs(p.x);
        let far_ridge = horizon - 0.04 - 0.13 * exp(-ax * ax * 3.8)
            - (rs_snoise(vec2<f32>(p.x * 2.2 * sc + 1.7, 3.1)) * 0.5 + 0.5) * 0.06;
        let far_mask = rs_aa_step(0.0, p.y - far_ridge);
        let far_col = rs_mix_oklab(K_C2, K_C1, 0.58);
        col = mix(col, far_col, clamp(far_mask * 0.82, 0.0, 0.90));

        // Flanking foreground fjord cliffs sweeping smoothly down into the channel (NO hard box!)
        let wall_rise = rs_sstep(0.16, 0.78, ax) * 0.44;
        let cliff_jag = (rs_ridge3(vec2<f32>(p.x * 1.8 * sc + 4.2, 0.9)) - 0.35) * 0.12 * rs_sstep(0.12, 0.45, ax);
        let cliff_edge = horizon - wall_rise - cliff_jag;
        let cliff_mask = rs_aa_step(0.0, p.y - cliff_edge);
        let rock_shade = 0.78 + 0.22 * rs_fbm3(vec2<f32>(p.x * 6.0 * sc, p.y * 8.0));
        col = mix(col, K_C1 * rock_shade, clamp(cliff_mask, 0.0, 1.0));
    } else {
        // Coastal Twilight: low distant headland silhouette on serene open sea
        let dx1 = (p.x - 0.32) * 2.8;
        let dx2 = (p.x + 0.42) * 2.2;
        let headland = horizon - 0.035 * exp(-(dx1 * dx1)) - 0.022 * exp(-(dx2 * dx2));
        let h_mask = rs_aa_step(0.0, p.y - headland);
        col = mix(col, K_C1 * 0.85, clamp(h_mask * 0.92, 0.0, 1.0));
    }
    return col;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord_aspect(uv);
    let horizon = K_P0.z; // e.g. 0.06 in centered y (-0.5..0.5)

    // Compute both above-horizon and mirrored-water colors unconditionally (uniform fwidth!)
    let upper = k30_scene(p, horizon, t, sc);

    let depth = max(p.y - horizon, 0.0);
    let rip1 = sin(p.x * 16.0 * sc + depth * 65.0 - t * 0.85) * 0.008;
    let rip2 = rs_snoise(vec2<f32>(p.x * 6.0 * sc + t * 0.10, depth * 28.0 - t * 0.22)) * 0.014;
    let refl_p = vec2<f32>(p.x + (rip1 + rip2) * (0.4 + depth * 2.2), horizon - depth * 0.92);
    var water = k30_scene(refl_p, horizon, t, sc) * (0.86 - depth * 0.55);

    // Subtle specular twilight shimmer trail on water surface
    let shimmer = exp(-abs(p.x) * 4.5) * rs_sstep(0.25, 0.95, 0.5 + 0.5 * sin(depth * 110.0 - t * 1.4 + rip2 * 30.0));
    water = water + K_CA * shimmer * 0.14 * min(inten, 1.5);
    water = rs_mix_oklab(water, K_C0 * 0.72, clamp(depth * 0.85, 0.0, 0.65));

    let water_mask = rs_aa_step(0.0, p.y - horizon);
    var col = mix(upper, water, water_mask);

    // Whisper-thin mist along the waterline
    let wline = exp(-abs(p.y - horizon) * 60.0) * 0.22;
    col = mix(col, K_C2, clamp(wline, 0.0, 0.35));
    col = rs_tonemap_aces(col * (0.96 + 0.12 * min(inten, 1.5)));

    return rs_finish(col, uv);
}
