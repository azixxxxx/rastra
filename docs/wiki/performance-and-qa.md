# Performance Budgets & QA Gates (`v2.3.2`)

## `v2.3.2` Measured G5 Results & Budgets (ADR-0006b, ADR-0012)

Measured on **macOS 15+ Apple Silicon (`arm64`)** and **Predator Windows 11 `26H2` (`26300.10253`, `x86_64`)** (`2880×1800` Retina display, default `render_scale = 1.0`).

| Metric | Budget | macOS 15+ (`arm64`) | Windows 11 (`x86_64`, Predator) |
|---|---:|---:|---:|
| Binary size (`rastra` / `rastra.exe`) | `<= 5.5 MiB` (ceiling `<= 10 MiB`) | **`~3.4 MiB`** | **`~3.97 MiB`** |
| GUI closed | `0.0 MiB` | **`0.0 MiB`** | **`0.0 MiB`** |
| Headless D3D11 GUI (`1280×760@2x`) | `<= 45 MiB`, Clay `< 384 KiB` | headless PNG PASS | **`PASS`**, `33.8 MiB` GPU, Clay `254,016 / 393,216 B` (`64.6%`) |
| Win11 `BASELINE_IDLE` daemon | minimal | N/A | **`3.79 MiB` Commit** (`1.83 MiB` `WSPriv`, `38` DLLs, `0` GPU/Media/Net/DWrite) |
| Win11 `STATIC_WARP_DCOMP` (`26H2` raised `Progman`, `2880×1800`) | 100% DWM visible / `< 2 MiB` `WSPriv` | N/A | **100% visible on `Progman`** (`PrintWindow(Progman, 2)` pixel-exact), **`0.20 MiB` `WSPriv`**, `0.39 MiB` `WS64`, `61.12 MiB` Commit, **`igc64=False`, `igd10umt64xe=False`** |
| Win11 `STATIC_DIB` (classic non-raised `WorkerW`) | `<= 32 MiB` Commit / `< 2 MiB` `WSPriv` | N/A | **`23.77 MiB` Commit**, **`0.176 MiB` `WSPriv`**, `39` DLLs |
| Win11 `aurora -> image` transition + `bp_win_static_finish` | stays visible after handoff | N/A | **100% visible at `+1500ms`/`+4500ms`**, settled **`0.25 MiB` `WSPriv`** (`0.57 MiB` `WS64`) |
| Win11 warm `aurora` switch (`2s` grace) | `< 35 ms` | N/A | **`22.0 ms`** (`12.8×` faster than `281.2 ms` without grace) |
| Win11 120-switch soak (`10 × 12` modes) | `0` GDI/USER leaks | N/A | **`120/120 PASS`**, `0` GDI (`8->8`), `0` USER (`6->6`), settled `0.172 MiB` `WSPriv` |
| Static wallpaper (no active GPU FX) | `0.00%` CPU / `0.00%` GPU | **`0.00%` / `0.00%`** | **`0.00%` / `0.00%`** (single-present `WARP DComp` / `STATIC_DIB`) |
| Sustained `@ 2880×1800` `photo+animated_ascii` | `~60 fps` / `< 1%` CPU | Metal PASS | **`58.22 FPS`** (`2.089 ms/frame`, **`0.67%` total CPU**) |
| Sustained `@ 2880×1800` `photo+flow_field` | `~60 fps` / `< 1%` CPU | Metal PASS | **`58.25 FPS`** (`3.810 ms/frame`, **`0.51%` total CPU**) |
| Modular 69-FX `fx-qa --all` + legacy `FX_WGSL_BODY` | `69/69 PASS`, `0` NaN, `0` warn | **`69/69 PASS`** (`max_msl` **`39,524 B`**) | **`69/69 PASS`** `D3DCompile /O1` (`0` FXC warnings, incl. legacy `X4000` fixed) |
| Local `array<` GPU spills (`shaders/fx/`, `transition.rs`) | `0` hits | **`0` hits** | **`0` hits** |
| Preview SSD writes | `0 B/s` (ABI v3 in-memory ring) | **`0 B/s`** | **`0 B/s`** |
| Test suite & compiler warnings | `0` warnings | **`717+ passed`**, `0` clippy | **`697 passed`**, `0` clippy, **`0` MSVC `/W3`** |

### Key Optimization Levers (`ADR-0006b` + `ADR-0012`)

1. **Binary diet**: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` on Windows (`~3.4 MiB` macOS, `~3.93 MiB` Win11).
2. **Windows 11 Hybrid `STATIC_DIB` + 10 `/DELAYLOAD` DLLs**: `bp_win_static.c` renders static photos via 32-bit exact-size RB-swizzle GDI DIB while tearing down D3D11/DXGI/DirectComposition; `crates/bp-app/build.rs` delay-loads 10 DLLs behind SEH-safe System32-pinned probes (`bp_win_delay.c`), cutting static Commit `211.86 -> 23.77 MiB` (`-88.8%`) and `WorkingSetPrivate` to `0.176 MiB`.
3. **2s `ID3D11Device` grace reuse & idle-trimmed RGBA cache**: `bp_win_graphics.c` (`RASTRA_GRAPHICS_GRACE_MS=2000`) cuts warm `aurora` switch latency from `281.2 ms` to `22.0 ms` (`12.8×`); `bp_win_image_cache.c` trims decoded RGBA buffers after `2s` idle.
4. **69-FX GPU shader optimization**: fixed `BP_UI_D3DCOMPILE_OPT_L1` from `(1u << 14)` (`/O0`) to `0u` (`/O1`), eliminated all local `array<` GPU stack-array spills across `shaders/fx/` and `transition.rs` (`tr_bayer8` bitwise), and tree-shook the modular WGSL stdlib (`max_msl` `63,516 -> 39,524 B`, `max_hlsl` `57,920 -> 35,466 B`).
5. **`clay.h` UI (`384 KiB` static arena)**: zero `malloc` layout engine raised from `252 -> 384 KiB` (`64.60%` peak usage under headless D3D11 churn).
6. **Zero bloat dependencies**: inbox OS APIs (`NSURLSession`/`WinHTTP`, `ImageIO`/`WIC`, `CommonCrypto`/`BCrypt`) over heavy Rust crates (`reqwest`/`tokio`/`wgpu`/`egui`/`iced` remain banned).

## Verification Gates (G0–G7)

| Gate | Exact Check | Required |
|---|---|---|
| **G0** | `cargo check --workspace --all-targets` | All PRs |
| **G1** | `cargo test --workspace` (`707 passed` macOS, `~690+` Win11; `bp-importers`: `115` tests, `community_shaders.rs`: `16`) | All PRs |
| **G2** | `cargo clippy --workspace --all-targets -- -D warnings` (`0` warnings) + `0` MSVC `/W3` C warnings | All PRs |
| **G3** | macOS arm64 release build + Metal/CPU `smoke-render` + `fx-qa --all` + headless GUI PNG > 0 bytes + live IPC | All PRs |
| **G4** | Predator Windows 11 x64 native build + `cargo test` + `windows-smoke.ps1` + D3D11/DComp/HLSL/GUI headless PNG + CI | All PRs |
| **G5** | Extreme perf budgets (`windows-memory.ps1 -Strict`, `windows-fx-perf.ps1`, macOS RSS/binary checks) | `gate:perf` & releases |
| **G6** | Independent review (author != reviewer) covering core/parsers, native `.m`/`.c`, ABI, security, and ADRs | All PRs |
| **G7** | Visual QA of macOS + Win11 headless PNGs against `docs/DESIGN.md` | GUI & renderer PRs |

**Process hygiene**: every live daemon test passes `--duration N`; confirm `pgrep -fl rastra` (macOS) and `Get-Process rastra` (Windows) return nothing afterwards.

## Repeatable Windows 11 Benchmark Scripts

Both scripts run completely isolated from user config/cache/daemons (unique `--socket`, `--duration`, and temporary `APPDATA`/`LOCALAPPDATA`, cleaned up in `finally`):

```powershell
# Static DIB & /DELAYLOAD memory + warm switch + optional 120-switch (10x12) soak
.\scripts\windows-memory.ps1 -Binary target\release\rastra.exe -SoakCycles 10 -Strict -JsonOut mem.json

# 69-FX fx-qa --all + smoke-render FX timings + headless D3D11 GUI check
.\scripts\windows-fx-perf.ps1 -Binary target\release\rastra.exe -Frames 5 -JsonOut fx.json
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
- **Extended soak**: 120-switch Windows 11 stress soak (`120/120 PASS`, `0` GDI/USER handle leaks, settled `WSPriv = 0.172 MiB`); long-duration soak target RSS drift `<= 5%`, zero crashes, zero GPU device-lost leaks.
