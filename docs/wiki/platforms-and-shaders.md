# Platforms, Shaders & FX Pipeline

## macOS 15+ (`host/native/macos/`, Apple Silicon `arm64`)

All macOS native files are split to `<= 350` LOC each and advertise `caps = 127` (all 7 `BP_CAP_*` bits).

- **Window**: borderless non-activating `BpWallpaperWindow` at `CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1`, `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents = YES`.
- **Video (`bp_mac_media.m`, `bp_mac_media_fx.m`)**: per-monitor `AVQueuePlayer` + `AVPlayerLooper` + `AVPlayerLayer` with optional Metal FX frame routing.
- **Shaders (`bp_mac_metal.m`, `bp_mac_metal_pso.m`)**: `CAMetalDisplayLink` + `CAMetalLayer`, `MTLMathModeSafe`, `maximumDrawableCount = 2`, configurable `render_scale` in `0.5..1.0` (default `0.75`), `MTLBinaryArchive` PSO cache under `~/Library/Caches/Bloodpaper/pso/`, offscreen Metal PNG via `MTLStorageModeShared`.
- **2D Parallax Scenes (`bp_mac_scene.m`)**: normal/additive compositing with `CGImageSourceCopyPropertiesAtIndex` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`) and cached `baseTexture` FX chaining.
- **Hardened WebView (`bp_mac_web.m`)**: non-persistent `WKWebsiteDataStore`, strong `webDelegate` on `BpMediaTarget`, exact `(scheme, host, port)` + `realpath` root containment, separated `applyUserProperties` / `setPaused` callbacks with ADR-0007 globals, `NSJSONSerialization` sanitization + safe JS string escaping.
- **Lifecycle & Pause Policy (`bp_mac_daemon.m`, `bp_mac_daemon_cmd.m`)**: hybrid event-driven pause (occlusion, Low Power Mode, sleep/wake, display hotplug) + 1 Hz fullscreen overlap check (`>= 95%` display area). Low Power Mode is tracked independently from battery state.

## Windows 11 `22H2/24H2+` (`host/native/windows/`, `x86_64` only)

All Windows native files are split to `<= 350` LOC each, link only inbox Windows SDK libraries (zero external DLLs), and advertise `caps = 111` (all `BP_CAP_*` bits except macOS-specific `BP_CAP_DISPLAY_LINK`). Windows ARM64 and Windows 10 are outside maintained scope.

- **Supervisor & Desktop Embedding (`bp_win_dcomp.c`, `bp_win_daemon.c`)**: hidden top-level supervisor HWND handling `TaskbarCreated` for Explorer-restart resilience without exiting the daemon; dual-mode `24H2+` `Progman` (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED`) + pre-`24H2` `WorkerW` fallback; DirectComposition (`CreateTargetForHwnd` + `CreateSwapChainForComposition`) as the unified rendering path.
- **Shaders (`bp_win_d3d11.c`)**: D3D11 flip swapchain compiling HLSL SM 5.0 via inbox `d3dcompiler_47.dll`, on-disk DXBC cache (`%LOCALAPPDATA%\Bloodpaper\shader-cache\`), automatic D3D11 WARP fallback for headless CI offscreen renders.
- **Video & Images (`bp_win_media.c`, `bp_win_image.c`, `bp_win_image_backend.c`)**: `IMFMediaEngineEx` looping video -> D3D11 texture with resize reset and `OnVideoStreamTick` FX-off continuity; true `Fill`/`Fit`/`Stretch` and multi-monitor (`-1`) coverage.
- **2D Parallax Scenes (`bp_win_scene.c`)**: D3D11 layer compositor with WIC `GetSize` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`) and FX chaining via `bp_win_fx_ensure_rt`.
- **Hardened WebView2 (`bp_win_web.c`, `bp_win_web_com.h`, `bp_win_web_util.h`)**: zero-external-DLL pure-C COM loader using `LoadLibraryExW` + inbox `EmbeddedBrowserWebView.dll` (`CreateWebViewEnvironmentWithOptionsInternal`), dedicated STA thread, heap-refcounted `SRWLOCK` handlers, `add_FrameNavigationStarting`, `GetFinalPathNameByHandleW` drive-letter root containment, lossless UTF-8 props (`AddScriptToExecuteOnDocumentCreated` + live IPC).
- **Pause Policy & Process Hygiene (`bp_win_query.c`, `bp_win_process.c`)**: ignores `QUNS_BUSY` and desktop shell classes (`WorkerW`, `Progman`, `SHELLDLL_DefView`); `terminate_pid` with self-kill protection and `QueryFullProcessImageNameW` checks; dynamic Win32 `spawn_detached` quoting.

## Shader Pipeline (WGSL -> MSL 3.x / HLSL SM 5.0)

- **macOS**: `pkg/shader` parses WGSL -> `Shader.msl()` -> Metal compiled with `MTLMathModeSafe`. `Frame` (32 bytes) bound at `[[buffer(0)]]`, `Params` (`shader.pack_params`) bound at `[[buffer(1)]]`.
- **Windows (`core/shader_hlsl.blood`, [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md))**:
  - Validates with `shader.load_source`/`shader.load` + `sh.msl()`, emits **HLSL SM 5.0** with `cbuffer Frame : register(b0)` (32 bytes) and `cbuffer Params : register(b1)` with explicit **`: packoffset(cK.x|y|z|w)`** from `sh.schema.params[i].offset` so `shader.pack_params` matches byte-for-byte.
  - Entry points `shader_vs` (`vs_5_0`) / `shader_fs` (`ps_5_0`) use top-left `SV_Position` with no UV Y-flip versus Metal.
  - `pkg/shader` `v0.0.19` accepts scalar/vector types only (no matrices). Golden tests cover `pack_params` alignment, negative `%`/`mod`, UV orientation, all 12 built-in shaders, IPC `hlsl` JSON compatibility, and an AST canary pinning `sh.prog` to Blood `0.0.19`.

## ASCII Magic-Style GPU Effects Studio (`v1.0.0-rc1`, [ADR-0006](../adr/0006-gpu-effects-post-pass-and-additive-fx-helper.md))

Implemented in `core/effects.blood`, `host/native/macos/bp_mac_fx.m`, and `host/native/windows/bp_win_fx.c` over shaders, images, looping video, and 2D parallax scenes:

1. **Core stylization modes (`FxMode`)**: `none`, `ascii`, `halftone`, `bayer_dither` (`dither`), and `retro_quantize` (`quantize`).
2. **Retro palettes (`FxPalette`)**: `original`, `1bit` (`mono`), `gameboy` (`gb`), `cga`, and `pico8`.
3. **Post-processing uniforms (64-byte `FxParams`)**: `density`, `scale`, `bayer_size`, `crt` (curvature/scanlines), `chromatic` (aberration), `grain` (animated film grain), `color_mix`, `contrast`, RGB `tint`, and live A/B split wipe (`split_enabled` / `split_pos`).
4. **GUI Studio modes (`app/gui.blood`)**: `CLEAN`, `ASCII MATRIX`, `HALFTONE`, `DITHER`, `QUANTIZE`, `CRT`, `GRAIN`.
5. **Single-source emission**: generated from `core/effects.blood` for both MSL (`generate_fx_msl`) and HLSL SM 5.0 (`generate_fx_hlsl`). Zero external DLLs.

## Post-`v1.0` Scope

- Audio reactivity (`CoreAudio` / `ScreenCaptureKit` / `WASAPI`) and desktop mouse-click forwarding remain outside `v1.0`.
- `SceneScript`/QuickJS and proprietary 3D particles are out of scope.
