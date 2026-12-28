# HANDOFF - 2026-12-28 - Rastra v2.4.0 Release-Ready (MT #29 Complete; MT #30 Pending)

Target: `v2.4.0` (`feat/v240-mt29-version-docs-sync` -> `feat/v240-win11-30mt-audit` -> `main`) | License: `MIT` | MSRV: `1.88` | ABI: `bp_host.h` v3 (`0` diff vs `origin/main`).

## Summary of Rastra v2.4.0 (`ADR-0013`, 29/30 MTs Complete)

- **Single-Mode Legacy FX & Transitive WGSL Pruner (`7072bd8`)**: emits single-mode pruned WGSL for all 30 legacy variants (`None` + 29 active; code `6` tombstoned) + 69 modular modes (`prune_wgsl_helpers`), cutting Win11 cold FXC compile from `~10.6 s` to **`~451–634 ms`** (`~30–213 ms` net FXC) with `max_msl = 41,414 B` and `max_hlsl = 37,610 B`.
- **Intel Arc D3D11 Device Rotation (`d6ee19d`, `bp_win_graphics.c`, `345` LOC)**: bounded `BP_GRAPHICS_MAX_REUSE = 48u` eliminates UMD commit growth (`1,049.7 -> 223.4 MiB`, steady OLS `+0.094 MiB/min`, `0` GDI/USER/thread leaks) while keeping `22.0 ms` warm switches.
- **All 98/98 Active FX SOTA Anti-Blur (MT #13–#22)**: 5-tap Catmull-Rom bicubic sampling (`fx_sample_bicubic`/`fx_dark_guard`/`fx_sample_peak_cell` in `effects.rs` + per-mode helpers in `shaders/fx/modes/*.wgsl`), 1px analytical AA, circular optical bokeh, `<= 10` tap budgets, `0` local `array<` spills, and `FxParams::from_v2` LIVE motion fix (`98/98 fx-qa PASS` on Metal & D3D11, `0` warnings, `0` NaN, `0` CRUSHED/CLIPPED/NEAR_NOOP).
- **Fail-Closed Purity & Security Hardening (MT #05, #09, #27, #28)**: persisted `NonSfwLedger` (`non_sfw_ratings.json`, `MAX_NON_SFW_LEDGER_ENTRIES = 2048`, `corrupt_fail_closed`), `commit_gate` publish-after-purge barriers across `ApplyWorker`/`MasterResolver`/`ThumbWorker`, `is_confirmed_not_found`, 32-pass fail-closed percent-decoding across 6 security call sites (`percent_decode_fixpoint_checked` + `byok::marker_rating`), and unified `win_retry` sharing-violation backoff.
- **UI/UX Polish & `59/59` Win32 Click-Through (`RASTRA_UI_TEST_INSPECT_FILE`, MT #07–#12)**: hardened 5-theme WCAG AA + hover/`prev_dark` matrix, Studio `SAVED` drawer & FX slab, Library search/filters/tabs, Displays topology & optical centering, Command Blade `InFlightApply` tracking (`59/59 PASS` across 6 suites in `172.2 s`).
- **4-Phase `120.43 min` Win11 Stress Soak (`docs/qa/v240-stress-phase1..4.md`)**:
  - Phase 1 (`30.12 min`): `98/98` FX storm (`6,575` switches, OLS `-0.4301 MiB/min`, settled `WSPriv = 0.836 MiB`).
  - Phase 2 (`30.17 min`): live Win32 GUI torture (`107/107` cold open/close -> `0.0 MiB` closed, `14,009` inputs, daemon OLS `+0.0345 MiB/min`, settled `WSPriv = 0.465 MiB`).
  - Phase 3 (`30.02 min`): IPC flood (`31,493` OK), pipe fuzz (`6,342/6,342`), rollbacks (`13,575/13,575`), file locks (`5,679`), mutex (`1,810`), OLS `+0.094 MiB/min`.
  - Phase 4 (`30.12 min`): full-res `2880×1800` heavy SOTA FX (`79` holds, **`57.17 FPS`** mean, `100,580` frames, OLS `-0.0671 MiB/min`, settled `WSPriv = 0.695 MiB`).
- **Version, Packaging & Docs Sync (MT #29)**: bumped `Cargo.toml`, `Cargo.lock`, and `packaging/{homebrew,scoop,winget}` to **`2.4.0`**; wrote `ADR-0013`; synced `README.md`, `docs/DESIGN.md`, `docs/adr/README.md`, `crates/bp-catalog/README.md`, and all `docs/wiki/*` pages.

## Observed Gate Verification (`v2.4.0`)

| Gate | macOS arm64 (`v2.4.0` HEAD) | Predator Windows 11 `26H2` x64 |
|---|---|---|
| **G0 / G2** | `cargo check` + `clippy -D warnings` **PASS** (`0` warn) | `cargo check` + `clippy -D warnings` **PASS** (`0` warn, `0` MSVC `/W3`, MT #27) |
| **G-LOC / ABI** | **PASS**: `69` `.c`/`.m` files `<= 350` LOC & `<= 160` cols; `bp_host.h` `0` diff | Same (`0` diff, `0` AI trailers) |
| **G1 Tests** | **`772 passed, 0 failed, 7 ignored`** (`packaging_manifests` PASS) | **`755 passed, 0 failed, 7 ignored`** (MT #27; re-run post-MT #28/#29 in MT #30) |
| **G3 / G4 Binary** | **`rastra 2.4.0`** (`3,780,864 B` = **`3.61 MiB`** `<= 5.5 MiB`) | **`4,388,352 B`** = **`4.19 MiB`** `<= 5.5 MiB` (MT #27; rebuild `2.4.0` in MT #30) |
| **FX / UI / G7** | **`98/98 fx-qa PASS`** (`0` Metal warn), `4/4` headless PNGs PASS, live IPC PASS | **`98/98 fx-qa PASS`** (`0` FXC warn), **`59/59`** UI click-through PASS, **`120.43 min`** stress PASS |
| **G6 Audits** | MT #28 dual G6 **APPROVED** (0 open P0/P1/P2) | MT #27 triple G6 **APPROVED** (0 open P0/P1/P2) |

## Next Steps — MT #30 (Final Merge, Tag & Install)

1. Merge `feat/v240-mt29-version-docs-sync` into `feat/v240-win11-30mt-audit` and verify Predator Win11 `G0–G2` + `G4` `2.4.0` release build (`rastra.exe --version`, `packaging_manifests`, `windows-smoke.ps1`).
2. Package `Rastra-2.4.0-macos-arm64.dmg` + `rastra-2.4.0-windows-x64.zip`, inject real `SHA256SUMS.txt` digests via `scripts/update-manifests.py`, verify `v20_video_ci`, merge to `main`, tag `v2.4.0`, and install on macOS & Predator Win11.
