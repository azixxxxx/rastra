# Architecture

## Cargo Workspace (ADR-0006, `v1.0.0` GA)

Bloodpaper is a **single Cargo workspace** compiling to **one release binary** (`bloodpaper` / `bloodpaper.exe`, `<= 5.5 MiB` target, `<= 10 MiB` ceiling) with a `daemon` subcommand and daemon-hosted system tray (`0.0 MiB` GUI when closed).

```text
bloodpaper (bp-app, entry binary)
  ├── bp-core     (.pkg/.tex parsers, scene/project JSON, naga WGSL->MSL/HLSL,
  │                ADR-0004 FX shader generator, transition shaders, IPC v1 schema)
  ├── bp-catalog  (4K/8K open content platform, license whitelist, 2 GiB LRU cache)
  ├── bp-importers (ISF/Shadertoy -> WGSL converters, retro palette importer)
  ├── bp-host     (build.rs compiles host/native/* via cc; safe FFI over bp_host.h ABI v3)
  ├── bp-ui       (clay.h layout engine, gui_motion 120Hz springs, 5 themes)
  └── native: host/native/{macos,windows,ui}/* (C23/ObjC, <= 350 LOC per file)
```

Legacy Blood `v0.0.19` baseline is permanently archived on git tag `v1.0.0-blood-rc1` (`4603e53`).

## Process Model (ADR-0005, retained)

- One persistent per-session daemon (`bloodpaper daemon`) owns all monitors, pause policies, renderers, and FX pipelines. Both the floating Control Center GUI and CLI act as thin `bp-ipc v1` clients.
- `play --daemon` and GUI Apply spawn the daemon only when its Unix socket / Named Pipe is unavailable, wait up to 2 seconds for readiness, then send `apply`.
- Normal `stop` sends IPC only. `stop --force` validates the canonical executable path and process start time before sending a signal.
- Closing the GUI releases its process memory immediately while wallpapers keep running in the daemon.

```mermaid
flowchart LR
  GUI["Control Center (clay.h, 0px Bauhaus, on-demand)"] -- "JSON-lines IPC v1" --> D
  CLI["CLI bloodpaper"] -- "JSON-lines IPC v1" --> D
  D["bloodpaper daemon (1 per session, all monitors)"] --> P["Event-driven Policy (occlusion, power, fullscreen, sleep)"]
  D --> R["Per-monitor Renderers (Shader / Video / Web / Scene / Image) + FX Post-Pass"]
  R --> M["macOS: CAMetalDisplayLink, AVQueuePlayer, Metal FX/Scene, WKWebView"]
  R --> W["Win11: DirectComposition + D3D11, IMFMediaEngineEx, HLSL FX/Scene, WebView2"]
  A["Autostart (LaunchAgent / HKCU Run)"] --> D
```

## File Map (`v1.0.0` GA, ADR-0006)

### `crates/bp-core/` — Core parsers, FX, naga shader pipeline

- `.pkg` zero-copy index parser + traversal-safe extractor (`PKGV0001`/`PKGV0002`)
- `.tex` parser with direct `BC1/BC2/BC3` compressed GPU pass-through (`256 MiB` preflight cap)
- `project.json`/`scene.json` tolerant parsers (`256 MiB` cap), `WallpaperConfig` with persisted `FxConfig`
- `bp-ipc` v1 NDJSON schema & validation
- **naga WGSL -> MSL & HLSL SM 5.0** translation pipeline
- ADR-0004 FX shader generator: single-pass fused `Source + FX`, `ASCII`, `2x4 Braille/LED`, `Halftone`, `4-angle CMYK`, `Bayer 2/4/8`, `64x64 Blue-Noise`, `Quantize` + `C64`/custom, `CRT`, `Chromatic`, `Dual-Kawase Bloom`, `Glitch`, `Grain`, `A/B Split`
- `transition` shader generator (`350ms` dew/wipe/bayer)

### `crates/bp-catalog/` — Open 4K/8K content platform

- Legally-clean `MITNC-1.0` catalog (whitelist `US-PD`/`CC0-1.0`/`CC-BY-4.0`/`MIT`; strict rejection of `CC-BY-SA`/`CC BY-NC-SA`)
- NASA SVS/JWST/Hubble, AIC IIIF (`50k+ CC0`), The Met Open Access (`400k+ CC0`), Wikimedia Featured
- macOS Apple Aerials (`entries.json`) scanner, Steam Workshop `431960` scanner
- Open community JSON pack taps (`bloodpaper-pack.json`), optional BYOK (`Pixabay`, opt-in `Wallhaven`)
- `2 GiB` LRU disk cache with streaming `SHA-256`

### `crates/bp-importers/` — Importers (this branch)

- **ISF (`.fs`) -> WGSL converter**: parses `/*{ ... }*/` JSON metadata (`INPUTS`, `float`/`bool`/`color`/`point2D`), translates GLSL fragment body to WGSL targeting the standard `Frame` uniform. Validates every output through `naga::front::wgsl::parse_str`.
- **Shadertoy (`mainImage`) -> WGSL converter**: translates `iTime`, `iResolution`, `iFrame`, `iMouse`, `vec2/3/4`, `mat2/3/4`, `mod`, `atan(y,x)` for user-supplied local `.glsl`/paste files. ZERO bundled `CC BY-NC-SA` shaders.
- **Retro Palette Importer** (ADR-0004): parses `.hex` (Lospec), `.gpl` (GIMP), `.pal` (JASC/RIFF) into compact `[u8; 3]` RGB tables for `Quantize` FX. Strict `<= 64 KiB` cap, `2..=64` colors.
- **Strict input budgets**: `<= 512 KiB` shader source cap, recursion/loop safety (`MAX_NESTING_DEPTH = 64`), zero swallowed errors.
- `#![forbid(unsafe_code)]`, minimal deps (`naga` + `serde_json` only).

### `crates/bp-host/` — Native FFI wrapper

- `build.rs` using `cc` crate compiling `host/native/macos/*.m` and `host/native/windows/*.c` (`<= 350` LOC per file)
- Safe Rust FFI over `host/native/bp_host.h` (ABI v3 additive functions)

### `crates/bp-ui/` — clay.h UI engine

- **`clay.h`** (C99 single-header, `< 256 KiB` static arena, zero `malloc`) layout engine
- `gui_motion` (`120Hz` critically-damped Bauhaus springs, `180ms` theme crossfade, on-canvas `A/B Split`, magnetic detents, Drag-and-Drop drafting overlay)
- Thin unified native GPU presenter `host/native/ui/{bp_ui_metal.m, bp_ui_d3d11.c}` (`2x BGRA8` swapchain, `1/4`-res Kawase blur, `64x64` blue-noise grain, `1024x1024` `R8` glyph atlas)

### `crates/bp-app/` — Single release binary

- `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`
- `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` on Windows 11

### `shaders/community/` — 12 Curated Architectural WGSL Shaders (this branch)

Museum-grade, calm Bauhaus/pastel architectural generative shaders matching the 5 themes. Every `.wgsl` compiles cleanly through naga to BOTH MSL and HLSL SM 5.0 (verified by Cargo tests in `bp-importers`).

| Shader | Theme | Description |
|---|---|---|
| `monolith_beam.wgsl` | Twilight Slate | Monolithic vertical light beam, coral accent edge |
| `limestone_silk.wgsl` | Limestone Braun | Flowing silk-like limestone waves, ochre hairline |
| `alpine_mist_layers.wgsl` | Morning Mist | Layered alpine mist with parallax drift |
| `blueprint_iso_grid.wgsl` | Blueprint Fog | Isometric drafting grid, cobalt lines |
| `celadon_dew_ripples.wgsl` | Celadon Sage | Concentric dew ripples, brass accent ring |
| `bauhaus_kinetic_planes.wgsl` | Bauhaus primary | Kinetic geometric planes in primary colors |
| `swiss_horizon_dither.wgsl` | Swiss International | Horizon bands with Bayer 4x4 dithering |
| `travertine_caustics.wgsl` | Travertine | Domain-warped caustic light over stone |
| `mineral_strata.wgsl` | Mineral geological | Horizontal sedimentary strata layers |
| `paper_grain_field.wgsl` | Paper texture | Multi-scale paper fiber grain field |
| `orbital_arc_sweep.wgsl` | Orbital mechanics | Sweeping orbital arcs with light trails |
| `smoked_slate_aurora.wgsl` | Smoked Slate | Soft aurora curtains over dark slate |

### `host/native/` — Native OS/GPU layer (retained from Blood baseline)

All C/ObjC lives ONLY in `host/native/` (including `host/native/ui/`). Every `.m`/`.c` file `<= 350` LOC. ABI changes to `host/native/bp_host.h` require an ADR and Gemini Neon review.

- **macOS** (`host/native/macos/*.m`): `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `CAMetalDisplayLink`, `AVQueuePlayer`/`AVPlayerLooper`, Metal FX & scene compositor, hardened `WKWebView`, `NSStatusItem` tray, `NSOpenPanel`, `NSHapticFeedbackManager`.
- **Windows 11** (`host/native/windows/*.c`): supervisor HWND + `TaskbarCreated`, DirectComposition + D3D11 flip swapchain, `IMFMediaEngineEx`, HLSL SM 5.0 via `d3dcompiler_47.dll`, Named Pipe IPC, zero-DLL WebView2, `Shell_NotifyIconW` tray, `IFileOpenDialog`.
- **ABI v3 additions** (`host/native/bp_host.h`): `bp_host_render_preview_rgba` (zero-disk-I/O 60fps preview ring), `bp_host_decode_scaled_rgba` (hardware 1/8 DCT downscale), `bp_host_http_download` (streaming inbox OS TLS 1.3 + SHA-256), `bp_host_open_file_dialog`, `bp_host_haptic_tick`, `bp_host_prefers_reduced_motion`.

### Scripts & CI

- `scripts/`: build wrappers, packaging scripts, smoke tests.
- `.github/workflows/`: `ci.yml` (G0-G4 across macOS arm64 & `windows-2025`), `release.yml` (tag/dispatch builds, verified unified `SHA256SUMS.txt`, GitHub Releases).
- `packaging/`: Homebrew Cask, WinGet 1.6.0, and Scoop release manifest templates.
