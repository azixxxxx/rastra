# ADR-0010: Rastra v2.0 — Crisp HiDPI/Fullscreen, Live WYSIWYG Studio FX (24+), 100 Gallery Shaders, Instant Wallhaven & Clean Library

- **Status**: Accepted (Architecture Council: Claude Opus 5.5 + Gemini Carbon + Mistral 5 Flash + Gemini Neon; backed by 20-Domain Full-Codebase Mega-Audit `A01`–`A20`)
- **Date**: 2026-12-26
- **License**: MIT (`LICENSE`)
- **Supersedes / Extends**: [ADR-0006b](0006-rust-core-clay-ui-and-extreme-optimization.md), [ADR-0008](0008-host-abi-v3-native-helpers.md), [ADR-0009](0009-catalog-v2-precision-search-and-virtualized-library.md) (shader count amended from 100 to 95 by [ADR-0011](0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md))

## 1. Context & Verified Production Defects

Live testing of `v1.1.0` (`8fa2a07`) on **Windows 11 `2880x1800` @ 200% DPI** plus a 20-thread full-codebase audit (`958 KB`, `260/260` files) uncovered critical structural defects that headless single-size renders missed:

1. **Windows 11 144p Blur, Broken Maximize & Disabled Scissor Clipping (`A01`, `A16`, `A20`)**:
   - `rastra.exe` embeds no Win32 `PerMonitorV2` manifest (`assets/icon.rc` has only the icon), so both GUI and daemon run DPI-unaware (`GetDpiForWindow == 96`, DWM bilinearly upscales 2x).
   - `D3D11_RASTERIZER_DESC.ScissorEnable == FALSE` in `host/native/ui/bp_ui_d3d11.c`, silently disabling all scissor clipping on Windows.
   - `bp_ui_presenter_window_size()` returns stale cached `p->width / p->scale` instead of live `GetClientRect` + `GetDpiForWindow`, causing maximize/resize to draw into the top-left quadrant surrounded by black void.
   - Missing `WM_DPICHANGED`, `WM_GETMINMAXINFO`, modal resize redraw, `hCursor`/`hIcon`, and `ScreenToClient` on `WM_MOUSEWHEEL`; uninitialized Kawase `ba`/`bb` blur targets cause left-edge striped artifacts; glyph quads lack pixel snapping & `2048x2048` HiDPI atlas sizing.
2. **macOS Metal Presenter & Daemon P0s (`A02`, `A18`, `A19`)**:
   - Transient `nextDrawable == nil` (minimize, Space switch, Stage Manager) returns an error from `present()`, terminating the GUI with `exit_code = 1`.
   - Unsynchronized CPU writes (`replaceRegion:`) into `MTLStorageModeShared` atlas/images with 2 frames in flight; `os_unfair_lock` held across blocking `waitUntilCompleted` and sync MSL compilation; missing `@autoreleasepool` and `windowDidChangeBackingProperties:`.
   - `bp_web_pause_script` omits a 4th `%@` format arg (UB/`EXC_BAD_ACCESS`); `params_len > 4096` in `bp_host_render_shader_png` throws uncaught Metal exception; Web wallpapers stay permanently hidden after pause/sleep (`orderOut` deadlock).
3. **UI State, Layout & Interaction Crashers (`A03`, `A04`, `A05`)**:
   - Shared `scroll_y` across Library and Studio causes a guaranteed `index out of bounds` panic (release `abort`) when switching to Studio after scrolling Library.
   - `views.rs:595` conflates `selected || hovered`, drawing simultaneous `APPLY | FX` badges on two cards; floating glass slabs/popovers lack hit blockers (click-through); zero text ellipsis cuts titles mid-word; `GuiState.status` is never rendered; `Enter` in Search applies a wallpaper; `MAX_VISIBLE_CARDS = 32` creates empty bottom holes on tall/maximized viewports.
4. **No Live Studio FX Preview & Windows 60x/sec `D3DCompile` Stall (`A05`, `A08`, `A17`)**:
   - Studio preview passes only 16B base shader params and completely ignores `FxConfig` (ASCII/Halftone/Dither/CRT/etc.) and ignores selected Images/Videos.
   - Windows Studio preview (`bp_win_preview.c`) compiles HLSL twice every 33ms, churns D3D11 resources, and performs a ~20 MiB synchronous GPU->CPU `Map` readback every frame.
   - `FxParams` 64B layout is full (`contrast=1.0002` hack); dead `generate_fused_shader_fx_wgsl` diverges from live daemon FX.
5. **Wallhaven Stall & Museum-Junk Catalog (`A06`, `A11`, `A12`, `A13`)**:
   - `WALLHAVEN` tab defaults to `wallhaven_enabled = false` (blank on click); `wallhaven.rs` emits 1 anchor term and serially executes up to 24 `/w/{id}` fetches at `1500 ms` spacing (`36–60s` stall), holding global `LIMIT` mutex across blocking HTTP I/O.
   - `catalog/v2` is polluted with museum artifacts (swords, stone eyes, textile scraps, Wellcome medical scans); `catalog/v1` has 12/12 dead Met 302 links, US Navy press photos, and non-space NASA HQ press shots; `BoundedBucket::evict_lru` has a double `Vec::remove` OOB panic; `ThumbWorker` is single-threaded.
6. **Core Native/FFI/Security P0s (`A10`, `A14`, `A15`, `A16`, `A20`)**:
   - `LiveHost::http_download_ex` moves `CString` after `.as_ptr()` (Stacked Borrows UB); Windows `bp_host_current_exe_path` OOB write when `cap == 1`.
   - Windows daemon `bp_win_display_fullscreen` fails to exclude `Progman`/`WorkerW`/`SHELLDLL_DefView` (clicking desktop pauses wallpaper!); Tray «Open Studio» passes spurious empty `""` argv; idempotent `tray: true` breaks `NIM_ADD`; DXGI device-lost recovery never drops dead shared device.
   - `project.json` unsanitized `file`/`preview` allows local path escape; ISF importer infinite loops on empty `NAME: ""`; `shaders` reversed `smoothstep(-0.1, -0.3, ...)` triggers WGSL/MSL UB; `release.yml` omits `catalog/v2` and publishes old license string.
   - Native LOC bypass: `bp_ui_d3d11.c` (lines up to 1,158 cols) and `bp_ui_metal.m` (up to 778 cols).

## 2. Locked Architectural Decisions (Rastra v2.0)

### D1. Strict Native Hygiene & Readability Invariant
- Every `.c` / `.m` file in `host/native/` MUST satisfy BOTH **`<= 350` LOC** AND **`<= 160` characters per line** (enforced in CI/lint). Split oversized presenter files cleanly into focused modules (`bp_ui_win_window.c`, `bp_ui_d3d11.c`, `bp_ui_d3d11_preview.c`, `bp_ui_mac_window.m`, `bp_ui_metal.m`, `bp_ui_metal_preview.m`).

### D2. Crisp Native HiDPI & Fullscreen/Maximize Parity (Win11 + macOS)
- **Win32 Manifest**: Add `assets/rastra.manifest` declaring `PerMonitorV2` (`dpiAwareness` + `dpiAware=true/pm`) and embed into `rastra.exe` via `assets/icon.rc` + `crates/bp-app/build.rs` so BOTH GUI and daemon initialize DPI-aware before any HWND/COM/WebView2 call. Add runtime `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)` fallback.
- **Win32 D3D11 Presenter (`bp_ui_win_window.c`, `bp_ui_d3d11.c`)**:
  - Enable `D3D11_RASTERIZER_DESC.ScissorEnable = TRUE`.
  - `bp_ui_presenter_window_size()` reads live `GetClientRect` + `GetDpiForWindow` every call; `gui.rs` reconciles `(viewport_w, viewport_h, ui_scale)` on every frame before layout.
  - Handle `WM_DPICHANGED` (`SetWindowPos` + atlas rebuild), `WM_GETMINMAXINFO` (scaled `1120x680` min), `WM_ENTERSIZEMOVE`/`WM_EXITSIZEMOVE` live redraw timer, `WM_MOUSEWHEEL` (`ScreenToClient`), `hCursor` (`IDC_ARROW`), `hIcon`/`hIconSm` (resource ID 1), `F11` borderless fullscreen toggle, and `DXGI_ERROR_DEVICE_REMOVED` recovery.
  - Clear Kawase blur targets `ba`/`bb` in `bp_ensure`; raise glyph atlas to `2048x2048` at `scale >= 1.5`; pixel-snap glyph quads with `D3D11_FILTER_MIN_MAG_MIP_POINT`.
- **macOS Metal Presenter (`bp_ui_metal.m`, `bp_ui_mac_window.m`)**:
  - Transient `nextDrawable == nil` or zero bounds returns `BP_UI_OK` (skip frame cleanly, NEVER exit GUI!).
  - Add `@autoreleasepool` in C FFI entry points, handle `windowDidChangeBackingProperties:`, synchronize atlas/image updates across in-flight frames (ring/staging or fence), move `bp_preview_read_luma` off `os_unfair_lock` + main-thread `waitUntilCompleted`, fix Retina `border_w` scaling parity, and fix `bp_ui_generate_blue_noise_64` Clang 21 arm64 miscompile (`volatile` or `-fno-vectorize`/scalar loop).

### D3. Zero-Crash `bp-ui` Core & Bauhaus Design Polish
- Separate `scroll_y` per view (`library_scroll_y`, `studio_scroll_y`) + strict clamping in Studio Swiss Index (eliminates `A03-01`/`A04-01` crash).
- Hover-only `[ ▶ APPLY | FX ]` badge (never conflate `selected || hovered`), hit-blocker regions on all floating slabs/popovers/blades/modals, word-safe ellipsis helper (`bp-ui/src/text_fit.rs`), dynamic `MAX_VISIBLE_CARDS = 64` (no bottom holes at `2880x1800`), live toast/status pill rendering `GuiState.status`, fixed Search `Enter`/focus behavior, and wired `AUTO ADAPT TO WALLPAPER` luminance updates.
- Scale Studio FX slab cleanly (category tabs: `STYLE` / `BLUR` / `OPTICS` / `ANALOG` + sliders + active toggles) to fit **24+ FX** inside `docs/DESIGN.md` 0px Bauhaus geometry without overlapping Swiss Index or Command Blade.

### D4. Unified Live WYSIWYG Studio FX + `FxParams v2` (256 B) + 24+ Effects
- **Delete** dead divergent `generate_fused_shader_fx_wgsl`.
- **Expand `FxParams` to `256 B` (`16 x float4`)** defined from ONE canonical Rust table (`crates/bp-core/src/effects.rs`) emitting identical `float4`-only WGSL/MSL/HLSL structs (zero `float3`/scalar array padding drift, verified by offset golden tests).
- **24+ Studio & Desktop Effects** (all compiled via `naga` WGSL -> MSL + HLSL, every effect tagged `animated: bool` so static source + static FX keeps `0.00%` CPU):
  - **Stylize (primary)**: `Clean`, `ASCII`, `Matrix Rain` (falling katakana/ASCII digital rain with luma mask & phosphor trail), `Halftone`, `CMYK Halftone`, `Bayer Dither`, `Blue-Noise Dither`, `Quantize`, `Pixel Mosaic`, `Duotone`, `Posterize`, `Ink / Sobel`, `Thermal`.
  - **Blur & Optics (single-pass + dual-Kawase linear pyramid)**: `Gaussian Blur`, `Frosted Glass` (blur + micro-jitter + grain), `Tilt-Shift`, `Radial / Zoom Blur`, `Bloom`, `Halation`, `Orton Glow`, `Liquid Refraction`, `Kaleidoscope`.
  - **Analog & Finish modifiers**: `CRT`, `VHS` (chroma bleed + tracking), `Glitch`, `Chromatic Aberration`, `Film Grain`, `Vignette`, `Split Compare`.
- **Live WYSIWYG Studio Preview (Zero CPU Readback on BOTH OSes)**:
  - Additive presenter ABI `bp_ui_presenter_render_preview_ex(...)` in `bp_ui.h` implemented in BOTH `bp_ui_metal_preview.m` AND new `bp_ui_d3d11_preview.c` (on presenter's `p->dev` with `D3D11_CREATE_DEVICE_VIDEO_SUPPORT` + `ID3D10Multithread`, cached compiled shaders/DXBC — ZERO per-frame `D3DCompile`, ZERO 20 MiB CPU readback!).
  - Supports **Shader -> FX**, **Selected Image -> FX**, AND **Local Video Frame -> FX** live in Studio before pressing `APPLY`!

### D5. 100 Gallery-Grade Procedural WGSL Shaders + Real GPU Thumbnails
- Shared `shaders/rastra_std.wgsl` prelude: hash, simplex/gradient noise, fixed-octave fbm, curl/domain warp, SDF primitives, Oklab palettes, AgX/ACES tonemapping, mandatory anti-banding dither, `fwidth` AA, `min(res)` aspect invariance, safe clamped `smoothstep`.
- **100 curated distinct shaders** across **10 visual schools** anchored on the user's 8 favorite aesthetics (`Limestone Silk`, `Blueprint Flow`, `Nebula`, `Kinetic Grid`, `Cobalt Ripple`, `Terracotta Dunes`, `Monolith Beam`, `Blueprint Iso Grid`) — cutting noisy/low-craft fillers and replacing them with calm, architectural, optical, atmospheric, topographic, celestial, risograph, fluid, kinetic, and tactile material studies.
- Compress bundled WGSL payloads with `lz4_flex` in `crates/bp-core` so all 100 shaders add `< 120 KiB` to the release binary (keeping binary `<= 5.5 MiB`).
- Add `rastra shader-qa` CLI gate verifying all 100 shaders compile to MSL + HLSL, pass NaN/black/luma/dHash-dedup checks, and render crisp **real GPU thumbnails** (`384x216`) for Library cards (cached to disk, never blurry synth tiles).

### D6. Zero-Junk Curated Library, Instant Wallhaven, Parallel Thumbs & Community Video Submissions
- **Kill Museum Junk (`catalog/v2`)**: Drop Wellcome entirely; drop all museum object classifications (arms/armor, textiles, ceramics, coins, sculptures, document scans) and dead Met 302 / AIC 403 / US Navy press photos; curate a genuinely **wallpaper-grade** open pack (verified high-res NASA/Webb/ESA PD/CC-BY-4.0 space & earth, Wikimedia Featured landscapes/architecture/nature, curated ukiyo-e & atmospheric fine art with live HTTP 200 verification and strict license attribution), plus bundle `catalog/v2` in GitHub Releases!
- **Instant Native-Style Wallhaven**:
  - Clicking `WALLHAVEN` tab immediately enables and loads `sorting=toplist&topRange=1M&categories=111&purity=100&atleast=1920x1080` in **1 single HTTP request (`< 500ms`)** with **0** `/w/{id}` proof calls!
  - Natural wallhaven.cc search pass-through (`q`, `sorting` = Toplist/Hot/Relevance/Favorites/Random, `categories` = General/Anime/People, `atleast`, `ratios`, `colors`, infinite scroll pagination).
  - Lightweight non-blocking **RU -> EN helper** (translates Cyrillic keywords cleanly with a removable chip, never returning false `NO EXACT MATCHES`); optional `EXACT TAGS` toggle OFF by default.
  - Non-blocking rate limiter (NEVER holds global `LIMIT` mutex across blocking HTTP I/O, recovers cleanly from poison/cancel).
- **Parallel Thumbnail Pool + Safe Cache**:
  - Upgrade `ThumbWorker` to a 4–6 worker parallel HTTP + decode pool (bounded per-host concurrency `<= 2`, generation-cancelled, visible-first).
  - Fix `BoundedBucket::evict_lru` double `Vec::remove` OOB panic and use unique temp filenames in `v2_cache.rs` (`meta.<pid>.<seq>.tmp`) to eliminate cross-thread rename races.
- **Local Video Import + Moderated Community Video Submissions**:
  - Persist imported local videos (`.mp4`/`.mov`/`.webm`) in Library with native poster frame extraction and live Studio FX preview!
  - Add clean local submission packager (`rastra submit-video <path>` + GUI button in Library `+ IMPORT / SUBMIT`): validates video locally (duration `<= 60s`, size `<= 256 MiB`, codec/dims, streaming SHA-256, CC0/CC-BY-4.0 license attestation, zero local paths/PII), outputs `submission.json` + poster, and opens a prefilled GitHub Issue template (`.github/ISSUE_TEMPLATE/video-submission.yml`) for maintainer moderation (`-map_metadata -1` GPS strip + signed community manifest with real `SignatureVerifier`).

### D7. Wave Execution Plan (Zero File Overlap per Wave; 1 Agent = 1 Worktree)

| Wave | Branch | Exclusive Ownership | Lead / Reviewers |
|---|---|---|---|
| **W1-A** | `feat/v200-win-mac-hidpi-fix` | `assets/{icon.rc,rastra.manifest}`, `crates/bp-app/build.rs`, `host/native/ui/{bp_ui.h,bp_ui_d3d11.c,bp_ui_win_window.c,bp_ui_d3d11_shaders.h,bp_ui_dwrite_c.h,bp_ui_metal.m,bp_ui_mac_window.m,bp_ui_metal_shaders.h,bp_ui_assets.h}` | Step 5 + Mistral `max` G6 (Predator Win11 + Mac) |
| **W1-B** | `feat/v200-ui-polish-and-core-p0s` | `host/native/ui/bp_ui_clay.c`, `crates/bp-ui/**`, `crates/bp-host/**`, `host/native/bp_host.h`, `crates/bp-core/src/{pkg,project,scene,web,ipc}.rs`, `crates/bp-importers/**` | Gemini Helium + DeepSeek 1214 G6 |
| **W1-C** | `feat/v200-native-daemon-p0s` | `host/native/windows/bp_win_{daemon,dcomp,loop,tray,json,query,ipc,graphics,media,web,http}*.{c,h}`, `host/native/macos/bp_mac_{daemon,desktop,ipc,tray,media,web,scene,http,runtime}*.{m,h}` | Step 5 / Gemini Carbon + Mistral `max` G6 (Predator + Mac) |
| **W1-D** | `feat/v200-instant-wallhaven-clean-catalog` | `crates/bp-catalog/**`, `scripts/curate-catalog.py`, `catalog/v1/*`, `catalog/v2/*`, `crates/bp-core/src/catalog_builtin.rs`, `crates/bp-app/src/gui/{wallhaven_worker,thumb_worker,thumb_cache}.rs`, `crates/bp-app/src/catalog_runtime.rs` | GPT-6.3 Astra / DeepSeek 1214 + Mistral `max` G6 |
| **W2-A** | `feat/v200-fx-24-and-live-studio-preview` | `crates/bp-core/src/{effects,transition}.rs`, `host/native/ui/{bp_ui_d3d11_preview.c,bp_ui_metal_preview.*}`, `host/native/{windows/bp_win_fx.c,macos/bp_mac_fx.m}`, `crates/bp-app/src/gui/studio_preview.rs`, `crates/bp-app/src/gui.rs` (rebase on W1) | Gemini Carbon + Step 5 + Mistral `max` G6 |
| **W2-B** | `feat/v200-100-gallery-shaders` | `shaders/**`, `crates/bp-core/src/shader.rs`, `crates/bp-app/src/commands.rs` (`shader-qa`, GPU shader thumbs) | Gemini Helium + Opus/DeepSeek G6 |
| **W2-C** | `feat/v200-video-community-ci-gates` | `.github/{workflows/*,ISSUE_TEMPLATE/video-submission.yml}`, `scripts/{package-*,build-*,windows-smoke.ps1}`, `packaging/*`, local video persistence + submission packager + `G-DPI`/`G-Resize`/`G-FX-Live` selftest harness | GPT-6.3 Astra + DeepSeek 1214 G6 |
| **W3** | `feat/v200-ga-integration` | Final integration merge, full G0–G7 + Live Predator Win11 `2880x1800` @ 200% DPI maximize/FX/Wallhaven screenshot QA + Mac Retina QA + PR & Release | Gemini Neon + Opus 5.5 + Mistral `max` + DeepSeek |

## 3. Non-Negotiable Release Gates (Blocking Merge to `main`)
- **G0–G2**: `cargo check`, `cargo test --workspace` (all 100 shaders + 24 FX MSL/HLSL parity), `cargo clippy -- -D warnings` (0 warnings).
- **G-LOC**: Every `.c`/`.m` file in `host/native/` `<= 350` LOC **AND** `<= 160` cols per line.
- **G-DPI & G-Resize (Live Predator Win11 @ 200% DPI + Mac Retina)**: Embedded `PerMonitorV2` manifest verified (`mt.exe` / runtime check), `gui --selftest-resize` (windowed -> maximize -> restore) verifies `layout_px == client_px`, `0` black void bands, `ScissorEnable == TRUE`, and live screenshots visually inspected via `read_file`.
- **G-FX-Live**: Pixel-diff gate proving `ASCII`, `Gaussian Blur`, `Matrix Rain`, `Bloom`, `VHS` visibly transform Studio preview (and match desktop daemon) on Shader, Image, AND Video!
- **G-Wallhaven**: Tab click loads 24 live `toplist` wallpapers in **1 HTTP request** (`0` `/w/{id}` stalls); natural search (`"cyberpunk"`, `"goku"`, `"гоку"`, `"аниме"`) returns live results `< 1.5s`.
- **G-Library & G-Shader**: Zero museum artifacts (`Wellcome`/swords/textiles = `0`), all 100 shaders pass `shader-qa` with real GPU thumbnails, binary `<= 5.5 MiB`, `pgrep`/`Get-Process` clean after all tests.
