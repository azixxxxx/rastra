# Rastra v2.4.0 Windows 11 98-FX Visual & Anti-Blur Baseline Audit (MT #13/30)

- **Baseline commit**: `7072bd8` (`origin/feat/v240-win11-30mt-audit`)
- **Platform**: Windows 11 x64 (`D3D11` / `naga` HLSL SM 5.0 / `D3DCompile /O1`), `target\release\rastra.exe`
- **Resolution & rig**: `1280x720`, `t=2.0s`, 98 active FX (`29` legacy + `69` modular) across 3 synthetic sources (`DETAIL`, `DARK`, `BRIGHT` = **294 renders**, **0 failures**)
- **Benchmark harness**: `scripts/windows-fx-quality.ps1` (total 294-render wall time: `146.1s`, mean `386.3ms`, median `336.4ms`, max `1539.3ms`)
- **Visual QA methodology**: Dual independent high-resolution inspection of all 28 annotated contact sheets (`00_SOURCES.png` + 9 Studio categories x 3 sources) by Gemini Neon (`high`) Owner + Independent Gemini Neon (`high`) Visual Critic, calibrated against ASCII Magic, Photomosh, Shadertoy, and Apple Photos/Photoshop.

---

## 1. Executive Summary & Grade Distribution

Out of 294 renders (`98 FX x 3 sources`), **0 failed**, while automated heuristics flagged **144 renders** (`BLURRY=133`, `WASHED_OUT=14`, `NEAR_NOOP=8`, `CRUSHED=2`, `CLIPPED=0`). After distinguishing intentional blur/stylization (`gaussian_blur`, `frosted_glass`, `tilt_shift`, `radial_blur`, `motion_blur`, `oil_paint`) from **unintentional blur ("mylo")**, dark-scene polarity collapse, washout, and near-noop shaders, the consensus 98-FX grade distribution is:

| Grade | Count | Share | Meaning |
|---|---:|---:|---|
| **S** | 4 | 4.1% | SOTA across `DETAIL`, `DARK`, and `BRIGHT` (`glass_orb`, `bayer_dither`, `cyanotype`, `gradient_map`) |
| **A** | 19 | 19.4% | Strong production quality; crisp edges and clean tone on all 3 sources, minor tuning only |
| **B** | 32 | 32.7% | Solid visual concept, but exhibits measurable bilinear softness, shy default impact, or 1-source weakness |
| **C** | 30 | 30.6% | Significant visual defects: strong unintended blur, `DARK` washout/noise explosion, near-noop, or heavy aliasing |
| **D** | 13 | 13.3% | Critical baseline failure: unreadable blur, black crush (`>40%`), milky fog (`DR<0.45`), or broken displacement mask |
| **Total** | **98** | **100.0%** | **29 legacy + 69 modular active FX** |

### Category Scoreboard

| Category | Total | S | A | B | C | D | Primary Baseline Bottleneck |
|---|---:|---:|---:|---:|---:|---:|---|
| `GRID` | 15 | 0 | 6 | 5 | 3 | 1 | `led_matrix` 41.7% black crush; `pixel_art`/`hex_mosaic` blurry/washed darks; `braille_led` 1-tap cell sampling |
| `PRINT` | 16 | 2 | 3 | 3 | 5 | 3 | `risograph` milky blue blur; `cmyk_drops` 31px confetti blobs; `pointillize` black void; `comic` `DR=0.18` on `DARK` |
| `GEO` | 12 | 0 | 2 | 6 | 3 | 1 | `kaleidoscope`/`droste` bilinear blur; `topography` `DARK` noise explosion; `specimen` too sparse; `flow_field` zebra |
| `GLASS` | 8 | 1 | 1 | 3 | 2 | 1 | `vitrine` opaque white prison grid; `fluted_glass` bilinear mush; `tilt_shift` near-noop (`mae=0.01`); blur banding |
| `LIGHT` | 13 | 1 | 3 | 4 | 3 | 2 | `prism`/`warpbloom` 65px smear blur; `bloom`/`light_wind` `BRIGHT` fog; `halation` `DARK` near-noop; `edge_glow` cyan mush |
| `PAINT` | 10 | 0 | 1 | 3 | 5 | 1 | `watercolor` `DR=0.42` blue fog on `DARK`; `chrome`/`molten_metal` flat gray outlines; `marble`/`crystallize` illegible |
| `GLITCH` | 9 | 0 | 2 | 3 | 3 | 1 | `scanline` 44.6% crush + vertical blur; `pixel_sort` near-noop; `beacon` white square wash; `datamosh` box outlines |
| `WARP` | 9 | 0 | 1 | 5 | 2 | 1 | Systemic bilinear UV blur across 8/9 warps (`DET sharp=0.11-0.17`); `smudge` vertical barcode smear; `ripple` grey rings |
| `LIVE` | 6 | 0 | 0 | 0 | 4 | 2 | `living_scene`/`breeze` broken displacement mask blobs on `DETAIL`; `water_flow`/`sunbeams`/`particles`/`twinkle` near-noop on `DARK` |

---

## 2. Five Confirmed Systemic Root Causes (Pre-Requisites for MT #14-#22)

Direct inspection of `shaders/fx/common/fx_std.wgsl` and the worst-scoring `shaders/fx/modes/*.wgsl` files confirms five shared root causes responsible for >75% of all baseline failures:

1. **Hardware bilinear-only sampling on sub-pixel UV warps (`fx_std.wgsl:163`, `fx_sample`)**:
   Every geometric warp, glass refraction, and living displacement (`pinch`, `spherize`, `shear`, `ripple`, `zigzag`, `liquid_refraction`, `polar`, `droste`, `kaleidoscope`, `waves`, `living_scene`, `breeze`, `vitrine`, `fluted_glass`, `warpbloom`, `prism`) calls single-tap bilinear `textureSampleLevel(..., 0.0)`. On 1px hairlines and 9pt typography, a 0.5px bilinear shift collapses Laplacian sharpness to `0.09-0.24` across all 3 sources, amplified by excessive default RGB chromatic separation (`param_c = 0.5`).
   - **Shared fix (`fx_std.wgsl`)**: Add an HLSL SM 5.0-safe **5-tap Catmull-Rom bicubic sampler (`fx_sample_bicubic`)** (using 4 weighted bilinear fetches + center tap) plus optional mild Jacobian-aware unsharp clarity.
2. **Aggressive shadow lifting in `fx_adaptive_exposure` (`fx_std.wgsl:483-490`) and artificial luma floors**:
   `fx_adaptive_exposure` boosts dark scenes by up to `1.78x` and dims bright scenes by `0.88x`. Stacked with shader-specific luma floors (e.g., `watercolor.wgsl` `l_floor = 0.28 + 0.10 * lift_amt` + ultramarine shadow tint, or `risograph.wgsl` lacking a deep black `K` ink plate), midnight scenes collapse into milky blue/slate fog (`comic DRK DR=0.18`, `risograph DRK DR=0.29`, `watercolor DRK DR=0.42`).
   - **Shared fix (`fx_std.wgsl`)**: Add `fx_dark_guard(luma)` to clamp shadow lift near true black (`luma < 0.04`) and prevent paper/ink/noise shaders from painting opaque bright midtones over midnight skies.
3. **Oversized coarse cells and single-center cell taps on dark high-frequency scenes**:
   `cmyk_drops` (~31px cells), `pointillize` (sparse dots on black void), `crystallize`, `lego`, `hex_mosaic`, `pixel_art`, and `led_matrix` sample a single cell center or average out 1px specular points, causing `pixel_art` (`DRK DR=0.36`), `hex_mosaic` (`DRK DR=0.35`), and `led_matrix` (`DRK cr=41.7%`) to erase night city lights and destroy text legibility.
   - **Shared fix (`fx_std.wgsl`)**: Add a 4-tap `fx_sample_peak_cell(center_uv, cell_uv)` helper that preserves bright highlight peaks inside dark mosaic/LED cells while keeping crisp hard cell edges.
4. **Wide multi-tap dispersion / fixed-threshold bloom smearing non-highlight zones**:
   `prism.wgsl` spreads 7 averaged taps across `4.8%-6.2%` of screen width (~65px blur at 720p) with `82%` mix (`sharp=0.09` on `DETAIL`/`BRIGHT`). `bloom`, `light_wind`, and `warpbloom` trigger on daytime sky luminance (`BRT sharp=0.09-0.15`), washing out dark foreground architecture. Conversely, `halation` barely triggers on `DARK` (`mae=0.00`).
5. **Broken `LIVE` displacement masks and under-tuned default amplitudes**:
   `living_scene` and `breeze` apply noisy UV displacement to the upper gray resolution patches of `DETAIL`, generating large blurry moire blobs (`DET sharp=0.20` and `0.40`), while `water_flow`, `sunbeams`, `particles`, `twinkle`, `halation`, `tilt_shift`, and `pixel_sort` register `mae=0.00-0.01` (`NEAR_NOOP`) on `DARK`.

---

## 3. Top-15 Worst Baseline Offenders (Priority #1 Fixes)

| Rank | FX | Cat | Grade | DET (`sh`/`DR`/`mae`) | DRK (`sh`/`DR`/`cr`/`mae`) | BRT (`sh`/`DR`/`mae`) | Concrete Failure & Verified Root Cause |
|---:|---|---|:-:|---|---|---|---|
| 1 | `risograph` | PRINT | **D** | `0.12 / 0.68 / 0.32` | `0.18 / 0.29 / 0.0% / 0.29` | `1.30 / 0.69 / 0.18` | Milky pastel blue washout + blurry offset plates; `risograph.wgsl` lacks a `K` ink anchor and shifts 3 plates by `4.1px` without crisp edge retention. |
| 2 | `prism` | LIGHT | **D** | `0.09 / 0.96 / 0.25` | `0.22 / 0.47 / 0.0% / 0.09` | `0.09 / 0.76 / 0.12` | Unreadable rainbow blur on all 3 sources; `prism.wgsl` averages 7 taps over ~65px span at 82% blend. |
| 3 | `warpbloom` | LIGHT | **D** | `0.09 / 0.94 / 0.27` | `0.55 / 0.73 / 0.0% / 0.07` | `0.09 / 0.85 / 0.18` | Double blur: bilinear rubber warp + blown-out pink daytime bloom fog on `BRIGHT`. |
| 4 | `watercolor` | PAINT | **D** | `0.10 / 0.80 / 0.31` | `0.20 / 0.42 / 0.0% / 0.35` | `0.20 / 0.69 / 0.14` | Muddy washout on `DETAIL`, turns `DARK` midnight sky into pale blue fog (`l_floor=0.37` + ultramarine shadow fill in `watercolor.wgsl`). |
| 5 | `living_scene` | LIVE | **D** | `0.20 / 0.93 / 0.19` | `0.37 / 0.62 / 0.0% / 0.04` | `0.29 / 0.84 / 0.09` | Broken displacement mask draws blurry moire blobs on `DETAIL` test patches + global bilinear softening across all 3 sources. |
| 6 | `led_matrix` | GRID | **D** | `0.00 / 0.91 / 0.29` | `0.01 / 0.56 / 41.7% / 0.07` | `0.05 / 0.92 / 0.33` | Extreme `41.7%` shadow crush erases the night skyline; soft wide halos and coarse pitch obliterate `DETAIL` text. |
| 7 | `scanline` | GLITCH | **D** | `0.18 / 0.98 / 0.18` | `0.30 / 0.70 / 44.6% / 0.05` | `1.10 / 0.96 / 0.15` | Worst shadow crush (`44.6%` on `DARK`) + heavy vertical blur and checkerboard moire on `DETAIL`. |
| 8 | `vitrine` | GLASS | **D** | `0.11 / 0.90 / 0.27` | `0.36 / 0.84 / 0.0% / 0.18` | `0.14 / 0.75 / 0.14` | Harsh opaque white grid bars (`vitrine.wgsl:78-88`) look like a cage over `DARK` + bilinear tile refraction blur. |
| 9 | `cmyk_drops` | PRINT | **D** | `0.03 / 0.93 / 0.29` | `0.29 / 0.90 / 13.7% / 0.13` | `0.09 / 0.94 / 0.18` | Giant ~31px ink blobs (`cmyk_drops.wgsl:117`) turn text, bridge, and skyline into illegible confetti (`sob=0.02-0.05`). |
| 10 | `pointillize` | PRINT | **D** | `0.02 / 0.89 / 0.32` | `0.03 / 0.57 / 0.0% / 0.07` | `0.23 / 0.89 / 0.42` | Sparse beads on default jet-black void (`pointillize.wgsl:18`) turn bright alpine sky black (`BRT mae=0.42, sob=0.01`). |
| 11 | `kaleidoscope` | GEO | **D** | `0.03 / 0.75 / 0.39` | `0.61 / 0.59 / 0.0% / 0.11` | `0.34 / 0.71 / 0.35` | Severe bilinear resampling blur (`DET sh=0.03`), lifted gray blacks (`DR=0.75`), and un-antialiased mirror seams. |
| 12 | `smudge` | WARP | **D** | `0.11 / 0.88 / 0.26` | `1.36 / 0.65 / 0.0% / 0.09` | `0.11 / 0.71 / 0.14` | Chaotic vertical barcode streak destroys text (`DET sh=0.11`), bridge (`BRT sh=0.11`), and city lights. |
| 13 | `breeze` | LIVE | **D** | `0.40 / 0.93 / 0.06` | `0.84 / 0.64 / 0.0% / 0.01` | `0.59 / 0.84 / 0.05` | Same broken moire blob artifact as `living_scene` on `DETAIL` patterns + `NEAR_NOOP` (`mae=0.01`) on `DARK`. |
| 14 | `comic` | PRINT | **C** | `0.55 / 0.94 / 0.20` | `0.33 / 0.18 / 0.0% / 0.15` | `1.93 / 0.94 / 0.23` | Lowest dynamic range in entire benchmark (`DRK DR=0.18`): flattens dark neon city into uniform blue-gray silhouette; blurs checkerboard on `DETAIL`. |
| 15 | `edge_glow` | LIGHT | **C** | `0.12 / 0.91 / 0.25` | `3.63 / 0.85 / 5.8% / 0.14` | `0.34 / 0.83 / 0.15` | High-frequency textures saturate `core_mask` into solid cyan/lavender glow mush (`DET sh=0.12, sob=0.20`); 1px confetti explosion on `DARK` windows. |

---

## 4. Complete 98-FX Baseline Quality Table

**Legend**: `Type` = `leg` (legacy `1..=30`) or `mod` (modular `31..=99`). Metrics show `DET` (`DETAIL`: `sharp / sobel / DR / mae / ms`), `DRK` (`DARK`: `sharp / DR / crush% / mae`), `BRT` (`BRIGHT`: `sharp / DR / mae`).
**Visual Flags**: `MYLO` (unintended blur), `WASH` (washed-out / low DR), `DARK!` (`DARK` polarity/noise/crush defect), `CRUSH` (black crush `>25%`), `ART` (aliasing / moire / broken mask or grid), `NOOP` (too subtle / near-noop), `INT-BLUR` (intentional blur).

### 4.1. GRID (15 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `ascii` | 1 | leg | **A** | `0.51/0.79/0.89/0.12/337` | `0.79/0.64/0.0/0.04` | `0.67/0.72/0.14` | - | Crisp glyphs and strong readability; boost glyph-vs-background contrast slightly on `BRIGHT` for ASCII Magic punch. |
| `matrix_rain` | 9 | leg | **A** | `0.58/0.99/0.79/0.09/472` | `0.66/0.57/0.0/0.03` | `0.61/0.66/0.15` | - | Sharp rain streams preserving background (`sob=0.99`); brighten leading glyph heads on `DARK` (`mae=0.03`). |
| `animated_ascii` | 33 | mod | **A** | `0.57/0.85/0.89/0.11/365` | `0.78/0.63/0.0/0.03` | `0.63/0.78/0.16` | - | Crisp animated glyphs across all 3 sources; gate empty `BRIGHT` sky glyph density slightly by local contrast. |
| `shape_cross` | 35 | mod | **A** | `0.61/0.88/0.90/0.10/409` | `0.83/0.67/0.0/0.04` | `0.92/0.77/0.15` | - | Clean cross halftone grid with strong edge fidelity (`sob=0.88-0.92`) and zero washout. |
| `shape_diagonal` | 36 | mod | **A** | `0.65/0.92/0.89/0.09/339` | `0.85/0.64/0.0/0.03` | `0.74/0.74/0.14` | - | Sharpest `shape_*` variant; clean graphic diagonal hatching on all 3 sources. |
| `shape_mixed` | 39 | mod | **A** | `0.63/0.91/0.92/0.09/268` | `0.82/0.62/0.0/0.03` | `0.73/0.79/0.12` | - | Crisp multi-shape luminance encoding with clean tonal progression and edge fidelity. |
| `shape_diamond` | 37 | mod | **B** | `0.55/0.82/0.93/0.11/302` | `0.86/0.61/0.0/0.04` | `0.54/0.79/0.11` | - | Clean diamonds and color; slightly shy on dark areas, increase contrast between diamond core and cell ground. |
| `shape_dots` | 34 | mod | **B** | `0.43/0.72/0.93/0.13/415` | `0.70/0.74/0.0/0.05` | `0.37/0.80/0.13` | MYLO | Slight softness on 9pt text and `BRIGHT` (`sh=0.37`); reduce default cell size ~25% + 2x2 sub-cell average in `fx_shape_grid`. |
| `shape_lines` | 38 | mod | **B** | `0.38/0.78/0.91/0.12/288` | `0.75/0.67/0.0/0.05` | `0.37/0.78/0.13` | MYLO, ART | Thin horizontal lines create moire with horizontal line pairs and soften `BRIGHT`; tighten AA band and modulate line weight bolder. |
| `lego` | 31 | mod | **B** | `0.02/0.09/0.94/0.28/438` | `0.08/0.60/0.0/0.11` | `0.17/0.80/0.23` | MYLO, DARK! | Great 3D stud shading and bevels, but ~24px bricks erase fine detail and bright plastic speculars lift dark night skies; shrink default brick pitch 35% and attenuate stud specular on dark bricks. |
| `disco` | 32 | mod | **B** | `0.11/0.26/0.94/0.25/514` | `0.32/0.83/0.0/0.15` | `0.83/0.92/0.19` | MYLO, ART | Punchy on `DARK`, but bright glints wash out `DETAIL` text and `BRIGHT` bridge (`sob=-0.01`); shrink tile pitch 25%, add crisp dark grout, clamp glint over bright zones. |
| `braille_led` | 5 | leg | **C** | `0.04/0.11/0.86/0.27/265` | `0.05/0.64/0.0/0.07` | `0.59/0.87/0.30` | MYLO, ART, DARK! | Single-tap cell sampling breaks color bars into horizontal dashes and renders 14pt text unreadable; sample 2x4 sub-dot positions per Braille cell. |
| `pixel_art` | 8 | leg | **C** | `0.02/0.22/0.89/0.22/233` | `0.03/0.36/0.0/0.08` | `0.02/0.63/0.14` | MYLO, WASH, DARK! | Soft blurred block boundaries and averaged cell colors destroy 1px lights (`DRK DR=0.36`); enforce hard nearest-neighbor pixel snap (4-6px default) + peak-biased sampling on dark cells. |
| `hex_mosaic` | 40 | mod | **C** | `0.01/0.11/0.87/0.24/292` | `0.02/0.35/0.0/0.09` | `0.05/0.66/0.14` | MYLO, WASH, DARK! | Oversized soft hexagons wash out dark neon lights (`DRK DR=0.35`); reduce hex radius 40%, add crisp 1px dark SDF grout, use `fx_sample_peak_cell`. |
| `led_matrix` | 41 | mod | **D** | `0.00/0.08/0.91/0.29/290` | `0.01/0.56/41.7/0.07` | `0.05/0.92/0.33` | CRUSH, MYLO, DARK! | `41.7%` shadow crush deletes night skyline; wide soft LED halos blur `DETAIL` (`sh=0.00`); halve LED pitch, lower dark cutoff threshold, tighten circular/RGB-triad SDF. |

### 4.2. PRINT (16 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `bayer_dither` | 3 | leg | **S** | `0.97/0.98/0.91/0.08/241` | `1.53/0.74/0.0/0.05` | `4.95/0.85/0.13` | - | SOTA ordered dither: razor-sharp typography, clean gradients, zero blur across all 3 sources. |
| `cyanotype` | 45 | mod | **S** | `0.84/0.98/0.91/0.17/489` | `1.27/0.69/0.0/0.07` | `2.09/0.90/0.19` | - | SOTA Prussian-blue photographic print: deep shadows, organic paper tooth, razor detail (`sob=0.98`). |
| `mezzotint` | 47 | mod | **A** | `1.03/0.98/0.90/0.09/530` | `2.40/0.87/0.0/0.04` | `2.82/0.89/0.12` | - | Very crisp copperplate grain and full DR; increase shadow burr depth slightly so it reads bolder on `DARK` (`mae=0.04`). |
| `blue_noise_dither` | 7 | leg | **A** | `0.79/0.98/0.91/0.06/248` | `0.95/0.55/0.0/0.04` | `1.23/0.85/0.08` | - | Clean perceptual dither without banding; preserve `DARK` highlight peaks (`DR=0.55`) and boost default bit-depth reduction slightly for stronger visual presence. |
| `retro_quantize` | 4 | leg | **A** | `0.80/1.00/0.89/0.06/219` | `1.12/0.61/0.0/0.03` | `0.88/0.75/0.07` | - | Crisp quantization (`sob=1.00`); slightly timid at default levels (`mae=0.03-0.07`) - lower default level count slightly with optional 1-LSB dither. |
| `warhol` | 52 | mod | **B** | `0.40/0.01/0.95/0.45/375` | `2.51/0.91/0.0/0.36` | `1.21/0.86/0.36` | MYLO, DARK! | Iconic 2x2 pop-art palette quad with strong `DR=0.95`; use bicubic 2x downscale inside quads to sharpen text and apply mild bilateral pre-smooth on `DARK` noise. |
| `engraving` | 46 | mod | **B** | `0.60/0.42/0.87/0.21/348` | `1.00/0.44/0.0/0.07` | `2.53/0.88/0.32` | WASH, DARK! | Authentic currency-style wavy burin lines on `DETAIL`/`BRIGHT`, but murky on `DARK` (`DR=0.44`); boost line contrast on dark inputs while guarding pure black sky. |
| `woodblock` | 53 | mod | **B** | `0.41/0.33/0.82/0.23/419` | `0.39/0.52/0.0/0.14` | `1.83/0.80/0.27` | MYLO, WASH, DARK! | Strong woodcut feel on `BRIGHT`, but slightly soft on `DETAIL` and muddy brown on `DARK` (`DR=0.52`); sharpen carve edge threshold and deepen ink black. |
| `stippling` | 51 | mod | **C** | `0.72/0.54/0.91/0.22/434` | `3.42/0.87/0.0/0.21` | `2.40/0.91/0.22` | DARK!, ART | Sharp stipple on `DETAIL`/`BRIGHT`, but turns midnight sky & water on `DARK` into salt-and-pepper static (`sh=3.42, sob=0.25`); clamp stipple noise to 0 below `luma=0.04` via `fx_dark_guard`. |
| `crosshatch` | 44 | mod | **C** | `0.62/0.19/0.87/0.23/523` | `2.08/0.76/0.0/0.17` | `2.48/0.87/0.25` | DARK!, ART | Clean architectural hatching on `BRIGHT`, but fills `DARK` sky/water with uniform gray hash (`sob=-0.08`); gate hatching by local structure/luminance. |
| `comic` | 43 | mod | **C** | `0.55/0.10/0.94/0.20/330` | `0.33/0.18/0.0/0.15` | `1.93/0.94/0.23` | WASH, DARK! | Crisp cel-ink look on `BRIGHT`, but collapses `DARK` to `DR=0.18` (worst DR in benchmark) and flattens `DETAIL` checkerboards into solid gray; preserve emissive highlights over ink and raise Ben-Day dot visibility. |
| `halftone` | 2 | leg | **C** | `0.10/0.03/0.87/0.31/269` | `0.89/0.85/0.0/0.15` | `0.42/0.80/0.24` | MYLO, ART, DARK! | Coarse screen pitch destroys `DETAIL` text (`sob=0.03`) and turns black `DARK` sky into bright white checkerboard; halve default pitch and suppress dots on `luma < 0.04`. |
| `sketch` | 50 | mod | **C** | `0.27/-0.08/0.85/0.40/516` | `2.44/0.82/0.0/0.45` | `1.34/0.84/0.28` | MYLO, DARK!, ART | Muddy inverted gray halos on `DETAIL` (`sob=-0.08`), turns `DARK` water into bright noisy static (`mae=0.45`); replace raw noisy gradient with denoised DoG/Scharr graphite strokes. |
| `pointillize` | 48 | mod | **D** | `0.02/0.06/0.89/0.32/342` | `0.03/0.57/0.0/0.07` | `0.23/0.89/0.42` | MYLO, ART | Sparse circular dots on default jet-black stage (`pointillize.wgsl:18`) turn daytime snow/sky black (`BRT mae=0.42, sob=0.01`); shrink dab radius 2.5x and default to tinted canvas ground. |
| `cmyk_drops` | 42 | mod | **D** | `0.03/0.05/0.93/0.29/555` | `0.29/0.90/13.7/0.13` | `0.09/0.94/0.18` | MYLO, ART | Giant ~31px ink blobs obliterate legibility on all 3 sources (`sob=0.02-0.05`); reduce cell size 3x and tune subtractive dot gain so text/edges remain legible. |
| `risograph` | 49 | mod | **D** | `0.12/0.33/0.68/0.32/506` | `0.18/0.29/0.0/0.29` | `1.30/0.69/0.18` | MYLO, WASH, DARK! | Milky blue-gray haze (`DRK DR=0.29`, `DET sh=0.12, DR=0.68`); add deep black/indigo key plate, cut registration offset from `4.1px` to `1.8px`, remove soft exposure lift. |

### 4.3. GEO (12 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `lattice` | 58 | mod | **A** | `0.64/0.91/0.90/0.09/296` | `1.10/0.71/0.0/0.03` | `0.86/0.76/0.14` | - | Crisp diamond lattice overlay preserving source sharpness; boost mesh visibility modestly on `DARK` (`mae=0.03`). |
| `schematic` | 61 | mod | **A** | `0.66/0.95/0.87/0.08/546` | `0.83/0.62/0.0/0.03` | `0.74/0.75/0.14` | - | Crisp node-link technical graph (`sob=0.95-0.99`); add subtle blueprint edge callouts and stronger dark-scene line contrast. |
| `neon_grid` | 60 | mod | **B** | `0.55/0.82/0.90/0.12/297` | `1.01/0.71/0.0/0.02` | `0.72/0.77/0.16` | NOOP | Clean sharp grid, but almost invisible on `DARK` (`mae=0.02`) and flat 2D; add glowing synthwave grid bloom/depth perspective. |
| `forms` | 56 | mod | **B** | `0.62/0.83/0.89/0.15/333` | `0.38/0.56/6.5/0.04` | `1.24/0.79/0.23` | DARK! | Crisp Bauhaus glyphs on `DETAIL`/`BRIGHT`, but dims and softens on `DARK` (`sh=0.38, DR=0.56`); preserve sharp base and lift geometric stroke contrast. |
| `truchet` | 64 | mod | **B** | `0.49/0.90/0.80/0.16/283` | `0.34/0.57/0.0/0.06` | `0.96/0.76/0.23` | WASH, DARK! | Crisp stylized curved tiles, but lifts blacks to navy on `DETAIL` (`DR=0.80`) and clutters empty `DARK` sky; mask opacity by local image energy. |
| `iso_extrude` | 57 | mod | **B** | `0.06/0.08/0.90/0.29/652` | `0.40/0.66/0.5/0.14` | `0.71/0.79/0.19` | MYLO, ART | Cool 3D isometric voxel aesthetic (great on `DARK`), but large cubes erase `DETAIL` text and `BRIGHT` cables (`sob=0.00`); halve default cell pitch and sharpen top/side face bevels. |
| `low_poly` | 59 | mod | **B** | `0.04/0.11/0.93/0.27/612` | `0.12/0.62/0.0/0.11` | `0.15/0.84/0.18` | MYLO, ART | Crisp faceted Voronoi/triangle shading with clean DR (`0.93`), but large triangles break text & bridge lines; shrink cell size 40% and bias vertices toward Sobel edges. |
| `droste` | 54 | mod | **B** | `0.20/0.14/0.90/0.40/336` | `0.44/0.57/0.0/0.10` | `0.20/0.73/0.23` | MYLO, ART | Dramatic Escher spiral, but inner rings suffer bilinear blur (`sh=0.20`) and a hard circular seam; switch to `fx_sample_bicubic` + AA spiral seam blend. |
| `specimen` | 62 | mod | **C** | `0.80/0.96/0.91/0.05/426` | `0.94/0.69/0.0/0.03` | `0.69/0.75/0.10` | NOOP | Crisp green CV bounding boxes, but far too sparse (`mae=0.03-0.05`: only 1 box on `DARK` moon); relax 3x3 NMS threshold to track 6-10 salient regions with crisp telemetry ticks. |
| `topography` | 63 | mod | **C** | `0.73/0.65/0.91/0.18/353` | `3.82/0.87/0.0/0.16` | `1.71/0.78/0.24` | DARK!, ART | Clean contour bands on smooth gradients, but explodes into chaotic white static across 1px `DARK` windows (`sh=3.82`); compute elevation contours from bilateral-smoothed luma while keeping RGB sharp. |
| `flow_field` | 55 | mod | **C** | `0.32/0.40/0.96/0.27/602` | `0.94/0.69/8.6/0.10` | `1.39/0.91/0.26` | ART | Strong `DR=0.96`, but creates harsh monochrome zebra stripes across `BRIGHT` sky and `DETAIL` charts; replace binary zebra modulation with color-preserving LIC streamlines + `fx_sample_bicubic`. |
| `kaleidoscope` | 22 | leg | **D** | `0.03/0.00/0.75/0.39/242` | `0.61/0.59/0.0/0.11` | `0.34/0.71/0.35` | MYLO, WASH, ART | Severe bilinear softening (`DET sh=0.03`), gray-lifted blacks (`DR=0.75`), and aliased mirror edges; adopt `fx_sample_bicubic`, AA sector folds, and preserve full black floor. |

### 4.4. GLASS (8 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `glass_orb` | 66 | mod | **S** | `0.77/0.86/1.00/0.08/313` | `0.85/0.73/0.0/0.04` | `0.66/0.90/0.07` | - | Flagship SOTA optics: crystal-clear spherical refraction, Fresnel rim, subtle dispersion, razor-sharp background (`DR=1.00`) across all 3 sources. |
| `gaussian_blur` | 14 | leg | **A** | `0.05/0.81/0.96/0.16/253` | `0.07/0.30/0.0/0.04` | `0.09/0.84/0.05` | INT-BLUR | Clean isotropic intentional blur without ringing; optional gentle highlight-energy bokeh preserve so `DARK` 1px lights stay luminous (`DR=0.30`). |
| `frosted_glass` | 15 | leg | **B** | `0.12/0.58/0.91/0.16/282` | `0.21/0.35/0.5/0.04` | `0.13/0.82/0.08` | INT-BLUR, ART | Appears slightly sandy/noisy rather than silky satin glass on `DETAIL`; replace raw hash jitter with IGN-jittered Poisson disk + soft frosted sheen. |
| `radial_blur` | 17 | leg | **B** | `0.06/0.62/0.92/0.18/254` | `0.14/0.46/0.0/0.03` | `0.22/0.84/0.08` | INT-BLUR, ART | Visible multi-tap stepping/ghosting on bright text and `DARK` moon; add per-pixel IGN radial step jitter. |
| `motion_blur` | 91 | mod | **B** | `0.15/0.51/0.98/0.21/299` | `0.46/0.47/0.0/0.06` | `0.11/0.84/0.11` | INT-BLUR, ART | Clean `DR=0.98`, but horizontal sample-comb ghosting on `DARK` 1px lights and text; add per-pixel IGN jitter along blur vector and trim default length 20%. |
| `tilt_shift` | 16 | leg | **C** | `0.47/0.92/1.00/0.06/308` | `0.70/0.67/0.0/0.01` | `0.82/0.90/0.03` | NOOP | Razor-sharp focus band (`DR=1.00`), but out-of-focus top/bottom bands are nearly invisible (`DRK mae=0.01`, `BRT mae=0.03`); triple outer CoC blur radius + subtle miniature saturation lift. |
| `fluted_glass` | 65 | mod | **C** | `0.16/0.63/0.92/0.21/304` | `0.27/0.66/0.0/0.10` | `0.18/0.79/0.15` | MYLO, ART | Good architectural reed concept, but bilinear sampling blurs interior ribs and aliases diagonal `BRIGHT`/`DARK` lines; switch to `fx_sample_bicubic` + smooth cylindrical Fresnel specular. |
| `vitrine` | 67 | mod | **D** | `0.11/0.42/0.90/0.27/304` | `0.36/0.84/0.0/0.18` | `0.14/0.75/0.14` | MYLO, ART, DARK! | Thick opaque bright-white mullion bars dominate all 3 scenes (prison-grid look on `DARK`) while bilinear refraction blurs pane interiors; replace opaque white lines with subtle translucent glass bevels + `fx_sample_bicubic`. |

### 4.5. LIGHT (13 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `gradient_map` | 71 | mod | **S** | `0.85/1.00/0.82/0.12/361` | `1.67/0.75/0.0/0.05` | `1.10/0.79/0.19` | - | SOTA razor-sharp tonal remapping (`sob=1.00`) with rich palette and clean contrast on all 3 sources. |
| `orton_glow` | 20 | leg | **A** | `0.74/1.00/0.93/0.06/256` | `1.15/0.75/0.0/0.03` | `0.65/0.78/0.06` | - | Authentic filmic Orton glow preserving 100% edge structure (`sob=1.00`) and crisp blacks. |
| `thermal` | 13 | leg | **A** | `0.74/0.98/0.90/0.16/325` | `0.75/0.59/0.4/0.03` | `0.95/0.78/0.35` | - | Crisp FLIR thermal rendering (`sob=0.98`) across all 3 scenes; optional slightly brighter ironbow hot-white peak. |
| `posterize` | 11 | leg | **A** | `0.83/1.00/0.92/0.06/244` | `1.11/0.61/0.0/0.03` | `0.92/0.75/0.07` | - | Razor-sharp clean banding (`sob=1.00`); slightly subtle on non-gradient areas, default 4-5 levels is clean. |
| `bloom` | 18 | leg | **B** | `0.53/0.96/0.98/0.09/233` | `1.25/0.77/0.0/0.02` | `0.15/0.87/0.10` | MYLO, WASH | Clean on `DETAIL`/`DARK`, but fixed threshold (`0.42`) blooms the entire daytime sky on `BRIGHT`, fogging dark bridge cables (`BRT sh=0.15`); gate with `fx_highlight_saliency` + adaptive threshold. |
| `dreamdust` | 69 | mod | **B** | `0.43/0.92/0.91/0.09/586` | `0.64/0.57/0.0/0.02` | `0.62/0.82/0.08` | ART | Tasteful on `BRIGHT`, but reads as 1px salt-and-pepper static on `DETAIL` gray patches and barely shows on `DARK` (`mae=0.02`); replace 1px speckles with soft circular micro-bokeh motes. |
| `duotone` | 10 | leg | **B** | `0.47/1.00/0.62/0.18/250` | `0.69/0.56/0.0/0.07` | `0.71/0.60/0.26` | WASH | Razor-sharp (`sob=1.00`), but heavily compressed washed-out dynamic range (`DR=0.56-0.62`) because shadow color lifts black to mid-slate; deepen shadow anchor to `luma <= 0.04` and lift light endpoint to `0.95`. |
| `anaglyph_3d` | 68 | mod | **B** | `0.31/0.62/0.92/0.21/283` | `1.12/0.67/0.0/0.09` | `0.50/0.75/0.14` | MYLO | Clean on `DARK` moon, but large default horizontal disparity creates heavy interference stripes on checkerboards and double-vision blur on 9pt text (`DET sh=0.31`); trim default shift 40%, use Dubois matrix + `fx_sample_bicubic`. |
| `halation` | 19 | leg | **C** | `0.68/0.99/0.93/0.05/230` | `0.92/0.67/0.0/0.00` | `0.46/0.83/0.05` | NOOP, DARK! | `NEAR_NOOP` (`mae=0.00`) on `DARK` even around a bright white moon and neon lasers; implement true wide red-orange exponential scatter around high-contrast bright edges (`luma > 0.72`). |
| `light_wind` | 72 | mod | **C** | `0.24/0.87/0.96/0.17/387` | `1.11/0.69/0.0/0.04` | `0.10/0.76/0.13` | MYLO, WASH | Cool directional flare on `DARK` moon, but smears entire `BRIGHT` sky/bridge into white haze (`BRT sh=0.10`) and blurs `DETAIL` checkerboards; restrict streaks strictly to isolated `fx_highlight_saliency` peaks over sharp unblurred base. |
| `edge_glow` | 70 | mod | **C** | `0.12/0.20/0.91/0.25/477` | `3.63/0.85/5.8/0.14` | `0.34/0.83/0.15` | MYLO, WASH, DARK! | Saturates fine textures into solid glowing cyan-violet mush (`DET sh=0.12, sob=0.20`) and explodes into 1px neon confetti on `DARK` windows (`sh=3.63`); extract edges from bilateral-denoised luma with hysteresis threshold and never blur the underlying base. |
| `warpbloom` | 74 | mod | **D** | `0.09/0.42/0.94/0.27/336` | `0.55/0.73/0.0/0.07` | `0.09/0.85/0.18` | MYLO, WASH | Severe double blur (`DET/BRT sh=0.09`): rubbery bilinear warp smears text while untamed pink bloom washes out `BRIGHT` sky; switch to `fx_sample_bicubic`, halve default warp, restrict bloom to saliency peaks. |
| `prism` | 73 | mod | **D** | `0.09/0.52/0.96/0.25/327` | `0.22/0.47/0.0/0.09` | `0.09/0.76/0.12` | MYLO, WASH, DARK! | Worst blur in `LIGHT` (`sh=0.09` on `DETAIL` and `BRIGHT`, `0.22/DR=0.47` on `DARK`); `prism.wgsl` fans 7 taps across ~65px at 82% mix; keep crisp central core, cut spectral span 2.5x, use `fx_sample_bicubic`, boost edge-only caustics. |

### 4.6. PAINT (10 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `oil_paint` | 80 | mod | **A** | `0.36/0.78/0.95/0.17/702` | `0.79/0.71/0.0/0.15` | `0.51/0.73/0.12` | INT-BLUR | Best painterly shader: directional Kuwahara brush strokes, rich `DR=0.95`, legible typography, clean dark sky; optimize tap cost (`702ms` compile/render). |
| `thin_film` | 81 | mod | **B** | `0.41/0.65/0.87/0.20/467` | `1.87/0.73/0.0/0.16` | `1.15/0.73/0.23` | DARK!, ART | Attractive iridescent sheen on `DETAIL`/`BRIGHT`, but creates noisy green/purple aliasing and vertical stripes on `DARK` water (`sob=0.27`); smooth interference phase via bilateral luma and attenuate on black sky. |
| `ink_sobel` | 12 | leg | **B** | `0.26/0.38/0.82/0.43/277` | `2.55/0.68/0.0/0.56` | `3.55/0.83/0.30` | DARK!, ART | Crisp ink illustration on `BRIGHT`, but turns `DARK` night into bright beige paper (`mae=0.56`) with vertical striping on water; add gradient noise floor and dark-paper option. |
| `emboss` | 77 | mod | **B** | `0.32/0.46/0.89/0.46/282` | `2.14/0.82/0.0/0.64` | `1.79/0.78/0.26` | DARK! | Clean metallic relief on `DETAIL`/`BRIGHT`, but strips all color/mood on `DARK` into flat pale gray (`mae=0.64`); blend source color/luma (`color_mix`) into shadows. |
| `chrome` | 75 | mod | **C** | `0.22/0.36/0.81/0.34/287` | `3.00/0.79/0.0/0.27` | `2.41/0.74/0.35` | MYLO, DARK!, ART | `chrome.wgsl` fills non-edge regions with flat dead matte slate (`sh=0.22` muddy gray on `DETAIL`) and aliases 1px `DARK` windows (`sh=3.00`); render full-surface smooth metallic environment map from denoised 5x5 normals. |
| `molten_metal` | 79 | mod | **C** | `0.11/0.34/0.83/0.34/298` | `1.67/0.85/2.6/0.13` | `1.86/0.89/0.49` | MYLO, DARK! | Muddy near-black outline filter (`DET sh=0.11`, `BRT mae=0.49`) with zero glowing molten gold/copper surface reflections; build smooth molten heightfield + warm metallic BRDF. |
| `waves` | 83 | mod | **C** | `0.17/0.53/0.89/0.24/294` | `0.28/0.61/0.0/0.09` | `0.20/0.74/0.12` | MYLO, WASH | Noticeable bilinear blur on all 3 sources (`sh=0.17-0.28`) + pale diagonal haze stripes over black `DARK` sky; use `fx_sample_bicubic` and crisp Fresnel crest speculars instead of broad white bands. |
| `crystallize` | 76 | mod | **C** | `0.01/0.06/0.93/0.26/321` | `0.04/0.58/0.0/0.10` | `0.04/0.75/0.15` | MYLO, ART | Oversized flat untextured Voronoi polygons obliterate text, bridge, and skyline (`sob=0.05-0.06`); shrink cells 45%, add crisp crystal facet bevel shading (`fx_voronoi_crisp`) and highlight retention. |
| `marble` | 78 | mod | **C** | `0.11/0.20/0.89/0.31/312` | `0.35/0.41/0.0/0.09` | `0.13/0.76/0.20` | MYLO, WASH, DARK! | Excessive domain warp + bilinear blur produces melted plastic blobs (`DET sh=0.11, sob=0.20`, `DRK DR=0.41`); cut warp amplitude 40%, use `fx_sample_bicubic`, add crisp mineral veining. |
| `watercolor` | 82 | mod | **D** | `0.10/0.57/0.80/0.31/687` | `0.20/0.42/0.0/0.35` | `0.20/0.69/0.14` | MYLO, WASH, DARK! | Muddy blurry wash (`DET sh=0.10`), turns `DARK` into washed-out sky-blue haze (`DR=0.42, mae=0.35`) due to `l_floor=0.37` + ultramarine shadow mix; replace with edge-preserving Kuwahara wash + dark capillary rim + `fx_dark_guard`. |

### 4.7. GLITCH (9 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `vhs` | 23 | leg | **A** | `0.43/0.75/0.93/0.14/285` | `0.71/0.64/0.0/0.04` | `0.59/0.84/0.09` | - | Convincing analog VHS tracking tears and chroma bleed while keeping text legible and shadows intact. |
| `forensics` | 87 | mod | **A** | `0.95/0.98/0.91/0.11/262` | `2.59/0.90/0.0/0.06` | `1.48/0.89/0.16` | - | Razor-sharp split-panel thermal/mono diagnostic look (`sob=0.91-0.98`) with clean HUD brackets; refine seam transition slightly on `DETAIL`. |
| `lofi` | 88 | mod | **B** | `0.55/0.99/0.84/0.10/337` | `0.64/0.65/0.0/0.04` | `0.36/0.78/0.10` | MYLO | Warm film tone on `DETAIL`/`DARK`, but softens `BRIGHT` high-frequency trusses (`sh=0.36`) and lifts blacks slightly; keep luma crisp and soften chroma/grain only. |
| `digital_distortion` | 86 | mod | **B** | `0.38/0.72/0.92/0.17/297` | `0.84/0.67/0.0/0.06` | `0.41/0.84/0.11` | MYLO | Energetic Photomosh glitch bands on `DARK`, slightly broad smear across `DETAIL` text and `BRIGHT` (`sh=0.41`); restrict corruption to sharp 15-25% integer-snapped bands. |
| `glitch` | 24 | leg | **B** | `0.37/0.80/0.89/0.18/222` | `0.41/0.55/0.0/0.06` | `0.25/0.75/0.11` | MYLO | Global chromatic shift softens non-glitched regions across the entire frame (`BRT sh=0.25`); confine RGB channel separation strictly inside active tear slices. |
| `beacon` | 84 | mod | **C** | `0.41/0.75/0.88/0.20/330` | `0.98/0.74/0.0/0.14` | `0.22/0.71/0.16` | DARK!, WASH | `beacon.wgsl` paints an all-over grid of cyan `X`/`+` crosses across empty `DARK` sky and white LED squares washing out `BRIGHT` sky (`sh=0.22`); gate beacons strictly to highlight saliency peaks (or implement a true rotating radar sweep matching the "RADAR BEACON" label). |
| `datamosh` | 85 | mod | **C** | `0.29/0.44/0.91/0.24/391` | `0.65/0.65/0.1/0.12` | `0.67/0.79/0.16` | ART | Adds synthetic thin square wireframe outlines and purple tint even over empty water/sky; remove artificial box strokes and perform clean saliency-driven macroblock MV displacement. |
| `pixel_sort` | 89 | mod | **C** | `0.79/0.98/0.98/0.06/408` | `1.38/0.75/0.0/0.01` | `0.77/0.87/0.07` | NOOP | `NEAR_NOOP` on `DARK` (`mae=0.01`) and barely visible on `DETAIL`/`BRIGHT` (`mae=0.06-0.07`); `pixel_sort.wgsl` 8-tap rank check + `silhouette_lock` rejects almost all pixels - lower activation threshold and extend crisp run-length streak spans. |
| `scanline` | 90 | mod | **D** | `0.18/0.55/0.98/0.18/265` | `0.30/0.70/44.6/0.05` | `1.10/0.96/0.15` | CRUSH, MYLO, ART | `44.6%` black crush on `DARK` + severe vertical softening/moire on `DETAIL` (`sh=0.18`); remove vertical pre-blur, use crisp integer-aligned CRT scanlines with `1.25x` bright-line energy compensation. |

### 4.8. WARP (9 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `twirl` | 98 | mod | **A** | `0.43/0.64/0.93/0.20/226` | `0.73/0.64/0.0/0.03` | `0.50/0.83/0.10` | - | Cleanest, sharpest geometric warp in category across all 3 sources; adding `fx_sample_bicubic` in the vortex core will make it `S`. |
| `liquid_refraction` | 21 | leg | **B** | `0.17/0.57/0.93/0.18/213` | `0.32/0.62/0.0/0.04` | `0.24/0.84/0.09` | MYLO | Smooth organic liquid flow with clean DR, but single-tap bilinear drops sharpness (`DET 0.17`, `BRT 0.24`); switch to `fx_sample_bicubic`. |
| `pinch` | 92 | mod | **B** | `0.17/0.47/0.93/0.25/230` | `0.28/0.59/0.0/0.05` | `0.17/0.83/0.13` | MYLO | Clean radial lens pinch, but bilinear softening + default RGB fringe blurs 1px lines (`sh=0.17-0.28`); switch to `fx_sample_bicubic` and cut default prism dispersion 60%. |
| `spherize` | 97 | mod | **B** | `0.12/0.37/0.89/0.28/272` | `0.21/0.56/0.0/0.09` | `0.15/0.75/0.17` | MYLO | Nice full-frame convex dome, but `spherize.wgsl` bilinear fetch + 12px RGB prism spread drops sharpness to `0.12-0.21`; use `fx_sample_bicubic` + halve default `disp_amt`. |
| `shear` | 95 | mod | **B** | `0.14/0.24/0.93/0.32/226` | `0.30/0.55/0.0/0.06` | `0.24/0.84/0.16` | MYLO | Clean geometric slant, degraded by bilinear softness (`DET 0.14`) and rainbow edge fringing on `BRIGHT` cables; use `fx_sample_bicubic` and zero default chroma fringe. |
| `polar` | 93 | mod | **B** | `0.15/0.06/0.95/0.44/227` | `0.53/0.60/0.0/0.08` | `0.80/0.85/0.32` | MYLO, ART | Strong on `BRIGHT`/`DARK`, but bilinear softness + pole aliasing on `DETAIL` (`sh=0.15`); use `fx_sample_bicubic` and AA the central pole singularity. |
| `zigzag` | 99 | mod | **C** | `0.12/0.42/0.89/0.26/251` | `0.30/0.58/0.0/0.08` | `0.17/0.74/0.16` | MYLO, ART | Heavy bilinear blur (`DET 0.12`, `BRT 0.17`) + ugly chromatic double-fringing on `BRIGHT` cables and `DARK` moon; switch to `fx_sample_bicubic`, remove default RGB split, moderate wave frequency. |
| `ripple` | 94 | mod | **C** | `0.15/0.56/0.91/0.23/286` | `0.28/0.61/0.0/0.12` | `0.17/0.73/0.12` | MYLO, WASH, DARK! | Bilinear blur + thick milky gray concentric rings pasted over `DARK` city and `BRIGHT` sky (`DR=0.73`); replace opaque gray shading rings with crisp `fx_sample_bicubic` refraction + subtle thin specular crests. |
| `smudge` | 96 | mod | **D** | `0.11/0.54/0.88/0.26/363` | `1.36/0.65/0.0/0.09` | `0.11/0.71/0.14` | MYLO, ART | Destructive vertical barcode streak obliterates `DETAIL` text (`sh=0.11`), `BRIGHT` bridge (`sh=0.11`), and `DARK` skyline; rewrite as coherent directional paint-smudge along smooth flow field with `fx_sample_bicubic`. |

### 4.9. LIVE (6 FX)

| Mode | Code | Type | Grade | DET (`sh/sb/DR/mae/ms`) | DRK (`sh/DR/cr/mae`) | BRT (`sh/DR/mae`) | Flags | Visual Critique & Upgrade Note |
|---|---:|---|:-:|---|---|---|---|---|
| `water_flow` | 26 | leg | **C** | `0.84/0.98/0.93/0.03/230` | `0.89/0.65/0.0/0.01` | `0.75/0.84/0.04` | NOOP | Preserves sharpness cleanly, but `NEAR_NOOP` on `DARK` (`mae=0.01`) and barely visible on `DETAIL`; add crisper bicubic water caustics/ripples in the lower horizon band. |
| `particles` | 29 | leg | **C** | `0.86/1.00/0.93/0.02/228` | `0.96/0.67/0.0/0.01` | `0.80/0.84/0.03` | NOOP | Clean base sharpness, but `mae=0.01-0.03` across all 3 sources (barely visible rain/bokeh); increase particle density, add 2-3 parallax depth layers and adaptive luminosity. |
| `sunbeams` | 27 | leg | **C** | `0.76/1.00/0.93/0.04/305` | `0.95/0.67/0.0/0.00` | `0.76/0.82/0.04` | NOOP, DARK! | `mae=0.00` on `DARK` and faint on `BRIGHT`; cast volumetric screen-blended god-rays from brightest upper-frame anchor with clean soft falloff. |
| `twinkle` | 30 | leg | **C** | `0.77/0.99/0.98/0.03/333` | `0.97/0.69/0.0/0.00` | `0.51/0.87/0.04` | NOOP, ART | `mae=0.00` on `DARK` (barely any star sparkles), yet injects patchy gray squares into `DETAIL` checkerboard blocks; remove square block noise and trigger crisp 4-point star flares strictly on bright point peaks. |
| `breeze` | 28 | leg | **D** | `0.40/0.97/0.93/0.06/237` | `0.84/0.64/0.0/0.01` | `0.59/0.84/0.05` | MYLO, ART, NOOP | Broken sway mask generates large blurry moire blobs on `DETAIL` resolution patches (`sh=0.40`) while remaining `NEAR_NOOP` (`mae=0.01`) on `DARK`; fix foliage/vertical sway mask and sample with `fx_sample_bicubic`. |
| `living_scene` | 25 | leg | **D** | `0.20/0.55/0.93/0.19/348` | `0.37/0.62/0.0/0.04` | `0.29/0.84/0.09` | MYLO, ART | Worst in `LIVE`: broken parallax/breeze mask creates large blurry blobs on `DETAIL` (`sh=0.20`) and global bilinear softening (`DRK 0.37`, `BRT 0.29`) with weak ambient liveliness; fix mask, adopt `fx_sample_bicubic`, and balance rays/water/particles. |

---

## 5. Prioritized Upgrade Roadmap for MT #14 - MT #22

> **Mandatory Shared Foundation (before or in MT #14) in `shaders/fx/common/fx_std.wgsl`**:
> 1. `fx_sample_bicubic(uv)` - 5-tap Catmull-Rom bicubic fetch using hardware bilinear taps (HLSL SM 5.0 & Metal 2.4 safe, zero local arrays).
> 2. `fx_sample_peak_cell(uv, cell_uv)` - 4-tap highlight-preserving cell sampler for mosaics/LED/pixel grids on dark scenes.
> 3. `fx_dark_guard(luma)` - smooth shadow-floor protection (`luma < 0.04`) preventing `fx_adaptive_exposure` and paper/stipple/hatch shaders from lifting midnight skies to milky gray.

| MT | Category | Target FX & Surgical Actions | Quantitative Acceptance Gates (`windows-fx-quality.ps1`) |
|---|---|---|---|
| **MT #14** | **WARP** (9 FX) | Switch `pinch`, `spherize`, `shear`, `liquid_refraction`, `polar`, `zigzag`, `ripple`, `smudge` (+ `twirl` core) to `fx_sample_bicubic`; cut/zero default RGB fringe; replace gray rings in `ripple` with specular crests; rewrite `smudge` as smooth flow-field paint smear. | `DET sharp >= 0.40`, `BRT sharp >= 0.45` across all non-smudge warps; zero rainbow doubling on `BRIGHT` cables; `ripple DRK DR >= 0.65`. |
| **MT #15** | **LIVE** (6 FX) | Fix displacement mask bug in `living_scene` & `breeze` + switch to `fx_sample_bicubic`; remove square noise patches in `twinkle`; lift `water_flow`, `sunbeams`, `particles`, `twinkle` out of `NEAR_NOOP` on `DARK`/`BRIGHT`. | Zero moire blobs on `DETAIL`; `living_scene DET sharp >= 0.65`; all 6 LIVE FX `mae >= 0.03` on `DARK` or `BRIGHT` with crisp detail retention. |
| **MT #16** | **LIGHT** (13 FX) | Rewrite `prism` (crisp core, 2.5x tighter spectral fan, bicubic) and `warpbloom` (bicubic + peak-only bloom); switch `bloom` & `light_wind` to `fx_highlight_saliency` so `BRIGHT` skies stay crisp; restore red-orange halo in `halation` on `DARK`; bilateral edge extraction in `edge_glow`; widen `duotone` DR. | `prism`/`warpbloom` `DET sharp >= 0.35`; `bloom`/`light_wind` `BRT sharp >= 0.45`; `halation DRK mae >= 0.03`; `duotone DET/BRT DR >= 0.80`; `edge_glow DET sharp >= 0.45`. |
| **MT #17** | **PRINT** (16 FX) | Rewrite `risograph` (add deep `K`/indigo plate, `1.8px` offset, crisp screen), `cmyk_drops` (3x smaller dots), `pointillize` (2.5x smaller beads on tinted canvas); fix `DARK` collapse in `comic`, `sketch`, `crosshatch`, `stippling`, `halftone`; boost `engraving`/`woodblock` contrast on `DARK`. | Zero `WASHED_OUT` on `DARK` (`DR >= 0.55`); `risograph DET sharp >= 0.45, DRK DR >= 0.60`; `comic DRK DR >= 0.55`; legible 24pt text in `halftone`/`cmyk_drops`/`pointillize`. |
| **MT #18** | **PAINT** (10 FX) | Rewrite `watercolor` (anisotropic Kuwahara wash + dark capillary edge + `fx_dark_guard`, remove `l_floor=0.37`); move `marble` & `waves` to `fx_sample_bicubic`; full-surface smooth metallic BRDF for `chrome` & `molten_metal`; shrink & bevel `crystallize` facets; fix `DARK` water stripes in `ink_sobel`/`thin_film`/`emboss`. | `watercolor DRK DR >= 0.60`; `marble`/`waves` `DET sharp >= 0.35`; `chrome`/`molten_metal` smooth reflections without flat matte slate fill. |
| **MT #19** | **GRID** (15 FX) | Fix `led_matrix` (`41.7%` crush -> `<=15%`) and `pixel_art`/`hex_mosaic` (`DRK DR >= 0.58`) via hard nearest/SDF grout + `fx_sample_peak_cell`; 2x4 sub-dot sampling in `braille_led`; refine cell pitch & dark speculars in `lego`, `disco`, `shape_dots`, `shape_lines`. | `led_matrix DRK cr <= 15%`; `pixel_art`/`hex_mosaic` `DRK DR >= 0.58`; legible 24pt header in `braille_led` and `pixel_art`. |
| **MT #20** | **GLITCH** (9 FX) | Remove vertical blur & `44.6%` crush in `scanline`; strengthen `pixel_sort` span sorting out of `NEAR_NOOP`; remove box wireframes/purple wash in `datamosh`; confine RGB split inside glitch slices in `glitch`/`digital_distortion`; saliency-gate `beacon` (or true radar sweep); preserve luma sharpness in `lofi`. | `scanline DET sharp >= 0.50` & `DRK cr <= 15%`; `pixel_sort DRK mae >= 0.04`; `glitch BRT sharp >= 0.55`; `beacon BRT sharp >= 0.50`. |
| **MT #21** | **GEO** (12 FX) | Switch `kaleidoscope` & `droste` to `fx_sample_bicubic` + AA seams; bilateral-smoothed luma contours for `topography` on `DARK`; color-preserving LIC streamlines for `flow_field`; shrink & edge-align `low_poly`/`iso_extrude`; relax NMS in `specimen`; energy-mask `truchet`/`forms` and brighten `neon_grid` on `DARK`. | `kaleidoscope`/`droste` `DET sharp >= 0.40`; `topography DRK sob >= 0.65`; zero zebra artifacts in `flow_field`; `specimen` tracks >= 5 targets on `DETAIL`/`DARK`. |
| **MT #22** | **GLASS** (8 FX) | Redesign `vitrine` (thin translucent beveled mullions + `fx_sample_bicubic`) and `fluted_glass` (cylindrical Fresnel + bicubic); triple outer CoC blur in `tilt_shift`; add IGN step jitter in `radial_blur`, `motion_blur`, and `frosted_glass`. | `vitrine`/`fluted_glass` `DET sharp >= 0.35`; `tilt_shift DRK/BRT mae >= 0.05`; zero discrete tap stepping on `DARK` moon. |

---

## 6. Re-Running the Rig (MT #14 - MT #22 Quick Usage)

```powershell
# Re-run a single category in ~5-15 seconds (e.g., MT #14 WARP)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\windows-fx-quality.ps1 `
    -Category WARP -Sources DETAIL,DARK,BRIGHT -OutDir C:\Temp\mt14-warp

# Re-run specific FX modes during shader iteration (~2-4 seconds)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\windows-fx-quality.ps1 `
    -Mode risograph,cmyk_drops,pointillize -Sources DETAIL,DARK -OutDir C:\Temp\mt17-iter

# Full 98-FX 3-source regression check (~2.5 minutes)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\windows-fx-quality.ps1 `
    -Sources DETAIL,DARK,BRIGHT -OutDir C:\Temp\fx-full -JsonOut C:\Temp\fx-full\metrics.json
```
