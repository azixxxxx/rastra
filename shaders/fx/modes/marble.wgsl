// MIT - Rastra v2.3.0 FX Mode 78: `marble` (Liquid Ebru Fluid Marbling Vortices)
// 2-step analytical `fx_curl2` advection directly swirling source colors into silky Ebru ribbons
// with 3-tap tangent anti-aliasing, Oklab chroma vitality, and wet lacquer specular sheen.

fn marble_norm3(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn marble_pow16(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    return x8 * x8;
}

fn fx_apply(ctx: FxContext) -> vec3<f32> {
    let aspect = ctx.res.x / max(ctx.res.y, 1.0);
    let freq = clamp(1.45 / max(ctx.scale, 0.30), 0.55, 4.2);
    let p0 = vec2<f32>((ctx.uv.x - 0.5) * aspect, ctx.uv.y - 0.5) * freq;

    // 100% bit-exact static when ctx.motion == 0.0; silky fluid Ebru swirl when > 0.0.
    let has_motion = ctx.motion > 0.0001;
    let flow_t = select(0.0, fx_motion_phase(ctx.motion, ctx.speed) * (0.42 + 0.30 * ctx.motion), has_motion);
    let drift1 = vec2<f32>(flow_t * 0.36, -flow_t * 0.24);
    let drift2 = vec2<f32>(-flow_t * 0.30, flow_t * 0.40);

    // 2-step divergence-free curl advection creating organic Ebru vortices directly from source colors.
    let q = fx_curl2(p0 * 1.35 + drift1);
    let r = fx_curl2(p0 * 2.15 + q * (1.85 + 0.90 * ctx.param_b) - drift2);
    let disp = (q * 0.45 + r * 0.85) * (0.11 + 0.14 * ctx.param_a);

    let uv1 = fx_mirror_uv(ctx.uv + vec2<f32>(disp.x / max(aspect, 0.5), disp.y));

    // 3-tap silky streamline sample along the vortex tangent to keep steep folds alias-free.
    let tang = fx_norm_safe(r, vec2<f32>(1.0, 0.0));
    let step_uv = (tang * (2.2 * ctx.px_scale)) / ctx.res;
    let c0 = fx_sample_rgb(uv1, ctx.chroma);
    let c1 = fx_sample(fx_mirror_uv(uv1 + step_uv));
    let c2 = fx_sample(fx_mirror_uv(uv1 - step_uv));
    let fluid_rgb = c0 * 0.50 + (c1 + c2) * 0.25;

    // Rich jewel-like swirled pigments via adaptive exposure + Oklab chroma vitality.
    let lum = fx_luma(fluid_rgb);
    let adapted = fx_adaptive_exposure(fluid_rgb, lum);
    let lab = fx_srgb_to_oklab(adapted);
    let vivid_rgb = fx_oklab_to_srgb(vec3<f32>(lab.x, lab.y * 1.18, lab.z * 1.18));

    // Self-tinted fluid fold depth along peak curl shear ridges (zero hardcoded fake crack colors).
    let curl_mag = length(r);
    let fold_ridge = fx_sstep(0.42, 1.35, curl_mag);
    let fold_shade = 0.88 + 0.24 * fold_ridge - 0.10 * fx_sstep(0.10, 0.55, length(q));
    var col = vivid_rgb * fold_shade;

    if (ctx.color_mix < 0.999) {
        let mono = vec3<f32>(fx_luma(col)) * mix(vec3<f32>(0.96, 0.95, 0.93), ctx.tint, 0.40);
        col = mix(mono, col, ctx.color_mix);
    }

    // Wet lacquer specular sheen derived analytically from curl stream-function shear.
    let surf_n = marble_norm3(
        vec3<f32>(-r.y * 0.36 - q.y * 0.14, r.x * 0.36 + q.x * 0.14, 1.0),
        vec3<f32>(0.0, 0.0, 1.0)
    );
    let light_dir = marble_norm3(
        vec3<f32>(
            -0.42 + select(0.0, sin(flow_t * 1.2) * 0.22, has_motion),
            -0.52 + select(0.0, cos(flow_t * 0.9) * 0.18, has_motion),
            0.74
        ),
        vec3<f32>(-0.4, -0.5, 0.7)
    );
    let half_v = marble_norm3(light_dir + vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 0.0, 1.0));
    let ndoth = clamp(dot(surf_n, half_v), 0.0, 1.0);
    let ndotl = clamp(dot(surf_n, light_dir), 0.0, 1.0);

    let spec16 = marble_pow16(ndoth);
    let spec_tight = spec16 * spec16;
    let gloss = 0.35 + 0.65 * ctx.param_c;
    let sheen_tint = mix(vec3<f32>(0.95, 0.97, 1.0), adapted * 0.65 + vec3<f32>(0.35), 0.45);
    let spec = sheen_tint * (spec_tight * 0.36 + spec16 * 0.10) * gloss * (0.35 + 0.65 * fx_sstep(0.04, 0.48, lum));

    return fx_soft_shoulder(col * (0.92 + 0.14 * ndotl) + spec);
}
