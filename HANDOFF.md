# HANDOFF - 2026-12-28 - Rastra v2.4.1 macOS Parity, 98-FX QA & Version/Docs Bump

Target: `v2.4.1` (`fix/v241-ux-fx-polish` -> `main`) | License: `MIT` | MSRV: `1.88` | ABI: `bp_host.h` v3 (`0` diff vs `origin/main`).

## Summary of Rastra v2.4.1 (`fix/v241-ux-fx-polish`, built on `v2.4.0` / `ADR-0013`)

- **1-Click Cold FX Apply Parity (D3D11 + Metal)**: `bp_d3d_pv_release_targets` (`host/native/ui/bp_ui_d3d11_preview.c`) preserves `compile_pending` across target reallocation so first cold FX selection on a clean image wallpaper renders automatically without a second click. Verified macOS `host/native/ui/bp_ui_metal_preview.m` (`350` LOC `<= 350`) already preserves `compilePending` inside `bp_pv_ensure_targets` with zero wipe bug.
- **Distinct `Living Scene` (`mode == 25`) vs `Water Flow` (`mode == 26`)**: `living_scene` in `crates/bp-core/src/effects.rs` replaces water ripple evaluation with smooth 5-tap Catmull-Rom 3D depth-guided camera sway parallax, gentle focal breathing zoom, drifting volumetric mist, diagonal light wash, and ambient highlight shimmer — visually and structurally distinct from `water_flow`.
  - `living_scene (code=25)`: `MSL = 30,857 B`, `HLSL = 26,523 B`, `MAE_static = 0.027090`, `MAE_clean = 0.0284`, `MAE_anim = 0.0271`, `nan = 0`.
  - `water_flow (code=26)`: `MSL = 25,022 B`, `HLSL = 21,153 B`, `MAE_static = 0.014966`, `MAE_clean = 0.0119`, `MAE_anim = 0.0150`, `nan = 0`.
- **Always-Pinned `CLEAR` at Slot 0 of Every FX Category Tab**: `StudioFxId::Clean` (`CLEAR`) is pinned at slot 0 across every Studio category page (including the `2x4` `LIVE` grid) without changing `active_category` when clearing the active FX.
- **Decluttered `FILTERS` Popover + Fail-Closed `FEED: ALL | ONLY NSFW`**: removed duplicated 3-way `CONTENT` purity row from `FILTERS` (owned by bottom Filter Blade pill); added `FEED: ALL | ONLY NSFW` toggle shown ONLY under `NSFW`, wired across UI, Library/`SAVED` filtering, Wallhaven (`purity=001`, requires personal API key), Konachan (`rating:explicit`), AlphaCoders, and GUI workers with keyless Wallhaven / Space infinite-scroll guards.
- **Version, Packaging & Docs Bump (`2.4.0 -> 2.4.1`)**: bumped `Cargo.toml`, `Cargo.lock`, and all 5 manifests in `packaging/{homebrew,scoop,winget}` to **`2.4.1`** (`update-manifests.py --check` PASS); synced `README.md`, `docs/DESIGN.md`, `crates/bp-catalog/README.md`, and `docs/wiki/*`. `AGENTS.md` and `host/native/bp_host.h` remain `0` diff.

## Observed Gate Verification (`v2.4.1`)

| Gate | macOS arm64 (`fix/v241-ux-fx-polish`) | Predator Windows 11 `26H2` x64 |
|---|---|---|
| **G0 / G2** | `cargo check` + `clippy -D warnings` **PASS** (`0` warn) | Verify `2.4.1` bump in final Win11 release sweep |
| **G-LOC / ABI** | **PASS**: `bp_ui_metal_preview.m` = `350` LOC (`<= 350`); `bp_host.h` & `AGENTS.md` `0` diff | Same (`0` diff, `0` AI trailers) |
| **G1 Tests** | **`778 passed, 0 failed, 7 ignored`** (`packaging_manifests` PASS) | Re-run on `2.4.1` during Win11 final sweep |
| **G3 / G4 Binary** | **`rastra 2.4.1`** (`3,797,408 B` = **`3.62 MiB`** `<= 5.5 MiB`) | Rebuild `rastra.exe 2.4.1` on Predator Win11 |
| **98-FX QA** | **`98/98 fx-qa PASS`**, `0` `xcrun metal -Wall -Werror` warn, `0` NaN, `max_msl = 41,414 B`, `max_hlsl = 37,610 B` | Re-verify `98/98 fx-qa` + `windows-ui-clickthrough.ps1` on `2.4.1` |
| **Headless GUI / G7** | **PASS** (`1280x760@2x`, `3,524,429 B` PNG inspected & deleted, Clay `245,824/393,216 B` = `62.5%`, GPU `36.52 MiB`) | Baseline `v2.4.0` `59/59` click-through + `120.43 min` soak PASS |
| **Manifests / Hygiene** | `scripts/update-manifests.py --check` **PASS** (`2.4.1`, 5 files); `pgrep -fl rastra` empty | Same |

## Next Steps

1. Run final Windows 11 `G0-G2` + `G4` build (`rastra.exe --version` = `2.4.1`), `windows-smoke.ps1`, and `windows-ui-clickthrough.ps1` on Predator against `origin/fix/v241-ux-fx-polish`.
2. Package `Rastra-2.4.1-macos-arm64.dmg` + `rastra-2.4.1-windows-x64.zip`, inject real `SHA256SUMS.txt` digests via `scripts/update-manifests.py`, merge to `main`, and tag `v2.4.1`.
