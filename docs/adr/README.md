# Rastra Architecture Decision Records (ADR) Index

> **License Note**: Active repository license is standard **MIT** (`LICENSE`, commit `8c01708`). Any earlier `MITNC-1.0` references in historical ADRs (`0004`, `0006b`, `0009`) are superseded by commit `8c01708`.

> **Duplicate `ADR-0006` Numbering Resolution (`D15-P1-9`)**: Two ADRs share the `0006-*` filename prefix for historical reasons. Both filenames are preserved verbatim so existing links in `AGENTS.md`, `HANDOFF.md`, and cross-references remain unbroken:
> - **`ADR-0006a` (Historical Blood `v0.1.5`)**: [`0006-gpu-effects-post-pass-and-additive-fx-helper.md`](0006-gpu-effects-post-pass-and-additive-fx-helper.md) — original Blood `v0.1.5` 64-byte `FxParams` post-pass (referenced by `ADR-0007`; superseded in Rust by `FxParamsV2` in `ADR-0006b` and `ADR-0010`).
> - **`ADR-0006b` (Active Rust Core Architecture)**: [`0006-rust-core-clay-ui-and-extreme-optimization.md`](0006-rust-core-clay-ui-and-extreme-optimization.md) — active Rust + `naga` + `clay.h` architecture referenced as `ADR-0006` by `AGENTS.md`, `ADR-0008`, `ADR-0010`, `ADR-0011`, and `ADR-0012`.

## Index

| ID | File | Era / Status | Summary |
|---|---|---|---|
| `ADR-0001` | [`0001-three-packages-single-binary-native-ipc.md`](0001-three-packages-single-binary-native-ipc.md) | Historical Blood (partially superseded by `ADR-0006b`) | 3-layer separation, single binary, native IPC |
| `ADR-0002` | [`0002-windows-directcomposition-and-media-engine.md`](0002-windows-directcomposition-and-media-engine.md) | Active native design | Windows 11 DirectComposition, Supervisor HWND, `IMFMediaEngineEx` |
| `ADR-0003` | [`0003-blood-hlsl-emitter-for-windows-shaders.md`](0003-blood-hlsl-emitter-for-windows-shaders.md) | Historical Blood (superseded by `naga` in `ADR-0006b`) | Pure-Blood HLSL SM 5.0 emitter |
| `ADR-0004` | [`0004-product-vision-ascii-magic-effects-and-open-sources.md`](0004-product-vision-ascii-magic-effects-and-open-sources.md) | Active vision (license superseded by MIT `8c01708`) | Product vision, GPU Effects Studio, open content sources |
| `ADR-0005` | [`0005-daemon-ipc-and-abi-v2.md`](0005-daemon-ipc-and-abi-v2.md) | Active IPC v1 / ABI v2 baseline (extended by `ADR-0008`) | Persistent daemon, `bp-ipc v1`, ABI v2 contracts |
| **`ADR-0006a`** | [`0006-gpu-effects-post-pass-and-additive-fx-helper.md`](0006-gpu-effects-post-pass-and-additive-fx-helper.md) | Historical Blood `v0.1.5` (superseded by `ADR-0006b` / `ADR-0010`) | 64-byte `FxParams`, dual MSL/HLSL emitter, additive FX helper |
| **`ADR-0006b`** | [`0006-rust-core-clay-ui-and-extreme-optimization.md`](0006-rust-core-clay-ui-and-extreme-optimization.md) | **Active core architecture** (license superseded by MIT `8c01708`) | Rust workspace + `naga` + `clay.h` UI + Gate G5 budgets |
| `ADR-0007` | [`0007-we-2d-scenes-webview-sandbox-and-open-catalog.md`](0007-we-2d-scenes-webview-sandbox-and-open-catalog.md) | Active subsystem spec | 2D scenes, hardened WebView sandbox, open 4K catalog |
| `ADR-0008` | [`0008-host-abi-v3-native-helpers.md`](0008-host-abi-v3-native-helpers.md) | Active ABI v3 | Preview ring, scaled decode, streaming HTTP, dialog, tray, transitions |
| `ADR-0009` | [`0009-catalog-v2-precision-search-and-virtualized-library.md`](0009-catalog-v2-precision-search-and-virtualized-library.md) | Active (`v1.1.0+`, license superseded by MIT `8c01708`) | Catalog v2 LZ4 shards, smart search, Wallhaven, virtualized Library |
| `ADR-0010` | [`0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md`](0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md) | Active (`v2.0`, shader count amended to 95 by `ADR-0011`) | HiDPI/fullscreen, 24+ live Studio FX, 100->95 shaders, Library polish |
| `ADR-0011` | [`0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md`](0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md) | Active (`v2.1+`, amended by `ADR-0012`) | Full-res Studio/95 shaders, Wallhaven API key, extra sources, Living Photo |
| `ADR-0012` | [`0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md`](0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md) | Active (`v2.3.1+`, extended by `ADR-0013`) | Win11 hybrid `STATIC_DIB` & `/DELAYLOAD` RAM diet, 69-FX GPU perf, `ContentPurity`, Studio/Displays polish |
| `ADR-0013` | [`0013-win11-30mt-hardening-sota-98fx-and-2h-stress.md`](0013-win11-30mt-hardening-sota-98fx-and-2h-stress.md) | **Active (`v2.4.0`)** | Single-mode legacy FX + WGSL pruner, `BP_GRAPHICS_MAX_REUSE=48u`, fail-closed `NonSfwLedger` + `commit_gate`, 98/98 SOTA FX, 59/59 UI click-through & 120.43-min stress soak |
