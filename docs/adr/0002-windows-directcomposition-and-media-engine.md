# ADR-0002: Unified DirectComposition, Supervisor HWND, and `IMFMediaEngineEx` on Windows 11

- **Status**: Accepted (Council Consensus, 2026-12-23)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Team

## Context

In `v0.1.0` (`host/native/windows/bp_win11.c`, not yet tested on real Windows 11 hardware):
1. `TaskbarCreated` is broadcast only to top-level windows, never to a `WS_CHILD` window under `Progman`. Explorer restarts destroy `Progman`, fire `WM_DESTROY` -> `PostQuitMessage`, and terminate the daemon (`W1`, P0).
2. `MFPlay` is deprecated and draws via EVR blt, risking a black frame on `WS_EX_NOREDIRECTIONBITMAP` (`W2`, P0).
3. Classic `D3D11CreateDeviceAndSwapChain` (`OutputWindow = hwnd`) also breaks on `WS_EX_NOREDIRECTIONBITMAP` windows on Windows 11 24H2+ (`W2b`, P0).
4. `WebView2LoaderStatic.lib` requires a NuGet binary outside the inbox Windows SDK and spawns ~300+ MiB of Edge processes.

## Decision

1. **Unified DirectComposition path**: use `IDCompositionDevice::CreateTargetForHwnd` + DXGI `CreateSwapChainForComposition` (inbox `dcomp.lib`, zero external DLLs) as the **single** rendering path across Windows 11 `22H2`, `23H2`, and `24H2+` (no separate HWND-swapchain fallback).
2. **Hidden top-level supervisor HWND**: owns message dispatch, `TaskbarCreated`, and IPC wake handles; recreates child render HWNDs behind `SHELLDLL_DefView` (24H2+ `Progman`) or sibling `WorkerW` (pre-24H2) without exiting the daemon.
3. **Replace `MFPlay` with `IMFMediaEngineEx`**: native `SetLoop(TRUE)` + `TransferVideoFrame` into a D3D11 texture presented via the shared DirectComposition swapchain.
4. **Defer Windows WebView2 to `v0.5`** so `v0.3` stays zero-external-DLL and ships verified video + shader + image parity first.

## Consequences

- Eliminates the black-screen risk under `WS_EX_NOREDIRECTIONBITMAP` and survives Explorer restarts cleanly.
- Keeps the inbox-SDK-only link surface through `v0.3`/`v0.4`.
- Still requires manual testing on a physical Windows 11 24H2+ `x64` GPU machine (GitHub runners cannot verify desktop embedding).
