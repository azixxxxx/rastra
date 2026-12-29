# Platforms, Shaders & 98-FX Pipeline (`v2.4.2`)

## macOS 15+ (`host/native/macos/`, Apple Silicon `arm64`)

All macOS native files are split to `<= 350` LOC each and advertise `caps = 127` (all 7 `BP_CAP_*` bits).

- **Window**: borderless non-activating `BpWallpaperWindow` at `CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1`, `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents = YES`.
- **Video (`bp_mac_media.m`, `bp_mac_media_fx.m`)**: per-monitor `AVQueuePlayer` + `AVPlayerLooper` + `AVPlayerLayer` with optional Metal FX frame routing.
- **Shaders (`bp_mac_metal.m`, `bp_mac_metal_pso.m`)**: `CAMetalDisplayLink` + `CAMetalLayer`, `MTLMathModeSafe`, `maximumDrawableCount = 2`, configurable `render_scale` in `0.5..1.0` (**default `1.0`**), `MTLBinaryArchive` PSO cache under `~/Library/Caches/Rastra/pso/`, offscreen Metal PNG via `MTLStorageModeShared`.
- **2D Parallax Scenes (`bp_mac_scene.m`)**: normal/additive compositing with `CGImageSourceCopyPropertiesAtIndex` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`) and cached `baseTexture` FX chaining.
- **Hardened WebView (`bp_mac_web.m`)**: non-persistent `WKWebsiteDataStore`, strong `webDelegate` on `BpMediaTarget`, exact `(scheme, host, port)` + `realpath` root containment.
- **Lifecycle & Pause Policy (`bp_mac_daemon.m`, `bp_mac_daemon_cmd.m`, `bp_mac_daemon_v3.m`)**: hybrid event-driven pause (occlusion, Low Power Mode, sleep/wake, display hotplug) + 1 Hz fullscreen overlap check (`>= 95%` display area). Exposes `manual_paused` vs `paused` so Studio preview stays live while desktop wallpaper auto-pauses.
- **ABI v3 additions**: `bp_host_render_preview_rgba` (IOSurface 2-slot ring for `0 B/s` SSD 60fps preview), `bp_host_decode_scaled_rgba` (`CGImageSourceCreateThumbnailAtIndex` 1/8 DCT downscale), `bp_host_http_download` (`NSURLSession` streaming TLS 1.3 + CommonCrypto SHA-256), `bp_host_open_file_dialog` (`NSOpenPanel`), `bp_host_haptic_tick` (`NSHapticFeedbackManager`), daemon-hosted `NSStatusItem` tray.

## Windows 11 `22H2/24H2+` (`host/native/windows/`, `x86_64` only)

All Windows native files are split to `<= 350` LOC each, compile with `0` MSVC `/W3` warnings (`.warnings(false)` removed), link only inbox Windows SDK libraries (zero external DLLs), and advertise `caps = 111` (all `BP_CAP_*` bits except macOS-specific `BP_CAP_DISPLAY_LINK`). Windows ARM64 and Windows 10 are outside maintained scope.

- **Hybrid `STATIC_WARP_DCOMP` / `STATIC_DIB` & 10 `/DELAYLOAD` DLLs (`ADR-0012`, `ADR-0013`)**:
  - `crates/bp-app/build.rs` places 10 DLLs in MSVC `DelayImportDir`: `d3d11.dll`, `dxgi.dll`, `mfplat.dll`, `winhttp.dll`, `ws2_32.dll`, `bcrypt.dll`, `DWrite.dll`, `SHELL32.dll`, `oleaut32.dll`, and `dwmapi.dll`.
  - `bp_win_delay.c` guards delay-loaded calls with an SEH-safe System32-pinned probe.
  - On Windows 11 `24H2/26H2+` raised `Progman` (`WS_EX_NOREDIRECTIONBITMAP`), `bp_win_static_dcomp.c` presents static images & static FX via a single-present `D3D_DRIVER_TYPE_WARP` DirectComposition swapchain (100% DWM-visible, `0.20–0.84 MiB` settled `WSPriv`, `igc64=False`); classic `WorkerW` retains `bp_win_static.c` `STATIC_DIB` (`23.77 MiB` Commit, `0.176 MiB` `WSPriv`, `39` DLLs).
- **2s `ID3D11Device` Grace Reuse, Bounded Generation Rotation, Active-Shader RAM Diet & Image Cache (`bp_win_graphics.c`, `bp_win_loop.c`, `bp_win_image_cache.c`, `v2.4.2`)**:
  - `bp_win_graphics.c` (`346` LOC `<= 350`) keeps `ID3D11Device` warm across a `2s` grace window (`RASTRA_GRAPHICS_GRACE_MS=2000`, `22.0 ms` warm `aurora` switch vs `281.2 ms` cold), rotates generations after **`BP_GRAPHICS_MAX_REUSE = 48u`** acquisitions (`ADR-0013`) to eliminate Intel Arc DX11 UMD commit growth (`1,049.7 -> 223.4 MiB`, flat OLS across 120.43 min of Win11 stress soaks), and exposes `bp_win_device_trim()` alongside video-safe `bp_win_device_trim_dxgi()` (skipping `ClearState` for `IMFMediaEngineEx`).
  - `bp_win_loop.c` (`342` LOC) executes an active-shader RAM trim after a `5s` settle (`BP_WIN_ACTIVE_TRIM_SETTLE_US`) or `d3dcompiler_47.dll` unload (`bp_win_image_cache_trim` + `bp_win_device_trim` / `bp_win_device_trim_dxgi` + `bp_win_trim_working_set`), reducing Predator Win11 `2880×1800` Intel Xe active-shader RAM from **`152.7 MB` to `2.73–3.29 MB`** active and **`0.40–0.55 MB`** when auto-paused.
  - `bp_win_image_cache.c` trims decoded RGBA image buffers after `2s` idle and on mode switches away from `BP_MODE_IMAGE`.
- **Supervisor & Desktop Embedding (`bp_win_dcomp.c`, `bp_win_daemon.c`)**: hidden top-level supervisor HWND handling `TaskbarCreated` for Explorer-restart resilience; dual-mode `24H2+` `Progman` (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED`) + pre-`24H2` `WorkerW` fallback; DirectComposition (`CreateTargetForHwnd` + `CreateSwapChainForComposition`) for live shaders, FX, video, and 2D scenes.
- **Shaders & `D3DCompile /O1` (`bp_win_d3d11.c`, `bp_win_image.c`, `bp_ui_d3d11_preview.c`, `bp_ui_d3d11_compiler.c`)**: D3D11 flip swapchain compiling HLSL SM 5.0 via dynamically loaded `d3dcompiler_47.dll` (`LoadLibraryExW`, never static import) with `BP_UI_D3DCOMPILE_OPT_L1 = 0u` (`/O1`), on-disk DXBC cache (`%LOCALAPPDATA%\Rastra\shader-cache\`), automatic D3D11 WARP fallback for headless CI, `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`, and `v2.4.1` `compile_pending` preservation across target reallocation in `bp_d3d_pv_release_targets` (matching macOS `bp_ui_metal_preview.m` so cold 1st FX click renders immediately without a second click).
- **Video & Images (`bp_win_media.c`, `bp_win_image.c`, `bp_win_image_backend.c`)**: `IMFMediaEngineEx` looping video -> D3D11 texture with resize reset; true `Fill`/`Fit`/`Stretch` and multi-monitor (`-1`) coverage.
- **2D Parallax Scenes (`bp_win_scene.c`)**: D3D11 layer compositor with WIC `GetSize` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`).
- **Hardened WebView2 (`bp_win_web.c`)**: zero-external-DLL pure-C COM loader using `LoadLibraryExW` + inbox `EmbeddedBrowserWebView.dll`, dedicated STA thread, `GetFinalPathNameByHandleW` drive-letter root containment.
- **Maximized/Fullscreen Occlusion Auto-Pause & Process Hygiene (`bp_win_occlusion.c`, `bp_win_query.c`, `bp_win_process.c`, `v2.4.2`)**: `bp_win_occlusion.c` (`219` LOC `<= 350`) detects per-monitor maximized and fullscreen occlusion via a multi-window top-down Z-order scan (stopping at `SHELLDLL_DefView` so `Win+D` Show Desktop resumes cleanly), evaluating `mi.rcMonitor`, `mi.rcWork` (`>= 95%` overlap or `4px` edge fit), `IsZoomed`, and `DWMWA_EXTENDED_FRAME_BOUNDS` (filtering out cloaked, tool, transparent layered, shell/desktop, and unzoomed `RastraUiWindow` windows), triggered by 5 `SetWinEventHook` ranges (`50 ms`/`150 ms` debounce) plus a `1s` active polling fallback (`BP_WIN_ACTIVE_POLICY_US`); `bp_win_query.c` ignores `QUNS_BUSY` and desktop shell classes; `bp_win_process.c` implements `terminate_pid` with self-kill protection and `QueryFullProcessImageNameW` checks.
- **ABI v3 additions**: `bp_host_render_preview_rgba` (`ID3D11Device` + `D3D11_USAGE_STAGING` ring), `bp_host_decode_scaled_rgba` (`IWICBitmapScaler`), `bp_host_http_download` (`WinHTTP` streaming + BCrypt SHA-256), `bp_host_open_file_dialog` (`IFileOpenDialog`), daemon-hosted `Shell_NotifyIconW` tray.

## Shader Pipeline (WGSL -> MSL / HLSL SM 5.0 via `naga`, ADR-0006b .. ADR-0013)

All shader translation is performed by **`naga`** inside `crates/bp-core` and `crates/bp-importers`:

- **Input**: WGSL source (**95** curated built-in/community shaders, **98** active GPU FX = `29` single-mode legacy + `69` modular in `shaders/fx/`, or converted ISF/Shadertoy imports).
- **Validation**: `naga::front::wgsl::parse_str` + `naga::valid::Validator` with `Capabilities::empty()` (minimal capability set).
- **macOS output**: `naga::back::msl::write_string` -> MSL 2.0+ compiled with `MTLMathModeSafe` (`0` `xcrun metal -Wall -Werror` warnings across all 98 FX). `Frame` (32 bytes) bound at `[[buffer(0)]]`, `Params` (16 bytes) bound at `[[buffer(1)]]`.
- **Windows output**: `naga::back::hlsl::Writer` with `ShaderModel::V5_0` -> HLSL SM 5.0 compiled with `D3DCompile /O1` (`BP_UI_D3DCOMPILE_OPT_L1 = 0u`, `0` FXC warnings across all 98 FX). `cbuffer Frame : register(b0)` (32 bytes), `cbuffer Params : register(b1)` (16 bytes). Entry points `shader_vs` -> `vs_5_0`, `shader_fs` -> `ps_5_0`.
- **Size, compile speed & spill hygiene (`v2.4.0`, `ADR-0013`)**: single-mode legacy FX codegen + transitive WGSL helper pruning (`fx_pack::prune_wgsl_helpers`) cut Win11 cold FXC compile time from **`~10.6 s` to `~451–634 ms`** (`~30–213 ms` net FXC); zero local `array<...>` GPU stack-array spills across `shaders/fx/` and `transition.rs` (bitwise `tr_bayer8`); zero raw `pow(`/unsafe `smoothstep(`/`textureSample(`/`sin(dot(` hazards; `max_msl = 41,414 B` (`specimen`, avg `30,030 B`) and `max_hlsl = 37,610 B` (`specimen`, avg `26,370 B`, `<= 64,000 B`).

### Canonical `Frame` Uniform (32 bytes)

Matches `host/native/{macos,windows}/bp_*_internal.h` (`BpShaderFrame`) and `crates/bp-core/src/shader.rs`:

```wgsl
struct Frame {
    resolution: vec2<f32>,  // offset 0
    time: f32,              // offset 8
    dpr: f32,               // offset 12 (device pixel ratio)
    pointer: vec2<f32>,     // offset 16 (normalized pointer position)
    seed: f32,              // offset 24 (per-shader random seed)
    pad: f32,               // offset 28
};
@group(0) @binding(0) var<uniform> frame: Frame;
```

### Canonical `Params` Uniform (16 bytes)

```wgsl
struct Params {
    speed: f32,       // animation speed multiplier
    intensity: f32,   // effect intensity (0.0..2.5)
    scale: f32,       // zoom/scale factor (>= 0.25)
    hue_shift: f32,   // hue rotation (-1.0..1.0)
};
@group(0) @binding(1) var<uniform> params: Params;
```

### Canonical Entry Points

Every wallpaper shader exposes both:

```wgsl
@vertex
fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(frame.resolution, vec2<f32>(1.0, 1.0));
    let t = frame.time * max(params.speed, 0.0) + frame.seed;
    return vec4<f32>(shade(uv, t), 1.0);
}
```

The vertex entry point generates a fullscreen triangle (3 vertices, no vertex buffer). ISF/Shadertoy imports apply a Y-flip (`frame.resolution.y - pos.y`) to match their bottom-left origin convention.

### `crates/bp-importers/` — ISF & Shadertoy Converters

- **ISF (`.fs`)**: Parses `/*{ ... }*/` JSON metadata (`INPUTS` with `float`/`bool`/`color`/`point2D`), translates GLSL body to WGSL, validates through `naga` with `Capabilities::empty()`. Single-pass only; image/audio inputs rejected.
- **Shadertoy (`mainImage`)**: Translates `iTime`, `iResolution`, `iFrame`, `iMouse`, Y-flips origin, preserves helper functions, rejects `iChannel*`/`mainVR`/`mainCubemap`/`mainSound`. Local user files only — ZERO bundled `CC BY-NC-SA` shaders.
- **Strict budgets**: `<= 512 KiB` shader source, `<= 64` nesting depth, `<= 128` identifier length, `<= 16` ISF inputs, `<= 512 KiB` mod-expansion output.

### Retro Palette Importer (ADR-0004)

Parses custom palettes for palette-capable FX:

| Format | Extension | Description |
|---|---|---|
| Lospec | `.hex` | One `RRGGBB` hex color per line, `;` comments |
| GIMP | `.gpl` | `GIMP Palette` header + `R G B` rows + `Name:` metadata |
| JASC | `.pal` | `JASC-PAL` header + version + count + `R G B` rows |
| RIFF | `.pal` | Binary Microsoft RIFF palette (version `0x0300`) |

Output: compact `[u8; 3]` RGB tables, `2..=64` colors, `<= 64 KiB` file size cap.

## `shaders/community/` — 12 Curated Architectural WGSL Shaders

Part of the **95** curated shaders (`shader_catalog.rs`). Every `.wgsl` compiles cleanly through `naga` to BOTH MSL and HLSL SM 5.0 (verified by `16` Cargo tests in `crates/bp-importers/tests/community_shaders.rs`):

| # | Shader | Theme | Technique |
|---|---|---|---|
| 01 | `monolith_beam.wgsl` | Twilight Slate | Vertical beam SDF, smoothstep falloff, coral accent |
| 02 | `limestone_silk.wgsl` | Limestone Braun | Layered sinusoidal strata, warm pastel mixing |
| 03 | `alpine_mist_layers.wgsl` | Morning Mist | Value noise fbm, 5-layer parallax drift |
| 04 | `blueprint_iso_grid.wgsl` | Blueprint Fog | Isometric projection, dual-axis grid lines |
| 05 | `celadon_dew_ripples.wgsl` | Celadon Sage | Radial ripple interference, exp falloff |
| 06 | `bauhaus_kinetic_planes.wgsl` | Bauhaus primary | Rotating rect/circle SDFs, primary palette |
| 07 | `swiss_horizon_dither.wgsl` | Swiss International | Bayer 4×4 ordered dithering, horizon bands |
| 08 | `travertine_caustics.wgsl` | Travertine | Domain-warped fbm, caustic ridge highlights |
| 09 | `mineral_strata.wgsl` | Mineral geological | 12-layer sedimentary bands, granular noise |
| 10 | `paper_grain_field.wgsl` | Paper texture | Multi-scale fiber noise, deckled edge darkening |
| 11 | `orbital_arc_sweep.wgsl` | Orbital mechanics | Elliptical orbit SDFs, sweeping arc trails |
| 12 | `smoked_slate_aurora.wgsl` | Smoked Slate | Vertical noise curtains, star field hash |

## ASCII Magic-Style GPU Effects Studio (`v2.4.2`, ADR-0004 .. ADR-0013)

Stackable real-time GPU post-processing over shaders, images, looping video, and 2D parallax scenes:

1. **98 Active SOTA FX (`29` single-mode legacy incl. `6` LIVE + `69` modular modes in `shaders/fx/`; `ORIGINAL` = clean pass-through)**: organized into a `5×2` category matrix (`GRID | PRINT | GEO | GLASS | LIGHT` / `PAINT | GLITCH | WARP | LIVE | ALL`) with **`CLEAR` (`StudioFxId::Clean`) always pinned at slot 0 of every category page** (including the `2×4` `LIVE` grid) without changing `active_category` on clear; legacy `CMYK` tombstoned (`6 -> Halftone`).
2. **SOTA anti-blur craft & distinct `Living Scene` (`ADR-0013`, `v2.4.1`)**: 5-tap Catmull-Rom bicubic sampling (`fx_sample_bicubic`, `fx_dark_guard`, and 4-tap highlight-preserving `fx_sample_peak_cell` in `effects.rs` for legacy/LIVE FX + per-mode Catmull-Rom/dark-guard helpers in `shaders/fx/modes/*.wgsl`), 1px analytical AA, circular optical bokeh, and `<= 10`-tap budgets across all 98 active FX (`0` CRUSHED / `0` CLIPPED / `0` NEAR_NOOP on legacy & LIVE renders). In `v2.4.1`, `living_scene` (`mode == 25`) replaces water ripple evaluation with smooth 3D depth-guided camera sway parallax, focal breathing zoom, drifting volumetric mist, diagonal light wash, and ambient highlight shimmer (`MSL=30,857 B`, `HLSL=26,523 B`), cleanly distinct from `water_flow` (`mode == 26`, `MSL=25,022 B`, `HLSL=21,153 B`).
3. **Pruned FX pipeline (`fx_pack.rs`, `effects.rs`)**: LZ4-packed modular WGSL + single-mode legacy WGSL stitched with transitively pruned `fx_std` / `fx_post`, validated via `rastra fx-qa --all` (**`98/98 PASS`** on both macOS Metal and Windows 11 `D3DCompile /O1`, `0` warnings, `0` NaN, `87/87` static-invariant `mae_static = 0.0`).
4. **256-byte `FxParams` v2 uniform**: carries mode, density, scale, bayer size, palette, CRT, chromatic, grain, bloom, glitch, color mix, contrast, RGB tint, header `[ A/B ]` split wipe, Living Photo / Tier-2 depth parameters, and modular/legacy `param_a/b/c` sliders. `FxParams::from_v2` keeps all `LIVE` (`25..=30`) and always-animated legacy modes animating when the GUI sends `motion = 0.0`.
5. **Contextual retro palettes**: `ORIG`, `1-BIT`, `GB`, `CGA`, `PICO-8`, plus custom imported palettes, surfaced consistently for palette-capable effects (including inside `ALL`) and isolated from `LIVE`/`Particles` weather presets.
6. **Live animation & Studio preview parity (`v2.4.1`–`v2.4.2`)**: live built-in shaders continue animating when paired with static modular FX and during async FX compilation (16 ms wakeup while `preview_pending`); both `bp_ui_metal_preview.m` (`350` LOC) and `bp_ui_d3d11_preview.c` preserve `compile_pending` across target allocation so cold 1st-click FX selection renders immediately without a second click; Studio preview and GUI `TogglePause` are decoupled from read-only desktop auto-pause (`manual_paused` vs `daemon_auto_paused`).

## Out of Scope

- Audio reactivity (`CoreAudio` / `ScreenCaptureKit` / `WASAPI`) and desktop mouse-click forwarding.
- `SceneScript`/QuickJS and proprietary 3D particle systems.
