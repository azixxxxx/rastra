# Performance Budgets & QA Gates

## `v1.0.0-rc1` G5 Benchmark Table

The Milestone Lead fills in `[PENDING_MAC_G5]` and `[PENDING_WIN_G5]` from the final L2-5A (macOS) and L2-5B (Windows) verification runs before tagging `v1.0.0-rc1`.

| Metric | Budget | macOS 15+ (`arm64`) | Windows 11 (`x86_64`) | Measurement Command |
|---|---:|---:|---:|---|
| Binary size (`bloodpaper` / `bloodpaper.exe`) | `<= 6 MB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `ls -lh dist/bloodpaper` / `Get-Item dist\bloodpaper.exe` |
| CLI `--version` RSS / peak | `<= 16 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `/usr/bin/time -l ./dist/bloodpaper --version` |
| Shader daemon RSS (`1440p`, `60 fps`, `render_scale=0.75`) | `<= 35-45 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `footprint <pid>` / `ps -o rss` / Win `WorkingSet` |
| Shader daemon peak footprint (`render_scale=0.75`) | `<= 100 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `/usr/bin/time -l` / `footprint <pid>` |
| GPU frame time (`1440p`, `render_scale=0.75`) | `<= 4.0 ms` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `MTLCommandBuffer` / D3D11 timestamp query |
| Daemon CPU active (`60 fps`) | `<= 3.0%` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `top -l` / `ps -o %cpu` |
| Daemon CPU paused | `<= 0.2%` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `top` / Energy Impact |
| Warm PSO switch latency | `<= 100 ms` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | IPC `apply` timing |
| GUI headless submit p50 | `<= 2.0 ms` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `bloodpaper gui --headless-render ... --frames 15` |
| Scene plain RSS / frame time | `<= 80 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | live daemon scene `apply` |
| Scene + ASCII FX RSS / frame time | `<= 100 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | live daemon scene `--fx ascii` |
| 4K HEVC video footprint | `<= 120 MiB` | `[PENDING_MAC_G5]` | `[PENDING_WIN_G5]` | `footprint <pid>` / Win `WorkingSet` |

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
