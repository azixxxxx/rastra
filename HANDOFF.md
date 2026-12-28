# HANDOFF - 2026-12-28 - Rastra v2.3.2 Released & Installed (macOS arm64 + Windows 11 x64)

Target: `v2.3.2` (`main`, tag `v2.3.2`) | License: `MIT` | MSRV: `1.88` (verified on macOS arm64 & Predator Windows 11 `26H2` x64).

## Summary of Rastra v2.3.2 (Live Win11 Desktop Parity, Rapid FX & Studio Saved Drawer)

- **Win11 `24H2`/`26H2` Raised `Progman` Static Wallpaper Visibility (`bp_win_static_dcomp.c`)**:
  - Replaced invisible GDI `WS_CHILD | WS_EX_LAYERED` `STATIC_DIB` on raised `Progman` (`WS_EX_NOREDIRECTIONBITMAP`) with a single-present `D3D_DRIVER_TYPE_WARP` DirectComposition presenter (`bp_win_static_dcomp.c`, `94` LOC; keeps `STATIC_DIB` on classic `WorkerW`).
  - Empirically verified on Predator Windows 11 `26H2` (`26300.10253`, `2880×1800`) via `PrintWindow(Progman, PW_RENDERFULLCONTENT=2)`: 100% pixel-exact visible on IDLE->image (`131 ms`, **`0.20 MiB` WSPriv**, `61.12 MiB` Commit, `igc64=False`, `igd10umt64xe=False`), image->image (`114 ms`), `aurora -> image` post-handoff (`+1500ms`/`+4500ms`, `0.25 MiB` WSPriv), and image + static FX (`halftone`, `iso_extrude`, `0` FXC `warning X4000`).
- **1-Click Instant Rapid FX Switching (macOS Metal + Win11 D3D11)**:
  - Added `bp_ui_presenter_preview_pending()` + `Presenter::preview_pending()` so `studio_preview.rs` never latches `last_sig` while background shader/FX compilation is in flight and settles to 0% idle immediately upon completion.
  - Added 1-deep latest-request coalescing queues per channel (`shader`/`fx`) + locked `PostMessageW` window wake (`bp_ui_d3d11_compiler.c`) and serial per-channel `wantedKeys` coalescing (`bp_ui_metal_preview.m`).
- **Calm Command Blade, Transparent Source Tabs, Bulletproof `WEBB/ESO` Filter & Studio `SAVED` Drawer**:
  - Removed the full-blade orange progress sweep colliding with the active tab underline; replaced with calm breathing alpha + inner `2px` smooth ping-pong bar strictly inside the `60px` `SAVING` button.
  - Renamed Library tabs to transparent names (`ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS`) and hardened `space_feeds.rs` (`v2` cache + startup purge of stale junk + positive astrophotography cues + expanded denylist rejecting banners, calendars, workshops, engineers, constellation star charts, and chemical plots).
  - Added collapsible left `SAVED` drawer in Studio (`[` shortcut, symlink-safe & bounded disk discovery across `wallhaven/`, `extra_sources/`, `resolved/`, and local imports, hardware-clipped scrollable rows with `64×40` thumbnails, 1-click select, and `[ ▶ ]` quick-apply; hides bottom-left Swiss Index while open).
- **G6 Independent Audit (Mistral 5 Flash `max`)**: 0 P0; resolved 1 P1 (`PostMessageW` moved inside `pool->lock`) + P2 hardenings (`m->height` pitch, symlink containment + 2048/dir scan cap in `refresh_saved_items`, dead clause cleanup).

## Observed Gate Verification (`v2.3.2`)

| Gate | macOS arm64 | Predator Windows 11 `26H2` x64 |
|---|---|---|
| **G0 / G2** | `cargo check` + `clippy -D warnings` **PASS** (`0` warn) | `cargo clippy -D warnings` **PASS** (`0` warn, `0` MSVC `/W3`) |
| **G-LOC & Hygiene** | **PASS**: all `.c`/`.m` `<= 350` LOC & `<= 160` cols; `bp_host.h` 0 diff; 0 AI trailers | Same HEAD (`v2.3.2`) |
| **G1 Tests** | **`717+ passed`**, `0 failed` | **`697 passed`**, `0 failed`, `7 ignored` |
| **G3 / G4 Release Binary** | **`rastra 2.3.2` (`3.4 MiB <= 5.5 MiB`)**, installed `/Applications/Rastra.app` + `/opt/homebrew/bin/rastra` | **`rastra.exe 2.3.2` (`3.97 MiB <= 5.5 MiB`)**, installed `%LOCALAPPDATA%\Rastra` + `rastra-2.3.2-windows-x64.zip` |
| **G4/G5 Live Desktop + FX QA** | `smoke-render`, `v232_headless_visual_qa_renders` PASS | **`69/69 fx-qa PASS`** (`0` FXC warnings), `PrintWindow(Progman, 2)` 100% visible across static/transition/FX, **`0.20 MiB` WSPriv** (`igc64=False`), headless D3D11 GUI **PASS** |

## Active Worktrees & Next Steps

- Active temporary worktrees: **none** (all cleaned up). Temporary external threads: **all archived**.
- Ready for user testing of `v2.3.2` on both macOS and Predator Windows 11!
