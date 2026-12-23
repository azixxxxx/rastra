# Performance Budgets & QA Gates

## Verified Baseline (`v0.1.0`, macOS arm64, `Virtual 16:9` 2560x1440)

Measured via `du -sh` and `/usr/bin/time -l` on `./dist/bloodpaper`:

| Metric | `v0.1.0` Baseline | `v0.3` Target | `v1.0` Budget | Measurement Command |
|---|---:|---:|---:|---|
| Binary size (`./dist/bloodpaper`) | 3.3 MB | `<= 5 MB` | `<= 6 MB` | `ls -lh dist/bloodpaper` (CI +10%/PR alarm) |
| Dev store `.blood/` (not shipped) | 294 MB | - | - | `du -sh .blood` |
| CLI `--version` RSS / peak | 8.7 / 2.1 MiB | - | - | `/usr/bin/time -l ./dist/bloodpaper --version` |
| Offscreen Metal `aurora` (640x360) | 23.4 / 63.5 MiB | - | - | `/usr/bin/time -l ./dist/bloodpaper smoke-render ...` |
| Shader daemon RSS (1440p, 60 fps) | **43.6 MiB** | `<= 40 MiB` | **`<= 32-35 MiB`** | `footprint <pid>` / `ps -o rss` |
| Shader daemon peak footprint (phys+GPU) | **118.2 MiB** | `<= 80 MiB` | **`<= 64-68 MiB`** | `footprint <pid>` / `/usr/bin/time -l` |
| GUI peak footprint (`1080x700@2x`) | **140.0 MiB** (60.2 RSS) | `<= 120 MiB` | **`<= 100 MiB`** | `/usr/bin/time -l` (0 MB after close) |
| GUI first frame (500 items) | not measured | `<= 500 ms` | **`<= 120-300 ms`** | startup timer log (lazy cached thumbs) |
| GPU frame time (1440p) | not measured | `<= 4.0 ms` | **`<= 2.0 ms`** | `MTLCommandBuffer.gpuEndTime - gpuStartTime` |
| Daemon CPU active (60 fps) | not measured | `<= 3.0%` | **`<= 1.5-2.0%`** | `top -l` / `ps -o %cpu` |
| Daemon CPU paused | not measured | `<= 0.2%` | **`< 0.05%`** | `top`, Energy Impact |
| 4K HEVC video footprint | not measured | `<= 120 MiB` | **`<= 100 MiB`** | `footprint <pid>` / Win `WorkingSet` |
| Shader switch (warm PSO cache) | not measured | `<= 150 ms` | **`<= 100 ms`** | IPC metric |
| Disk LRU cache | none | 2 GiB default | 0.5-20 GiB cfg | `cache/index.json` |

### `v0.1.1` Live Measurement

`/usr/bin/time -l ./dist/bloodpaper play aurora --duration 3` on macOS arm64 reported 43.22 MiB maximum RSS, 110.97 MiB peak footprint, 0.10 s user CPU, and 0.09 s sys CPU. Against the documented `v0.1.0` baseline this is -0.87% RSS and -6.12% peak footprint. This is not a same-session A/B test; the delta also includes other `v0.1.1` changes.

### Key Optimization Levers
1. **Drawables & scale**: `maximumDrawableCount = 2` saves ~14 MiB at 1440p@1x (~56 MiB at 5K@2x); `render_scale = 0.5` drops one 1440p BGRA8 buffer from 14.1 MiB to 3.5 MiB with linear compositor upscale.
2. **PSO caching**: `MTLBinaryArchive` (macOS) + DXBC cache by `sh.key` (Windows) removes the ~45-75 MiB startup JIT compile spike.
3. **Zero-copy media & parsers**: `AVPlayerLayer` (`VT -> IOSurface -> CA`), `IMFMediaEngineEx -> D3D11`, zero-copy `.pkg` index, and 256 MiB `.tex` preflight budget are implemented; lazy primary-mip `.tex` decoding remains later work.
4. **GUI hygiene**: `v0.1.1` releases old `ui.ImageId`s on `Rescan`; disk-cached asynchronous thumbnails remain `v0.2`.

## Verification Gates (G0-G7)

| Gate | Exact Check | Required |
|---|---|---|
| **G0** | `blood check --all-errors` | All PRs |
| **G1** | `blood test --all-errors` | All PRs |
| **G2** | `blood lint` (0 `empty_catch_swallow`, 0 `silent_catch`, 0 warnings) | All PRs (from `v0.1.1`) |
| **G3** | `./scripts/build-macos.sh`, `smoke-render aurora` (GPU + `--cpu`), `--headless-render` PNG > 0 bytes | `host/`, `app/` PRs |
| **G4** | `windows-2025` native build + `blood test` + offscreen D3D11 WARP smoke | `host/native/windows/` (from v0.3) |
| **G5** | `scripts/soak-test.sh` `(planned)` verifying budgets above | `gate:perf` & releases |
| **G6** | Peer review: DeepSeek V4.1 1214 (all PRs) + Gemini Neon (all `.m`/`.c`, ABI, security, ADRs) | All PRs |
| **G7** | Visual inspection of PNG/video captures (no black screen, tearing, truncation, wrong aspect) | GUI & renderer PRs |

**Process hygiene**: every live daemon test passes `--duration N`; confirm `pgrep -fl bloodpaper` returns nothing after runs.

## Manual Hardware QA Checklists (cannot run in headless CI)

- **macOS**: behind Finder icons & desktop widgets; Space switching & Mission Control; fullscreen video/game pause on secondary display only; AC <-> Battery <-> Low Power Mode; display hotplug & resolution/Retina scale change; sleep/wake; `AVQueuePlayer` 4K loop gapless check.
- **Windows 11 (`22H2/23H2/24H2+`)**: behind desktop icons on `Progman` (24H2+) and `WorkerW` fallback; **10x `explorer.exe` restarts** without losing wallpaper or exiting daemon; desktop click does NOT pause wallpaper; `Fill`/`Fit`/`Stretch` accuracy; multi-monitor (`-1`) coverage; borderless fullscreen game pause; graceful IPC shutdown with zero orphan `HWND`.
- **72-hour soak (`v1.0`)**: RSS drift `<= 5%`, zero crashes, zero GPU device-lost leaks.
