# Platforms, Shaders & 69-FX Pipeline (`v2.3.1`)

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

- **Hybrid `STATIC_DIB` & 10 `/DELAYLOAD` DLLs (`ADR-0012`)**:
  - `crates/bp-app/build.rs` places 10 DLLs in MSVC `DelayImportDir`: `d3d11.dll`, `dxgi.dll`, `mfplat.dll`, `winhttp.dll`, `ws2_32.dll`, `bcrypt.dll`, `DWrite.dll`, `SHELL32.dll`, `oleaut32.dll`, and `dwmapi.dll`.
  - `bp_win_delay.c` guards delay-loaded calls with an SEH-safe System32-pinned probe.
  - `bp_win_static.c` + `bp_win_dcomp.c` render static photo wallpapers (no active GPU FX) via exact-size 32-bit RB-swizzle GDI `STATIC_DIB`, releasing D3D11/DXGI/DirectComposition completely: `BASELINE_IDLE` `3.79 MiB` Commit (`1.83 MiB` `WSPriv`, `38` DLLs) and `INITIAL_STATIC_DIB` **`23.77 MiB` Commit** (`-88.8%` vs `v2.3.0`), **`0.176 MiB` `WorkingSetPrivate`**, `0.359 MiB` `WorkingSet64`, `39` DLLs (`igc64.dll`, `d3d11.dll`, `dxgi.dll`, `dcomp.dll`, `mfplat.dll`, `dwrite.dll`, `d3dcompiler_47.dll` all unloaded).
- **2s `ID3D11Device` Grace Reuse & Image Cache (`bp_win_graphics.c`, `bp_win_image_cache.c`)**:
  - `bp_win_graphics.c` keeps `ID3D11Device` warm for a `2s` grace window (`RASTRA_GRAPHICS_GRACE_MS=2000`) when transitioning to static DIB, accelerating warm `aurora` switches to **`22.0 ms`** (`12.8×` faster than `281.2 ms` without grace).
  - `bp_win_image_cache.c` trims decoded RGBA image buffers after `2s` idle.
- **Supervisor & Desktop Embedding (`bp_win_dcomp.c`, `bp_win_daemon.c`)**: hidden top-level supervisor HWND handling `TaskbarCreated` for Explorer-restart resilience; dual-mode `24H2+` `Progman` (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED`) + pre-`24H2` `WorkerW` fallback; DirectComposition (`CreateTargetForHwnd` + `CreateSwapChainForComposition`) for live shaders, FX, video, and 2D scenes.
- **Shaders & `D3DCompile /O1` (`bp_win_d3d11.c`, `bp_win_image.c`, `bp_ui_d3d11_compiler.c`)**: D3D11 flip swapchain compiling HLSL SM 5.0 via dynamically loaded `d3dcompiler_47.dll` (`LoadLibraryExW`, never static import) with `BP_UI_D3DCOMPILE_OPT_L1 = 0u` (`/O1`), on-disk DXBC cache (`%LOCALAPPDATA%\Rastra\shader-cache\`), automatic D3D11 WARP fallback for headless CI, and `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`.
- **Video & Images (`bp_win_media.c`, `bp_win_image.c`, `bp_win_image_backend.c`)**: `IMFMediaEngineEx` looping video -> D3D11 texture with resize reset; true `Fill`/`Fit`/`Stretch` and multi-monitor (`-1`) coverage.
- **2D Parallax Scenes (`bp_win_scene.c`)**: D3D11 layer compositor with WIC `GetSize` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`).
- **Hardened WebView2 (`bp_win_web.c`)**: zero-external-DLL pure-C COM loader using `LoadLibraryExW` + inbox `EmbeddedBrowserWebView.dll`, dedicated STA thread, `GetFinalPathNameByHandleW` drive-letter root containment.
- **Pause Policy & Process Hygiene (`bp_win_query.c`, `bp_win_process.c`)**: ignores `QUNS_BUSY` and desktop shell classes; `terminate_pid` with self-kill protection and `QueryFullProcessImageNameW` checks.
- **ABI v3 additions**: `bp_host_render_preview_rgba` (`ID3D11Device` + `D3D11_USAGE_STAGING` ring), `bp_host_decode_scaled_rgba` (`IWICBitmapScaler`), `bp_host_http_download` (`WinHTTP` streaming + BCrypt SHA-256), `bp_host_open_file_dialog` (`IFileOpenDialog`), daemon-hosted `Shell_NotifyIconW` tray.

## Shader Pipeline (WGSL -> MSL / HLSL SM 5.0 via `naga`, ADR-0006b .. ADR-0012)

All shader translation is performed by **`naga`** inside `crates/bp-core` and `crates/bp-importers`:

- **Input**: WGSL source (**95** curated built-in/community shaders, **69** modular GPU FX in `shaders/fx/`, or converted ISF/Shadertoy imports).
- **Validation**: `naga::front::wgsl::parse_str` + `naga::valid::Validator` with `Capabilities::empty()` (minimal capability set).
- **macOS output**: `naga::back::msl::write_string` -> MSL 2.0+ compiled with `MTLMathModeSafe`. `Frame` (32 bytes) bound at `[[buffer(0)]]`, `Params` (16 bytes) bound at `[[buffer(1)]]`.
- **Windows output**: `naga::back::hlsl::Writer` with `ShaderModel::V5_0` -> HLSL SM 5.0 compiled with `D3DCompile /O1` (`BP_UI_D3DCOMPILE_OPT_L1 = 0u`). `cbuffer Frame : register(b0)` (32 bytes), `cbuffer Params : register(b1)` (16 bytes). Entry points `shader_vs` -> `vs_5_0`, `shader_fs` -> `ps_5_0`.
- **Size & spill hygiene (`v2.3.1`)**: zero local `array<...>` GPU stack-array spills across `shaders/fx/` and `transition.rs` (bitwise `tr_bayer8`); tree-shaken modular WGSL stdlib keeps `max_msl` at **`39,524 B`** (`-37.8%` from `63,516 B`) and `max_hlsl` at **`35,466 B`** (`-38.8%` from `57,920 B`).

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

## ASCII Magic-Style GPU Effects Studio (`v2.3.1`, ADR-0004 .. ADR-0012)

Stackable real-time GPU post-processing over shaders, images, looping video, and 2D parallax scenes:

1. **93 Studio FX (`+ 6` Live FX = 99 total, including 69 modular modes in `shaders/fx/`)**: organized into a `5×2` category matrix (`GRID | PRINT | GEO | GLASS | LIGHT` / `PAINT | GLITCH | WARP | LIVE | ALL`); legacy `CMYK` tombstoned (`6 -> Halftone`).
2. **Modular FX pipeline (`fx_pack.rs`, `effects.rs`)**: LZ4-packed modular WGSL fragments stitched with tree-shaken `fx_std` / `fx_post`, validated via `fx-qa --all` (`69/69 PASS` on both macOS Metal and Windows 11 `D3DCompile /O1`, `0` warnings, `0` NaN, `0.0` `mae_static`).
3. **256-byte `FxParams` v2 uniform**: carries mode, density, scale, bayer size, palette, CRT, chromatic, grain, bloom, glitch, color mix, contrast, RGB tint, header `[ A/B ]` split wipe, Living Photo / Tier-2 depth parameters, and modular per-effect sliders.
4. **Contextual retro palettes**: `ORIG`, `1-BIT`, `GB`, `CGA`, `PICO-8`, plus custom imported palettes, surfaced only for palette-capable effects.
5. **Live animation & Studio preview parity**: live built-in shaders continue animating when paired with static modular FX and during async FX compilation; Studio preview pause state is decoupled from desktop auto-pause (`manual_paused` vs `paused`).

## Out of Scope

- Audio reactivity (`CoreAudio` / `ScreenCaptureKit` / `WASAPI`) and desktop mouse-click forwarding.
- `SceneScript`/QuickJS and proprietary 3D particle systems.
