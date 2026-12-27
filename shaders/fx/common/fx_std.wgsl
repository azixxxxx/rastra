// MIT - Rastra v2.3.0 Smart Image-Aware FX Standard Library (`shaders/fx/common/fx_std.wgsl`)
// Cross-backend safe for naga -> Metal 2.4 & D3D11 HLSL SM 5.0:
// zero textureSample(), zero sin()-hash banding, zero raw pow(), safe smoothstep/atan2/normalize.

const FX_PI: f32 = 3.14159265359;
const FX_TAU: f32 = 6.28318530718;

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec2<f32>,
    speed: f32,
    pad: f32,
};

struct FxParams {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    c4: vec4<f32>,
    c5: vec4<f32>,
    c6: vec4<f32>,
    c7: vec4<f32>,
    c8: vec4<f32>,
    c9: vec4<f32>,
    c10: vec4<f32>,
    c11: vec4<f32>,
    c12: vec4<f32>,
    c13: vec4<f32>,
    c14: vec4<f32>,
    c15: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> fx: FxParams;
@group(0) @binding(2) var source_tex: texture_2d<f32>;
@group(0) @binding(3) var source_samp: sampler;
@group(0) @binding(4) var depth_tex: texture_2d<f32>;

struct FxContext {
    uv: vec2<f32>,
    res: vec2<f32>,
    px_scale: f32,
    rgb: vec3<f32>,
    luma: f32,
    time: f32,
    motion: f32,
    speed: f32,
    scale: f32,
    density: f32,
    color_mix: f32,
    chroma: f32,
    param_a: f32,
    param_b: f32,
    param_c: f32,
    focus_plane: f32,
    depth_mode: f32,
    pal_id: i32,
    mode: i32,
    tint: vec3<f32>,
};

struct FxColorInfo {
    rgb: vec3<f32>,
    oklab: vec3<f32>,
    luma: f32,
    chroma: f32,
    hue: f32,
    sat_hsv: f32,
};

struct FxNeighborhood {
    rgb: vec3<f32>,
    mean_rgb: vec3<f32>,
    luma: f32,
    mean_luma: f32,
    local_contrast: f32,
    rms_contrast: f32,
    gx: f32,
    gy: f32,
    grad: vec2<f32>,
    edge: f32,
    normal: vec2<f32>,
    tangent: vec2<f32>,
    coherence: f32,
    saliency: f32,
};

struct FxDepthInfo {
    z: f32,
    dz: vec2<f32>,
    fg_mask: f32,
    is_ai: f32,
};

// --- Safe Math & Precision Primitives ---

fn fx_res() -> vec2<f32> {
    return max(frame.resolution, vec2<f32>(1.0, 1.0));
}

// Physical-resolution scaling independent of `frame.dt` (Windows desktop passes dt = 0.0).
fn fx_px_scale() -> f32 {
    let r = fx_res();
    return clamp(min(r.x, r.y) / 1080.0, 0.5, 4.0);
}

fn fx_wrap_time(t: f32) -> f32 {
    return t - floor(t / 4096.0) * 4096.0;
}

fn fx_time_wrapped() -> f32 {
    return fx_wrap_time(frame.time);
}

fn fx_motion_phase(motion: f32, speed: f32) -> f32 {
    let m = select(0.0, clamp(motion, 0.0, 1.0), motion > 0.0001);
    return fx_time_wrapped() * clamp(speed, 0.1, 4.0) * select(0.0, 1.0, m > 0.0);
}

fn fx_sstep(lo: f32, hi: f32, x: f32) -> f32 {
    let a = min(lo, hi);
    let b = max(lo, hi);
    let span = max(b - a, 1e-6);
    let t = clamp((x - a) / span, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn fx_pow_safe(x: f32, e: f32) -> f32 {
    return pow(max(x, 1e-6), e);
}

fn fx_atan2_safe(y: f32, x: f32) -> f32 {
    return select(atan2(y, x), 0.0, x * x + y * y < 1e-12);
}

fn fx_norm_safe(v: vec2<f32>, fallback: vec2<f32>) -> vec2<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn fx_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// --- Texture Sampling (Strict textureSampleLevel for HLSL SM 5.0 loop safety) ---

fn fx_sample(uv: vec2<f32>) -> vec3<f32> {
    let cuv = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return textureSampleLevel(source_tex, source_samp, cuv, 0.0).rgb;
}

fn fx_sample_rgb(uv: vec2<f32>, chroma: f32) -> vec3<f32> {
    var col = fx_sample(uv);
    if (chroma > 0.0001) {
        let off = (uv - vec2<f32>(0.5, 0.5)) * (0.025 * chroma);
        col = vec3<f32>(
            fx_sample(uv + off).r,
            col.g,
            fx_sample(uv - off).b
        );
    }
    return col;
}

fn fx_sample_depth(uv: vec2<f32>, pseudo_z: f32, depth_mode: f32) -> f32 {
    let cuv = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let d_ai = textureSampleLevel(depth_tex, source_samp, cuv, 0.0).r;
    return clamp(mix(pseudo_z, d_ai, clamp(depth_mode, 0.0, 1.0)), 0.0, 1.0);
}

// --- Sin-Free Polynomial Hash, Noise, fBM & Voronoi ---

fn fx_hash21(p: vec2<f32>) -> f32 {
    let pm = p - floor(p / 289.0) * 289.0;
    let q = fract(pm * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + vec2<f32>(45.32, 45.32));
    return fract(r.x * r.y);
}

fn fx_hash22(p: vec2<f32>) -> vec2<f32> {
    let pm = p - floor(p / 289.0) * 289.0;
    var p3 = fract(vec3<f32>(pm.x, pm.y, pm.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + vec3<f32>(33.33, 33.33, 33.33));
    return fract((vec2<f32>(p3.x, p3.x) + vec2<f32>(p3.y, p3.z)) * vec2<f32>(p3.z, p3.y));
}

fn fx_ign(px: vec2<f32>) -> f32 {
    let f = vec2<f32>(floor(px.x), floor(px.y));
    return fract(52.9829189 * fract(dot(f, vec2<f32>(0.06711056, 0.00583715))));
}

fn fx_vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = fx_hash21(i);
    let b = fx_hash21(i + vec2<f32>(1.0, 0.0));
    let c = fx_hash21(i + vec2<f32>(0.0, 1.0));
    let d = fx_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// 2D Simplex-like gradient noise in [-1, 1] using sin-free polynomial hashing.
fn fx_snoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let g00 = fx_hash22(i) * 2.0 - vec2<f32>(1.0, 1.0);
    let g10 = fx_hash22(i + vec2<f32>(1.0, 0.0)) * 2.0 - vec2<f32>(1.0, 1.0);
    let g01 = fx_hash22(i + vec2<f32>(0.0, 1.0)) * 2.0 - vec2<f32>(1.0, 1.0);
    let g11 = fx_hash22(i + vec2<f32>(1.0, 1.0)) * 2.0 - vec2<f32>(1.0, 1.0);
    let n00 = dot(g00, f);
    let n10 = dot(g10, f - vec2<f32>(1.0, 0.0));
    let n01 = dot(g01, f - vec2<f32>(0.0, 1.0));
    let n11 = dot(g11, f - vec2<f32>(1.0, 1.0));
    return clamp(mix(mix(n00, n10, u.x), mix(n01, n11, u.x), u.y) * 1.41421356, -1.0, 1.0);
}

fn fx_fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.52;
    for (var i = 0; i < 4; i = i + 1) {
        acc = acc + amp * fx_vnoise2(p);
        p = vec2<f32>(p.x * 1.84 - p.y * 0.76, p.x * 0.76 + p.y * 1.84) + vec2<f32>(5.3, 2.7);
        amp = amp * 0.48;
    }
    return clamp(acc, 0.0, 1.0);
}

fn fx_curl2(p: vec2<f32>) -> vec2<f32> {
    let e = 0.04;
    let dx = (fx_vnoise2(p + vec2<f32>(e, 0.0)) - fx_vnoise2(p - vec2<f32>(e, 0.0))) / (2.0 * e);
    let dy = (fx_vnoise2(p + vec2<f32>(0.0, e)) - fx_vnoise2(p - vec2<f32>(0.0, e))) / (2.0 * e);
    return vec2<f32>(dy, -dx);
}

// Worley / Voronoi cell distances: returns vec3(F1, F2, cell_id_hash).
fn fx_voronoi(p: vec2<f32>) -> vec3<f32> {
    let n = floor(p);
    let f = p - n;
    var f1 = 8.0;
    var f2 = 8.0;
    var cid = 0.0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = fx_hash22(n + g);
            let r = g + o - f;
            let d = dot(r, r);
            if (d < f1) {
                f2 = f1;
                f1 = d;
                cid = fx_hash21(n + g + vec2<f32>(7.1, 13.3));
            } else if (d < f2) {
                f2 = d;
            }
        }
    }
    return vec3<f32>(sqrt(max(f1, 0.0)), sqrt(max(f2, 0.0)), cid);
}

// --- Perceptual Oklab Color, Soft Highlight Shoulder & Anti-Banding Dither ---

fn fx_srgb_to_oklab(c_in: vec3<f32>) -> vec3<f32> {
    let c = clamp(c_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let l_ = fx_pow_safe(l, 0.33333334);
    let m_ = fx_pow_safe(m, 0.33333334);
    let s_ = fx_pow_safe(s, 0.33333334);
    return vec3<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    );
}

fn fx_oklab_to_srgb(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return clamp(
        vec3<f32>(
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0)
    );
}

fn fx_mix_oklab(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return fx_oklab_to_srgb(mix(fx_srgb_to_oklab(a), fx_srgb_to_oklab(b), clamp(t, 0.0, 1.0)));
}

fn fx_color_info(c: vec3<f32>) -> FxColorInfo {
    let lab = fx_srgb_to_oklab(c);
    let max_c = max(c.r, max(c.g, c.b));
    let min_c = min(c.r, min(c.g, c.b));
    let sat = (max_c - min_c) / max(max_c, 0.0001);
    let ch = clamp(length(lab.yz) * 3.1, 0.0, 1.0);
    let hue = fract(fx_atan2_safe(lab.z, lab.y) / FX_TAU + 1.0);
    return FxColorInfo(c, lab, fx_luma(c), ch, hue, clamp(sat, 0.0, 1.0));
}

// Soft highlight rolloff shoulder (knee 0.86..1.0) preserving hue on additive light effects.
fn fx_soft_shoulder(c_in: vec3<f32>) -> vec3<f32> {
    let c = max(c_in, vec3<f32>(0.0));
    let peak = max(c.r, max(c.g, c.b));
    let excess = max(peak - 0.86, 0.0);
    let rolled = 0.86 + (0.14 * excess) / (excess + 0.14);
    let gain = select(1.0, rolled / max(peak, 1e-5), peak > 0.86);
    return clamp(c * gain, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Purely spatial triangular-PDF dither (+/- 0.75/255) eliminating 8-bit gradient banding.
fn fx_dither_tri(uv: vec2<f32>, res: vec2<f32>) -> vec3<f32> {
    let px = uv * res;
    let n1 = fx_ign(px);
    let n2 = fx_ign(px + vec2<f32>(17.0, 31.0));
    return vec3<f32>((n1 - n2) * (0.75 / 255.0));
}

// --- 1-Pass 9-Tap Image Analyzer (Isotropic 3x3 Scharr + Contrast + Saliency) ---

fn fx_neighborhood(uv: vec2<f32>, res: vec2<f32>) -> FxNeighborhood {
    let st = vec2<f32>(max(1.0, fx_px_scale())) / max(res, vec2<f32>(1.0, 1.0));
    let c_tl = fx_sample(uv + vec2<f32>(-st.x, -st.y));
    let c_tc = fx_sample(uv + vec2<f32>(0.0, -st.y));
    let c_tr = fx_sample(uv + vec2<f32>(st.x, -st.y));
    let c_ml = fx_sample(uv + vec2<f32>(-st.x, 0.0));
    let c_mc = fx_sample(uv);
    let c_mr = fx_sample(uv + vec2<f32>(st.x, 0.0));
    let c_bl = fx_sample(uv + vec2<f32>(-st.x, st.y));
    let c_bc = fx_sample(uv + vec2<f32>(0.0, st.y));
    let c_br = fx_sample(uv + vec2<f32>(st.x, st.y));

    let tl = fx_luma(c_tl);
    let tc = fx_luma(c_tc);
    let tr = fx_luma(c_tr);
    let ml = fx_luma(c_ml);
    let mc = fx_luma(c_mc);
    let mr = fx_luma(c_mr);
    let bl = fx_luma(c_bl);
    let bc = fx_luma(c_bc);
    let br = fx_luma(c_br);

    let mean_rgb = (c_tl + c_tr + c_bl + c_br + (c_tc + c_ml + c_mr + c_bc) * 2.0 + c_mc * 4.0) * 0.0625;
    let mean_luma = (tl + tr + bl + br + (tc + ml + mr + bc) * 2.0 + mc * 4.0) * 0.0625;
    let gx = (3.0 * (tr - tl + br - bl) + 10.0 * (mr - ml)) * 0.03125;
    let gy = (3.0 * (bl - tl + br - tr) + 10.0 * (bc - tc)) * 0.03125;
    let grad = vec2<f32>(gx, gy);
    let edge = length(grad);
    let normal = fx_norm_safe(grad, vec2<f32>(0.0, -1.0));
    let tangent = vec2<f32>(-normal.y, normal.x);
    let rms = clamp((abs(tl - br) + abs(tr - bl) + abs(ml - mr) + abs(tc - bc)) * 0.5, 0.0, 1.0);
    let coh = clamp(edge / max(rms * 0.65 + 0.0001, edge), 0.0, 1.0) * fx_sstep(0.015, 0.09, edge);

    let hi_lum = fx_sstep(0.58, 0.94, mc);
    let peak = fx_sstep(0.025, 0.20, max(mc - mean_luma, 0.0));
    let vivid = clamp(max(c_mc.r, max(c_mc.g, c_mc.b)) - min(c_mc.r, min(c_mc.g, c_mc.b)), 0.0, 1.0);
    let saliency = clamp(hi_lum * (0.32 + 0.68 * peak) * (1.0 + 0.35 * vivid), 0.0, 1.0);

    return FxNeighborhood(
        c_mc,
        mean_rgb,
        mc,
        mean_luma,
        clamp(mc - mean_luma, -1.0, 1.0),
        rms,
        gx,
        gy,
        grad,
        edge,
        normal,
        tangent,
        coh,
        saliency
    );
}

// Wide highlight saliency (+4 rotated taps) detecting genuine light peaks while ignoring flat walls.
fn fx_highlight_saliency(uv: vec2<f32>, res: vec2<f32>) -> f32 {
    let c = fx_sample(uv);
    let mc = fx_luma(c);
    let span = vec2<f32>(8.0 * fx_px_scale()) / max(res, vec2<f32>(1.0, 1.0));
    let s0 = fx_luma(fx_sample(uv + vec2<f32>(span.x, span.y * 0.4)));
    let s1 = fx_luma(fx_sample(uv + vec2<f32>(-span.x * 0.4, span.y)));
    let s2 = fx_luma(fx_sample(uv + vec2<f32>(-span.x, -span.y * 0.4)));
    let s3 = fx_luma(fx_sample(uv + vec2<f32>(span.x * 0.4, -span.y)));
    let wide_mean = (s0 + s1 + s2 + s3) * 0.25;
    let hi_lum = fx_sstep(0.52, 0.94, mc);
    let peak = fx_sstep(0.03, 0.24, max(mc - wide_mean, 0.0));
    let vivid = clamp(max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)), 0.0, 1.0);
    return clamp(hi_lum * (0.28 + 0.72 * peak) * (1.0 + 0.40 * vivid), 0.0, 1.0);
}

// Joint-bilateral depth helper (Tier 1 pseudo-depth + Tier 2 AI R8 depth map).
fn fx_analyze_depth(uv: vec2<f32>, nb: FxNeighborhood, focus_plane: f32, depth_mode: f32) -> FxDepthInfo {
    let sky_cue = (1.0 - fx_sstep(0.28, 0.68, uv.y)) * fx_sstep(0.18, 0.75, nb.luma + max(nb.rgb.b - nb.rgb.r, 0.0) * 0.35);
    let pseudo_z = clamp(fx_sstep(0.12, 0.94, uv.y) * 0.74 + nb.coherence * 0.24 - sky_cue * 0.32, 0.0, 1.0);
    let is_ai = fx_sstep(0.25, 0.75, depth_mode);
    if (is_ai < 0.01) {
        let fg = 1.0 - fx_sstep(0.12, 0.42, abs(pseudo_z - focus_plane));
        return FxDepthInfo(pseudo_z, nb.grad * 0.25, fg, 0.0);
    }
    let dt = vec2<f32>(1.0 / 512.0, 1.0 / 288.0);
    let zc = textureSampleLevel(depth_tex, source_samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let zl = textureSampleLevel(depth_tex, source_samp, clamp(uv - vec2<f32>(dt.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let zr = textureSampleLevel(depth_tex, source_samp, clamp(uv + vec2<f32>(dt.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let zu = textureSampleLevel(depth_tex, source_samp, clamp(uv - vec2<f32>(0.0, dt.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let zd = textureSampleLevel(depth_tex, source_samp, clamp(uv + vec2<f32>(0.0, dt.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let z_ai = (zc * 2.0 + zl + zr + zu + zd) / 6.0;
    let z = clamp(mix(pseudo_z, z_ai, is_ai), 0.0, 1.0);
    let dz = vec2<f32>(zr - zl, zd - zu) * is_ai;
    let fg = 1.0 - fx_sstep(0.10, 0.38, abs(z - focus_plane));
    return FxDepthInfo(z, dz, fg, is_ai);
}

// --- Shared Glyphs, Ordered Dither, Palettes & Shape-Dither Grid ---

fn fx_seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

fn fx_glyph_row(idx: u32) -> u32 {
    var g = array<u32, 70>(
        0u, 0u, 0u, 0u, 0u, 0u, 0u,
        0u, 0u, 0u, 0u, 0u, 0u, 4u,
        0u, 0u, 4u, 0u, 0u, 4u, 0u,
        0u, 0u, 0u, 14u, 0u, 0u, 0u,
        0u, 0u, 14u, 0u, 14u, 0u, 0u,
        0u, 4u, 4u, 31u, 4u, 4u, 0u,
        0u, 4u, 21u, 14u, 21u, 4u, 0u,
        0u, 10u, 31u, 10u, 31u, 10u, 0u,
        17u, 2u, 4u, 4u, 8u, 17u, 0u,
        14u, 17u, 23u, 21u, 23u, 17u, 14u
    );
    return g[min(idx, 69u)];
}

fn fx_bayer8(idx: u32) -> u32 {
    var b = array<u32, 64>(
        0u, 32u, 8u, 40u, 2u, 34u, 10u, 42u,
        48u, 16u, 56u, 24u, 50u, 18u, 58u, 26u,
        12u, 44u, 4u, 36u, 14u, 46u, 6u, 38u,
        60u, 28u, 52u, 20u, 62u, 30u, 54u, 22u,
        3u, 35u, 11u, 43u, 1u, 33u, 9u, 41u,
        51u, 19u, 59u, 27u, 49u, 17u, 57u, 25u,
        15u, 47u, 7u, 39u, 13u, 45u, 5u, 37u,
        63u, 31u, 55u, 23u, 61u, 29u, 53u, 21u
    );
    return b[min(idx, 63u)];
}

fn fx_palette_map(c: vec3<f32>, pal_id: i32, tint: vec3<f32>) -> vec3<f32> {
    if (pal_id == 1) {
        return select(vec3<f32>(0.0), vec3<f32>(1.0), fx_luma(c) > 0.5);
    }
    if (pal_id == 2) {
        var gb = array<vec3<f32>, 4>(
            vec3<f32>(0.058823529, 0.219607843, 0.058823529),
            vec3<f32>(0.188235294, 0.384313725, 0.188235294),
            vec3<f32>(0.545098039, 0.674509804, 0.058823529),
            vec3<f32>(0.607843137, 0.737254902, 0.058823529)
        );
        var best = gb[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - gb[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = gb[i]; }
        }
        return best;
    }
    if (pal_id == 3) {
        var cga = array<vec3<f32>, 4>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.333333333, 1.0, 1.0),
            vec3<f32>(1.0, 0.333333333, 1.0),
            vec3<f32>(1.0, 1.0, 1.0)
        );
        var best = cga[0];
        var bd = 1.0e9;
        for (var i = 0; i < 4; i = i + 1) {
            let d = c - cga[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = cga[i]; }
        }
        return best;
    }
    if (pal_id == 4) {
        var p8 = array<vec3<f32>, 16>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(0.11372549, 0.168627451, 0.325490196),
            vec3<f32>(0.494117647, 0.145098039, 0.325490196),
            vec3<f32>(0.0, 0.529411765, 0.317647059),
            vec3<f32>(0.670588235, 0.321568627, 0.211764706),
            vec3<f32>(0.37254902, 0.341176471, 0.309803922),
            vec3<f32>(0.760784314, 0.764705882, 0.780392157),
            vec3<f32>(1.0, 0.945098039, 0.909803922),
            vec3<f32>(1.0, 0.0, 0.301960784),
            vec3<f32>(1.0, 0.639215686, 0.0),
            vec3<f32>(1.0, 0.925490196, 0.152941176),
            vec3<f32>(0.0, 0.894117647, 0.211764706),
            vec3<f32>(0.160784314, 0.678431373, 1.0),
            vec3<f32>(0.51372549, 0.462745098, 0.611764706),
            vec3<f32>(1.0, 0.466666667, 0.658823529),
            vec3<f32>(1.0, 0.8, 0.666666667)
        );
        var best = p8[0];
        var bd = 1.0e9;
        for (var i = 0; i < 16; i = i + 1) {
            let d = c - p8[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = p8[i]; }
        }
        return best;
    }
    if (pal_id == 5) {
        var c64 = array<vec3<f32>, 16>(
            vec3<f32>(0.0, 0.0, 0.0),
            vec3<f32>(1.0, 1.0, 1.0),
            vec3<f32>(0.533333333, 0.0, 0.0),
            vec3<f32>(0.666666667, 1.0, 0.933333333),
            vec3<f32>(0.8, 0.266666667, 0.8),
            vec3<f32>(0.0, 0.8, 0.333333333),
            vec3<f32>(0.0, 0.0, 0.666666667),
            vec3<f32>(0.933333333, 0.933333333, 0.466666667),
            vec3<f32>(0.866666667, 0.533333333, 0.333333333),
            vec3<f32>(0.4, 0.266666667, 0.0),
            vec3<f32>(1.0, 0.466666667, 0.466666667),
            vec3<f32>(0.2, 0.2, 0.2),
            vec3<f32>(0.466666667, 0.466666667, 0.466666667),
            vec3<f32>(0.666666667, 1.0, 0.4),
            vec3<f32>(0.0, 0.533333333, 1.0),
            vec3<f32>(0.733333333, 0.733333333, 0.733333333)
        );
        var best = c64[0];
        var bd = 1.0e9;
        for (var i = 0; i < 16; i = i + 1) {
            let d = c - c64[i];
            let dd = dot(d, d);
            if (dd < bd) { bd = dd; best = c64[i]; }
        }
        return best;
    }
    if (pal_id == 6) {
        let lum = clamp(fx_luma(c), 0.0, 1.0);
        let s0 = tint * 0.14;
        let s1 = tint * 0.78;
        let s2 = clamp(mix(tint, vec3<f32>(1.0), 0.72), vec3<f32>(0.0), vec3<f32>(1.0));
        return select(mix(s1, s2, (lum - 0.5) * 2.0), mix(s0, s1, lum * 2.0), lum < 0.5);
    }
    return c;
}

// Unified shape-dither grid helper (`0=dots, 1=cross, 2=diagonal, 3=diamond, 4=lines, 5=mixed`).
fn fx_shape_grid(ctx: FxContext, shape_kind: i32) -> vec3<f32> {
    let cell = max(4.0 * ctx.px_scale, ctx.res.x * ctx.scale / max(ctx.density, 12.0));
    let g = ctx.uv * ctx.res / cell;
    let cid = floor(g);
    let p = (g - cid) - vec2<f32>(0.5, 0.5);
    let center_uv = (cid + vec2<f32>(0.5, 0.5)) * cell / ctx.res;
    let src = fx_sample_rgb(center_uv, ctx.chroma);
    var lum = clamp(fx_luma(src), 0.0, 1.0);
    if (ctx.motion > 0.0001) {
        let ph = fx_hash21(cid + vec2<f32>(13.7, 29.3)) * FX_TAU;
        let wave = sin(ctx.time * 2.2 + ph + (cid.x + cid.y) * 0.18) * 0.12 * ctx.motion;
        lum = clamp(lum + wave * (0.35 + 0.65 * lum), 0.0, 1.0);
    }
    let aa = clamp(1.1 / max(cell, 4.0), 0.012, 0.09);
    let sz = clamp(0.10 + 0.39 * sqrt(lum) * (0.75 + 0.5 * ctx.param_a), 0.05, 0.49);

    var kind = shape_kind;
    if (shape_kind == 5) {
        if (lum < 0.28) {
            kind = 2;
        } else if (lum < 0.52) {
            kind = 1;
        } else if (lum < 0.76) {
            kind = 3;
        } else {
            kind = 0;
        }
    }

    var d = 1.0;
    if (kind == 0) {
        d = length(p) - sz;
    } else if (kind == 1) {
        let w = sz * 0.36;
        let arm = sz * 0.96;
        let dh = max(abs(p.x) - arm, abs(p.y) - w);
        let dv = max(abs(p.x) - w, abs(p.y) - arm);
        d = min(dh, dv);
    } else if (kind == 2) {
        let diag = abs(p.x + p.y) * 0.70710678;
        d = diag - sz * 0.78;
    } else if (kind == 3) {
        d = (abs(p.x) + abs(p.y)) * 0.70710678 - sz;
    } else {
        d = abs(p.y) - sz * 0.85;
    }

    let cov = 1.0 - fx_sstep(-aa, aa, d);
    let bg = mix(vec3<f32>(0.025, 0.028, 0.036), src * 0.14, ctx.color_mix * 0.45);
    let fg = mix(ctx.tint * (0.45 + 0.75 * lum), src * (1.05 + 0.25 * ctx.param_b), ctx.color_mix);
    return clamp(mix(bg, fg, cov), vec3<f32>(0.0), vec3<f32>(1.0));
}

// --- Shared Studio-Grade Visual Craft Primitives (v2.3.0 Polish Council) ---

fn fx_mirror_uv(uv: vec2<f32>) -> vec2<f32> {
    let m = abs(vec2<f32>(1.0) - fract(uv * 0.5) * 2.0);
    return clamp(vec2<f32>(1.0) - m, vec2<f32>(0.0005), vec2<f32>(0.9995));
}

fn fx_adaptive_exposure(rgb: vec3<f32>, local_mean_luma: f32) -> vec3<f32> {
    let c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let m = clamp(local_mean_luma, 0.0, 1.0);
    let pk = max(c.r, max(c.g, c.b));
    let lift = 0.78 * (1.0 - fx_sstep(0.06, 0.46, m));
    let reserve = 0.12 * fx_sstep(0.54, 0.92, m);
    return clamp(c * ((1.0 + lift * (1.0 - pk)) * (1.0 - reserve)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_bright_pass(c: vec3<f32>, t: f32) -> vec3<f32> {
    let k = max(fx_luma(c), 0.72 * max(c.r, max(c.g, c.b)));
    return c * fx_sstep(t - 0.09, t + 0.09, k);
}

fn fx_local_bloom(uv: vec2<f32>, radius_px: f32, threshold: f32) -> vec3<f32> {
    let d = vec2<f32>(clamp(radius_px, 0.5, 12.0) * fx_px_scale()) / fx_res();
    let a = vec2<f32>(d.x, -d.y);
    let t = clamp(threshold, 0.12, 0.91);
    let mid = fx_bright_pass(fx_sample(uv), t);
    let q = fx_bright_pass(fx_sample(uv + d), t)
          + fx_bright_pass(fx_sample(uv - d), t)
          + fx_bright_pass(fx_sample(uv + a), t)
          + fx_bright_pass(fx_sample(uv - a), t);
    return mid * 0.36 + q * 0.16;
}

fn fx_overlay_composite(
    src_rgb: vec3<f32>,
    glyph_mask: f32,
    glyph_rgb: vec3<f32>,
    glow_rgb: vec3<f32>,
    bg_keep: f32
) -> vec3<f32> {
    let b = clamp(src_rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * clamp(bg_keep, 0.0, 1.0);
    let m = clamp(glyph_mask, 0.0, 1.0);
    let ink = clamp(glyph_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let light = b + (vec3<f32>(1.0) - b) * ink;
    let neg = fx_sstep(0.48, 0.76, fx_luma(b)) *
              (1.0 - fx_sstep(0.16, 0.45, fx_luma(ink)));
    let core = mix(b, mix(light, ink, neg), m);
    let g = clamp(glow_rgb, vec3<f32>(0.0), vec3<f32>(0.65));
    return clamp(core + (vec3<f32>(1.0) - core) * g * (1.0 - 0.85 * m), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn fx_paper_substrate(uv: vec2<f32>, paper_rgb: vec3<f32>, grain_amt: f32) -> vec3<f32> {
    let p = floor(uv * fx_res());
    let tooth = fx_ign(p) - fx_ign(p + vec2<f32>(17.0, 31.0));
    let fiber = fx_hash21(floor(p / vec2<f32>(5.0, 2.0))) - 0.5;
    let v = (0.055 * tooth + 0.032 * fiber) * clamp(grain_amt, 0.0, 1.0);
    return clamp(paper_rgb + vec3<f32>(v), vec3<f32>(0.0), vec3<f32>(1.0));
}

struct FxFacet {
    site: vec2<f32>,
    edge: f32,
    id: vec2<f32>,
};

fn fx_voronoi_crisp(p: vec2<f32>, jitter: f32) -> FxFacet {
    let base = floor(p);
    let j = 0.60 * clamp(jitter, 0.0, 1.0);
    var d1 = 100.0;
    var d2 = 100.0;
    var s1 = base;
    var s2 = base;
    var key = base;
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let k = base + vec2<f32>(f32(x), f32(y));
            let s = k + vec2<f32>(0.5) + (fx_hash22(k) - vec2<f32>(0.5)) * j;
            let v = s - p;
            let ds = dot(v, v);
            if (ds < d1) {
                d2 = d1;
                s2 = s1;
                d1 = ds;
                s1 = s;
                key = k;
            } else if (ds < d2) {
                d2 = ds;
                s2 = s;
            }
        }
    }
    let bis = 0.5 * (d2 - d1) / max(length(s2 - s1), 0.0001);
    return FxFacet(s1, bis, key);
}

fn fx_glass_refract(uv: vec2<f32>, normal_2d: vec2<f32>, ior: f32, disp: f32) -> vec3<f32> {
    let n = normal_2d * inverseSqrt(max(1.0, dot(normal_2d, normal_2d)));
    let z = sqrt(max(0.0, 1.0 - dot(n, n)));
    let ri = clamp(ior, 1.0, 2.0);
    let eta = 1.0 / ri;
    let ct = sqrt(max(0.0, 1.0 - eta * eta * dot(n, n)));
    let bend = max(0.0, ct - eta * z);
    let off = n * (24.0 * fx_px_scale() * bend) / fx_res();
    let u = fx_mirror_uv(uv - off);
    var c = fx_sample(u);
    if (disp > 0.0001) {
        let delta = off * (0.12 * clamp(disp, 0.0, 1.0) * (1.0 - z));
        c = vec3<f32>(
            fx_sample(fx_mirror_uv(u + delta)).r,
            c.g,
            fx_sample(fx_mirror_uv(u - delta)).b
        );
    }
    let a = (ri - 1.0) / (ri + 1.0);
    let q = 1.0 - z;
    let f = a * a + (1.0 - a * a) * q * q * q * q * q;
    let key = fx_sstep(0.28, 0.96, dot(n, vec2<f32>(-0.6, -0.8)));
    let rim = f * (0.20 + 0.78 * key) * fx_sstep(1.0, 1.05, ri);
    return clamp(mix(c, vec3<f32>(0.96, 0.985, 1.0), rim), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Build canonical per-pixel FxContext consumed by every `shaders/fx/modes/<slug>.wgsl`.
fn fx_make_ctx(uv: vec2<f32>) -> FxContext {
    let res = fx_res();
    let px_scale = fx_px_scale();
    let has_v2 = fx.c8.w >= 0.5;
    let mode = i32(floor(fx.c0.x + 0.5));
    let density = max(fx.c0.y, 1.0);
    let scale = max(fx.c0.z, 0.01);
    let pal_id = i32(floor(fx.c1.x + 0.5));
    let chroma = clamp(fx.c1.z, 0.0, 1.0);
    let color_mix = clamp(fx.c2.z, 0.0, 1.0);
    let tint = clamp(fx.c3.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    let speed = select(1.0, clamp(fx.c8.z, 0.1, 4.0), has_v2);
    let motion = select(0.0, clamp(fx.c14.z, 0.0, 1.0), has_v2);
    let param_a = select(0.5, clamp(fx.c14.w, 0.0, 1.0), has_v2);
    let param_b = select(0.5, clamp(fx.c15.x, 0.0, 1.0), has_v2);
    let param_c = select(0.5, clamp(fx.c15.y, 0.0, 1.0), has_v2);
    let focus_plane = select(0.5, clamp(fx.c15.z, 0.0, 1.0), has_v2);
    let depth_mode = select(0.0, clamp(fx.c15.w, 0.0, 1.0), has_v2);
    let t = fx_motion_phase(motion, speed);
    let rgb = fx_sample_rgb(uv, chroma);
    return FxContext(
        uv,
        res,
        px_scale,
        rgb,
        fx_luma(rgb),
        t,
        select(0.0, motion, motion > 0.0001),
        speed,
        scale,
        density,
        color_mix,
        chroma,
        param_a,
        param_b,
        param_c,
        focus_plane,
        depth_mode,
        pal_id,
        mode,
        tint
    );
}
