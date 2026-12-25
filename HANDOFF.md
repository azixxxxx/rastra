# Bloodpaper Handoff (`v0.2.0` — Phase 4 Complete)

- **Branch / PR**: `feat/v0.2.0-scenes-web-open-catalog` -> PR #5 (`main` base `63ec1f8`)
- **Toolchain**: Blood `v0.0.19`, `MITNC-1.0` (`LICENSE`), `BP_HOST_ABI_VERSION == 2u` (`#define BP_MODE_SCENE 5` only)
- **StepFun Peak Guard (at handoff)**: Friday `08:05 CST` (OFF-PEAK until `09:00 CST`; switch off `stepfun-plan/*` at `>= 08:45 CST` Mon-Fri `09:00-12:00` & `14:00-18:00` CST)

## Verified Gates (G0-G7)

| Gate | macOS 15+ (`arm64`) | Windows 11 `26H2` (`x86_64`, Predator) |
|---|---|---|
| **G0** `blood check --all-errors` | `ok: check` | `ok: check` |
| **G1** `blood test --all-errors` | `98/98 passed, 0 failed, 0 refused` | `98/98 passed, 0 failed, 0 refused` |
| **G2** `blood lint --json` | `warnings=0` (`advice=125`, `0` empty catch) | `warnings=0` (`advice=125`, `0` empty catch) |
| **G3 / G4** Native Build | `dist/bloodpaper` built (`scripts/build-macos.sh`) | `dist\bloodpaper.exe` `4.00 MiB` (`4,199,424` B) |
| **CI** GitHub Actions (4 jobs) | `macos-arm64`, `windows-cross-ir`, `windows-seed-ir`, `windows-2025` | 4/4 green on PR #5 |
| **G5** Perf / Footprint | Live daemon Web/Scene RSS `67.7 MiB`, scene+FX switch `5 ms`, GUI Metal submit p50 `56 us` | Scene plain `render_us=76` (`58.5 MiB` RSS); Scene+ASCII FX `frames=49->73`, `render_us=27481->32155` (~`440 us`/frame, `73.6 MiB` RSS) |
| **G6** Independent Reviews | DeepSeek V4.1 Flash (`APPROVE`) + Gemini Neon `xhigh` (all R1/R2 P0/P1 closed) | Same dual-reviewer coverage on `bp_win_scene.c`, `bp_win_web.c`, `bp_win_web_com.h` |
| **G7** Visual & Parity QA | Metal vs CPU `320x180`: `mean_abs_diff=0.244`, `p95=1`; `BP_GUI_ITEM=0` -> `01 AURORA`; `LIBRARY` `0px` Bauhaus (`OPEN 4K / WORKSHOP / LOCAL`) | D3D11 vs CPU `320x180`: `mean_abs_diff=0.01273`, `max=1`, `0` px > 1 LSB; 0-layer clear RGB `(25,51,76)`; `BP_GUI_ITEM=0` -> `01 AURORA` |

## Key Deliverables Landed in `v0.2.0`

1. **WE 2D Parallax Scenes (`core/scene.blood`, `bp_mac_scene.m`, `bp_win_scene.c`)**:
   - Zero-copy `.pkg` (`parse_pkg_index` + `pkg_index_read`) and loose `scene.json` / `.bp-scene.json` v1 bundle parser in `core/`.
   - Pre-decode caps `SCENE_MAX_LAYERS = 64` and `SCENE_MAX_TEX_BYTES = 256 MiB` cumulative enforced in `core/` and natively on both OSes (`CGImageSourceCopyPropertiesAtIndex` / WIC `GetSize` before decode).
   - Shared parallax + normal/additive blend math across CPU, Metal, and D3D11; live FX chaining (`bp_mac_fx` cached `baseTexture`, `bp_win_fx_ensure_rt`).
2. **Hardened WebView Sandbox (`core/web.blood`, `bp_mac_web.m`, `bp_win_web.c`, `bp_win_web_com.h`, `bp_win_web_util.h`)**:
   - `sanitize_web_props_json` (64 KiB JSON object), `escape_json_for_js_string`, strict `validate_web_target` (blocks `javascript:`, `data:`, `file://`, `localhost:80@evil.com`, UNC `\\`, rooted `\`).
   - macOS `WKWebView`: non-persistent store, strong `webDelegate` on `BpMediaTarget`, exact `(scheme, host, port)` + `realpath` root sandbox, separated `applyUserProperties`/`setPaused` with ADR-0007 globals.
   - Windows 11 WebView2: zero-external-DLL pure-C COM loader via `LoadLibraryExW` + inbox `EmbeddedBrowserWebView.dll` (`159.0.4402.78`, `llvm-objdump -p` verified export `CreateWebViewEnvironmentWithOptionsInternal` ordinal `7`), `BP_CAP_WEBVIEW=1` (`caps=111`), dedicated STA thread, heap-refcounted `SRWLOCK` handlers, `add_FrameNavigationStarting`, `GetFinalPathNameByHandleW` drive-letter root containment, lossless UTF-8 Cyrillic props (`AddScriptToExecuteOnDocumentCreated` + live IPC).
3. **Curated Open 4K/8K Catalog & CLI/GUI (`core/catalog.blood`, `app/*`)**:
   - 12 offline curated entries (NASA JWST/Hubble/SVS, Wikimedia Commons Featured Pictures, MIT shaders); zero `CC BY-NC-SA` / `NC` / `ND`.
   - `bloodpaper catalog [--json]`, `bloodpaper import <dir>`, `bloodpaper scan` reading `custom_dirs`, GUI `OPEN 4K / WORKSHOP / LOCAL` filters, `BP_GUI_ITEM=0` lock fix.
4. **Windows `v0.1.5` Carry-Overs Closed**: bare `--socket` pipe normalization (`bp_win_ipc_client.c`), video resize reset + `OnVideoStreamTick` FX-off continuity (`bp_win_media.c`), WIC pixel format check (`bp_win_fx.c`).
5. **ADR**: `docs/adr/0007-we-2d-scenes-webview-sandbox-and-open-catalog.md`.

## Native LOC & Process Hygiene

- All native `.m`/`.c` files strictly `<= 350` LOC (max: `bp_mac_daemon_cmd.m` 350, `bp_win_daemon.c` 350; `bp_mac_scene.m` 321, `bp_mac_web.m` 171, `bp_win_scene.c` 293, `bp_win_web.c` 335, `bp_win_web_com.h` 157, `bp_win_web_util.h` 89).
- Stray processes: `0` on macOS (`pgrep -fl bloodpaper`) and `0` on Predator (`Get-Process bloodpaper,blood`).

## Residual Risks / Next Phase (`v0.3.0`)

- `gui_build_set_params_request` currently re-packs shader uniforms only for `shader:*` IDs (not `open:shader-*-builtin` aliases); low-priority UI follow-up.
- Multi-monitor hot-plug soak, Explorer restart soak, and optional on-demand asset downloader (with pinned SHA-256 verification for catalog entries) deferred to `v0.3.0`.
- Next assignee: **Gemini Neon** (Phase 5 / `v0.3.0` planning & Windows CI WARP / soak / packaging).
