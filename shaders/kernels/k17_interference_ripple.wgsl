// School 5 — Kernel 17: Liquid Interference Ripples (Cobalt Ripple / Mercury / Amber Oil)
// Exact analytic gradients (3x faster than finite-diff), min(res) aspect-safe wave centers.
fn k17_add_wave(p: vec2<f32>, c: vec2<f32>, freq: f32, spd: f32, decay: f32, weight: f32, t: f32) -> vec3<f32> {
    let dvec = p - c;
    let d = length(dvec);
    let inv_d = 1.0 / max(d, 1e-4);
    let env = exp(-d * decay) * weight;
    let ph = d * freq - t * spd;
    let s = sin(ph);
    let dh_dd = env * (freq * cos(ph) - decay * s);
    let grad = dvec * (inv_d * dh_dd);
    return vec3<f32>(s * env, grad.x, grad.y);
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.4;
    let p = rs_coord(uv) * (K_P0.y * sc);

    let c1 = vec2<f32>(-0.24 + 0.07 * sin(t * 0.21), 0.12 * cos(t * 0.17));
    let c2 = vec2<f32>(0.26 + 0.07 * cos(t * 0.19), -0.14 * sin(t * 0.15));
    let c3 = (frame.pointer - vec2<f32>(0.5)) * 0.7;

    let w1 = k17_add_wave(p, c1, 22.0, 1.45, 1.45, 1.0, t);
    let w2 = k17_add_wave(p, c2, 19.0, 1.25, 1.35, 1.0, t);
    let w3 = k17_add_wave(p, c3, 25.0, 1.65, 2.25, 0.48, t);

    let h = w1.x + w2.x + w3.x;
    let g = vec2<f32>(w1.y + w2.y + w3.y, w1.z + w2.z + w3.z);

    let slope = K_P0.z * (0.65 + 0.35 * min(inten, 1.6));
    let n = normalize(vec3<f32>(-g.x * slope, -g.y * slope, 1.0));
    let ldir = normalize(vec3<f32>(K_P1.z, K_P1.w, 0.72));
    let hdir = normalize(ldir + vec3<f32>(0.0, 0.0, 1.0));

    let diff = clamp(dot(n, ldir), 0.0, 1.0);
    let spec = rs_pow_safe(dot(n, hdir), K_P1.y);
    let fres = rs_pow_safe(1.0 - max(n.z, 0.0), 2.5);

    var col = rs_mix_oklab(K_C0, K_C1, clamp(diff * 0.78 + 0.16, 0.0, 1.0));
    if (K_MODE == 1) {
        // Liquid Mercury: crisp studio sky-to-horizon reflection mapping
        let refl_y = clamp(n.y * 0.65 + 0.5 + n.x * 0.25, 0.0, 1.0);
        let studio = rs_mix_oklab(K_C0, K_C2, rs_sstep(0.18, 0.85, refl_y));
        col = rs_mix_oklab(col, studio, 0.62) + K_CA * fres * 0.22 * inten;
    }

    col = col + K_C2 * (rs_sstep(0.40, 0.94, h * 0.5 + 0.5) * 0.20 + spec * K_P0.w) * min(inten, 1.6);
    col = col + K_CA * fres * K_P1.x * min(inten, 1.4);
    col = rs_tonemap_aces(col * 1.12);

    return rs_finish(col, uv);
}
