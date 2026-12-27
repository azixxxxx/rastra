# HANDOFF - 2026-12-27 - Rastra v2.2.1 GA Released & Installed (macOS arm64 + Windows 11 x64)

Target: `v2.2.1` GA (`main`, tag `v2.2.1`) | License: `MIT` | MSRV: `1.88` (verified on `rustc 1.95.0` macOS & `rustc 1.100.1` Win11).

## Summary of Rastra v2.2.1 GA (Full Closure of 15 Audits `D01`-`D15` + 3h Soak `S01`)

- **C1 (`feat/v221-native-audit-closure`) — Native Win11/macOS Security, Parity & Shader QA**:
  - `D14-P1-1`/`P1-11`: WinHTTP `WinHttpSetStatusCallback` (`CONNECTED_TO_SERVER` private/loopback IP guard against DNS rebinding) + ISO C11 `%ls` + fail-closed `BP_ERR_PERMISSION` when private temp-file DACL (`D:P(A;;FA;;;SID)`) fails.
  - `D14-P1-8`/`P1-9`/`P1-10`: Windows Scene `LINEAR` sampler, Studio Preview `Frame` `dpr`/`seed` parity, separated-axis D3D11 Dual-Kawase blur matching macOS Metal.
  - `D14-P2-2/4/5`: `WAIT_TIMEOUT` skip-present, `BpPreviewRing` TDR device invalidation, `bp_win_scene.c` `bp_win_hr` TDR handling & `WideCharToMultiByte` guard.
  - `D08-P2-02`/`P2-04`: `force_loop_bounding: true` for custom untrusted WGSL -> MSL; non-ignored test verifying byte-equality of all 28 standalone `.wgsl` files and zero orphans.
- **C2 (`feat/v221-gui-depth-audit-closure`) — GUI Debounce, ExtraSources, Studio Off-Thread & Depth**:
  - `D03-P1-18`/`P1-19`: 400 ms trailing debounce on `persist_gui_config` (flush on APPLY/key-commit/exit); 350 ms debounce & stale-item replacement for `ExtraSources`.
  - `D04-P1-8` + `D04-P2-1/3/4/7/8/10` + `D06-P1-5`: off-thread 4K local image & `ffmpeg` poster decode via `MasterResolver`, stale `.downloading` PID/age cleanup, fast `model_status_fast` GUI startup, `catch_unwind` worker recovery, `ToggleDepthAi` OFF cancel/drop, custom `.wgsl` compile-error cache, separate `rastra-depth-installer` thread, strictly atomic `commit_verified_model` (no `fs::copy` fallback).
- **C3 (`feat/v221-connectors-pkg-ci-closure`) — Connectors, Allowlist, Packaging & CI**:
  - `D11-P1-4` + `D04-P2-11`: production `AlphaCodersTransport`/`RateLimitHeaders`/`429 Retry-After` wiring; `is_allowed_catalog_host` + strict shard-name validation before network I/O.
  - `D15-P1-4`/`P1-6`/`P1-9`: Homebrew/Scoop/WinGet manifests synced to `2.2.1` + `scripts/update-manifests.py`, CI binary-size (`<= 5.5 MiB`) & `--version` parity gates, `docs/adr/README.md` + `ADR-0006a`/`ADR-0006b` disambiguation.

## Observed Gate Verification (`v2.2.1`)

| Gate | macOS arm64 (`rustc 1.95.0`) | Predator Windows 11 x64 (`rustc 1.100.1`) |
|---|---|---|
| **G-LOC** (`native-hygiene`) | **PASS**: 63/63 `.c`/`.m` `<= 350` LOC & `<= 160` cols, 0 violations | Same HEAD |
| **G0 / G1 (`cargo test`)** | **PASS**: **619 passed, 0 failed, 7 ignored** | **PASS**: **602 passed, 0 failed, 7 ignored** |
| **G2 (`clippy -D warnings`)** | **PASS**: **0 warnings** | **PASS**: **0 warnings** |
| **G3 / G4 Release Binary** | **`rastra 2.2.1` (`3.0 MiB` <= 5.5 MiB)**, installed `/Applications/Rastra.app` + CLI | **`rastra.exe 2.2.1` (`3.392 MiB` <= 5.5 MiB, 0 warnings)** |
| **G6 Independent Audits** | C1 + C2 + C3 all Mistral 5 Flash `max` **`APPROVED`** (`0 P0 / 0 P1`) | Verified on real Win11 hardware |
| **Live WinHTTP + G7 D3D11** | `v2.2.0` 3h `S01` (`900/900`, `0` crash) + 30-sw 4K RSS plateau `85.6->87.75->59.25 MiB` | **`G4_WIN11_V221_APPROVED`**: WinHTTP `depth-model install` `49.6 MiB` (`D:P(A;;FA;;;SID)`, `ready`), D3D11 G7 crisp (`2560x1520`) |

## Process & Repo Hygiene

- `pgrep -fl rastra` (macOS) & `Get-Process rastra` (Win11): empty (`0` processes).
- MIT license preserved; zero AI trailers; all `feat/v221-*` worktrees and branches cleaned up.
