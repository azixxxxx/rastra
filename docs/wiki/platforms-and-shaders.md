# Platforms & Shader Pipeline

## macOS (`host/native/macos/`, arm64, macOS 15+)

### Current (`bp_macos.m`, 853L)
- Window: borderless non-activating `BpWallpaperWindow` at `CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1`, `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents = YES`.
- Media: `AVQueuePlayer` + `AVPlayerLooper` + `AVPlayerLayer` (video), `CAMetalLayer` compiling MSL with `MTLMathModeSafe` (shaders), `WKWebView` with `wallpaperPropertyListener` (web), `CALayer` `CGImageRef` (image).
- Offscreen Metal PNG render works via `MTLStorageModeShared` (**locked by `ADR-0004`**: macOS 15+ Apple Silicon `arm64` only, no Intel Mac support).

### Verified Defects & `v0.2` Target Architecture
- **M1 (fixed in `v0.1.1`)**: shader playback caches battery and per-screen fullscreen state, refreshing policy at most once per second instead of every 60 Hz frame. Notification-driven hybrid policy remains later work.
- **M2 (fixed in `v0.1.1`)**: fullscreen detection intersects `kCGWindowBounds` with `CGDisplayBounds(display_id)` and requires at least 95% display-area coverage.
- **M3 (P1)**: replace `NSTimer` + default triple buffering with **`CAMetalDisplayLink`**, `maximumDrawableCount = 2`, configurable `render_scale` (`0.5`/`0.75`/`1.0`), and **`MTLBinaryArchive`** PSO disk cache (`~/Library/Caches/Bloodpaper/pso/`). Wrap per-frame render in `@autoreleasepool`.
- **M4 (P1)**: subscribe to `NSApplicationDidChangeScreenParametersNotification` and update `drawableSize` / window frames dynamically on display hotplug/scale changes.
- **M5 (video multi-monitor)**: keep **1 `AVQueuePlayer` + `AVPlayerLooper` per monitor** (sharing only `AVURLAsset` if desired). Sharing one `AVPlayer` across multiple `AVPlayerLayer`s causes VideoToolbox drops and breaks per-monitor fullscreen pause.
- **M6 (fixed in `v0.1.1`)**: web props are validated and reserialized with `NSJSONSerialization`, then escaped before `JSON.parse`; a 1 Hz policy timer drives `wallpaperPropertyListener.setPaused` and window visibility for `pause_fs` / `pause_bat`.
- **M8/M9 (P2)**: split `is_on_battery` from `low_power` (matches `core.should_pause`); preserve or reject empty args in `spawn_detached`.

## Windows 11 (`host/native/windows/`, `x86_64` only, experimental)

Locked by `ADR-0004`: **Windows 11 `22H2/24H2+` `x86_64` only** (no Windows 10, no Windows ARM64 - community forks/PRs welcome).
**Not yet compiled or tested on real Windows 11 hardware** (macOS verified Blood-side LLVM IR emission only: 128 shards). See [ADR-0002](../adr/0002-windows-directcomposition-and-media-engine.md).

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
- **Windows (`core/shader_hlsl.blood`, planned v0.3, see [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md))**:
  - Current `v0.1.0` falls back to a **single static CPU frame** (`1280x720 @ t=1.5s`) and fails on custom `.wgsl` files (`app/main.blood` does not handle `-100` there). Fix README honesty until `v0.3` ships.
  - Planned emitter (~500-900 LOC): validate with `shader.load_source` + `sh.msl()`, emit **HLSL SM 5.0** from `sh.prog` AST with explicit **`: packoffset(cK.x|y|z|w)`** from `sh.schema.params[i].offset` so `shader.pack_params` matches byte-for-byte.
  - Compile via inbox `d3dcompiler_47.dll` and cache DXBC blobs on disk by `sh.key` (`%LOCALAPPDATA%\Bloodpaper\shader-cache\`).
  - Required tests: golden tests for `pack_params` alignment, negative `fmod`/`mod`, matrix row/column-major order, UV Y-flip, and an **AST canary test** pinning `sh.prog` shape to Blood `0.0.19`.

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
