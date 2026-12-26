// School 6 — Kernel 24: Slot Canyon Relief & Glacial Moraine
// Smooth wind-carved sandstone ribs or sweeping aerial alpine watersheds in raking light.
fn k24_height(p: vec2<f32>, t: f32) -> f32 {
    let q = rs_rot2(K_P0.w) * p;
    let w = rs_snoise(q * 0.65 + vec2<f32>(t * 0.035, -t * 0.02)) * 0.55;
    if (K_MODE == 1) {
        // Glacial Moraine: broad sweeping sculpted alpine mountain watersheds
        let qm = q * 0.58;
        let r1 = 1.0 - abs(rs_snoise(qm + vec2<f32>(w * 0.35, t * 0.018)));
        let r2 = 1.0 - abs(rs_snoise(qm * 1.95 - vec2<f32>(t * 0.012, -2.3)));
        return r1 * r1 * 0.68 + r2 * r2 * 0.32;
    }
    // Slot Canyon Shadows: sweeping carved rock ribs
    let ribs = sin((q.x * 3.4 + w * 2.2) + cos(q.y * 1.7 + w) * 0.72) * 0.5 + 0.5;
    let fine = rs_fbm3(vec2<f32>(q.x * 1.8 + w, q.y * 0.9));
    return ribs * 0.72 + fine * 0.28;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.27;
    let p = rs_coord_aspect(uv) * (K_P0.y * sc);

    let eps = 0.028;
    let h = k24_height(p, t);
    let hx = k24_height(p + vec2<f32>(eps, 0.0), t);
    let hy = k24_height(p + vec2<f32>(0.0, eps), t);

    let n = normalize(vec3<f32>((h - hx) / eps * K_P0.z, (h - hy) / eps * K_P0.z, 1.0));
    let sun_ang = 0.22 * sin(t * 0.14);
    let ldir = normalize(vec3<f32>(K_P1.z + sun_ang, K_P1.w, 0.68));
    let diff = clamp(dot(n, ldir), 0.0, 1.0);
    let rim = rs_pow_safe(1.0 - max(n.z, 0.0), 2.2);

    // Sweeping canyon sunbeam / alpine valley haze band
    let beam = exp(-abs(p.x * 0.52 - p.y * 0.32 - 0.18 * sin(t * 0.12)) * 2.2);

    var col = rs_mix_oklab(K_C0, K_C1, clamp(diff * 0.82 + 0.15, 0.0, 1.0));
    col = rs_mix_oklab(col, K_C2, clamp(rs_sstep(0.56, 0.96, diff) * (0.45 + 0.45 * beam) * inten, 0.0, 0.86));
    col = col + K_CA * (beam * diff * K_P1.x + rim * 0.08) * min(inten, 1.45);

    return rs_finish(col, uv);
}
