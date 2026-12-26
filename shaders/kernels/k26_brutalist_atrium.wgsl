// School 7 — Kernel 26: Brutalist Concrete Atrium & Limestone Colonnade (Monolith Shaft lineage)
// Crisp formwork seams, angled architectural daylight shaft, smooth volumetric dust (no blocky blobs).
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p_unit = rs_coord(uv);
    let p = p_unit * sc + (frame.pointer - vec2<f32>(0.5)) * 0.04;

    // Matte board-formed concrete / honed limestone wall texture
    let grain = rs_fbm3(p * 10.5) * 0.65 + (rs_vnoise(p * 26.0) * 0.35);
    var col = rs_mix_oklab(K_C0, K_C1, clamp(0.54 - p_unit.y * 0.65, 0.0, 1.0));
    col = col + vec3<f32>((grain - 0.5) * 0.036);

    // Crisp fwidth-AA architectural formwork joint seams & tie-rod dots
    let seam_x = rs_aa_grid(p.x * 2.0, 0.68);
    let seam_y = rs_aa_grid(p.y * 1.5, 0.68);
    let seam_mul = select(0.76, 0.90, K_MODE == 1);
    col = mix(col, col * seam_mul, clamp(max(seam_x, seam_y) * 0.85, 0.0, 0.85));

    // Drifting angled architectural daylight shaft (aspect-invariant framing!)
    let beam_angle = K_P0.w + 0.065 * sin(t * 0.14);
    let rot = rs_rot2(beam_angle) * p;
    let beam_ctr = 0.10 * sin(t * 0.11);

    if (K_MODE == 1) {
        // Limestone Colonnade: sunlit gallery bays casting crisp rhythmic diagonal shadows
        let bay = sin((rot.x - beam_ctr) * 9.0);
        let sunlit = rs_sstep(-0.18, 0.24, bay);
        let penumbra = exp(-abs(bay) * 4.5) * 0.14;
        col = rs_mix_oklab(col * 0.82, K_C2, clamp(sunlit * 0.52 * min(inten, 1.4), 0.0, 0.72));
        col = col + K_CA * penumbra * K_P1.x * inten;
    } else {
        // Brutalist Monolith Shaft: single diagonal atrium beam + subtle vertical wall reveals
        let half_w = 0.16 + 0.08 * uv.y;
        let dx = abs(rot.x - beam_ctr);
        let shaft = rs_sstep_inv(half_w - 0.025, half_w + 0.085, dx);
        let core = exp(-dx * 5.2);

        // Smooth multi-octave volumetric dust haze (fixes blocky single-oct dust!)
        let dust = rs_fbm3(vec2<f32>(rot.x * 6.5, rot.y * 3.8 - t * 0.16));
        let haze = 0.78 + 0.22 * rs_sstep(0.28, 0.85, dust);

        let reveal = rs_sstep(-0.34, -0.32, p_unit.x) * rs_sstep_inv(0.32, 0.34, p_unit.x);
        col = col + K_C2 * (shaft * 0.42 + core * 0.36) * haze * min(inten, 1.45);
        col = col + K_CA * rs_pow_safe(core * (1.0 - uv.y), 1.8) * K_P1.x * min(inten, 1.5);
        col = col * (0.72 + 0.28 * reveal);

        let mono_edge = rs_aa_line(abs(p_unit.x) - 0.33, 0.90);
        col = mix(col, K_C2 * 0.65, clamp(mono_edge * 0.38, 0.0, 0.55));
        col = rs_tonemap_aces(col * 1.08);
    }

    return rs_finish(col, uv);
}
