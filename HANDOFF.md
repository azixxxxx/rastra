# HANDOFF - 2026-12-24 - v0.1.4 Floating 0px Bauhaus + Morning-Dew Liquid Glass Studio UI Complete

Target: `v0.1.5 -> v1.0.0` (Phase 3: Real-Time GPU Effects Studio WGSL Pipeline) | Base: `main` (PR #3 `v0.1.4` verified & merging) | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.
Status: `v0.1.4` delivers the `0px` Bauhaus + Morning-Dew Liquid Glass Control Center (`STUDIO`/`LIBRARY`/`DISPLAYS`), 5 themes + `AUTO ADAPT`, live non-blocking GPU Studio preview over existing ABI v2, and Windows config/path fixes. `host/native/bp_host.h` and `host/host.blood` are untouched.

## Verified Baseline (`v0.1.4`)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` (Mac, Predator, CI `macos-arm64` & `windows-2025`) |
| G1 `blood test --all-errors` | PASS | `67/67` passed, `0` failed, `0` refused (Mac, Predator, CI `windows-2025`) |
| G2 `blood lint --json` | PASS | exit 0, `warnings=0`, `advice=93` (Mac) / `0` warnings (Predator) |
| G3 macOS build + live IPC | PASS | `dist/bloodpaper` (`3.69 MiB`); GPU+CPU `smoke-render aurora` PASS; live daemon IPC `--duration 4` (`last_switch_ms=44`, `gpu_frame_us=3925`, `RSS=42.6 MiB`); `0` stray processes |
| G4 Windows 11 CI & Predator | PASS | CI 4/4 green (`macos-arm64`, `windows-cross-ir`, `windows-seed-ir`, `windows-2025`); Predator `dist\bloodpaper.exe` (`3.80 MiB`), `smoke-render aurora` GPU (`291,856 B`), Named Pipe IPC (`aurora`/`status`/`metrics`/`pause`/`PNG`/missing-PNG `BP_ERR_IO`/`stop`), clean `package.lock`, `0` stray processes |
| G5 Performance & Footprint | PASS* | Mac GUI: `RSS=73.25 MiB`, **`peak footprint=161.0 MiB`** (target `< 100 MiB` in Phase 5 `v1.0.0-rc1`), Metal `p50=38-57 us`. Predator: D3D12 GUI `p50=48-91 us`; daemon `RSS=55.47 MiB`, `render_us=8440` (`8.44 ms`), `last_switch_ms=83` |
| G6 Independent Review | PASS | Round 2 on `5f88e62`: DeepSeek V4.1 Flash (`0 P0, 0 P1, APPROVE`) + Gemini Neon xhigh (`0 P0, 0 P1, APPROVE`) |
| G7 Visual QA & Parity | PASS* | Mac 5/5 PNGs verified (`studio_twilight`, `studio_limestone` w/ 4-ring cubic scrim, `library_celadon`, `displays_blueprint`, `studio_1120x680`). Predator 5/5 D3D12 PNGs pixel-aligned Bauhaus `0px` (`C:\Temp\bp_v014_win_*.png`), with known headless selection caveat below |

## Key Changes Landed in `v0.1.4`

- **Themes & Config (`core/engine.blood`, `app/gui_theme.blood`, `app/gui_theme_tests.blood`)**: added backward-compatible `theme_id` (`"twilight_slate"`) & `theme_auto_adapt` (`false`) to `WallpaperConfig`; implemented all 5 locked themes (`twilight_slate`, `morning_mist`, `limestone_braun`, `blueprint_fog`, `celadon_sage`), 8x8 luminance `AUTO ADAPT` with `0.48/0.56` hysteresis, and `>= 7:1` WCAG AAA contrast guardrail; fixed Windows `config_path_for`/`pid_path_for`/`save_config` path separators.
- **Floating `0px` Bauhaus + Morning-Dew UI (`app/gui_views.blood`, `docs/DESIGN.md`)**: removed sidebar/capsules (`radius: 0.0`, `CornerShape.Sharp`), added top floating Command Blade (`min_w: 680`, safe for macOS `76pt` and Win11 `136pt`), `STUDIO`/`LIBRARY`/`DISPLAYS` views, halo `+` drafting ticks, 4-ring cubic quarter-ellipse Studio scrim, click-through guards, and strict canvas primitive budgets (`<= CTX_STROKES=256`, `<= CTX_TRIS=128`).
- **Live Studio GPU Preview (`app/gui_preview.blood`, `app/gui.blood`)**: non-blocking Metal/D3D11 shader preview via existing ABI v2 `render_shader_png`, monotonic `Clock.now()` throttling + `> 250 ms` static fallback, per-instance nonce temp PNG with `Fs.stat` (`lstat`) symlink/size guards, `BP_GUI_VIEW`/`THEME`/`WIDTH`/`HEIGHT` QA selectors, `core.version() == "0.1.4"`.
- **Visual QA Artifacts**: Mac `/tmp/bp_v014_mac_{studio_twilight,studio_limestone,library_celadon,displays_blueprint,studio_1120x680}.png`; Predator `C:\Temp\bp_v014_win_{studio_twilight,studio_limestone,library_celadon,displays_blueprint,studio_1120x680}.png`.

## Residual Risks & Follow-Ups

- **GUI Peak Footprint (Phase 5 `v1.0.0-rc1`)**: Mac GUI measured `peak memory footprint = 161.0 MiB` (`RSS = 73.25 MiB`); optimize below `< 100 MiB` target in Phase 5 (`v1.0.0-rc1`).
- **Predator Headless Studio Selection**: On Predator Win11 `--headless-render`, Studio highlighted `02 CHROMATIC GLASS` (`selected_idx == 1`) instead of `01 AURORA` (`selected_idx == 0`) despite `active_id = "shader:aurora"` in config (`aurora` itself passed GPU `smoke-render` & Named Pipe IPC). Investigate `pkg/ui` Windows headless event dispatch and consider `BP_GUI_ITEM` selector in `v0.1.5`.
- **Predator Daemon `render_us = 8.44 ms`**: Verify whether D3D11 metric includes vsync/present wait vs pure GPU time in Phase 3/5.
- **FX Post-Process Deferred to Phase 3 (`v0.1.5`)**: `ASCII`/`Halftone`/`Dither`/`CRT` mode & `DENSITY`/`GRAIN` sliders are wired UI state hooks + bounded preview overlays in `v0.1.4`; full WGSL post-process chain (`core/` -> MSL/HLSL) lands in `v0.1.5`.
- **Non-blocking G6 P2 polish**: reset `static_only` on param change (`gui_preview.blood`), rollback preview on `DragKind.Cancel`, add `on_click(.Noop)` on Displays/Themes slabs, clean stale `studio_preview_live_*.png` on startup, and route CLI `app/main.blood` shaders through `compile_*_for_os_with_speed` for Windows CLI parity.

## Next Milestone: `v0.1.5` — Phase 3 Real-Time GPU Effects Studio (WGSL Pipeline)

- Assignee: Milestone Lead (`gemini-4-neon`) + `core/` workers (`deepseek-v4.1-flash` off-peak / `gemini-helium`).
- Scope: real-time WGSL post-process shaders (`ASCII`, `Halftone`, `Dither`, `CRT` + `DENSITY`/`GRAIN`) compiled via `core/` to MSL 3.x (macOS) and HLSL SM 5.0 (Windows 11) and wired into live Studio preview + daemon IPC `apply`/`set_params`.
- StepFun Peak Status (checked `TZ=Asia/Shanghai date "+%u %H:%M"`): **Fri `04:28 CST` (OFF-PEAK until `09:00 CST`)**. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK).
