// School 4 — Kernel 15: Pendulum Arcs & Harmonic Metronome
// Phase-shifted swinging brass/slate circular arcs OR architectural louver cadence.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.23;
    let p = rs_coord(uv) * sc;

    var col = rs_mix_oklab(K_C0, K_C0 * 1.12, rs_vignette(uv, 0.2, 1.05));

    if (K_MODE == 1) {
        // Harmonic Metronome: rhythmic architectural vertical louvers oscillating in wave phase
        let cols = K_P0.y;
        let gx = p.x * cols;
        let cid = floor(gx);
        let fx = fract(gx) - 0.5;
        let phase = sin(t * 0.85 + cid * 0.42);
        let half_w = 0.14 + 0.24 * (phase * 0.5 + 0.5);
        let h_lim = 0.34 + 0.06 * cos(cid * 0.35 - t * 0.4);
        let bar_sd = rs_sd_box(vec2<f32>(fx, p.y), vec2<f32>(half_w, h_lim));
        let bar = rs_aa_fill(bar_sd);

        let shade_t = clamp(0.35 + 0.65 * (0.5 + 0.5 * phase), 0.0, 1.0);
        let bar_col = rs_mix_oklab(K_C1, K_C2, shade_t);
        col = mix(col, bar_col, clamp(bar * 0.90 * min(inten, 1.3), 0.0, 0.95));

        // Single surgical Bauhaus vermilion marker bar
        let active_bar = rs_sstep(0.92, 0.995, cos(cid * 0.35 - t * 0.35));
        col = mix(col, K_CA, clamp(bar * active_bar * K_P1.x * min(inten, 1.4), 0.0, 0.92));

        // Horizontal datum hairline
        let datum = rs_aa_line(p.y, 0.72);
        col = mix(col, K_C2, clamp(datum * 0.28, 0.0, 0.45));
    } else {
        // Pendulum Arcs: concentric swinging architectural arcs anchored at upper pivot
        let pivot = vec2<f32>(0.0, -0.44);
        let q = p - pivot;
        let r = length(q);
        let ang = rs_atan2_safe(q.x, q.y); // 0 is straight down

        // Subtle drafting background rails
        let rail = rs_aa_grid(r * 10.0, 0.50);
        col = mix(col, K_C1, clamp(rail * 0.18, 0.0, 0.35));

        for (var i = 0; i < 7; i = i + 1) {
            let fi = f32(i);
            let rad = 0.22 + fi * 0.092;
            let swing = 0.52 * sin(t * (0.62 + fi * 0.075) + fi * 0.45);
            let arc_len = 0.22 + 0.04 * sin(fi * 1.4);
            let in_arc = 1.0 - rs_sstep(arc_len - 0.015, arc_len + 0.015, abs(ang - swing));
            let stroke = rs_aa_line(r - rad, 1.85);
            let fine = rs_aa_line(r - rad, 0.60);

            let arc_col = select(rs_mix_oklab(K_C1, K_C2, fi / 6.0), K_CA, i == 3);
            col = mix(col, K_C1, clamp(fine * 0.24, 0.0, 0.4));
            col = mix(col, arc_col, clamp(stroke * in_arc * 0.92 * min(inten, 1.3), 0.0, 0.96));

            // Crisp pendulum bob square at center of swing
            let bob_p = vec2<f32>(sin(swing), cos(swing)) * rad;
            let bob = rs_aa_fill(rs_sd_box(q - bob_p, vec2<f32>(0.012)));
            col = mix(col, arc_col, clamp(bob * 0.95, 0.0, 1.0));
        }
    }

    return rs_finish(col, uv);
}
