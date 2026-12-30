/* ═══════════════════════════════════════════════════════════════════
   Rastra v2.4.2 — WebGL2 Shader Lab
   Hand port of two Rastra WGSL kernels to GLSL ES 3.00:
     · k11_solar_eclipse.wgsl       -> Solar Corona
     · k14_bauhaus_planes.wgsl      -> Dessau Composition
   plus three post-FX modes ported from shaders/fx/modes/:
     · animated_ascii.wgsl  · fluted_glass.wgsl  · risograph/halftone
   Two-pass pipeline mirrors Rastra: source plate -> FBO -> FX pass.
   ═══════════════════════════════════════════════════════════════════ */

const VERT = `#version 300 es
precision highp float;
out vec2 v_uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  v_uv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const COMMON = `
precision highp float;
precision highp int;
const float PI = 3.14159265359;
const float TAU = 6.28318530718;
float sstep(float lo, float hi, float x) {
  float a = min(lo, hi);
  float b = max(lo, hi);
  float u = clamp((x - a) / max(b - a, 1e-6), 0.0, 1.0);
  return u * u * (3.0 - 2.0 * u);
}
float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
float hash21(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.z) * p3.y);
}
mat2 rot2(float a) {
  float c = cos(a);
  float s = sin(a);
  return mat2(c, -s, s, c);
}`;

/* ── Pass 1 · source plate (Rastra WGSL kernels) ───────────────────── */
const FRAG_SRC = `#version 300 es
${COMMON}
in vec2 v_uv;
out vec4 o;
uniform vec2 u_res;
uniform float u_time;
uniform float u_scale;
uniform int u_source;
uniform vec2 u_off;

vec2 grad2(vec2 cell) {
  float h = hash12(cell) * TAU;
  return vec2(cos(h), sin(h));
}
// Rastra rs_snoise — smooth 2D simplex gradient noise in [-1, 1]
float snoise(vec2 p) {
  const float K1 = 0.366025404;
  const float K2 = 0.211324865;
  vec2 i = floor(p + vec2((p.x + p.y) * K1));
  vec2 a = p - i + vec2((i.x + i.y) * K2);
  float m = step(a.y, a.x);
  vec2 o1 = vec2(m, 1.0 - m);
  vec2 b = a - o1 + vec2(K2);
  vec2 c = a - 1.0 + vec2(2.0 * K2);
  vec3 h = max(vec3(0.5) - vec3(dot(a, a), dot(b, b), dot(c, c)), vec3(0.0));
  vec3 n = h * h * h * h * vec3(
    dot(a, grad2(i)),
    dot(b, grad2(i + o1)),
    dot(c, grad2(i + vec2(1.0)))
  );
  return clamp(dot(n, vec3(70.0)), -1.0, 1.0);
}
vec2 rsCoord(vec2 uv) {
  vec2 res = max(u_res, vec2(1.0));
  return ((uv - 0.5 - u_off) * res) / min(res.x, res.y);
}
float aaFill(float sd) {
  float w = max(fwidth(sd), 1e-4) * 0.5;
  return 1.0 - sstep(-w, w, sd);
}
float aaLine(float dist, float halfPx) {
  float fw = max(fwidth(dist), 1e-4);
  float dPx = abs(dist) / fw;
  return 1.0 - sstep(max(halfPx - 0.5, 0.0), halfPx + 0.5, dPx);
}
float aaGrid(float coord, float halfPx) {
  float fw = max(fwidth(coord), 1e-4);
  float d = abs(fract(coord - 0.5) - 0.5) / fw;
  return 1.0 - sstep(max(halfPx - 0.5, 0.0), halfPx + 0.5, d);
}
float sdCircle(vec2 p, float r) { return length(p) - r; }
float sdBox(vec2 p, vec2 b) {
  vec2 q = abs(p) - b;
  return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0);
}
vec3 tonemapACES(vec3 x) {
  x = max(x, vec3(0.0));
  return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3(0.0), vec3(1.0));
}

/* Kernel 11 — Solar Corona & Lunar Penumbra (shaders/kernels/k11_solar_eclipse.wgsl) */
vec3 plateSolar(vec2 uv, float t, float inten) {
  const vec3 C0 = vec3(0.0520, 0.0580, 0.0720);
  const vec3 C1 = vec3(0.3200, 0.2400, 0.2000);
  const vec3 C2 = vec3(0.9700, 0.8400, 0.5800);
  const vec3 CA = vec3(0.8600, 0.3600, 0.2200);
  vec2 p = rsCoord(uv) * u_scale;
  float r = length(p);
  float ang = atan(p.y, p.x);
  float radius = 0.21;
  vec2 cs = vec2(cos(ang), sin(ang));
  float rays1 = snoise(cs * 3.2 + vec2(t * 0.12, -t * 0.09)) * 0.5 + 0.5;
  float rays2 = snoise(cs * 6.5 - vec2(t * 0.18, r * 3.4)) * 0.5 + 0.5;
  float rays = rays1 * 0.65 + rays2 * 0.35;
  float outR = max(r - radius, 0.0);
  float corona = exp(-outR * (5.2 - rays * 1.75)) * sstep(radius - 0.012, radius + 0.020, r);
  float rim = exp(-abs(r - radius) * 52.0);
  float disc = aaFill(r - radius);
  vec3 col = C0 * (0.86 + 0.14 * (1.0 - sstep(0.25, 1.05, length(rsCoord(uv)))));
  col += CA * pow(max(corona, 0.0), 1.35) * 0.92 * inten;
  col += C2 * (rim * 0.88 + pow(max(corona, 0.0), 2.35) * 0.58) * inten;
  vec2 pv = p + vec2(1e-5, 0.0);
  vec2 pdir = pv / max(length(pv), 1e-6);
  float crescent = sstep(0.15, 0.95, dot(pdir, vec2(0.60, -0.70))) * sstep(radius * 0.72, radius, r);
  vec3 discCol = C0 * 0.48 + C1 * crescent * 0.18;
  col = mix(col, discCol, clamp(disc * 0.97, 0.0, 1.0));
  float halo = aaLine(r - (radius + 0.17), 0.75);
  col += C2 * halo * 0.24 * inten;
  return tonemapACES(col * 1.12);
}

/* Kernel 14 — Bauhaus Kinetic Planes (shaders/kernels/k14_bauhaus_planes.wgsl) */
vec3 plateDessau(vec2 uv, float t, float inten) {
  const vec3 C0 = vec3(0.125, 0.140, 0.165);
  const vec3 C1 = vec3(0.215, 0.405, 0.765);
  const vec3 C2 = vec3(0.745, 0.648, 0.260);
  const vec3 CA = vec3(0.851, 0.373, 0.263);
  const vec3 gridInk = vec3(0.85, 0.87, 0.90);
  vec2 p = rsCoord(uv) * u_scale;
  vec3 col = C0;
  float bgGrid = max(aaGrid(p.x * 12.0, 0.58), aaGrid(p.y * 12.0, 0.58));
  col = mix(col, gridInk, clamp(bgGrid * 0.12, 0.0, 0.25));
  float gain = min(inten, 1.25);
  vec2 cPos = vec2(0.14 * sin(t * 0.48), 0.09 * cos(t * 0.36));
  float m1 = aaFill(sdCircle(p - cPos, 0.21));
  col = mix(col, CA, clamp(m1 * 0.86 * gain, 0.0, 0.92));
  vec2 sOff = vec2(-0.19 + 0.08 * cos(t * 0.32), 0.07 * sin(t * 0.42));
  vec2 sRot = rot2(t * 0.18 + 0.52) * (p - sOff);
  float m2 = aaFill(sdBox(sRot, vec2(0.155)));
  col = mix(col, C1, clamp(m2 * 0.82 * gain, 0.0, 0.90));
  vec2 bOff = vec2(0.21 - 0.07 * sin(t * 0.28), -0.14 + 0.06 * cos(t * 0.35));
  vec2 bRot = rot2(-t * 0.14 + 0.52) * (p - bOff);
  float m3 = aaFill(sdBox(bRot, vec2(0.22, 0.078)));
  col = mix(col, C2, clamp(m3 * 0.84 * gain, 0.0, 0.90));
  float frameRule = aaLine(sdBox(p, vec2(0.42, 0.34)), 0.85);
  float circOutline = aaLine(sdCircle(p - cPos, 0.25), 0.78);
  col = mix(col, gridInk, clamp(max(frameRule * 0.42, circOutline * 0.35), 0.0, 0.65));
  return col;
}

void main() {
  float inten = 1.0;
  vec3 col = (u_source == 0) ? plateSolar(v_uv, u_time, inten) : plateDessau(v_uv, u_time, inten);
  vec2 px = floor(v_uv * u_res);
  float ig = fract(52.9829189 * fract(dot(px, vec2(0.06711056, 0.00583715))))
           - fract(52.9829189 * fract(dot(px + vec2(17.0, 31.0), vec2(0.06711056, 0.00583715))));
  col += vec3(ig / 255.0);
  o = vec4(clamp(col, vec3(0.0), vec3(1.0)), 1.0);
}`;

/* ── Pass 2 · FX treatments + A/B split wipe ───────────────────────── */
const FRAG_FX = `#version 300 es
${COMMON}
in vec2 v_uv;
out vec4 o;
uniform sampler2D u_src;
uniform vec2 u_res;
uniform float u_time;
uniform float u_scale;
uniform float u_density;
uniform float u_px;
uniform float u_split;
uniform int u_fx;

float luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
vec3 sampleSrc(vec2 uv) { return texture(u_src, clamp(uv, vec2(0.0), vec2(1.0))).rgb; }

float segDist(vec2 p, vec2 a, vec2 b) {
  vec2 pa = p - a;
  vec2 ba = b - a;
  float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
  return length(pa - ba * h);
}

/* Vector SDF glyphs — ported from shaders/fx/modes/animated_ascii.wgsl
   1 .  2 :  3 -  4 =  5 +  6 x  7 *  8 #  9 @  10 |  11 -  12 /  13 \\ */
float glyphSDF(int id, vec2 p, float rx, float ry, float sw) {
  float d = 100.0;
  if (id == 1) {
    d = length(p - vec2(0.0, ry * 0.42)) - sw * 1.25;
  } else if (id == 2) {
    float d1 = length(p - vec2(0.0, -ry * 0.36));
    float d2 = length(p - vec2(0.0, ry * 0.36));
    d = min(d1, d2) - sw * 1.15;
  } else if (id == 3 || id == 11) {
    float ex = (id == 11) ? rx * 0.92 : rx * 0.72;
    d = segDist(p, vec2(-ex, 0.0), vec2(ex, 0.0)) - sw;
  } else if (id == 4) {
    float ex = rx * 0.78;
    float dy = ry * 0.28;
    float d1 = segDist(p, vec2(-ex, -dy), vec2(ex, -dy));
    float d2 = segDist(p, vec2(-ex, dy), vec2(ex, dy));
    d = min(d1, d2) - sw;
  } else if (id == 5) {
    float d1 = segDist(p, vec2(-rx * 0.80, 0.0), vec2(rx * 0.80, 0.0));
    float d2 = segDist(p, vec2(0.0, -ry * 0.68), vec2(0.0, ry * 0.68));
    d = min(d1, d2) - sw;
  } else if (id == 6) {
    float ex = rx * 0.72;
    float ey = ry * 0.64;
    float d1 = segDist(p, vec2(-ex, -ey), vec2(ex, ey));
    float d2 = segDist(p, vec2(-ex, ey), vec2(ex, -ey));
    d = min(d1, d2) - sw;
  } else if (id == 7) {
    float ex = rx * 0.72;
    float ey = ry * 0.56;
    float d1 = segDist(p, vec2(-ex, -ey), vec2(ex, ey));
    float d2 = segDist(p, vec2(-ex, ey), vec2(ex, -ey));
    float d3 = segDist(p, vec2(0.0, -ry * 0.78), vec2(0.0, ry * 0.78));
    d = min(min(d1, d2), d3) - sw * 0.92;
  } else if (id == 8) {
    float vx = rx * 0.36;
    float hy = ry * 0.30;
    float a = segDist(p, vec2(-vx, -ry * 0.80), vec2(-vx, ry * 0.80));
    float b = segDist(p, vec2(vx, -ry * 0.80), vec2(vx, ry * 0.80));
    float c = segDist(p, vec2(-rx * 0.82, -hy), vec2(rx * 0.82, -hy));
    float e = segDist(p, vec2(-rx * 0.82, hy), vec2(rx * 0.82, hy));
    d = min(min(a, b), min(c, e)) - sw * 0.88;
  } else if (id == 9) {
    float rOut = min(rx * 0.86, ry * 0.76);
    float rIn = rOut * 0.42;
    float outer = abs(length(p) - rOut) - sw * 0.92;
    float inner = abs(length(p) - rIn) - sw * 0.85;
    float stem = segDist(p, vec2(rIn, -rIn * 0.5), vec2(rOut * 0.92, rIn * 0.7)) - sw * 0.85;
    d = min(min(outer, inner), stem);
  } else if (id == 10) {
    d = segDist(p, vec2(0.0, -ry * 0.92), vec2(0.0, ry * 0.92)) - sw;
  } else if (id == 12) {
    d = segDist(p, vec2(-rx * 0.84, ry * 0.84), vec2(rx * 0.84, -ry * 0.84)) - sw;
  } else if (id == 13) {
    d = segDist(p, vec2(-rx * 0.84, -ry * 0.84), vec2(rx * 0.84, ry * 0.84)) - sw;
  }
  return d;
}

/* Mode 33 — Animated ASCII */
vec3 fxAscii(vec2 uv) {
  float cols = mix(32.0, 116.0, u_density) * clamp(u_scale, 0.62, 1.6);
  float cellW = max(u_res.x / cols, 7.0 * u_px);
  float cellH = cellW * 1.34;
  vec2 cs = vec2(cellW, cellH);
  vec2 grid = (uv * u_res) / cs;
  vec2 cid = floor(grid);
  vec2 local = grid - cid;
  vec2 pPx = (local - 0.5) * cs;
  vec2 cellUV = clamp((cid + 0.5) * cs / u_res, vec2(0.0), vec2(1.0));
  vec2 q = cs * 0.36 / u_res;
  vec3 c0 = sampleSrc(cellUV);
  vec3 c1 = sampleSrc(cellUV + vec2(-q.x, -q.y));
  vec3 c2 = sampleSrc(cellUV + vec2(q.x, -q.y));
  vec3 c3 = sampleSrc(cellUV + vec2(-q.x, q.y));
  vec3 c4 = sampleSrc(cellUV + vec2(q.x, q.y));
  float l0 = luma(c0);
  float l1 = luma(c1);
  float l2 = luma(c2);
  float l3 = luma(c3);
  float l4 = luma(c4);
  float meanL = clamp(l0 * 0.36 + (l1 + l2 + l3 + l4) * 0.16, 0.0, 1.0);
  float gx = (l2 + l4) - (l1 + l3);
  float gy = (l3 + l4) - (l1 + l2);
  float edge = clamp(length(vec2(gx, gy)) * 0.70710678, 0.0, 1.0);
  vec3 cellRGB = c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125;
  float peak = max(cellRGB.r, max(cellRGB.g, cellRGB.b));
  float vivid = clamp(peak - min(cellRGB.r, min(cellRGB.g, cellRGB.b)), 0.0, 1.0);
  float drive = clamp(max(l0, 0.72 * peak) * 1.12 + 0.10 * sstep(0.03, 0.16, edge), 0.0, 1.0);
  bool brightBg = (meanL > 0.56) && (vivid < 0.36);

  int gid = 0;
  if (edge > 0.17) {
    float a = mod(atan(gy, gx) + PI * 8.0, PI);
    if (a < PI * 0.25) gid = 11;
    else if (a < PI * 0.5) gid = 12;
    else if (a < PI * 0.75) gid = 10;
    else gid = 13;
  } else {
    float d = brightBg ? (1.0 - drive) : drive;
    if (d < 0.09) gid = 0;
    else if (d < 0.21) gid = 1;
    else if (d < 0.33) gid = 2;
    else if (d < 0.45) gid = 3;
    else if (d < 0.57) gid = 4;
    else if (d < 0.69) gid = 5;
    else if (d < 0.79) gid = 6;
    else if (d < 0.88) gid = 7;
    else if (d < 0.95) gid = 8;
    else gid = 9;
  }

  float sw = max(cellW * 0.072, 0.85 * u_px);
  float sd = (gid == 0) ? 100.0 : glyphSDF(gid, pPx, cellW * 0.36, cellH * 0.36, sw);
  float aa = (gid == 0) ? 0.0 : (1.0 - sstep(-0.25 * u_px, 0.25 * u_px, sd));

  vec3 paper = vec3(0.945, 0.930, 0.900);
  vec3 ink;
  vec3 bg;
  if (brightBg) {
    ink = mix(cellRGB * 0.30, vec3(0.045, 0.050, 0.058), 0.62);
    bg = paper;
  } else {
    ink = mix(cellRGB * 1.30, vec3(1.0, 0.98, 0.95), 0.16) * (0.62 + 0.62 * max(drive, 0.22));
    bg = vec3(0.012, 0.014, 0.018);
  }
  return mix(bg, clamp(ink, vec3(0.0), vec3(1.0)), aa);
}

/* Mode 65 — Fluted Glass (cylindrical reeded lens + Cauchy RGB dispersion) */
vec3 fxFluted(vec2 uv) {
  float flutePx = mix(52.0, 22.0, u_density) * clamp(u_scale, 0.7, 1.6) * u_px;
  float fc = (uv.x * u_res.x) / max(flutePx, 4.0);
  float fid = floor(fc);
  float lx = fract(fc);
  float u = lx * 2.0 - 1.0;
  float su = sign(u);
  float fvar = 0.97 + 0.06 * hash21(vec2(fid, 23.7));
  float cu = su * pow(abs(u), 1.64);
  float nx = clamp(cu * 0.92, -0.92, 0.92);
  float nz = sqrt(max(1.0 - nx * nx, 0.08));
  float ior = clamp(mix(1.12, 1.72, 0.58) * fvar, 1.08, 1.92);
  float eta = 1.0 / ior;
  float ct = sqrt(max(0.0, 1.0 - eta * eta * nx * nx));
  float bend = max(0.0, ct - eta * nz);
  float refrPx = mix(9.0, 34.0, 0.58) * u_px * clamp(u_scale, 0.7, 1.6);
  float offX = (nx * refrPx * bend) / max(u_res.x, 1.0);
  vec3 acc = vec3(
    sampleSrc(uv - vec2(offX * 0.84, 0.0)).r,
    sampleSrc(uv - vec2(offX, 0.0)).g,
    sampleSrc(uv - vec2(offX * 1.18, 0.0)).b
  );
  float crown = pow(nz, 3.0);
  float fres = pow(1.0 - nz, 2.2);
  float shade = mix(0.78, 1.12, crown) + 0.30 * fres * (0.5 + 0.5 * nx);
  vec3 col = acc * shade;
  float lightX = -0.54 + sin(u_time * 0.62) * 0.46;
  vec3 nrm = vec3(nx, 0.30, nz);
  float spec = pow(max(0.0, dot(nrm, normalize(vec3(lightX, 0.52, 0.72)))), 26.0);
  col += vec3(1.0, 0.97, 0.92) * spec * 0.40;
  float groove = sstep(0.975, 1.0, abs(u));
  col *= 1.0 - 0.62 * groove;
  return clamp(col, vec3(0.0), vec3(1.0));
}

/* Mode 04 — Halftone Print (rotated AM screen, dark ink on paper) */
vec3 fxHalftone(vec2 uv) {
  float cell = mix(16.0, 5.4, u_density) * u_px * clamp(u_scale, 0.7, 1.6);
  mat2 R = rot2(PI * 0.25);
  vec2 q = (R * (uv * u_res)) / max(cell, 1.5);
  vec2 cid = floor(q);
  vec2 f = fract(q) - 0.5;
  vec2 cUV = (transpose(R) * ((cid + 0.5) * cell)) / u_res;
  vec3 src = sampleSrc(cUV);
  float l = luma(src);
  float rad = sqrt(clamp(1.0 - l, 0.0, 1.0)) * 0.655;
  float px = (length(f) - rad) * cell;
  float a = 1.0 - sstep(-0.55 * u_px, 0.55 * u_px, px);
  vec3 paper = vec3(0.952, 0.938, 0.912) - src * 0.055;
  vec3 ink = vec3(0.032, 0.035, 0.042) + src * 0.20;
  return clamp(mix(paper, ink, a), vec3(0.0), vec3(1.0));
}

void main() {
  vec3 raw = sampleSrc(v_uv);
  vec3 fx = raw;
  if (u_fx == 1) fx = fxAscii(v_uv);
  else if (u_fx == 2) fx = fxFluted(v_uv);
  else if (u_fx == 3) fx = fxHalftone(v_uv);
  float after = step(u_split, v_uv.x);
  o = vec4(mix(raw, fx, after), 1.0);
}`;

function compile(gl, type, src) {
  const sh = gl.createShader(type);
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh) || 'unknown shader error';
    gl.deleteShader(sh);
    throw new Error(log);
  }
  return sh;
}

function link(gl, vsSrc, fsSrc) {
  const vs = compile(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compile(gl, gl.FRAGMENT_SHADER, fsSrc);
  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(prog) || 'unknown link error';
    gl.deleteProgram(prog);
    throw new Error(log);
  }
  return prog;
}

export class ShaderLab {
  constructor(canvas, { onStats, onState } = {}) {
    this.canvas = canvas;
    this.onStats = onStats || (() => {});
    this.onState = onState || (() => {});
    this.state = { source: 0, fx: 1, split: 0.5, speed: 1, scale: 1, density: 0.52, paused: false };
    this.frames = 0;
    this.digest = 0;
    this.t = 0;
    this.ready = false;
    this.failed = false;
    this.inView = true;
    this.raf = 0;
    this.lastNow = 0;
    this.frameMs = 8;
    this.drawMs = 0;
    this.intervalMs = 16.7;
    this.dpr = 1;
    this.w = 0;
    this.h = 0;
    this._onLost = this._onLost.bind(this);
    this._onRestored = this._onRestored.bind(this);
    this._tick = this._tick.bind(this);
    this._init();
  }

  _init() {
    const gl = this.canvas.getContext('webgl2', {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: 'high-performance',
      preserveDrawingBuffer: false,
    });
    if (!gl) { this._fail('WebGL2 unavailable'); return; }
    this.gl = gl;
    try {
      this.srcProg = link(gl, VERT, FRAG_SRC);
      this.fxProg = link(gl, VERT, FRAG_FX);
    } catch (err) {
      this._fail(String(err && err.message ? err.message : err));
      return;
    }
    this.vao = gl.createVertexArray();
    this.tex = gl.createTexture();
    this.fbo = gl.createFramebuffer();
    this.u = {
      src: {
        res: gl.getUniformLocation(this.srcProg, 'u_res'),
        time: gl.getUniformLocation(this.srcProg, 'u_time'),
        scale: gl.getUniformLocation(this.srcProg, 'u_scale'),
        source: gl.getUniformLocation(this.srcProg, 'u_source'),
        off: gl.getUniformLocation(this.srcProg, 'u_off'),
      },
      fx: {
        src: gl.getUniformLocation(this.fxProg, 'u_src'),
        res: gl.getUniformLocation(this.fxProg, 'u_res'),
        time: gl.getUniformLocation(this.fxProg, 'u_time'),
        scale: gl.getUniformLocation(this.fxProg, 'u_scale'),
        density: gl.getUniformLocation(this.fxProg, 'u_density'),
        px: gl.getUniformLocation(this.fxProg, 'u_px'),
        split: gl.getUniformLocation(this.fxProg, 'u_split'),
        fx: gl.getUniformLocation(this.fxProg, 'u_fx'),
      },
    };
    this.pixels = new Uint8Array(16 * 16 * 4);
    this.canvas.addEventListener('webglcontextlost', this._onLost, false);
    this.canvas.addEventListener('webglcontextrestored', this._onRestored, false);
    this._resize();
    this.ready = true;
    this.draw();
    this._sync();
  }

  _fail(msg) {
    this.failed = true;
    this.ready = false;
    this.error = msg;
    this.onState({ failed: true, message: msg });
  }

  _onLost(e) {
    e.preventDefault();
    this.ready = false;
    this._stop();
    this.onState({ failed: true, message: 'WebGL2 context lost' });
  }

  _onRestored() {
    this._init();
    this.onState({ failed: false, restored: true });
  }

  _resize() {
    const rect = this.canvas.getBoundingClientRect();
    const cssW = Math.max(1, Math.round(rect.width));
    const cssH = Math.max(1, Math.round(rect.height));
    let dpr = Math.min(window.devicePixelRatio || 1, 2);
    const budget = 3.0e6;
    if (cssW * cssH * dpr * dpr > budget) dpr = Math.max(1, Math.sqrt(budget / (cssW * cssH)));
    const w = Math.max(1, Math.round(cssW * dpr));
    const h = Math.max(1, Math.round(cssH * dpr));
    if (w === this.w && h === this.h && dpr === this.dpr) return false;
    this.w = w; this.h = h; this.dpr = dpr;
    this.canvas.width = w;
    this.canvas.height = h;
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, this.tex, 0);
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
      this._fail('Framebuffer incomplete');
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    return true;
  }

  draw() {
    if (!this.ready || !this.gl) return;
    const gl = this.gl;
    const s = this.state;
    const t0 = performance.now();
    gl.bindVertexArray(this.vao);
    gl.disable(gl.BLEND);
    gl.disable(gl.DEPTH_TEST);

    // Pass 1 — source plate into FBO
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo);
    gl.viewport(0, 0, this.w, this.h);
    gl.useProgram(this.srcProg);
    gl.uniform2f(this.u.src.res, this.w, this.h);
    gl.uniform1f(this.u.src.time, this.t);
    gl.uniform1f(this.u.src.scale, s.scale);
    gl.uniform1i(this.u.src.source, s.source);
    gl.uniform2f(this.u.src.off, this.offX || 0, this.offY || 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    // Pass 2 — FX + A/B split to screen
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, this.w, this.h);
    gl.useProgram(this.fxProg);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.uniform1i(this.u.fx.src, 0);
    gl.uniform2f(this.u.fx.res, this.w, this.h);
    gl.uniform1f(this.u.fx.time, this.t);
    gl.uniform1f(this.u.fx.scale, s.scale);
    gl.uniform1f(this.u.fx.density, s.density);
    gl.uniform1f(this.u.fx.px, this.dpr);
    gl.uniform1f(this.u.fx.split, s.split);
    gl.uniform1i(this.u.fx.fx, s.fx);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    this.frames += 1;
    const dt = performance.now() - t0;
    this.drawMs = this.drawMs * 0.88 + dt * 0.12;

    // Periodic pixel digest across four probes — proves the canvas is really repainting.
    if (this.frames % 12 === 0) {
      const probes = [[0.24, 0.5], [0.5, 0.5], [0.6, 0.44], [0.78, 0.32]];
      let sum = 0;
      for (const [fx, fy] of probes) {
        const rx = Math.min(Math.max(0, Math.round(this.w * fx) - 8), Math.max(0, this.w - 16));
        const ry = Math.min(Math.max(0, Math.round(this.h * fy) - 8), Math.max(0, this.h - 16));
        gl.readPixels(rx, ry, 16, 16, gl.RGBA, gl.UNSIGNED_BYTE, this.pixels);
        for (let i = 0; i < this.pixels.length; i += 5) sum = (sum * 31 + this.pixels[i]) % 2147483647;
      }
      this.digest = sum;
      this.canvas.dataset.frames = String(this.frames);
      this.canvas.dataset.digest = String(sum);
      this.canvas.dataset.time = this.t.toFixed(3);
    }
  }

  _tick(now) {
    this.raf = 0;
    if (!this.ready) return;
    const dt = Math.min(Math.max((now - this.lastNow) / 1000, 0), 0.1);
    this.lastNow = now;
    if (!this.state.paused) {
      this.t += dt * this.state.speed;
      this.intervalMs = this.intervalMs * 0.9 + dt * 1000 * 0.1;
    }
    this._resize();
    this.draw();
    this.onStats({ ms: this.intervalMs, frames: this.frames, w: this.w, h: this.h, dpr: this.dpr, t: this.t, paused: this.state.paused });
    this._schedule();
  }

  _schedule() {
    if (this.raf || !this.ready) return;
    if (this.state.paused || !this.inView || document.hidden || this.reduceMotion) return;
    this.lastNow = performance.now();
    this.raf = requestAnimationFrame(this._tick);
  }

  _stop() {
    if (this.raf) cancelAnimationFrame(this.raf);
    this.raf = 0;
  }

  _sync() {
    if (this.ready && (this.state.paused || !this.inView || document.hidden || this.reduceMotion)) {
      this._stop();
      if (!document.hidden) {
        this.draw();
        this.onStats({ ms: this.intervalMs, frames: this.frames, w: this.w, h: this.h, dpr: this.dpr, t: this.t, paused: this.state.paused });
      }
    } else {
      this._schedule();
    }
  }

  setVisible(v) {
    if (this.inView === v) return;
    this.inView = v;
    this._sync();
  }

  setReduceMotion(v) {
    this.reduceMotion = v;
    if (v) this.state.paused = true;
    this._sync();
  }

  setSource(i) { this.state.source = i ? 1 : 0; this._sync(); }
  setFx(i) { this.state.fx = i | 0; this._sync(); }
  setSplit(v) { this.state.split = Math.min(1, Math.max(0, v)); this._sync(); }
  setSpeed(v) { this.state.speed = Math.max(0, Math.min(2, v)); }
  setScale(v) { this.state.scale = Math.max(0.4, Math.min(2.2, v)); this._sync(); }
  setDensity(v) { this.state.density = Math.max(0, Math.min(1, v)); this._sync(); }
  setOffset(x, y) { this.offX = x; this.offY = y; this._sync(); }

  setPaused(p) { this.state.paused = !!p; this._sync(); }

  reset() {
    this.state.speed = 1;
    this.state.scale = 1;
    this.state.density = 0.52;
    this.state.split = 0.5;
    this.state.fx = 1;
    this.state.source = 0;
    this._sync();
  }

  redraw() { this._resize(); this.draw(); this._schedule(); }
}
