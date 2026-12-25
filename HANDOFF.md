# HANDOFF - 2026-12-25 - v1.0.0 GA Rust + clay.h Architecture Locked

Target: `v1.0.0` GA (`ADR-0006`: Rust `core`/`catalog`/`host`/`ui`/`app` + `naga` + `clay.h` + optimized `host/native/*`) | Base: `main` (Blood baseline permanently archived on tag `v1.0.0-blood-rc1` at `4603e53`) | License: `MITNC-1.0` | Toolchain: Rust `1.95.0` + system Clang/MSVC.
Status: 45 stale worktrees and 48 old branches archived/cleaned. `ADR-0006` and updated `AGENTS.md` committed on `main`. Launching 4 parallel zero-conflict Mega-Branches across Mac (`873a16f3`) and Predator Windows 11 (`80dc4d8e`) during StepFun 1x off-peak weekend window (`Fri 18:06+ CST`).

## Linked Environments (T3 Code)

- **Mac (`arm64`, macOS 15+, `rustc 1.95.0`)**: `873a16f3-9a1f-41f5-a81b-83ffc6061aba`
- **Predator (`x86_64`, Windows 11 `26H2`, Arc 140V + RTX 5070 Laptop)**: `80dc4d8e-de31-4bdc-ac09-24f0dd3bf0d7` (`reachable`, `full-access`)

## Active Parallel Mega-Branches (Zero-Conflict File Ownership)

1. **`feat/v100-rust-core-naga-cli`** (Lead: Gemini Neon -> spawns DeepSeek V4.1 + Helium + Predator Rust check):
   - Owns `Cargo.toml`, `crates/bp-core/`, `crates/bp-host/`, `crates/bp-app/`, `shaders/*.wgsl`.
   - Ports `core/` + CLI + `naga` WGSL->MSL/HLSL + 16 architectural WGSL shaders + full `ADR-0004` FX (single-pass fused, Braille, CMYK, Blue-Noise, Bloom, Glitch) + `transition` shaders + `BC1/BC2/BC3` `.tex` pass-through + autostart `config.json` & `FxConfig` persistence + `>= 106` Rust tests.
2. **`feat/v100-native-perf-tray-transitions`** (Lead: Step 5 -> spawns Mac `Step 5` + Predator Windows 11 `Step 5`):
   - Owns `host/native/bp_host.h` (ABI v3), `host/native/macos/*`, `host/native/windows/*`.
   - Implements full Track 1 perf diet (`21-30 MiB` daemon, `0.00%` static, `24 fps` grain, E-core QoS, DXGI waitable swapchain, per-monitor Win11 fullscreen pause, `/SUBSYSTEM:WINDOWS` + `AttachConsole`, precompiled `.metallib`/DXBC, lazy WebKit/AVF/MF/d3dcompiler, `BC1/BC3` GPU upload, `0 B/s` SSD zero-copy `60 fps` preview ring, `ImageIO`/`WIC` 8K downscale, `NSURLSession`/`WinHTTP` streaming + SHA-256, `350ms` transitions + `200ms` pause flywheel, daemon tray `NSStatusItem`/`Shell_NotifyIconW`, `NSOpenPanel`/`IFileOpenDialog`, `NSHapticFeedbackManager`).
3. **`feat/v100-clay-ui-120hz-studio`** (Lead: Gemini Helium `xhigh` -> spawns Step 5 Metal/D3D11 UI presenter + DeepSeek tests + Neon G7 visual QA):
   - Owns `crates/bp-ui/`, `host/native/ui/` (`clay.h` + `bp_ui_metal.m` + `bp_ui_d3d11.c` + CoreText/DirectWrite `R8` atlas + `1/4`-res Kawase blur + `64x64` blue-noise grain).
   - Builds anti-slop `docs/DESIGN.md` (`01..04.jpg`) UI (`<= 45 MiB` `@2x` live, `0 MiB` closed), 5 themes + `180ms` crossfade, 120Hz `gui_motion` springs, on-canvas `A/B Split Wipe`, magnetic detents, virtualized `480x270` LQIP->sharp Library + `1s` hover preview + Drag-and-Drop drafting overlay, real multi-monitor `DISPLAYS` with live preview.
4. **`feat/v100-content-platform-4k-catalog`** (Lead: DeepSeek V4.1 Flash -> spawns Helium + Step 5 CI/packaging):
   - Owns `crates/bp-catalog/`, `catalog/`, `scripts/curate-catalog.py`, `packaging/`, `.github/workflows/`.
   - Builds legally-clean `MITNC-1.0` 4K/8K catalog (`US-PD`/`CC0`/`CC-BY-4.0`/`MIT`, zero Pexels/Unsplash default, zero `CC-BY-SA`/`CC BY-NC-SA`): NASA SVS/JWST/Hubble, AIC IIIF, The Met CC0, Wikimedia Featured, macOS Apple Aerials (`entries.json`), open JSON pack taps, Workshop `431960`, optional BYOK (`Pixabay`, opt-in `Wallhaven`), `2 GiB` LRU cache + `SHA-256`, `.icns`/`.ico`, fast Rust CI (`3-5 min`).

## Model Stack & StepFun Clock

- Active: `gemini-4-neon`, `gemini-helium`, `stepfun-plan/step-5`, `stepfun-plan/deepseek-v4.1-flash` (plus `openkodo/deepseek-v4.1-flash-1214` when available).
- Banned: Anthropic/Claude (`MITNC-1.0`), Codex/Astra.
- StepFun clock: Friday `18:06+ CST` — **OFF-PEAK 1x all weekend** (next peak Mon `09:00 CST` = `04:00 MSK`).
