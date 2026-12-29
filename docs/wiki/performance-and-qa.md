# Performance Budgets & QA Gates (`v2.4.2`)

## `v2.4.2` Measured G5 Results & Budgets (ADR-0006b, ADR-0012, ADR-0013)

Measured on **macOS 15+ Apple Silicon (`arm64`)** and **Predator Windows 11 `26H2` (`26300.10253`, `x86_64`)** (`2880×1800` Retina display, default `render_scale = 1.0`). Detailed reports live in [docs/qa/](../qa/).

| Metric | Budget | macOS 15+ (`arm64`) | Windows 11 (`x86_64`, Predator) |
|---|---:|---:|---:|
| Binary size (`rastra` / `rastra.exe`) | `<= 5.5 MiB` (ceiling `<= 10 MiB`) | **`3.62 MiB`** (`3,797,408 B`, `v2.4.2`) | **`4.19 MiB`** (`4,388,352 B`, `v2.4.0` MT #27) |
| GUI closed | `0.0 MiB` | **`0.0 MiB`** | **`0.0 MiB`** (`107/107` cold open/close cycles) |
| Headless GUI (`1280×760@2x`) | `<= 45 MiB`, Clay `< 384 KiB` | **`PASS`** (`36.52 MiB` GPU, Clay `245,824 / 393,216 B` = `62.5%`) | **`PASS`**, `33.8 MiB` GPU, Clay `254,016 / 393,216 B` (`64.6%`) |
| Win11 `BASELINE_IDLE` daemon | minimal | N/A | **`3.79 MiB` Commit** (`1.83 MiB` `WSPriv`, `38` DLLs, `0` GPU/Media/Net/DWrite) |
| Win11 active-shader RAM (`2880×1800` Intel Xe, `v2.4.2`) | `<= 28 MiB` | N/A | **`2.73–3.29 MB`** active / **`0.40–0.55 MB`** occlusion auto-paused (down from `152.7 MB`) |
| Win11 `STATIC_WARP_DCOMP` (`26H2` raised `Progman`, `2880×1800`) | 100% DWM visible / `< 2 MiB` `WSPriv` | N/A | **100% visible on `Progman`**, **`0.20 MiB`** initial / **`0.695–0.836 MiB`** post-30m settled `WSPriv`, **`igc64=False`** |
| Win11 `STATIC_DIB` (classic non-raised `WorkerW`) | `<= 32 MiB` Commit / `< 2 MiB` `WSPriv` | N/A | **`23.77 MiB` Commit**, **`0.176 MiB` `WSPriv`**, `39` DLLs |
| Win11 cold legacy FXC compile | `< 1 s` | N/A | **`~451–634 ms`** wall (`~30–213 ms` net FXC; down from `~10.6 s`) |
| Win11 warm `aurora` switch (`2s` grace) | `< 35 ms` | N/A | **`22.0 ms`** (`12.8×` faster than `281.2 ms` without grace) |
| Win11 `BP_GRAPHICS_MAX_REUSE=48u` (Phase 3 30.02m soak) | flat commit, `0` leaks | N/A | **`223.434 MiB`** steady `PrivateBytes` (vs `1,049.688 MiB` pre-fix), OLS **`+0.094 MiB/min`**, `0` GDI/USER/thread leaks |
| Win11 Phase 1 all-98-FX storm (`30.12 min`) | `98/98` FX, `0` leaks | N/A | **`6,575` switches**, `28,959` frames, OLS **`-0.4301 MiB/min`**, settled **`0.836 MiB` `WSPriv`** |
| Win11 Phase 2 live Win32 GUI soak (`30.17 min`) | `0` crashes, `0.0 MiB` closed | N/A | **`107/107` GUI cycles**, `14,009` inputs, daemon steady OLS **`+0.0345 MiB/min`**, settled **`0.465 MiB` `WSPriv`** |
| Win11 Phase 4 full-res `2880×1800` SOTA FX soak (`30.12 min`) | `~60 fps` / flat RAM | N/A | **`57.17 FPS`** mean (`54.38–58.30 FPS`, `79` holds, `100,580` frames), OLS **`-0.0671 MiB/min`**, settled **`0.695 MiB` `WSPriv`** |
| Static wallpaper (no active GPU FX) | `0.00%` CPU / `0.00%` GPU | **`0.00%` / `0.00%`** | **`0.00%` / `0.00%`** (single-present `WARP DComp` / `STATIC_DIB`) |
| All 98 active FX (`rastra fx-qa --all`) | `98/98 PASS`, `0` NaN, `0` warn | **`98/98 PASS`** (`max_msl` **`41,414 B`**, `0` `-Wall -Werror`) | **`98/98 PASS`** `D3DCompile /O1` (`max_hlsl` **`37,610 B`**, `0` FXC warnings) |
| Live Win32 UI click-through (`windows-ui-clickthrough.ps1`) | `59/59 PASS` | N/A | **`59/59 PASS`** (`blade` 11, `library` 10, `filters` 8, `studio-saved` 11, `studio-fx` 9, `displays` 10; `172.2 s`) |
| Local `array<` GPU spills (`shaders/fx/`, `transition.rs`) | `0` hits | **`0` hits** | **`0` hits** |
| Preview SSD writes | `0 B/s` (ABI v3 in-memory ring) | **`0 B/s`** | **`0 B/s`** |
| Test suite & compiler warnings | `0` warnings | **`778 passed`** (`v2.4.2`), `0` clippy | **`755 passed`** (`v2.4.0` MT #27), `0` clippy, **`0` MSVC `/W3`** |

### Key Optimization Levers (`ADR-0006b` + `ADR-0012` + `ADR-0013` + `v2.4.2`)

1. **Binary diet**: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` on Windows (`3.62 MiB` macOS `v2.4.2`, `4.19 MiB` Win11).
2. **Windows 11 Hybrid `STATIC_WARP_DCOMP` / `STATIC_DIB` + 10 `/DELAYLOAD` DLLs**: `bp_win_static_dcomp.c` (raised `Progman`) and `bp_win_static.c` (classic `WorkerW`) keep settled static `WorkingSetPrivate` at `0.18–0.84 MiB` with zero Intel GPU compiler DLLs (`igc64=False`); `crates/bp-app/build.rs` delay-loads 10 DLLs behind SEH-safe System32-pinned probes (`bp_win_delay.c`).
3. **2s `ID3D11Device` grace reuse, `BP_GRAPHICS_MAX_REUSE=48u` rotation, active-shader RAM trim & occlusion auto-pause (`v2.4.2`)**: `bp_win_graphics.c` (`RASTRA_GRAPHICS_GRACE_MS=2000`, `BP_GRAPHICS_MAX_REUSE=48u`) preserves `22.0 ms` warm switches while permanently eliminating Intel Arc UMD commit growth (`1,049.7 -> 223.4 MiB`); `bp_win_loop.c` (`BP_WIN_ACTIVE_TRIM_SETTLE_US=5s`) + `bp_win_device_trim()` / `bp_win_device_trim_dxgi()` + `bp_win_trim_working_set()` cut Predator Win11 `2880×1800` Intel Xe active-shader RAM from `152.7 MB` to `2.73–3.29 MB` active (`0.40–0.55 MB` paused); `bp_win_occlusion.c` auto-pauses on maximized/fullscreen coverage (`mi.rcWork`, `IsZoomed`, `DWMWA_EXTENDED_FRAME_BOUNDS`, multi-window Z-order scan, 5 `SetWinEventHook` ranges + `1s` active fallback); `bp_win_image_cache.c` trims decoded RGBA buffers after `2s` idle.
4. **98-FX single-mode codegen, transitive WGSL pruning & SOTA anti-blur**: single-mode legacy FX emission + `fx_pack::prune_wgsl_helpers` cut cold Win11 FXC compile from `~10.6 s` to `~451–634 ms` with `D3DCompile /O1`, `0` local `array<` spills, `max_msl = 41,414 B`, `max_hlsl = 37,610 B`, 5-tap Catmull-Rom bicubic sampling, analytical AA, and `0` CRUSHED/CLIPPED/NEAR_NOOP.
5. **`clay.h` UI (`384 KiB` static arena)**: zero `malloc` layout engine (`62.5%` macOS / `64.6%` Win11 peak usage under headless churn).
6. **Zero bloat dependencies**: inbox OS APIs (`NSURLSession`/`WinHTTP`, `ImageIO`/`WIC`, `CommonCrypto`/`BCrypt`) over heavy Rust crates (`reqwest`/`tokio`/`wgpu`/`egui`/`iced` remain banned).

## Verification Gates (G0–G7)

| Gate | Exact Check | Required |
|---|---|---|
| **G0** | `cargo check --workspace --all-targets` | All PRs |
| **G1** | `cargo test --workspace` (`778 passed` macOS `v2.4.2`, `755+` Win11; `bp-importers`: `116` tests, `community_shaders.rs`: `16`) | All PRs |
| **G2** | `cargo clippy --workspace --all-targets -- -D warnings` (`0` warnings) + `0` MSVC `/W3` C warnings | All PRs |
| **G3** | macOS arm64 release build + Metal/CPU `smoke-render` + `fx-qa --all` (`98/98`) + headless GUI PNG > 0 bytes + live IPC | All PRs |
| **G4** | Predator Windows 11 x64 native build + `cargo test` + `windows-smoke.ps1` + `fx-qa --all` (`98/98`) + D3D11/DComp/HLSL/GUI headless PNG + CI | All PRs |
| **G5** | Extreme perf budgets (`windows-memory.ps1 -Strict`, `windows-fx-perf.ps1`, `windows-ui-clickthrough.ps1`, `windows-stress-phase1..4.ps1`, macOS RSS/binary checks) | `gate:perf` & releases |
| **G6** | Independent review (author != reviewer) covering core/parsers, native `.m`/`.c`, ABI, security, and ADRs | All PRs |
| **G7** | Visual QA of macOS + Win11 headless PNGs against `docs/DESIGN.md` + `59/59` Win32 UI click-through | GUI & renderer PRs |

**Process hygiene**: every live daemon test passes `--duration N`; confirm `pgrep -fl rastra` (macOS) and `Get-Process rastra` (Windows) return nothing afterwards.

## Repeatable Windows 11 Benchmark, UI Click-Through & Stress Harnesses

All scripts run strictly isolated from user config/cache/production daemons (unique `--socket`, `--duration`, `RASTRA_TEST_OFFSCREEN_HOST=1` for daemon soaks, and isolated temp `APPDATA`/`LOCALAPPDATA`, cleaned up in `finally` with `HKCU\...\Run` preservation):

```powershell
# Static WARP/DIB & /DELAYLOAD memory + warm switch + optional 120-switch (10x12) soak
.\scripts\windows-memory.ps1 -Binary target\release\rastra.exe -SoakCycles 10 -Strict -JsonOut mem.json

# All-98-FX fx-qa --all + smoke-render FX timings + headless D3D11 GUI check
.\scripts\windows-fx-perf.ps1 -Binary target\release\rastra.exe -Frames 5 -JsonOut fx.json

# 294-render (98 FX x 3 sources) anti-blur & quality benchmark rig
.\scripts\windows-fx-quality.ps1

# Live Win32 UI click-through automation (59/59 checks across 6 suites via RASTRA_UI_TEST_INSPECT_FILE)
.\scripts\windows-ui-clickthrough.ps1 -Suite blade         # blade|library|filters|studio-saved|studio-fx|displays

# 4-phase 120.43-min aggressive Win11 stress soaks (30 min each)
.\scripts\windows-stress-phase1.ps1 -DurationMinutes 30    # All-98-FX sweep + WARP/HW ping-pong
.\scripts\windows-stress-phase2.ps1 -DurationSeconds 1800  # Live Win32 GUI torture (107 cold open/close cycles)
.\scripts\windows-stress-phase3.ps1 -DurationMinutes 30    # IPC flood, pipe fuzz, rollback, file-lock, mutex, DPI
.\scripts\windows-stress-phase4.ps1 -DurationSeconds 1800  # Full-res 2880x1800 heavy SOTA FX production soak
```

## Historical Baselines (`v0.1.0`–`v1.0.0-rc1`, Blood architecture)

These baselines are retained for reference. The Blood `v0.0.19` architecture is permanently archived on tag `v1.0.0-blood-rc1`.

### `v1.0.0-rc1` Measured Highlights (Blood, superseded by ADR-0006b)

| Metric | macOS 15+ (`arm64`) | Windows 11 (`x86_64`) |
|---|---:|---:|
| Binary size | `4.13 MiB` | `4.11 MiB` |
| Shader daemon RSS (`aurora`, `render_scale=0.75`) | `42.84 MiB` warm | `55.56 MiB` WS |
| GPU frame time (`aurora`) | `2.87 ms` | `0.218 ms` submit |
| GUI peak footprint | `137-157 MB` (`pkg/ui` floor) | N/A (headless) |

### Why ADR-0006b Was Necessary

1. **`pkg/ui` runtime memory floor (`137-157 MB` on macOS `@2x`)**: `~101 MB` of unmapped Metal regions could not be reduced from application code.
2. **Experimental Windows toolchain**: Blood `0.0.19` lacked `--emit staticlib` on Windows and required a 45-minute 2-stage seed-IR Windows CI workflow.
3. **Hybrid `Blood + Rust/Zig staticlib` rejected**: dual-compiler CI, MSVC CRT friction, and double-FFI marshaling for zero gain.

## Manual Hardware QA Checklists (cannot run in headless CI)

- **macOS**: behind Finder icons & desktop widgets; Space switching & Mission Control; fullscreen video/game pause on secondary display only; AC <-> Battery <-> Low Power Mode; display hotplug & Retina scale change; sleep/wake; `AVQueuePlayer` 4K loop gapless check; `LaunchAgent` autostart cycle (`LAUNCH AT LOGIN`).
- **Windows 11 (`22H2/24H2+`)**: behind desktop icons on `Progman` (`24H2+`) and `WorkerW` fallback; **10× `explorer.exe` restarts** without losing wallpaper or exiting daemon; desktop click does NOT pause wallpaper; `Fill`/`Fit`/`Stretch` accuracy; multi-monitor (`-1`) coverage; borderless fullscreen game pause; `HKCU Run` autostart cycle (`LAUNCH AT LOGIN`); graceful IPC shutdown with zero orphan `HWND`.
- **Extended soak**: 4-phase **`120.43 min`** aggressive Windows 11 stress soak ([Phase 1](../qa/v240-stress-phase1.md), [Phase 2](../qa/v240-stress-phase2.md), [Phase 3](../qa/v240-stress-phase3.md), [Phase 4](../qa/v240-stress-phase4.md): `0` crashes, `0` hangs, `0` errors, flat OLS across all 4 phases, `107/107` cold GUI open/close cycles, `57.17 FPS` sustained `@ 2880×1800`, settled `WSPriv <= 0.836 MiB`).
