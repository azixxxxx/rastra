# Bloodpaper Wiki

Concise, agent-oriented engineering reference for Bloodpaper (`bloodpaper.core`, `bloodpaper.host`, `bloodpaper.app`) as of **`v1.0.0-rc1`**.
Every existing file path reflects the verified repository layout. Post-`v1.0` items are explicitly labeled **`(post-v1.0)`**.

## Reading Order by Task

- **Every new agent (Stable-First -> Volatile-Last for KV cache)**: `AGENTS.md` -> `blood-v0.0.19-quirks.md` -> `architecture.md` -> 1-2 topic pages below -> `HANDOFF.md` (LAST).
- **Core parsers / formats / config**: add `we-formats.md`.
- **Native macOS / Win11 / shaders / FX**: add `platforms-and-shaders.md` and `ffi-and-ipc.md`.
- **Testing / perf / release**: add `performance-and-qa.md`, `reproducible-builds.md`, and `model-routing-release.md`.
- **Catalog / Workshop / importers**: add `content-sources.md`.

## Index (9 Core Pages)

| Page | Purpose |
|---|---|
| [architecture.md](architecture.md) | 3-package graph, single-binary daemon model, full macOS & Windows native file map |
| [blood-v0.0.19-quirks.md](blood-v0.0.19-quirks.md) | Mandatory Blood `v0.0.19` syntax, ownership, effects, FFI, runtime, and store-lock rules |
| [ffi-and-ipc.md](ffi-and-ipc.md) | `bp_host.h` ABI v2 (`pkg/abi`, `BP_CAP_*`, `BP_MODE_SCENE`), `core/ipc.blood` JSON-lines v1, Unix socket / Named Pipe ACLs |
| [we-formats.md](we-formats.md) | Wallpaper Engine `.pkg`, `.tex`, `project.json`, `scene.json` layouts, 2D parallax caps, hardening |
| [platforms-and-shaders.md](platforms-and-shaders.md) | macOS Metal/AVFoundation/WKWebView, Win11 DComp/D3D11/MediaEngine/WebView2, WGSL->MSL/HLSL, ASCII Magic FX |
| [performance-and-qa.md](performance-and-qa.md) | `v1.0.0-rc1` measured G5 tables, historical `v0.1.0`–`v0.2.0` baselines, gates G0-G7, manual hardware QA |
| [content-sources.md](content-sources.md) | Curated open 4K/8K catalog, license whitelist, Workshop `431960`, local imports, cache design |
| [reproducible-builds.md](reproducible-builds.md) | Cross-OS `package.lock` BLAKE3 normalization (`scripts/blood`), pinned Windows compiler bootstrap |
| [model-routing-release.md](model-routing-release.md) | Release milestones (`v0.1.1`–`v1.0.0-rc1`), model routing matrix (StepFun peak hours, fallbacks), CI & release workflows |

## Architecture Decision Records (`docs/adr/`)

- [0001-three-packages-single-binary-native-ipc.md](../adr/0001-three-packages-single-binary-native-ipc.md)
- [0002-windows-directcomposition-and-media-engine.md](../adr/0002-windows-directcomposition-and-media-engine.md)
- [0003-blood-hlsl-emitter-for-windows-shaders.md](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md)
- [0004-product-vision-ascii-magic-effects-and-open-sources.md](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md)
- [0005-daemon-ipc-and-abi-v2.md](../adr/0005-daemon-ipc-and-abi-v2.md)
- [0006-gpu-effects-post-pass-and-additive-fx-helper.md](../adr/0006-gpu-effects-post-pass-and-additive-fx-helper.md)
- [0007-we-2d-scenes-webview-sandbox-and-open-catalog.md](../adr/0007-we-2d-scenes-webview-sandbox-and-open-catalog.md)

## Doc-Sync Rule

When changing ABI, CLI flags, IPC commands, budgets, or toolchain versions, update the matching wiki page and `HANDOFF.md` in the same PR. Do not duplicate function signatures that agents can read directly with `blood map --sig`.
