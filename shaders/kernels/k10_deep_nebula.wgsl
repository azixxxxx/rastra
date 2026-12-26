// School 3 — Kernel 10: Deep Cosmic Nebula & Starlight Veil (Nebula / Magellanic / Supergiant)
// Sweeping low-frequency cosmic dust clouds + crisp pinpoint starlight parallax.
fn k10_stars(p: vec2<f32>, density: f32, t: f32, seed_off: f32) -> f32 {
    let g = p * density;
    let cid = floor(g);
    let f = fract(g) - vec2<f32>(0.5);
    let h = rs_hash22(cid + vec2<f32>(seed_off, 19.3));
    let jitter = (h - vec2<f32>(0.5)) * 0.64;
    let d = length(f - jitter);
    let present = step(0.972, rs_hash12(cid + vec2<f32>(seed_off * 1.7, 7.1)));
    let twinkle = 0.68 + 0.32 * sin(t * (1.2 + h.x * 1.8) + h.y * RS_TAU);
    let core = exp(-d * (22.0 + 14.0 * h.y));
    return present * core * twinkle;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.61;
    let p_unit = rs_coord(uv);
    let p_rot = rs_rot2(K_P0.w) * p_unit;
    let p = p_rot * (K_P0.y * sc) + (frame.pointer - vec2<f32>(0.5)) * 0.04;

    let drift = vec2<f32>(t * 0.032, -t * 0.020);
    let q = vec2<f32>(
        rs_fbm4(p * 0.72 + drift),
        rs_fbm3(p * 0.72 - drift + vec2<f32>(3.1, 1.7))
    );
    let f = rs_fbm4(p * 0.85 + q * K_P0.z + vec2<f32>(0.0, t * 0.015));
    let dust = rs_sstep(0.28, 0.86, f);

    var core = exp(-length(p_rot * vec2<f32>(0.90, 1.35)) * 1.65);
    if (K_MODE == 1) {
        // Diagonal sweeping galactic dust bridge (Magellanic Indigo)
        core = exp(-abs(p_rot.y + 0.14 * sin(p_rot.x * 2.2 + t * 0.07)) * 3.8);
    }

    var col = rs_mix_oklab(K_C0, K_C1, dust * 0.92);
    col = col + K_C2 * rs_pow_safe(f, 2.25) * 0.56 * inten;
    col = col + K_CA * rs_sstep(0.40, 0.84, q.x) * core * K_P1.x * inten;

    // Fine pinpoint starfield parallax layers (never clunky squares!)
    let st1 = k10_stars(p_unit + vec2<f32>(t * 0.0025, 0.0), K_P1.y, t, 1.0);
    let st2 = k10_stars(p_unit * 1.45 - vec2<f32>(t * 0.0014, t * 0.0008), K_P1.y * 0.9, t * 0.8, 41.0);
    let star_col = mix(vec3<f32>(0.92, 0.95, 1.0), K_CA + vec3<f32>(0.25), 0.18);
    col = col + star_col * (st1 * 0.95 + st2 * 0.52) * clamp(0.45 + 0.55 * inten, 0.25, 1.35);

    col = col * (0.80 + 0.20 * rs_vignette(uv, 0.38, 1.25));
    col = rs_tonemap_aces(col * 1.18);

    return rs_finish(col, uv);
}
