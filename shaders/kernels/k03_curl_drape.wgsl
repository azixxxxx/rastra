// School 1 — Kernel 03: Curl-Warped Silk Drape (Alabaster / Celadon / Velvet Twilight)
// Broad, serene sculptural S-curve silk billows catching soft museum gallery light.
fn k03_fold(p: vec2<f32>, t: f32) -> f32 {
    let w = rs_curl(p * 0.42 + vec2<f32>(t * 0.06, -t * 0.04));
    let q = p + w * K_P0.w;
    let s1 = sin(q.x * 1.65 + q.y * 1.15 + t * 0.14);
    let s2 = cos(q.x * 0.95 - q.y * 1.85 - t * 0.11 + s1 * 0.65);
    let soft_n = rs_snoise(q * 0.72 + vec2<f32>(t * 0.04, -t * 0.03));
    return s1 * 0.46 + s2 * 0.34 + soft_n * 0.20;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.43;
    let p = rs_coord_aspect(uv) * (K_P0.y * sc);

    let eps = 0.030;
    let h = k03_fold(p, t);
    let hx = k03_fold(p + vec2<f32>(eps, 0.0), t);
    let hy = k03_fold(p + vec2<f32>(0.0, eps), t);
    let grad = vec2<f32>(hx - h, hy - h) / eps;

    let n = normalize(vec3<f32>(-grad.x * K_P0.z, -grad.y * K_P0.z, 1.0));
    let ldir = normalize(vec3<f32>(K_P1.z, K_P1.w, 0.64));
    let hdir = normalize(ldir + vec3<f32>(0.0, 0.0, 1.0));

    let diff = clamp(dot(n, ldir) * 0.62 + 0.38, 0.0, 1.0);
    let spec = rs_pow_safe(dot(n, hdir), K_P1.y);
    let fres = rs_pow_safe(1.0 - max(n.z, 0.0), 2.4);
    let ao = 0.80 + 0.20 * (h * 0.5 + 0.5);

    var col = rs_mix_oklab(K_C0, K_C1, diff) * ao;
    col = rs_mix_oklab(col, K_C2, clamp(spec * 0.48 * inten + fres * 0.16, 0.0, 0.78));
    col = col + K_CA * clamp(fres * (0.45 + 0.55 * (h * 0.5 + 0.5)) * K_P1.x * inten, 0.0, 0.32);

    if (K_MODE == 1) {
        col = rs_tonemap_aces(col * 1.15);
    }

    return rs_finish(col, uv);
}
