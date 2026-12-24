# HANDOFF - 2026-12-24 - v0.1.2 Merged & Design System Locked

Target: `v0.1.3 -> v1.0.0` (`/goal` autonomous Mac + Predator Windows 11 run) | Base: `main` (`v0.1.2` PR #1 merged at `259f526`) | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: `v0.1.2` is merged on `origin/main` with P2 `"paused"` JSON boolean fix verified live. Unified `0px`-sharp Bauhaus + Morning-Dew Liquid Glass design system (`docs/DESIGN.md` + 4 approved reference screens in `docs/design/*.jpg`) is locked. Ready to launch the multi-tier `/goal` run in a fresh clean thread.

## Verified Baseline on `main` (`v0.1.2`)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` (macOS & Windows 11 Predator) |
| G1 `blood test --all-errors` | PASS | `46/46` passed, `0` failed, `0` refused |
| G2 `blood lint --json` | PASS | exit 0, `warnings=0`, `advice=91` |
| G3 macOS build + live IPC | PASS | `dist/bloodpaper` built; `"paused":false` -> `"paused":true` verified in `status` & `metrics`; `0` stray processes |
| G3/G4 Windows 11 Predator | PASS (v0.1.2) | Native `dist\bloodpaper.exe` (`3.71 MB`), PNG `8.48s`, MP4 `8.56s`, D3D12 GUI `0.36s` (`63 us` p50, `1.77 MB` PNG) |
| G5 macOS memory | PASS | default `render_scale=0.75`: `98.31 MiB` peak (`< 100 MiB`), GPU `2.75 ms` |
| G6 Review | PASS | Gemini Neon reviewed PR #1 (`#1` merged `259f526`) |
| G7 Design Lock | APPROVED | `docs/DESIGN.md` + `docs/design/01-studio-twilight.jpg`..`04-displays-blueprint.jpg` |

## Linked Environments (T3 Code)

- **Mac (`arm64`, macOS 15+)**: local host `873a16f3-9a1f-41f5-a81b-83ffc6061aba`.
- **Windows 11 (`x86_64`, Predator, Win11 `26H2` `26300.10253`, Arc 140V + RTX 5070 Laptop)**: linked `environmentId: 80dc4d8e-de31-4bdc-ac09-24f0dd3bf0d7` (`reachable`, `full-access`).

## Roadmap Queue for `/goal`

1. **`v0.1.3` — Windows 11 Real Engine + HLSL Emitter (Parity Catch-Up)**:
   - Split `host/native/windows/bp_win11.c` (`843` LOC) into modular files `<= 350` LOC each (`bp_win_daemon.c`, `bp_win_ipc.c`, `bp_win_dcomp.c`, `bp_win_media.c`, `bp_win_d3d11.c`, `bp_win_query.c`).
   - DirectComposition + `IMFMediaEngineEx` looping video + Named Pipe IPC (`PIPE_REJECT_REMOTE_CLIENTS` + current-user SID DACL) + `TaskbarCreated` Explorer recovery + proper Fill/Fit/Stretch + multi-monitor (`D1/D2/All`) per `ADR-0002` & `ADR-0005`.
   - Blood -> HLSL SM 5.0 emitter (`core/shader_hlsl.blood`) + `d3dcompiler_47.dll` DXBC cache + golden parity tests per `ADR-0003` (eliminates `206.82s` CPU `aurora` fallback).
   - Resolve `package.lock` NTFS/POSIX mode hash divergence on `pkg/ui` cleanly (keep CI & both OSes reproducible).
2. **`v0.1.4` — Floating `0px` Bauhaus + Morning-Dew Liquid Glass Studio UI (`docs/DESIGN.md`)**:
   - Rebuild `app/gui_theme.blood`, `app/gui_views.blood`, `app/gui.blood` to match `docs/design/01..04.jpg`: persistent top Command Blade + 5 switchable architectural themes + Auto-Adapt luminance + `STUDIO` (unboxed Swiss index + floating `0px` FX slab + live GPU preview), `LIBRARY` (full-bleed 4-col `0px` masonry wall + floating Filter Blade), `DISPLAYS` (dual-monitor wireframe + 5-theme selector).
   - Live Metal / D3D12 GPU shader preview inside the GUI canvas (replacing static CPU thumbnail fallback).
3. **`v0.1.5` — Real-Time ASCII Magic GPU Effects Studio (`ADR-0004`)**:
   - Stackable WGSL -> MSL / HLSL SM 5.0 effects pipeline over any image, video, or shader: `ASCII Matrix` (glyph atlas), `Halftone`, `Ordered Bayer Dither` (`2x2/4x4/8x8`), `Retro Quantize`, `CRT/Scanlines`, `Chromatic Lens`, `Animated Grain`, live `A/B Split Wipe` hairline.
4. **`v0.2.0` — Wallpaper Engine 2D Scenes, Web & Open 4K Sources**:
   - Full `scene.pkg` -> `scene.json` -> `.tex` 2D parallax layer renderer (within `256 MiB` total `.tex` cap), hardened `WKWebView` / WebView2 web wallpapers, open curated 4K feed & Workshop scanner polish.
5. **`v1.0.0-rc1` — Hardening, Packaging & Release Sign-Off**:
   - G0-G7 green on BOTH macOS and Predator Windows 11, perf budgets (`G5`) verified, Homebrew Cask / WinGet / Scoop manifests, release scripts (`DMG`/`.zip`/`SHA256SUMS.txt`), clean `README.md` + wiki sync.

## Active Model Stack & Peak-Hour Status

- **Allowed**: `gemini-4-neon`, `gemini-helium`, `stepfun-plan/step-5`, `stepfun-plan/deepseek-v4.1-flash` (plus `openkodo/deepseek-v4.1-flash-1214` when quota resets).
- **Banned**: Anthropic/Claude (`MITNC-1.0`), Codex/Astra (no tokens).
- **StepFun Peak Check**: Always run `TZ=Asia/Shanghai date "+%u %H:%M"` before invoking `stepfun-plan/*`. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK).
