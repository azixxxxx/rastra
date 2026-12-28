# ADR-0012: Rastra v2.3.1 — Windows 11 Hybrid `STATIC_DIB` & `/DELAYLOAD` RAM Diet, 69-FX GPU Optimization, and Library/UI Release Polish

- **Status**: Accepted (`v2.3.1`)
- **Date**: 2026-12-28
- **License**: MIT (`LICENSE`)
- **Extends**: [ADR-0006b](0006-rust-core-clay-ui-and-extreme-optimization.md), [ADR-0009](0009-catalog-v2-precision-search-and-virtualized-library.md), [ADR-0010](0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md), [ADR-0011](0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md)

## 1. Context & Problem Statement

After shipping `v2.3.0` (95 curated WGSL shaders, 69 modular Studio FX in `shaders/fx/`, 256-byte `FxParams` v2, and multi-source discovery), live profiling on Windows 11 `x86_64` (Predator `2880×1800` Retina display) and cross-OS QA exposed four release-blocking gaps:

1. **Windows 11 static wallpaper commit bloat (`211.86 MiB`)**: eagerly importing D3D11/DXGI/DirectComposition/MediaFoundation/DWrite/WinHTTP/BCrypt DLLs and keeping an active GPU swapchain open for static photos inflated idle and static wallpaper Commit far above the `v1.0` design goals.
2. **Modular FX shader size and FXC optimization bug**: `BP_UI_D3DCOMPILE_OPT_L1` was defined as `(1u << 14)` (`D3DCOMPILE_OPTIMIZATION_LEVEL0`, `/O0`) instead of `0u` (`/O1`); local WGSL `array<...>` declarations caused GPU register/stack spills across `shaders/fx/` and `transition.rs`; oversized stdlib inclusion pushed generated shaders up to `63,516 B` (MSL) and `57,920 B` (HLSL).
3. **Catalog & content hygiene**: Poly Haven rectilinear backplates diluted the Library source tabs; `SPACE` feeds occasionally admitted constellation charts, spectra plots, diagrams, white-paper graphs, or double-encoded HTML entities; purity controls were fragmented per source without instant downgrade purging.
4. **Studio, Displays & Chrome polish**: redundant bottom FX quick toggles duplicated the category matrix, `ORIGINAL` exposed no-op sliders, `KIND` appeared in `FILTERS` even when no imported videos/scenes existed, `DISPLAYS` lacked `LAUNCH AT LOGIN` and showed internal `IPC V1` jargon, `Ctrl/Cmd+1/2/3/F` conflicted on Win11, and the `252 KiB` Clay layout arena ran tight under dense Library/Studio layouts.

## 2. Decisions

### 2.1 Windows 11 Hybrid `STATIC_DIB` & `/DELAYLOAD` RAM Diet

- **Hybrid static presenter (`bp_win_static.c`, `bp_win_dcomp.c`)**: static photo wallpapers without active GPU FX render through a pure GDI `STATIC_DIB` path with exact-size 32-bit RB-swizzle, tearing down the D3D11/DXGI/DirectComposition stack so zero GPU/Media/DWrite/Shader-compiler DLLs stay resident.
- **10 MSVC `/DELAYLOAD` DLLs (`crates/bp-app/build.rs`, `host/native/windows/bp_win_delay.c`)**: `d3d11.dll`, `dxgi.dll`, `mfplat.dll`, `winhttp.dll`, `ws2_32.dll`, `bcrypt.dll`, `DWrite.dll`, `SHELL32.dll`, `oleaut32.dll`, and `dwmapi.dll` are placed in MSVC `DelayImportDir` behind an SEH-safe System32-pinned loader probe (`bp_win_delay.c`). `d3dcompiler_47.dll` is loaded on demand via `LoadLibraryExW` (`bp_win_image.c`, `bp_ui_d3d11_compiler.c`).
- **2-second grace reuse & idle-trimmed caches**: `bp_win_graphics.c` retains `ID3D11Device` for a `2s` grace window across rapid switches (`RASTRA_GRAPHICS_GRACE_MS=2000`), and `bp_win_image_cache.c` trims the decoded RGBA cache after `2s` idle.
- **Verified Predator Windows 11 x64 (`2880×1800`, `1920×1080` photo) results**:
  - `BASELINE_IDLE`: **`3.79 MiB` Commit** (`1.83 MiB` `WorkingSetPrivate`, `38` DLLs, zero GPU/Media/Net/DWrite DLLs).
  - `INITIAL_STATIC_DIB`: **`23.77 MiB` Commit** (down from `211.86 MiB` in `v2.3.0`, **`-88.8%`**), **`0.176 MiB` `WorkingSetPrivate`** (Task Manager Memory), `0.359 MiB` `WorkingSet64`, `39` DLLs (`igc64.dll`, `d3d11.dll`, `dxgi.dll`, `dcomp.dll`, `mfplat.dll`, `dwrite.dll`, `d3dcompiler_47.dll` all unloaded).
  - Warm `aurora` switch: **`22.0 ms`** (`12.8×` faster than `281.2 ms` without the `2s` grace window).
  - Extended 120-switch stress soak (`10 × 12` modes): **`120/120 PASS`**, `0` GDI leaks (`8 -> 8`), `0` USER leaks (`6 -> 6`), settled `WorkingSetPrivate = 0.172 MiB`; `10/10` headless D3D11 GUI churn PASS (`18.8–38.5 MiB` GPU, Clay `64.60%` of `384 KiB`).

### 2.2 GPU Shader & 69-FX Performance

- **Compiler flag fix**: `BP_UI_D3DCOMPILE_OPT_L1` fixed from `(1u << 14)` (`/O0`) to `0u` (`/O1`).
- **Zero local `array<` spills**: eliminated every local `array<...>` GPU stack-array spill across `shaders/fx/` (`0` hits) and `crates/bp-core/src/transition.rs` (bitwise `tr_bayer8`).
- **Tree-shaken modular WGSL stdlib & tap reduction**:
  - `max_msl` dropped `63,516 -> 39,524 B` (**`-37.8%`**).
  - `max_hlsl` dropped `57,920 -> 35,466 B` (**`-38.8%`**).
  - **`69/69` `fx-qa --all` PASS** on both macOS Metal and Windows 11 `D3DCompile /O1` (`0` warnings, `0` NaN, `0.0` `mae_static`).
- **Live sustained Predator Windows 11 `@ 2880×1800` playback**:
  - `photo+animated_ascii`: **`58.22 FPS`** (`2.089 ms/frame`, `0.67%` total CPU).
  - `photo+flow_field`: **`58.25 FPS`** (`3.810 ms/frame`, `0.51%` total CPU).
- **Live animation continuity**: built-in live shaders continue animating when paired with static modular FX and while async FX compilation completes; Studio preview pause state is decoupled from desktop auto-pause (`manual_paused` vs `paused`).

### 2.3 Library, Catalog & ContentPurity Hygiene

- **7 Library tabs**: removed `POLY` (Poly Haven, tombstoned code `4`) from Library tabs and active discovery. Active tabs are `ALL | CURATED | WALLHAVEN | SPACE | ANIME | ALPHA | SHADERS`.
- **`SPACE` feed hardening (`space_feeds.rs`)**: rejects constellation charts, spectra plots, diagrams, white-paper graphs, and double-encoded HTML entities across ESA Webb, ESA Hubble, ESO, and NASA feeds.
- **Global `ContentPurity` (`SFW | SKETCHY | NSFW`)**: single 1-click purity pill in the Library chrome synchronized with `FILTERS` across `ANIME` (`konachan.net`/`konachan.com`), `WALLHAVEN`, and `ALPHA`, paired with unconditional illegal-tag bans and instant multi-layer downgrade purging (grid rows, `filter_cache`, `GpuThumbLru`, on-disk thumbs, worker generations, `ApplyWorker::cancel()`, and Studio hero).
- **Dynamic `KIND` filter row**: hidden in `FILTERS` whenever no imported videos or scenes are present.

### 2.4 Studio, Displays & Chrome Polish

- **Studio FX Slab**: removed the redundant bottom `CRT/CHROMA/GRAIN/SPLIT` bar; moved `[ A/B ]` (`BEFORE · % · AFTER`) to the slab header (hidden in `ORIGINAL`/`CLEAN`); added contextual retro palettes, zero no-op sliders in `ORIGINAL`, a dedicated `[ RESET ]` button, and readable chip names (e.g. `ASC WAVE`).
- **Displays & Chrome**: added `LAUNCH AT LOGIN`, unmistakable `ON`/`OFF` segmented toggles, 5-theme WCAG AA contrast guardrails (`ensure_contrast_color`: `7.0` primary ink, `4.5` muted ink, `3.0` accents/borders), removed `IPC V1` and synthetic cold-start metrics, added `APPLY / SAVING / APPLIED` feedback states, isolated keyboard shortcuts (`Ctrl/Cmd+1/2/3/F` fixed on Windows 11), and raised the static `clay.h` layout arena from `252 KiB` to **`384 KiB`**.
- **Compiler & test hygiene**: removed `.warnings(false)` from Windows C compilation (`0` MSVC `/W3` warnings); workspace passes `0` clippy warnings, `707` tests on macOS (`~690+` on Win11), with release binaries at `~3.4 MiB` (macOS) and `~3.93 MiB` (Windows 11), well inside the `<= 5.5 MiB` budget.

## 3. Verification & Benchmark Automation

- Repeatable Windows 11 memory and FX benchmark harnesses are checked into `scripts/windows-memory.ps1` and `scripts/windows-fx-perf.ps1` with strict temp-dir, `--socket`, and `--duration` isolation.
- Packaging consistency across `Cargo.toml` (`2.3.1`), `Cargo.lock`, Homebrew Cask, Scoop, and WinGet manifests is enforced by `packaging_manifests_are_self_consistent_and_current` and `version_matches_cargo_pkg`.
