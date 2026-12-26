// School 1 — Kernel 04: Architectural Pleated Linen & Paper Veil
// Crisp vertical or diagonal pleated folds bathed in raking window sunlight.
fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.29;
    let raw_p = rs_coord_aspect(uv);
    let p = rs_rot2(K_P0.w) * raw_p * sc;

    // Gentle breeze sway modulated by slow simplex noise
    let sway = rs_snoise(vec2<f32>(p.x * 1.2 + t * 0.14, p.y * 0.7 - t * 0.08)) * 0.14;
    let phase = p.x * K_P0.y + sway + sin(p.y * 1.9 - t * 0.25) * 0.18;

    // Rounded sawtooth/pleat profile + analytic slope
    let s1 = sin(phase);
    let s2 = sin(phase * 2.0 + 0.6) * 0.24;
    let fold = s1 + s2;
    let slope = cos(phase) + cos(phase * 2.0 + 0.6) * 0.48;

    let n = normalize(vec3<f32>(-slope * K_P0.z, -0.14 * cos(p.y * 1.9 - t * 0.25), 1.0));
    let ldir = normalize(vec3<f32>(K_P1.z, K_P1.w, 0.58));
    let diff = clamp(dot(n, ldir) * 0.65 + 0.35, 0.0, 1.0);
    let spec = rs_pow_safe(dot(n, normalize(ldir + vec3<f32>(0.0, 0.0, 1.0))), 14.0);

    // Subtle sunlit window falloff across the curtain
    let sun_beam = rs_sstep(-0.75, 0.65, -raw_p.x * 0.7 - raw_p.y * 0.5 + 0.12 * sin(t * 0.15));
    var col = rs_mix_oklab(K_C0, K_C1, clamp(diff * (0.76 + 0.24 * sun_beam), 0.0, 1.0));
    col = col + K_C2 * (spec * 0.16 * inten + rs_sstep(0.55, 1.15, fold) * 0.08 * inten);

    // Crisp pleat crest highlight / fold crease accent
    let crease = rs_aa_grid(phase / RS_TAU + 0.25, 0.85);
    col = mix(col, K_CA, clamp(crease * K_P1.x * min(inten, 1.4), 0.0, 0.35));

    return rs_finish(col, uv);
}
