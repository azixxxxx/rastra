<img src="assets/icon.svg" width="64" height="64" alt="">

# Bloodpaper

Source-available (**MITNC-1.0**), lightweight live wallpaper engine written in **Blood** (`v0.0.19`, `anomalyco/blood`), with feature parity across **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

Windows ARM64 and Intel Mac are outside the maintained scope (community forks and PRs are welcome). Proprietary `SceneScript`/QuickJS, audio reactivity, and desktop click forwarding are out of scope for `v1.0`.

## Features in `v1.0.0-rc1`

- **Pure-Blood core (`bloodpaper.core`)** — zero FFI, unit-tested:
  - `.pkg` (`PKGV0001` / `PKGV0002`) zero-copy index parser, lookup, builder, and traversal-safe extractor.
  - `.tex` (`TEXV0005` / `TEXI0001` / `TEXB0001..0004`) parser with `lz4` decompression, `RGBA8888`, `RG88`, `R8`, `DXT1`, `DXT3`, `DXT5` decoders, embedded image / MP4 detection, and 256 MiB preflight memory budget.
  - Tolerant `project.json` and `scene.json` parsers, Steam Workshop (`431960` via `libraryfolders.vdf`) & local folder scanner, `WallpaperConfig` JSON with stable `display_id` migration, pause policy, and the `bp-ipc v1` NDJSON schema.
  - All 12 built-in curated WGSL shaders from `pkg/shader` (`aurora`, `chromatic_glass`, `dithering`, `god_rays`, `grain_gradient`, `halftone`, `liquid_metal`, `mesh_gradient`, `noise_warp`, `plasma`, `starfield`, `voronoi`) compiled to MSL 3.x (macOS) and HLSL SM 5.0 (`core/shader_hlsl.blood`, Windows 11).
- **Real-time ASCII Magic GPU Effects Studio (`core/effects.blood`)**:
  - Stackable GPU post-processing over shaders, images, looping video, and 2D parallax scenes on both Metal and D3D11.
  - Core stylization modes: `none`, `ascii`, `halftone`, `bayer_dither` (`dither`), and `retro_quantize` (`quantize`).
  - Retro palettes: `original`, `1bit` (`mono`), `gameboy` (`gb`), `cga`, and `pico8`.
  - Post-processing controls: `density`, `scale`, `bayer_size`, `crt`, `chromatic`, `grain`, `color_mix`, `contrast`, RGB tint, and live A/B split wipe (`split_enabled` / `split_pos`).
- **2D Parallax Scenes (`core/scene.blood`, `bp_mac_scene.m`, `bp_win_scene.c`)**:
  - Parses Wallpaper Engine `.pkg` archives and loose `scene.json` / `.bp-scene.json` v1 bundles with `SCENE_MAX_LAYERS = 64` and `256 MiB` cumulative texture caps enforced pre-decode.
  - Normal and additive layer blending with shared parallax math across CPU, Metal, and D3D11, plus live FX chaining.
- **Hardened WebView Sandbox (`core/web.blood`, `bp_mac_web.m`, `bp_win_web.c`)**:
  - `sanitize_web_props_json` (64 KiB JSON object cap), `escape_json_for_js_string`, and strict `validate_web_target` (blocks `javascript:`, `data:`, `file://`, credential tricks, UNC/rooted paths).
  - macOS `WKWebView` with non-persistent store and exact `(scheme, host, port)` + `realpath` root containment.
  - Windows 11 zero-external-DLL pure-C WebView2 COM loader (`EmbeddedBrowserWebView.dll`) on a dedicated STA thread with `FrameNavigationStarting` and `GetFinalPathNameByHandleW` containment.
- **Curated Open 4K/8K Catalog (`core/catalog.blood`)**:
  - 12 offline curated entries (NASA JWST/Hubble/SVS, Wikimedia Commons Featured Pictures, MIT shaders) filtered by a strict permissive license whitelist (`Public Domain`, `US-PD`, `CC0-1.0`, `CC-BY-4.0`, `MIT`, `BSD-3-Clause`, `Apache-2.0`; zero `CC BY-NC-SA` / `NC` / `ND`).
- **Floating Studio Control Center (`bloodpaper.app`, `pkg/ui`)**:
  - Sharp `0px` Bauhaus geometry with morning-dew liquid glass (`docs/DESIGN.md`) and 5 switchable themes: `01 TWILIGHT SLATE`, `02 MORNING MIST`, `03 LIMESTONE BRAUN`, `04 BLUEPRINT FOG`, `05 CELADON SAGE` (plus `AUTO ADAPT TO WALLPAPER`).
  - Three floating views: **STUDIO** (live preview canvas, Swiss index, FX slab with `ASCII`, `HALFTONE`, `DITHER`, `QUANTIZE`, `CRT`, `GRAIN` selectors), **LIBRARY** (4-column masonry wall with `ALL`, `OPEN 4K`, `WORKSHOP`, `LOCAL`, `SHADERS`, `VIDEO`, `IMAGES`, `SCENES` filter blade, search, and import), and **DISPLAYS** (monitor topology wireframe, target/fit/render-scale/FPS/pause toggles, theme switcher).
  - Bounded asynchronous disk-cached thumbnails and `open:shader-*-builtin` alias resolution for live `set_params` / `update_params` IPC updates.
- **Native Hosts (`bloodpaper.host`, `BP_HOST_ABI_VERSION == 2u`)**:
  - **macOS 15+ `arm64` (`native/macos/bp_mac_*.m`)**: persistent daemon, `flock` + `0600` Unix socket IPC (`LOCAL_PEERCRED`), `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `AVQueuePlayer`/`AVPlayerLooper` video, `CAMetalDisplayLink` shaders (`maximumDrawableCount = 2`, `MTLBinaryArchive` PSO cache), Metal FX & scene compositor, hardened `WKWebView`, event-driven pause policies (`caps = 127`).
  - **Windows 11 `x86_64` (`native/windows/bp_win_*.c`)**: supervisor HWND + `TaskbarCreated` Explorer-restart resilience, dual-mode `24H2+` `Progman` / pre-`24H2` `WorkerW`, DirectComposition + D3D11 flip swapchain, `IMFMediaEngineEx` looping video, D3D11 + inbox `d3dcompiler_47.dll` HLSL SM 5.0 shaders with DXBC disk cache, Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + user-SID DACL), zero-DLL WebView2, zero external DLLs (`caps = 111`).

## Performance Summary (`v1.0.0-rc1` Measured G5)

Detailed platform breakdowns, historical baselines (`v0.1.0`–`v0.2.0`), and gate definitions live in [docs/wiki/performance-and-qa.md](docs/wiki/performance-and-qa.md).

| Metric | Budget | macOS 15+ (`arm64`, `2560x1440`) | Windows 11 (`x86_64`, `2880x1800`) |
|---|---:|---:|---:|
| Binary size | `<= 6 MB` | `4.13 MiB` (`4,326,023` B) | `4.11 MiB` (`4,307,456` B) |
| Shader daemon RSS (`aurora`, `render_scale=0.75`) | `<= 35-45 MiB` (Mac) / `<= 65 MiB` (Win) | `42.84 MiB` (warm) / `43.05 MiB` (cold) | `55.56 MiB` WS (`56.57 MiB` IPC RSS) |
| Shader daemon peak footprint (`render_scale=0.75`) | `<= 100 MiB` | `98.45 MiB` (`79.56 MiB` at `0.50`) | `67.03 MiB` PeakWS (`61.33 MiB` at `0.50`) |
| GPU frame time (`aurora`, `render_scale=0.75`) | `<= 4.0 ms` | `2.87 ms` (`2,868 us` warm) | `0.218 ms` submit (`6.44 ms` incl. 60 Hz VSync wait) |
| Daemon CPU paused | `<= 0.5%` | `0.00–0.50%` | `0.000%` (`0` frames) |
| Warm shader switch latency | `<= 100 ms` | `40 ms` (`61 ms` cold PSO) | `1 ms` (`58 ms` cold DXBC) |
| GUI headless GPU submit p50 | `<= 2.0 ms` | `0.06 ms` (`~56 us` Metal) | `0.05–0.20 ms` (`52–203 us` D3D12) |
| Live GUI peak footprint (`Studio` / `Displays`) | `pkg/ui` floor `~137 MB` | `157 MB` / `137 MB` (`-8/-9 MB` vs baseline) | `N/A (headless D3D12 verified)` |
| 2D Scene + ASCII FX daemon RSS | `<= 100 MiB` | `67.7 MiB` (`5 ms` switch) | `71.45 MiB` WS (`234 us`/f, `4 ms` switch) |

## Architecture

```text
bloodpaper/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot
├── LICENSE                   # MITNC-1.0 (LicenseRef-MITNC-1.0)
├── workspace.blood           # Blood 0.0.19 workspace manifest
├── package.lock              # Locked official Blood packages (lz4, shader, image, ui, abi)
├── core/                     # Pure-Blood zero-FFI parsers, FX, HLSL emitter, scenes, web, catalog
├── host/                     # WallpaperHost service + macOS/Windows native shims (<= 350 LOC/file)
├── app/                      # CLI and floating 0px Bauhaus pkg/ui Control Center
├── docs/                     # Design system, wiki (9 pages), and ADRs (0001..0007)
├── packaging/                # Homebrew Cask, WinGet 1.6.0, and Scoop manifests
├── scripts/                  # blood wrappers, build-*, package-*, windows-smoke.ps1
└── .github/workflows/        # ci.yml (G0-G4) and release.yml (tag/dispatch releases)
```

## Install & Verification (Open Distribution Only)

Bloodpaper ships exclusively through open channels without Mac App Store or paid code-signing certificates.

- **GitHub Releases**: download `.dmg` / `.tar.gz` (macOS `arm64`), `.zip` (Windows 11 `x64`), and unified `SHA256SUMS.txt`.
- **Package-manager release manifest templates** (populated with published `SHA256SUMS.txt` hashes upon GitHub Release publication):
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

### macOS 15+ (Apple Silicon `arm64`)

Install pinned Blood `v0.0.19`:

```sh
curl -fsSLO https://raw.githubusercontent.com/anomalyco/blood/2d107f137191b2c89b36998034017627a48fbf34/tools/install/install.sh
echo "2e2c0e901fda87443130bc45e69678974c581a466e645b441b3dc0d0dfe44ab8  install.sh" | shasum -a 256 -c -
sh install.sh --version 0.0.19
export PATH="$HOME/.blood/bin:$PATH"
```

Verify and build through the portable wrapper (see [reproducible builds](docs/wiki/reproducible-builds.md)):

```sh
./scripts/blood pkg fetch
./scripts/blood check --all-errors
./scripts/blood test --all-errors
./scripts/blood lint --json
./scripts/build-macos.sh            # outputs ./dist/bloodpaper
./scripts/build-macos.sh --bundle   # outputs ./dist/Bloodpaper.app
```

### Windows 11 `22H2/24H2+` (`x86_64`)

Requires PowerShell 7, Clang 16+, `lld-link.exe`, MSVC Build Tools, and Windows 10/11 SDK (see [Blood Windows guide](https://github.com/anomalyco/blood/blob/HEAD/docs/windows-bootstrap.md)):

```powershell
$env:BLOOD_BIN = "C:\absolute\path\to\blood.exe" # if Blood is not on PATH
.\scripts\blood.cmd pkg fetch
.\scripts\blood.cmd check --all-errors
.\scripts\blood.cmd test --all-errors
.\scripts\build-windows.ps1
.\scripts\windows-smoke.ps1
```

## CLI Usage

```sh
bloodpaper [gui] [--headless-render <out.png> --frames N]
bloodpaper --version | help
bloodpaper shaders                                 # List all 12 built-in live shaders
bloodpaper monitors                                # List detected displays
bloodpaper doctor                                  # Print host capabilities & environment
bloodpaper scan [dir]                              # Scan Steam Workshop (431960) or a custom folder
bloodpaper catalog [--json]                        # Show curated open 4K/8K catalog
bloodpaper import <dir>                            # Add a local directory to catalog roots
bloodpaper inspect <file.pkg|.tex|project.json|scene.json|dir>
bloodpaper unpack <file.pkg> <out_dir> [--decode-tex]
bloodpaper play <target> [--fx <mode>] [--monitor N|all] [--display ID|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--volume 0..100] [--muted|--unmuted] [--duration SEC] [--no-pause-fullscreen] [--no-pause-battery] [--daemon] [--socket <path>]
bloodpaper set|update-params [target] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-bayer N] [--fx-palette P] [--fx-crt X] [--fx-chroma X] [--fx-grain X] [--fx-split X] [--socket <path>]
bloodpaper apply <target> [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-bayer N] [--fx-palette P] [--fx-crt X] [--fx-chroma X] [--fx-grain X] [--fx-split X] [--socket <path>]
bloodpaper daemon [--foreground] [--socket <path>] [--duration SEC]
bloodpaper status [--socket <path>]
bloodpaper metrics [--socket <path>]
bloodpaper pause on|off [--socket <path>]
bloodpaper stop [--force] [--socket <path>]
bloodpaper autostart enable|disable|status         # User-level LaunchAgent / HKCU Run
bloodpaper smoke-render <shader-id|image|scene.json|.bp-scene.json|.pkg> <out.png> [--width W] [--height H] [--time T] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-bayer N] [--fx-palette P] [--fx-crt X] [--fx-chroma X] [--fx-grain X] [--fx-split X] [--cpu]
```

> Default `render_scale` is `0.75`.

## Documentation

See [docs/wiki/README.md](docs/wiki/README.md), [docs/DESIGN.md](docs/DESIGN.md), and [docs/adr/](docs/adr/).

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`, source-available MIT-style terms excluding Anthropic, PBC). Upstream Blood packages retain their original licenses. Blood (`anomalyco/blood` `v0.0.19`) is early pre-alpha software and may change before 1.0.
