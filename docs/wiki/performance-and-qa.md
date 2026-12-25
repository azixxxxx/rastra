# Performance Budgets & QA Gates

## `v1.0.0-rc1` Measured G5 Benchmark Table

Measured on **macOS 15+ Apple Silicon (`arm64`, `Virtual 16:9` `2560x1440 @ 1.0x`)** and **Windows 11 `26H2` (`x86_64`, Predator, Intel Arc 140V `2880x1800 @ 60Hz` scale `2.0x` + RTX 5070 Laptop GPU)**.

| Metric | Budget | macOS 15+ (`arm64`) | Windows 11 (`x86_64`) | Measurement Method |
|---|---:|---:|---:|---|
| Binary size (`bloodpaper` / `bloodpaper.exe`) | `<= 6 MB` | `3.90 MiB` (`4,091,863` B) | `4.01 MiB` (`4,199,936` B) | `ls -l dist/bloodpaper` / `Get-Item dist\bloodpaper.exe` |
| CLI `--version` RSS / peak | `<= 16 MiB` | `2.09 MiB` peak | `< 10 MiB` | `/usr/bin/time -l ./dist/bloodpaper --version` |
| Shader daemon RSS (`aurora`, `render_scale=0.75`) | `<= 35-45 MiB` (Mac) / `<= 65 MiB` (Win) | `42.84 MiB` warm (`43.05 MiB` cold) | `55.56 MiB` WS (`56.57 MiB` IPC RSS, `102.23 MiB` Private) | `/usr/bin/time -l` / Win `WorkingSet` |
| Shader daemon peak footprint (`render_scale=0.75`) | `<= 100 MiB` | `98.45 MiB` warm (`79.56 MiB` at `0.50`) | `67.03 MiB` PeakWS warm (`69.71 MiB` cold; `61.33 MiB` at `0.50`) | `/usr/bin/time -l` / Win `PeakWorkingSet` |
| GPU frame time (`aurora`, `render_scale=0.75`) | `<= 4.0 ms` | `2.87 ms` (`2,868 us` warm; `1,677 us` at `0.50`) | `0.218 ms` submit (`218 us`, `--fps 60`) / `6.44 ms` incl. 60 Hz VSync `Present(1,0)` wait (`--fps 120`, `60.94 fps`) | `MTLCommandBuffer` / `bp_win_daemon.c` `render_us` |
| Daemon CPU active (`60 fps`, `render_scale=0.75`) | `<= 5.5%` 1-core / `<= 1.0%` sys | `4.95–5.44%` (1-core) | `0.520%` (1-core, `0.065%` 8-core sys at VSync `60.94 fps`); `3.63–4.67%` 1-core at default `--fps 60` | `ps cputime` / Win `TotalProcessorTime` |
| Daemon CPU paused | `<= 0.5%` | `0.00–0.50%` (1 Hz fallback tick) | `0.000%` (`0.0000s` CPU / `3.01s`, `0` frames) | `pause on` over `2–3s` |
| Shader switch latency (`warm` / `cold`) | `<= 100 ms` warm | `40 ms` warm / `61 ms` cold PSO | `1 ms` warm / `58 ms` cold DXBC (`aurora -> voronoi`) | IPC `apply` timing |
| GUI headless submit p50 (`1280x760@2x`) | `<= 2.0 ms` | `56 us` (Metal) | `52–73 us` (D3D12) | `bloodpaper gui --headless-render ... --frames 15` |
| Live GUI peak footprint (`Displays` / `Studio+ASCII`) | `pkg/ui` floor `~137 MB` | `137 MB` / `157 MB` (`-9 MB` / `-8 MB` vs pre-opt) | N/A (headless D3D12 verified) | macOS `footprint` (see breakdown below) |
| 2D Scene plain RSS / frame time | `<= 80 MiB` | `67.7 MiB` | `59.00 MiB` WS (`215 us`/f, `114 ms` cold) | live daemon scene `apply` |
| 2D Scene + ASCII FX RSS / frame time | `<= 100 MiB` | `67.7 MiB` (`5 ms` switch) | `71.45 MiB` WS (`234 us`/f, `4 ms` switch) | live daemon scene `--fx ascii` |
| Live WebView2 (`BP_CAP_WEBVIEW=1`, `--duration 6`) | `<= 120 MiB` | Hardened `WKWebView` verified | `52.80 MiB` WS (`53.81 MiB` PeakWS, `292 ms` switch) | live daemon web `apply` |
| Windows `TaskbarCreated` re-attach | 0 crashes, Z-order intact | N/A | Non-destructive `SendMessageTimeoutW("TaskbarCreated")`: `GA_PARENT=Progman`, frames `43 -> 94 (+51)` | supervisor HWND message test |

### Platform Profiling Notes (`v1.0.0-rc1`)

1. **macOS GUI Peak Footprint (`pkg/ui` runtime floor vs Bloodpaper allocations)**:
   - On macOS Apple Silicon at `1280x760@2x`, an empty `pkg/ui` + Metal frame (`Displays`, 1 frame, 0 thumbnails, 0 shader previews) establishes an unavoidable **`137 MB` live (`151.6 MiB` headless readback)** runtime floor (`~101 MB` unmapped Metal graphics regions for Retina drawables, `Glass.Surface` backdrop blur pyramids, and glyph atlases).
   - Bloodpaper-side optimizations in `v1.0.0-rc1` (lazy thumbnail loading only in `LIBRARY`, releasing `StudioPreview` GPU textures outside `STUDIO`, shared `bp_mac_offscreen_queue` + cached FX PSOs, removing duplicate `BGRA8` FX shader compilation, and tighter `@autoreleasepool` scopes) reduced live GUI footprint by **`-9 MB` on `Displays` (`146 -> 137 MB`)** and **`-8 MB` on `Studio + ASCII FX` (`165 -> 157 MB`)**.
2. **Windows `render_us` (VSync Wait vs Actual GPU/CPU Work)**:
   - `bp_win_daemon.c` times `bp_win_*_draw` together with `IDXGISwapChain_Present(1, 0)`. At default `--fps 60`, Windows' `15.625 ms` timer quantum quantizes the sleep interval so `Present(1, 0)` does not block on VSync, revealing pure CPU+D3D11 frame submission (`~218 us/frame`). At `--fps 120`, frames lock cleanly to the 60 Hz display (`60.94 fps`) and `render_us` includes VSync wait (`6.44 ms/frame`) while CPU drops to `0.520%` of 1 core (`0.065%` system).

## Historical Baselines (`v0.1.0`–`v0.2.0`)

### `v0.1.0` Baseline (macOS arm64, `Virtual 16:9` `2560x1440`)

| Metric | `v0.1.0` Baseline |
|---|---:|
| Binary size (`./dist/bloodpaper`) | 3.3 MB |
| Dev store `.blood/` (not shipped) | 294 MB |
| CLI `--version` RSS / peak | 8.7 / 2.1 MiB |
| Offscreen Metal `aurora` (`640x360`) | 23.4 / 63.5 MiB |
| Shader daemon RSS (`1440p`, `60 fps`, `render_scale=1.0`) | 43.6 MiB |
| Shader daemon peak footprint (`render_scale=1.0`) | 118.2 MiB |
| GUI peak footprint (`1080x700@2x`) | 140.0 MiB (60.2 RSS) |

### `v0.1.2` Render-Scale Calibration (macOS arm64, warm PSO, `2560x1440`, `60 fps`)

| Render scale | RSS | Peak footprint | Observed GPU frame |
|---|---:|---:|---:|
| `0.75` default | 42.54 MiB | 98.31 MiB | 2753 us |
| `1.0` | 42.48 MiB | 125.19 MiB | 5362 us |
| `0.5` | 42.54 MiB | 79.39 MiB | 1720 us |

Measured peak follows `Peak ~= 64 MiB + 4.36 * S`, where `S` is the drawable buffer size in MiB. Default `render_scale = 0.75` stays below the 100 MiB reference budget. Warm PSO cache halved apply switch time (`54 -> 27 ms`).

### `v0.2.0` Measured Highlights (Phase 4)

| Platform | Highlights |
|---|---|
| **macOS 15+ (`arm64`)** | Web/Scene live daemon RSS `67.7 MiB`, scene+FX switch `5 ms`, GUI Metal submit p50 `56 us`, Metal vs CPU `320x180`: `mean_abs_diff = 0.244`, `p95 = 1` |
| **Windows 11 `26H2` (`x86_64`, Predator)** | `bloodpaper.exe` `4.00 MiB` (`4,199,424` B), Scene plain `58.5 MiB` RSS (`render_us = 76`), Scene+ASCII FX `73.6 MiB` RSS (`~440 us`/frame), D3D11 vs CPU `320x180`: `mean_abs_diff = 0.01273`, `max = 1`, `0` px > 1 LSB |

### Key Optimization Levers
1. **Drawables & scale**: `maximumDrawableCount = 2` saves ~14 MiB at 1440p@1x; `render_scale = 0.75` (default) / `0.5` shrinks drawable buffers with linear compositor upscale.
2. **PSO caching**: `MTLBinaryArchive` (macOS) + DXBC cache by `sh.key` (Windows) removes startup JIT compile spikes.
3. **Zero-copy media & parsers**: `AVPlayerLayer` (`VT -> IOSurface -> CA`), `IMFMediaEngineEx -> D3D11`, zero-copy `.pkg` index, and `256 MiB` `.tex`/scene preflight budgets.
4. **GUI hygiene**: old `ui.ImageId`s released on `Rescan`; bounded asynchronous disk-cached thumbnails under `~/Library/Caches/Bloodpaper/thumbs/` (macOS) / `%LOCALAPPDATA%\Bloodpaper\thumbs\` (Windows).

## Verification Gates (G0-G7)

| Gate | Exact Check | Required |
|---|---|---|
| **G0** | `./scripts/blood check --all-errors` | All PRs |
| **G1** | `./scripts/blood test --all-errors` | All PRs |
| **G2** | `./scripts/blood lint --json` (`warnings == 0`, `0` empty catch) | All PRs |
| **G3** | `./scripts/build-macos.sh`, `smoke-render aurora` (GPU + `--cpu`), `--headless-render` PNG > 0 bytes | `host/`, `app/` PRs |
| **G4** | `windows-2025` native build + `blood test` + offscreen D3D11 WARP smoke (`scripts/windows-smoke.ps1`) | `host/native/windows/` & releases |
| **G5** | Live daemon cold/warm measurements against budgets above | `gate:perf` & releases |
| **G6** | Peer review: DeepSeek V4.1 1214 (all PRs) + Gemini Neon (all `.m`/`.c`, ABI, security, ADRs) | All PRs |
| **G7** | Visual inspection of PNG/video captures across dark/light themes & all 3 views (`docs/DESIGN.md`) | GUI & renderer PRs |

**Process hygiene**: every live daemon test passes `--duration N`; confirm `pgrep -fl bloodpaper` (macOS) and `Get-Process bloodpaper,blood` (Windows) return nothing afterwards.

## Manual Hardware QA Checklists (cannot run in headless CI)

- **macOS**: behind Finder icons & desktop widgets; Space switching & Mission Control; fullscreen video/game pause on secondary display only; AC <-> Battery <-> Low Power Mode; display hotplug & resolution/Retina scale change; sleep/wake; `AVQueuePlayer` 4K loop gapless check; `LaunchAgent` autostart cycle.
- **Windows 11 (`22H2/23H2/24H2+`)**: behind desktop icons on `Progman` (`24H2+`) and `WorkerW` fallback; **10x `explorer.exe` restarts** without losing wallpaper or exiting daemon; desktop click does NOT pause wallpaper; `Fill`/`Fit`/`Stretch` accuracy; multi-monitor (`-1`) coverage; borderless fullscreen game pause; `HKCU Run` autostart cycle; graceful IPC shutdown with zero orphan `HWND`.
- **72-hour soak (`post-RC1` / `v1.0.0` GA)**: RSS drift `<= 5%`, zero crashes, zero GPU device-lost leaks.
