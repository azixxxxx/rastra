# Rastra v2.4.0 — Windows 11 Aggressive Stress Test Phase 2 (30-Minute Live Win32 GUI Soak Report)

- **Date (UTC):** 2026-12-28 (completed `2026-12-28T17:27:13Z`)
- **Target Host:** Predator Windows 11 x64 (`2880x1800 @ 200% DPI`, `\\.\DISPLAY1`), Intel(R) Arc(TM) 140V GPU + NVIDIA GeForce RTX 5070 Laptop GPU
- **Binary:** `target\release\rastra.exe` (`4,380,160` bytes / `4.177 MiB`, `<= 5.5 MiB` budget)
- **Harness:** `scripts/windows-stress-phase2.ps1` (`-DurationSeconds 1800 -SampleIntervalSec 30`)
- **Cumulative Win11 Stress Coverage:** **90 / 120 minutes** (Phase 3 `30.02 min` + Phase 1 `30.12 min` + Phase 2 `30.17 min`)
- **Verdict:** **PASS (`0` crashes, `0` hung windows, `0` errors, `0` IPC timeouts, `107/107` clean cold GUI open/close cycles with `0.0 MiB` GUI RAM when closed, flat zero-leak daemon & GUI telemetry across `30.17 min`)**

---

## 1. Safety, Isolation & Concurrency Proof

- **Production Daemon Preservation:** Pre-existing production daemon **`PID 68808`** (`C:\Users\Азим\AppData\Local\Rastra\rastra.exe`, `StartTime.Ticks = 639340523295920156`) and concurrent offscreen MT #26 daemon **`PID 73672`** (`StartTime.Ticks = 639340836178047532`) were recorded in `$script:ForbiddenPids` before launch and never touched. Post-run verification confirmed `PID 68808` running continuously with identical `StartTime.Ticks = 639340523295920156` (`ProductionDaemonsUntouched = True`).
- **Autostart Registry Preservation:** `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Rastra` was snapshotted before and after (`"C:\Users\Азим\AppData\Local\Rastra\rastra.exe" daemon`, `REG_SZ`). The harness explicitly hard-blocks `SetRenderScale:254` and `SetRenderScale:255` (`LAUNCH AT LOGIN` ON/OFF) inside `Click-Action` / `Click-Rect` / `FastClick-Rect` and verified byte-for-byte identity after teardown (`HkcuRunUntouched = True`).
- **Strict Process & Filesystem Isolation:**
  - Unique temp root `%TEMP%\rastra-stress-p2-75284-2ed02de3` with isolated `APPDATA`, `LOCALAPPDATA`, `USERPROFILE`, `HOME`, `TEMP`, `TMP`, `RASTRA_UI_TEST_INSPECT_FILE`, stripped inherited `RASTRA_*` variables, and unique named pipe `\\.\pipe\rastra-stress-p2-75284-2ed02de3`.
  - Isolated offscreen test daemon **`PID 73008`** launched with `RASTRA_TEST_OFFSCREEN_HOST=1 --foreground --no-restore --duration 2300`, tray disabled (`{"v":1,"id":1,"cmd":"tray","tray":false}`), stopped cleanly via `rastra.exe stop --socket ...` in `finally`.
  - Every spawned PID (daemon, all `107` GUI launches, and all CLI helpers) was tracked by BOTH `ProcessName == "rastra"` AND exact `StartTime.Ticks`. Post-teardown checks confirmed `LingeringTestPids = 0`, `OrphanConfigTmpCount = 0`, and `TempRootRemoved = True`.

---

## 2. Executive Summary

| Gate / Criterion | Required | Measured (Phase 2 — 30.17 min) | Verdict |
|---|---|---|---|
| **Wall Duration** | `>= 1800 s` (`>= 30.0 min`) | **`1,810.3 s` (`30.17 min`)** | **PASS** |
| **Telemetry Samples** | `>= 60` (`~30s` target cadence) | **`62`** (`t = 0.0s` baseline + `60` periodic samples at `25.89–34.31 s` cooperative intervals, mean `30.05 s` + `t = 1809.8s` final) | **PASS** |
| **Cold GUI Open / Clean Close Cycles** | `>= 24` (`0` crashes / hangs / leaks) | **`107` opens / `107` clean `WM_CLOSE` (`exit 0`) / `0` crashes / `0` leaks** | **PASS** |
| **GUI RAM When Closed** | `0.0 MiB` | **`0.0 MiB`** verified after all `107 / 107` closes (`NonZeroClosedRam = 0`) | **PASS** |
| **Unhandled Errors / IPC Timeouts / Uptime Violations** | `0` / `0` / `0` | **`0` / `0` / `0`** (daemon `uptime_ms` monotonic `930 -> 1,810,739`, `frames` `1 -> 851`) | **PASS** |
| **Daemon `PrivateBytes` OLS Slope** | `<= +0.50 MiB/min` | **`+0.0261 MiB/min`** (all `n = 62`, `R² = 0.0166`) / **`+0.0345 MiB/min`** (steady `t >= 30s`, `n = 61`, `R² = 0.0282`) | **PASS** |
| **Daemon Resource Deltas (`End - Start`)** | Bounded `Hnd`, `ΔGDI <= 4`, `ΔUSR <= 4`, `ΔThr <= 4` | **`ΔHnd = -3`** (`272 -> 269`), **`ΔGDI = 0`** (`7 -> 7`), **`ΔUSR = 0`** (`7 -> 7`), **`ΔThr = -3`** (`7 -> 4`) | **PASS** |
| **GUI Process Resource Bounds (`107` Cycles)** | Bounded `WSPriv`, `GDI`, `USR` | `WSPriv` med **`221.832 MiB`** / max **`273.906 MiB`** (flat C1 `228.055` vs C107 `228.070`), `GDI` constant **`15`**, `USR` **`[24, 27]`**, `Hnd` **`[522, 562]`** | **PASS** |
| **Total Real Win32 Interactions** | High-intensity live input | **`10,123` clicks + `1,760` keys + `1,272` wheel + `430` drags + `424` `MoveWindow` resizes = `14,009` inputs** | **PASS** |
| **Daemon Stderr** | Clean | **Empty (`0` bytes)** | **PASS** |

*Architecture / Memory Note:* Active open Studio GUI `WorkingSetPrivate` sits around **`221.8 MiB` median** (range `[209.645, 273.906] MiB`) while live D3D11 swapchain, Direct2D/DirectWrite text/icon caches, and decoded wallpaper preview textures are resident; across all `107` cold GUI open/close cycles it showed zero upward drift (`C1 = 228.055 MiB`, `C50 = 216.406 MiB`, `C107 = 228.070 MiB`) and dropped strictly to **`0.0 MiB`** on every `WM_CLOSE`, while the background daemon stayed at **`0.465 MiB` `WorkingSetPrivate`** (`61.301 MiB` `PrivateBytes`). No Rust or C source modifications were required (`host/native/windows/*` and `crates/*` untouched).

---

## 3. Measured 30-Minute Time-Series (`0m` – `30m`, Daemon + Active GUI)

Selected checkpoints from the 62-sample soak (`Daemon PID 73008`, `1,810.3 s` total):

| Checkpoint | Elapsed (s) | Cycle | Daemon `Priv` (MiB) | Daemon `WSPriv` (MiB) | Daemon `Hnd` | Daemon `GDI` | Daemon `USR` | Daemon `Thr` | Daemon `Frames` | GUI Active | GUI `WSPriv` (MiB) | GUI `GDI` | GUI `USR` | Open / Close | Cumul. Clicks | Phase |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---|---:|---|
| **0m (baseline)** | 0.0 | 0 | **64.512** | 8.305 | 272 | 7 | 7 | 7 | 1 | No | 0.000 | 0 | 0 | `0 / 0` | 0 | `start_baseline` |
| **0.5m** | 30.9 | 2 | **63.125** | 3.926 | 273 | 7 | 7 | 8 | 17 | Yes | 210.953 | 15 | 25 | `2 / 1` | 181 | `axisC-displays` |
| **5m** | 301.1 | 18 | **63.000** | 4.113 | 269 | 7 | 7 | 5 | 145 | Yes | 213.250 | 15 | 25 | `18 / 17` | 1,701 | `axisC-displays` |
| **10m** | 602.6 | 36 | **61.266** | 0.781 | 269 | 7 | 7 | 4 | 283 | Yes | 223.164 | 15 | 25 | `36 / 35` | 3,395 | `axisC-library-purity` |
| **15m** | 900.1 | 54 | **67.473** | 7.348 | 269 | 7 | 7 | 4 | 427 | Yes | 211.309 | 15 | 23 | `54 / 53` | 5,044 | `axisB-saved` |
| **20m** | 1201.2 | 71 | **61.270** | 0.504 | 269 | 7 | 7 | 4 | 569 | Yes | 216.855 | 15 | 25 | `71 / 70` | 6,745 | `axisD-resize-blade` |
| **25m** | 1504.1 | 89 | **61.352** | 0.492 | 269 | 7 | 7 | 4 | 707 | Yes | 223.773 | 15 | 24 | `89 / 88` | 8,430 | `axisC-library-purity` |
| **30m (active)** | 1803.1 | 107 | **61.301** | 0.461 | 269 | 7 | 7 | 4 | 851 | Yes | 221.582 | 15 | 24 | `107 / 106` | 10,115 | `axisB-fx-storm` |
| **End (closed)** | 1809.8 | 107 | **61.301** | **0.465** | **269** | **7** | **7** | **4** | **851** | **No** | **0.000** | **0** | **0** | **`107 / 107`** | **10,123** | `end_final` |

### Daemon Leak & OLS Summary (`n = 62` Total, `n = 61` Steady-State `t >= 30s`)

- **`DaemonPrivateBytesMiB`:** min **`60.906 MiB`**, avg **`62.352 MiB`**, max **`67.477 MiB`** (brief transient peaks occur during active `axisB-saved` PNG reloads up to `67.477 MiB` and `axisC-displays` `SetFit`/`SetRenderScale` redraws at `64.238–65.164 MiB` / `WSPriv 4.70–5.58 MiB`, immediately returning to `~61.3 MiB`).
- **H1 vs H2 Comparison:** First half (`t = 30..915s`, `n = 30`) avg **`62.106 MiB`** vs second half (`t > 915s`, `n = 31`) avg **`62.520 MiB`** (`+0.414 MiB` total over 15 minutes).
- **OLS Linear Regression (`PrivateBytesMiB` vs `ElapsedMin`):**
  - All samples (`n = 62`): slope = **`+0.0261 MiB/min`**, intercept = `61.9534 MiB`, `R² = 0.0166`.
  - Steady-state (`t >= 30s`, `n = 61`): slope = **`+0.0345 MiB/min`**, intercept = `61.7809 MiB`, `R² = 0.0282` (**14.5× below** the `+0.50 MiB/min` limit).
- **`DaemonWorkingSetPrivateMiB`:** min **`0.172 MiB`**, avg **`1.702 MiB`**, max **`8.305 MiB`**, end **`0.465 MiB`**.
- **Kernel & GUI Handles:** `HandleCount` strictly bounded in **`[269, 273]`** (avg `269.31`, `Δ = -3`), `GdiObjects` constant **`7`** across all 62 samples (`Δ = 0`), `UserObjects` constant **`7`** across all 62 samples (`Δ = 0`), `ThreadCount` bounded in **`[4, 8]`** (avg `4.27`, `Δ = -3`).

---

## 4. Cold GUI Open/Close Churn Table (Axis A — `107 / 107` Clean Cycles)

Aggregate metrics across all **107** cold GUI lifecycle cycles (`NonZeroExit = 0`, `NonZeroClosedRam = 0`):
- **Launch latency (`CreateProcess` -> visible HWND + ready inspect):** min `548.6 ms` / median **`674.3 ms`** / avg `745.444 ms` / max `1,418.8 ms`
- **Clean `WM_CLOSE` latency (`PostMessage(WM_CLOSE)` -> exit 0):** min `105.5 ms` / median **`124.8 ms`** / avg `130.019 ms` / max `635.7 ms`
- **GUI `WorkingSetPrivate`:** min `209.645 MiB` / median **`221.832 MiB`** / avg `226.615 MiB` / max **`273.906 MiB`** (and **`0.0 MiB`** after close)
- **GUI `PrivateBytes`:** min `280.254 MiB` / median **`291.875 MiB`** / avg `295.261 MiB` / max **`344.746 MiB`**
- **GUI Handles / GDI / USER / Threads:** `HandleCount` `[522, 562]` (avg `553.075`), `GdiObjects` constant **`15`** (`[15, 15]`), `UserObjects` `[24, 27]` (avg `25.402`), `ThreadCount` `[33, 36]` (avg `34.121`).

Representative cycles across the full 30.17-minute span (Cycle #107 reached `t = 1800s` during Axis B and closed cleanly after `53` clicks):

| Cycle | Window (`s`) | GUI PID | Launch (ms) | Close (ms) | Exit | Closed GUI RAM | GUI `WSPriv` (MiB) | GUI `Priv` (MiB) | GUI `Hnd` / `GDI` / `USR` / `Thr` | Final `present_id` | Clicks | Daemon `Priv` / `Hnd` After Close |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---|
| **#1** | `0.6 -> 17.8` | 74816 | 653.1 | 140.9 | 0 | **0.0 MiB** | 228.055 | 298.832 | `560 / 15 / 26 / 34` | 81,587 | 95 | `60.906 MiB / 272` |
| **#10** | `153.1 -> 168.8` | 75784 | 617.4 | 113.6 | 0 | **0.0 MiB** | 218.355 | 289.152 | `558 / 15 / 25 / 34` | 67,655 | 95 | `60.855 MiB / 269` |
| **#25** | `404.7 -> 422.3` | 74696 | 594.3 | 119.2 | 0 | **0.0 MiB** | 213.266 | 283.820 | `549 / 15 / 26 / 33` | 88,909 | 95 | `60.961 MiB / 269` |
| **#50** | `830.7 -> 847.7` | 71660 | 576.5 | 127.1 | 0 | **0.0 MiB** | 216.406 | 286.961 | `558 / 15 / 26 / 34` | 67,413 | 95 | `61.277 MiB / 269` |
| **#75** | `1253.6 -> 1271.7` | 78108 | 678.3 | 135.6 | 0 | **0.0 MiB** | 222.121 | 292.773 | `552 / 15 / 25 / 33` | 90,628 | 95 | `61.277 MiB / 269` |
| **#100** | `1677.8 -> 1694.4` | 78424 | 764.1 | 112.3 | 0 | **0.0 MiB** | 235.977 | 306.820 | `556 / 15 / 25 / 34` | 58,829 | 95 | `61.301 MiB / 269` |
| **#107** | `1797.6 -> 1807.8` | 70224 | 674.3 | 113.8 | 0 | **0.0 MiB** | 228.070 | 285.707 | `522 / 15 / 24 / 34` | 59,600 | 53 | `61.301 MiB / 269` |

---

## 5. Stress Axes Executed (Phase 2 — 4 High-Intensity Live GUI Axes)

| Axis | Workload Exercised | Executed Volume | Errors | Outcome |
|---|---|---:|---:|---|
| **A. Cold GUI Open/Close Lifecycle Churn** | Full cold `rastra.exe gui` launch -> HWND + ready inspect hydration -> 4-axis interactive torture -> graceful `WM_CLOSE` (`exit 0`) -> verified `0.0 MiB` GUI RAM when closed & flat daemon handles/RAM across attach/detach | **`107` launches / `107` clean closes** (`0` crashes, `0` hangs, `0.0 MiB` closed RAM) | **0** | **PASS** |
| **B. Rapid Studio FX Storm + Sliders + Post-FX + SAVED Drawer Churn** | Rapid FX chip bursts across **all `9 / 9` categories** (`GRID`, `PRINT`, `GEO`, `GLASS`, `LIGHT`, `PAINT`, `GLITCH`, `WARP`, `LIVE`) verifying latest-wins & `preview_pending == false`; alternating modular (`LEGO`: `param_a/b/c`, `ToggleFxMotion`, `DragFxMotion`, `DragSpeed`, palette `GB`) and legacy (`BAYER DITHER`: `DragScale`, post-FX `DragGrain`, `SetFxBayer:8`, palette `CGA`) sliders; A/B Split toggle + left/right `DragSplitWipe` + `[ RESET ]` (`SetFxMode:255`); plus full SAVED drawer churn (`create dynamic PNG -> open -> select -> quick-apply [>] -> close -> delete PNG -> reopen & verify count drop -> apply retained PNG -> close`). *(Notes: (1) legacy `CRT`/`CHROMA` toggles were intentionally removed from the Studio slab in MT #11, so active UI post-FX controls `DragGrain`, `ToggleSplit`, and `DragSplitWipe` plus GLITCH/LIGHT FX modes are exercised; (2) during the recorded 30.17m run, the 8 seeded + 1 dynamic PNGs (`9 * 54 = 486 pt`) fit inside the `654 pt` drawer list viewport (`studio_drawer_max_scroll_y == 0.0`), so all `1,272` wheel events (`106 * 12`) went to Axis C Library (`0` to SAVED drawer); post-audit hardening increased the seed in `windows-stress-phase2.ps1` to `14` PNGs (`15 * 54 = 810 pt > 654 pt`) and verified SAVED drawer wheel scrolling in the post-fix 30s smoke check.)* | **`2,889` FX storm clicks (`7.89 clk/s` over `366.124 s`, `9/9` cats)**, **`107` SAVED drawer churn cycles**, **`430` slider/split drags**, **`107` `[ RESET ]` passes** | **0** | **PASS** |
| **C. Library, Search, Scroll, Filters, Global Purity Downgrade Purge, 5 Themes & Displays** | Cycled Library tabs (`curated`, `shaders`, `wallhaven`, `alphacoders`, `all`); `Ctrl+F` search typing (`aurora`, `nebula`, `cobalt`, `bauhaus`, `zzznomatch999`) + `[X]` clear + `Esc`; mouse-wheel grid scroll down & back to `0.0`; Filters popover (`RES 4K+`, `ASPECT 16:9`, `COLOR 0066cc`, `RESET`); fail-closed Global Purity downgrade purge (`SFW -> SKETCHY -> NSFW -> SFW`, asserting `purity == 'sfw'`, `non_sfw_items_count == 0`, zero `FocusWallhavenKey` hint); all **5 themes** (`morning_mist`, `limestone_braun`, `blueprint_fog`, `celadon_sage`, `twilight_slate`); Displays toggles (`FILL/FIT/STRETCH`, `0.50/0.75/1.00`, `30/60 FPS`, `AUTO ADAPT` — strictly excluding `LAUNCH AT LOGIN`) | **`106` Global Purity purges**, **`530` theme switches (`5/5`)**, **`1,060` Displays toggles**, **`1,272` wheel events**, **`1,760` key inputs** | **0** | **PASS** |
| **D. Live `MoveWindow` Resize & Command Blade Storm** | Live Win32 `MoveWindow` resize sequences (`1280x800 -> 1120x720 -> 1440x900 -> 1280x800`) asserting viewport convergence, advancing `present_id`, and valid Command Blade hits after every D3D11 swapchain resize; rapid Command Blade view navigation (`LIBRARY <-> STUDIO <-> DISPLAYS`) + live daemon `PAUSE/RESUME` toggles | **`424` live `MoveWindow` resizes (`3/3` target presets)**, **`742` Command Blade nav clicks**, **`212` Pause/Resume toggles** | **0** | **PASS** |
| **Total Soak** | Combined Phase 2 continuous run (`1,810.3 s` / `30.17 min`, `62` samples) | **`10,123` clicks (`14,009` total Win32 inputs), `107` GUI cycles** | **0** | **PASS** |

---

## 6. Verification & Reproducibility

- Release build: `cargo build --release -p bp-app` — **PASS** (`4,380,160` bytes / `4.177 MiB`).
- PowerShell AST validation on `scripts/windows-stress-phase2.ps1`: **0 syntax errors**.
- Smoke run (pre-soak, `-DurationSeconds 30 -SampleIntervalSec 10`): **PASS** (`36.97 s`, `2/2` GUI cycles, `181` clicks, `54` FX storm clicks at `7.53 clk/s`, `0` errors).
- Post-audit hardening smoke run (`-DurationSeconds 30 -SampleIntervalSec 10`, verifying Win32 Job Object `KILL_ON_JOB_CLOSE`, handle-based `$proc.Kill()`, fail-loud `Register-TrackedProcess`, 14-PNG SAVED drawer scroll seed, and full `finally` assertions): **PASS** (`34.74 s`, `2/2` GUI cycles, `148` clicks, `16` wheel events = `12` Library + `4` SAVED drawer wheel scrolls, `54` FX storm clicks at `7.30 clk/s`, `0` errors, `LingeringTestPids=0`, `ProdUntouched=True`, `HkcuRunUntouched=True`, `TempRemoved=True`).
- Full 30-minute soak command:
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\windows-stress-phase2.ps1 -DurationSeconds 1800 -SampleIntervalSec 30 -JsonOut "$env:TEMP\rastra-p2-soak-30m.json" -CsvOut "$env:TEMP\rastra-p2-soak-30m.csv"
  ```
- Raw telemetry JSON/CSV were preserved in temp during dual independent G6 audits (Gemini Neon `high` + Mistral 5 Flash `max`) and deleted prior to commit.
