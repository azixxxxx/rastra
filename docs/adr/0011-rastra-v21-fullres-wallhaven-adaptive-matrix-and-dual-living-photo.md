# ADR-0011: Rastra v2.1 — Full-Res Studio/Shaders (95), Infinite Wallhaven + API Key, Zero-Junk Curated, Adaptive Matrix & Dual Living-Photo Engine

- **Status**: Accepted (8-Seat Architecture Council: GPT-6.3 Astra + Claude Opus 5.5 + Gemini Carbon + 5× Gemini Neon; user-approved direction)
- **Date**: 2026-12-27
- **License**: MIT (`LICENSE`)
- **Extends**: [ADR-0006b](0006-rust-core-clay-ui-and-extreme-optimization.md), [ADR-0010](0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md)
- **Amended by**: [ADR-0012](0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md) (`v2.3.1`: default `render_scale = 1.0`, modular 69-FX pipeline, `POLY` removed from Library tabs & active discovery, global `ContentPurity` across `ANIME`/`WALLHAVEN`/`ALPHA`, `SPACE` feed hardening, Win11 `STATIC_DIB` + `/DELAYLOAD` RAM diet, `384 KiB` Clay arena)

## 1. Verified User-Reported Defects on `v2.0.0` (`807e5aa`)

1. **Studio 144p & Low-Resolution Shaders**:
   - `studio_preview.rs:40-43` caps Studio GPU preview render target at `640×360` (stretched 4.5× on `2880×1800`) and caps image decoding at `1280×720`.
   - Wallhaven items open in Studio using the `300×200` `thumbs.large` slot instead of asynchronously downloading and upgrading to the 4K master.
   - Default desktop `render_scale = 0.75` (`config.rs`, `bp_win_json_apply.c:53`, `bp_mac_daemon.m:16`) bilinearly softens all desktop shaders; Library thumbnails (`384×216`) are soft at 200% DPI; `rastra_std.wgsl` + 10 kernels lack `fwidth` crispness & high-frequency micro-detail.
   - 5 weak shaders flagged for removal: `Parchment Pleats`, `Travertine Silk`, `Warm Linen Folds`, `Bauhaus Oculus`, `Kyoto Stone Ripples` -> keep **95** curated high-craft shaders (move 5 removed IDs to `LEGACY_ALIASES`).
2. **`APPLY ERR: BP_ERR_NOT_FOUND` on Windows 11**:
   - `bp_win_ipc_client.c:124` maps Win32 `ERROR_FILE_NOT_FOUND` (named pipe absent because daemon is not running yet) to `BP_ERR_NOT_FOUND` instead of `BP_ERR_IPC_DISCONNECT`, preventing `ipc_send_with_autospawn` (`commands.rs:682`) from starting the daemon.
   - `gui.rs:578-585` replaces `"all"` with `monitors[0]` and allows stale/demo `"d1"` IDs to reach `bp_win_daemon.c:95`.
3. **Curated Library Pollution & Wallhaven 24-Item Cap**:
   - `curate-catalog.py:1481` enforced `>= 500` entries, pulling 532 unvetted Wikimedia street/bus/car/hospital/school photos.
   - Wallhaven hardcodes `page = 1` (`gui.rs:1787,2289`), discards `meta.last_page/total/seed`, wipes previous cards on update, lacks scroll-bottom pagination, has a confusing `WALLHAVEN ON/OFF` toggle, lacks rich categories/sorting/topRange/personal API key, and drops `"dark"`/`"light"` queries.
4. **CMYK Removal, Adaptive Matrix Redesign & Dual Living-Photo Engine**:
   - Remove `CMYK` completely (tombstone code `6 -> Halftone` + serde alias).
   - Current Matrix (`effects.rs:400,1236-1275`) kills 82% of wallpaper (`bg = src * 0.18` from cell center) and hardcodes green even on warm/yellow wallpapers.
   - User approved **BOTH** Living-Photo tiers (selectable by the user):
     - **Tier 1 (Pure WGSL `LIVE` FX, instant, 0 extra binary bloat)**: `LIVING`, `WATER`, `SUNBEAMS`, `BREEZE`, `PARTICLES`, `TWINKLE` (`mode 25..=30`, packed in existing 256B `FxParams v2` `c13..c15`).
     - **Tier 2 (Optional AI 2.5D Depth Engine, on-demand download)**: `Depth-Anything-V2-Small` (`~50 MiB` fp16, downloaded only on user request via `rastra depth-model install` / Studio button, never bundled in core `<= 5.5 MiB` binary; runs ONCE per wallpaper via CoreML / Windows DirectML/ONNX and caches an `R8` `512×288` depth map beside the wallpaper, fed via additive `depth_tex` binding for true 2.5D parallax & «subject still, background alive»).
5. **UI Pixel-Perfection**:
   - Persistent `■ WALLHAVEN: 24 RESULTS` toast stuck across all views (no TTL, no view scope, routine fetches firing toasts).
   - `APPLY` button text shifted downward (`+3 px`) and slightly left due to Segoe UI `ascent = 1.08 em` without `capHeight` vertical centering (`BP_UI_FLAG_TEXT_VCENTER`) and ink-bounds horizontal centering.
   - `SEARCH` icon shows only the diagonal handle (`\`) because `bp_ui_d3d11_shaders.h:40` and `bp_ui_metal_shaders.h:29` multiply rect border alpha by `fill.a` (`0.0`), hiding transparent-center bordered rects across the UI.

## 2. Locked v2.1 Decisions & Wave Ownership (Zero Overlap)

- **Start View**: `Library` -> `ALL` tab (auto-starting live Wallhaven Toplist + 95 Shaders + Hand-Vetted Curated) + optional user Wallhaven API key (securely stored, redacted in logs).
- **Curated Policy**: Kill bulk Wikimedia scraping. `CURATED` is built exclusively from a hand-vetted `approved.json` (50–80 genuinely wallpaper-grade NASA/JWST/ESA deep space, orbital Earth & verified iconic landscapes/architecture).
- **Strict Native Invariant**: Every `.c`/`.m` file in `host/native/` stays **`<= 350` LOC AND `<= 160` cols**. Core binary stays **`<= 5.5 MiB`**.
- **Additive ABI for Tier 2 Depth Map (`bp_ui.h` / `bp_host.h`)**:
  - `bp_ui_presenter_upload_depth_r8(BpUiPresenter *p, const uint8_t *r8, uint32_t w, uint32_t h)` (uploads optional `512×288` R8 depth map for Studio preview slot; `NULL` clears to flat neutral `0.5` depth texture so existing single-texture shaders stay 100% compatible).
  - Desktop daemon accepts optional `"fx_depth_path"` in `apply` IPC JSON (pointing to cached R8/PNG depth map), bound to texture slot `t1` (HLSL) / `texture(1)` (MSL) in the FX pass when present (fallback 1×1 neutral `0.5` R8 texture when absent).

| Track | Branch | Lead | Exclusive Ownership |
|---|---|---|---|
| **V21-R** | Read-only | Gemini Neon (`high`) | Research additional Wallhaven-grade wallpaper APIs (anime, abstract, cars, space, nature) -> `/tmp/rastra-v21-sources-research.md` |
| **V21-A** | `feat/v210-shaders-matrix-living-fx` | Gemini Neon (`xhigh`) | `shaders/**`, `crates/bp-core/src/{shader*,effects,transition}.rs`, `crates/bp-core/tests/{effects_v2_parity,shaders_100_qa}.rs` |
| **V21-B** | `feat/v210-wallhaven-infinite-clean-curated` | Gemini Neon (`xhigh`) | `crates/bp-catalog/**`, `scripts/curate-catalog.py`, `catalog/v1/**`, `catalog/v2/**`, `crates/bp-core/src/catalog_builtin.rs`, `crates/bp-app/src/{catalog_runtime.rs,gui/wallhaven_worker.rs,gui/thumb_cache.rs,gui/thumb_worker.rs}` |
| **V21-C** | `feat/v210-ui-pixels-native-ipc-fullres` | Gemini Neon (`xhigh`) | `crates/bp-ui/**`, `host/native/ui/{bp_ui.h,bp_ui_d3d11.c,bp_ui_d3d11_shaders.h,bp_ui_dwrite_c.h,bp_ui_metal.m,bp_ui_metal_shaders.h}`, `host/native/windows/*`, `host/native/macos/*` |
| **V21-D (W2)** | `feat/v210-ga-studio-4k-depth-ai` | Gemini Neon (`xhigh`) | Merge A+B+C, implement `depth_engine.rs` (Tier 2 AI Depth + CLI + GUI toggle), Studio full-res preview + async `MasterResolver`, infinite Wallhaven scroll + API key UI, `gui.rs`/`commands.rs`/`cli.rs`/`config.rs`, G0–G7 Mac + Predator Win11 verification & release `v2.1.0` |
