# HANDOFF - 2026-12-25 - v0.2.0 Windows 11 Predator Verification

Target: `v0.2.0` Phase 4 WebView2 / 2D scene / catalog parity | Base: `a46ef6d` | Branch: `feat/v0.2.0-win11-verify` | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: Requested Predator verification complete. WebView2 live E2E, scene GPU/CPU parity, FX, CLI, GUI selection, and process hygiene pass. Fixes are uncommitted at handoff write time.

## Verified Gates

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` |
| G1 `blood test --all-errors` | PASS | `listed=0 picked=98 executed=34 passed=98 failed=0 skipped=0 refused=0 cached=64` |
| G2 `blood lint --json` | PASS | exit 0, `warnings=0`, `advice=125` |
| G4 `scripts/build-windows.ps1` | PASS | `dist\bloodpaper.exe`, `4,206,592` bytes |
| WebView2 runtime export | PASS | Runtime `159.0.4402.78`; ordinal 7 `CreateWebViewEnvironmentWithOptionsInternal` |
| `bloodpaper doctor` | PASS | `caps=111`, `BP_CAP_WEBVIEW=1`, `BP_CAP_IPC_NATIVE=1`, `BP_CAP_OFFSCREEN_GPU=1` |
| WebView2 live E2E | PASS | apply/set_params/update_params/pause true/false all `ok=true`; bad path `BP_ERR_NOT_FOUND`; rollback keeps `renderer=web`; daemon exit 0 |
| Web navigation sandbox | PASS | outside navigation attempted; no outside page event; `still-root` received |
| Scene smoke renders | PASS | GPU + CPU `320x180`, ASCII FX `640x360`, all exit 0 |
| Scene GPU/CPU parity | PASS | mean RGB abs diff `0.01273`; max channel diff `1`; `0` pixels over 1 LSB |
| Scene daemon plain | PASS | `frames=35`, `render_us=76`, `rss_bytes=61,317,120`, `last_switch_ms=98` |
| Scene daemon ASCII FX | PASS | `frames=70`, `render_us=120`, `rss_bytes=78,831,616`, `last_switch_ms=5` |
| Catalog / import | PASS | 12 entries; `catalog --json` 12; import found 7 wallpapers |
| GUI headless | PASS | Studio `01 AURORA` selected; Library `OPEN 4K / WORKSHOP / LOCAL`; sharp 0px corners |
| Process hygiene | PASS | `Get-Process bloodpaper,blood` count 0 |
| Source limits | PASS | all Windows `.c`/`.h` <= 350 LOC; `bp_win_web_com.h` 124 LOC; `package.lock` unchanged |

## Fixes Landed In Working Tree

- Fixed `bp_win_scene.c` local-variable shadowing that blocked 19 tests.
- Fixed `bp_win_web.c` parent HWND access and added missing local-file validation for rollback.
- Added exact WebView2 handler IIDs and per-handler `QueryInterface` support; environment creation now succeeds.
- Percent-encoded local `file://` URIs and decoded them in the navigation sandbox, including Cyrillic paths.
- Passed web props from IPC `params` objects through `set_params` / `update_params`.
- Fixed Windows scene parent-path resolution in `core/scene.blood`.
- Switched D3D11 scene sampling to point filtering to match the deterministic CPU reference within 1 LSB.
- Added `bloodpaper doctor`; improved scene load errors; recorded runtime/export facts in ADR-0007.

## Artifacts

- Root: `C:\Users\Азим\AppData\Local\Temp\bp_v020_win_e2e`
- Web events: `web_events_unicode2.log`
- Scene: `scene_gpu.png`, `scene_cpu.png`, `scene_fx_ascii.png`
- GUI: `gui_studio_win.png`, `gui_library_win.png`
- Comparison: `compare_scene.py`

## Residual Risks / Next Steps

- G6 independent review was not run in this verifier pass; route final diff to Gemini Neon for native/security sign-off.
- WebView2 internal export and handler IIDs are runtime-version sensitive; re-run export inspection after major Edge WebView2 updates.
- Point sampling guarantees CPU parity but may alias when large scene layers are scaled down; revisit only with a matching bilinear CPU reference.
- Active worktree: `C:\Users\Азим\.t3\worktrees\bloodpaper\feat-v0.2.0-win11-verif-c9a82ca85a3f619d`.
- StepFun peak status: Fri `07:33 CST` OFF-PEAK until `09:00 CST`. Peak windows remain Mon-Fri `09:00-12:00` and `14:00-18:00` CST.
