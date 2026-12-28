<img src="assets/icon.svg" width="64" height="64" alt="">

# Rastra (`v2.3.2`)

Open-source (**MIT**), lightweight live wallpaper engine and real-time **ASCII Magic-style GPU Effects Studio** written in **Rust** (`core` + `catalog` + `importers` + `host` + `ui` + `app`, `naga` WGSL -> MSL/HLSL) + **`clay.h`** (0px Bauhaus Morning-Dew Liquid Glass UI) + native C23/ObjC (`host/native/*`), with strict feature parity across **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

Legacy Blood `v0.0.19` baseline is permanently archived on git tag `v1.0.0-blood-rc1`. Windows ARM64 and Intel Mac are outside the maintained scope (community forks and PRs are welcome). Proprietary `SceneScript`/QuickJS, audio reactivity, and desktop click forwarding remain out of scope.

## Architecture (`v2.3.2`, ADR-0006b .. ADR-0012)

```text
rastra/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot
├── LICENSE                   # MIT License
├── Cargo.toml                # Rust workspace manifest (v2.3.2, MSRV 1.88)
├── crates/
│   ├── bp-core/              # .pkg/.tex/scene/project parsers, naga WGSL->MSL/HLSL, 69 modular FX + fx_pack, depth engine, video submissions, IPC v1
│   ├── bp-catalog/           # Catalog v1 + LZ4 v2, smart search (187 concepts), Wallhaven/Space/Anime/Alpha connectors, ContentPurity, 2 GiB LRU cache
│   ├── bp-importers/         # ISF/Shadertoy -> WGSL converters, retro palette importer
│   ├── bp-host/              # build.rs (cc) + safe FFI over host/native/bp_host.h (ABI v3)
│   ├── bp-ui/                # clay.h layout engine (384 KiB static arena), 120Hz springs, 5 WCAG AA themes
│   └── bp-app/               # Single release binary (rastra / rastra.exe, ~3.4 MiB macOS / ~3.93 MiB Win11)
├── shaders/
│   ├── *.wgsl                # Built-in curated WGSL shaders (95 total incl. community)
│   ├── community/*.wgsl      # 12 curated community architectural WGSL shaders
│   └── fx/                   # 69 modular WGSL FX modes + tree-shaken stdlib (0 local array spills)
├── host/native/              # C23/ObjC native OS/GPU layer (<= 350 LOC/file)
│   ├── bp_host.h             # ABI v3 header
│   ├── macos/*.m             # Metal, AVFoundation, WKWebView, NSStatusItem
│   ├── windows/*.c           # Hybrid STATIC_DIB + WARP DirectComposition (24H2/26H2), /DELAYLOAD, D3D11, MediaFoundation, WebView2
│   └── ui/                   # clay.h presenters (bp_ui_metal.m, bp_ui_d3d11.c, bp_ui_d3d11_compiler.c)
├── docs/                     # Design system, wiki, and ADRs (0001..0012)
├── packaging/                # Homebrew Cask, WinGet 1.6.0, and Scoop manifests (2.3.2)
├── scripts/                  # Build, package, smoke, and Win11 memory/FX benchmark scripts
└── .github/workflows/        # ci.yml (G0-G4) and release.yml
```

## Highlights in `v2.3.2`

- **Rust core (`crates/bp-core`)** — zero `unsafe`, thoroughly unit-tested:
  - `.pkg` (`PKGV0001`/`PKGV0002`) zero-copy index parser, lookup, builder, and traversal-safe extractor (`512 MiB` copy cap).
  - `.tex` parser with direct `BC1/BC2/BC3` compressed GPU pass-through and `256 MiB` preflight memory budget.
  - Tolerant `project.json` and `scene.json` parsers (`256 MiB` cap), Steam Workshop (`431960`) scanner, `WallpaperConfig` (default `render_scale = 1.0`), `depth_engine` (optional on-demand `Depth-Anything-V2-Small` 2.5D depth maps), `video_submission`, and `bp-ipc v1` NDJSON schema.
  - **naga WGSL -> MSL & HLSL SM 5.0** pipeline for all **95** curated built-in/community shaders and **69** modular GPU FX (`shaders/fx/`, packed via `fx_pack`).
- **Real-time ASCII Magic GPU Effects Studio (ADR-0004, ADR-0010 .. ADR-0012)**:
  - **93 Studio FX (`+ 6` Live FX = 99 total, including 69 modular modes)** organized in a `5×2` category matrix (`GRID | PRINT | GEO | GLASS | LIGHT / PAINT | GLITCH | WARP | LIVE | ALL`) with 256-byte `FxParams` v2, contextual retro palettes (`ORIG | 1-BIT | GB | CGA | PICO-8` + custom), zero no-op sliders in `ORIGINAL`, `[ RESET ]`, and header `[ A/B ]` (`BEFORE · % · AFTER`) split wipe.
  - Zero local `array<` GPU stack-array spills across `shaders/fx/` and `transition.rs` (bitwise `tr_bayer8`), tree-shaken WGSL stdlib (`max_msl` `39,524 B`, `max_hlsl` `35,466 B`), and Windows `D3DCompile /O1` (`BP_UI_D3DCOMPILE_OPT_L1 = 0u`).
  - **69/69 `fx-qa --all` PASS** on both macOS Metal and Windows 11 `D3DCompile /O1` (`0` warnings, `0` NaN, `0.0` `mae_static`). Live built-in shaders continue animating with static modular FX and during async FX compilation; Studio preview is decoupled from desktop auto-pause (`manual_paused` vs `paused`).
- **Importers (`crates/bp-importers`)** — `#![forbid(unsafe_code)]`, minimal deps (`naga` + `serde_json`, `115` tests):
  - **ISF (`.fs`) -> WGSL** and **Shadertoy (`mainImage`) -> WGSL** local converters validated through `naga`. ZERO bundled `CC BY-NC-SA` shaders.
  - **Retro Palette Importer**: `.hex` (Lospec), `.gpl` (GIMP), `.pal` (JASC/RIFF) into `[u8; 3]` RGB tables (`2..=64` colors, `<= 64 KiB` cap).
- **Floating Studio Control Center (`crates/bp-ui` + `clay.h`)**:
  - Sharp `0px` Bauhaus geometry with morning-dew liquid glass ([docs/DESIGN.md](docs/DESIGN.md)), `384 KiB` static Clay arena (`0` heap allocations), and 5 WCAG AA contrast-guarded themes (`01 TWILIGHT SLATE` .. `05 CELADON SAGE` + `AUTO ADAPT TO WALLPAPER`).
  - Three floating views:
    - **STUDIO**: full-res live GPU preview canvas, 1-click rapid FX switching (coalescing compiler queue + `preview_pending` sync on Metal & D3D11), collapsible left `SAVED` drawer (`[` shortcut, disk-discovered downloaded/imported wallpapers with thumbnails and quick-apply), unboxed Swiss index, decluttered FX slab (`[ RESET ]`, header `[ A/B ]`, contextual palettes), calm `APPLY / SAVING / APPLIED` Command Blade.
    - **LIBRARY**: 7 transparent source tabs (`ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS`), full-bleed virtualized masonry wall, `FILTERS` popover (dynamic `KIND` row hidden when no imported videos/scenes exist), and 1-click global `ContentPurity` pill (`SFW | SKETCHY | NSFW`) with instant multi-layer downgrade purge.
    - **DISPLAYS**: monitor topology, target/fit/render-scale/FPS toggles, `LAUNCH AT LOGIN`, unmistakable `ON`/`OFF` controls, 5-theme selector, clean engine telemetry (zero internal `IPC V1` or synthetic metrics), and isolated `Ctrl/Cmd+1/2/3/F` shortcuts across macOS and Win11.
- **Native Hosts (`crates/bp-host` + `host/native/`, `BP_HOST_ABI_VERSION == 3`)**:
  - **macOS 15+ `arm64`**: persistent daemon, `flock` + `0600` Unix socket IPC (`LOCAL_PEERCRED`), `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `AVQueuePlayer`/`AVPlayerLooper` video, `CAMetalDisplayLink` shaders, Metal FX & scene compositor, hardened `WKWebView`, `NSStatusItem` tray, `NSOpenPanel`, `NSHapticFeedbackManager`.
  - **Windows 11 `x86_64`**: hybrid static wallpaper presenter (`bp_win_static_dcomp.c` WARP DirectComposition on `24H2`/`26H2` raised `Progman` so static images & static FX composite 100% visibly without loading Intel GPU compiler DLLs, plus `STATIC_DIB` on classic `WorkerW`) + 10 MSVC `/DELAYLOAD` DLLs + `2s` `ID3D11Device` grace reuse + `2s` idle-trimmed RGBA image cache; supervisor HWND + `TaskbarCreated` resilience; DirectComposition + D3D11 flip swapchain; `IMFMediaEngineEx` looping video; on-demand `d3dcompiler_47.dll` with coalescing async DXBC pool & wake; Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + user-SID DACL); zero-DLL WebView2; `Shell_NotifyIconW` tray; `IFileOpenDialog`.
- **Open 4K/8K Catalog & Multi-Source Discovery (`crates/bp-catalog`)**:
  - Legally-clean **MIT** built-in catalog (`catalog/v1/index.json` + compressed LZ4 `catalog/v2/`, whitelist `US-PD`/`CC0-1.0`/`CC-BY-4.0`/`MIT`; zero `CC BY-NC-SA`/`CC-BY-SA`).
  - Built-in hardened `SPACE` feeds (ESA Webb/Hubble/ESO + NASA, filtering out constellation charts, spectra plots, diagrams, white-paper graphs, and double-encoded HTML entities), museum CC0 collections (AIC IIIF, The Met, Cleveland, NGA, SMK, Wellcome), Apple Aerials & Steam Workshop `431960` local scanners.
  - Community discovery: `WALLHAVEN` (infinite pagination + optional personal API key), `ANIME` (`konachan.net`/`konachan.com`), and `ALPHA` (Alpha Coders BYOK), all governed by global `ContentPurity` (`SFW | SKETCHY | NSFW`) with unconditional illegal-tag bans.
  - `2 GiB` LRU disk cache with streaming `SHA-256` and bounded v2 buckets (`manifest`, `search_response`, `tag_proof`, `thumbnail`).

## Verified `v2.3.2` Performance & Budgets (G5, ADR-0006b & ADR-0012)

Full measurements and QA gates live in [docs/wiki/performance-and-qa.md](docs/wiki/performance-and-qa.md).

| Metric | Budget | Measured (`v2.3.2`) |
|---|---:|---|
| Binary size (`rastra` / `rastra.exe`) | `<= 5.5 MiB` (ceiling `<= 10 MiB`) | `~3.4 MiB` macOS / `~3.97 MiB` Win11 |
| GUI closed | `0.0 MiB` | `0.0 MiB` (daemon-hosted tray) |
| Win11 `BASELINE_IDLE` daemon | minimal | `3.79 MiB` Commit / `1.83 MiB` WSPriv / `38` DLLs |
| Win11 `STATIC_WARP_DCOMP` (`26H2` raised `Progman`, `2880×1800`) | visible DWM composite / `< 2 MiB` WSPriv | **100% visible on `Progman`**, **`0.20 MiB` WSPriv** (`0.39 MiB` WS64), `61.12 MiB` Commit, `igc64=False`, `igd10umt64xe=False` |
| Win11 warm `aurora` switch (with `2s` D3D11 grace) | `< 35 ms` | **`22.0 ms`** (`12.8×` faster than `281.2 ms` cold) |
| Win11 120-switch soak (`10 × 12` modes) | `0` handle leaks | **`120/120 PASS`**, `0` GDI (`8->8`), `0` USER (`6->6`), settled `0.172 MiB` WSPriv |
| Win11 sustained `@ 2880×1800` live FX | `~60 fps` / `< 1%` CPU | `photo+animated_ascii`: **`58.22 FPS`** (`2.089 ms`, `0.67%` CPU); `photo+flow_field`: **`58.25 FPS`** (`3.810 ms`, `0.51%` CPU) |
| 69 modular FX (`fx-qa --all`) | `69/69 PASS`, `0` NaN, `0` warn | **`69/69 PASS`** Mac Metal + Win11 `D3DCompile /O1` (`0` FXC warnings incl. legacy `X4000` fix) |
| Headless D3D11 GUI (`1280×760@2x`) | `<= 45 MiB`, arena `< 384 KiB` | **`PASS`**, `33.8 MiB` GPU, Clay `254,016 / 393,216 B` (`64.6%`) |
| Static wallpaper CPU / GPU | `0.00%` / `0.00%` | `0.00%` CPU / `0.00%` GPU |
| Preview SSD writes | `0 B/s` | `0 B/s` (ABI v3 in-memory ring) |
| Test suite & warnings | `0` warnings | `717+ passed` macOS / `697 passed` Win11, `0` clippy & `0` MSVC `/W3` warnings |

## Install & Verification (Open Distribution Only)

Rastra ships exclusively through open channels without Mac App Store or paid code-signing certificates.

- **GitHub Releases**: download `.dmg` / `.tar.gz` (macOS `arm64`), `.zip` (Windows 11 `x64`), and unified `SHA256SUMS.txt`.
- **Package-manager release manifest templates (`2.3.2`)**:
  - **Homebrew Cask (macOS)**: `packaging/homebrew/rastra.rb`
  - **WinGet 1.6.0 (Windows 11)**: `packaging/winget/`
  - **Scoop (Windows 11)**: `packaging/scoop/rastra.json`

Verify checksums before launching:

```sh
shasum -a 256 -c SHA256SUMS.txt   # macOS
sha256sum -c SHA256SUMS.txt       # Linux
```

```powershell
Get-FileHash .\rastra-*-windows-x64.zip -Algorithm SHA256
```

- **macOS (ad-hoc signed, not notarized)**: if Gatekeeper blocks the downloaded app, clear quarantine after verifying `SHA256SUMS.txt`:
  ```sh
  xattr -dr com.apple.quarantine /Applications/Rastra.app
  ```
- **Windows 11 (unsigned)**: verify the ZIP SHA-256 against `SHA256SUMS.txt` before proceeding past Microsoft Defender SmartScreen.

## Build From Source

### Prerequisites

- Rust `1.88+` (`Cargo.toml` `rust-version = "1.88"`, `rustup` recommended)
- macOS 15+ Apple Silicon: system Clang + Metal SDK
- Windows 11 `22H2/24H2+` `x86_64`: MSVC Build Tools + Windows 10/11 SDK

### Build, Test & Benchmarks

```sh
cargo check --workspace --all-targets                    # G0: type/borrow check
cargo test --workspace                                   # G1: all unit & golden tests
cargo clippy --workspace --all-targets -- -D warnings    # G2: zero-warning lint
cargo build --release -p bp-app                          # G3/G4: release binary
```

Windows 11 repeatable benchmark scripts:

```powershell
.\scripts\windows-memory.ps1 -Strict -SoakCycles 10
.\scripts\windows-fx-perf.ps1 -Frames 5
```

## CLI Usage

```sh
rastra [gui] [--headless-render <out.png> --frames N]
rastra --version | help
rastra shaders                                 # List all 95 curated built-in & community shaders
rastra monitors                                # List detected displays
rastra doctor                                  # Print host capabilities & environment
rastra scan [dir]                              # Scan Steam Workshop (431960) or a custom folder
rastra catalog [--json]                        # Show curated open 4K/8K catalog
rastra cache status|gc [--quota-mib N]         # Inspect or prune catalog LRU cache
rastra import <dir>                            # Add a local directory to catalog roots
rastra import-shader <file.fs|file.glsl>       # Convert ISF/Shadertoy -> WGSL
rastra import-palette <file.hex|file.gpl|file.pal>  # Import retro palette
rastra import-video <url|file>                 # Import verified community video
rastra submit-video <url>                      # Prepare community video submission
rastra depth-model install|status|remove       # Manage optional Tier-2 AI 2.5D depth model
rastra inspect <file.pkg|.tex|project.json|scene.json|dir>
rastra unpack <file.pkg> <out_dir> [--decode-tex]
rastra play <target> [--fx <mode>] [--monitor N|all] [--display ID|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--duration SEC] [--daemon] [--socket <path>]
rastra set|update-params [target] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-palette P] [--socket <path>]
rastra apply <target> [--fx <mode>] [--socket <path>]
rastra next [--socket <path>]                  # Advance to next wallpaper
rastra daemon [--foreground] [--no-restore] [--socket <path>] [--duration SEC]
rastra status [--socket <path>]
rastra metrics [--socket <path>]
rastra pause on|off [--socket <path>]
rastra stop [--force] [--socket <path>]
rastra autostart enable|disable|status         # User-level LaunchAgent / HKCU Run
rastra smoke-render <shader-id|image|scene.json|.pkg> <out.png> [--width W] [--height H] [--time T] [--fx <mode>] [--cpu]
rastra fx-qa --all --photo <in.png> --out-dir <dir> [--json]
rastra shader-qa --render-dir <dir> [--json]
```

> Default `render_scale` is `1.0`.

## Documentation

See [docs/wiki/README.md](docs/wiki/README.md), [docs/DESIGN.md](docs/DESIGN.md), and [docs/adr/README.md](docs/adr/README.md).

## License

Licensed under the [MIT License](LICENSE) (`SPDX-License-Identifier: MIT`). Upstream dependencies retain their original licenses.
