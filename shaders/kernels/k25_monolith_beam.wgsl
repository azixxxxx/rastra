// School 7 — Kernel 25: Monolith Beam, Twilight Obelisk & Amber Monolith (Monolith Beam lineage)
// FIXED anchor: top-lit gradient, restored coral-vermilion edge hairline, working scale & smooth grain.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord(uv) * sc;

    // Ground wall with subtle vertical architectural tone
    var col = rs_mix_oklab(K_C0 * 0.92, K_C0 * 1.06, rs_sstep(-0.5, 0.5, -p.y));

    // Monolith half-width scales properly with params.scale (no sc cancellation!)
    let beam_w = K_P0.y + 0.018 * sin(t * 0.72);
    let ax = abs(p.x - 0.025 * sin(t * 0.25));

    if (K_MODE == 1) {
        // Twilight Obelisk: dark obsidian standing monolith backlit by atmospheric corona
        let obelisk = rs_aa_fill(rs_sd_box(p, vec2<f32>(beam_w, 0.38)));
        let rim_glow = exp(-max(rs_sd_box(p, vec2<f32>(beam_w, 0.38)), 0.0) * 9.5);
        let top_glow = exp(-length(p - vec2<f32>(0.0, -0.34)) * 3.8);
        col = col + K_C1 * rim_glow * 0.52 * inten + K_CA * (rim_glow * 0.32 + top_glow * 0.38) * inten;
        let mono_col = rs_mix_oklab(K_C0 * 0.45, K_C0 * 0.72, rs_sstep(-0.38, 0.38, -p.y));
        col = mix(col, mono_col, clamp(obelisk, 0.0, 1.0));
        let edge_hi = rs_aa_line(rs_sd_box(p, vec2<f32>(beam_w, 0.38)), 0.85);
        col = mix(col, K_C2, clamp(edge_hi * 0.55 * min(inten, 1.4), 0.0, 0.85));
    } else {
        // Favorite Anchor Monolith Beam & Amber Monolith: top-lit luminous vertical light slab
        let beam = rs_sstep_inv(beam_w * 0.58, beam_w, ax);
        let halo = exp(-max(ax - beam_w * 0.65, 0.0) * 14.0) * 0.24;

        // Top-lit architectural vertical gradient (bright at top uv.y=0, calm depth at bottom)
        let vert_grad = rs_sstep(-0.48, 0.48, -p.y + 0.08 * sin(t * 0.32));
        let beam_col = rs_mix_oklab(K_C1, K_C2, vert_grad);
        col = col + beam_col * halo * min(inten, 1.4);
        col = mix(col, beam_col, clamp(beam * 0.88 * min(inten, 1.35), 0.0, 0.94));

        // RESTORED crisp fwidth-AA coral-vermilion / tungsten hairline at exact beam boundary!
        let edge_line = rs_aa_line(ax - beam_w, 1.05);
        let edge_soft = exp(-abs(ax - beam_w) * 120.0) * 0.28;
        col = mix(col, K_CA, clamp((edge_line * 0.82 + edge_soft) * K_P1.x * min(inten, 1.5), 0.0, 0.92));
    }

    // Subtle DPR-invariant static architectural wall micro-grain (no 6.67s jumping!)
    let micro = (rs_hash12(floor(uv * rs_res() / max(frame.dpr, 1.0))) - 0.5) * K_P0.w;
    col = col + vec3<f32>(micro);

    return rs_finish(col, uv);
}
