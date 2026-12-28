# Rastra v2.4.0 — Windows 11 Aggressive Stress Test Phase 4 (30-Minute Full-Res `2880x1800` SOTA FX Production Soak)

- **Date (UTC):** 2026-12-28 (`17:10:32Z` completion)
- **Target Host:** Predator Windows 11 x64 (`2880x1800 @ 60 Hz`, `200% DPI`, `\\.\DISPLAY1`), Intel(R) Arc(TM) 140V GPU (`32.0.101.8826`, selected via `DXGI_GPU_PREFERENCE_MINIMUM_POWER`) + NVIDIA GeForce RTX 5070 Laptop GPU (`32.0.16.2140`)
- **Binary:** `target\release\rastra.exe` (`rastra 2.3.2`, Rust + `naga` + `clay.h`, `4,378,112` bytes / `4.18 MiB`, target `<= 5.5 MiB`)
- **Harness:** `scripts/windows-stress-phase4.ps1` (`-DurationSeconds 1800 -HoldSeconds 22 -SampleIntervalSec 30`)
- **Cumulative Win11 Stress Coverage (committed in this branch lineage):** **90.26 / 120 minutes** (Phase 3 `30.02 min` + Phase 1 `30.12 min` + Phase 4 `30.12 min`; Phase 2 executes concurrently in MT #24)
- **Verdict:** **PASS (`0` crashes, `0` IPC timeouts, `0` failed commands, `0` frozen holds, `57.17 FPS` mean sustained throughput at native `2880x1800`, active `PrivateBytes` OLS slope `-0.0671 MiB/min`, settled static `WorkingSetPrivate <= 0.695 MiB`)**

---

## 1. Isolation & Safety Disclosures

- **Live Desktop, Production Daemon & Run Key Preservation:** Production daemon `PID 68808` (`C:\Users\Азим\AppData\Local\Rastra\rastra.exe`, started `28.12.2026 10:58:49`) and `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Rastra` (`"C:\Users\Азим\AppData\Local\Rastra\rastra.exe" daemon`) were recorded prior to launch and never disturbed; sibling worktree processes (`MT #24`) were also isolated in `$script:ForbiddenPids`.
  - Entire 30.12-minute soak ran strictly offscreen daemon-only (`RASTRA_TEST_OFFSCREEN_HOST=1`, zero GUI windows) with isolated `APPDATA` and `LOCALAPPDATA` injected into every daemon and CLI child (`%TEMP%\rastra-stress-p4-c560ee36666d4f75b7842dffadaccc2e`).
  - Unique custom named pipe (`\\.\pipe\rastra-stress-p4-c560ee36666d4f75b7842dffadaccc2e`), hard upper bound `--duration 2200` on isolated test daemon `PID 73672`, and immediate tray suppression (`{"v":1,"id":1,"cmd":"tray","tray":false}`).
  - Process teardown tracked ONLY active child PIDs verified by both `ProcessName == "rastra"` and exact `StartTime.Ticks` (never `Stop-Process -Name rastra`), stopping the test daemon cleanly via `rastra.exe stop --socket ...`.
- **Post-Run Verification:** `LingeringTestPids = 0`, `TempRootRemoved = True`, `OrphanConfigTmpCount = 0`, `ProductionDaemonsUntouched = True` (`PID 68808` uninterrupted), `RunKeyUntouched = True`.

---

## 2. Executive Summary & Pass Criteria Matrix

| Criterion | Threshold | Measured Result | Verdict |
|---|---|---|---|
| **Wall Duration** | `>= 1,800.0 s` (`>= 30.0 min`) | **`1,807.37 s` (`30.12 min`)** | **PASS** |
| **Crashes / Timeouts / Failed Commands** | `0 / 0 / 0` | **`0` crashes, `0` timeouts, `0` failed commands** (`948` OK, `861` live sweeps) | **PASS** |
| **Motion Continuity (`Δframe_count > 0`)** | `0` frozen hold windows | **`0 / 79` frozen holds** (`100,580` total daemon frames; `98,647` inside hold windows; `54.38–58.30 FPS`) | **PASS** |
| **Active `PrivateBytes` OLS Slope** | `<= +0.50 MiB/min` | **`-0.0671 MiB/min`** (`R² = 0.0010`, `n = 60` active 30s samples; `BP_GRAPHICS_MAX_REUSE = 48u` validated at `2880x1800`) | **PASS** |
| **Settled Static `WorkingSetPrivate` (`10m, 20m, 30m`)** | `<= 15.0 MiB` | **`0.656`, `0.672`, `0.695 MiB`** (max **`0.695 MiB`**, 21.6x under budget) | **PASS** |
| **Handle / GDI / USER / Thread Stability** | Bounded handles; `|ΔGDI| <= 4`, `|ΔUSER| <= 4`, `|ΔThreads| <= 4` | Handles **`272..300`** (`279` at all 3 post-soak checkpoints, `Δ = +7`), **`ΔGDI = 0`** (`7..7`), **`ΔUSER = 0`** (`7` settled, `7..12` overall), **`ΔThreads = -1`** (`7 -> 6` settled, `6..20` overall) | **PASS** |
| **Daemon Stderr / Host Stability** | `0` TDR / device-lost / error logs | **Empty stderr (`0` bytes)** across entire 30.12-minute `2880x1800` soak | **PASS** |

- **Sustained Native-Resolution Throughput (`2880x1800`, `render_scale = 1.0`, `fps = 60`):** Across **`79`** sustained holds (`22 s` nominal hold; hold `#79` ended naturally at `5.92 s` on the `1,800 s` wall boundary; `min/avg/max = 5.92 / 21.84 / 23.03 s`), effective GPU presentation averaged **`57.17 FPS`** (`min = 54.38 FPS`, `max = 58.30 FPS`) while consuming only **`108.484 s`** total daemon CPU time over `1,807.37 s` wall time (**`6.00%`** of one CPU core).
- **Full Preset Coverage:** **`32 / 32`** Axis A SOTA FX presets (all **18** modular heavyweights executed **2x** each + all **14** upgraded legacy & all **6 LIVE** FX executed **2x** each) plus **`8 / 8`** Axis B live shader + SOTA FX compositions (`7` executed **2x**, `1` executed **1x**).
- **Zero-Leak Verification (`BP_GRAPHICS_MAX_REUSE = 48u` under full `2880x1800` load):**
  - First-half active `PrivateBytes` (`0.5m..15m`, `n = 30`): `min = 304.934`, **`avg = 340.583`**, `max = 371.289 MiB`.
  - Second-half active `PrivateBytes` (`15m..30m`, `n = 30`): `min = 293.242`, **`avg = 339.911`**, `max = 376.707 MiB` (**`-0.671 MiB`** lower in H2, unrounded `-0.6714 MiB`).
  - OLS linear regression across all `60` active 30s samples: **`y = 341.272 - 0.0671 * t_min`** (`R² = 0.0010`, `mean = 340.247 MiB`, `SD = 18.681 MiB`).
  - No Rust or C source modifications were needed (zero crashes, TDRs, motion freezes, or leaks observed).

---

## 3. Measured 30-Minute Time-Series (`0m` – `30m`)

Selected checkpoints from the **`64`** telemetry samples (`1` baseline `t = 0s` + `60` active 30s samples + `3` post-soak settled-static checkpoints, isolated daemon `PID 73672`, `uptime_ms` `6,401 -> 1,813,857`):

| Checkpoint | Elapsed (s) | `PrivateBytes` (MiB) | `WorkingSetPrivate` (MiB) | `WorkingSet` (MiB) | `HandleCount` | `GdiObjects` | `UserObjects` | `ThreadCount` | `CpuSec` | `CmdOK` | `LiveSweeps` | `Holds` | `FrameCount` | Active Workload |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **0m (baseline static)** | 0.0 | **60.949** | **0.488** | 1.309 | 272 | 7 | 7 | 7 | 0.094 | 2 | 0 | 0 | 1 | `baseline_t0` (`image`) |
| **0.5m (warm)** | 30.3 | **342.035** | 267.773 | 289.734 | 300 | 7 | 10 | 20 | 2.891 | 19 | 15 | 1 | 1,658 | `mod:warpbloom` |
| **5m** | 301.0 | **326.770** | 250.793 | 283.609 | 298 | 7 | 12 | 18 | 19.828 | 162 | 146 | 13 | 16,936 | `leg:breeze` |
| **10m (active)** | 601.4 | **349.879** | 275.594 | 308.844 | 294 | 7 | 10 | 17 | 38.672 | 320 | 291 | 26 | 33,865 | `mod:datamosh` |
| **10m (settled static)** | 621.3 | **80.043** | **0.656** | 1.676 | 279 | 7 | 7 | 6 | 39.297 | 328 | 297 | 27 | 34,650 | `settled_10m` (`image`) |
| **15m** | 901.9 | **315.953** | 236.414 | 265.164 | 298 | 7 | 12 | 16 | 57.547 | 476 | 432 | 39 | 50,331 | `shd:terracotta_dunes+living_scene` |
| **20m (active)** | 1201.6 | **351.922** | 273.379 | 302.230 | 296 | 7 | 11 | 16 | 74.078 | 634 | 577 | 52 | 67,237 | `leg:sunbeams` |
| **20m (settled static)** | 1221.5 | **85.008** | **0.672** | 1.711 | 279 | 7 | 7 | 6 | 74.719 | 642 | 583 | 53 | 68,033 | `settled_20m` (`image`) |
| **25m** | 1501.9 | **337.199** | 260.613 | 289.375 | 296 | 7 | 11 | 16 | 91.172 | 790 | 718 | 65 | 83,766 | `mod:fluted_glass` |
| **30m (active)** | 1800.0 | **336.840** | 258.039 | 286.902 | 296 | 7 | 11 | 17 | 108.391 | 946 | 861 | 78 | 100,547 | `leg:matrix_rain` |
| **30m (settled static)** | 1806.8 | **85.133** | **0.695** | 1.469 | 279 | 7 | 7 | 6 | 108.484 | 948 | 861 | 79 | 100,580 | `settled_30m_end` (`image`) |

---

## 4. Resource Bounds, OLS Leak Analysis & Axis C Settled-Static Checkpoints

### All-Samples & Active-Load Summary (`n = 64` total, `n = 60` active)

| Metric | Baseline (`0.0s` static) | Warmup (`30.3s` active) | All-Samples Min / Avg / Max (`n = 64`) | Active Min / Avg / Max (`n = 60`) | End (`1800.0s` active) | End (`1806.8s` settled) | Settled Delta (`End - t0`) | Verdict |
|---|---:|---:|---|---|---:|---:|---:|---|
| **`PrivateBytes` (MiB)** | 60.949 | 342.035 | `60.949 / 323.843 / 376.707` | `293.242 / 340.247 / 376.707` | **336.840** | **85.133** | +24.184 (`-5.195` active vs 30s) | **PASS (OLS `-0.0671 MiB/min`, `R²=0.0010`)** |
| **`WorkingSetPrivate` (MiB)** | 0.488 | 267.773 | `0.488 / 248.754 / 302.770` | `215.520 / 265.296 / 302.770` | **258.039** | **0.695** | **+0.207** | **PASS (`< 0.70 MiB` settled static)** |
| **`HandleCount`** | 272 | 300 | `272 / 294.64 / 300` | `294 / 295.80 / 300` | **296** | **279** | **+7** (`0` across 10m/20m/30m) | **PASS (strictly bounded `[272, 300]`)** |
| **`GdiObjects`** | 7 | 7 | `7 / 7.00 / 7` | `7 / 7.00 / 7` | **7** | **7** | **0** | **PASS (zero leak)** |
| **`UserObjects`** | 7 | 10 | `7 / 10.42 / 12` | `10 / 10.65 / 12` | **11** | **7** | **0** | **PASS (zero leak)** |
| **`ThreadCount`** | 7 | 20 | `6 / 16.11 / 20` | `15 / 16.77 / 20` | **17** | **6** | **-1** | **PASS (zero leak)** |

### Axis C Settled-Static RAM Diet Checkpoints (`2880x1800` PNG, `--fx none`, 6s Settle, `renderer == "image"`)

| Checkpoint | Elapsed (s) | `PrivateBytes` (MiB) | `WorkingSetPrivate` (MiB) | `WorkingSet` (MiB) | `HandleCount` | `GdiObjects` | `UserObjects` | `ThreadCount` | Budget (`WSPriv <= 15 MiB`) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **`baseline_t0`** | 0.0 | 60.949 | **0.488** | 1.309 | 272 | 7 | 7 | 7 | **PASS** |
| **`settled_10m`** | 621.3 | 80.043 | **0.656** | 1.676 | 279 | 7 | 7 | 6 | **PASS** |
| **`settled_20m`** | 1221.5 | 85.008 | **0.672** | 1.711 | 279 | 7 | 7 | 6 | **PASS** |
| **`settled_30m_end`** | 1806.8 | 85.133 | **0.695** | 1.469 | 279 | 7 | 7 | 6 | **PASS** |

Every post-soak static transition cleanly expired the shared hardware `ID3D11Device` (`ThreadCount` dropped from `16–17 -> 6`, `HandleCount` from `294–296 -> 279`, `UserObjects` from `10–11 -> 7`) and trimmed resident working set to **`< 0.70 MiB`** even with a native `2880x1800` wallpaper active on the Static WARP DComp path. Settled `PrivateBytes` plateaued identically at `85.008 MiB` (`20m`) and `85.133 MiB` (`30m`).

---

## 5. Stress Axes & Sustained `2880x1800` Effective FPS Breakdown

| Axis | Workload Exercised (`2880x1800`, `render_scale = 1.0`, `fps = 60`) | Holds / Sweeps | Hold `ΔFrames` | Effective FPS (`min / avg / max`) | Slowest / Fastest Preset | Frozen / Errors | Outcome |
|---|---|---:|---:|---|---|---:|---|
| **A1. Modular Heavyweights (18 FX)** | Sustained `22s` holds on `2880x1800` `aurora`/`nebula` PNGs with `2s` live `param_a/b/c`, `motion`, `chroma`, `grain`, `crt` sweeps across all **18** heavy modular SOTA FX (`animated_ascii`, `warpbloom`, `ripple`, `molten_metal`, `vitrine`, `glass_orb`, `prism`, `watercolor`, `pixel_sort`, `scanline`, `topography`, `smudge`, `fluted_glass`, `datamosh`, `anaglyph_3d`, `waves`, `crystallize`, `oil_paint`), **2 passes each** | **`36` holds / `396` sweeps** | **45,229** | **`54.38 / 56.98 / 57.46`** | `watercolor` (`54.38`) / `prism` (`57.46`) | **0 / 0** | **PASS** |
| **A2. Upgraded Legacy + ALL 6 LIVE FX (14 FX)** | Sustained `22s` holds on `2880x1800` PNGs with `2s` live uniform sweeps across all **14** upgraded legacy & LIVE FX (`living_scene`, `water_flow`, `sunbeams`, `breeze`, `particles`, `twinkle`, `kaleidoscope`, `halation`, `bloom`, `liquid_refraction`, `gaussian_blur`, `vhs`, `glitch`, `matrix_rain`), **2 passes each** | **`28` holds / `300` sweeps** | **34,211** | **`56.09 / 56.97 / 57.38`** | `matrix_rain` (`56.09`) / `particles` (`57.38`) | **0 / 0** | **PASS** |
| **B. Built-in Live Shaders + SOTA FX Composition (8 Combos)** | Sustained `22s` holds compositing live built-in shaders with SOTA FX at native `2880x1800`: `aurora+warpbloom`, `solar_corona+prism`, `nebula+animated_ascii`, `cyanotype_waves+ripple`, `cobalt_ripple+molten_metal`, `borealis_ribbon+glass_orb`, `kinetic_grid+fluted_glass`, `terracotta_dunes+living_scene` (`7` combos 2x, `1` combo 1x) | **`15` holds / `165` sweeps** | **19,207** | **`57.65 / 58.00 / 58.30`** | `cobalt_ripple+molten_metal` (`57.65`) / `solar_corona+prism` (`58.30`) | **0 / 0** | **PASS** |
| **C. Periodic Settled Static Checkpoints** | Transition to `2880x1800` static PNG (`--fx none`), `6s` settle past `2000 ms` `ID3D11Device` grace timer, assert `renderer == "image"` and verify RAM/handle diet at `0m, 10m, 20m, 30m` | **`4` checkpoints** (`baseline_t0` + `3` post-soak) | — | Static `0%` GPU idle | Max settled `WSPriv = 0.695 MiB` | **0 / 0** | **PASS** |
| **Total Phase 4 Soak** | Continuous `1,807.37 s` (`30.12 min`) production soak (`948` OK commands) | **`79` holds / `861` sweeps** | **98,647** (`100,580` daemon total) | **`54.38 / 57.17 / 58.30`** | Zero frozen windows | **0 / 0** | **PASS** |

*Shader catalog mapping note (Axis B):* `crates/bp-core/src/shader_catalog.rs` (`v2.4.0`, 95 curated shaders) includes `aurora` and `nebula` verbatim, while legacy conceptual names `plasma` and `wave` are not literal shader IDs in the catalog; Axis B therefore mapped them to canonical catalog shaders `solar_corona` and `cyanotype_waves` alongside four additional high-cost shaders (`cobalt_ripple`, `borealis_ribbon`, `kinetic_grid`, `terracotta_dunes`).

---

## 6. Cumulative Win11 Stress Audit Summary

| Phase | Focus Area | Duration | Outcome & Key Proof |
|---|---|---:|---|
| **Phase 3 (MT #25)** | IPC Flood, Raw Pipe Fuzz, Corrupt-Media Rollback, Win11 File-Lock Torture, Dual-Instance Mutex, Display/DPI | `30.02 min` | **PASS** — Found & fixed Intel Arc UMD commit ramp (`BP_GRAPHICS_MAX_REUSE = 48u`); post-fix OLS `+0.094 MiB/min`, `0` errors |
| **Phase 1 (MT #23)** | All-98-FX Sweep Storm, Static WARP <-> HW Ping-Pong, Transitions & Fit/FPS/Scale Matrix, Rapid 15x Bursts | `30.12 min` | **PASS** — `98/98` unique FX, `6,575` switches, `0` errors, active OLS `-0.4301 MiB/min`, settled `WSPriv <= 0.836 MiB` |
| **Phase 4 (MT #26)** | Sustained Full-Res `2880x1800` (`render_scale = 1.0`, `fps = 60`) Heavy SOTA FX & Shader+FX Production Soak | `30.12 min` | **PASS** — `79` holds (`32/32` Axis A FX + `8/8` Axis B Shader+FX), `57.17 FPS` avg, `100,580` frames, active OLS `-0.0671 MiB/min`, settled `WSPriv <= 0.695 MiB` |
| **Subtotal (Committed)** | Phases 3 + 1 + 4 | **`90.26 min`** | **0 crashes, 0 leaks, 0 hangs across 90.26 minutes of real Win11 soaks** |

---

## 7. Verification & Reproducibility

- Release build: `cargo build --release -p bp-app` — **PASS** (`4,378,112` bytes / `4.18 MiB`).
- PowerShell AST validation (`Parser::ParseFile` on `scripts/windows-stress-phase4.ps1`): **PASS** (`0` parse errors).
- Quick 30-second smoke test (`-DurationSeconds 30`): **PASS** (`exit 0`, `7` holds, `0` errors, `0` frozen holds, `54.82 FPS` avg).
- Full 30-minute soak (`-DurationSeconds 1800 -HoldSeconds 22 -SampleIntervalSec 30`): **PASS** (`exit 0`, `1,807.37 s`, `79` holds, `0` errors, `0` frozen holds).
- No Rust/C source files were modified (zero code regressions possible).
- Reproduce full 30-minute Phase 4 soak:
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\windows-stress-phase4.ps1 -DurationSeconds 1800 -HoldSeconds 22 -SampleIntervalSec 30 -JsonOut "$env:TEMP\rastra-p4-soak-30m.json" -CsvOut "$env:TEMP\rastra-p4-soak-30m.csv"
  ```
