# Platforms, Shaders & FX Pipeline

## macOS 15+ (`host/native/macos/`, Apple Silicon `arm64`)

All macOS native files are split to `<= 350` LOC each and advertise `caps = 127` (all 7 `BP_CAP_*` bits).

- **Window**: borderless non-activating `BpWallpaperWindow` at `CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1`, `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents = YES`.
- **Video (`bp_mac_media.m`, `bp_mac_media_fx.m`)**: per-monitor `AVQueuePlayer` + `AVPlayerLooper` + `AVPlayerLayer` with optional Metal FX frame routing.
- **Shaders (`bp_mac_metal.m`, `bp_mac_metal_pso.m`)**: `CAMetalDisplayLink` + `CAMetalLayer`, `MTLMathModeSafe`, `maximumDrawableCount = 2`, configurable `render_scale` in `0.5..1.0` (default `0.75`), `MTLBinaryArchive` PSO cache under `~/Library/Caches/Bloodpaper/pso/`, offscreen Metal PNG via `MTLStorageModeShared`.
- **2D Parallax Scenes (`bp_mac_scene.m`)**: normal/additive compositing with `CGImageSourceCopyPropertiesAtIndex` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`) and cached `baseTexture` FX chaining.
- **Hardened WebView (`bp_mac_web.m`)**: non-persistent `WKWebsiteDataStore`, strong `webDelegate` on `BpMediaTarget`, exact `(scheme, host, port)` + `realpath` root containment.
- **Lifecycle & Pause Policy (`bp_mac_daemon.m`, `bp_mac_daemon_cmd.m`)**: hybrid event-driven pause (occlusion, Low Power Mode, sleep/wake, display hotplug) + 1 Hz fullscreen overlap check (`>= 95%` display area).
- **ABI v3 additions**: `bp_host_render_preview_rgba` (IOSurface 2-slot ring for `0 B/s` SSD 60fps preview), `bp_host_decode_scaled_rgba` (`CGImageSourceCreateThumbnailAtIndex` 1/8 DCT downscale), `bp_host_http_download` (`NSURLSession` streaming TLS 1.3 + CommonCrypto SHA-256), `bp_host_open_file_dialog` (`NSOpenPanel`), `bp_host_haptic_tick` (`NSHapticFeedbackManager`), daemon-hosted `NSStatusItem` tray.

## Windows 11 `22H2/24H2+` (`host/native/windows/`, `x86_64` only)

All Windows native files are split to `<= 350` LOC each, link only inbox Windows SDK libraries (zero external DLLs), and advertise `caps = 111` (all `BP_CAP_*` bits except macOS-specific `BP_CAP_DISPLAY_LINK`). Windows ARM64 and Windows 10 are outside maintained scope.

- **Supervisor & Desktop Embedding (`bp_win_dcomp.c`, `bp_win_daemon.c`)**: hidden top-level supervisor HWND handling `TaskbarCreated` for Explorer-restart resilience; dual-mode `24H2+` `Progman` (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED`) + pre-`24H2` `WorkerW` fallback; DirectComposition (`CreateTargetForHwnd` + `CreateSwapChainForComposition`) as the unified rendering path.
- **Shaders (`bp_win_d3d11.c`)**: D3D11 flip swapchain compiling HLSL SM 5.0 via inbox `d3dcompiler_47.dll`, on-disk DXBC cache (`%LOCALAPPDATA%\Bloodpaper\shader-cache\`), automatic D3D11 WARP fallback for headless CI offscreen renders. `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT` for `< 0.6%` CPU at 60fps.
- **Video & Images (`bp_win_media.c`, `bp_win_image.c`, `bp_win_image_backend.c`)**: `IMFMediaEngineEx` looping video -> D3D11 texture with resize reset; true `Fill`/`Fit`/`Stretch` and multi-monitor (`-1`) coverage.
- **2D Parallax Scenes (`bp_win_scene.c`)**: D3D11 layer compositor with WIC `GetSize` pre-decode caps (`SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB`).
- **Hardened WebView2 (`bp_win_web.c`)**: zero-external-DLL pure-C COM loader using `LoadLibraryExW` + inbox `EmbeddedBrowserWebView.dll`, dedicated STA thread, `GetFinalPathNameByHandleW` drive-letter root containment.
- **Pause Policy & Process Hygiene (`bp_win_query.c`, `bp_win_process.c`)**: ignores `QUNS_BUSY` and desktop shell classes; `terminate_pid` with self-kill protection and `QueryFullProcessImageNameW` checks.
- **ABI v3 additions**: `bp_host_render_preview_rgba` (persistent `ID3D11Device` + `D3D11_USAGE_STAGING` ring), `bp_host_decode_scaled_rgba` (`IWICBitmapScaler`), `bp_host_http_download` (`WinHTTP` streaming + BCrypt SHA-256), `bp_host_open_file_dialog` (`IFileOpenDialog`), daemon-hosted `Shell_NotifyIconW` tray. Paused daemon trims to `<= 18 MiB` via `IDXGIDevice3::Trim()`.

## Shader Pipeline (WGSL -> MSL / HLSL SM 5.0 via naga, ADR-0006)

All shader translation is performed by **naga** inside `crates/bp-core` and `crates/bp-importers`:

- **Input**: WGSL source (built-in shaders, community shaders, or converted ISF/Shadertoy imports).
- **Validation**: `naga::front::wgsl::parse_str` + `naga::valid::Validator` with `Capabilities::empty()` (minimal capability set).
- **macOS output**: `naga::back::msl::write_string` -> MSL 2.0+ compiled with `MTLMathModeSafe`. `Frame` (32 bytes) bound at `[[buffer(0)]]`, `Params` (16 bytes) bound at `[[buffer(1)]]`.
- **Windows output**: `naga::back::hlsl::Writer` with `ShaderModel::V5_0` -> HLSL SM 5.0. `cbuffer Frame : register(b0)` (32 bytes), `cbuffer Params : register(b1)` (16 bytes). Entry points `shader_vs` -> `vs_5_0`, `shader_fs` -> `ps_5_0`.

### Canonical `Frame` Uniform (32 bytes, ADR-0006)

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

Every shader (built-in, community, imported) exposes both:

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

- **ISF (`.fs`)**: Parses `/*{ ... }*/` JSON metadata (`INPUTS` with `float`/`bool`/`color`/`point2D` types), extracts `void main()` body, replaces `TIME`->`frame.time`, `RENDERSIZE`->`frame.resolution`, `isf_FragNormCoord`->normalized uv (with Y-flip), `gl_FragColor`->`frag_color`. ISF `INPUTS` become fields in a generated `Params` struct; `bool`/`event` map to `f32` (WGSL forbids `bool` in uniforms) with `>= 0.5` comparison at usage site; `color` maps to `vec4<f32>`. Top-level helper functions outside `void main()` are preserved. Single-pass only; image/audio inputs rejected. Validates output through naga with `Capabilities::empty()`.
- **Shadertoy (`mainImage`)**: Extracts `mainImage(out vec4 fragColor, in vec2 fragCoord)` body, replaces `iTime`->`frame.time`, `iResolution`->`frame.resolution`, `iFrame`->`u32(frame.time * 60.0)`, `iMouse`->`frame.pointer`. Applies Y-flip for bottom-left origin. Top-level helper functions outside `mainImage` are preserved. Rejects `iChannel*` texture inputs, `mainVR`/`mainCubemap`/`mainSound`. User-supplied local files only — ZERO bundled `CC BY-NC-SA` shaders.
- **GLSL -> WGSL transpiler**: Handles `float`/`int`/`bool`/`vec2/3/4`/`ivec2/3/4`/`mat2/3/4` types, constructors, function signatures (`float foo(vec2 p) {` -> `fn foo(p: vec2<f32>) -> f32 {`), `mod`->`((x) - (y) * floor((x) / (y)))` (parenthesized, 512 KiB output cap, skips comments), `atan(y,x)`->`atan2(y,x)`, variable declarations (`float x = 1.0` -> `var x: f32 = 1.0`), `const` declarations, and common built-ins (`mix`, `fract`, `floor`, `sin`, `cos`, `pow`, `sqrt`, `clamp`, `step`, `smoothstep`, `length`, `dot`, `cross`, `normalize`, etc.). UTF-8 safe (char-boundary-aware). Preserves newlines after `//` comments.
- **Strict budgets**: `<= 512 KiB` shader source, `<= 64` nesting depth, `<= 128` identifier length, `<= 16` ISF inputs, `<= 512 KiB` mod-expansion output.

### Retro Palette Importer (ADR-0004)

Parses custom palettes for the `Quantize` FX:

| Format | Extension | Description |
|---|---|---|
| Lospec | `.hex` | One `RRGGBB` hex color per line, `;` comments |
| GIMP | `.gpl` | `GIMP Palette` header + `R G B` rows + `Name:` metadata |
| JASC | `.pal` | `JASC-PAL` header + version + count + `R G B` rows |
| RIFF | `.pal` | Binary Microsoft RIFF palette (version `0x0300`) |

Output: compact `[u8; 3]` RGB tables, `2..=64` colors, `<= 64 KiB` file size cap.

## `shaders/community/` — 12 Curated Architectural WGSL Shaders

Museum-grade, calm Bauhaus/pastel architectural generative shaders. Zero neon cyberpunk noise. Every shader compiles cleanly through naga to BOTH MSL and HLSL SM 5.0 (verified by 15 Cargo tests in `bp-importers`).

| # | Shader | Theme | Technique |
|---|---|---|---|
| 01 | `monolith_beam.wgsl` | Twilight Slate | Vertical beam SDF, smoothstep falloff, coral accent |
| 02 | `limestone_silk.wgsl` | Limestone Braun | Layered sinusoidal strata, warm pastel mixing |
| 03 | `alpine_mist_layers.wgsl` | Morning Mist | Value noise fbm, 5-layer parallax drift |
| 04 | `blueprint_iso_grid.wgsl` | Blueprint Fog | Isometric projection, dual-axis grid lines |
| 05 | `celadon_dew_ripples.wgsl` | Celadon Sage | Radial ripple interference, exp falloff |
| 06 | `bauhaus_kinetic_planes.wgsl` | Bauhaus primary | Rotating rect/circle SDFs, primary palette |
| 07 | `swiss_horizon_dither.wgsl` | Swiss International | Bayer 4x4 ordered dithering, horizon bands |
| 08 | `travertine_caustics.wgsl` | Travertine | Domain-warped fbm, caustic ridge highlights |
| 09 | `mineral_strata.wgsl` | Mineral geological | 12-layer sedimentary bands, granular noise |
| 10 | `paper_grain_field.wgsl` | Paper texture | Multi-scale fiber noise, deckled edge darkening |
| 11 | `orbital_arc_sweep.wgsl` | Orbital mechanics | Elliptical orbit SDFs, sweeping arc trails |
| 12 | `smoked_slate_aurora.wgsl` | Smoked Slate | Vertical noise curtains, star field hash |

## ASCII Magic-Style GPU Effects Studio (ADR-0004, implemented in `bp-core`)

Stackable GPU post-processing over shaders, images, looping video, and 2D parallax scenes:

1. **Core stylization modes**: `none`, `ascii`, `halftone`, `bayer_dither`, `retro_quantize`.
2. **Retro palettes**: `original`, `1bit` (`mono`), `gameboy` (`gb`), `cga`, `pico8`, `c64`, custom (via `bp-importers` palette importer).
3. **Post-processing uniforms (64-byte `FxParams`)**: `density`, `scale`, `bayer_size`, `crt`, `chromatic`, `grain`, `color_mix`, `contrast`, RGB `tint`, live A/B split wipe.
4. **Single-source emission**: generated from `bp-core` for both MSL and HLSL SM 5.0 via naga. Zero external DLLs.

## Post-`v1.0` Scope

- Audio reactivity (`CoreAudio` / `ScreenCaptureKit` / `WASAPI`) and desktop mouse-click forwarding remain outside `v1.0`.
- `SceneScript`/QuickJS and proprietary 3D particles are out of scope.
