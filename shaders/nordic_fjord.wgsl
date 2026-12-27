// MIT — Rastra v2.1 Shared WGSL Standard Library (`shaders/rastra_std.wgsl`)
// Canonical Frame/Params ABI, sin-free hashes, simplex/value/ridged noise, curl warp,
// Voronoi, 2D SDF primitives, Oklab color mixing, AgX/ACES tonemapping, optical fwidth AA,
// min(res) aspect framing, safe smoothstep, and native-pixel triangular IGN dithering.

const RS_PI: f32 = 3.14159265359;
const RS_TAU: f32 = 6.28318530718;
const RS_SQRT3: f32 = 1.73205080757;

struct Frame {
    resolution: vec2<f32>,
    time: f32,
    dpr: f32,
    pointer: vec2<f32>,
    seed: f32,
    pad: f32,
};

struct Params {
    speed: f32,
    intensity: f32,
    scale: f32,
    hue_shift: f32,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> params: Params;

fn rs_res() -> vec2<f32> {
    return max(frame.resolution, vec2<f32>(1.0, 1.0));
}

fn rs_scale() -> f32 {
    return max(params.scale, 0.25);
}

fn rs_inten() -> f32 {
    return clamp(params.intensity, 0.0, 2.5);
}

// Safe time wrap keeping multi-day f32 precision crisp.
fn rs_t(t: f32) -> f32 {
    return t - floor(t / 4096.0) * 4096.0;
}

// Centered coordinates normalized by min(res.x, res.y): [-0.5, 0.5] fits 16:9, 32:9, and 9:16.
fn rs_coord(uv: vec2<f32>) -> vec2<f32> {
    let res = rs_res();
    return (uv * res - 0.5 * res) / min(res.x, res.y);
}

// Horizon/landscape coordinates: vertical [-0.5, 0.5], horizontal scaled by aspect.
fn rs_coord_aspect(uv: vec2<f32>) -> vec2<f32> {
    let res = rs_res();
    return vec2<f32>((uv.x - 0.5) * (res.x / res.y), uv.y - 0.5);
}

// Safe clamped smoothstep: guarantees edge0 < edge1 (eliminates WGSL/MSL UB).
fn rs_sstep(lo: f32, hi: f32, x: f32) -> f32 {
    let a = min(lo, hi);
    let b = max(lo, hi);
    let span = max(b - a, 1e-6);
    let u = clamp((x - a) / span, 0.0, 1.0);
    return u * u * (3.0 - 2.0 * u);
}

fn rs_sstep_inv(lo: f32, hi: f32, x: f32) -> f32 {
    return 1.0 - rs_sstep(lo, hi, x);
}

fn rs_pow_safe(x: f32, e: f32) -> f32 {
    return pow(max(x, 0.0), e);
}

fn rs_atan2_safe(y: f32, x: f32) -> f32 {
    let valid = (x * x + y * y) > 1e-10;
    return select(0.0, atan2(y, x), valid);
}

fn rs_rot2(a: f32) -> mat2x2<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat2x2<f32>(c, -s, s, c);
}

// Optical DPR multiplier keeping hairlines crisp on both 1x and 2x HiDPI/4K panels.
fn rs_dpr_optical() -> f32 {
    return mix(1.0, clamp(max(frame.dpr, 1.0), 1.0, 2.5), 0.55);
}

// fwidth-based anti-aliased edge, hairline, and grid/isoline helpers (crisp ±0.5 px filter).
fn rs_aa_step(edge: f32, x: f32) -> f32 {
    let w = max(fwidth(x), 1e-4) * 0.5;
    return rs_sstep(edge - w, edge + w, x);
}

fn rs_aa_fill(sd: f32) -> f32 {
    let w = max(fwidth(sd), 1e-4) * 0.5;
    return 1.0 - rs_sstep(-w, w, sd);
}

fn rs_aa_line(dist: f32, half_px: f32) -> f32 {
    let fw = max(fwidth(dist), 1e-4);
    let d_px = abs(dist) / fw;
    let h = half_px * rs_dpr_optical();
    return 1.0 - rs_sstep(max(h - 0.5, 0.0), h + 0.5, d_px);
}

fn rs_aa_grid(coord: f32, half_px: f32) -> f32 {
    let fw = max(fwidth(coord), 1e-4);
    let d = abs(fract(coord - 0.5) - 0.5) / fw;
    let h = half_px * rs_dpr_optical();
    return 1.0 - rs_sstep(max(h - 0.5, 0.0), h + 0.5, d);
}

// Sin-free deterministic hashes (identical across Apple Metal and Windows D3D11).
fn rs_hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + vec3<f32>(dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + vec3<f32>(33.33)));
    return fract((p3.x + p3.y) * p3.z);
}

fn rs_hash22(p: vec2<f32>) -> vec2<f32> {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + vec3<f32>(dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + vec3<f32>(33.33)));
    return fract((p3.xx + p3.yz) * p3.zy);
}

fn rs_grad2(cell: vec2<f32>) -> vec2<f32> {
    let h = rs_hash12(cell) * RS_TAU;
    return vec2<f32>(cos(h), sin(h));
}

// Smooth quintic value noise in [0, 1].
fn rs_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = rs_hash12(i);
    let b = rs_hash12(i + vec2<f32>(1.0, 0.0));
    let c = rs_hash12(i + vec2<f32>(0.0, 1.0));
    let d = rs_hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Smooth 2D Simplex gradient noise in [-1, 1] (isotropic, zero axis grid bias).
fn rs_snoise(p: vec2<f32>) -> f32 {
    let K1 = 0.366025404; // (sqrt(3) - 1) / 2
    let K2 = 0.211324865; // (3 - sqrt(3)) / 6
    let i = floor(p + vec2<f32>((p.x + p.y) * K1));
    let a = p - i + vec2<f32>((i.x + i.y) * K2);
    let m = step(a.y, a.x);
    let o = vec2<f32>(m, 1.0 - m);
    let b = a - o + vec2<f32>(K2);
    let c = a - vec2<f32>(1.0) + vec2<f32>(2.0 * K2);
    let h = max(vec3<f32>(0.5) - vec3<f32>(dot(a, a), dot(b, b), dot(c, c)), vec3<f32>(0.0));
    let n = h * h * h * h * vec3<f32>(
        dot(a, rs_grad2(i)),
        dot(b, rs_grad2(i + o)),
        dot(c, rs_grad2(i + vec2<f32>(1.0)))
    );
    return clamp(dot(n, vec3<f32>(70.0)), -1.0, 1.0);
}

// Fixed-octave simplex FBM in [0, 1].
fn rs_fbm3(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.54;
    for (var i = 0; i < 3; i = i + 1) {
        acc = acc + amp * (rs_snoise(p) * 0.5 + 0.5);
        p = vec2<f32>(p.x * 1.82 - p.y * 0.78, p.x * 0.78 + p.y * 1.82) + vec2<f32>(5.3, 2.7);
        amp = amp * 0.48;
    }
    return clamp(acc, 0.0, 1.0);
}

fn rs_fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.52;
    for (var i = 0; i < 4; i = i + 1) {
        acc = acc + amp * (rs_snoise(p) * 0.5 + 0.5);
        p = vec2<f32>(p.x * 1.84 - p.y * 0.76, p.x * 0.76 + p.y * 1.84) + vec2<f32>(7.1, 3.7);
        amp = amp * 0.49;
    }
    return clamp(acc, 0.0, 1.0);
}

// 5-octave high-resolution simplex FBM in [0, 1] for razor-sharp 2880x1800 / 4K detail.
fn rs_fbm5(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.50;
    for (var i = 0; i < 5; i = i + 1) {
        acc = acc + amp * (rs_snoise(p) * 0.5 + 0.5);
        p = vec2<f32>(p.x * 1.88 - p.y * 0.72, p.x * 0.72 + p.y * 1.88) + vec2<f32>(7.1, 3.7);
        amp = amp * 0.49;
    }
    return clamp(acc, 0.0, 1.0);
}

// Band-limited high-frequency micro-detail in [-1, 1] that stays crisp at 4K without aliasing thumbs.
fn rs_micro_detail(p: vec2<f32>, freq: f32) -> f32 {
    let q = p * freq;
    let fw = length(fwidth(q));
    let atten = 1.0 - rs_sstep(0.45, 1.35, fw);
    let n = rs_snoise(q) * 0.65 + rs_snoise(q * 2.07 + vec2<f32>(4.3, -2.9)) * 0.35;
    return n * atten;
}

fn rs_ridge3(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.56;
    for (var i = 0; i < 3; i = i + 1) {
        let r = 1.0 - abs(rs_snoise(p));
        acc = acc + amp * r * r;
        p = vec2<f32>(p.x * 1.92 - p.y * 0.62, p.x * 0.62 + p.y * 1.92) + vec2<f32>(4.1, 8.3);
        amp = amp * 0.48;
    }
    return clamp(acc, 0.0, 1.0);
}

// Divergence-free 2D curl vector field & domain warp (tight finite-diff eps for crisp 4K flow).
fn rs_curl(p: vec2<f32>) -> vec2<f32> {
    let e = 0.012;
    let dx = (rs_snoise(p + vec2<f32>(e, 0.0)) - rs_snoise(p - vec2<f32>(e, 0.0))) / (2.0 * e);
    let dy = (rs_snoise(p + vec2<f32>(0.0, e)) - rs_snoise(p - vec2<f32>(0.0, e))) / (2.0 * e);
    return vec2<f32>(dy, -dx);
}

fn rs_domain_warp(p: vec2<f32>, t: f32, amp: f32) -> vec2<f32> {
    let q = vec2<f32>(
        rs_snoise(p + vec2<f32>(t * 0.07, -t * 0.05)),
        rs_snoise(p + vec2<f32>(4.7 - t * 0.06, 2.3 + t * 0.04))
    );
    return p + q * amp;
}

// Sin-free Voronoi returning vec3(f1, f2 - f1, cell_hash).
fn rs_voronoi(p: vec2<f32>, t: f32, jitter: f32) -> vec3<f32> {
    let n = floor(p);
    let f = fract(p);
    var md1 = 8.0;
    var md2 = 8.0;
    var cid = 0.0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = rs_hash22(n + g);
            let pt = g + vec2<f32>(0.5) + jitter * sin(vec2<f32>(t * 0.42) + RS_TAU * o) - f;
            let d = dot(pt, pt);
            if (d < md1) {
                md2 = md1;
                md1 = d;
                cid = o.x;
            } else if (d < md2) {
                md2 = d;
            }
        }
    }
    let d1 = sqrt(max(md1, 0.0));
    let d2 = sqrt(max(md2, 0.0));
    return vec3<f32>(d1, max(d2 - d1, 0.0), cid);
}

// 2D SDF primitives.
fn rs_sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

fn rs_sd_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

fn rs_sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

fn rs_sd_ring(p: vec2<f32>, r: f32, half_t: f32) -> f32 {
    return abs(length(p) - r) - half_t;
}

fn rs_sd_hex(p_in: vec2<f32>, r: f32) -> f32 {
    let k = vec3<f32>(-0.866025404, 0.5, 0.577350269);
    var p = abs(p_in);
    p = p - 2.0 * min(dot(k.xy, p), 0.0) * k.xy;
    p = p - vec2<f32>(clamp(p.x, -k.z * r, k.z * r), r);
    return length(p) * sign(p.y);
}

// Color space: sRGB <-> linear, Oklab perceptual mixing, Rodrigues hue rotation.
fn rs_srgb_to_lin(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn rs_lin_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

fn rs_cbrt_pos(v: vec3<f32>) -> vec3<f32> {
    return pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.0 / 3.0));
}

fn rs_lin_to_oklab(c: vec3<f32>) -> vec3<f32> {
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let r = rs_cbrt_pos(vec3<f32>(l, m, s));
    return vec3<f32>(
        0.2104542553 * r.x + 0.7936177850 * r.y - 0.0040720468 * r.z,
        1.9779984951 * r.x - 2.4285922050 * r.y + 0.4505937099 * r.z,
        0.0259040371 * r.x + 0.7827717662 * r.y - 0.8086757660 * r.z
    );
}

fn rs_oklab_to_lin(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    );
}

fn rs_mix_oklab(a_srgb: vec3<f32>, b_srgb: vec3<f32>, t: f32) -> vec3<f32> {
    let la = rs_lin_to_oklab(rs_srgb_to_lin(a_srgb));
    let lb = rs_lin_to_oklab(rs_srgb_to_lin(b_srgb));
    return rs_lin_to_srgb(max(rs_oklab_to_lin(mix(la, lb, clamp(t, 0.0, 1.0))), vec3<f32>(0.0)));
}

fn rs_hue_shift(c: vec3<f32>, shift: f32) -> vec3<f32> {
    let ang = shift * RS_TAU;
    let k = vec3<f32>(0.57735027, 0.57735027, 0.57735027);
    let cs = cos(ang);
    return c * cs + cross(k, c) * sin(ang) + k * dot(k, c) * (1.0 - cs);
}

// ACES / AgX-style soft filmic highlight rolloff (for HDR luminous/dark scenes).
fn rs_tonemap_aces(x_in: vec3<f32>) -> vec3<f32> {
    let x = max(x_in, vec3<f32>(0.0));
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + vec3<f32>(b))) / (x * (c * x + vec3<f32>(d)) + vec3<f32>(e)), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Gentle shoulder rolloff preserving exact gallery pastel ground hexes below 0.90.
fn rs_soft_shoulder(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    let knee = vec3<f32>(0.90);
    let excess = max(x - knee, vec3<f32>(0.0));
    let rolled = knee + (vec3<f32>(0.10) * excess) / (excess + vec3<f32>(0.12));
    return min(x, rolled);
}

// Mandatory triangular-PDF Interleaved Gradient Noise anti-banding dither (native physical pixels).
fn rs_ign(px: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
}

fn rs_dither_tri(uv: vec2<f32>) -> f32 {
    let px = floor(uv * rs_res());
    return (rs_ign(px) - rs_ign(px + vec2<f32>(17.0, 31.0))) / 255.0;
}

// Final gallery output stage: hue rotation, highlight shoulder, triangular dither, clamp.
fn rs_finish(col_in: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    var col = rs_soft_shoulder(col_in);
    if (abs(params.hue_shift) > 0.0001) {
        col = rs_hue_shift(col, params.hue_shift);
    }
    col = col + vec3<f32>(rs_dither_tri(uv));
    return clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Aspect-balanced soft vignette (never stretched on 32:9 or 9:16).
fn rs_vignette(uv: vec2<f32>, inner: f32, outer: f32) -> f32 {
    let r = length(rs_coord(uv));
    return 1.0 - rs_sstep(inner, outer, r);
}

// Rastra Gallery Shader: Nordic Fjord (Atmospheric Horizons & Mist)
const K_C0: vec3<f32> = vec3<f32>(0.10500, 0.15800, 0.24800);
const K_C1: vec3<f32> = vec3<f32>(0.14500, 0.18500, 0.23500);
const K_C2: vec3<f32> = vec3<f32>(0.76500, 0.74500, 0.72500);
const K_CA: vec3<f32> = vec3<f32>(0.88500, 0.64500, 0.51500);
const K_P0: vec4<f32> = vec4<f32>(0.85000, 1.00000, 0.06000, 0.00000);
const K_P1: vec4<f32> = vec4<f32>(0.34000, 0.00000, 0.00000, 0.00000);
const K_MODE: i32 = 0;

// School 8 — Kernel 30: Nordic Fjord Mirror & Coastal Twilight (Nordic Fjord REWRITTEN)
// Fixed completely: zero floating grey box, aspect-invariant cliffs + serene mirror water.
fn k30_scene(p: vec2<f32>, horizon: f32, t: f32, sc: f32) -> vec3<f32> {
    let sky_t = clamp((horizon - p.y) / max(horizon + 0.5, 0.1), 0.0, 1.0);
    var col = rs_mix_oklab(K_C2, K_C0, rs_sstep(0.0, 1.0, sky_t));

    // Soft polar twilight glow along the horizon
    let hglow = exp(-abs(p.y - horizon) * 8.5) * exp(-abs(p.x) * 1.6);
    col = col + K_CA * hglow * K_P1.x;

    // Gentle high-altitude cirrus veil
    let cirrus = rs_fbm3(vec2<f32>(p.x * 1.4 * sc + t * 0.02, p.y * 4.2));
    col = col + K_C2 * rs_sstep(0.54, 0.88, cirrus) * (1.0 - sky_t) * 0.16;

    if (K_MODE == 0) {
        // Nordic Fjord: distant central glacial peak BEHIND flanking slate fjord walls!
        let ax = abs(p.x);
        let far_ridge = horizon - 0.04 - 0.13 * exp(-ax * ax * 3.8)
            - (rs_snoise(vec2<f32>(p.x * 2.2 * sc + 1.7, 3.1)) * 0.5 + 0.5) * 0.06;
        let far_mask = rs_aa_step(0.0, p.y - far_ridge);
        let far_col = rs_mix_oklab(K_C2, K_C1, 0.58);
        col = mix(col, far_col, clamp(far_mask * 0.82, 0.0, 0.90));

        // Flanking foreground fjord cliffs sweeping smoothly down into the channel (NO hard box!)
        let wall_rise = rs_sstep(0.16, 0.78, ax) * 0.44;
        let cliff_jag = (rs_ridge3(vec2<f32>(p.x * 1.8 * sc + 4.2, 0.9)) - 0.35) * 0.12 * rs_sstep(0.12, 0.45, ax);
        let cliff_edge = horizon - wall_rise - cliff_jag;
        let cliff_mask = rs_aa_step(0.0, p.y - cliff_edge);
        let rock_shade = 0.78 + 0.22 * rs_fbm3(vec2<f32>(p.x * 6.0 * sc, p.y * 8.0));
        col = mix(col, K_C1 * rock_shade, clamp(cliff_mask, 0.0, 1.0));
    } else {
        // Coastal Twilight: low distant headland silhouette on serene open sea
        let dx1 = (p.x - 0.32) * 2.8;
        let dx2 = (p.x + 0.42) * 2.2;
        let headland = horizon - 0.035 * exp(-(dx1 * dx1)) - 0.022 * exp(-(dx2 * dx2));
        let h_mask = rs_aa_step(0.0, p.y - headland);
        col = mix(col, K_C1 * 0.85, clamp(h_mask * 0.92, 0.0, 1.0));
    }
    return col;
}

fn shade(uv: vec2<f32>, t_in: f32) -> vec3<f32> {
    let sc = rs_scale();
    let inten = rs_inten();
    let t = rs_t(t_in) * K_P0.x + frame.seed * 0.3;
    let p = rs_coord_aspect(uv);
    let horizon = K_P0.z; // e.g. 0.06 in centered y (-0.5..0.5)

    // Compute both above-horizon and mirrored-water colors unconditionally (uniform fwidth!)
    let upper = k30_scene(p, horizon, t, sc);

    let depth = max(p.y - horizon, 0.0);
    let rip1 = sin(p.x * 16.0 * sc + depth * 65.0 - t * 0.85) * 0.008;
    let rip2 = rs_snoise(vec2<f32>(p.x * 6.0 * sc + t * 0.10, depth * 28.0 - t * 0.22)) * 0.014;
    let refl_p = vec2<f32>(p.x + (rip1 + rip2) * (0.4 + depth * 2.2), horizon - depth * 0.92);
    var water = k30_scene(refl_p, horizon, t, sc) * (0.86 - depth * 0.55);

    // Subtle specular twilight shimmer trail on water surface
    let shimmer = exp(-abs(p.x) * 4.5) * rs_sstep(0.25, 0.95, 0.5 + 0.5 * sin(depth * 110.0 - t * 1.4 + rip2 * 30.0));
    water = water + K_CA * shimmer * 0.14 * min(inten, 1.5);
    water = rs_mix_oklab(water, K_C0 * 0.72, clamp(depth * 0.85, 0.0, 0.65));

    let water_mask = rs_aa_step(0.0, p.y - horizon);
    var col = mix(upper, water, water_mask);

    // Whisper-thin mist along the waterline
    let wline = exp(-abs(p.y - horizon) * 60.0) * 0.22;
    col = mix(col, K_C2, clamp(wline, 0.0, 0.35));
    col = rs_tonemap_aces(col * (0.96 + 0.12 * min(inten, 1.5)));

    return rs_finish(col, uv);
}

@vertex
fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(frame.resolution, vec2<f32>(1.0, 1.0));
    let t = frame.time * max(params.speed, 0.0);
    return vec4<f32>(shade(uv, t), 1.0);
}
