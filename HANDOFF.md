# HANDOFF - 2026-12-24 - v0.1.2 Windows Native Smoke

Target: `v0.1.2` | Base: `main` `d17821e` | Branch: `feat/BP-v012-daemon-ipc-abi-v2` | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: macOS gates and Windows 11 native build + bounded runtime smoke on Predator are green. PR #1 (`v0.1.2`) reviewed (Gemini Neon G6 PASS) with P2 `"paused"` boolean fix applied.

## Gates

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS Windows | `ok: check`, exit 0 |
| G1 `blood test --all-errors` | PASS Windows | `picked=46`, `passed=46`, `failed=0`, `refused=0` |
| G2 `blood lint --json` | PASS Windows | exit 0, `warnings=0`, `advice=91` |
| G3 Windows build + smoke | PASS | `bloodpaper 0.1.2`; PNG `8.48s`; MP4 `8.56s`; CPU PNG `67528B`; GUI PNG `1770489B` |
| G4 Windows x64 IR | PASS | `emit-ir: 132 shards` |
| G4 Windows native runtime | PARTIAL | Native EXE runs on Windows 11 26H2 `26300.10253`; daemon/IPC and live shaders remain `v0.1.3` |
| G5 macOS memory | PASS | scale `0.75`: `98.31 MiB` peak, GPU `2753 us` |
| G7 visual PNG QA | PASS Windows | CPU and GUI PNG inspected; no clipping or black frame |

## Windows Native Facts

- Host: Predator, Windows 11 `26H2`, build `26300.10253`; Intel Core Ultra 9 288V, AVX2 yes.
- GPU: Intel Arc 140V `32.0.101.8826`; NVIDIA RTX 5070 Laptop `32.0.16.2140`.
- Toolchain: VS Build Tools 2022 `17.14.46`, MSVC `14.44.35207`, Windows SDK `10.0.26100.0`, Clang/LLD `21.1.8`, PowerShell `7.7.1`.
- Blood source commit: `2d107f137191b2c89b36998034017627a48fbf34`; seed IR `279` shards, archive SHA256 `56afc1a9...c7d9`.
- `dist\bloodpaper.exe`: `3715072` bytes, SHA256 `86d5506c...4c59`, version `bloodpaper 0.1.2 (Blood v0.0.19)`.
- `play aurora --duration 8`: exit 0, `206.82s`; static `1280x720` CPU fallback dominates startup.
- GUI headless `--frames 15`: exit 0 in `0.36s`; PNG `1770489` bytes; D3D12 submit p50 `63 us`, p99 `416 us`.
- `daemon --duration 1`: expected `BP_ERR_UNSUPPORTED`; `status`: expected `BP_ERR_IPC_DISCONNECT`.
- Final `Get-Process bloodpaper,blood`: none.

## GUI Redesign (`v0.1.2`)

- New `1280x760` control center: sidebar library, large selected preview, local path panel, searchable gallery, playback inspector, status bar.
- Filters: All, Images, Videos, Shaders, Local. Search matches title, id, and description.
- Windows direct mode now applies image/video by spawning `bloodpaper play` with explicit args; GUI tracks the PID and Stop terminates only that process.
- `Open a local image or video` accepts a pasted path, adds it to the catalog, saves its parent in `custom_dirs`, and applies it.
- Capability states are explicit: unsupported shaders show `Unavailable on this host`, not a misleading active Apply button.
- Headless QA captured shader and image selected states at `1280x760@2x`; no clipping or overlap found.

## Windows Fixes

1. `host/package.blood`: added `dxguid`, `mfuuid`, `uuid`; fixes undefined `IID_IMFPMediaPlayerCallback` / `IID_ID3D11Texture2D`.
2. `scripts/build-windows.ps1`: propagates `blood build` failure through `$LASTEXITCODE`.
3. `package.lock`: Windows-only `pkg/ui` hash changed from `84fe0229...` to `998f1368...` because NTFS lacks POSIX executable bits. Do not copy this hash to macOS.

## Open Findings for v0.1.3

- P1: `app/main.blood:958-980` CPU fallback renders `1280x720` before the duration timer; measured `206.82s` for an 8s run.
- P1: Windows daemon/IPC stubs return `BP_ERR_UNSUPPORTED` (`host/native/windows/bp_win11.c:293-309`).
- P1: `package.lock` hash is platform-mode dependent; normalize package hashing or split lock policy.
- P2: `host/native/windows/bp_win11.c` remains `843` LOC, above the `350` LOC native-file limit.
- P2: cold GUI thumbnail pass exceeded a 20s bound; warm cache completed in `0.36s`.
- P2: Windows direct mode supports image/video apply and stop, but pause/live params wait for daemon IPC in `v0.1.3`.
- P2: automated PowerShell profile references missing `~\.dsh\dsh-profiles.ps1`; use `-NoProfile` or guard the dot-source.

## Hygiene / Next Assignee

`git diff --check` clean. macOS native maximum `335 <= 350` LOC. No orphan test workers or live `bloodpaper`. Active worktrees: none.
Step 5 last checked `2026-12-24 03:03 CST` = off-peak. Next: architecture chat review, then `v0.1.3` Windows IPC/DirectComposition/HLSL work.
