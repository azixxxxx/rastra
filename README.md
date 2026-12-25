<img src="assets/icon.svg" width="64" height="64" alt="">

# Bloodpaper

Source-available (**MITNC-1.0**), lightweight live wallpaper engine written in **Rust** (`core` + `catalog` + `importers` + `host` + `ui` + `app`, `naga` WGSL -> MSL/HLSL) + **`clay.h`** (0px Bauhaus Morning-Dew Liquid Glass UI) + native C23/ObjC (`host/native/*`), with feature parity across **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

Legacy Blood `v0.0.19` baseline is permanently archived on git tag `v1.0.0-blood-rc1`. Windows ARM64 and Intel Mac are outside the maintained scope (community forks and PRs are welcome). Proprietary `SceneScript`/QuickJS, audio reactivity, and desktop click forwarding are out of scope for `v1.0`.

## Architecture (`v1.0.0` GA, ADR-0006)

```text
bloodpaper/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot
├── LICENSE                   # MITNC-1.0 (LicenseRef-MITNC-1.0)
├── Cargo.toml                # Rust workspace manifest
├── crates/
│   ├── bp-core/              # .pkg/.tex parsers, scene/project JSON, naga WGSL->MSL/HLSL, FX generator, IPC v1
│   ├── bp-catalog/           # 4K/8K open content platform, license whitelist, 2 GiB LRU cache
│   ├── bp-importers/         # ISF/Shadertoy -> WGSL converters, retro palette importer
│   ├── bp-host/              # build.rs (cc) + safe FFI over host/native/bp_host.h (ABI v3)
│   ├── bp-ui/                # clay.h layout engine, gui_motion 120Hz springs, 5 themes
│   └── bp-app/               # Single release binary (bloodpaper / bloodpaper.exe)
├── shaders/
│   ├── *.wgsl                # 16+ built-in architectural WGSL shaders
│   └── community/*.wgsl      # 12 curated community architectural WGSL shaders
├── host/native/              # C23/ObjC native OS/GPU layer (<= 350 LOC/file)
│   ├── bp_host.h             # ABI v3 header
│   ├── macos/*.m             # Metal, AVFoundation, WKWebView, NSStatusItem
│   ├── windows/*.c           # D3D11, DirectComposition, MediaFoundation, WebView2
│   └── ui/                   # clay.h presenters (bp_ui_metal.m, bp_ui_d3d11.c)
├── docs/                     # Design system, wiki, and ADRs (0001..0007)
├── packaging/                # Homebrew Cask, WinGet 1.6.0, and Scoop manifests
├── scripts/                  # Build, package, and smoke-test scripts
└── .github/workflows/        # ci.yml (G0-G4) and release.yml
```

## Features in `v1.0.0` GA

- **Rust core (`crates/bp-core`)** — zero `unsafe`, fully unit-tested:
  - `.pkg` (`PKGV0001`/`PKGV0002`) zero-copy index parser, lookup, builder, and traversal-safe extractor.
  - `.tex` parser with direct `BC1/BC2/BC3` compressed GPU pass-through and `256 MiB` preflight memory budget.
  - Tolerant `project.json` and `scene.json` parsers (`256 MiB` cap), Steam Workshop (`431960`) scanner, `WallpaperConfig` with persisted `FxConfig`, and the `bp-ipc v1` NDJSON schema.
  - **naga WGSL -> MSL & HLSL SM 5.0** translation pipeline for all shaders.
- **Importers (`crates/bp-importers`)** — `#![forbid(unsafe_code)]`, minimal deps (`naga` + `serde_json`):
  - **ISF (`.fs`) -> WGSL**: parses `/*{ ... }*/` JSON metadata (`INPUTS`, `float`/`bool`/`color`/`point2D`), translates GLSL fragment to WGSL targeting the standard `Frame` uniform. Validates every output through naga.
  - **Shadertoy (`mainImage`) -> WGSL**: translates `iTime`, `iResolution`, `iFrame`, `iMouse`, `vec2/3/4`, `mat2/3/4`, `mod`, `atan(y,x)` for user-supplied local `.glsl`/paste files. ZERO bundled `CC BY-NC-SA` shaders.
  - **Retro Palette Importer**: parses `.hex` (Lospec), `.gpl` (GIMP), `.pal` (JASC/RIFF) into `[u8; 3]` RGB tables for `Quantize` FX. `2..=64` colors, `<= 64 KiB` cap.
  - Strict budgets: `<= 512 KiB` shader source, recursion/loop safety, zero swallowed errors, 76 tests.
- **Real-time ASCII Magic GPU Effects Studio (ADR-0004)**:
  - Stackable GPU post-processing over shaders, images, looping video, and 2D parallax scenes on both Metal and D3D11.
  - Core stylization modes: `none`, `ascii`, `halftone`, `bayer_dither`, `retro_quantize`.
  - Retro palettes: `original`, `1bit` (`mono`), `gameboy` (`gb`), `cga`, `pico8`, `c64`, custom (via palette importer).
  - Post-processing: `density`, `scale`, `crt`, `chromatic`, `grain`, `color_mix`, `contrast`, RGB tint, live A/B split wipe.
- **12 Curated Community WGSL Shaders (`shaders/community/`)** — museum-grade, calm Bauhaus/pastel architectural generative shaders matching the 5 themes. Every shader compiles cleanly through naga to BOTH MSL and HLSL SM 5.0 (verified by Cargo tests):
  `monolith_beam`, `limestone_silk`, `alpine_mist_layers`, `blueprint_iso_grid`, `celadon_dew_ripples`, `bauhaus_kinetic_planes`, `swiss_horizon_dither`, `travertine_caustics`, `mineral_strata`, `paper_grain_field`, `orbital_arc_sweep`, `smoked_slate_aurora`.
- **Floating Studio Control Center (`crates/bp-ui` + `clay.h`)**:
  - Sharp `0px` Bauhaus geometry with morning-dew liquid glass (`docs/DESIGN.md`) and 5 switchable themes: `01 TWILIGHT SLATE`, `02 MORNING MIST`, `03 LIMESTONE BRAUN`, `04 BLUEPRINT FOG`, `05 CELADON SAGE` (plus `AUTO ADAPT TO WALLPAPER`).
  - Three floating views: **STUDIO** (live preview canvas, Swiss index, FX slab), **LIBRARY** (4-column masonry wall with filters, search, import), **DISPLAYS** (monitor topology, target/fit/render-scale/FPS/pause toggles, theme switcher).
  - `120Hz` critically-damped `gui_motion` springs, `180ms` theme crossfade, magnetic detents, Drag-and-Drop drafting overlay.
  - `<= 45 MiB` live `@2x`, `0.0 MiB` when closed (daemon-hosted tray).
- **Native Hosts (`crates/bp-host` + `host/native/`, `BP_HOST_ABI_VERSION == 3`)**:
  - **macOS 15+ `arm64`**: persistent daemon, `flock` + `0600` Unix socket IPC (`LOCAL_PEERCRED`), `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `AVQueuePlayer`/`AVPlayerLooper` video, `CAMetalDisplayLink` shaders, Metal FX & scene compositor, hardened `WKWebView`, `NSStatusItem` tray, `NSOpenPanel`, `NSHapticFeedbackManager`.
  - **Windows 11 `x86_64`**: supervisor HWND + `TaskbarCreated` resilience, dual-mode `24H2+` `Progman` / pre-`24H2` `WorkerW`, DirectComposition + D3D11 flip swapchain, `IMFMediaEngineEx` looping video, HLSL SM 5.0 via `d3dcompiler_47.dll` with DXBC disk cache, Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + user-SID DACL), zero-DLL WebView2, `Shell_NotifyIconW` tray, `IFileOpenDialog`.
  - **ABI v3 additions**: `bp_host_render_preview_rgba` (zero-disk-I/O 60fps preview ring), `bp_host_decode_scaled_rgba` (hardware 1/8 DCT downscale), `bp_host_http_download` (streaming TLS 1.3 + SHA-256), `bp_host_open_file_dialog`, `bp_host_haptic_tick`, `bp_host_prefers_reduced_motion`.
- **Curated Open 4K/8K Catalog (`crates/bp-catalog`)**:
  - Legally-clean `MITNC-1.0` catalog (whitelist `US-PD`/`CC0-1.0`/`CC-BY-4.0`/`MIT`; zero `CC BY-NC-SA`/`CC-BY-SA`).
  - NASA SVS/JWST/Hubble, AIC IIIF (`50k+ CC0`), The Met Open Access (`400k+ CC0`), Wikimedia Featured, macOS Apple Aerials, Steam Workshop `431960` scanner.
  - `2 GiB` LRU disk cache with streaming `SHA-256`.

## Performance Budgets (G5, ADR-0006)

Detailed breakdowns and gate definitions live in [docs/wiki/performance-and-qa.md](docs/wiki/performance-and-qa.md).

| Metric | Budget |
|---|---:|
| Binary size | `<= 5.5 MiB` (ceiling `<= 10 MiB`) |
| GUI closed | `0.0 MiB` |
| GUI live (`1280x760@2x`) | `<= 45 MiB` Mac / `<= 35 MiB` Win |
| Daemon RSS (`aurora`, `render_scale=0.75`) | `<= 28 MiB` Mac / `<= 35 MiB` Win |
| Daemon peak | `<= 45 MiB` |
| Static wallpaper | `0.00%` CPU / `0.00%` GPU |
| Active `60 fps` CPU | Mac `< 2.0%` / Win `< 0.6%` |
| Warm shader switch | `< 5 ms` |
| Cold GUI start to Frame 1 | `< 100 ms` |
| Preview SSD writes | `0 B/s` |

## Install & Verification (Open Distribution Only)

Bloodpaper ships exclusively through open channels without Mac App Store or paid code-signing certificates.

- **GitHub Releases**: download `.dmg` / `.tar.gz` (macOS `arm64`), `.zip` (Windows 11 `x64`), and unified `SHA256SUMS.txt`.
- **Package-manager release manifest templates**:
  - **Homebrew Cask (macOS)**: `packaging/homebrew/bloodpaper.rb`
  - **WinGet 1.6.0 (Windows 11)**: `packaging/winget/`
  - **Scoop (Windows 11)**: `packaging/scoop/bloodpaper.json`

Verify checksums before launching:

```sh
shasum -a 256 -c SHA256SUMS.txt   # macOS
sha256sum -c SHA256SUMS.txt       # Linux
```

```powershell
Get-FileHash .\bloodpaper-*-windows-x64.zip -Algorithm SHA256
```

- **macOS (ad-hoc signed, not notarized)**: if Gatekeeper blocks the downloaded app, clear quarantine after verifying `SHA256SUMS.txt`:
  ```sh
  xattr -dr com.apple.quarantine /Applications/Bloodpaper.app
  ```
- **Windows 11 (unsigned)**: verify the ZIP SHA-256 against `SHA256SUMS.txt` before proceeding past Microsoft Defender SmartScreen.

## Build From Source

### Prerequisites

- Rust `1.95.0+` (`rustup` recommended)
- macOS 15+ Apple Silicon: system Clang + Metal SDK
- Windows 11 `22H2/24H2+` `x86_64`: MSVC Build Tools + Windows 10/11 SDK

### Build & Test

```sh
cargo check --workspace --all-targets          # G0: type/borrow check
cargo test --workspace                          # G1: all unit & golden tests
cargo clippy --workspace --all-targets -- -D warnings  # G2: zero-warning lint
cargo build --release -p bp-app                 # G3/G4: release binary
```

### Importers Crate (standalone)

```sh
cd crates/bp-importers
cargo check --all-targets
cargo test                                       # 76 tests: 61 unit + 15 shader compilation
cargo clippy --all-targets -- -D warnings
```

## CLI Usage

```sh
bloodpaper [gui] [--headless-render <out.png> --frames N]
bloodpaper --version | help
bloodpaper shaders                                 # List all built-in + community shaders
bloodpaper monitors                                # List detected displays
bloodpaper doctor                                  # Print host capabilities & environment
bloodpaper scan [dir]                              # Scan Steam Workshop (431960) or a custom folder
bloodpaper catalog [--json]                        # Show curated open 4K/8K catalog
bloodpaper import <dir>                            # Add a local directory to catalog roots
bloodpaper import-shader <file.fs|file.glsl>       # Convert ISF/Shadertoy -> WGSL
bloodpaper import-palette <file.hex|file.gpl|file.pal>  # Import retro palette
bloodpaper inspect <file.pkg|.tex|project.json|scene.json|dir>
bloodpaper unpack <file.pkg> <out_dir> [--decode-tex]
bloodpaper play <target> [--fx <mode>] [--monitor N|all] [--display ID|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--duration SEC] [--daemon] [--socket <path>]
bloodpaper set|update-params [target] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-palette P] [--socket <path>]
bloodpaper apply <target> [--fx <mode>] [--socket <path>]
bloodpaper daemon [--foreground] [--socket <path>] [--duration SEC]
bloodpaper status [--socket <path>]
bloodpaper metrics [--socket <path>]
bloodpaper pause on|off [--socket <path>]
bloodpaper stop [--force] [--socket <path>]
bloodpaper autostart enable|disable|status         # User-level LaunchAgent / HKCU Run
bloodpaper smoke-render <shader-id|image|scene.json|.pkg> <out.png> [--width W] [--height H] [--time T] [--fx <mode>] [--cpu]
```

> Default `render_scale` is `0.75`.

## Documentation

See [docs/wiki/README.md](docs/wiki/README.md), [docs/DESIGN.md](docs/DESIGN.md), and [docs/adr/](docs/adr/).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`, source-available MIT-style terms excluding Anthropic, PBC). Upstream dependencies retain their original licenses.
