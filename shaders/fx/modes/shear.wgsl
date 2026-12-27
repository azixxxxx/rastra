// MIT - Rastra v2.3.0 FX Mode 95: `shear` (Sleek Graphic Diagonal Oblique Slant Shear)
// Dynamic diagonal architectural shear with seamless fx_mirror_uv continuation, optional subtle
// single-sine silk glide, and clean directional chromatic dispersion (<= 3 mode taps).

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let uv = ctx.uv;
    let has_motion = ctx.motion > 0.0001;
    let ph = fx_motion_phase(ctx.motion, ctx.speed);

    let scale_c = clamp(ctx.scale, 0.5, 2.0);
    let base_slant = (0.24 + 0.38 * ctx.param_a) * scale_c;

    // Smooth kinetic slant oscillation & glide when animated (strictly 0 when static).
    let slant_mod = select(1.0, 1.0 + 0.32 * sin(ph * 1.15) * ctx.motion, has_motion);
    let slant = base_slant * slant_mod;
    let pan = select(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(sin(ph * 0.85) * 0.055, cos(ph * 0.65) * 0.018) * ctx.motion,
        has_motion
    );

    // Primary sleek oblique diagonal shear + subtle single-sine silk sway controlled by param_b.
    let silk_phase = uv.y * FX_TAU * 1.5 + select(0.0, ph * 1.45, has_motion);
    let silk = sin(silk_phase) * (0.015 * ctx.param_b);
    let shear_x = (uv.y - 0.5) * slant + silk + pan.x;
    let shear_y = (uv.x - 0.5) * slant * 0.24 + pan.y;

    let warped_uv = fx_mirror_uv(uv + vec2<f32>(shear_x, shear_y));

    // Directional chromatic edge dispersion along the oblique shear axis.
    let strain = clamp(abs(uv.y - 0.5) * 1.6 + abs(cos(silk_phase)) * 0.35 * ctx.param_b, 0.15, 1.0);
    let disp_amt = (0.0032 + 0.0068 * ctx.param_c + 0.010 * ctx.chroma) * strain;
    let shear_dir = fx_norm_safe(vec2<f32>(1.0, 0.24), vec2<f32>(1.0, 0.0));
    let disp_vec = shear_dir * disp_amt;

    // 3 mode taps total.
    let col_r = fx_sample(fx_mirror_uv(warped_uv + disp_vec)).r;
    let col_g = fx_sample(warped_uv).g;
    let col_b = fx_sample(fx_mirror_uv(warped_uv - disp_vec)).b;
    var out_col = vec3<f32>(col_r, col_g, col_b);

    // Delicate oblique kinetic highlight sheen tied cleanly to scene luminance.
    let sheen_band = 0.5 + 0.5 * cos((uv.x * 0.85 - uv.y * 0.52) * FX_TAU + select(0.0, ph * 1.2, has_motion));
    let lum = fx_luma(out_col);
    let sheen_amt = (0.025 + 0.045 * ctx.param_c) * fx_sstep(0.45, 0.96, sheen_band) * fx_sstep(0.08, 0.60, lum);
    let sheen_tint = mix(vec3<f32>(0.96, 0.98, 1.0), mix(out_col, ctx.tint, 0.35), 0.5);
    out_col = out_col + sheen_tint * sheen_amt;

    let mono_col = ctx.tint * clamp(fx_luma(out_col) * 1.08, 0.0, 1.0);
    out_col = mix(mono_col, out_col, ctx.color_mix);
    return fx_soft_shoulder(out_col);
}
