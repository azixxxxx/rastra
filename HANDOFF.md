# HANDOFF - 2026-12-24 - Windows 11 Native Engine L2-1B

Target: `v0.1.3` Windows 11 x86_64 native engine | Branch: `feat/v0.1.3-win11-native-engine` | License: `MITNC-1.0`.
Status: native host split and integrated. Blood gates and native build pass on Blood `0.0.21` in an ASCII temp checkout. Exact Blood `0.0.19` Windows binary is not published upstream, so the pinned-toolchain gate remains unverified.

## Implemented

- Removed `bp_win11.c`; added modular C files for query, process, image, DComp, D3D11, IPC, JSON, daemon, legacy runners, and media.
- Every `host/native/windows/*.c` and `*.h` is <= 350 LOC by `Get-Content | Measure-Object -Line`.
- ABI v2 unchanged. `BpShaderFrame` remains 32 bytes; HLSL entry points are `shader_vs/vs_5_0` and `shader_fs/ps_5_0`.
- DirectComposition target + composition swapchain, hidden supervisor HWND, `TaskbarCreated` recovery, `WM_DISPLAYCHANGE`, `WM_DPICHANGED`.
- D3D11 hardware with WARP fallback, HLSL runtime compile, SHA-256 DXBC cache, GPU offscreen PNG, image Fill/Fit/Stretch, device-lost recovery.
- Named Mutex `Local\BloodpaperDaemon`, current-user SID DACL, `PIPE_REJECT_REMOTE_CLIENTS`, overlapped NDJSON IPC, 2s client/spawn timeout, real JSON booleans.
- Persistent daemon with stable display IDs, in-place apply, rollback on failed apply, hybrid pause, status/metrics/stop.
- `IMFMediaEngineEx` rendering mode with `SetLoop(TRUE)`, `IMFDXGIDeviceManager`, DComp playback visual, volume/mute/pause.

## Verified Gates

- `blood check --all-errors`: `ok: check` on Blood `0.0.21` temp checkout.
- `blood test --all-errors`: `listed=0 picked=46 executed=46 passed=46 failed=0 skipped=0 refused=0`.
- `blood lint --json`: `warnings=0`, `advice=92`.
- `.\scripts\build-windows.ps1`: `ok: built bloodpaper.app.main -> dist\bloodpaper.exe`.
- Clang C23 syntax check for all Windows C files: pass, zero warnings after final fixes.

## Live Predator Results

- Caps: `107` = live shaders + video loop + GPU compositor + native IPC + offscreen GPU.
- Monitor ID: `\\?\DISPLAY#SDC418C#4&108a377a&0&UID8388688#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}`.
- PNG writer: exit 0; RGBA channel order verified.
- GPU HLSL SM 5.0 offscreen: exit 0, `294595 us` cold; non-black PNG inspected visually.
- PNG `play --duration 2`: exit 0, `2273 ms`.
- MP4 `play --duration 2`: 1/3 pass (`2384 ms`); 2/3 crash with `0xc0000005` in `igd10umt64xe.dll` / `igd11dxva64.dll` inside Intel DXVA.
- Built CLI IPC: `status`, `pause on`, `pause off`, `metrics`, `stop` all exit 0; daemon exit 0.
- Raw IPC HLSL apply: `renderer=shader`, `monitor_count=1`, 31-33 frames in ~1s.
- Invalid HLSL apply: `BP_ERR_COMPILE_FAILED`; previous shader remained active; daemon continued and stopped with exit 0.
- `Get-Process bloodpaper,blood`: zero processes after tests.

## Residual Risks / Integration

- Media crash is in the Intel graphics driver stack, not Bloodpaper frames. Requires driver-level investigation or a WARP/media fallback policy before G4 sign-off.
- Media rendering mode currently stretches to the DComp visual; Fill/Fit geometry was not retained because transforms on the engine-owned visual were unstable on this preview build.
- Exact Blood `0.0.19` check/test/build must be rerun on a machine that has the pinned Windows toolchain.
- L2-1A must send `hlsl` in IPC `apply`. The native side accepts `msl` as fallback only if it is valid HLSL; current MSL payloads return `BP_ERR_COMPILE_FAILED` until the emitter lands.
- Explorer restart soak, multi-monitor D1/D2 switching, and 72-hour stability remain unverified.

## L3 Threads

- [L3 Windows D3D11 and media renderers](t3-thread://v2/80dc4d8e-de31-4bdc-ac09-24f0dd3bf0d7/thread:delegated-task:command%3Amcp%3Aa45df0f8-70c9-4578-9479-d7cbda856c0a%3Adelegate-task%3Ae478360f-6bb9-4858-a617-0d2e7db90fee)
- [L3 secure Windows Named Pipe IPC](t3-thread://v2/80dc4d8e-de31-4bdc-ac09-24f0dd3bf0d7/thread:delegated-task:command%3Amcp%3Aa45df0f8-70c9-4578-9479-d7cbda856c0a%3Adelegate-task%3Abaf3b3f9-e15b-4b4c-a41b-024dd8188a9c)

## Model / Worktree State

- StepFun peak check before L3 launch: Beijing Thu 00:13, off-peak.
- L3 worktrees completed: `t3-f8cdd1e7-e53c59d74b1f86a7`, `t3-225c7989-2ff5c7bb63d3269d`.
- Next assignee: L2-1A for HLSL emitter, then L2-1B for Intel DXVA crash isolation and exact `0.0.19` gate rerun.
