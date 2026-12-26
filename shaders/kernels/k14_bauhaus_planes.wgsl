// School 4 — Kernel 14: Bauhaus Kinetic Planes & Dessau Composition
// Fixed grid polarity, crisp fwidth-AA primary geometric planes, aspect-safe min(res) framing.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord(uv) * sc;

    var col = K_C0;

    // Subtle background drafting rules (FIXED polarity: grid lines ON borders, never inverted!)
    let bg_grid = max(rs_aa_grid(p.x * 12.0, 0.58), rs_aa_grid(p.y * 12.0, 0.58));
    let grid_ink = select(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.85, 0.87, 0.90), K_MODE == 1);
    col = mix(col, grid_ink, clamp(bg_grid * 0.12, 0.0, 0.25));

    // Plane 1: Primary Bauhaus Circle
    let c_pos = vec2<f32>(0.14 * sin(t * 0.48), 0.09 * cos(t * 0.36));
    let m1 = rs_aa_fill(rs_sd_circle(p - c_pos, 0.21));
    col = mix(col, K_CA, clamp(m1 * 0.86 * min(inten, 1.25), 0.0, 0.92));

    // Plane 2: Rotating Bauhaus Square
    let s_off = vec2<f32>(-0.19 + 0.08 * cos(t * 0.32), 0.07 * sin(t * 0.42));
    let s_rot = rs_rot2(t * 0.18 + K_P0.w) * (p - s_off);
    let m2 = rs_aa_fill(rs_sd_box(s_rot, vec2<f32>(0.155, 0.155)));
    col = mix(col, K_C1, clamp(m2 * 0.82 * min(inten, 1.25), 0.0, 0.90));

    // Plane 3: Sliding Architectural Bar / Triangle Accent
    let b_off = vec2<f32>(0.21 - 0.07 * sin(t * 0.28), -0.14 + 0.06 * cos(t * 0.35));
    let b_rot = rs_rot2(-t * 0.14 + 0.52) * (p - b_off);
    let m3 = rs_aa_fill(rs_sd_box(b_rot, vec2<f32>(0.22, 0.078)));
    col = mix(col, K_C2, clamp(m3 * 0.84 * min(inten, 1.25), 0.0, 0.90));

    // Architectural framing rule & crisp intersection ring
    let frame_rule = rs_aa_line(rs_sd_box(p, vec2<f32>(0.42, 0.34)), 0.85);
    let circ_outline = rs_aa_line(rs_sd_circle(p - c_pos, 0.25), 0.78);
    col = mix(col, grid_ink, clamp(max(frame_rule * 0.42, circ_outline * 0.35), 0.0, 0.65));

    return rs_finish(col, uv);
}
