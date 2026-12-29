# HANDOFF - 2026-12-29 - Rastra v2.4.2 macOS Parity, Win11 Occlusion/RAM Diet & Version/Docs Bump

Target: `v2.4.2` (`fix/v242-win11-occlusion-ram-diet` -> `main`) | License: `MIT` | MSRV: `1.88` | ABI: `bp_host.h` v3 (`0` diff vs `origin/main`).

## Summary of Rastra v2.4.2 (`fix/v242-win11-occlusion-ram-diet`, built on `v2.4.1`)

- **Windows 11 Maximized & Fullscreen Occlusion Auto-Pause (`host/native/windows/bp_win_occlusion.c`, `219` LOC `<= 350`)**:
  - Per-monitor top-down Z-order window scan (`GetTopWindow` / `GetWindow(..., GW_HWNDNEXT)`, stopping at `SHELLDLL_DefView` so `Win+D` Show Desktop never false-triggers) checking `mi.rcMonitor`, `mi.rcWork` (`>= 95%` overlap or `4px` edge fit), `IsZoomed`, and `DWMWA_EXTENDED_FRAME_BOUNDS`, while filtering out `DWMWA_CLOAKED`, `WS_EX_TOOLWINDOW`, transparent layered, shell/desktop, and unzoomed `RastraUiWindow` windows.
  - Event-driven `SetWinEventHook` across 5 ranges (`EVENT_SYSTEM_FOREGROUND`, `MOVESIZEEND`, `MINIMIZESTART..MINIMIZEEND`, `OBJECT_DESTROY..HIDE`, `OBJECT_LOCATIONCHANGE`; `50 ms` fast / `150 ms` debounce) plus a `1s` active polling fallback (`BP_WIN_ACTIVE_POLICY_US`) in `bp_win_loop.c`.
- **Windows 11 Active-Shader RAM Diet (`bp_win_loop.c`, `bp_win_graphics.c`, `bp_win_daemon.c`)**:
  - `5s` active settle (`BP_WIN_ACTIVE_TRIM_SETTLE_US`) and post-compiler-unload trim invoke `bp_win_image_cache_trim()` (for non-image modes), `bp_win_device_trim()` / video-safe `bp_win_device_trim_dxgi()`, and `bp_win_trim_working_set()`.
  - Measured on Predator Windows 11 `2880x1800` Intel Xe: active shader `WorkingSetPrivate` reduced from **`152.7 MB`** to **`2.73-3.29 MB`** active and **`0.40-0.55 MB`** when auto-paused/occluded.
- **Decoupled Manual vs Auto-Pause (`crates/bp-app/src/gui.rs`)**:
  - `TogglePause` toggles explicit `manual_paused` only (`!state.daemon_paused`), treating `daemon_auto_paused` as read-only occlusion/battery state across both macOS and Windows 11.
- **Version, Packaging & Docs Bump (`2.4.1 -> 2.4.2`)**:
  - Bumped `Cargo.toml`, `Cargo.lock`, and all 5 manifests in `packaging/{homebrew,scoop,winget}` to **`2.4.2`** (`scripts/update-manifests.py --check` PASS); synced `README.md`, `docs/DESIGN.md`, and `docs/wiki/{README,architecture,performance-and-qa,platforms-and-shaders,model-routing-release}.md`. `AGENTS.md` and `host/native/bp_host.h` remain `0` diff.

## Observed Gate Verification (`v2.4.2`)

| Gate | macOS arm64 (`fix/v242-win11-occlusion-ram-diet`) | Predator Windows 11 `26H2` x64 |
|---|---|---|
| **G0 / G2** | `cargo check` + `clippy -D warnings` **PASS** (`0` warn) | Verify `2.4.2` bump in final Win11 release sweep |
| **G-LOC / ABI** | **PASS**: all 70 `.c`/`.m` files `<= 350` LOC (`bp_win_occlusion.c` = `219`); `bp_host.h` & `AGENTS.md` `0` diff | Same (`0` diff, `0` AI trailers) |
| **G1 Tests** | **`778 passed, 0 failed, 7 ignored`** (`packaging_manifests_are_self_consistent_and_current` PASS) | Re-run on `2.4.2` during Win11 final sweep |
| **G3 / G4 Binary** | **`rastra 2.4.2 (Rust + naga + clay.h)`** (`3,797,408 B` = **`3.62 MiB`** `<= 5.5 MiB`) | Rebuild `rastra.exe 2.4.2` on Predator Win11 |
| **98-FX QA** | **`98/98 fx-qa PASS`**, `0` `xcrun metal -Wall -Werror` warn, `0` NaN, `max_msl = 41,414 B`, `max_hlsl = 37,610 B` | Active shader RAM verified `152.7 MB -> 2.73-3.29 MB` active / `0.40-0.55 MB` paused |
| **Headless GUI / G7** | **PASS** (`1280x760@2x`, `3,524,429 B` PNG inspected & deleted, Clay `245,824/393,216 B` = `62.5%`, GPU `36.52 MiB`) | Re-verify headless GUI & `windows-ui-clickthrough.ps1` on `2.4.2` |
| **Manifests / Hygiene** | `scripts/update-manifests.py --check` **PASS** (`2.4.2`, 5 files); `pgrep -fl '[r]astra'` empty | Same |

## Next Steps

1. Run final Windows 11 `G0-G2` + `G4` build (`rastra.exe --version` = `2.4.2`) and smoke/click-through verification on Predator against `origin/fix/v242-win11-occlusion-ram-diet`.
2. Package `Rastra-2.4.2-macos-arm64.dmg` + `rastra-2.4.2-windows-x64.zip`, inject real `SHA256SUMS.txt` digests via `scripts/update-manifests.py`, merge to `main`, and tag `v2.4.2`.
