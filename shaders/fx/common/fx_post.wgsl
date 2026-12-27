// MIT - Rastra v2.3.0 Modular FX Post-Pass Wrapper (`shaders/fx/common/fx_post.wgsl`)
// Invokes `fn fx_apply(ctx: FxContext) -> vec3<f32>` then applies composable post-FX.
// Preserves `fx_vs`, `fx_fs`, and `fx_fs_main` entry/helper names for macOS & Windows hosts.

fn fx_post_bloom_tap(uv: vec2<f32>, res: vec2<f32>, bloom: f32, thr_lo: f32) -> vec3<f32> {
    let px = vec2<f32>(3.5 * fx_px_scale()) / max(res, vec2<f32>(1.0, 1.0));
    let px2 = px * 2.6;
    let t = clamp(thr_lo, 0.14, 0.88);
    let s0 = fx_bright_pass(fx_sample(uv + vec2<f32>(px.x, px.y)), t);
    let s1 = fx_bright_pass(fx_sample(uv + vec2<f32>(-px.x, px.y)), t);
    let s2 = fx_bright_pass(fx_sample(uv + vec2<f32>(px.x, -px.y)), t);
    let s3 = fx_bright_pass(fx_sample(uv + vec2<f32>(-px.x, -px.y)), t);
    let s4 = fx_bright_pass(fx_sample(uv + vec2<f32>(px2.x, 0.0)), t);
    let s5 = fx_bright_pass(fx_sample(uv + vec2<f32>(-px2.x, 0.0)), t);
    let s6 = fx_bright_pass(fx_sample(uv + vec2<f32>(0.0, px2.y)), t);
    let s7 = fx_bright_pass(fx_sample(uv + vec2<f32>(0.0, -px2.y)), t);
    let acc = (s0 + s1 + s2 + s3) * 0.16 + (s4 + s5 + s6 + s7) * 0.09;
    return acc * (bloom * 1.35);
}

fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> {
    let res = fx_res();
    let wt = fx_time_wrapped();
    let has_v2 = fx.c8.w >= 0.5;
    let pal_id = i32(floor(fx.c1.x + 0.5));
    let crt = clamp(fx.c1.y, 0.0, 1.0);
    let chroma = clamp(fx.c1.z, 0.0, 1.0);
    let grain = clamp(fx.c1.w, 0.0, 1.0);
    let split_on = fx.c2.x;
    let split_pos = clamp(fx.c2.y, 0.0, 1.0);
    let contrast = clamp(fx.c2.w, 0.5, 2.0);
    let tint = clamp(fx.c3.xyz, vec3<f32>(0.0), vec3<f32>(1.0));

    let packed_low16 = max(fx.c3.w, 0.0) - floor(max(fx.c3.w, 0.0) / 65536.0) * 65536.0;
    let legacy_bloom = clamp((packed_low16 - floor(packed_low16 / 256.0) * 256.0) / 255.0, 0.0, 1.0);
    let legacy_glitch = clamp(floor(packed_low16 / 256.0) / 255.0, 0.0, 1.0);

    let bloom = select(legacy_bloom, clamp(fx.c4.x, 0.0, 1.0), has_v2);
    let glitch = select(legacy_glitch, clamp(fx.c4.y, 0.0, 1.0), has_v2);
    let vignette = select(0.0, clamp(fx.c4.z, 0.0, 1.0), has_v2);
    let speed = select(1.0, clamp(fx.c8.z, 0.1, 4.0), has_v2);
    let v2_motion = select(1.0, clamp(fx.c14.z, 0.0, 1.0), has_v2);
    let post_t = select(0.0, wt, v2_motion > 0.0001 || !has_v2);

    var suv = uv;
    var inb = 1.0;
    var r2 = 0.0;
    if (crt > 0.0001) {
        let cc0 = uv - vec2<f32>(0.5, 0.5);
        r2 = dot(cc0, cc0);
        suv = vec2<f32>(0.5, 0.5) + cc0 * (1.0 + 0.12 * crt * r2);
        inb = step(0.0, suv.x) * step(suv.x, 1.0) * step(0.0, suv.y) * step(suv.y, 1.0);
    }

    if (glitch > 0.0001) {
        let slice_y = floor(suv.y * 28.0);
        let glitch_tick = fx_step_wrap(floor(post_t * 16.0 * speed));
        let sh = fx_hash21(vec2<f32>(slice_y, glitch_tick * 0.37 + 3.7));
        if (sh > 0.68) {
            let g_shift = (sh - 0.84) * 0.22 * glitch;
            suv.x = clamp(suv.x + g_shift, 0.0, 1.0);
        }
    }

    let cuv = clamp(suv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let eff_chroma = clamp(chroma + select(0.0, glitch * 0.55, glitch > 0.0001), 0.0, 1.0);
    let ctx = fx_make_ctx_ex(cuv, eff_chroma, FX_MODE_NEEDS_CTX_RGB);

    var col = fx_apply(ctx);

    if (pal_id != 0) {
        col = fx_palette_map(col, pal_id, tint);
    }

    if (bloom > 0.0001) {
        let base_thr = select(0.42, fx.c12.w, has_v2 && fx.c12.w > 0.05);
        col = fx_soft_shoulder(col + fx_post_bloom_tap(cuv, res, bloom, base_thr));
    }

    if (crt > 0.0001) {
        let scan = 0.5 + 0.5 * sin(fract(suv.y * res.y * 0.33333334) * FX_TAU);
        col = col * (1.0 - crt * 0.28 * (1.0 - scan));
        let pxi = u32(floor(clamp(suv.x, 0.0, 1.0) * res.x));
        let pm = pxi - (pxi / 3u) * 3u;
        let pmask = vec3<f32>(
            select(0.96, 1.06, pm == 0u),
            select(0.96, 1.06, pm == 1u),
            select(0.96, 1.06, pm == 2u)
        );
        col = col * mix(vec3<f32>(1.0), pmask, crt * 0.6);
        col = col * clamp(1.0 - crt * 0.5 * r2, 0.0, 1.0);
        col = col * inb;
    }

    if (grain > 0.0001) {
        let gp = floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * res);
        let grain_tick = fx_step_wrap(floor(post_t * 24.0));
        let gr = fx_hash21(gp + vec2<f32>(grain_tick * 13.7, 7.3)) - 0.5;
        col = col + vec3<f32>(gr) * (grain * 0.35);
    }

    if (vignette > 0.0001) {
        let vc = uv - vec2<f32>(0.5, 0.5);
        let vmask = clamp(1.0 - dot(vc, vc) * (1.85 * vignette), 0.15, 1.0);
        col = col * vmask;
    }

    col = (col - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5);
    let eff_tint = select(tint, vec3<f32>(1.0), dot(tint, tint) < 1e-6);
    col = col * eff_tint;
    col = clamp(col + fx_dither_tri(uv, res), vec3<f32>(0.0), vec3<f32>(1.0));

    if (split_on >= 0.5) {
        if (uv.x < split_pos) {
            col = fx_sample(uv);
        }
        if (u32(floor(uv.x * res.x)) == u32(floor(clamp(split_pos, 0.0, 0.9999) * res.x))) {
            col = vec3<f32>(1.0, 1.0, 1.0);
        }
    }
    return col;
}

@vertex
fn fx_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fx_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let res = fx_res();
    let uv = clamp(pos.xy / res, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return vec4<f32>(fx_fs_main(uv), 1.0);
}
