# Rastra Wiki (`v2.4.2`)

Concise, agent-oriented engineering reference for Rastra (`bp-core`, `bp-catalog`, `bp-importers`, `bp-host`, `bp-ui`, `bp-app`) as of **`v2.4.2`**.
Every file path reflects the verified Rust + `clay.h` + native C23/ObjC repository layout. Legacy Blood `v0.0.19` notes are archived for historical reference only.

## Reading Order by Task (Stable-First -> Volatile-Last for KV Cache)

- **Every new agent**: `AGENTS.md` -> `docs/adr/0006-rust-core-clay-ui-and-extreme-optimization.md` -> `docs/DESIGN.md` -> 1-2 topic pages below -> `HANDOFF.md` (**LAST**).
- **Core parsers / formats / config**: `architecture.md` + `we-formats.md`.
- **Native macOS / Win11 / shaders / 98-FX**: `platforms-and-shaders.md` + `ffi-and-ipc.md`.
- **Testing / perf / Win11 benchmarks / release**: `performance-and-qa.md` + `reproducible-builds.md` + `model-routing-release.md`.
- **Catalog / smart search / `ContentPurity` / community videos**: `content-sources.md` + `smart-search.md` + `community-videos.md`.

## Index (11 Pages)

| Page | Purpose |
|---|---|
| [architecture.md](architecture.md) | 6-crate Cargo workspace, single-binary daemon model, `v2.4.2` macOS & Windows 11 native file map |
| [ffi-and-ipc.md](ffi-and-ipc.md) | `bp_host.h` ABI v3 (`BP_CAP_*`, `BP_MODE_*`), `crates/bp-core/src/ipc.rs` JSON-lines v1, 256 B `FxParams` v2, Unix socket / Named Pipe ACLs |
| [we-formats.md](we-formats.md) | Wallpaper Engine `.pkg`, `.tex`, `project.json`, `scene.json` Rust parsers (`crates/bp-core`), 2D parallax caps, hardening |
| [platforms-and-shaders.md](platforms-and-shaders.md) | macOS Metal/AVFoundation/WKWebView, Win11 `STATIC_WARP_DCOMP`/`STATIC_DIB` + `/DELAYLOAD` + `bp_win_occlusion.c` + active-shader RAM diet + `BP_GRAPHICS_MAX_REUSE=48u` + DComp/D3D11/MediaEngine/WebView2, naga WGSL->MSL/HLSL, 95 shaders & 98 SOTA FX |
| [performance-and-qa.md](performance-and-qa.md) | `v2.4.2` verified macOS & Predator Win11 measurements, G5 budgets, gates G0-G7, 59/59 UI click-through & 120.43-min stress harnesses, hardware QA |
| [content-sources.md](content-sources.md) | Curated MIT 4K/8K `GALLERY`, hardened `WEBB/ESO` observatory feeds, fail-closed `ContentPurity`/`NonSfwLedger`, Workshop `431960`, LRU cache buckets |
| [smart-search.md](smart-search.md) | Bilingual RU/EN 187-concept precision search, Wallhaven live worker, global `ContentPurity` & 32-pass URL hardening |
| [community-videos.md](community-videos.md) | Community looping video submission (`submit-video` / `import-video`) workflow and validation gates |
| [reproducible-builds.md](reproducible-builds.md) | Cargo `Cargo.lock` offline/locked builds, MSRV `1.88`, CI jobs, and historical Blood lock archive note |
| [model-routing-release.md](model-routing-release.md) | Release milestones (`v0.1.1` -> `v2.4.2`), model routing matrix (StepFun off-peak policy), CI & release workflows |
| [blood-v0.0.19-quirks.md](blood-v0.0.19-quirks.md) | *(Archived)* Historical Blood `v0.0.19` cheat sheet for tag `v1.0.0-blood-rc1` |

## Architecture Decision Records (`docs/adr/`)

See the full annotated index in [docs/adr/README.md](../adr/README.md):

- [ADR-0001](../adr/0001-three-packages-single-binary-native-ipc.md) — 3-layer separation, single binary, native IPC
- [ADR-0002](../adr/0002-windows-directcomposition-and-media-engine.md) — Windows 11 DirectComposition, Supervisor HWND, `IMFMediaEngineEx`
- [ADR-0003](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md) — Historical Blood HLSL emitter (superseded by `naga`)
- [ADR-0004](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md) — Product vision, GPU Effects Studio, open sources
- [ADR-0005](../adr/0005-daemon-ipc-and-abi-v2.md) — Persistent daemon, `bp-ipc v1`, ABI v2 baseline
- [ADR-0006a](../adr/0006-gpu-effects-post-pass-and-additive-fx-helper.md) — Historical Blood `v0.1.5` 64 B `FxParams` post-pass
- [ADR-0006b](../adr/0006-rust-core-clay-ui-and-extreme-optimization.md) — Active Rust workspace + `naga` + `clay.h` + Gate G5 budgets
- [ADR-0007](../adr/0007-we-2d-scenes-webview-sandbox-and-open-catalog.md) — 2D scenes, hardened WebView sandbox, open catalog
- [ADR-0008](../adr/0008-host-abi-v3-native-helpers.md) — Host ABI v3 native helpers
- [ADR-0009](../adr/0009-catalog-v2-precision-search-and-virtualized-library.md) — Catalog v2 LZ4 shards, precision search, virtualized Library
- [ADR-0010](../adr/0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md) — HiDPI/fullscreen, live Studio FX, curated shaders, Library polish
- [ADR-0011](../adr/0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md) — Full-res Studio, 95 shaders, infinite Wallhaven, extra sources, Living Photo
- [ADR-0012](../adr/0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md) — `v2.3.1` Win11 hybrid `STATIC_DIB` & `/DELAYLOAD`, 69-FX GPU perf, `ContentPurity`, UI/Displays polish
- [ADR-0013](../adr/0013-win11-30mt-hardening-sota-98fx-and-2h-stress.md) — `v2.4.0` single-mode legacy FX + WGSL pruner, `BP_GRAPHICS_MAX_REUSE=48u`, fail-closed `NonSfwLedger` + `commit_gate`, 98/98 SOTA FX, 59/59 UI click-through & 120.43-min stress soak

## Doc-Sync Rule

When changing ABI, CLI flags, IPC commands, budgets, or toolchain versions, update the matching wiki page and `HANDOFF.md` in the same PR. Keep docs aligned 1:1 with the Rust and C/ObjC source of truth.
