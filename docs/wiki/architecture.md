# Architecture (`v2.4.2`)

## Cargo Workspace (ADR-0006b .. ADR-0013)

Rastra is a **single Cargo workspace** (`MSRV 1.88`) compiling to **one release binary** (`rastra` / `rastra.exe`: **`3.62 MiB`** on macOS arm64 `v2.4.2`, **`4.19 MiB`** on Windows 11 x64 [`v2.4.0` MT #27]; `<= 5.5 MiB` target, `<= 10 MiB` ceiling) with a `daemon` subcommand and daemon-hosted system tray (`0.0 MiB` GUI when closed).

```text
rastra (bp-app, entry binary + gui/* workers + fx-qa / shader-qa)
  ├── bp-core      (.pkg/.tex/scene/project parsers, naga WGSL->MSL/HLSL, 95 curated shaders,
  │                 98 active FX (29 single-mode legacy + 69 modular) + fx_pack LZ4 + transitive
  │                 WGSL pruner + 256B FxParams v2, transition.rs, depth_engine, video_submission, IPC v1)
  ├── bp-catalog   (Catalog v1 + LZ4 v2, 187-concept search, Wallhaven/Space/Anime/Alpha
  │                 connectors, 32-pass URL hardening, ContentPurity, license whitelist, 2 GiB LRU cache + buckets)
  ├── bp-importers (ISF/Shadertoy -> WGSL converters, retro palette importer)
  ├── bp-host      (build.rs compiles host/native/* via cc; safe FFI over bp_host.h ABI v3)
  ├── bp-ui        (clay.h 384 KiB static arena, 120Hz springs, 5 WCAG AA themes, 3 views)
  └── native: host/native/{macos,windows,ui}/* (70 C23/ObjC files, <= 350 LOC per file)
```

Legacy Blood `v0.0.19` baseline is permanently archived on git tag `v1.0.0-blood-rc1` (`4603e53`).

## Process Model (ADR-0005, retained)

- One persistent per-session daemon (`rastra daemon`) owns all monitors, pause policies, renderers, and FX pipelines. Both the floating Control Center GUI and CLI act as thin `bp-ipc v1` clients.
- `play --daemon` and GUI Apply spawn the daemon only when its Unix socket / Named Pipe is unavailable, wait up to 2 seconds for readiness, then send `apply`.
- Normal `stop` sends IPC only. `stop --force` validates the canonical executable path and process start time before sending a signal.
- Closing the GUI releases its process memory immediately (`0.0 MiB`) while wallpapers keep running in the daemon.

```mermaid
flowchart LR
  GUI["Control Center (clay.h, 384 KiB arena, on-demand)"] -- "JSON-lines IPC v1" --> D
  CLI["CLI rastra"] -- "JSON-lines IPC v1" --> D
  D["rastra daemon (1 per session, all monitors)"] --> P["Event-driven Policy (occlusion, power, fullscreen, sleep)"]
  D --> R["Per-monitor Renderers (STATIC_DIB / Shader / Video / Web / Scene / Image) + FX Post-Pass"]
  R --> M["macOS: CAMetalDisplayLink, AVQueuePlayer, Metal FX/Scene, WKWebView"]
  R --> W["Win11: STATIC_WARP_DCOMP / STATIC_DIB + /DELAYLOAD, D3D11 (2s grace, MAX_REUSE=48), IMFMediaEngineEx, HLSL FX/Scene, WebView2"]
  A["Autostart (LaunchAgent / HKCU Run)"] --> D
```

## File Map (`v2.4.2`)

### `crates/bp-core/` — Core parsers, FX, shaders & naga pipeline

- `.pkg` zero-copy index parser + traversal-safe extractor (`PKGV0001`/`PKGV0002`, `512 MiB` copy cap)
- `.tex` parser with direct `BC1/BC2/BC3` compressed GPU pass-through (`256 MiB` preflight cap)
- `project.json`/`scene.json` tolerant parsers (`256 MiB` cap), `WallpaperConfig` (default `render_scale = 1.0`, unified `win_retry` backoff), `depth_engine` (optional on-demand `Depth-Anything-V2-Small` 2.5D depth maps), `video_submission`, and `bp-ipc` v1 NDJSON schema
- **naga WGSL -> MSL & HLSL SM 5.0** pipeline for all **95** curated shaders (`shader_catalog.rs`, 5 removed weak shaders kept as `LEGACY_ALIASES`)
- **98 Active SOTA GPU FX (`effects.rs`, `fx_pack.rs`, `shaders/fx/`)**: `29` single-mode legacy + `69` modular modes with 256-byte `FxParams` v2 (`CMYK` tombstoned -> `Halftone`, `FxParams::from_v2` LIVE motion fix), transitive WGSL helper pruner (`prune_wgsl_helpers`, Win11 cold FXC `~10.6 s -> ~451–634 ms`), 5-tap Catmull-Rom bicubic sampling (`fx_sample_bicubic`, `fx_dark_guard`, `fx_sample_peak_cell` in `effects.rs` + per-mode Catmull-Rom/dark-guard helpers in `shaders/fx/modes/*.wgsl`), `v2.4.1` distinct 3D depth-parallax `living_scene` (`mode == 25`) vs `water_flow` (`mode == 26`), zero local `array<` GPU spills, `max_msl = 41,414 B` and `max_hlsl = 37,610 B`
- `transition.rs` shader generator (`350 ms` dew/wipe/bayer, bitwise `tr_bayer8` with zero array spills)

### `crates/bp-catalog/` — Open 4K/8K content platform & discovery

- Legally-clean `MIT` built-in catalog (`catalog/v1/index.json` 59 entries + LZ4 `catalog/v2/` with lazy shards; whitelist `US-PD`/`CC0-1.0`/`CC-BY-4.0`/`MIT`; strict rejection of `CC-BY-SA`/`CC BY-NC-SA`)
- Built-in verified sources: hardened `SPACE` feeds (`space_feeds.rs`: ESA Webb/Hubble/ESO + NASA), AIC IIIF, The Met Open Access, Wikimedia Featured, Cleveland Museum of Art, NGA, SMK, Wellcome Collection, local read-only Apple Aerials & Steam Workshop `431960` scanners
- Live community discovery: `WALLHAVEN` (enabled by default in UI, infinite pagination + optional personal API key), `ANIME` (`konachan.net`/`konachan.com`), and `ALPHA` (Alpha Coders BYOK). `POLY` (Poly Haven) removed from active Library tabs and discovery in `v2.3.1`
- Global **`ContentPurity`** (`SFW | SKETCHY | NSFW`) + fail-closed `FEED: ALL | ONLY NSFW` mode (active only under `NSFW`: Wallhaven `purity=001`, Konachan `rating:explicit`, AlphaCoders) with unconditional illegal-tag bans and 32-pass fail-closed percent-decoding (`percent_decode_fixpoint_checked` at 5 sites + 32-pass per-layer loop in `byok::marker_rating`)
- Bilingual 187-concept precision search (`search.rs`, `search/parse.rs`, `search/dictionary.rs`)
- `2 GiB` LRU disk cache with streaming `SHA-256` and dedicated v2 buckets (`manifest`, `search_response`, `tag_proof`, `thumbnail`)

### `crates/bp-importers/` — Local shader & palette importers

- **ISF (`.fs`) -> WGSL** and **Shadertoy (`mainImage`) -> WGSL** local converters validated via `naga::front::wgsl::parse_str` (with UTF-8 BOM handling). ZERO bundled `CC BY-NC-SA` shaders.
- **Retro Palette Importer**: `.hex` (Lospec), `.gpl` (GIMP), `.pal` (JASC/RIFF) -> `[u8; 3]` tables (`2..=64` colors, `<= 64 KiB` cap).
- `#![forbid(unsafe_code)]`, minimal deps (`naga` + `serde_json`), `<= 512 KiB` shader source cap, `MAX_NESTING_DEPTH = 64`, `116` Cargo tests (`100` unit + `16` in `community_shaders.rs`).

### `crates/bp-host/` — Native FFI wrapper

- `build.rs` using `cc` crate compiling `host/native/macos/*.m` and `host/native/windows/*.c` (`<= 350` LOC per file, `0` MSVC `/W3` warnings)
- Safe Rust FFI over `host/native/bp_host.h` (ABI v3 additive functions)

### `crates/bp-ui/` — `clay.h` UI engine

- **`clay.h`** (C99 single-header, **`384 KiB` static arena**, zero `malloc`) layout engine (`64.60%` peak utilization under headless churn)
- `gui_motion` (`120Hz` critically-damped Bauhaus springs, `180ms` theme crossfade, header `[ A/B ]`, magnetic detents, Drag-and-Drop drafting overlay)
- 5 WCAG AA contrast-guarded themes (`ensure_contrast_color`: `7.0` ink / `4.5` muted / `3.0` accents/borders), 7 Library tabs, 1-click `ContentPurity` pill + decluttered `FILTERS` popover (`FEED: ALL | ONLY NSFW` shown only under `NSFW`), dynamic `KIND` row, `5×2` Studio FX matrix with `CLEAR` always pinned at slot 0 of every category page (incl. `2×4` `LIVE` grid), contextual retro palettes, `LAUNCH AT LOGIN`, `APPLY / SAVING / APPLIED`, and isolated `Ctrl/Cmd+1/2/3/F` shortcuts
- Thin unified native GPU presenter `host/native/ui/{bp_ui_metal.m, bp_ui_metal_preview.m, bp_ui_d3d11.c, bp_ui_d3d11_preview.c, bp_ui_d3d11_compiler.c}` (`BP_UI_D3DCOMPILE_OPT_L1 = 0u` `/O1`, `compile_pending` preserved across target reallocation for 1-click cold FX apply on both Metal and D3D11, `2x BGRA8` swapchain, `1/4`-res Kawase blur, `64×64` blue-noise grain, `1024×1024` `R8` glyph atlas)

### `crates/bp-app/` — Single release binary & QA runners

- `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`
- `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` and 10 MSVC `/DELAYLOAD` DLL entries (`crates/bp-app/build.rs`) on Windows 11
- `gui/*` async runtime (`wallhaven_worker`, `thumb_cache`, `thumb_worker`, `ApplyWorker`, `MasterResolver`) with `commit_gate` publish-after-purge barriers, persisted fail-closed `NonSfwLedger` (`non_sfw_ratings.json`), opt-in `RASTRA_UI_TEST_INSPECT_FILE` test hook, and decoupled `TogglePause` / Studio preview (`manual_paused` toggled independently of read-only `daemon_auto_paused`)
- Built-in QA runners: `fx-qa --all` (all **98** active FX: 29 legacy + 69 modular) and `shader-qa` (95 shader gallery verification)

### `shaders/community/` — 12 Curated Architectural WGSL Shaders

Part of the 95 curated shaders; every `.wgsl` compiles cleanly through `naga` to BOTH MSL and HLSL SM 5.0 (verified by `16` tests in `crates/bp-importers/tests/community_shaders.rs`):

| Shader | Theme | Description |
|---|---|---|
| `monolith_beam.wgsl` | Twilight Slate | Monolithic vertical light beam, coral accent edge |
| `limestone_silk.wgsl` | Limestone Braun | Flowing silk-like limestone waves, ochre hairline |
| `alpine_mist_layers.wgsl` | Morning Mist | Layered alpine mist with parallax drift |
| `blueprint_iso_grid.wgsl` | Blueprint Fog | Isometric drafting grid, cobalt lines |
| `celadon_dew_ripples.wgsl` | Celadon Sage | Concentric dew ripples, brass accent ring |
| `bauhaus_kinetic_planes.wgsl` | Bauhaus primary | Kinetic geometric planes in primary colors |
| `swiss_horizon_dither.wgsl` | Swiss International | Horizon bands with Bayer 4×4 dithering |
| `travertine_caustics.wgsl` | Travertine | Domain-warped caustic light over stone |
| `mineral_strata.wgsl` | Mineral geological | Horizontal sedimentary strata layers |
| `paper_grain_field.wgsl` | Paper texture | Multi-scale paper fiber grain field |
| `orbital_arc_sweep.wgsl` | Orbital mechanics | Sweeping orbital arcs with light trails |
| `smoked_slate_aurora.wgsl` | Smoked Slate | Soft aurora curtains over dark slate |

### `host/native/` — Native OS/GPU layer (`<= 350` LOC/file)

All C/ObjC lives ONLY in `host/native/` (including `host/native/ui/`). ABI changes to `host/native/bp_host.h` require an ADR and review.

- **macOS** (`host/native/macos/*.m`): `BpWallpaperWindow` at `kCGDesktopWindowLevel + 1`, `CAMetalDisplayLink`, `AVQueuePlayer`/`AVPlayerLooper`, Metal FX & scene compositor, hardened `WKWebView`, `NSStatusItem` tray, `NSOpenPanel`, `NSHapticFeedbackManager`.
- **Windows 11** (`host/native/windows/*.c`):
  - **Hybrid `STATIC_WARP_DCOMP` / `STATIC_DIB` & `/DELAYLOAD`**: `bp_win_static_dcomp.c` presents static images & static FX via single-present WARP DirectComposition on `24H2/26H2` raised `Progman` (`0.20–0.84 MiB` settled `WSPriv`, `igc64=False`); `bp_win_static.c` retains exact-size RB-swizzle `STATIC_DIB` on classic `WorkerW` (`23.77 MiB` Commit, `0.176 MiB` `WSPriv`, `39` DLLs); `bp_win_delay.c` provides SEH-safe System32-pinned probes for 10 `/DELAYLOAD` DLLs.
  - **Grace reuse, bounded generation rotation, occlusion auto-pause & active-shader RAM diet (`v2.4.2`)**: `bp_win_graphics.c` (`346` LOC) reuses `ID3D11Device` across a `2s` grace window (`22.0 ms` warm `aurora` switch vs `281.2 ms` cold), rotates device generations at `BP_GRAPHICS_MAX_REUSE = 48u` (`ADR-0013`), and provides `bp_win_device_trim()` / video-safe `bp_win_device_trim_dxgi()`; `bp_win_loop.c` (`342` LOC) trims active-shader working set after `5s` settle (`BP_WIN_ACTIVE_TRIM_SETTLE_US`) and compiler unload (`152.7 MB -> 2.73–3.29 MB` active / `0.40–0.55 MB` paused on Predator Win11 `2880×1800` Intel Xe); `bp_win_occlusion.c` (`219` LOC) runs per-monitor Z-order maximized/fullscreen occlusion checks (`mi.rcWork`, `IsZoomed`, `DWMWA_EXTENDED_FRAME_BOUNDS`, `Win+D` `SHELLDLL_DefView` stop, 5 `SetWinEventHook` ranges + `1s` active fallback); `bp_win_image_cache.c` trims cached RGBA buffers after `2s` idle.
  - **GPU / Video / Web / Shell**: supervisor HWND + `TaskbarCreated`, DirectComposition + D3D11 flip swapchain, `IMFMediaEngineEx`, dynamic `LoadLibraryExW` `d3dcompiler_47.dll` with `/O1` and DXBC cache, Named Pipe IPC with canonical mutex, zero-DLL WebView2, `Shell_NotifyIconW` tray, `IFileOpenDialog`.
- **ABI v3 additions** (`host/native/bp_host.h`, frozen 0-diff vs `origin/main`): `bp_host_render_preview_rgba`, `bp_host_decode_scaled_rgba`, `bp_host_http_download`, `bp_host_open_file_dialog`, `bp_host_haptic_tick`, `bp_host_prefers_reduced_motion`, plus additive Studio depth upload `bp_ui_presenter_upload_depth_r8` (`bp_ui.h`).

### Scripts, Packaging & CI

- `scripts/`: `build-macos.sh`, `build-windows.ps1`, `package-macos.sh`, `package-windows.ps1`, `windows-smoke.ps1`, `windows-memory.ps1`, `windows-fx-perf.ps1`, `windows-fx-quality.ps1`, `windows-ui-clickthrough.ps1`, `windows-stress-phase1..4.ps1`, `curate-catalog.py`, `update-manifests.py`.
- `.github/workflows/`: `ci.yml` (`native-hygiene`, `macos-arm64`, `windows-2025`), `release.yml` (`version`, `verified-artifacts`, `release`).
- `packaging/`: Homebrew Cask, WinGet 1.6.0, and Scoop manifests (`2.4.2`).
