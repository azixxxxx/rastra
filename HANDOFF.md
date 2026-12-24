# HANDOFF - 2026-12-24 - v0.1.5 Real-Time ASCII Magic GPU Effects Studio Complete

Target: `v0.1.6 -> v1.0.0` (Phase 4: Wallpaper Engine `.pkg`/`.tex`/2D-layer parity & Web/Scene polish) | Base: `main` (PR #4 `v0.1.5` verified & merging) | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: `v0.1.5` delivers the cross-platform Real-Time ASCII Magic GPU Effects Studio (Metal MSL 3.x + D3D11 HLSL SM 5.0) over shaders, images, and videos, additive ABI v2 helper `bp_host_render_image_fx_png` (`ADR-0006`), `bp-ipc v1` `update_params` + FX fields, and full Studio GUI/CLI wiring. All 26 native `.c`/`.m` files stay `<= 348` LOC.

## Verified Baseline (`v0.1.5`)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` (Mac, Predator, CI `macos-arm64` & `windows-2025`) |
| G1 `blood test --all-errors` | PASS | `80/80` passed, `0` failed, `0` refused (Mac, Predator, CI) |
| G2 `blood lint --json` | PASS | exit 0, `warnings=0`, `advice=94` (Mac & Predator) |
| G3 macOS build + live IPC | PASS | `dist/bloodpaper` (`3.76 MiB`); GPU+CPU `smoke-render aurora` + all 6 FX modes + PNG input PASS; Metal `xcrun` 0 warnings; live daemon `--duration 5` (`apply` `switch_ms=16-36`, `update-params` `packed_bytes=64`, missing PNG `BP_ERR_IO`, `gpu_frame_us=2967`, `RSS=43.0 MiB`); `0` stray processes |
| G4 Windows 11 CI & Predator | PASS | Predator clean HEAD `143bf56`: `dist\bloodpaper.exe` (`3.88 MiB`), `80/80` tests, `warnings=0`, 0 HLSL warnings, hardware + `BP_FX_FORCE_WARP=1` PASS, Named Pipe IPC (`apply`/`update-params`/plain PNG/missing PNG `BP_ERR_IO`/`metrics`/`stop`, `DAEMON_EXIT=0`, `0` stray processes), clean `package.lock`; CI 4/4 green |
| G5 Performance & Footprint | PASS* | Mac GUI headless `1280x760@2x`: Metal `p50=42 us` (`178` strokes, `33` quads); Mac daemon `RSS=43.0 MiB`, `gpu_frame_us=2967`. Predator daemon `RSS=84.3 MiB` (`88,395,776 B`), `render_us=10491`, `last_switch_ms=0` |
| G6 Independent Review | PASS | Final signoff on `143bf56`: DeepSeek V4.1 Flash (`0 P0, 0 P1, APPROVE`) + Gemini Neon xhigh (`0 P0, 0 P1, APPROVE`); 26/26 native files `<= 348` LOC, `0` empty catches |
| G7 Visual QA & Parity | PASS* | Mac Metal vs Predator D3D11 verified across `ASCII`, `Halftone`, `Bayer Dither` (exact 4 GameBoy colors), `Retro Quantize` (exact 7 PICO-8 colors), `CRT`, exact `1px` `A/B Split Wipe` (`x=480: 540/540`, `x=479/481: 0/540`), and headless GUI `STUDIO` (`twilight_slate` + active ASCII split). Mac PNGs: `/tmp/bp_v015_mac_{fx_ascii,fx_halftone,fx_dither,fx_quantize,fx_crt,fx_split,gui_studio_fx}.png`; Predator PNGs: `C:\Temp\bp_v015_win_*.png` |

## Key Changes Landed in `v0.1.5`

- **Core FX & IPC (`core/effects.blood`, `core/effects_tests.blood`, `core/ipc.blood`, `core/core.blood`)**: locked 64-byte `FxParams` (`c0..c3`) + 32-byte `Frame` golden layout; unified MSL 3.x / HLSL SM 5.0 shader emitter (procedural 5x7 ASCII atlas, rotated Halftone, Ordered Bayer `2x2/4x4/8x8`, Retro Quantize 5 palettes, CRT/Scanlines, Chromatic Lens, Animated Grain, exact 1px `A/B Split Wipe`); backward-compatible `bp-ipc v1` `update_params` + `fx_msl`/`fx_hlsl`/`packed_fx`/`fx` JSON; `core.version() == "0.1.5"`.
- **Additive ABI v2 (`docs/adr/0006-gpu-effects-post-pass-and-additive-fx-helper.md`, `host/native/bp_host.h`, `host/host.blood`)**: kept `BP_HOST_ABI_VERSION == 2u` and all existing signatures untouched; added single `[GUI-SAFE]` helper `bp_host_render_image_fx_png` (`NativeBp` + `WallpaperHost.Live`/`Mock`).
- **Native GPU FX Engines (`host/native/macos/bp_mac_fx.m`, `bp_mac_media_fx.m`, `host/native/windows/bp_win_fx.c`, `bp_win_d3d11.c`, `bp_win_media.c`, `bp_win_json*.c`)**: cached Metal PSOs & D3D11 HLSL SM 5.0 shaders (+ WARP fallback), shader/image/video (`AVPlayerItemVideoOutput`+`CVMetalTextureCache` / `IMFMediaEngineEx::TransferVideoFrame` with `MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT` + conditional `Present`), aspect-preserving `scale_mode`, partial FX JSON merge, atomic secure PNG export (`mkstemp` / WIC `CreateStreamOnHGlobal` + `CREATE_NEW`).
- **GUI Studio & CLI (`app/gui*.blood`, `app/main.blood`, `app/app_tests.blood`)**: wired all Studio FX controls + `A/B Split Wipe` to live GPU preview & IPC `update_params`, added CLI `--fx*` flags & PNG input + `BP_GUI_FX`/`BP_GUI_SPLIT`/`BP_GUI_ITEM`, closed all `v0.1.4` P2 polish items.

## Residual Risks & Follow-Ups

- **Predator Headless GUI Selection**: On Predator Windows 11 `--headless-render`, Studio still highlights `02 CHROMATIC GLASS` even when `BP_GUI_ITEM=0` is set (macOS highlights `01 AURORA` correctly). Track `pkg/ui` Windows headless init/input dispatch in `v0.1.6`.
- **Windows Short Pipe Name Normalization**: Passing a bare name like `--socket bloodpaper-foo` on Windows requires full `\\.\pipe\...` prefix (`bp_win_ipc.c:211`); normalize bare names automatically in `v0.1.6`.
- **Non-blocking G6 P2s**: reset `video_w`/`video_h`/`last_draw_us` on Windows video resize (`bp_win_media.c:197`); reject unexpected WIC pixel format in `bp_win_write_png_atomic`; keep `OnVideoStreamTick` active if FX is turned off mid-frame-server session; optimize Mac GUI peak footprint (`< 100 MiB`) in Phase 5 (`v1.0.0-rc1`).

## Next Milestone: `v0.1.6` — Phase 4 Open Content & Compatibility Polish

- Assignee: Milestone Lead (`gemini-4-neon`) + `core/` workers (`deepseek-v4.1-flash` off-peak / `gemini-helium`).
- Scope: `.pkg`/`.tex`/2D-layer Wallpaper Engine compatibility polish, Windows bare-pipe normalization + headless selection fix, and G5 perf/soak pass toward `v1.0.0-rc1`.
- StepFun Peak Status (checked `TZ=Asia/Shanghai date "+%u %H:%M"`): **Fri `06:16 CST` (OFF-PEAK until `09:00 CST`)**. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK).
