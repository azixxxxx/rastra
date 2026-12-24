# HANDOFF - 2026-12-24 - v0.1.3 Windows 11 Real Engine + HLSL Emitter Complete

Target: `v0.1.4 -> v1.0.0` (Phase 2: Floating `0px` Bauhaus + Morning-Dew Liquid Glass Studio UI) | Base: `main` (PR #2 `v0.1.3` ready/merged) | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: `v0.1.3` is complete with full macOS Metal + Windows 11 D3D11/DirectComposition/MediaEngine/Named Pipe parity, pure-Blood HLSL SM 5.0 emitter, cross-OS reproducible `package.lock`, and green GitHub Actions `windows-2025` Gate G4.

## Verified Baseline (`v0.1.3`)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` (Mac, Predator, CI `macos-arm64` & `windows-2025`) |
| G1 `blood test --all-errors` | PASS | `58/58` passed, `0` failed, `0` refused (Mac, Predator, CI `windows-2025`) |
| G2 `blood lint --json` | PASS | exit 0, `warnings=0`, `advice=91` (Mac) / `92` (Win) |
| G3 macOS build + live IPC | PASS | `dist/bloodpaper` built; `smoke-render aurora` GPU+CPU & GUI (`p50=17-43 us`); live IPC `--duration 4`; `0` stray processes |
| G4 Windows 11 CI & Predator | PASS | CI `windows-2025` (pinned Blood `0.0.19`, clean `package.lock`, native exe, D3D11 WARP `aurora` + `dithering` + GUI); Predator `dist\bloodpaper.exe` (`3.72 MiB`), `12/12` shaders GPU PASS, `aurora` GPU `514 ms` warm / `949 ms` cold vs `206.82s` CPU (`218x-402x`), MP4 `3/3` PASS (`0` DXVA crashes), live Named Pipe `aurora`/`PNG`/`MP4`/`pause`/`stop` RC=0, `0` processes |
| G5 Performance & LOC | PASS | Live Win11 shader switch `16 ms`, `79 MiB` RSS; all 12 `host/native/windows/*` `<= 330` LOC, all 11 `host/native/macos/*` `<= 335` LOC |
| G6 Independent Review | PASS | DeepSeek V4.1 Flash (`0 P0, 0 P1`) + Gemini Neon xhigh (`0 P0, 0 P1`); `host/native/bp_host.h` ABI v2 untouched |
| G7 Visual QA & Parity | PASS | Bit-exact `4/4` RGB parity (`Delta=(0,0,0)`) Mac Metal vs Predator D3D11 `aurora` (`640x360 @ t=2.5s`); headless GUI PNG verified on both OSes (`v0.1.3`) |

## Key Changes Landed in `v0.1.3`

- **HLSL SM 5.0 Emitter (`core/shader_hlsl.blood`)**: `cbuffer Frame : register(b0)` (32B), `cbuffer Params : register(b1)` with `: packoffset(...)`, `shader_vs`/`shader_fs`, top-left `SV_Position` (no UV Y-flip), single-arg vector splat casts `((uint3)(16u))`, token-boundary builtins, optional `hlsl` in `core/ipc.blood` (`v:1`), Windows-only routing (`target_os() == 2`).
- **Windows 11 Modular Engine (`host/native/windows/bp_win_*.c`)**: replaced `bp_win11.c` (843 LOC) with 12 modular files (`<= 330` LOC each): DirectComposition + D3D11 (`ID3D10Multithread`, `d3dcompiler_47.dll`, DXBC cache, WARP fallback) + `IMFMediaEngineEx` (`UpdateVideoStream` Fill/Fit/Stretch) + Named Pipe (`PIPE_REJECT_REMOTE_CLIENTS`, user-SID DACL, heap-refcounted `BpWinIpcCall` main-loop queue) + `TaskbarCreated`/`WM_DISPLAYCHANGE`/`DEVICE_REMOVED` recovery.
- **Portable `package.lock` & CI Gate G4**: normalized NTFS/POSIX execute bits on `pkg/ui` via `scripts/blood`, `scripts/blood.cmd`, `scripts/git-portable`; added pinned `windows-seed-ir` + cached `windows-2025` G4 job in `.github/workflows/ci.yml`.

## Residual Risks & Notes

- Always use `./scripts/blood` (macOS/Linux) or `.\scripts\blood.cmd` (Windows) for `pkg fetch`/`check`/`test` so `package.lock` stays clean across NTFS and POSIX.
- Multi-monitor hot-plug (`D1/D2`) and live Explorer restart soak were audited statically and code-reviewed, not soak-tested on dual physical monitors (Predator currently has 1 active panel).
- Matrix types remain outside `pkg/shader v0.0.19` subset (covered by golden test).
- `TS-Bridge-Daemon` scheduled task on Predator points to a missing `pythonw.exe` (external host config, outside Bloodpaper repo).

## Next Milestone: `v0.1.4` — Floating `0px` Bauhaus + Morning-Dew Liquid Glass Studio UI

- Assignee: Milestone Lead (`gemini-4-neon`) + UI workers (`gemini-helium`) against locked `docs/DESIGN.md` and `docs/design/01..04.jpg`.
- Scope: rebuild `app/gui_theme.blood`, `app/gui_views.blood`, `app/gui.blood` (persistent Command Blade, 5 themes + Auto-Adapt luminance, `STUDIO`/`LIBRARY`/`DISPLAYS` views, live GPU shader preview canvas).
- StepFun Peak Status (checked `TZ=Asia/Shanghai date "+%u %H:%M"`): **Fri `03:00 CST` (OFF-PEAK until `09:00 CST`)**. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK).
