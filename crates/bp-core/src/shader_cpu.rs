//! Compact, deterministic, school-aware CPU fallback renderer for all 95 built-in shaders.

use super::shader_catalog::{ShaderSchool, ShaderSpec};

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let k = t.clamp(0.0, 1.0);
    [lerp(a[0], b[0], k), lerp(a[1], b[1], k), lerp(a[2], b[2], k)]
}

#[inline]
fn add3(a: [f32; 3], b: [f32; 3], w: f32) -> [f32; 3] {
    [a[0] + b[0] * w, a[1] + b[1] * w, a[2] + b[2] * w]
}

#[inline]
fn sstep(lo: f32, hi: f32, x: f32) -> f32 {
    let a = lo.min(hi);
    let b = lo.max(hi);
    let u = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// WGSL-compatible `fract(x) = x - floor(x)` in `[0, 1)` for negative and positive coordinates.
#[inline]
fn wgsl_fract(x: f32) -> f32 {
    x - x.floor()
}

#[inline]
fn hash21(x: f32, y: f32) -> f32 {
    let mut px = wgsl_fract(x * 0.1031);
    let mut py = wgsl_fract(y * 0.1031);
    let mut pz = wgsl_fract(x * 0.1031);
    let d = px * (py + 33.33) + py * (pz + 33.33) + pz * (px + 33.33);
    px += d;
    py += d;
    pz += d;
    wgsl_fract((px + py) * pz)
}

fn vnoise(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    // Quintic smoothstep matching `rs_vnoise` in `shaders/rastra_std.wgsl`.
    let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
    let a = hash21(ix, iy);
    let b = hash21(ix + 1.0, iy);
    let c = hash21(ix, iy + 1.0);
    let d = hash21(ix + 1.0, iy + 1.0);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

/// Evaluate one deterministic, time-animated RGB pixel for any of the 95 shaders on CPU.
pub(crate) fn sample_cpu_spec(spec: &ShaderSpec, u: f32, v: f32, aspect: f32, t_raw: f32) -> [f32; 3] {
    let px = (u - 0.5) * aspect;
    let py = v - 0.5;
    // Mirror GPU `rs_t()` 4096s wrap to keep multi-day f32 precision crisp and overflow-free.
    let t_wrapped = if t_raw.is_finite() {
        t_raw.rem_euclid(4096.0)
    } else {
        0.0
    };
    let t = t_wrapped * spec.p0[0].max(0.15);
    let c0 = spec.c0;
    let c1 = spec.c1;
    let c2 = spec.c2;
    let ca = spec.ca;

    match spec.school {
        ShaderSchool::SilkFabric => {
            let w = (px * 3.2 + py * 1.4 + t * 0.35).sin() * 0.5
                + (px * 1.8 - py * 3.1 - t * 0.22).cos() * 0.5;
            let base = lerp3(c0, c1, w * 0.5 + 0.5);
            let hi = lerp3(base, c2, sstep(0.35, 0.95, w * 0.5 + 0.5) * 0.45);
            let line = 1.0 - sstep(0.0, 0.012, (py - 0.05 * (px * 2.0 + t * 0.3).sin()).abs());
            lerp3(hi, ca, line * spec.p1[0].clamp(0.0, 0.8))
        }
        ShaderSchool::BlueprintCadence => {
            let f = (px * 3.2 + t * 0.25).sin() * (py * 2.8 - t * 0.18).cos();
            let iso = 1.0 - sstep(0.02, 0.07, (wgsl_fract(f * 4.5) - 0.5).abs());
            let gx = sstep(0.45, 0.495, (wgsl_fract(px * 8.0 + t * 0.05) - 0.5).abs());
            let gy = sstep(0.45, 0.495, (wgsl_fract(py * 8.0) - 0.5).abs());
            let col = lerp3(c0, c1, gx.max(gy) * 0.32);
            let col = lerp3(col, c2, iso * 0.65);
            let ch = (1.0 - sstep(0.0, 0.008, px.abs())) * (1.0 - sstep(0.08, 0.10, py.abs()));
            lerp3(col, ca, ch * 0.6)
        }
        ShaderSchool::CelestialNebula => {
            let r = (px * px + py * py).sqrt();
            let n = vnoise(px * 2.6 + t * 0.12, py * 2.2 - t * 0.08);
            let band = (-(py + 0.06 - 0.14 * (px * 1.9 + t * 0.25 + n * 1.8).sin()).abs() * 4.5).exp();
            let mut col = lerp3(c0, c1, (n * 0.7 + band * 0.5).clamp(0.0, 1.0));
            col = add3(col, c2, band * 0.55);
            col = add3(col, ca, (-r * 2.2).exp() * 0.45);
            col
        }
        ShaderSchool::KineticBauhaus => {
            let gx = wgsl_fract(px * 7.0) - 0.5;
            let gy = wgsl_fract(py * 7.0) - 0.5;
            let ix = (px * 7.0).floor();
            let iy = (py * 7.0).floor();
            let ph = (t * 0.65 + ix * 0.5 + iy * 0.35).sin() * 0.5 + 0.5;
            let edge = sstep(0.44, 0.495, gx.abs().max(gy.abs()));
            let cell = lerp3(c0, c1, ph);
            let acc = if hash21(ix, iy) > 0.88 && gx.abs().max(gy.abs()) < 0.16 {
                1.0
            } else {
                0.0
            };
            lerp3(lerp3(cell, c2, edge * 0.75), ca, acc * 0.85)
        }
        ShaderSchool::OpticsLiquidGlass => {
            let d1 = ((px + 0.26).powi(2) + py.powi(2)).sqrt();
            let d2 = ((px - 0.26).powi(2) + py.powi(2)).sqrt();
            let w = ((d1 * 20.0 - t * 1.35).sin() + (d2 * 18.0 - t * 1.15).sin()) * 0.25 + 0.5;
            let base = lerp3(c0, c1, w);
            add3(base, c2, sstep(0.65, 0.98, w) * 0.42)
        }
        ShaderSchool::TopographyDunes => {
            let mut col = lerp3(c0, c2, v.clamp(0.0, 1.0));
            for i in 0..5 {
                let fi = i as f32;
                let ridge = 0.32 + fi * 0.11 + (px * (1.8 + fi * 0.3) + t * 0.08 + fi).sin() * 0.05;
                if v > ridge {
                    let shade = lerp3(
                        [c1[0] * 0.45, c1[1] * 0.45, c1[2] * 0.45],
                        c1,
                        1.0 - fi / 6.0,
                    );
                    col = shade;
                }
            }
            col
        }
        ShaderSchool::LightMonoliths => {
            let shift = 0.08 * (t * 0.25).sin();
            let dist = (px - shift).abs();
            let beam = 1.0 - sstep(0.11, 0.22, dist);
            let edge = 1.0 - sstep(0.0, 0.015, (dist - 0.17).abs());
            let beam_c = lerp3(c1, c2, (1.0 - v).clamp(0.0, 1.0));
            lerp3(lerp3(c0, beam_c, beam * 0.88), ca, edge * 0.78)
        }
        ShaderSchool::AtmosphericHorizons => {
            let horizon = 0.54;
            if v < horizon {
                let sky = lerp3(c0, c2, v / horizon);
                let n = vnoise(px * 2.2 + t * 0.06, v * 4.0);
                lerp3(sky, c1, sstep(0.45, 0.85, n) * 0.35)
            } else {
                let d = (v - horizon) / (1.0 - horizon);
                let rip = (px * 12.0 + d * 32.0 - t * 0.8).sin() * 0.08;
                lerp3(c2, c1, (d + rip).clamp(0.0, 1.0))
            }
        }
        ShaderSchool::PrintMinerals => {
            let w = vnoise(px * 3.0 + t * 0.05, py * 6.0);
            let bands = (py * 16.0 + w * 3.5 + t * 0.12).sin() * 0.5 + 0.5;
            let base = lerp3(c0, c1, bands);
            let vein = 1.0 - sstep(0.0, 0.04, (bands - 0.82).abs());
            lerp3(lerp3(base, c2, w * 0.28), ca, vein * 0.5)
        }
        ShaderSchool::MinimalistOrganic => {
            let n1 = vnoise(px * 3.5 + t * 0.09, py * 3.5 - t * 0.07);
            let n2 = vnoise(px * 5.2 + n1 * 1.4, py * 5.2 - n1 * 1.2);
            let base = lerp3(c0, c1, n2);
            let crest = sstep(0.62, 0.92, n2);
            lerp3(lerp3(base, c2, crest * 0.55), ca, sstep(0.76, 0.96, n1 * n2) * 0.5)
        }
    }
}
