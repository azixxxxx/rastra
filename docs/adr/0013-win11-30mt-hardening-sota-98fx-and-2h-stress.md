# ADR-0013: Rastra v2.4.0 — Win11/macOS 30-MT Hardening, SOTA 98-FX Anti-Blur Engine, Fail-Closed Purity & 2-Hour Stress Verification

- **Status**: Accepted (`v2.4.0`)
- **Date**: 2026-12-28
- **License**: MIT (`LICENSE`)
- **Extends**: [ADR-0006b](0006-rust-core-clay-ui-and-extreme-optimization.md), [ADR-0008](0008-host-abi-v3-native-helpers.md), [ADR-0009](0009-catalog-v2-precision-search-and-virtualized-library.md), [ADR-0010](0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md), [ADR-0011](0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md), [ADR-0012](0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md)

## 1. Context & Problem Statement

Following `v2.3.2`, a full 30-mega-thread Windows 11 + macOS parity audit exposed five systemic architectural gaps that had to be solved without modifying the frozen ABI v3 header (`host/native/bp_host.h` = 0 diff vs `origin/main`):

1. **Legacy FX cold FXC compile latency (`~10.6 s`)**: compiling the monolithic legacy uber-shader in `crates/bp-core/src/effects.rs` stalled cold Windows 11 `D3DCompile /O1` switches for ~10.6 seconds.
2. **Intel Arc DX11 UMD unbounded `PrivateBytes` growth under continuous switching**: Phase 3 soak testing (`scripts/windows-stress-phase3.ps1`) revealed `+0.51 MiB/s` commit growth (`136.9 -> 1,049.7 MiB` over 30 min) inside Intel Arc 140V's per-`ID3D11Device` pool during nonstop `CreateSwapChainForComposition`/shader churn, even with zero GDI/USER/handle leaks.
3. **Fail-open `ContentPurity` & multi-layer percent-encoding edge cases**: locked Windows cache files, post-purge async download races, corrupt `non_sfw_ratings.json` restarts, and `>= 5`-layer percent-encoded URL/query payloads could weaken fail-closed purity or SSRF/redaction invariants.
4. **Systemic FX blur ("mylo") & dark-scene collapse**: the 294-render baseline audit ([docs/qa/v240-fx-baseline-audit.md](../qa/v240-fx-baseline-audit.md)) found only 4 S-grade and 19 A-grade effects out of 98 active FX due to single-tap bilinear UV warps, aggressive shadow lifting, coarse single-tap mosaic cells, wide untamed bloom, and broken `LIVE` displacement masks.
5. **Lack of end-to-end Win32 UI interaction & multi-hour stress proof**: headless rendering alone could not catch real Win32 mouse/keyboard/hover/resize/focus defects or multi-hour GPU/IPC/UI soak regressions.

## 2. Decisions

### 2.1 Single-Mode Legacy FX Codegen & Transitive WGSL Helper Pruning

- **Single-mode legacy emission (`crates/bp-core/src/effects.rs`)**: emit lean single-mode WGSL shaders for all 30 legacy `FxMode` variants (`0..=5, 7..=30`: `None` + 29 active, code `6` `CMYK` tombstoned -> `Halftone`) without altering `FxMode::is_modular()`, preserving pre/post pass order, `None + matrix_rain -> MatrixRain` routing via `FxConfigV2::effective_mode()`, and Tier-2 `depth_tex` for `LivingScene`/`Breeze`, while stripping unused prologue locals so macOS `xcrun metal -Wall -Werror` compiles with zero warnings.
- **Transitive WGSL helper pruner (`crates/bp-core/src/fx_pack.rs::prune_wgsl_helpers`)**: statically prunes unreachable `fn`, `struct`, `const`, and unused `depth_tex` declarations across all **98 active FX** (`29` legacy + `69` modular).
- **Measured result**: Windows 11 cold FXC compile wall time dropped from **`~10.6 s` to `~451–634 ms`** (`~30–213 ms` net FXC, ~20x speedup); `max_hlsl = 37,610 B` (`specimen`, `<= 64,000 B`), `max_msl = 41,414 B` (`specimen`, avg `30,030 B`), **`98/98` `rastra fx-qa --all` PASS** with `0` FXC and `0` Metal `-Wall -Werror` warnings and `0` NaN.

### 2.2 Bounded Intel Arc D3D11 UMD Device Generation Rotation

- **Root-cause fix (`host/native/windows/bp_win_graphics.c`, `345` LOC `<= 350`, zero ABI change)**: added `#define BP_GRAPHICS_MAX_REUSE 48u` tracked via `uint32_t uses` on `BpGraphics`.
- Once a shared `ID3D11Device` generation reaches 48 display acquisitions, `bp_win_shared_device` marks it `invalidated` so the next display creates a fresh generation; when the retiring generation's last reference drops (`refs == 0`), `bp_win_shared_device_release` destroys it immediately (`g->uses < BP_GRAPHICS_MAX_REUSE`) instead of waiting for the 2000 ms grace window.
- Normal desktop usage (`< 48` consecutive switches) retains 100% warm `22.0 ms` reuse, while sustained torture switching stays bounded forever: Phase 3 `PrivateBytes` dropped from **`1,049.688 MiB` to `223.434 MiB`** at 30 min (`-826.254 MiB`), with flat OLS slopes across all 4 soak phases (`+0.094`, `-0.4301`, `+0.0345`, `-0.0671 MiB/min`).

### 2.3 Fail-Closed `NonSfwLedger`, Publish-After-Purge Barrier & 32-Pass URL Hardening

- **Persisted fail-closed `NonSfwLedger` (`crates/bp-app/src/gui.rs`)**: tracks non-SFW downloaded/cached assets in `non_sfw_ratings.json` (`MAX_NON_SFW_LEDGER_ENTRIES = 2048`, 4 MiB pre-write cap, symlink/reparse checks, `win_retry` atomic replacement). `NonSfwLedger::purge_matching` deletes disk files first and retains any record whose deletion fails; if `non_sfw_ratings.json` is corrupt on startup, `corrupt_fail_closed = true` refuses to overwrite disk across restarts.
- **Publish-after-purge barrier (`commit_gate`)**: added `commit_gate` + `sync_commit_gate()` on `ApplyWorker`, `master_commit_gate` + `sync_commit_gate()` on `MasterResolver`, and `commit_gate` synchronized during cancellation on `ThumbWorker`. Purity step-down (`apply_purity_step_down_purge`) and Wallhaven key clear cancel and synchronize all downloaders strictly before deleting disk files or clearing ledger entries (verified deterministically by `v240_mt28_cancel_before_rename_blocks_nsfw_publish_deterministically`).
- **Fail-closed absence check (`is_confirmed_not_found`)**: returns `true` strictly on `ErrorKind::NotFound` via `symlink_metadata`, ensuring `PermissionDenied` or Windows sharing locks retain ledger records fail-closed.
- **32-pass percent-decoding fixpoint (`crates/bp-catalog/src/url.rs`)**: replaced the 4-pass decoder with `percent_decode_fixpoint_checked` (`MAX_PERCENT_DECODE_PASSES = 32`, returning `(decoded, converged)`), wired across 5 security call sites (`path_has_traversal`, `redact_url_for_log`, `konachan::contains_colon_or_encoded`, `wallhaven::sanitize_q_terms`, `search::parse::is_disallowed_selector_token`) plus a matching 32-pass fail-closed `0..MAX_PERCENT_DECODE_PASSES` per-layer loop over `percent_decode_str` at the 6th call site (`byok::marker_rating`). Fixed `redact_urls_in_text` parenthesis/bracket query handling and Linux `aarch64` `O_NOFOLLOW` (`0x8000`).
- **Windows sharing-violation resilience**: unified `win_retry` backoff across `config.json`, `.pkg`, `depth_engine`, and `catalog_runtime`, plus canonical `cache_root` bounding on all purge paths.

### 2.4 All 98/98 Active FX SOTA Anti-Blur Elevation

- **Anti-blur primitives (`crates/bp-core/src/effects.rs` + `shaders/fx/modes/*.wgsl`)**: added HLSL SM 5.0 / Metal-safe **5-tap Catmull-Rom bicubic sampling (`fx_sample_bicubic`)**, **`fx_dark_guard`** shadow-floor protection, and **4-tap `fx_sample_peak_cell`** highlight-preserving mosaic sampling in `crates/bp-core/src/effects.rs` (for legacy/LIVE FX), paired with per-mode 5-tap Catmull-Rom samplers (e.g. `waves_bicubic5`, `shear_bicubic5`, `ripple_bicubic5`), dark-floor guards, 1px analytical anti-aliasing, circular optical bokeh, and `<= 10`-tap budgets across `shaders/fx/modes/*.wgsl` (`shaders/fx/common/fx_std.wgsl` kept stable), with `0` local `array<` GPU spills and `0` unsafe shader hazards (`pow(` outside `fx_pow_safe`, `smoothstep(`, `textureSample(`, `sin(dot(`).
- **Full category elevation (MT #14–#22)**: upgraded all 69 modular FX across `GRID`, `PRINT`, `GEO`, `GLASS`, `LIGHT`, `PAINT`, `GLITCH`, `WARP` plus all 29 legacy (incl. 6 `LIVE`: `living_scene`, `water_flow`, `sunbeams`, `breeze`, `particles`, `twinkle`) modes.
- **`FxParams::from_v2` LIVE motion & slider wiring**: kept `LIVE` (`25..=30`) and always-animated legacy modes animating when the GUI passes `motion = 0.0`, while wiring Studio `param_a/b/c` sliders across modes `1..=24` and preserving `c13..c15` LIVE ABI.
- **Measured quality & throughput**: `98/98` `fx-qa --all` PASS on macOS Metal & Win11 D3D11 (`0` warnings, `0` NaN, `87/87` static-invariant `mae_static = 0.0`), `87/87` legacy/LIVE quality renders with **`0` CRUSHED / `0` CLIPPED / `0` NEAR_NOOP**, and **`57.17 FPS`** mean (`54.38–58.30 FPS`) sustained across 79 native `2880×1800` holds in Phase 4.

### 2.5 Live Win32 UI Click-Through Automation & 4-Phase 2-Hour Win11 Stress Harness

- **Opt-in GUI inspect hook (`RASTRA_UI_TEST_INSPECT_FILE` in `crates/bp-app/src/gui.rs`)**: zero overhead when unset, zero secrets (boolean-only key flags), atomic symlink-safe JSON snapshots of active layout hit regions and state.
- **6-suite Win32 click-through harness (`scripts/windows-ui-clickthrough.ps1`)**: verifies real mouse/keyboard/wheel/drag/resize flows across `blade` (`11/11`), `library` (`10/10`), `filters` (`8/8`), `studio-saved` (`11/11`), `studio-fx` (`9/9`), and `displays` (`10/10`) = **`59/59 PASS`** (`172.2 s`).
- **4-phase `120.43 min` aggressive Windows 11 stress soak (`scripts/windows-stress-phase1..4.ps1`)**:
  - **Phase 1 (`30.12 min`)**: all `98/98` FX sweep storm (`6,575` switches, `28,959` frames, active `PrivateBytes` OLS `-0.4301 MiB/min`, settled `WSPriv <= 0.836 MiB`).
  - **Phase 2 (`30.17 min`)**: live Win32 GUI torture (`107/107` cold open/close cycles, `14,009` Win32 inputs, `0.0 MiB` GUI RAM on every close, daemon steady OLS `+0.0345 MiB/min`, settled `WSPriv = 0.465 MiB`).
  - **Phase 3 (`30.02 min`)**: IPC flood (`31,493` OK), raw pipe fuzz (`6,342/6,342` rejected), corrupt-media rollback (`13,575/13,575`), file-lock torture (`5,679` locks, `0` corrupt `config.json`), dual-instance mutex (`1,810/1,810`), display/DPI events (post-fix `PrivateBytes` `223.434 MiB`, OLS `+0.094 MiB/min`).
  - **Phase 4 (`30.12 min`)**: sustained full-res `2880×1800` (`render_scale = 1.0`, `60 fps`) heavy SOTA FX & Shader+FX production soak (`79` holds, `100,580` frames, `57.17 FPS` mean, active OLS `-0.0671 MiB/min`, settled `WSPriv <= 0.695 MiB`).

## 3. Consequences & Guardrails

- **ABI v3 preserved**: `host/native/bp_host.h` remains 0-diff vs `origin/main`; all 69 native `.c`/`.m` files stay `<= 350` LOC and `<= 160` cols.
- **Dual-OS G6 sign-off**: validated by triple independent Win11 G6 audit ([docs/qa/v240-final-g6-audit.md](../qa/v240-final-g6-audit.md)) and macOS Metal parity + architectural review ([docs/qa/v240-macos-parity-astra.md](../qa/v240-macos-parity-astra.md)) with zero open P0/P1/P2 findings.
- **Reproducible regressions**: future PRs can re-run `rastra fx-qa --all`, `scripts/windows-ui-clickthrough.ps1`, and `scripts/windows-stress-phase1..4.ps1` without touching a live production desktop daemon or `HKCU\...\Run`.
