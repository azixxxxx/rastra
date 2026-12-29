<img src="assets/icon.svg" width="64" height="64" alt="">

# Rastra (`v2.4.2`)

Open-source (**MIT**), lightweight live wallpaper engine and real-time **ASCII Magic-style GPU Effects Studio** written in **Rust** (`core` + `catalog` + `importers` + `host` + `ui` + `app`, `naga` WGSL -> MSL/HLSL) + **`clay.h`** (0px Bauhaus Morning-Dew Liquid Glass UI) + native C23/ObjC (`host/native/*`), with strict feature parity across **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

Legacy Blood `v0.0.19` baseline is permanently archived on git tag `v1.0.0-blood-rc1`. Windows ARM64 and Intel Mac are outside the maintained scope (community forks and PRs are welcome). Proprietary `SceneScript`/QuickJS, audio reactivity, and desktop click forwarding remain out of scope.

## Architecture (`v2.4.2`, ADR-0006b .. ADR-0013)

```text
rastra/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot (<= 80 lines)
├── LICENSE                   # MIT License
├── Cargo.toml                # Rust workspace manifest (v2.4.2, MSRV 1.88)
├── crates/
│   ├── bp-core/              # .pkg/.tex/scene/project parsers, naga WGSL->MSL/HLSL, 98 active FX (29 single-mode legacy + 69 modular) + transitive pruner, depth engine, video submissions, IPC v1
│   ├── bp-catalog/           # Catalog v1 + LZ4 v2, smart search (187 concepts), Wallhaven/Space/Anime/Alpha connectors, 32-pass URL hardening, ContentPurity, 2 GiB LRU cache
│   ├── bp-importers/         # ISF/Shadertoy -> WGSL converters, retro palette importer
│   ├── bp-host/              # build.rs (cc) + safe FFI over host/native/bp_host.h (ABI v3)
│   ├── bp-ui/                # clay.h layout engine (384 KiB static arena), 120Hz springs, 5 WCAG AA themes
│   └── bp-app/               # Single release binary (rastra / rastra.exe, 3.62 MiB macOS / 4.19 MiB Win11)
├── shaders/
│   ├── *.wgsl                # Built-in curated WGSL shaders (95 total incl. community)
│   ├── community/*.wgsl      # 12 curated community architectural WGSL shaders
│   └── fx/                   # 69 modular WGSL FX modes (SOTA anti-blur) + tree-shaken stdlib (0 local array spills)
├── host/native/              # C23/ObjC native OS/GPU layer (70 files, <= 350 LOC/file)
│   ├── bp_host.h             # ABI v3 header (frozen)
│   ├── macos/*.m             # Metal, AVFoundation, WKWebView, NSStatusItem
│   ├── windows/*.c           # Hybrid STATIC_WARP_DCOMP + STATIC_DIB, /DELAYLOAD, bp_win_occlusion.c, D3D11 (BP_GRAPHICS_MAX_REUSE=48u), MediaFoundation, WebView2
│   └── ui/                   # clay.h presenters (bp_ui_metal.m, bp_ui_d3d11.c, bp_ui_d3d11_compiler.c)
├── docs/                     # Design system, wiki, QA/stress reports, and ADRs (0001..0013)
├── packaging/                # Homebrew Cask, WinGet 1.6.0, and Scoop manifests (2.4.2)
├── scripts/                  # Build, package, smoke, Win11 memory/FX/quality, 59/59 UI click-through & 4-phase stress harnesses
└── .github/workflows/        # ci.yml (G0-G4) and release.yml
```

## Highlights in `v2.4.2`

- **`v2.4.2` Windows 11 Maximized/Fullscreen Occlusion Auto-Pause & Active-Shader RAM Diet (`fix/v242-win11-occlusion-ram-diet`)**:
  - **Multi-window maximized & fullscreen occlusion auto-pause (`host/native/windows/bp_win_occlusion.c`)**: per-monitor top-down Z-order window enumeration (stopping at `SHELLDLL_DefView` so `Win+D` Show Desktop never false-triggers) checking `mi.rcMonitor`, `mi.rcWork` (`>= 95%` coverage / `4px` edge match), `IsZoomed`, and `DWMWA_EXTENDED_FRAME_BOUNDS` (ignoring cloaked, tool, transparent, shell, and unzoomed `RastraUiWindow` windows), driven by 5 `SetWinEventHook` ranges plus a `1s` active fallback (`BP_WIN_ACTIVE_POLICY_US`) in `bp_win_loop.c`.
  - **Active-shader RAM trim (`bp_win_loop.c`, `bp_win_graphics.c`, `bp_win_daemon.c`)**: `5s` active settle (`BP_WIN_ACTIVE_TRIM_SETTLE_US`) and post-compiler-unload trim execute `bp_win_image_cache_trim()`, `bp_win_device_trim()` / video-safe `bp_win_device_trim_dxgi()`, and `bp_win_trim_working_set()`, cutting Predator Win11 `2880×1800` Intel Xe active-shader RAM from **`152.7 MB` to `2.73–3.29 MB`** active and **`0.40–0.55 MB`** when auto-paused.
  - **Decoupled manual vs auto-pause (`crates/bp-app/src/gui.rs`)**: `TogglePause` flips only explicit `manual_paused` (`!state.daemon_paused`), keeping `daemon_auto_paused` read-only occlusion/battery state across both macOS and Windows 11.

- **`v2.4.1` UX & FX Polish (`fix/v241-ux-fx-polish`)**:
  - **1-click cold FX apply on D3D11 (`bp_ui_d3d11_preview.c`)**: preserves `compile_pending` across target reallocation in `bp_d3d_pv_release_targets` (matching macOS `bp_ui_metal_preview.m` parity), so cold first FX selection on a clean image wallpaper renders automatically without a second click.
  - **Distinct `Living Scene` (`mode == 25`) vs `Water Flow` (`mode == 26`)**: `living_scene` replaces water ripple evaluation with smooth 5-tap Catmull-Rom 3D depth-guided camera sway parallax, focal breathing zoom, drifting volumetric mist, diagonal light wash, and ambient highlight shimmer (`MSL=30,857 B`, `HLSL=26,523 B`), cleanly distinct from `water_flow` (`MSL=25,022 B`, `HLSL=21,153 B`).
  - **Always-pinned `CLEAR` at slot 0 of every FX category tab**: `CLEAR` (`StudioFxId::Clean`) stays pinned at slot 0 across every Studio category page (including the `2×4` `LIVE` grid) without changing `active_category` when clearing the active FX.
  - **Decluttered `FILTERS` popover with fail-closed `FEED: ALL | ONLY NSFW`**: removes the duplicated 3-way `CONTENT` purity row from `FILTERS` (kept on the bottom Filter Blade) and adds `FEED: ALL | ONLY NSFW` exclusively when `ContentPurity` is `NSFW`, wired across UI, Library/`SAVED` filtering, Wallhaven (`purity=001` with API key), Konachan (`rating:explicit`), AlphaCoders, and GUI workers with keyless Wallhaven / Space infinite-scroll guards.

- **Rust core (`crates/bp-core`)** — zero `unsafe`, thoroughly unit-tested:
  - `.pkg` (`PKGV0001`/`PKGV0002`) zero-copy index parser, lookup, builder, and traversal-safe extractor (`512 MiB` copy cap).
  - `.tex` parser with direct `BC1/BC2/BC3` compressed GPU pass-through and `256 MiB` preflight memory budget.
  - Tolerant `project.json` and `scene.json` parsers (`256 MiB` cap), Steam Workshop (`431960`) scanner, `WallpaperConfig` (default `render_scale = 1.0`, unified `win_retry` sharing-violation backoff), `depth_engine` (optional on-demand `Depth-Anything-V2-Small` 2.5D depth maps), `video_submission`, and `bp-ipc v1` NDJSON schema.
  - **naga WGSL -> MSL & HLSL SM 5.0** pipeline for all **95** curated built-in/community shaders and all **98** active GPU FX (`29` single-mode legacy + `69` modular modes in `shaders/fx/`, packed via `fx_pack` with transitive `prune_wgsl_helpers`).
- **Real-time ASCII Magic GPU Effects Studio (ADR-0004, ADR-0010 .. ADR-0013)**:
  - **98 Active SOTA Anti-Blur FX** (`29` legacy incl. `6` LIVE + `69` modular modes; `ORIGINAL` = clean pass-through) organized in a `5×2` category matrix (`GRID | PRINT | GEO | GLASS | LIGHT / PAINT | GLITCH | WARP | LIVE | ALL`) with 256-byte `FxParams` v2, 5-tap Catmull-Rom bicubic sampling (`fx_sample_bicubic` in `effects.rs` + per-mode Catmull-Rom helpers in `shaders/fx/modes/*.wgsl`), 1px analytical AA, circular optical bokeh, `fx_dark_guard`, `fx_sample_peak_cell`, contextual retro palettes (`ORIG | 1-BIT | GB | CGA | PICO-8` + custom), continuous `param_a/b/c` slider wiring, `FxParams::from_v2` LIVE motion fix, `[ RESET ]`, and `IMAGE_COVER`-aligned header `[ A/B ]` split wipe.
  - Single-mode legacy FX codegen + transitive WGSL helper pruning cut Windows 11 cold FXC compile time from **`~10.6 s` to `~451–634 ms`** (`~30–213 ms` net FXC); zero local `array<` GPU stack-array spills across `shaders/fx/` and `transition.rs` (bitwise `tr_bayer8`), `max_msl = 41,414 B` (`specimen`, avg `30,030 B`), `max_hlsl = 37,610 B` (`specimen`, avg `26,370 B`), and Windows `D3DCompile /O1` (`BP_UI_D3DCOMPILE_OPT_L1 = 0u`).
  - **`98/98` `rastra fx-qa --all` PASS** on both macOS Metal (`0` `xcrun metal -Wall -Werror` warnings) and Windows 11 `D3DCompile /O1` (`0` FXC warnings, `0` NaN, `87/87` static-invariant `mae_static = 0.0`, `0` CRUSHED / `0` CLIPPED / `0` NEAR_NOOP on legacy & LIVE renders). Live built-in shaders and LIVE FX animate smoothly with static modular FX and during async FX compilation; Studio preview is decoupled from desktop auto-pause (`manual_paused` vs `paused`).
- **Importers (`crates/bp-importers`)** — `#![forbid(unsafe_code)]`, minimal deps (`naga` + `serde_json`, `116` tests):
  - **ISF (`.fs`) -> WGSL** and **Shadertoy (`mainImage`) -> WGSL** local converters validated through `naga` (with UTF-8 BOM handling). ZERO bundled `CC BY-NC-SA` shaders.
  - **Retro Palette Importer**: `.hex` (Lospec), `.gpl` (GIMP), `.pal` (JASC/RIFF) into `[u8; 3]` RGB tables (`2..=64` colors, `<= 64 KiB` cap).
- **Floating Studio Control Center (`crates/bp-ui` + `clay.h`)**:
  - Sharp `0px` Bauhaus geometry with morning-dew liquid glass ([docs/DESIGN.md](docs/DESIGN.md)), `384 KiB` static Clay arena (`0` heap allocations), and 5 WCAG AA contrast-guarded themes (`01 TWILIGHT SLATE` .. `05 CELADON SAGE` + `AUTO ADAPT TO WALLPAPER`) verified across the full `(theme × auto_adapt × luma × prev_dark × hover)` matrix.
  - Three floating views verified live via **`59/59`** Win32 UI click-through tests (`scripts/windows-ui-clickthrough.ps1`):
    - **STUDIO**: full-res live GPU preview canvas, 1-click cold & rapid FX switching (coalescing compiler queue + `preview_pending` sync on Metal & D3D11, preserving `compile_pending` across target reallocation), collapsible left `SAVED` drawer (`[` shortcut, fail-closed `NonSfwLedger`-filtered disk discovery with thumbnails and quick-apply), unboxed Swiss index, hardened FX slab (always-pinned `CLEAR` at slot 0 of every category page incl. `2×4` `LIVE` grid without changing `active_category`, `[ RESET ]`, `IMAGE_COVER`-aligned header `[ A/B ]`, contextual palettes, full-track sliders), calm `APPLY / SAVING / APPLIED` Command Blade with full `InFlightApply` tracking.
    - **LIBRARY**: 7 transparent source tabs (`ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS`), full-bleed virtualized masonry wall with `ACTIVE` badge & `[x]` search clear, decluttered `FILTERS` popover (fail-closed `FEED: ALL | ONLY NSFW` shown only when `NSFW` is active, dynamic `KIND` row hidden when no imported videos/scenes exist, click-through blocking, redacted ASCII-only BYOK inputs), and 1-click global `ContentPurity` pill (`SFW | SKETCHY | NSFW`) backed by fail-closed persistent `NonSfwLedger` (`non_sfw_ratings.json`) + `commit_gate` publish-after-purge barrier + `is_confirmed_not_found`.
    - **DISPLAYS**: monitor topology, target/fit/render-scale/FPS toggles, `LAUNCH AT LOGIN`, unmistakable `ON`/`OFF` controls, 5-theme selector with optical `BP_UI_FLAG_TEXT_VCENTER` alignment, clean engine telemetry (zero internal `IPC V1` or synthetic metrics), and isolated `Ctrl/Cmd+1/2/3/F` shortcuts across macOS and Win11.
- **Native Hosts (`crates/bp-host` + `host/native/`, `BP_HOST_ABI_VERSION == 3` frozen)**:
  - **macOS 15+ `arm64`**: persistent daemon, `flock` + `0600` Unix socket IPC (`LOCAL_PEERCRED`), `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `AVQueuePlayer`/`AVPlayerLooper` video, `CAMetalDisplayLink` shaders, Metal FX & scene compositor, hardened `WKWebView`, `NSStatusItem` tray, `NSOpenPanel`, `NSHapticFeedbackManager`.
  - **Windows 11 `x86_64`**: hybrid static wallpaper presenter (`bp_win_static_dcomp.c` WARP DirectComposition on `24H2`/`26H2` raised `Progman` so static images & static FX composite 100% visibly without loading Intel GPU compiler DLLs, plus `STATIC_DIB` on classic `WorkerW`) + 10 MSVC `/DELAYLOAD` DLLs + `2s` `ID3D11Device` grace reuse with bounded **`BP_GRAPHICS_MAX_REUSE = 48u`** device generation rotation (`bp_win_graphics.c`) + `2s` idle-trimmed RGBA image cache; supervisor HWND + `TaskbarCreated` resilience; DirectComposition + D3D11 flip swapchain; `IMFMediaEngineEx` looping video; on-demand `d3dcompiler_47.dll` with coalescing async DXBC pool & wake; Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + user-SID DACL); zero-DLL WebView2; `Shell_NotifyIconW` tray; `IFileOpenDialog`.
- **Open 4K/8K Catalog & Multi-Source Discovery (`crates/bp-catalog`)**:
  - Legally-clean **MIT** built-in catalog (`catalog/v1/index.json` + compressed LZ4 `catalog/v2/`, whitelist `US-PD`/`CC0-1.0`/`CC-BY-4.0`/`MIT`; zero `CC BY-NC-SA`/`CC-BY-SA`).
  - Built-in hardened `SPACE` feeds (ESA Webb/Hubble/ESO + NASA, filtering out constellation charts, spectra plots, diagrams, white-paper graphs, and double-encoded HTML entities), museum CC0 collections (AIC IIIF, The Met, Cleveland, NGA, SMK, Wellcome), Apple Aerials & Steam Workshop `431960` local scanners.
  - Community discovery: `WALLHAVEN` (infinite pagination + optional personal API key), `ANIME` (`konachan.net`/`konachan.com`), and `ALPHA` (Alpha Coders BYOK), all governed by global `ContentPurity` (`SFW | SKETCHY | NSFW`), unconditional illegal-tag bans, and 32-pass fail-closed `percent_decode_fixpoint_checked` URL/query hardening.
  - `2 GiB` LRU disk cache with streaming `SHA-256` and bounded v2 buckets (`manifest`, `search_response`, `tag_proof`, `thumbnail`).

## Verified `v2.4.2` Performance, Quality & Stress Budgets (G5, ADR-0006b, ADR-0012 & ADR-0013)

Full measurements, QA gates, and 4-phase stress reports live in [docs/wiki/performance-and-qa.md](docs/wiki/performance-and-qa.md) and [docs/qa/](docs/qa/).

| Metric | Budget | Measured (`v2.4.2` / `v2.4.0` Win11 soak) |
|---|---:|---|
| Binary size (`rastra` / `rastra.exe`) | `<= 5.5 MiB` (ceiling `<= 10 MiB`) | **`3.62 MiB`** (`3,797,408 B`) macOS `v2.4.2` / **`4.19 MiB`** (`4,388,352 B`, `v2.4.0` MT #27) Win11 |
| GUI closed | `0.0 MiB` | **`0.0 MiB`** verified across `107/107` cold GUI open/close cycles |
| Win11 `BASELINE_IDLE` daemon | minimal | `3.79 MiB` Commit / `1.83 MiB` WSPriv / `38` DLLs |
| Win11 active shader RAM (`2880×1800` Intel Xe, `v2.4.2`) | `<= 28 MiB` | **`2.73–3.29 MB`** active / **`0.40–0.55 MB`** occlusion auto-paused (down from `152.7 MB`) |
| Win11 `STATIC_WARP_DCOMP` (`26H2` raised `Progman`, `2880×1800`) | 100% DWM visible / `< 2 MiB` WSPriv | **100% visible on `Progman`**, **`0.20–0.84 MiB` settled WSPriv** (`0.695 MiB` post-30m `2880×1800` soak), `igc64=False` |
| Win11 cold legacy FXC compile | `< 1 s` | **`~451–634 ms`** wall (`~30–213 ms` net FXC; ~20x faster than `~10.6 s`) |
| Win11 warm `aurora` switch (`2s` D3D11 grace) | `< 35 ms` | **`22.0 ms`** (`12.8×` faster than `281.2 ms` cold) |
| Win11 `BP_GRAPHICS_MAX_REUSE = 48u` (Phase 3 30m soak) | flat commit, `0` leaks | **`223.434 MiB`** steady `PrivateBytes` (vs `1,049.688 MiB` pre-fix), OLS **`+0.094 MiB/min`**, `0` GDI/USER/thread leaks |
| Win11 sustained `@ 2880×1800` SOTA FX (Phase 4 30m soak) | `~60 fps` / flat RAM | **`57.17 FPS`** mean across `79` holds (`54.38–58.30 FPS`, `100,580` frames), OLS **`-0.0671 MiB/min`**, settled **`0.695 MiB` WSPriv** |
| Win11 cumulative 4-phase aggressive stress soak | `0` crashes / `0` leaks | **`120.43 min`** (`Phase 1` 30.12m + `Phase 2` 30.17m + `Phase 3` 30.02m + `Phase 4` 30.12m), `0` crashes, `0` hangs, `0` errors |
| All 98 active FX (`rastra fx-qa --all`) | `98/98 PASS`, `0` NaN, `0` warn | **`98/98 PASS`** Mac Metal (`max_msl = 41,414 B`, `0` `-Wall -Werror`) + Win11 `D3DCompile /O1` (`max_hlsl = 37,610 B`, `0` FXC warn) |
| Live Win32 UI click-through (`windows-ui-clickthrough.ps1`) | `59/59 PASS` | **`59/59 PASS`** across all 6 suites (`blade`, `library`, `filters`, `studio-saved`, `studio-fx`, `displays`) in `172.2 s` |
| Headless GUI (`1280×760@2x`) | `<= 45 MiB`, arena `< 384 KiB` | **`PASS`** Mac (`62.5%` Clay, `245,824/393,216 B`) & Win11 (`33.8 MiB` GPU, `64.6%` Clay) |
| Static wallpaper CPU / GPU & Preview SSD writes | `0.00%` / `0.00%` / `0 B/s` | `0.00%` CPU / `0.00%` GPU / `0 B/s` (ABI v3 in-memory ring) |
| Test suite & warnings | `0` warnings | **`778 passed`** macOS `v2.4.2` / **`755 passed`** Win11 (`v2.4.0` MT #27), `0` clippy & `0` MSVC `/W3` warnings |

## Install & Verification (Open Distribution Only)

Rastra ships exclusively through open channels without Mac App Store or paid code-signing certificates.

- **GitHub Releases**: download `.dmg` / `.tar.gz` (macOS `arm64`), `.zip` (Windows 11 `x64`), and unified `SHA256SUMS.txt`.
- **Package-manager release manifest templates (`2.4.2`)**:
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

Windows 11 repeatable benchmark, UI click-through & stress soak scripts:

```powershell
.\scripts\windows-memory.ps1 -Strict -SoakCycles 10
.\scripts\windows-fx-perf.ps1 -Frames 5
.\scripts\windows-fx-quality.ps1
.\scripts\windows-ui-clickthrough.ps1 -Suite displays   # blade|library|filters|studio-saved|studio-fx|displays
.\scripts\windows-stress-phase1.ps1 -DurationMinutes 30 # phases 1..4 (120.43 min cumulative verified)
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

See [docs/wiki/README.md](docs/wiki/README.md), [docs/DESIGN.md](docs/DESIGN.md), [docs/adr/README.md](docs/adr/README.md), and `v2.4.0` QA/stress reports in [docs/qa/](docs/qa/).

## License

Licensed under the [MIT License](LICENSE) (`SPDX-License-Identifier: MIT`). Upstream dependencies retain their original licenses.
