// School 10 — Kernel 39: Calm Coral Currents, Tidepool Eddies & Deep Drift Spores
// Broad, silky laminar curl-advected fluid ribbons with optional sparse glowing spores.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.37;
    let p_unit = rs_coord(uv);
    let p = p_unit * (K_P0.y * sc);

    // Smooth low-frequency divergence-free curl advection (silky laminar flow, zero noisy static!)
    let v1 = rs_curl(p * 0.45 + vec2<f32>(t * 0.045, -t * 0.032));
    let q = p + v1 * K_P0.w;
    let f1 = rs_snoise(q * 0.72 + vec2<f32>(t * 0.028, -t * 0.018)) * 0.5 + 0.5;
    let f2 = rs_snoise(q * 1.38 - vec2<f32>(t * 0.022, t * 0.016) + v1 * 0.35) * 0.5 + 0.5;
    let flow = f1 * 0.68 + f2 * 0.32;

    var col = rs_mix_oklab(K_C0, K_C1, clamp(flow, 0.0, 1.0));
    col = rs_mix_oklab(col, K_C2, clamp(rs_sstep(0.46, 0.88, flow) * 0.62 * min(inten, 1.4), 0.0, 0.84));

    // Broad smooth laminar flow ribbon accents (softly blended, never noisy!)
    let ribbon = sin((q.x * 1.8 + q.y * 1.2 + flow * 2.8) * RS_PI) * 0.5 + 0.5;
    let silk_band = rs_sstep(0.68, 0.96, ribbon);
    col = rs_mix_oklab(col, K_CA, clamp(silk_band * K_P1.x * min(inten, 1.4), 0.0, 0.55));

    // Mode 1: Deep Drift Spores — sparse serene bokeh-like bioluminescent motes
    if (K_MODE == 1) {
        for (var l = 0; l < 2; l = l + 1) {
            let fl = f32(l);
            let sg = (p_unit + v1 * 0.05 + vec2<f32>(t * (0.008 + fl * 0.004), -t * 0.005)) * (7.0 + fl * 5.0) * sc;
            let scell = floor(sg);
            let sf = fract(sg) - vec2<f32>(0.5);
            let sh = rs_hash22(scell + vec2<f32>(11.3 + fl * 17.0, 27.9));
            let sd = length(sf - (sh - vec2<f32>(0.5)) * 0.58);
            let vis = step(0.84, rs_hash12(scell + vec2<f32>(5.7 + fl * 13.0, 3.1)));
            let pulse = 0.52 + 0.48 * sin(t * 0.85 + sh.x * RS_TAU);
            let halo = exp(-sd * (7.5 + fl * 4.5)) * vis * pulse;
            let core = exp(-sd * (22.0 + fl * 8.0)) * vis * pulse;
            col = col + K_CA * (halo * 0.55 + core * 0.70) * (1.0 - fl * 0.25) * min(inten, 1.5);
        }
        col = rs_tonemap_aces(col * 1.15);
    }

    col = col * (0.86 + 0.14 * rs_vignette(uv, 0.34, 1.25));
    return rs_finish(col, uv);
}
