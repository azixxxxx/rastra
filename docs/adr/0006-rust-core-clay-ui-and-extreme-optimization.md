# ADR-0006b: Rust Core + `naga` + `clay.h` UI + Extreme Native Optimization (`v1.0.0` GA)

> **Numbering Note**: Active Rust architecture record designated **ADR-0006b** (referenced as `ADR-0006` in `AGENTS.md`, `ADR-0008`, `ADR-0010`, and `ADR-0011`) to disambiguate it from the historical Blood `v0.1.5` FX record **ADR-0006a** ([`0006-gpu-effects-post-pass-and-additive-fx-helper.md`](0006-gpu-effects-post-pass-and-additive-fx-helper.md)). Filename preserved for existing links (see [`docs/adr/README.md`](README.md)).

> **License Note**: Superseded on license by MIT commit `8c01708` (active license is MIT in `LICENSE`).

- **Status**: Accepted (2026-12-25)
- **Deciders**: Azim Sukhanov (Project Owner), Architecture Council (Gemini Neon, Gemini Carbon, Gemini Helium)
- **Supersedes**: Blood `v0.0.19` toolchain & `pkg/ui` GUI sections of `ADR-0001`, `ADR-0003`, `ADR-0005` (retains 3-layer separation, single binary, native IPC security, DirectComposition/Metal backends, and `MITNC-1.0` license from `ADR-0004`).

## Context

`v1.0.0-blood-rc1` (archived permanently at git tag `v1.0.0-blood-rc1`, commit `4603e53`) proved the full cross-platform architecture across macOS 15+ (`arm64`) and Windows 11 26H2 (`x86_64`), with `8,978 LOC` of hardened native Metal/D3D11/DirectComposition/MediaFoundation/WebView/IPC code in `host/native/`.

However, our 4-track Architecture & Optimization Audit uncovered hard structural ceilings imposed by Blood `v0.0.19` and `pkg/ui`:
1. **`pkg/ui` runtime memory floor (`137-157 MB` on macOS `@2x`)**: `~101 MB` of unmapped Metal regions (Retina swapchain + full-res `Glass.Surface` blur pyramid + oversized glyph atlases) cannot be reduced from application code. `pkg/ui` also pulls in 6 locked packages, D3D12 on Windows, fragile `_NSGetArgv()` headless hooks, and NTFS `+x` lockfile hacks (`scripts/git-portable`).
2. **Experimental Windows toolchain**: Blood `0.0.19` does not support `--emit staticlib` on Windows, fails self-host bootstrap with `arena_out_of_memory`, requires a 45-minute 2-stage seed-IR Windows CI workflow, and lacks matrices/arrays in `pkg/shader` `0.0.19`.
3. **Hybrid `Blood + Rust/Zig staticlib` rejected**: adding a foreign `staticlib` beside Blood creates dual-compiler CI, MSVC CRT (`/MT` vs `/MD`) friction, and double-FFI marshaling for zero gain.

## Decisions

1. **Archive Blood Baseline**: Preserve `v1.0.0-blood-rc1` permanently on git tag `v1.0.0-blood-rc1` (`4603e53`).
2. **Migrate `core/`, `host/` FFI wrapper, and `app/` CLI to Rust (Cargo Workspace) while RETAINING 100% of `host/native/{macos,windows}/*`**:
   - Workspace crates:
     - `crates/bp-core`: `.pkg` zero-copy parser, `.tex` parser with **direct `BC1/BC2/BC3` compressed GPU pass-through**, `project.json`/`scene.json` (`256 MiB` cap), `WallpaperConfig` with persisted `FxConfig` & `shader_speed` & theme settings, `bp-ipc` v1 schema, **WGSL -> MSL & HLSL SM 5.0 via `naga`**, full `ADR-0004` FX shader generator (single-pass fused `Source + FX`, `ASCII`, `2x4 Braille/LED`, `Halftone`, `4-angle CMYK`, `Bayer 2/4/8`, `64x64 Blue-Noise`, `Quantize` + `C64`/custom, `CRT`, `Chromatic`, `Dual-Kawase Bloom`, `Glitch`, `Grain`, `A/B Split`), `transition` shader generator (`350ms dew/wipe/bayer`), and 16+ curated architectural WGSL shaders (`shaders/*.wgsl`).
     - `crates/bp-catalog`: legally-clean `MITNC-1.0` 4K/8K content platform (whitelist `US-PD`/`Public Domain`/`CC0-1.0`/`CC-BY-4.0`/`MIT`, strict rejection of `CC-BY-SA-4.0` and `CC BY-NC-SA`; Pexels/Unsplash strictly excluded from default catalog per ToS). Signed `catalog/v1/index.json` + Cloudflare R2 / GitHub fallback, NASA SVS/JWST/Hubble, Art Institute of Chicago IIIF (`50k+ CC0`), The Met Open Access (`400k+ CC0`), Wikimedia Commons Featured (`CC0`/`CC-BY-4.0`), read-only macOS Apple Aerials (`entries.json`) scanner, open community JSON pack taps (`bloodpaper-pack.json`), Steam Workshop `431960` scanner, optional BYOK (`Pixabay`, opt-in `Wallhaven`), and `2 GiB` LRU disk cache with streaming `SHA-256`.
     - `crates/bp-host`: `build.rs` using `cc` crate compiling `host/native/macos/*.m` and `host/native/windows/*.c` (`<= 350` LOC per file). Safe Rust FFI over `host/native/bp_host.h` (ABI v3 additive functions).
     - `crates/bp-ui`: **`clay.h` (C99 single-header, `< 256 KiB` static arena, zero `malloc`)** layout engine + `gui_motion` (`120Hz` critically-damped Bauhaus springs `SNAP_FAST`/`TACTILE_MORPH`/`OPTICAL_FADE`, `180ms` theme crossfade, on-canvas `A/B Split`, magnetic detents, Drag-and-Drop drafting overlay) + thin unified native GPU presenter `host/native/ui/{bp_ui_metal.m, bp_ui_d3d11.c}` (`2x BGRA8` swapchain, `1/4`-res `1.86 MiB` Kawase blur, `64x64` blue-noise grain texture, `1024x1024` `R8` CoreText/DirectWrite glyph atlas).
     - `crates/bp-app`: single release binary `bloodpaper` (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `/SUBSYSTEM:WINDOWS` + `AttachConsole(ATTACH_PARENT_PROCESS)` on Windows 11).
3. **ABI v3 Additive Extensions (`host/native/bp_host.h`, `BP_HOST_ABI_VERSION = 3`)**:
   - `bp_host_render_preview_rgba`: zero-disk-I/O in-memory 2-slot ring (`IOSurface` on Mac, persistent `ID3D11Device` + `D3D11_USAGE_STAGING` ring on Win11) for `60 fps` Studio preview (`0 B/s` SSD writes).
   - `bp_host_decode_scaled_rgba`: hardware 1/8 DCT downscale via `CGImageSourceCreateThumbnailAtIndex` / `IWICBitmapScaler` (`8K` thumbnail decode `<= 2 MiB` RAM).
   - `bp_host_http_download`: streaming inbox OS TLS 1.3 downloader (`NSURLSession` / `WinHTTP`) with size caps and on-the-fly `SHA-256` (`CommonCrypto` / `BCrypt`), zero Rust TLS crate bloat.
   - `bp_host_open_file_dialog`, `bp_host_haptic_tick` (`NSHapticFeedbackManager` / Win no-op), `bp_host_prefers_reduced_motion`, and daemon-hosted system tray (`NSStatusItem` / `Shell_NotifyIconW`, so closed GUI = `0.0 MiB` RAM).
4. **Extreme Daemon & Motion Optimization Targets (Gate G5)**:
   - Binary: `<= 5.5 MiB` (ceiling `<= 10 MiB`).
   - GUI closed: `0.0 MiB`; GUI live (`1280x760@2x`): `<= 45 MiB` Mac / `<= 35 MiB` Win.
   - Daemon (`aurora`, `render_scale = 0.75`): `<= 28 MiB` RSS Mac (`<= 45 MiB` peak) / `<= 35 MiB` WS Win (`<= 45 MiB` peak, `<= 18 MiB` paused via `IDXGIDevice3::Trim()`).
   - Static wallpaper (`Image`/`Scene` without grain): `0.00%` CPU / `0.00%` GPU (1 frame and stop); static + grain capped at `24 fps`.
   - Active `60 fps` CPU: Mac `< 2.0%` E-core QoS; Win `< 0.6%` (`DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`).
   - Warm shader switch: `< 5 ms` (Mac hot-swap PSO without thread/layer teardown, precompiled `.metallib`/DXBC).
   - Cold GUI start to Frame 1: `< 100 ms`.
   - Desktop transitions: `350 ms` zero-allocation GPU dissolve (`dew` / `wipe` / `bayer`) + `200 ms` pause flywheel.
   - Daemon autostart: restores last active wallpaper + persisted `FxConfig` from `config.json` automatically on boot.

## Consequences

- Eliminates the `137 MB` `pkg/ui` floor, Windows 2-stage Blood bootstrap (`45 min` -> `3-5 min` CI), `scripts/git-portable`, and `pkg/shader` WGSL limitations in one clean architectural step.
- Preserves all `8,978 LOC` of hardened native OS/GPU code in `host/native/`, strict `MITNC-1.0` licensing, and `docs/DESIGN.md` (`0px` Bauhaus + Morning-Dew Liquid Glass).
- Legacy `.blood` source files are removed once the Rust workspace reaches full feature & test parity (`>= 106` unit/golden tests green on macOS and Windows 11).
