//! Zero-dependency procedural architectural artwork synthesizer for headless QA renders.
//! Matches the tonal composition of `docs/design/01..04.jpg` without bundling copyrighted images.

/// Maximum pixel count allowed in CPU artwork synthesis / LQIP downsampling (16 MP).
const MAX_SYNTH_PIXELS: usize = 16_777_216;

fn checked_rgba_len(w: u32, h: u32) -> Option<usize> {
    if w == 0 || h == 0 {
        return None;
    }
    let px = (w as usize).checked_mul(h as usize)?;
    if px > MAX_SYNTH_PIXELS {
        return None;
    }
    px.checked_mul(4)
}

/// Generate dark brutalist concrete monolith with diagonal light shaft & subtle dot-matrix texture
/// matching `docs/design/01-studio-twilight.jpg`.
pub fn synth_twilight_concrete(w: u32, h: u32) -> Vec<u8> {
    let Some(len) = checked_rgba_len(w, h) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; len];
    for y in 0..h {
        let ny = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let nx = x as f32 / w.max(1) as f32;
            // Central brutalist monolith column with subtle recessed concrete seams
            let mono = if nx > 0.21 && nx < 0.78 { 1.0f32 } else { 0.0 };
            let seam_x = ((nx - 0.21).abs() < 0.0025 || (nx - 0.495).abs() < 0.0018 || (nx - 0.78).abs() < 0.0025) as u8 as f32;
            let seam_y = ((ny * 4.0).fract() < 0.008) as u8 as f32;
            let grain = hash2(x, y) * 0.055 - 0.027;

            // Diagonal architectural light beam + ASCII dot-matrix shimmer
            let diag = (nx - 0.08) * 0.92 - (ny - 0.05) * 0.78;
            let beam = (1.0 - (diag.abs() / 0.26).clamp(0.0, 1.0)).powf(1.8);
            let beam_fine = (-(diag * diag) / 0.012).exp();
            let cell_x = x % 6;
            let cell_y = y % 6;
            let dot = if (2..=3).contains(&cell_x) && (2..=3).contains(&cell_y) {
                (beam_fine * 0.55 + ((nx * 9.0 + ny * 6.0).sin() * 0.5 + 0.5) * beam * 0.35).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let base = if mono > 0.5 { 0.25 - ny * 0.07 + beam * 0.14 } else { 0.17 - ny * 0.05 + beam * 0.06 };
            let shade = (base - seam_x * 0.055 - seam_y * 0.032 + dot * 0.30 + grain).clamp(0.05, 0.95);
            let r = (shade * 234.0).clamp(0.0, 255.0) as u8;
            let g = (shade * 242.0).clamp(0.0, 255.0) as u8;
            let b = (shade * 255.0).clamp(0.0, 255.0) as u8;
            let o = ((y * w + x) * 4) as usize;
            buf[o] = r;
            buf[o + 1] = g;
            buf[o + 2] = b;
            buf[o + 3] = 255;
        }
    }
    buf
}

/// Generate warm luminous limestone silk wave folds with subtle halftone micro-dots
/// matching `docs/design/03-studio-limestone.jpg`.
pub fn synth_limestone_silk(w: u32, h: u32) -> Vec<u8> {
    let Some(len) = checked_rgba_len(w, h) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; len];
    for y in 0..h {
        let ny = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let nx = x as f32 / w.max(1) as f32;
            let w1 = (nx * 4.6 + ny * 2.2 - 1.1).sin();
            let w2 = ((nx * 2.5 - ny * 5.0 + 0.6).cos()) * 0.55;
            let ridge = (-(ny - 0.52 - 0.18 * (nx * 5.2 - 0.6).sin()).powi(2) / 0.045).exp();
            let height_f = (0.5 + 0.25 * w1 + 0.18 * w2 + 0.28 * ridge).clamp(0.0, 1.0);
            let shade = 0.72 + height_f * 0.24;

            // Subtle halftone stipple in mid-tone valleys
            let cx = x % 6;
            let cy = y % 6;
            let mid_band = (1.0 - ((height_f - 0.48).abs() / 0.22).clamp(0.0, 1.0)).powf(2.0);
            let dot = if (cx == 2 || cx == 3) && (cy == 2 || cy == 3) { mid_band * 0.11 } else { 0.0 };
            let grain = hash2(x, y) * 0.025 - 0.012;

            let r = (shade * 252.0 - dot * 120.0 + grain * 180.0).clamp(0.0, 255.0) as u8;
            let g = (shade * 238.0 - dot * 128.0 + grain * 180.0).clamp(0.0, 255.0) as u8;
            let b = (shade * 224.0 - dot * 136.0 + grain * 180.0).clamp(0.0, 255.0) as u8;
            let o = ((y * w + x) * 4) as usize;
            buf[o] = r;
            buf[o + 1] = g;
            buf[o + 2] = b;
            buf[o + 3] = 255;
        }
    }
    buf
}

/// Generate cool atmospheric blueprint wave matching `docs/design/04-displays-blueprint.jpg`.
pub fn synth_blueprint_wave(w: u32, h: u32) -> Vec<u8> {
    let Some(len) = checked_rgba_len(w, h) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; len];
    for y in 0..h {
        let ny = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let nx = x as f32 / w.max(1) as f32;
            let curve = 0.52 + 0.12 * (nx * 4.5 - 0.4).sin() + 0.05 * (nx * 9.0 + 1.0).cos();
            let band = (-(ny - curve).powi(2) / 0.028).exp();
            let ribbon = (-(ny - curve + 0.05).powi(2) / 0.004).exp() * 0.35;
            let shade = (0.87 + band * 0.09 - ribbon * 0.16 - ny * 0.06).clamp(0.65, 0.99);
            let r = (shade * 228.0).clamp(0.0, 255.0) as u8;
            let g = (shade * 238.0).clamp(0.0, 255.0) as u8;
            let b = (shade * 252.0).clamp(0.0, 255.0) as u8;
            let o = ((y * w + x) * 4) as usize;
            buf[o] = r;
            buf[o + 1] = g;
            buf[o + 2] = b;
            buf[o + 3] = 255;
        }
    }
    buf
}

/// Generate curated `480x270` architectural thumbnail variants for `LIBRARY` masonry grid.
pub fn synth_library_tile(variant: usize, w: u32, h: u32) -> Vec<u8> {
    let Some(len) = checked_rgba_len(w, h) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; len];
    for y in 0..h {
        let ny = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let nx = x as f32 / w.max(1) as f32;
            let grain = hash2(x.wrapping_add((variant as u32).wrapping_mul(97)), y) * 0.03 - 0.015;
            let (r, g, b) = match variant % 8 {
                0 => {
                    // Desert sand dune
                    let ridge = 0.56 - 0.08 * (nx * 4.2 + 0.4).sin() - 0.04 * (nx * 9.0).cos();
                    let sky = if ny < ridge { 0.89 - ny * 0.06 } else { 0.72 + (ny - ridge) * 0.25 + ((nx * 48.0 + ny * 18.0).sin() * 0.025) };
                    let s = (sky + grain).clamp(0.2, 0.96);
                    (s * 240.0, s * 236.0, s * 224.0)
                }
                1 => {
                    // Terracotta architectural arch (aspect-corrected, anti-aliased SDF edge)
                    let aspect = h as f32 / w.max(1) as f32;
                    let dx = nx - 0.5;
                    let dy = (ny - 0.62) * aspect;
                    let r_dist = (dx * dx + dy * dy).sqrt() - 0.28;
                    let box_d = (dx.abs() - 0.28).max(-dy);
                    let arch_d = r_dist.min(box_d);
                    let aa = 1.5 / w.max(1) as f32;
                    let t = (1.0 - (arch_d + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                    let a_col = (0.68 - ny * 0.14, 0.43 - ny * 0.09, 0.34 - ny * 0.08);
                    let w_col = (0.83 - nx * 0.1, 0.79 - nx * 0.08, 0.73 - nx * 0.07);
                    (
                        (w_col.0 + (a_col.0 - w_col.0) * t + grain) * 255.0,
                        (w_col.1 + (a_col.1 - w_col.1) * t + grain) * 255.0,
                        (w_col.2 + (a_col.2 - w_col.2) * t + grain) * 255.0,
                    )
                }
                2 => {
                    // Seamless concentric spiral ASCII/halftone graphic (integer angle multiplier)
                    let dx = nx - 0.5;
                    let dy = (ny - 0.5) * (h as f32 / w.max(1) as f32);
                    let dist = (dx * dx + dy * dy).sqrt();
                    let wave = (dist * 46.0 + dy.atan2(dx) * 2.0).sin();
                    let glyph = ((x % 4 == 1) && (y % 4 == 1)) as u8 as f32;
                    let v = 0.88 - ((wave * 0.5 + 0.5) * (0.28 + glyph * 0.35));
                    (v * 236.0, v * 240.0, v * 236.0)
                }
                3 => {
                    // Celadon mist gradient
                    let v = 0.76 + (1.0 - nx) * 0.10 - ny * 0.12 + grain;
                    (v * 212.0, v * 226.0, v * 218.0)
                }
                4 => {
                    // Brutalist sunlit concrete courtyard
                    let wall_diag = ny > 0.18 + (nx - 0.5) * 0.55;
                    let lit = if nx > 0.45 && ny < 0.65 && wall_diag { 0.80 } else if wall_diag { 0.46 + (nx * 0.18) } else { 0.64 };
                    let seam = ((x % 64 == 0) || (y % 64 == 0)) as u8 as f32 * 0.06;
                    let v = (lit - seam + grain).clamp(0.18, 0.94);
                    (v * 230.0, v * 228.0, v * 220.0)
                }
                5 => {
                    // Botanical dew leaf study
                    let cx = nx - 0.48;
                    let cy = ny - 0.54;
                    let leaf = (cx * 2.2 + cy * 1.4).abs() + (cx * 1.0 - cy * 2.4).powi(2) < 0.38;
                    let v = if leaf { 0.46 + ((nx + ny) * 0.16) } else { 0.72 - ny * 0.12 };
                    let s = v + grain;
                    (s * 176.0, s * 204.0, s * 184.0)
                }
                6 => {
                    // Modernist cantilevered glass & concrete facade
                    let glass = (nx > 0.18 && nx < 0.46 && ny > 0.38 && ny < 0.86) || (nx > 0.54 && nx < 0.84 && ny > 0.18 && ny < 0.62);
                    let slab = if glass { 0.42 + ny * 0.16 } else { 0.74 - nx * 0.14 };
                    let s = slab + grain;
                    if glass { (s * 150.0, s * 184.0, s * 192.0) } else { (s * 222.0, s * 226.0, s * 218.0) }
                }
                _ => {
                    // Minimalist misty concrete pavilion
                    let water = ny > 0.70;
                    let roof = ny > 0.28 && ny < 0.35 && nx > 0.16 && nx < 0.88;
                    let pillar = (nx > 0.24 && nx < 0.29 || nx > 0.62 && nx < 0.68) && ny > 0.34 && ny < 0.72;
                    let v = if roof || pillar { 0.48 } else if water { 0.58 + (ny - 0.7) * 0.3 } else { 0.82 - ny * 0.14 };
                    let s = v + grain;
                    (s * 218.0, s * 226.0, s * 220.0)
                }
            };
            let o = ((y * w + x) * 4) as usize;
            buf[o] = r.clamp(0.0, 255.0) as u8;
            buf[o + 1] = g.clamp(0.0, 255.0) as u8;
            buf[o + 2] = b.clamp(0.0, 255.0) as u8;
            buf[o + 3] = 255;
        }
    }
    buf
}

/// Real box-average downsample from RGBA8 source to `dw x dh` LQIP placeholder.
pub fn downsample_lqip(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return Vec::new();
    }
    let Some(expected) = (sw as usize).checked_mul(sh as usize).and_then(|p| p.checked_mul(4)) else {
        return Vec::new();
    };
    if src.len() < expected {
        return Vec::new();
    }
    let Some(out_len) = checked_rgba_len(dw, dh) else {
        return Vec::new();
    };
    let mut out = vec![0u8; out_len];
    for y in 0..dh {
        let y0 = ((y as u64 * sh as u64) / dh as u64) as usize;
        let y1 = (((y as u64 + 1) * sh as u64) / dh as u64).max(y0 as u64 + 1).min(sh as u64) as usize;
        for x in 0..dw {
            let x0 = ((x as u64 * sw as u64) / dw as u64) as usize;
            let x1 = (((x as u64 + 1) * sw as u64) / dw as u64).max(x0 as u64 + 1).min(sw as u64) as usize;
            let mut acc = [0u64; 4];
            let mut count = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let so = (sy * sw as usize + sx) * 4;
                    for c in 0..4 { acc[c] += src[so + c] as u64; }
                    count += 1;
                }
            }
            let doff = (y as usize * dw as usize + x as usize) * 4;
            for c in 0..4 { out[doff + c] = (acc[c] / count.max(1)) as u8; }
        }
    }
    out
}

fn hash2(x: u32, y: u32) -> f32 {
    let mut n = x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((n ^ (n >> 16)) & 0xFFFF) as f32 / 65535.0
}
