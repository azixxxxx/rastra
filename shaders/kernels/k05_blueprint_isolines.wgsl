// School 2 — Kernel 05: Blueprint Isolines & Orthographic Contours (Blueprint Flow lineage)
// Uniform-width fwidth-AA contour isolines over Swiss architectural drafting grids.
fn k05_field(p: vec2<f32>, t: f32) -> f32 {
    let s = frame.seed * 0.41;
    let a = sin(p.x * 1.55 + t * 0.24 + s) * cos(p.y * 1.38 - t * 0.18);
    let ctr = vec2<f32>(0.36 * sin(t * 0.15), 0.24 * cos(t * 0.12));
    let b = sin(length(p - ctr) * 3.6 - t * 0.32);
    if (K_MODE == 2) {
        let c = rs_snoise(p * 0.72 + vec2<f32>(t * 0.06, -t * 0.04));
        return a * 0.32 + b * 0.28 + c * 0.48;
    }
    return a * 0.65 + b * 0.35;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x;
    let p_unit = rs_coord(uv);
    let par = (frame.pointer - vec2<f32>(0.5)) * 0.04;
    let p = (p_unit + par) * (K_P0.y * sc);

    var col = K_C0;

    // Resolution-invariant fwidth-AA drafting grid (minor + major)
    let g_minor = max(rs_aa_grid(p.x * 4.0, 0.55), rs_aa_grid(p.y * 4.0, 0.55));
    let g_major = max(rs_aa_grid(p.x * 1.0, 0.80), rs_aa_grid(p.y * 1.0, 0.80));
    col = mix(col, K_C1, clamp(g_minor * 0.24, 0.0, 0.5));
    col = mix(col, K_C2, clamp(g_major * 0.22, 0.0, 0.5));

    // Uniform-width fwidth-AA contour isolines (never bloat at extrema!)
    let fval = k05_field(p, t);
    let iso_fine = rs_aa_grid(fval * K_P0.z, 0.72);
    let iso_bold = rs_aa_grid(fval * (K_P0.z * 0.5), 1.05);

    // Subtle elevation wash
    let wash = rs_sstep(-0.45, 0.65, fval) * K_P0.w;
    col = mix(col, K_C1, clamp(wash, 0.0, 0.22));
    col = mix(col, K_C2, clamp(iso_fine * 0.44 * inten, 0.0, 0.82));
    col = mix(col, K_C2, clamp(iso_bold * 0.72 * inten, 0.0, 0.94));

    // Registration crosshair at center (min(res) safe)
    let ch_x = rs_aa_line(p_unit.x, 0.75) * rs_sstep_inv(0.08, 0.085, abs(p_unit.y));
    let ch_y = rs_aa_line(p_unit.y, 0.75) * rs_sstep_inv(0.08, 0.085, abs(p_unit.x));
    col = mix(col, K_CA, clamp(max(ch_x, ch_y) * K_P1.x, 0.0, 0.85));

    // Optional architectural peak tick marker on topo mode
    if (K_MODE == 2) {
        let peak = rs_aa_line(fval - 0.58, 1.0);
        col = mix(col, K_CA, clamp(peak * 0.78 * inten, 0.0, 0.9));
    }

    return rs_finish(col, uv);
}
