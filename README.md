<img src="assets/icon.svg" width="64" height="64" alt="">

# Bloodpaper

Source-available (**MITNC-1.0**), ultra-lightweight live wallpaper engine written in **Blood** (`v0.0.19`, `anomalyco/blood`), targeting strict feature parity on **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

Windows ARM64 and Intel Mac are outside the maintained scope (community forks and PRs are welcome).

## Vision & Planned Roadmap

- **ASCII Magic-style real-time GPU Effects Studio (`v0.4`)**: stackable WGSL -> MSL / HLSL SM 5.0 effects running over any 4K/8K image, looping 4K video, or procedural shader - ASCII character grid, Braille/LED matrix, Halftone/CMYK dots, Bayer/blue-noise dithering, retro palettes (`1-bit Mono`, `Game Boy`, `CGA`, `C64`, `PICO-8`), Pixel/Cross-hatch, CRT curvature & scanlines, chromatic aberration, bloom, film grain, vignette, and glitch.
- **Open ultra-HD content sources (`v0.5`)**: curated open catalogs and loaders for Public Domain / permissive high-resolution media (NASA SVS / Webb / Hubble, Wikimedia Commons Featured Pictures, open/user-key Unsplash / Wallhaven / Pexels / Pixabay feeds, MIT/CC0 WGSL/ISF shader packs) plus your own local files and local Steam Workshop (`431960`) folders.
- **Basic Wallpaper Engine compatibility**: `.pkg` (`PKGV0001`/`PKGV0002`), `.tex` (`TEXV0005`, LZ4, DXT1/3/5, MP4), `project.json`, `scene.json`, and 2D layer compositing. Proprietary `SceneScript`/QuickJS, audio reactivity, and desktop click forwarding are out of scope for `v1.0`.
- **Open distribution only (`v0.6`)**: GitHub Releases (`DMG`/`.tar.gz`/`.zip` + `SHA256SUMS.txt`), Homebrew Cask (macOS), and WinGet / Scoop (Windows 11). No Mac App Store and no paid code-signing certificates.

See [docs/wiki/README.md](docs/wiki/README.md) and [docs/adr/0004-product-vision-ascii-magic-effects-and-open-sources.md](docs/adr/0004-product-vision-ascii-magic-effects-and-open-sources.md) for the full architecture, roadmap, and engineering budgets.

## Features in `v0.1.0`

- **Pure-Blood core (`bloodpaper.core`)** - zero FFI, unit-tested:
  - `.pkg` (`PKGV0001` / `PKGV0002`) parser, lookup, builder, and traversal-safe extractor.
  - `.tex` (`TEXV0005` / `TEXI0001` / `TEXB0001..0004`) parser with `lz4` decompression, `RGBA8888`, `RG88`, `R8`, `DXT1`, `DXT3`, `DXT5` decoders, and embedded image / MP4 detection.
  - Tolerant `project.json` and `scene.json` parsers, Steam Workshop (`431960`) & local folder scanner, `WallpaperConfig` JSON with stable `display_id` migration, pause policy, `composite_scene_rgba`, and the `bp-ipc v1` NDJSON schema.
  - All 12 curated WGSL/Metal shaders from `pkg/shader` (`aurora`, `chromatic_glass`, `dithering`, `god_rays`, `grain_gradient`, `halftone`, `liquid_metal`, `mesh_gradient`, `noise_warp`, `plasma`, `starfield`, `voronoi`).
- **Native host (`bloodpaper.host`)**:
  - **macOS (`native/macos/bp_mac_*.m`)**: persistent daemon, secure Unix-socket IPC, `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, per-monitor `AVQueuePlayer`/`AVPlayerLooper`, `CAMetalDisplayLink` live shaders with two drawables and binary PSO cache, safe `WKWebView`, offscreen Metal PNG, and event-driven pause policies.
  - **Windows 11 (`native/windows/bp_win_*.c`)**: dual-mode `24H2+` `Progman` (`WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED`) + pre-24H2 `WorkerW` fallback, DirectComposition + `IMFMediaEngineEx` looping video, D3D11 + inbox `d3dcompiler_47.dll` HLSL SM 5.0 shaders with DXBC disk cache, Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + user-SID DACL), zero external DLLs ([ADR-0002](docs/adr/0002-windows-directcomposition-and-media-engine.md), [ADR-0003](docs/adr/0003-blood-hlsl-emitter-for-windows-shaders.md), [ADR-0005](docs/adr/0005-daemon-ipc-and-resilience.md)).
- **Native GPU Control Center & CLI (`bloodpaper.app`)**:
  - Dark-mode desktop Control Center (`pkg/ui` + `ui.kit` + CoreText/DirectWrite via `w.step_host`) with bounded asynchronous disk-cached thumbnails, stable display targeting, render-scale/FPS controls, capability-driven controls, pause switches, and IPC daemon launch/stop.
  - CLI for listing shaders/monitors, scanning folders, inspecting/unpacking `.pkg` & `.tex`, playing wallpapers, daemon/status/metrics/pause/stop control, and GPU/CPU smoke rendering.

## Measured Baseline (`v0.1.0`, macOS arm64, 2560x1440)

- Binary size (`./dist/bloodpaper`): **3.3 MB** (dev `.blood/` cache 294 MB, not shipped).
- Live Metal shader daemon (`aurora`, 60 fps): **43.6 MiB RSS** / **118.2 MiB peak footprint**.
- Native Control Center GUI (`1080x700@2x`): **60.2 MiB RSS** / **140.0 MiB peak footprint** (0 MB when closed).

## Architecture

```text
bloodpaper/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot
├── LICENSE                   # MITNC-1.0 (LicenseRef-MITNC-1.0)
├── workspace.blood           # Blood 0.0.19 workspace manifest
├── package.lock              # Locked official Blood packages (lz4, shader, image, ui)
├── core/                     # Pure-Blood zero-FFI parsers, decoders, catalog, config
├── host/                     # WallpaperHost service + macOS/Windows native shims
├── app/                      # CLI and native pkg/ui Control Center
├── docs/                     # Project wiki (8 pages) and ADRs (0001..0005)
└── scripts/                  # build-macos.sh, build-windows.ps1
```

## Build & Install

### macOS 15+ (Apple Silicon `arm64`)

Install Blood `v0.0.19`:

```sh
curl -fsSLO https://raw.githubusercontent.com/anomalyco/blood/2d107f137191b2c89b36998034017627a48fbf34/tools/install/install.sh
sh install.sh --version 0.0.19
export PATH="$HOME/.blood/bin:$PATH"
```

Verify and build through the portable wrapper (see [reproducible fetches](docs/wiki/reproducible-builds.md)):

```sh
./scripts/blood pkg fetch
./scripts/blood check --all-errors
./scripts/blood test --all-errors
./scripts/build-macos.sh            # outputs ./dist/bloodpaper
./scripts/build-macos.sh --bundle   # outputs ./dist/Bloodpaper.app
```

> **Unsigned / ad-hoc builds**: release builds use open distribution without paid Apple Developer ID notarization. If Gatekeeper blocks a downloaded binary, run `xattr -d com.apple.quarantine /Applications/Bloodpaper.app` after verifying `SHA256SUMS.txt`.

### Windows 11 `22H2/24H2+` (`x86_64`, Experimental)

Blood's Windows target is marked experimental in `0.x`. Requires PowerShell 7, Clang 16+, `lld-link.exe`, MSVC Build Tools, and Windows 10/11 SDK (see [Blood Windows guide](https://github.com/anomalyco/blood/blob/HEAD/docs/windows-bootstrap.md)).

```powershell
$env:BLOOD_BIN = "C:\absolute\path\to\blood.exe" # if Blood is not on PATH
.\scripts\blood.cmd pkg fetch
.\scripts\blood.cmd check --all-errors
.\scripts\blood.cmd test --all-errors
.\scripts\build-windows.ps1
```

> **Status (`v0.1.2`)**: Native Windows 11 build and bounded runtime smoke passed on Windows 11 `26H2` build `26300.10253` (`bloodpaper 0.1.2`, PNG/MP4/GUI/CPU-render smoke). Windows shader playback still renders a single static CPU frame (`1280x720 @ t=1.5s`); an 8s `aurora` run took `206.82s` because the fallback renders before the timer starts. Unsupported features are reported through `BpErr` and capability bits. Live D3D11 HLSL shaders (`core/shader_hlsl.blood`), native IPC, DirectComposition, and `IMFMediaEngineEx` land in `v0.1.3`/`v0.3`. Release binaries are unsigned; verify `SHA256SUMS.txt` before bypassing SmartScreen.

## CLI Usage

```sh
bloodpaper                                         # Open native GPU Control Center
bloodpaper --version                               # Print version
bloodpaper shaders                                 # List all 12 built-in live shaders
bloodpaper monitors                                # List detected displays
bloodpaper scan [dir]                              # Scan Steam Workshop or a custom folder
bloodpaper inspect <file.pkg|.tex|project.json|scene.json|dir>
bloodpaper unpack <file.pkg> <out_dir> [--decode-tex]
bloodpaper play <target> [--monitor N|id|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--volume 0..100] [--muted|--unmuted] [--duration SEC] [--no-pause-fullscreen] [--no-pause-battery] [--daemon]
# render-scale default: 0.75
bloodpaper daemon [--foreground] [--socket PATH] [--duration SEC]
bloodpaper status
bloodpaper metrics
bloodpaper pause on|off
bloodpaper stop                                    # IPC-only graceful stop
bloodpaper stop --force                            # Guarded emergency stop
bloodpaper smoke-render aurora out.png --width 640 --height 360 --time 2.5 [--cpu]
```

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`, source-available MIT-style terms excluding Anthropic, PBC). Upstream Blood packages retain their original licenses. Blood (`anomalyco/blood` `v0.0.19`) is early pre-alpha software and may change before 1.0.
