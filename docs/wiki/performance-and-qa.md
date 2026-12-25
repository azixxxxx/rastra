# Performance Budgets & QA Gates

## `v1.0.0` GA Target G5 Budgets (ADR-0006)

Target budgets for the Rust + naga + clay.h architecture. Measured values are filled in as gates G3/G4/G5 execute on macOS arm64 and Predator Windows 11 x64.

| Metric | Budget | macOS 15+ (`arm64`) | Windows 11 (`x86_64`) |
|---|---:|---:|---:|
| Binary size (`bloodpaper` / `bloodpaper.exe`) | `<= 5.5 MiB` (ceiling `<= 10 MiB`) | target | target |
| GUI closed | `0.0 MiB` | target | target |
| GUI live (`1280x760@2x`) | `<= 45 MiB` Mac / `<= 35 MiB` Win | target | target |
| Daemon RSS (`aurora`, `render_scale=0.75`) | `<= 28 MiB` Mac / `<= 35 MiB` Win | target | target |
| Daemon peak footprint | `<= 45 MiB` Mac / `<= 45 MiB` Win | target | target |
| Daemon paused (Win) | `<= 18 MiB` via `IDXGIDevice3::Trim()` | N/A | target |
| Static wallpaper (Image/Scene without grain) | `0.00%` CPU / `0.00%` GPU | target | target |
| Static + grain | capped at `24 fps` | target | target |
| Active `60 fps` CPU | Mac `< 2.0%` E-core QoS / Win `< 0.6%` | target | target |
| Warm shader switch | `< 5 ms` | target | target |
| Cold GUI start to Frame 1 | `< 100 ms` | target | target |
| Desktop transitions | `350 ms` zero-alloc GPU dissolve + `200 ms` pause flywheel | target | target |
| Preview SSD writes | `0 B/s` (in-memory ring via ABI v3) | target | target |

### Key Optimization Levers (ADR-0006)

1. **Binary diet**: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` on Windows.
2. **clay.h UI**: C99 single-header layout engine with `< 256 KiB` static arena, zero `malloc` — eliminates the `137 MB` `pkg/ui` runtime floor.
3. **naga shader pipeline**: compile-time WGSL -> MSL/HLSL translation with precompiled `.metallib`/DXBC caches — no runtime JIT spikes.
4. **ABI v3 zero-copy**: `bp_host_render_preview_rgba` in-memory ring (`0 B/s` SSD), `bp_host_decode_scaled_rgba` hardware 1/8 DCT downscale, `bp_host_http_download` streaming with on-the-fly SHA-256.
5. **Daemon hygiene**: `IDXGIDevice3::Trim()` on pause (Win `<= 18 MiB`), E-core QoS on macOS, `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT` on Windows.
6. **Zero bloat dependencies**: inbox OS APIs (`NSURLSession`/`WinHTTP`, `ImageIO`/`WIC`, `CommonCrypto`/`BCrypt`) over heavy Rust crates. `reqwest`/`tokio`/`wgpu`/`egui`/`iced` are banned.

## Verification Gates (G0-G7)

| Gate | Exact Check | Required |
|---|---|---|
| **G0** | `cargo check --workspace --all-targets` | All PRs |
| **G1** | `cargo test --workspace` (`>= 106` tests) | All PRs |
| **G2** | `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings) | All PRs |
| **G3** | macOS arm64 release build + Metal/CPU `smoke-render` + headless GUI PNG > 0 bytes + live IPC | All PRs |
| **G4** | Predator Windows 11 x64 native build + `cargo test` + D3D11/DComp/HLSL/GUI headless PNG + CI | All PRs |
| **G5** | Extreme perf budgets (table above) | `gate:perf` & releases |
| **G6** | Independent review: DeepSeek V4.1 Flash (all PRs) + Gemini Neon (all `.m`/`.c`, ABI, security, ADR) | All PRs |
| **G7** | Visual QA of macOS + Win11 headless PNGs against `docs/DESIGN.md` & `docs/design/01..04.jpg` | GUI & renderer PRs |

**Process hygiene**: every live daemon test passes `--duration N`; confirm `pgrep -fl bloodpaper` (macOS) and `Get-Process bloodpaper` (Windows) return nothing afterwards.

### `bp-importers` Crate Gates (this branch)

| Gate | Command | Result |
|---|---|---|
| G0 | `cargo check --all-targets` (in `crates/bp-importers`) | PASS |
| G1 | `cargo test` (in `crates/bp-importers`) | PASS — 76 tests (61 unit + 15 integration) |
| G2 | `cargo clippy --all-targets -- -D warnings` | PASS — 0 warnings |
| Shader | All 12 `shaders/community/*.wgsl` -> naga MSL + HLSL SM 5.0 | PASS — 15/15 tests |

## Historical Baselines (`v0.1.0`–`v1.0.0-rc1`, Blood architecture)

These baselines are retained for reference. The Blood `v0.0.19` architecture is permanently archived on tag `v1.0.0-blood-rc1`.

### `v1.0.0-rc1` Measured Highlights (Blood, superseded by ADR-0006)

| Metric | macOS 15+ (`arm64`) | Windows 11 (`x86_64`) |
|---|---:|---:|
| Binary size | `4.13 MiB` | `4.11 MiB` |
| Shader daemon RSS (`aurora`, `render_scale=0.75`) | `42.84 MiB` warm | `55.56 MiB` WS |
| GPU frame time (`aurora`) | `2.87 ms` | `0.218 ms` submit |
| Warm shader switch | `40 ms` | `1 ms` |
| GUI peak footprint | `137-157 MB` (`pkg/ui` floor) | N/A (headless) |

### Why ADR-0006 Was Necessary

1. **`pkg/ui` runtime memory floor (`137-157 MB` on macOS `@2x`)**: `~101 MB` of unmapped Metal regions cannot be reduced from application code.
2. **Experimental Windows toolchain**: Blood `0.0.19` does not support `--emit staticlib` on Windows, fails self-host bootstrap, requires a 45-minute 2-stage seed-IR Windows CI workflow.
3. **Hybrid `Blood + Rust/Zig staticlib` rejected**: dual-compiler CI, MSVC CRT friction, double-FFI marshaling for zero gain.

## Manual Hardware QA Checklists (cannot run in headless CI)

- **macOS**: behind Finder icons & desktop widgets; Space switching & Mission Control; fullscreen video/game pause on secondary display only; AC <-> Battery <-> Low Power Mode; display hotplug & resolution/Retina scale change; sleep/wake; `AVQueuePlayer` 4K loop gapless check; `LaunchAgent` autostart cycle.
- **Windows 11 (`22H2/24H2+`)**: behind desktop icons on `Progman` (`24H2+`) and `WorkerW` fallback; **10x `explorer.exe` restarts** without losing wallpaper or exiting daemon; desktop click does NOT pause wallpaper; `Fill`/`Fit`/`Stretch` accuracy; multi-monitor (`-1`) coverage; borderless fullscreen game pause; `HKCU Run` autostart cycle; graceful IPC shutdown with zero orphan `HWND`.
- **72-hour soak (`v1.0.0` GA)**: RSS drift `<= 5%`, zero crashes, zero GPU device-lost leaks.
