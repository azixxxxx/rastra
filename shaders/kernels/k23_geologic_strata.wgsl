// School 6 — Kernel 23: Sculpted Geological Strata (Basalt Strata / Sediment Canyon)
// Clean layered sedimentary rock bands with raking relief lighting and fine mineral seams.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.41;
    let p = rs_coord_aspect(uv) * sc;

    // Gentle tectonic folding via smooth simplex noise
    let fold1 = rs_snoise(vec2<f32>(p.x * 1.15 + t * 0.035, p.y * 0.55)) * 0.12;
    let fold2 = rs_fbm3(vec2<f32>(p.x * 2.1 - t * 0.02, p.y * 1.6)) * 0.075;
    let y_strata = (p.y + fold1 + fold2) * K_P0.y;

    let layer_id = floor(y_strata);
    let layer_f = fract(y_strata);
    let h_layer = rs_hash12(vec2<f32>(layer_id, 3.7));
    let h_tone = rs_hash12(vec2<f32>(layer_id, 17.3));

    // Smooth per-stratum mineral palette blend
    var col = rs_mix_oklab(K_C0, K_C1, clamp(h_layer * 0.78 + 0.10, 0.0, 1.0));
    col = rs_mix_oklab(col, K_C2, clamp(rs_sstep(0.55, 0.95, h_tone) * 0.45, 0.0, 0.55));

    // Directional raking light across curved layer bevels
    let bevel = sin(layer_f * RS_PI);
    let micro = (rs_snoise(vec2<f32>(p.x * 14.0, y_strata * 1.8)) * 0.5 + 0.5) * 0.07;
    col = col * (0.84 + 0.22 * bevel + micro * min(inten, 1.5));

    // Crisp fwidth-AA dark bedding seam (CORRECT polarity — strictly on layer boundary!)
    let seam = rs_aa_grid(y_strata, 0.85);
    col = mix(col, K_C0 * 0.45, clamp(seam * 0.58, 0.0, 0.75));

    // Rare thin mineral vein accent (copper / sandstone ochre / quartz)
    let vein_layer = step(0.82, h_tone);
    let vein_line = rs_aa_line(layer_f - 0.5, 0.85);
    col = mix(col, K_CA, clamp(vein_layer * vein_line * K_P1.x * min(inten, 1.5), 0.0, 0.82));

    return rs_finish(col, uv);
}
