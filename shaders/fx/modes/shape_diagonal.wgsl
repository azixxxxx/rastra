// MIT - Rastra v2.3.0 FX Mode 36: `shape_diagonal` (DIAGONAL)
// Smart gradient-aligned diagonal slash grid with subpixel AA, vivid photo color
// preservation against a deep contrast ground, and tangent-field kinetic motion.

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let cell = max(4.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res;

    let nb = fx_neighborhood(center_uv, ctx.res);
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    let lum = clamp(fx_luma(src), 0.0, 1.0);
    let tone = clamp(lum + nb.local_contrast * 0.24 + nb.saliency * 0.10, 0.0, 1.0);
    let root_l = sqrt(tone);

    // Adapt slash orientation (╱ vs ╲) cleanly to local Sobel/Scharr gradient direction (nb.gx * nb.gy).
    // Along curved/angled contours, strokes align with the local edge tangent; flat regions stay uniform ╱.
    let grad_cross = nb.gx * nb.gy;
    let has_dir = nb.edge > 0.008 && abs(grad_cross) > 0.00003;
    let orient = select(1.0, select(-1.0, 1.0, grad_cross >= 0.0), has_dir);
    let dir = vec2<f32>(0.70710678, -0.70710678 * orient);
    let nrm = vec2<f32>(dir.y, -dir.x);

    var u_along = dot(p, dir);
    let u_across = dot(p, nrm);

    let aa = clamp(1.15 / max(cell, 4.0), 0.012, 0.085);
    var half_len = clamp(0.11 + 0.35 * root_l * (0.78 + 0.44 * ctx.param_c), 0.06, 0.46);
    var half_w = clamp(0.038 + 0.185 * root_l * (0.70 + 0.60 * ctx.param_a), 0.028, 0.26);
    var lum_breath = 1.0;

    // Smart image-aware motion: strictly bypassed when ctx.motion == 0.0 (bit-exact static).
    if (ctx.motion > 0.0001) {
        let phase = fx_motion_phase(ctx.motion, ctx.speed);
        let flow_dir = fx_norm_safe(mix(dir, nb.tangent, 0.45 + 0.55 * nb.coherence), dir);
        let flow_proj = dot(cid, flow_dir);
        let cross_proj = dot(cid, nrm);
        let seed = fx_hash21(cid + vec2<f32>(19.3, 41.7)) * FX_TAU;

        let wave = sin(phase * 2.6 - flow_proj * 0.44 + seed * 0.30);
        let ripple = cos(phase * 1.8 + cross_proj * 0.30 - flow_proj * 0.16);

        // Smooth bounded slide along stroke axis in phase with the tangent field (no corner-chopping).
        let slide = (0.14 * wave + 0.05 * ripple) * ctx.motion;
        u_along = u_along - slide;

        // Subtle thickness, length, and luminance breathing coupled to local tangent wave.
        let breath = (0.62 * wave + 0.38 * ripple) * ctx.motion;
        half_w = clamp(half_w * (1.0 + 0.30 * breath), 0.022, 0.28);
        half_len = clamp(half_len * (1.0 + 0.20 * wave * ctx.motion), 0.05, 0.46);
        lum_breath = 1.0 + 0.15 * wave * ctx.motion;
    }

    // Crisp rounded-cap diagonal slash SDF in local stroke basis.
    let dx = max(abs(u_along) - half_len, 0.0);
    let d = length(vec2<f32>(dx, u_across)) - half_w;
    let cov = 1.0 - fx_sstep(-aa, aa, d);

    // Subtle crisp core highlight along stroke spine for graphic clarity.
    let spine = (1.0 - fx_sstep(0.0, max(half_w * 0.65, aa * 1.25), abs(u_across))) * cov;

    // Deep contrast ground with subtle ambient echo + vivid photo color preservation.
    let bg = mix(vec3<f32>(0.020, 0.024, 0.036), src * 0.12, ctx.color_mix * 0.55);
    let sat_src = vec3<f32>(lum) + (src - vec3<f32>(lum)) * (1.18 + 0.22 * ctx.param_b);
    let vivid_src = max(sat_src, vec3<f32>(0.0)) * (1.06 + 0.20 * ctx.param_b);
    let mono_fg = ctx.tint * (0.40 + 0.80 * root_l);
    let fg = mix(mono_fg, vivid_src, ctx.color_mix) * lum_breath * (1.0 + 0.08 * spine);

    return fx_soft_shoulder(mix(bg, fg, cov));
}
