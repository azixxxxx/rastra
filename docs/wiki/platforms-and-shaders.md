# Platforms & Shader Pipeline

## macOS (`host/native/macos/`, arm64, macOS 15+)

### Current (`v0.1.2`, split `bp_mac_*.m`, each file `<= 350` LOC)
- Window: borderless non-activating `BpWallpaperWindow` at `CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1`, `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents = YES`.
- Media: per-monitor `AVQueuePlayer` + `AVPlayerLooper` + `AVPlayerLayer` (video), `CAMetalDisplayLink` + `CAMetalLayer` compiling MSL with `MTLMathModeSafe` (shaders), `WKWebView` with `wallpaperPropertyListener` (web), `CALayer` `CGImageRef` (image).
- Lifecycle: one persistent daemon owns windows and renderers. Thin CLI/GUI clients use `bp-ipc v1`; `apply` swaps renderers in place.
- Metal: `maximumDrawableCount = 2`, configurable `render_scale` in `0.5..1.0` (default `0.75`), `MTLBinaryArchive` PSO cache under `~/Library/Caches/Bloodpaper/pso/`.
- Offscreen Metal PNG render works via `MTLStorageModeShared` (**locked by `ADR-0004`**: macOS 15+ Apple Silicon `arm64` only, no Intel Mac support).

### Verified Defects & `v0.2` Target Architecture
- **M1 (hybrid in `v0.1.2`)**: occlusion, Low Power Mode, sleep/wake, and screen-parameter notifications drive pause decisions immediately; a 1 Hz fallback checks fullscreen overlap. Battery and per-screen fullscreen state are not queried every 60 Hz frame.
- **M2 (fixed in `v0.1.1`)**: fullscreen detection intersects `kCGWindowBounds` with `CGDisplayBounds(display_id)` and requires at least 95% display-area coverage.
- **M3 (fixed in `v0.1.2`)**: `NSTimer` replaced by **`CAMetalDisplayLink`** on macOS 15+, `maximumDrawableCount = 2`, configurable `render_scale` (`0.5..1.0`), and **`MTLBinaryArchive`** PSO disk cache (`~/Library/Caches/Bloodpaper/pso/`). Per-frame render uses `@autoreleasepool`.
- **M4 (fixed in `v0.1.2`)**: `NSApplicationDidChangeScreenParametersNotification` updates `drawableSize` and window frames on display hotplug/scale changes; `reload_displays` performs the same refresh over IPC.
- **M5 (video multi-monitor)**: keep **1 `AVQueuePlayer` + `AVPlayerLooper` per monitor** (sharing only `AVURLAsset` if desired). Sharing one `AVPlayer` across multiple `AVPlayerLayer`s causes VideoToolbox drops and breaks per-monitor fullscreen pause.
- **M6 (fixed in `v0.1.1`)**: web props are validated and reserialized with `NSJSONSerialization`, then escaped before `JSON.parse`; a 1 Hz policy timer drives `wallpaperPropertyListener.setPaused` and window visibility for `pause_fs` / `pause_bat`.
- **M8/M9 (fixed in `v0.1.2`)**: low-power state is distinct from battery state (matches `core.should_pause`); empty detached-spawn arguments are rejected or preserved explicitly.

## Windows 11 (`host/native/windows/`, `x86_64` only, experimental)

Locked by `ADR-0004`: **Windows 11 `22H2/24H2+` `x86_64` only** (no Windows 10, no Windows ARM64 - community forks/PRs welcome).
**Native build and bounded runtime smoke verified on Windows 11 `26H2` build `26300.10253`** (Predator, 2026-12-23): `bloodpaper 0.1.2`, PNG/MP4 playback, CPU `smoke-render`, and headless GUI PNG. Persistent daemon/IPC and live WGSL remain `v0.1.3`; current shader playback is a static CPU fallback. See [ADR-0002](../adr/0002-windows-directcomposition-and-media-engine.md).

### Verified Defects & `v0.3` Target Architecture
- **W1 (P0)**: `TaskbarCreated` only reaches top-level windows, never a `WS_CHILD` of `Progman`. Explorer restart destroys `Progman`, triggers `WM_DESTROY` -> `PostQuitMessage`, and kills the daemon. Fix: create a **hidden top-level supervisor HWND** owning message handling and `TaskbarCreated`, and recreate render child HWNDs without quitting.
- **W2 (P0)**: `MFPlay` is deprecated and draws via EVR blt, which risks a black screen on `WS_EX_NOREDIRECTIONBITMAP`. Fix: replace with **`IMFMediaEngineEx`** (`SetLoop(TRUE)` + `TransferVideoFrame` into D3D11 texture).
- **W2b (P0, D3D11 24H2)**: even `bp_host_run_rgba_image` creates a classic HWND swapchain on `WS_EX_NOREDIRECTIONBITMAP`. Fix: use **DirectComposition (`IDCompositionDevice::CreateTargetForHwnd` + `CreateSwapChainForComposition`, inbox `dcomp.lib`) as the single rendering path across Win11 22H2, 23H2, and 24H2+**.
- **W3/W4 (P1 parity)**: implement true `Fill` (aspect-fill UV crop), `Fit`, and `Stretch` for both video and RGBA/shaders; loop over ALL monitors when `monitor_idx == -1` instead of picking monitor `0`.
- **W5 (fixed in `v0.1.1`)**: `QUNS_BUSY` no longer triggers pause; foreground windows with classes `WorkerW`, `Progman`, or `SHELLDLL_DefView` are ignored.
- **W6 (fixed in `v0.1.1`)**: `bp_host_run_rgba_image` checks every D3D11/compile HRESULT and pointer-producing call, then uses one cleanup path for COM releases and `DestroyWindow`.
- **W7 (P1)**: handle `WM_SIZE`, `WM_DPICHANGED`, and `DXGI_ERROR_DEVICE_REMOVED`. Remove `WS_EX_LAYERED` mismatch in pre-24H2 fallback.
- **W8 (fixed in `v0.1.1`)**: `terminate_pid` has self-kill protection, consistent `QueryFullProcessImageNameW` paths, race-aware termination, and preserved OpenProcess errors; `spawn_detached` uses dynamic Win32 argument quoting without silent truncation.
- **WebView2**: deferred to `v0.5` (avoids NuGet loader blob and ~300+ MiB Edge runtime overhead in `v0.3`).

## Shader Pipeline (WGSL -> MSL 3.x / HLSL SM 5.0)

- **macOS**: `pkg/shader` parses WGSL -> `Shader.msl()` -> Metal compiled with `MTLMathModeSafe`. `Frame` (32 bytes) bound at `[[buffer(0)]]`, `Params` (`shader.pack_params`) bound at `[[buffer(1)]]`.
- **Windows (`core/shader_hlsl.blood`, v0.1.3 emitter + L2-1B D3D11 host, see [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md))**:
  - Emitter validates with `shader.load_source`/`shader.load` + `sh.msl()`, emits **HLSL SM 5.0** with `cbuffer Frame : register(b0)` (32 bytes) and `cbuffer Params : register(b1)` with explicit **`: packoffset(cK.x|y|z|w)`** from `sh.schema.params[i].offset` so `shader.pack_params` matches byte-for-byte; entry points `shader_vs` (`vs_5_0`) / `shader_fs` (`ps_5_0`) use top-left `SV_Position` with no UV Y-flip versus Metal.
  - `pkg/shader` `v0.0.19` accepts only scalar/vector types (no matrices), so the matrix row/column-major golden test currently asserts that matrix sources are rejected by the front-end; revisit when matrices enter the subset.
  - Windows host compiles emitted HLSL SM 5.0 via inbox `d3dcompiler_47.dll`, caches DXBC blobs on disk (`%LOCALAPPDATA%\Bloodpaper\shader-cache\`), and exposes `BP_CAP_LIVE_SHADERS | BP_CAP_OFFSCREEN_GPU` (with automatic D3D11 WARP fallback on headless CI runners).
  - Golden tests cover `pack_params` alignment, negative `%`/`mod`, UV orientation, all 12 built-in shaders, IPC `hlsl` JSON compatibility, and an **AST canary test** pinning `sh.prog` shape to Blood `0.0.19`.

## ASCII Magic-Style GPU Effects Studio `(planned v0.4, ADR-0004)`

Bloodpaper replaces proprietary Wallpaper Engine `SceneScript`/QuickJS/3D particles with its own **stackable, real-time GPU Effects Pipeline** inspired by `ascii-magic.com`, applied over any 4K/8K image, looping 4K video, or procedural WGSL shader with **strict macOS + Windows 11 parity**:

1. **Core stylization passes**:
   - **ASCII character grid**: baked monospace glyph atlas + luminance/color ramp mapping (configurable cell size, ramp, foreground/background tint).
   - **Braille / LED matrix**: dot-matrix sub-cell luminance encoding.
   - **Halftone dots / CMYK drops**: rotated dot screens with ink/paper color controls.
   - **Dithering & retro palettes**: ordered Bayer (`2x2`, `4x4`, `8x8`), blue-noise, and palette quantization (`1-bit Mono`, `Game Boy`, `CGA`, `C64`, `PICO-8`, custom).
   - **Pixel art & Cross-hatch**: grid downsampling and directional hatch shading.
2. **Stackable post-processing passes**:
   - CRT curvature + scanlines, chromatic aberration, bloom, animated film grain, vignette, subtle glitch, gentle ambient drift.
3. **Architecture**: authored once in WGSL (`core/effects/`) and emitted identically through `pkg/shader` -> MSL 3.x (macOS) and `core/shader_hlsl.blood` -> HLSL SM 5.0 (Windows 11). Zero external DLLs.
4. **Deferred past `v1.0`**: audio reactivity (`CoreAudio`/`ScreenCaptureKit`/`WASAPI`) and desktop mouse-click forwarding.
