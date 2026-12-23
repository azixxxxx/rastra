# Architecture

## Package Graph (3 Packages, 1 Binary)

Bloodpaper stays a **3-package workspace** (`workspace.blood`, Blood `0.0.19`) compiling to a **single executable** (`./dist/bloodpaper`):

```text
bloodpaper.app (entry: bloodpaper.app.main)
  ├── bloodpaper.core (pure Blood, zero FFI)
  │     deps: lz4, shader, image
  ├── bloodpaper.host (native OS FFI shim, allow_ffi: true)
  │     ffi:  macOS native/macos/*.m (ARC, C23)
  │           Windows native/windows/*.c (C23, inbox SDK libs only)
  └── external: ui (allow_ffi: true, allow_callbacks: ["blood_ui_live_relayout_cb"]), shader, image
```

No 4th `daemon/` package is planned (see [ADR-0001](../adr/0001-three-packages-single-binary-native-ipc.md)). Blood `v0.0.19` supports nested folders inside `src: "."` (verified in `pkg/image`), and `Link.c_sources` accepts a list of native source files (verified in `pkg/ui`).

## Process Model: Current vs Target (`v0.2`)

- **Current (`v0.1.0`)**: GUI spawns a detached `bloodpaper play ...` child process per Apply and tracks it via `daemon.pid` (unsafe PID-reuse risk, X1).
- **Target (`v0.2`, planned)**: one persistent per-session daemon (`bloodpaper daemon`) owns all monitors, policies, and renderers. Both the GUI Control Center and CLI act as thin IPC clients. Closing the GUI releases ~60 MiB RSS immediately while wallpapers keep running.

```mermaid
flowchart LR
  GUI["Control Center (pkg/ui, on-demand)"] -- "JSON-lines IPC v1" --> D
  CLI["CLI bloodpaper"] -- "JSON-lines IPC v1" --> D
  D["bloodpaper daemon (1 per session, all monitors)"] --> P["Event-driven Policy (occlusion, power, fullscreen, sleep)"]
  D --> R["Per-monitor Renderers (Shader / Video / Web / Scene / Image)"]
  R --> M["macOS: CAMetalDisplayLink, AVQueuePlayer, WKWebView"]
  R --> W["Win11: DirectComposition + D3D11, IMFMediaEngineEx"]
  A["Autostart (SMAppService / HKCU Run)"] --> D
```

## File Map

### Existing (`v0.1.0`, ~5,188 LOC)

- `core/`: `package.blood`, `core.blood` (124L), `pkg_archive.blood` (213L), `tex.blood` (527L), `project.blood` (371L), `engine.blood` (266L), `*_tests.blood`.
- `host/`: `package.blood`, `host.blood` (272L), `host_tests.blood` (24L), `native/bp_host.h` (113L), `native/macos/bp_macos.m` (853L), `native/windows/bp_win11.c` (714L).
- `app/`: `package.blood`, `main.blood` (599L), `gui.blood` (595L), `app_tests.blood` (90L).
- `scripts/`: `build-macos.sh`, `build-windows.ps1`.
- `.github/workflows/ci.yml`.

### Planned Refactor (`v0.1.1-v0.3`)

- `core/ipc.blood` `(planned v0.2)`: JSON-lines v1 command/response schema (`@derive(Eq, Show, std.Json)`).
- `core/shader_hlsl.blood` `(planned v0.3)`: ~500-900 LOC `sh.prog -> HLSL SM 5.0` emitter (see [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md)).
- `core/importers.blood` `(planned v0.5)`: ISF / Shadertoy -> WGSL adapters.
- `app/gui_views.blood` `(planned v0.2)`: split card grid & inspector layout from `app/gui.blood`.
- Native split (`<= 300-350` LOC per file so models can edit without merge conflicts):
  - `host/native/macos/bp_mac_window.m` `(planned v0.2)`: displays (UUID), `BpWallpaperWindow`, hotplug, hybrid pause policy.
  - `host/native/macos/bp_mac_metal.m` `(planned v0.2)`: `CAMetalDisplayLink`, `MTLBinaryArchive`, offscreen PNG, GPU compositor.
  - `host/native/macos/bp_mac_media.m` `(planned v0.2)`: per-monitor `AVQueuePlayer`/`AVPlayerLooper`, `WKWebView` with safe JSON & pause.
  - `host/native/macos/bp_mac_ipc.m` `(planned v0.2)`: `flock`, Unix socket `ctl.sock` (`0600`) on `dispatch_source`, detached spawn.
  - `host/native/windows/bp_win_desktop.c` `(planned v0.3)`: monitors (device path), 24H2 `Progman` + DComp, `WorkerW` fallback, top-level supervisor HWND.
  - `host/native/windows/bp_win_d3d11.c` `(planned v0.3)`: D3D11 + DirectComposition flip swapchain, live HLSL shaders + DXBC cache.
  - `host/native/windows/bp_win_media.c` `(planned v0.3)`: `IMFMediaEngineEx` -> D3D11 texture.
  - `host/native/windows/bp_win_ipc.c` `(planned v0.3)`: Named Mutex, overlapped Named Pipe with user-SID DACL.
