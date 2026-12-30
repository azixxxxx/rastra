// GLSL ES 3.00 ports of real Rastra v2.4.2 WGSL math.
// Scene shaders: shaders/solar_corona.wgsl (Kernel 11 lineage) and
// shaders/kernels/k14_bauhaus_planes.wgsl ("Bauhaus Kinetic Planes", catalog kernel_idx 12).
// FX modes: shaders/fx/modes/{animated_ascii,iso_extrude,fluted_glass,shape_dots}.wgsl.
// Shared helpers ported from shaders/rastra_std.wgsl and shaders/fx/common/fx_std.wgsl.
// Browser demonstration only — the desktop engine compiles the original WGSL via naga.

export const VERT = `#version 300 es
precision highp float;
out vec2 v_uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  v_uv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

// ---------------------------------------------------------------------------
// Scene pass: Solar Corona + Bauhaus Kinetic Planes (rastra_std.wgsl ports)
// ---------------------------------------------------------------------------
export const SCENE_FRAG = `#version 300 es
precision highp float;
uniform vec2 u_res;
uniform float u_time;
uniform vec2 u_pointer;
uniform float u_scale;
uniform float u_intensity;
uniform float u_seed;
uniform float u_dpr;
uniform int u_scene;
in vec2 v_uv;
out vec4 fragColor;

#define PI 3.14159265359
#define TAU 6.28318530718

float rs_sstep(float lo, float hi, float x) {
  float a = min(lo, hi);
  float b = max(lo, hi);
  float span = max(b - a, 1e-6);
  float u = clamp((x - a) / span, 0.0, 1.0);
  return u * u * (3.0 - 2.0 * u);
}
float rs_t(float t) { return t - floor(t / 4096.0) * 4096.0; }
vec2 rs_coord(vec2 uv) {
  vec2 res = max(u_res, vec2(1.0));
  return (uv * res - 0.5 * res) / min(res.x, res.y);
}
float rs_hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.x, p.y, p.x) * 0.1031);
  p3 += vec3(dot(p3, vec3(p3.y, p3.z, p3.x) + 33.33));
  return fract((p3.x + p3.y) * p3.z);
}
vec2 rs_grad2(vec2 cell) {
  float h = rs_hash12(cell) * TAU;
  return vec2(cos(h), sin(h));
}
float rs_snoise(vec2 p) {
  const float K1 = 0.366025404;
  const float K2 = 0.211324865;
  vec2 i = floor(p + vec2((p.x + p.y) * K1));
  vec2 a = p - i + vec2((i.x + i.y) * K2);
  float m = step(a.y, a.x);
  vec2 o = vec2(m, 1.0 - m);
  vec2 b = a - o + vec2(K2);
  vec2 c = a - vec2(1.0) + vec2(2.0 * K2);
  vec3 h = max(vec3(0.5) - vec3(dot(a, a), dot(b, b), dot(c, c)), vec3(0.0));
  vec3 n = h * h * h * h * vec3(
    dot(a, rs_grad2(i)),
    dot(b, rs_grad2(i + o)),
    dot(c, rs_grad2(i + vec2(1.0)))
  );
  return clamp(dot(n, vec3(70.0)), -1.0, 1.0);
}
float rs_atan2_safe(float y, float x) {
  return (x * x + y * y) > 1e-10 ? atan(y, x) : 0.0;
}
float rs_pow_safe(float x, float e) { return pow(max(x, 0.0), e); }
mat2 rs_rot2(float a) {
  float c = cos(a);
  float s = sin(a);
  return mat2(c, -s, s, c);
}
float rs_dpr_optical() { return mix(1.0, clamp(max(u_dpr, 1.0), 1.0, 2.5), 0.55); }
float rs_aa_fill(float sd) {
  float w = max(fwidth(sd), 1e-4) * 0.5;
  return 1.0 - rs_sstep(-w, w, sd);
}
float rs_aa_line(float dist, float half_px) {
  float fw = max(fwidth(dist), 1e-4);
  float d_px = abs(dist) / fw;
  float h = half_px * rs_dpr_optical();
  return 1.0 - rs_sstep(max(h - 0.5, 0.0), h + 0.5, d_px);
}
float rs_aa_grid(float coord, float half_px) {
  float fw = max(fwidth(coord), 1e-4);
  float d = abs(fract(coord - 0.5) - 0.5) / fw;
  float h = half_px * rs_dpr_optical();
  return 1.0 - rs_sstep(max(h - 0.5, 0.0), h + 0.5, d);
}
float rs_sd_circle(vec2 p, float r) { return length(p) - r; }
float rs_sd_box(vec2 p, vec2 b) {
  vec2 q = abs(p) - b;
  return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0);
}
vec3 rs_tonemap_aces(vec3 x) {
  x = max(x, vec3(0.0));
  return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}
vec3 rs_soft_shoulder(vec3 c) {
  vec3 x = max(c, vec3(0.0));
  vec3 knee = vec3(0.90);
  vec3 excess = max(x - knee, vec3(0.0));
  vec3 rolled = knee + (vec3(0.10) * excess) / (excess + vec3(0.12));
  return min(x, rolled);
}
float rs_ign(vec2 px) {
  return fract(52.9829189 * fract(dot(px, vec2(0.06711056, 0.00583715))));
}
float rs_dither_tri(vec2 uv) {
  vec2 px = floor(uv * max(u_res, vec2(1.0)));
  return (rs_ign(px) - rs_ign(px + vec2(17.0, 31.0))) / 255.0;
}
vec3 rs_finish(vec3 col, vec2 uv) {
  col = rs_soft_shoulder(col);
  col += vec3(rs_dither_tri(uv));
  return clamp(col, 0.0, 1.0);
}
float rs_vignette(vec2 uv, float inner, float outer) {
  float r = length(rs_coord(uv));
  return 1.0 - rs_sstep(inner, outer, r);
}

// Solar Corona — shaders/solar_corona.wgsl constants:
// K_C0(0.052,0.058,0.072) K_C1(0.32,0.24,0.20) K_C2(0.97,0.84,0.58) K_CA(0.86,0.36,0.22)
// K_P0(1.0,0.21,5.2,0.17) K_P1(0.24,0.18,0.60,-0.70)
vec3 shade_solar(vec2 uv, float t_in) {
  float sc = max(u_scale, 0.25);
  float inten = clamp(u_intensity, 0.0, 2.5);
  float t = rs_t(t_in) * 1.0 + u_seed * 0.5;
  vec2 p = rs_coord(uv) * sc + (u_pointer - vec2(0.5)) * 0.03;

  float r = length(p);
  float ang = rs_atan2_safe(p.y, p.x);
  float radius = 0.21;

  vec2 cs = vec2(cos(ang), sin(ang));
  float rays1 = rs_snoise(cs * 3.2 + vec2(t * 0.12, -t * 0.09)) * 0.5 + 0.5;
  float rays2 = rs_snoise(cs * 6.5 - vec2(t * 0.18, r * 3.4)) * 0.5 + 0.5;
  float rays = rays1 * 0.65 + rays2 * 0.35;

  float out_r = max(r - radius, 0.0);
  float corona = exp(-out_r * (5.2 - rays * 1.75)) * rs_sstep(radius - 0.012, radius + 0.020, r);
  float inner_rim = exp(-abs(r - radius) * 52.0);
  float disc = rs_aa_fill(r - radius);

  const vec3 K_C0 = vec3(0.052, 0.058, 0.072);
  const vec3 K_C1 = vec3(0.32, 0.24, 0.20);
  const vec3 K_C2 = vec3(0.97, 0.84, 0.58);
  const vec3 K_CA = vec3(0.86, 0.36, 0.22);

  vec3 col = K_C0 * (0.86 + 0.14 * rs_vignette(uv, 0.25, 1.05));
  col += K_CA * rs_pow_safe(corona, 1.35) * 0.92 * inten;
  col += K_C2 * (inner_rim * 0.88 + rs_pow_safe(corona, 2.35) * 0.58) * inten;

  vec2 pv = p + vec2(1e-5, 0.0);
  vec2 pdir = pv / max(length(pv), 1e-6);
  float crescent = rs_sstep(0.15, 0.95, dot(pdir, vec2(0.60, -0.70)))
    * rs_sstep(radius * 0.72, radius, r);
  vec3 disc_col = K_C0 * 0.48 + K_C1 * crescent * 0.18;
  col = mix(col, disc_col, clamp(disc * 0.97, 0.0, 1.0));

  float halo_ring = rs_aa_line(r - (radius + 0.17), 0.75);
  col += K_C2 * halo_ring * 0.24 * inten;

  col = rs_tonemap_aces(col * 1.12);
  return rs_finish(col, uv);
}

// Bauhaus Kinetic Planes — shaders/kernels/k14_bauhaus_planes.wgsl with catalog spec
// "bauhaus_kinetic_planes": K_C0(0.925,0.916,0.896) K_C1(0.149,0.325,0.722)
// K_C2(0.820,0.690,0.240) K_CA(0.851,0.373,0.263) K_P0(0.58,0,0,0.15) K_MODE=0
vec3 shade_dessau(vec2 uv, float t_in) {
  float sc = max(u_scale, 0.25);
  float inten = clamp(u_intensity, 0.0, 2.5);
  float t = rs_t(t_in) * 0.58 + u_seed * 0.3;
  vec2 p = rs_coord(uv) * sc;

  const vec3 K_C0 = vec3(0.925, 0.916, 0.896);
  const vec3 K_C1 = vec3(0.149, 0.325, 0.722);
  const vec3 K_C2 = vec3(0.820, 0.690, 0.240);
  const vec3 K_CA = vec3(0.851, 0.373, 0.263);

  vec3 col = K_C0;
  vec3 grid_ink = vec3(0.10, 0.11, 0.13);

  float bg_grid = max(rs_aa_grid(p.x * 12.0, 0.58), rs_aa_grid(p.y * 12.0, 0.58));
  col = mix(col, grid_ink, clamp(bg_grid * 0.12, 0.0, 0.25));

  vec2 c_pos = vec2(0.14 * sin(t * 0.48), 0.09 * cos(t * 0.36));
  float m1 = rs_aa_fill(rs_sd_circle(p - c_pos, 0.21));
  col = mix(col, K_CA, clamp(m1 * 0.86 * min(inten, 1.25), 0.0, 0.92));

  vec2 s_off = vec2(-0.19 + 0.08 * cos(t * 0.32), 0.07 * sin(t * 0.42));
  vec2 s_rot = rs_rot2(t * 0.18 + 0.15) * (p - s_off);
  float m2 = rs_aa_fill(rs_sd_box(s_rot, vec2(0.155, 0.155)));
  col = mix(col, K_C1, clamp(m2 * 0.82 * min(inten, 1.25), 0.0, 0.90));

  vec2 b_off = vec2(0.21 - 0.07 * sin(t * 0.28), -0.14 + 0.06 * cos(t * 0.35));
  vec2 b_rot = rs_rot2(-t * 0.14 + 0.52) * (p - b_off);
  float m3 = rs_aa_fill(rs_sd_box(b_rot, vec2(0.22, 0.078)));
  col = mix(col, K_C2, clamp(m3 * 0.84 * min(inten, 1.25), 0.0, 0.90));

  float frame_rule = rs_aa_line(rs_sd_box(p, vec2(0.42, 0.34)), 0.85);
  float circ_outline = rs_aa_line(rs_sd_circle(p - c_pos, 0.25), 0.78);
  col = mix(col, grid_ink, clamp(max(frame_rule * 0.42, circ_outline * 0.35), 0.0, 0.65));

  return rs_finish(col, uv);
}

void main() {
  vec2 uv = v_uv;
  vec3 col = u_scene == 1 ? shade_dessau(uv, u_time) : shade_solar(uv, u_time);
  fragColor = vec4(col, 1.0);
}`;

// ---------------------------------------------------------------------------
// FX pass: ORIGINAL / ASCII / ISO EXTRUDE / FLUTED GLASS / DOT MATRIX
// Ports of shaders/fx/modes/*.wgsl operating on the scene texture.
// ---------------------------------------------------------------------------
export const FX_FRAG = `#version 300 es
precision highp float;
uniform sampler2D u_tex;
uniform vec2 u_res;
uniform float u_time;
uniform float u_px;
uniform int u_fx;
uniform float u_density;
uniform float u_scale;
uniform float u_param;
uniform float u_wipe;
uniform float u_ab;
uniform vec3 u_tint;
uniform float u_color_mix;
in vec2 v_uv;
out vec4 fragColor;

float fx_sstep(float lo, float hi, float x) {
  float a = min(lo, hi);
  float b = max(lo, hi);
  float span = max(b - a, 1e-6);
  float t = clamp((x - a) / span, 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}
float fx_pow_safe(float x, float e) { return pow(max(x, 1e-6), max(e, 0.0)); }
float fx_luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
float fx_hash21(vec2 p) {
  vec2 pm = p - floor(p / 289.0) * 289.0;
  vec2 q = fract(pm * vec2(123.34, 456.21));
  vec2 r = q + vec2(dot(q, q + vec2(45.32, 45.32)));
  return fract(r.x * r.y);
}
vec2 fx_norm_safe(vec2 v, vec2 fallback) {
  float l2 = dot(v, v);
  return l2 > 1e-10 ? v * inversesqrt(max(l2, 1e-12)) : fallback;
}
float fx_seg_dist(vec2 p, vec2 a, vec2 b) {
  vec2 pa = p - a;
  vec2 ba = b - a;
  float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
  return length(pa - ba * h);
}
vec3 fx_sample(vec2 uv) {
  return texture(u_tex, clamp(uv, vec2(0.0), vec2(1.0))).rgb;
}
vec2 fx_mirror_uv(vec2 uv) {
  vec2 m = abs(vec2(1.0) - fract(uv * 0.5) * 2.0);
  return clamp(vec2(1.0) - m, vec2(0.0005), vec2(0.9995));
}
vec3 fx_adaptive_exposure(vec3 rgb, float local_mean_luma) {
  vec3 c = clamp(rgb, 0.0, 1.0);
  float m = clamp(local_mean_luma, 0.0, 1.0);
  float pk = max(c.r, max(c.g, c.b));
  float lift = 0.78 * (1.0 - fx_sstep(0.06, 0.46, m));
  float reserve = 0.12 * fx_sstep(0.54, 0.92, m);
  return clamp(c * ((1.0 + lift * (1.0 - pk)) * (1.0 - reserve)), 0.0, 1.0);
}
vec3 fx_soft_shoulder(vec3 c_in) {
  vec3 c = max(c_in, vec3(0.0));
  float peak = max(c.r, max(c.g, c.b));
  float excess = max(peak - 0.86, 0.0);
  float rolled = 0.86 + (0.14 * excess) / (excess + 0.14);
  float gain = peak > 0.86 ? rolled / max(peak, 1e-5) : 1.0;
  return clamp(c * gain, 0.0, 1.0);
}

// --- ASCII: animated_ascii.wgsl (static glyph selection, vector SDF glyphs) ---
float ascii_glyph(int id, vec2 p, float rx, float ry, float sw) {
  float d = 100.0;
  if (id == 1) {
    d = length(p - vec2(0.0, ry * 0.42)) - sw * 1.25;
  } else if (id == 2) {
    float d1 = length(p - vec2(0.0, -ry * 0.36));
    float d2 = length(p - vec2(0.0, ry * 0.36));
    d = min(d1, d2) - sw * 1.15;
  } else if (id == 3 || id == 11) {
    float ex = id == 11 ? rx * 0.92 : rx * 0.72;
    d = fx_seg_dist(p, vec2(-ex, 0.0), vec2(ex, 0.0)) - sw;
  } else if (id == 4) {
    float ex = rx * 0.78;
    float dy = ry * 0.28;
    d = min(fx_seg_dist(p, vec2(-ex, -dy), vec2(ex, -dy)),
            fx_seg_dist(p, vec2(-ex, dy), vec2(ex, dy))) - sw;
  } else if (id == 5) {
    d = min(fx_seg_dist(p, vec2(-rx * 0.80, 0.0), vec2(rx * 0.80, 0.0)),
            fx_seg_dist(p, vec2(0.0, -ry * 0.68), vec2(0.0, ry * 0.68))) - sw;
  } else if (id == 6) {
    float ex = rx * 0.72;
    float ey = ry * 0.64;
    d = min(fx_seg_dist(p, vec2(-ex, -ey), vec2(ex, ey)),
            fx_seg_dist(p, vec2(-ex, ey), vec2(ex, -ey))) - sw;
  } else if (id == 7) {
    float ex = rx * 0.72;
    float ey = ry * 0.56;
    float d1 = fx_seg_dist(p, vec2(-ex, -ey), vec2(ex, ey));
    float d2 = fx_seg_dist(p, vec2(-ex, ey), vec2(ex, -ey));
    float d3 = fx_seg_dist(p, vec2(0.0, -ry * 0.78), vec2(0.0, ry * 0.78));
    d = min(min(d1, d2), d3) - sw * 0.92;
  } else if (id == 8) {
    float vx = rx * 0.36;
    float hy = ry * 0.30;
    float dv1 = fx_seg_dist(p, vec2(-vx, -ry * 0.80), vec2(-vx, ry * 0.80));
    float dv2 = fx_seg_dist(p, vec2(vx, -ry * 0.80), vec2(vx, ry * 0.80));
    float dh1 = fx_seg_dist(p, vec2(-rx * 0.82, -hy), vec2(rx * 0.82, -hy));
    float dh2 = fx_seg_dist(p, vec2(-rx * 0.82, hy), vec2(rx * 0.82, hy));
    d = min(min(dv1, dv2), min(dh1, dh2)) - sw * 0.88;
  } else if (id == 9) {
    float r_out = min(rx * 0.86, ry * 0.76);
    float r_in = r_out * 0.42;
    float outer = abs(length(p) - r_out) - sw * 0.92;
    float inner = abs(length(p) - r_in) - sw * 0.85;
    float stem = fx_seg_dist(p, vec2(r_in, -r_in * 0.5), vec2(r_out * 0.92, r_in * 0.7)) - sw * 0.85;
    d = min(min(outer, inner), stem);
  } else if (id == 10) {
    d = fx_seg_dist(p, vec2(0.0, -ry * 0.92), vec2(0.0, ry * 0.92)) - sw;
  } else if (id == 12) {
    d = fx_seg_dist(p, vec2(-rx * 0.84, ry * 0.84), vec2(rx * 0.84, -ry * 0.84)) - sw;
  } else if (id == 13) {
    d = fx_seg_dist(p, vec2(-rx * 0.84, -ry * 0.84), vec2(rx * 0.84, ry * 0.84)) - sw;
  }
  return d;
}

vec3 fx_ascii(vec2 uv, vec3 src) {
  float cell_mult = mix(0.76, 1.52, u_param);
  float cell_w = clamp((u_res.x * u_scale / max(u_density, 16.0)) * cell_mult, 8.0 * u_px, 34.0 * u_px);
  vec2 cell_size = vec2(cell_w, cell_w * 1.38);
  vec2 grid = (uv * u_res) / cell_size;
  vec2 cid = floor(grid);
  vec2 local = grid - cid;
  vec2 p_px = (local - vec2(0.5, 0.5)) * cell_size;

  vec2 cell_uv = clamp((cid + vec2(0.5, 0.5)) * cell_size / u_res, vec2(0.0), vec2(1.0));
  vec2 q = (cell_size * 0.35) / u_res;
  vec3 c0 = fx_sample(cell_uv);
  vec3 c1 = fx_sample(cell_uv + vec2(-q.x, -q.y));
  vec3 c2 = fx_sample(cell_uv + vec2(q.x, -q.y));
  vec3 c3 = fx_sample(cell_uv + vec2(-q.x, q.y));
  vec3 c4 = fx_sample(cell_uv + vec2(q.x, q.y));

  float l0 = fx_luma(c0);
  float l1 = fx_luma(c1);
  float l2 = fx_luma(c2);
  float l3 = fx_luma(c3);
  float l4 = fx_luma(c4);
  float mean_luma = clamp(l0 * 0.36 + (l1 + l2 + l3 + l4) * 0.16, 0.0, 1.0);
  float gx = (l2 + l4) - (l1 + l3);
  float gy = (l3 + l4) - (l1 + l2);
  float cell_edge = clamp(length(vec2(gx, gy)) * 0.70710678, 0.0, 1.0);
  vec3 cell_rgb = c0 * 0.50 + (c1 + c2 + c3 + c4) * 0.125;

  float raw_cell_peak = max(cell_rgb.r, max(cell_rgb.g, cell_rgb.b));
  float raw_px_peak = max(src.r, max(src.g, src.b));
  vec3 cell_exp = mix(cell_rgb, fx_adaptive_exposure(cell_rgb, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
  vec3 src_exp = mix(src, fx_adaptive_exposure(src, mix(fx_luma(src), mean_luma, 0.45)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

  float l_exp = fx_luma(cell_exp);
  float p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
  float vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);
  float e_gate = fx_sstep(0.03, 0.16, cell_edge);
  float drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);

  float is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, vivid));
  float vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.18 * e_gate);

  float pos_density = clamp(drive * 8.6 + 0.8, 1.0, 9.0);
  float neg_density = clamp((1.05 - mean_luma * 0.88) * 6.5 + e_gate * 3.2, 1.0, 8.0);
  float glyph_f = mix(pos_density, neg_density, is_bright_bg);

  int glyph_id = int(clamp(floor(glyph_f + 0.5), 1.0, 9.0));
  if (cell_edge > 0.14) {
    float tx = -gy;
    float ty = gx;
    float atx = abs(tx);
    float aty = abs(ty);
    if (aty > atx * 2.25) { glyph_id = 10; }
    else if (atx > aty * 2.25) { glyph_id = 11; }
    else if (tx * ty < 0.0) { glyph_id = 12; }
    else { glyph_id = 13; }
  }

  float rx = cell_size.x * 0.36;
  float ry = cell_size.y * 0.35;
  float sw_hi = min(1.35 * u_px, cell_w * 0.13);
  float sw = clamp(0.56 * u_px + 0.032 * cell_w, min(0.48, sw_hi), sw_hi);

  float d_px = ascii_glyph(glyph_id, p_px, rx, ry, sw);
  float glyph_mask = (1.0 - fx_sstep(-0.46, 0.46, d_px)) * vis;

  vec3 chroma_pop = max(mix(vec3(l_exp), cell_exp, 1.30), vec3(0.0));
  vec3 pos_photo = clamp(mix(chroma_pop * (1.14 + 0.32 * u_param), vec3(1.0, 0.99, 0.96), fx_sstep(0.66, 0.94, drive) * 0.34), 0.0, 1.0);
  vec3 pos_mono = clamp(u_tint * (0.42 + 0.80 * drive), 0.0, 1.0);
  vec3 pos_ink = mix(pos_mono, pos_photo, u_color_mix);
  vec3 neg_ink = clamp(mix(cell_exp * 0.22, vec3(0.06, 0.09, 0.15), 0.52), 0.03, 0.26);

  float bg_keep = mix(0.84, 0.94, u_param * 0.4 + 0.3);
  vec3 base_photo = clamp(src_exp * mix(bg_keep, 0.96, is_bright_bg), 0.0, 1.0);
  vec3 pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), glyph_mask * 0.94), 0.0, 1.0);
  float neg_alpha = glyph_mask * mix(0.62, 0.42, fx_sstep(0.76, 0.98, mean_luma));
  vec3 neg_comp = mix(base_photo, neg_ink, neg_alpha);
  vec3 col = mix(pos_comp, neg_comp, is_bright_bg);

  float d_out = max(d_px, 0.0);
  float bound_fade = 1.0 - fx_sstep(0.32 * cell_w, 0.48 * cell_w, length(p_px));
  vec3 glow_rgb = pos_ink
    * (0.26 * fx_sstep(0.48, 0.88, drive) / (1.0 + 3.4 * d_out * d_out))
    * (0.45 + 0.65 * u_param)
    * bound_fade
    * (1.0 - is_bright_bg)
    * (1.0 - glyph_mask * 0.88);
  col += (vec3(1.0) - col) * clamp(glow_rgb, 0.0, 0.42);

  return fx_soft_shoulder(col);
}

// --- ISO EXTRUDE: iso_extrude.wgsl (4-row painter's pass, static light) ---
vec3 fx_iso(vec2 uv, vec3 src) {
  float pxs = max(1.0, u_px);
  float param_a = 0.55; // HEIGHT
  float param_b = 0.50; // GRID
  float param_c = 0.60; // LIGHT
  float grid_cols = clamp(
    mix(52.0, 108.0, param_b) * (u_density / 64.0) / clamp(u_scale, 0.55, 1.8),
    30.0, 148.0
  );
  float cell_px = clamp(u_res.x / grid_cols, 8.5 * pxs, 34.0 * pxs);
  float wh = cell_px * 0.64;
  float hh = wh * 0.57735027;
  float inv_wh = 1.0 / max(wh, 1.0);
  float inv_hh = 1.0 / max(hh, 1.0);

  vec2 px = uv * u_res;
  float lx = px.x * inv_wh;
  float ly = px.y * inv_hh;

  float height_gain = mix(0.58, 1.32, param_a);
  float light_ang = -2.28 + (param_c - 0.5) * 1.40;
  vec2 rim_dir = vec2(cos(light_ang), sin(light_ang));
  float light_gain = mix(0.72, 1.32, param_c);
  float bevel_gain = mix(0.75, 1.28, param_c);
  float sat_boost = 1.12 + 0.22 * param_c;
  float prism_r = 0.89;

  vec3 acc_col = vec3(0.010, 0.013, 0.022);

  int s_base = int(floor(ly));
  for (int s_off = 0; s_off <= 3; s_off++) {
    int s = s_base + s_off;
    float parity = float(s & 1);
    int k_start = int(floor((lx - parity) * 0.5)) * 2 + (s & 1);

    for (int k_idx = 0; k_idx < 2; k_idx++) {
      int k = k_start + k_idx * 2;
      float dx = lx - float(k);
      float px_horiz = (abs(dx) - prism_r) * wh;

      if (px_horiz >= 2.6 * pxs) { continue; }
      float dy = ly - float(s);

      float ci = float((s + k) >> 1);
      float cj = float((s - k) >> 1);
      vec2 col_id = vec2(ci, cj);

      vec2 base_px = vec2(float(k) * wh, float(s) * hh);
      vec2 col_uv = clamp(base_px / u_res, vec2(0.0), vec2(1.0));
      vec3 src_c = fx_sample(col_uv);
      float lum_raw = clamp(fx_luma(src_c), 0.0, 1.0);
      float max_raw = max(src_c.r, max(src_c.g, src_c.b));
      float drive_raw = max(lum_raw, 0.78 * max_raw);

      float h_seed = fx_hash21(col_id + vec2(19.3, 47.7));

      float lum_curve = drive_raw * 0.68 + fx_pow_safe(drive_raw, 1.45) * 0.32;
      float base_h = (0.06 + lum_curve * 1.88) * height_gain
        + (h_seed - 0.5) * 0.05 * fx_sstep(0.04, 0.18, drive_raw);
      float h = clamp(base_h, 0.06, 2.10);

      float px_top = -(dy + h + prism_r - abs(dx)) * (wh * 0.5);
      float px_bot = (dy - (prism_r - abs(dx))) * (wh * 0.5);
      float d_sil_px = max(px_horiz, max(px_top, px_bot));

      if (d_sil_px > -0.6 && d_sil_px < 2.6 * pxs) {
        float drop_ao = (1.0 - fx_sstep(0.0, 2.6 * pxs, max(d_sil_px, 0.0))) * (0.30 * bevel_gain);
        acc_col *= (1.0 - drop_ao);
      }

      if (d_sil_px > 0.70) { continue; }

      float dark_guard = fx_sstep(0.035, 0.16, drive_raw);
      vec3 rich_rgb = mix(vec3(lum_raw), src_c, sat_boost);
      vec3 mono_col = u_tint * (0.04 + 0.96 * lum_raw);
      vec3 albedo = mix(mono_col, rich_rgb, u_color_mix);

      float y_ridge = -h + prism_r - abs(dx);
      float d_ridge_px = (dy - y_ridge) * (wh * 0.5);
      float d_center_px = dx * wh;

      float is_wall = fx_sstep(-0.45, 0.45, d_ridge_px);
      float is_right = fx_sstep(-0.45, 0.45, d_center_px);

      vec2 top_local = vec2(dx, dy + h);
      float top_edge_px = (prism_r - (abs(top_local.x) + abs(top_local.y))) * (wh * 0.5);
      float top_grad = clamp(dot(top_local, rim_dir) * 0.48 + 0.5, 0.0, 1.0);
      float top_gain = mix(1.04, 1.12, light_gain * 0.5);
      vec3 top_base = albedo * vec3(top_gain, top_gain * 0.995, top_gain * 0.985) * (0.95 + 0.10 * top_grad);

      float bevel_w = clamp(0.95 * pxs * bevel_gain, 0.70, 1.9 * pxs);
      float top_rim_band = 1.0 - fx_sstep(0.0, bevel_w, max(top_edge_px, 0.0));
      vec2 top_dir = fx_norm_safe(top_local, vec2(0.0, -1.0));
      float top_rim_lit = clamp(dot(top_dir, rim_dir) * 0.58 + 0.50, 0.14, 1.0);
      float ridge_bevel = 1.0 - fx_sstep(0.0, bevel_w, abs(d_ridge_px));
      vec3 spec_col = mix(albedo + vec3(0.28), vec3(0.97, 0.99, 1.0), 0.52);

      float hi_top = fx_sstep(0.68, 0.90, lum_raw);
      vec3 top_col = top_base
        + spec_col * (top_rim_band * top_rim_lit * 0.24 * light_gain * dark_guard * (1.0 - hi_top * 0.75))
        + spec_col * (ridge_bevel * (0.16 + 0.10 * (1.0 - is_right)) * light_gain * dark_guard * (1.0 - hi_top * 0.75));

      float top_hairline = (1.0 - fx_sstep(0.0, 0.95 * pxs, max(top_edge_px, 0.0))) * hi_top;
      top_col *= (1.0 - top_hairline * 0.14);

      float wall_t = clamp((dy - y_ridge) / max(h, 0.05), 0.0, 1.0);
      float valley_ao = 1.0 - (0.36 * bevel_gain) * fx_sstep(0.14, 1.0, wall_t);
      float outer_crease = 1.0 - 0.22 * (1.0 - fx_sstep(0.0, bevel_w, abs(px_horiz)));

      vec3 left_col = albedo * vec3(0.76, 0.77, 0.81) * valley_ao * outer_crease;
      vec3 right_col = albedo * vec3(0.36, 0.42, 0.54) * valley_ao * outer_crease;
      vec3 wall_col = mix(left_col, right_col, is_right);

      float center_bevel = 1.0 - fx_sstep(0.0, bevel_w * 0.90, abs(d_center_px));
      wall_col += spec_col * (center_bevel * 0.18 * light_gain * dark_guard * (1.0 - 0.35 * wall_t));

      float wall_lip = (1.0 - fx_sstep(0.0, bevel_w, max(d_ridge_px, 0.0))) * (1.0 - 0.50 * is_right);
      wall_col += spec_col * (wall_lip * 0.12 * light_gain * dark_guard);

      vec3 prism_col = mix(top_col, wall_col, is_wall);
      float cov = 1.0 - fx_sstep(-0.50, 0.50, d_sil_px);
      acc_col = mix(acc_col, prism_col, cov);
    }
  }

  return fx_soft_shoulder(clamp(acc_col, 0.0, 1.0));
}

// --- FLUTED GLASS: fluted_glass.wgsl (5-tap bicubic + Cauchy dispersion) ---
vec3 fluted_bicubic5(vec2 uv, vec2 tex_size) {
  vec2 ts = max(tex_size, vec2(1.0));
  vec2 inv = vec2(1.0) / ts;
  vec2 sp = clamp(uv, vec2(0.0), vec2(1.0)) * ts;
  vec2 tc = floor(sp - vec2(0.5)) + vec2(0.5);
  vec2 f = sp - tc;
  vec2 f2 = f * f;

  vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
  vec2 w1 = vec2(1.0) + f2 * (-2.5 + 1.5 * f);
  vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
  vec2 w3 = f2 * (-0.5 + 0.5 * f);

  vec2 w12 = w1 + w2;
  vec2 off12 = w2 / max(w12, vec2(1e-5));

  vec2 p0 = (tc - vec2(1.0)) * inv;
  vec2 p3 = (tc + vec2(2.0)) * inv;
  vec2 p12 = (tc + off12) * inv;

  vec3 c_tc = fx_sample(vec2(p12.x, p0.y));
  vec3 c_ml = fx_sample(vec2(p0.x, p12.y));
  vec3 c_mc = fx_sample(p12);
  vec3 c_mr = fx_sample(vec2(p3.x, p12.y));
  vec3 c_bc = fx_sample(vec2(p12.x, p3.y));

  float wt_tc = w12.x * w0.y;
  float wt_ml = w0.x * w12.y;
  float wt_mc = w12.x * w12.y;
  float wt_mr = w3.x * w12.y;
  float wt_bc = w12.x * w3.y;
  float w_sum = max(wt_tc + wt_ml + wt_mc + wt_mr + wt_bc, 1e-5);
  vec3 acc = c_tc * wt_tc + c_ml * wt_ml + c_mc * wt_mc + c_mr * wt_mr + c_bc * wt_bc;
  return clamp(acc / w_sum, 0.0, 1.0);
}

vec3 fx_fluted(vec2 uv, vec3 src) {
  vec2 tex_size = u_res;
  float param_a = 0.50; // RIBS
  float param_b = 0.55; // REFRACT
  float param_c = 0.60; // SPEC
  float chroma = 0.35;

  float dens_mod = clamp(mix(1.0, 64.0 / max(u_density, 16.0), 0.25), 0.72, 1.40);
  float flute_px = max(
    12.0 * u_px,
    mix(44.0, 16.0, param_a) * u_px * clamp(u_scale, 0.60, 1.80) * dens_mod
  );

  float phase = u_time;
  float parallax_x = sin(phase * 0.92) * 0.032 + sin(phase * 0.44 + uv.y * 1.5) * 0.006;
  float parallax_y = cos(phase * 0.66) * 0.005;
  float light_x = -0.54 + sin(phase * 1.12) * 0.74;
  float rib_shift = sin(phase * 0.58) * 0.32;

  float flute_coord = (uv.x * u_res.x) / flute_px + rib_shift;
  float flute_id = floor(flute_coord);
  float local_x = fract(flute_coord);
  float u = local_x * 2.0 - 1.0;
  float abs_u = abs(u);
  float sgn_u = u >= 0.0 ? 1.0 : -1.0;

  float flute_var = 0.97 + 0.06 * fx_hash21(vec2(flute_id, 23.7));
  float curved_u = sgn_u * fx_pow_safe(abs_u, 1.64);
  float nx = clamp(curved_u * 0.92, -0.92, 0.92);
  float nz = sqrt(max(1.0 - nx * nx, 0.08));
  vec3 n_vec = vec3(nx, 0.0, nz);

  float ior = clamp(mix(1.12, 1.72, param_b) * flute_var, 1.08, 1.92);
  float eta = 1.0 / ior;
  float ct = sqrt(max(0.0, 1.0 - eta * eta * nx * nx));
  float bend = max(0.0, ct - eta * nz);
  float refr_px = mix(7.5, 25.0, param_b) * u_px;
  float off_x = (nx * refr_px * bend) / u_res.x;

  vec2 uv_in = fx_mirror_uv(uv + vec2(parallax_x, parallax_y));
  vec2 uv_g = fx_mirror_uv(uv_in - vec2(off_x, 0.0));

  vec3 c_g = fluted_bicubic5(uv_g, tex_size);
  float flank = 1.0 - nz;
  float disp_x = off_x * (0.16 + 0.36 * chroma) * flank;
  float r_s = fx_sample(fx_mirror_uv(uv_g + vec2(disp_x, 0.0))).r;
  float b_s = fx_sample(fx_mirror_uv(uv_g - vec2(disp_x, 0.0))).b;
  float ca_w = clamp(fx_sstep(0.14, 0.62, flank) * (0.62 + 0.38 * chroma), 0.0, 1.0);
  vec3 glass_rgb = vec3(mix(c_g.r, r_s, ca_w), c_g.g, mix(c_g.b, b_s, ca_w));

  float glass_luma = fx_luma(glass_rgb);
  vec3 mono_col = u_tint * glass_luma;
  vec3 col = mix(mono_col, glass_rgb, u_color_mix);

  col *= vec3(0.986, 0.997, 1.006) * (0.96 + 0.06 * nz);

  float half_flute = max(flute_px * 0.5, 4.0);
  float seam_w = clamp((1.0 * u_px) / half_flute, 0.018, 0.12);
  float seam_aa = clamp((0.85 * u_px) / half_flute, 0.012, 0.07);
  float seam_mask = fx_sstep(1.0 - seam_w - seam_aa, 1.0 - seam_w * 0.12, abs_u);
  col *= (1.0 - seam_mask * 0.40);

  vec3 l_key_raw = vec3(light_x, -0.22, 0.78);
  vec3 l_key = l_key_raw * inversesqrt(max(dot(l_key_raw, l_key_raw), 1e-6));
  vec3 h_key_raw = l_key + vec3(0.0, 0.0, 1.0);
  vec3 h_key = h_key_raw * inversesqrt(max(dot(h_key_raw, h_key_raw), 1e-6));
  float ndh_key = max(dot(n_vec, h_key), 0.0);
  float spec_ridge = fx_pow_safe(ndh_key, 72.0);

  float f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
  float fresnel = f0 + (1.0 - f0) * (flank * flank * flank * flank * flank);

  float spec_scale = mix(0.0, 1.48, param_c);
  float dark_guard = 0.22 + 0.78 * fx_sstep(0.025, 0.46, glass_luma);
  vec3 ridge_tint = mix(vec3(0.93, 0.975, 1.0), col * 1.18 + vec3(0.18), 0.26);
  float spec_energy = (spec_ridge * 0.46 + fresnel * 0.15) * spec_scale * dark_guard * (1.0 - seam_mask * 0.85);
  col += ridge_tint * spec_energy;

  return clamp(fx_soft_shoulder(col), 0.0, 1.0);
}

// --- DOT MATRIX: shape_dots.wgsl (dual-polarity SDF dot grid) ---
vec3 fx_dots(vec2 uv, vec3 src) {
  float param_a = 0.50;
  float param_b = 0.55;
  float param_c = 0.60;
  float cell = max(5.0 * u_px, u_res.x * u_scale / max(u_density, 12.0));
  vec2 g = uv * u_res / cell;
  vec2 cid = floor(g);
  vec2 p = (g - cid) - vec2(0.5, 0.5);
  vec2 p_px = p * cell;
  vec2 step_uv = vec2(cell, cell) / u_res;
  vec2 center_uv = clamp((cid + vec2(0.5, 0.5)) * step_uv, vec2(0.0), vec2(1.0));

  vec3 src_c = fx_sample(center_uv);
  vec3 n_r = fx_sample(center_uv + vec2(step_uv.x, 0.0));
  vec3 n_l = fx_sample(center_uv - vec2(step_uv.x, 0.0));
  vec3 n_d = fx_sample(center_uv + vec2(0.0, step_uv.y));
  vec3 n_u = fx_sample(center_uv - vec2(0.0, step_uv.y));

  float l0 = fx_luma(src_c);
  float lr = fx_luma(n_r);
  float ll = fx_luma(n_l);
  float ld = fx_luma(n_d);
  float lu = fx_luma(n_u);
  float mean_luma = clamp(l0 * 0.36 + (lr + ll + ld + lu) * 0.16, 0.0, 1.0);
  float edge = clamp(length(vec2(lr - ll, ld - lu)) * 0.70710678, 0.0, 1.0);

  float raw_cell_peak = max(src_c.r, max(src_c.g, src_c.b));
  float raw_px_peak = max(src.r, max(src.g, src.b));
  vec3 cell_exp = mix(src_c, fx_adaptive_exposure(src_c, mean_luma), fx_sstep(0.04, 0.18, raw_cell_peak) * 0.72);
  vec3 src_exp = mix(src, fx_adaptive_exposure(src, mix(fx_luma(src), mean_luma, 0.42)), fx_sstep(0.04, 0.18, raw_px_peak) * 0.58);

  float l_exp = fx_luma(cell_exp);
  float p_exp = max(cell_exp.r, max(cell_exp.g, cell_exp.b));
  float e_gate = fx_sstep(0.025, 0.16, edge);
  float base_drive = clamp(max(l_exp, 0.65 * p_exp) + 0.14 * e_gate, 0.0, 1.0);
  float color_vivid = clamp(p_exp - min(cell_exp.r, min(cell_exp.g, cell_exp.b)), 0.0, 1.0);

  float drive = base_drive;
  float vis = fx_sstep(0.065, 0.24, max(raw_cell_peak, l0) + 0.14 * e_gate);

  float is_bright_bg = fx_sstep(0.54, 0.62, mean_luma) * (1.0 - fx_sstep(0.28, 0.48, color_vivid));
  float size_scale = 0.78 + 0.44 * param_a;
  float pos_rad = (0.09 + 0.33 * sqrt(drive) * size_scale) * cell;
  float neg_rad = (0.09 + 0.14 * (1.15 - clamp(mean_luma, 0.5, 1.0)) * size_scale) * cell;
  float rad_px = clamp(mix(pos_rad, neg_rad, is_bright_bg), 0.95 * u_px, 0.43 * cell);

  float dist_px = length(p_px);
  float d_px = dist_px - rad_px;
  float dot_cov = (1.0 - fx_sstep(-0.46, 0.46, d_px)) * vis;

  float hi_dot = fx_sstep(0.52, 0.94, drive);
  vec3 vivid_pos = clamp(mix(vec3(l_exp), cell_exp, 1.24), 0.0, 1.0);
  vec3 warm_core = mix(vivid_pos, vivid_pos * vec3(1.05, 0.99, 0.90) + vec3(0.16, 0.13, 0.08), hi_dot * 0.42);
  vec3 mono_ink = u_tint * (0.45 + 0.75 * drive);
  vec3 pos_ink = clamp(mix(mono_ink, warm_core * (1.10 + 0.24 * param_b), u_color_mix), 0.0, 1.0);
  vec3 neg_ink = clamp(mix(cell_exp * 0.26, vec3(0.07, 0.10, 0.16), 0.48), 0.03, 0.32);

  float bg_keep = mix(0.86, 0.95, param_c);
  vec3 base_photo = clamp(src_exp * mix(bg_keep, 0.96, is_bright_bg), 0.0, 1.0);

  vec3 pos_comp = clamp(mix(base_photo, max(base_photo, pos_ink), dot_cov * 0.92), 0.0, 1.0);
  float neg_alpha = dot_cov * mix(0.46, 0.34, fx_sstep(0.75, 0.98, mean_luma));
  vec3 neg_comp = mix(base_photo, neg_ink, neg_alpha);
  vec3 col = mix(pos_comp, neg_comp, is_bright_bg);

  float d_out = max(d_px, 0.0);
  float bound_fade = 1.0 - fx_sstep(0.32 * cell, 0.47 * cell, dist_px);
  vec3 rim_glow = pos_ink
    * (0.28 * fx_sstep(0.50, 0.88, drive) / (1.0 + 3.2 * d_out * d_out))
    * (0.55 + 0.70 * param_b)
    * bound_fade
    * (1.0 - is_bright_bg)
    * (1.0 - dot_cov * 0.85);
  col += (vec3(1.0) - col) * clamp(rim_glow, 0.0, 0.45);

  return fx_soft_shoulder(col);
}

void main() {
  vec2 uv = v_uv;
  vec3 src = fx_sample(uv);
  vec3 col = src;

  if (u_fx == 1) { col = fx_ascii(uv, src); }
  else if (u_fx == 2) { col = fx_iso(uv, src); }
  else if (u_fx == 3) { col = fx_fluted(uv, src); }
  else if (u_fx == 4) { col = fx_dots(uv, src); }

  // A/B split wipe: left of the wipe line = BEFORE (original), right = AFTER (FX).
  if (u_ab > 0.5 && uv.x < u_wipe) {
    col = src;
  }
  // Crisp accent wipe line rendered in-canvas (sits under floating UI, like the Studio A/B split).
  if (u_ab > 0.5 && abs(uv.x - u_wipe) < 1.5 / u_res.x) {
    col = u_tint;
  }

  fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}`;
