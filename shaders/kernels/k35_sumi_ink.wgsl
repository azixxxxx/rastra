// School 9 — Kernel 35: Sumi-e Ink Wash & Archival Washi Fiber (Zen Ink / Washi Wash)
// Serene flowing sumi-e ink cloud diffusing across handmade Japanese washi paper + red hanko seal.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.6;
    let p_unit = rs_coord(uv);
    let p = p_unit * (K_P0.y * sc) + (frame.pointer - vec2<f32>(0.5)) * 0.03;

    // Band-limited handmade washi paper fiber texture
    let fiber_aa = clamp(1.0 - fwidth(p_unit.x * 80.0) * 0.20, 0.0, 1.0);
    let fiber1 = (rs_vnoise(p_unit * vec2<f32>(24.0, 96.0)) - 0.5) * 0.020 * fiber_aa;
    let fiber2 = (rs_vnoise(p_unit * vec2<f32>(92.0, 22.0)) - 0.5) * 0.015 * fiber_aa;
    let paper = K_C0 + vec3<f32>(fiber1 + fiber2);

    // Broad organic ink diffusion clouds with soft capillary pigment margins
    let w1 = rs_fbm4(p * 0.95 + vec2<f32>(t * 0.032, -t * 0.020));
    let w2 = rs_fbm3(p * 1.65 + vec2<f32>(w1 * 1.15, -w1 * 0.85) + vec2<f32>(t * 0.016));

    let e1 = length((p - vec2<f32>(-0.22, -0.04)) * vec2<f32>(0.78, 1.18)) - w1 * 0.44;
    let e2 = length((p - vec2<f32>(0.26, 0.12)) * vec2<f32>(0.92, 1.15)) - w2 * 0.38;
    let bloom1 = rs_sstep_inv(0.14, 0.58, e1);
    let bloom2 = rs_sstep_inv(0.12, 0.52, e2);

    let raw_ink = (bloom1 * 0.72 + bloom2 * 0.54) * (0.48 + 0.56 * w2);
    let ink_density = clamp(raw_ink * K_P0.z * min(inten, 1.5), 0.0, 0.88);

    // Delicate feathered watercolor/sumi-e drying contour ring
    let edge_ring = exp(-abs(ink_density - 0.30) * 26.0) * 0.14 * rs_sstep(0.06, 0.22, ink_density);
    let ink_col = rs_mix_oklab(K_C2, K_C1, clamp(ink_density * 1.10, 0.0, 1.0));
    var col = rs_mix_oklab(paper, ink_col, clamp(ink_density + edge_ring, 0.0, 0.92));

    // Crisp fwidth-AA Japanese red hanko artist seal in Mode 0 (Zen Ink)
    if (K_MODE == 0) {
        let res = rs_res();
        let aspect = res.x / res.y;
        let seal_ctr = vec2<f32>(0.5 * aspect - 0.14, 0.36);
        let sp = rs_coord_aspect(uv) - seal_ctr;
        let sd_seal = rs_sd_box(sp, vec2<f32>(0.026, 0.026));
        let sd_inner = rs_sd_box(sp, vec2<f32>(0.017, 0.017));
        let seal_fill = rs_aa_fill(sd_seal);
        let seal_cut = rs_aa_line(sd_inner, 0.75);
        let seal_m = clamp(seal_fill - seal_cut * 0.45, 0.0, 1.0);
        col = mix(col, K_CA, seal_m * 0.86);
    }

    return rs_finish(col, uv);
}
