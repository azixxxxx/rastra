// School 1 — Kernel 02: Sculptural Plaster & Satin Folds (Limestone Silk Wave / Obsidian Satin)
// Analytic-derivative heightfield for silky raking-light folds (zero 3x finite diff cost).
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.5;
    let p = rs_coord_aspect(uv) * (K_P0.y * sc) + (frame.pointer - vec2<f32>(0.5)) * 0.04;

    let a1 = p.x * 2.35 + p.y * 1.15 + t * 0.30;
    let w1 = sin(a1);
    let dw1_x = 2.35 * cos(a1);
    let dw1_y = 1.15 * cos(a1);

    let a2 = p.x * 1.45 - p.y * 2.65 - t * 0.22 + w1 * 0.72;
    let w2 = cos(a2);
    let dw2_x = -sin(a2) * (1.45 + 0.72 * dw1_x);
    let dw2_y = -sin(a2) * (-2.65 + 0.72 * dw1_y);

    let a3 = (p.x + p.y) * 3.6 + t * 0.16 + w2 * 0.48;
    let w3 = sin(a3);
    let dw3_x = cos(a3) * (3.6 + 0.48 * dw2_x);
    let dw3_y = cos(a3) * (3.6 + 0.48 * dw2_y);

    let h = w1 * 0.46 + w2 * 0.34 + w3 * 0.20;
    let dhx = dw1_x * 0.46 + dw2_x * 0.34 + dw3_x * 0.20;
    let dhy = dw1_y * 0.46 + dw2_y * 0.34 + dw3_y * 0.20;

    let relief = K_P0.z * (0.65 + 0.35 * min(inten, 1.6));
    let n = normalize(vec3<f32>(-dhx * relief, -dhy * relief, 1.0));
    let ldir = normalize(vec3<f32>(K_P1.z, K_P1.w, 0.68));
    let hdir = normalize(ldir + vec3<f32>(0.0, 0.0, 1.0));

    let diff = clamp(dot(n, ldir), 0.0, 1.0);
    let spec = rs_pow_safe(dot(n, hdir), K_P1.y);
    let rim = rs_pow_safe(1.0 - max(n.z, 0.0), 2.4);
    let ao = 0.76 + 0.24 * (h * 0.5 + 0.5);

    var col = rs_mix_oklab(K_C0, K_C1, clamp(diff * 0.86 + 0.14, 0.0, 1.0)) * ao;
    col = col + K_C2 * (spec * K_P0.w * inten + rim * 0.10 * inten);

    // Subtle crease warmth / specular fold contour (fwidth-safe)
    let crease = rs_sstep(0.64, 0.98, abs(h));
    col = mix(col, K_CA, clamp(crease * K_P1.x * min(inten, 1.5), 0.0, 0.35));

    if (K_MODE == 1) {
        // Obsidian satin: filmic tone curve preserves deep charcoal luster
        col = rs_tonemap_aces(col * 1.18);
    }

    return rs_finish(col, uv);
}
