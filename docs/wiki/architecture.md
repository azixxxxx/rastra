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

## Process Model: Current (`v0.1.1`) vs Target (`v0.1.2`, ADR-0005)

- **Current (`v0.1.1`)**: GUI spawns a detached `bloodpaper play ...` child process per Apply and tracks it via `daemon.pid` with canonical exe-path checks (`StopOutcome`).
- **Target (`v0.1.2`, planned)**: one persistent per-session daemon (`bloodpaper daemon`) owns all monitors, policies, and renderers. Both the GUI Control Center and CLI act as thin IPC clients. Closing the GUI releases ~60 MiB RSS immediately while wallpapers keep running.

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

### Existing (`v0.1.1`, exact counters & gates in `HANDOFF.md`)

- `core/`: `package.blood`, `core.blood`, `pkg_archive.blood`, `tex.blood`, `project.blood`, `engine.blood`, `*_tests.blood`.
- `host/`: `package.blood`, `host.blood`, `host_tests.blood`, `native/bp_host.h`, `native/macos/bp_macos.m`, `native/windows/bp_win11.c`.
- `app/`: `package.blood`, `main.blood`, `gui.blood`, `app_tests.blood`.
- `scripts/`: `build-macos.sh`, `build-windows.ps1`.
- `.github/workflows/ci.yml`.

### Planned Refactor (`v0.1.2-v0.1.5`)

- `core/ipc.blood` `(planned v0.1.2)`: JSON-lines v1 command/response schema (`@derive(Eq, Show, std.Json)`).
- `host/abi_types.blood` `(planned v0.1.2)`: `pkg/abi` `@repr(C, nopad) @derive(abi.C)` ABI v2 structs (see [ADR-0005](../adr/0005-daemon-ipc-and-abi-v2.md)).
- `core/shader_hlsl.blood` `(planned v0.1.3)`: ~500-900 LOC `sh.prog -> HLSL SM 5.0` emitter (see [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md)).
- `core/importers.blood` `(planned v0.1.5)`: ISF / Shadertoy -> WGSL adapters.
- `app/gui_views.blood` `(planned v0.1.2)`: split card grid & inspector layout from `app/gui.blood`.
- Native split (`<= 300-350` LOC per file so models can edit without merge conflicts):
  - `host/native/macos/bp_mac_internal.h` `(planned v0.1.2)`: shared private macOS state/declarations.
  - `host/native/macos/bp_mac_query.m` `(planned v0.1.2)`: caps, monitors (UUID), fullscreen/battery, PNG helpers, exe path, force-stop start-time guard.
  - `host/native/macos/bp_mac_ipc.m` `(planned v0.1.2)`: `flock` lock metadata, `ctl.sock` (`0700`/`0600` + `LOCAL_PEERCRED`), `dispatch_source` server, client request, detached daemon spawn.
  - `host/native/macos/bp_mac_metal.m` `(planned v0.1.2)`: `CAMetalDisplayLink`, `maximumDrawableCount=2`, `render_scale`, `MTLBinaryArchive`, offscreen PNG.
  - `host/native/macos/bp_mac_media.m` `(planned v0.1.2)`: per-monitor `AVQueuePlayer`/`AVPlayerLooper`, `WKWebView` with safe JSON & transition pause, static RGBA layer.
  - `host/native/macos/bp_mac_daemon.m` `(planned v0.1.2)`: `[NSApp run]` lifecycle, in-place switching, hybrid pause, sleep/wake & hotplug observers.
  - `host/native/windows/bp_win_desktop.c` `(planned v0.1.3)`: monitors (device path), 24H2 `Progman` + DComp, `WorkerW` fallback, top-level supervisor HWND.
  - `host/native/windows/bp_win_d3d11.c` `(planned v0.1.3)`: D3D11 + DirectComposition flip swapchain, live HLSL shaders + DXBC cache.
  - `host/native/windows/bp_win_media.c` `(planned v0.1.3)`: `IMFMediaEngineEx` -> D3D11 texture.
  - `host/native/windows/bp_win_ipc.c` `(planned v0.1.3)`: Named Mutex, overlapped Named Pipe with user-SID DACL.
