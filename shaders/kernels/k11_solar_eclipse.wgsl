// School 3 — Kernel 11: Solar Corona & Lunar Penumbra (Solar Corona lineage)
// Eclipse-lit architectural halo with guarded atan2, smooth ACES rolloff, and orbital ring.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.5;
    let p = rs_coord(uv) * sc + (frame.pointer - vec2<f32>(0.5)) * 0.03;

    let r = length(p);
    let ang = rs_atan2_safe(p.y, p.x);
    let radius = K_P0.y;

    let cs = vec2<f32>(cos(ang), sin(ang));
    let rays1 = rs_snoise(cs * 3.2 + vec2<f32>(t * 0.12, -t * 0.09)) * 0.5 + 0.5;
    let rays2 = rs_snoise(cs * 6.5 - vec2<f32>(t * 0.18, r * 3.4)) * 0.5 + 0.5;
    let rays = rays1 * 0.65 + rays2 * 0.35;

    let out_r = max(r - radius, 0.0);
    let corona = exp(-out_r * (K_P0.z - rays * 1.75)) * rs_sstep(radius - 0.012, radius + 0.020, r);
    let inner_rim = exp(-abs(r - radius) * 52.0);
    let disc = rs_aa_fill(r - radius);

    var col = K_C0 * (0.86 + 0.14 * rs_vignette(uv, 0.25, 1.05));
    col = col + K_CA * rs_pow_safe(corona, 1.35) * 0.92 * inten;
    col = col + K_C2 * (inner_rim * 0.88 + rs_pow_safe(corona, 2.35) * 0.58) * inten;

    // Subtle earthshine / crescent rim inside the dark eclipse disc
    let pv = p + vec2<f32>(1e-5, 0.0);
    let pdir = pv / max(length(pv), 1e-6);
    let crescent = rs_sstep(0.15, 0.95, dot(pdir, vec2<f32>(K_P1.z, K_P1.w)))
        * rs_sstep(radius * 0.72, radius, r);
    let disc_col = K_C0 * 0.48 + K_C1 * crescent * K_P1.y;
    col = mix(col, disc_col, clamp(disc * 0.97, 0.0, 1.0));

    // Crisp fwidth-AA architectural orbital meridian ring
    let halo_ring = rs_aa_line(r - (radius + K_P0.w), 0.75);
    col = col + K_C2 * halo_ring * K_P1.x * inten;

    col = rs_tonemap_aces(col * 1.12);
    return rs_finish(col, uv);
}
