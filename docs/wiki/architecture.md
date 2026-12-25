# Architecture

## Package Graph (3 Packages, 1 Binary)

Bloodpaper stays a **3-package workspace** (`workspace.blood`, Blood `0.0.19`) compiling to a **single executable** (`./dist/bloodpaper` / `dist\bloodpaper.exe`):

```text
bloodpaper.app (entry: bloodpaper.app.main)
  ├── bloodpaper.core (pure Blood, zero FFI)
  │     deps: lz4, shader, image
  ├── bloodpaper.host (native OS FFI shim, allow_ffi: true)
  │     ffi:  macOS native/macos/*.m (ARC, C23)
  │           Windows native/windows/*.c (C23, inbox SDK libs only)
  └── external: ui (allow_ffi: true, allow_callbacks: ["blood_ui_live_relayout_cb"]), shader, image, abi
```

No 4th `daemon/` package is planned (see [ADR-0001](../adr/0001-three-packages-single-binary-native-ipc.md)). Blood `v0.0.19` supports nested folders inside `src: "."` (verified in `pkg/image`), and `Link.c_sources` accepts a list of native source files (verified in `pkg/ui`).

## Process Model (`v1.0.0-rc1`, ADR-0005)

- One persistent per-session daemon (`bloodpaper daemon`) owns all monitors, pause policies, renderers, and FX pipelines. Both the floating Control Center GUI and CLI act as thin `bp-ipc v1` clients.
- `play --daemon` and GUI Apply spawn the daemon only when its Unix socket / Named Pipe is unavailable, wait up to 2 seconds for readiness, then send `apply`.
- Normal `stop` sends IPC only. `stop --force` validates the canonical executable path and process start time before sending a signal.
- Closing the GUI releases its process memory immediately while wallpapers keep running in the daemon.

```mermaid
flowchart LR
  GUI["Control Center (pkg/ui, 0px Bauhaus, on-demand)"] -- "JSON-lines IPC v1" --> D
  CLI["CLI bloodpaper"] -- "JSON-lines IPC v1" --> D
  D["bloodpaper daemon (1 per session, all monitors)"] --> P["Event-driven Policy (occlusion, power, fullscreen, sleep)"]
  D --> R["Per-monitor Renderers (Shader / Video / Web / Scene / Image) + FX Post-Pass"]
  R --> M["macOS: CAMetalDisplayLink, AVQueuePlayer, Metal FX/Scene, WKWebView"]
  R --> W["Win11: DirectComposition + D3D11, IMFMediaEngineEx, HLSL FX/Scene, WebView2"]
  A["Autostart (LaunchAgent / HKCU Run, v1.0.0-rc1)"] --> D
```

## File Map (`v1.0.0-rc1`)

### Core (`core/`, pure Blood, zero FFI)

- `core.blood`, `package.blood`
- `ipc.blood`, `ipc_tests.blood` (`bp-ipc v1` schema & validation)
- `pkg_archive.blood`, `pkg_archive_tests.blood` (zero-copy `.pkg` index + extractor)
- `tex.blood`, `tex_tests.blood` (`.tex` V1–V4, LZ4, DXT1/3/5, 256 MiB preflight cap)
- `project.blood`, `project_tests.blood` (`project.json`, `scene.json`, `libraryfolders.vdf` scanner)
- `engine.blood`, `engine_tests.blood` (config JSON, `display_id` migration, pause policy, shader loaders)
- `shader_hlsl.blood`, `shader_hlsl_tests.blood` (`sh.prog` -> HLSL SM 5.0 emitter, ADR-0003)
- `effects.blood`, `effects_tests.blood` (ASCII Magic FX config, 64-byte `FxParams`, MSL/HLSL generators, ADR-0006)
- `scene.blood`, `scene_tests.blood` (WE 2D parallax bundle parser & CPU compositor, ADR-0007)
- `web.blood`, `web_tests.blood` (URL validation, props sanitization, JS escaping, ADR-0007)
- `catalog.blood`, `catalog_tests.blood` (12 curated open 4K/8K entries & license whitelist, ADR-0007)
- `autostart.blood`, `autostart_tests.blood` (pure-Blood macOS `LaunchAgent` plist & Windows `HKCU Run` command builder/parser)

### Host (`host/`)

- `package.blood`, `host.blood`, `host_tests.blood`, `abi_types.blood`
- `native/bp_host.h` (`BP_HOST_ABI_VERSION == 2u`, 290 LOC)

#### macOS Native Split (`host/native/macos/`, each `<= 350` LOC)

- `bp_mac_internal.h` (shared private macOS state/declarations)
- `bp_mac_query.m` (caps, monitors UUID, fullscreen/battery, PNG helpers, exe path)
- `bp_mac_process.m` (force-stop start-time guard, detached daemon spawn)
- `bp_mac_ipc.m` (`flock` lock metadata, `ctl.sock` `0700`/`0600` + `LOCAL_PEERCRED`, `dispatch_source` server)
- `bp_mac_ipc_client.m` (thin client request & timeout)
- `bp_mac_metal.m` (`CAMetalDisplayLink`, `maximumDrawableCount=2`, `render_scale`, offscreen PNG)
- `bp_mac_metal_pso.m` (`MTLBinaryArchive` PSO cache)
- `bp_mac_fx.m` (Metal ASCII Magic post-pass & cached `baseTexture`)
- `bp_mac_media.m` (per-monitor `AVQueuePlayer`/`AVPlayerLooper`, static RGBA layer)
- `bp_mac_media_fx.m` (video/image frame routing through Metal FX)
- `bp_mac_scene.m` (2D parallax scene compositor with pre-decode caps & FX chaining)
- `bp_mac_web.m` (hardened `WKWebView` with non-persistent store & `realpath` containment)
- `bp_mac_daemon.m`, `bp_mac_daemon_cmd.m` (`[NSApp run]` lifecycle, in-place switching, hybrid pause, sleep/wake & hotplug observers)
- `bp_mac_legacy.m` (foreground compatibility runner)

#### Windows 11 Native Split (`host/native/windows/`, each `<= 350` LOC)

- `bp_win_internal.h` (shared private Win32/D3D11/COM declarations)
- `bp_win_query.c` (caps, monitors device path, fullscreen/battery, exe path)
- `bp_win_process.c` (guarded `terminate_pid`, dynamic Win32 `spawn_detached`)
- `bp_win_ipc.c` (Named Mutex, overlapped Named Pipe with user-SID DACL, `PIPE_REJECT_REMOTE_CLIENTS`)
- `bp_win_ipc_client.c` (thin client request with bare `--socket` pipe normalization)
- `bp_win_json.c`, `bp_win_json_util.c` (strict JSON frame parsing & escaping)
- `bp_win_dcomp.c` (supervisor HWND + `TaskbarCreated`, `Progman` 24H2+ & `WorkerW` fallback, DirectComposition)
- `bp_win_d3d11.c` (D3D11 flip swapchain, HLSL SM 5.0 compile via `d3dcompiler_47.dll`, DXBC cache, WARP offscreen PNG)
- `bp_win_fx.c` (D3D11 ASCII Magic FX post-pass & WIC format check)
- `bp_win_image.c`, `bp_win_image_backend.c` (static RGBA / WIC image backend)
- `bp_win_media.c` (`IMFMediaEngineEx` looping video -> D3D11 texture + FX-off continuity)
- `bp_win_scene.c` (D3D11 2D parallax scene compositor with WIC pre-decode caps)
- `bp_win_web.c`, `bp_win_web_com.h`, `bp_win_web_util.h` (zero-DLL pure-C WebView2 COM loader on dedicated STA thread)
- `bp_win_daemon.c` (supervisor message loop, in-place switching, policy timers)
- `bp_win_legacy.c` (foreground compatibility runner)

### App (`app/`)

- `package.blood`, `main.blood` (CLI including `daemon`, `gui`, `smoke-render --fx`, `catalog`, `import`, `autostart` in `v1.0.0-rc1`)
- `gui.blood` (state, IPC client, `gui_resolve_builtin_shader_id` for `open:shader-*-builtin` aliases, async thumbs)
- `gui_theme.blood`, `gui_theme_tests.blood` (5 Bauhaus themes, `AUTO ADAPT`, WCAG contrast & hairline snapping)
- `gui_preview.blood` (live Studio FX preview controller)
- `gui_views.blood` (3 floating `0px` views: Studio, Library, Displays)
- `app_tests.blood`, `autostart_cli_tests.blood`

### Scripts & CI

- `scripts/`: `blood`, `blood.cmd`, `git-portable`, `test-portable-fetch.sh`, `build-macos.sh`, `build-windows.ps1`, `windows-smoke.ps1`, `package-macos.sh`, `package-windows.ps1`.
- `.github/workflows/`: `ci.yml` (G0-G4 across macOS arm64 & `windows-2025`), `release.yml` (tag/dispatch builds, verified unified `SHA256SUMS.txt`, GitHub Releases).
- `packaging/`: Homebrew Cask, WinGet 1.6.0, and Scoop release manifest templates.

### Post-`v1.0` Extensions

- `core/importers.blood` `(post-v1.0)`: ISF / Shadertoy -> WGSL adapters.
- Optional catalog downloader with pinned SHA-256 verification and LRU `cache gc` `(post-v1.0)`.
