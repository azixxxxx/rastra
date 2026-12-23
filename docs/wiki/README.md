# Bloodpaper Wiki

Concise, agent-oriented engineering reference for Bloodpaper (`bloodpaper.core`, `bloodpaper.host`, `bloodpaper.app`).
Every existing file path reflects the verified `v0.1.1+` codebase. Future files and modules are explicitly tagged **`(planned v0.x)`**.

## Reading Order by Task

- **Every new agent (Stable-First -> Volatile-Last for KV cache)**: `AGENTS.md` -> `blood-v0.0.19-quirks.md` -> `architecture.md` -> 1-2 topic pages below -> `HANDOFF.md` (LAST).
- **Core parsers / formats / config**: add `we-formats.md`.
- **Native macOS / Win11 / shaders**: add `platforms-and-shaders.md` and `ffi-and-ipc.md`.
- **Testing / perf / release**: add `performance-and-qa.md` and `model-routing-release.md`.
- **Catalog / Workshop / importers**: add `content-sources.md`.

## Index (8 Core Pages)

| Page | Purpose |
|---|---|
| [architecture.md](architecture.md) | 3-package graph, single-binary daemon model, current file map & planned native split |
| [blood-v0.0.19-quirks.md](blood-v0.0.19-quirks.md) | Mandatory Blood `v0.0.19` syntax, ownership, effects, FFI, runtime, and store-lock rules |
| [ffi-and-ipc.md](ffi-and-ipc.md) | `bp_host.h` ABI v1 vs planned v2 (`pkg/abi`), `core/ipc.blood` JSON-lines v1, Unix socket / Named Pipe ACLs |
| [we-formats.md](we-formats.md) | Wallpaper Engine `.pkg`, `.tex`, `project.json`, `scene.json` layouts + known C1-C4 defects |
| [platforms-and-shaders.md](platforms-and-shaders.md) | macOS Metal/DisplayLink/AVFoundation/WKWebView, Win11 DComp/D3D11/MediaEngine, WGSL->MSL/HLSL |
| [performance-and-qa.md](performance-and-qa.md) | Verified v0.1.0 baseline, v0.3/v1.0 budgets, gates G0-G7, manual hardware QA checklists |
| [content-sources.md](content-sources.md) | Workshop `431960`, Shadertoy/ISF, Pexels/Pixabay, Apple Aerial, 2.5D parallax, legal traps, LRU cache |
| [model-routing-release.md](model-routing-release.md) | Production roadmap v0.1.1-v1.0.0, 4-model routing matrix (StepFun peak hours, fallbacks), GitHub/CI |

## Architecture Decision Records (`docs/adr/`)

- [0001-three-packages-single-binary-native-ipc.md](../adr/0001-three-packages-single-binary-native-ipc.md)
- [0002-windows-directcomposition-and-media-engine.md](../adr/0002-windows-directcomposition-and-media-engine.md)
- [0003-blood-hlsl-emitter-for-windows-shaders.md](../adr/0003-blood-hlsl-emitter-for-windows-shaders.md)
- [0004-product-vision-ascii-magic-effects-and-open-sources.md](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md)
- [0005-daemon-ipc-and-abi-v2.md](../adr/0005-daemon-ipc-and-abi-v2.md)

## Doc-Sync Rule

When changing ABI, CLI flags, IPC commands, budgets, or toolchain versions, update the matching wiki page and `HANDOFF.md` in the same PR. Do not duplicate function signatures that agents can read directly with `blood map --sig`.
