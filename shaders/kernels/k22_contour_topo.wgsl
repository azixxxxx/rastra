// School 6 — Kernel 22: Swiss Topographic Contour Map (Alpine & Obsidian Topography)
// Calm, broad Swiss cartographic elevation curves over subtle directional hillshade.
fn k22_elev(p: vec2<f32>, t: f32) -> f32 {
    let q = rs_domain_warp(p * 0.58, t * 0.28, 0.26);
    let n1 = rs_snoise(q + vec2<f32>(t * 0.018, -t * 0.012)) * 0.5 + 0.5;
    let n2 = rs_fbm5(q * 1.65 - vec2<f32>(t * 0.010, t * 0.014) + vec2<f32>(3.4, -2.1));
    return n1 * 0.68 + n2 * 0.32;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.37;
    let p = rs_coord(uv) * (K_P0.y * sc);

    let eps = 0.010;
    let h = k22_elev(p, t);
    let hx = k22_elev(p + vec2<f32>(eps, 0.0), t);
    let hy = k22_elev(p + vec2<f32>(0.0, eps), t);
    let n = normalize(vec3<f32>((h - hx) / eps * 0.78, (h - hy) / eps * 0.78, 1.0));
    let ldir = normalize(vec3<f32>(-0.55, -0.48, 0.68));
    let hill = clamp(dot(n, ldir) * 0.5 + 0.5, 0.0, 1.0);
    let paper = rs_micro_detail(p, 18.0) * 0.012;

    // Subtle elevation tint + crisp cartographic hillshade
    var col = rs_mix_oklab(K_C0, K_C1, clamp(h * 0.60 + (hill - 0.5) * 0.38, 0.0, 1.0)) + vec3<f32>(paper);

    // Crisp fwidth-AA minor & index elevation contours
    let minor = rs_aa_grid(h * K_P0.z, 0.62);
    let major = rs_aa_grid(h * (K_P0.z * 0.25), 0.98);
    col = mix(col, K_C2, clamp(minor * 0.34 * inten, 0.0, 0.72));
    col = mix(col, K_C2, clamp(major * 0.76 * inten, 0.0, 0.90));

    // Summit / index accent contour highlight
    let summit = rs_aa_line(h - 0.64, 1.0);
    col = mix(col, K_CA, clamp(summit * K_P1.x * inten, 0.0, 0.90));

    // Faint cartographic coordinate grid
    let ticks = max(rs_aa_grid(p.x * 1.1, 0.48), rs_aa_grid(p.y * 1.1, 0.48));
    col = mix(col, K_C2, clamp(ticks * 0.11, 0.0, 0.22));

    return rs_finish(col, uv);
}
