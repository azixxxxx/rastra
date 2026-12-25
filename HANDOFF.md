# Bloodpaper Handoff (`v1.0.0-rc1` — Phase 5 Release Hardening Complete)

- **Branch / PR**: `feat/v1.0.0-rc1-release-hardening` -> PR #6 (`main` base `4896ed5`)
- **Toolchain**: Blood `v0.0.19` (`2d107f13...`), `MITNC-1.0` (`LICENSE`), `BP_HOST_ABI_VERSION == 2u` (zero ABI changes in Phase 5)
- **StepFun Peak Guard (at handoff)**: Friday `~09:00 CST` (PEAK ACTIVE Mon-Fri `09:00-12:00` & `14:00-18:00` CST; do NOT auto-route to `stepfun-plan/*`; use Gemini Neon/Helium or `openkodo/deepseek-v4.1-flash-1214`)

## Verified Gates (G0-G7)

| Gate | macOS 15+ (`arm64`, `2560x1440`) | Windows 11 `26H2` (`x86_64`, Predator `2880x1800`) |
|---|---|---|
| **G0** `blood check --all-errors` | `ok: check` | `ok: check` |
| **G1** `blood test --all-errors` | `106/106 passed, 0 failed, 0 refused` | `105/105` (pre-G6-fix) -> `106/106` via CI `windows-2025` |
| **G2** `blood lint --json` | `warnings=0` (`advice=125`, `0` empty catch) | `warnings=0` (`advice=125`, `0` empty catch) |
| **G3 / G4** Build & Packaging | `dist/bloodpaper` `4.13 MiB` (`4,326,023` B); DMG `2.42 MiB` + tar.gz `1.96 MiB`, `codesign --verify` + `shasum -c` OK | `dist\bloodpaper.exe` `4.11 MiB` (`4,307,456` B); ZIP `1.92 MiB`, `winget validate` OK, `windows-smoke.ps1` PASS |
| **CI** GitHub Actions (4 jobs) | `macos-arm64`, `windows-cross-ir`, `windows-seed-ir`, `windows-2025` | 4/4 green on PR #6 |
| **G5** Perf / Footprint | Daemon `aurora` `0.75`: RSS `42.84 MiB`, peak `98.45 MiB` (`79.56 MiB` at `0.50`), GPU `2.87 ms`, warm switch `40 ms`, paused CPU `0.00–0.50%`; Live GUI `footprint`: `Displays 137 MB` (`-9 MB`), `Studio+ASCII 157 MB` (`-8 MB`) over `137 MB` `pkg/ui` floor | Daemon `aurora` `0.75`: WS `55.56 MiB` (`56.57 MiB` IPC RSS), PeakWS `67.03 MiB` (`61.33 MiB` at `0.50`), submit `218 us` (`6.44 ms` w/ 60Hz VSync wait, `0.520%` 1-core CPU), paused `0.000%`, warm DXBC switch `1 ms` (cold `58 ms`); Scene+ASCII WS `71.45 MiB`; WebView2 WS `52.80 MiB`; non-destructive `TaskbarCreated` re-attach PASS |
| **G6** Dual Independent Reviews | DeepSeek V4.1 Flash 1214 (`openkodo`) + Gemini Neon `xhigh` — all 3 P0 & 5+ P1 fixed and re-verified | Same dual review coverage across `core/autostart.blood`, `app/main.blood`, `scripts/package-*.sh|.ps1`, `release.yml`, `packaging/*` |
| **G7** Visual QA (`1280x760@2x`) | 4/4 PASS (`/tmp/bp_v100_mac_{studio_twilight,studio_limestone,library_celadon,displays_blueprint}.png`); `lib_filter_blade` `>= 7:1` WCAG locked by test | 3/3 PASS (`C:\Temp\bp_v100_win_{studio,library,displays}.png`, D3D12 submit p50 `94–373 us`) |

## Key Deliverables Landed in `v1.0.0-rc1`

1. **G5 Profiling & Mac GUI Footprint Optimization (`app/gui.blood`, `app/gui_preview.blood`, `host/native/macos/bp_mac_{fx,metal_pso}.m`)**:
   - Lazy thumbnail loading in `LIBRARY`, `StudioPreview` GPU texture & `cached_fx_src` release outside `STUDIO`, shared `bp_mac_offscreen_queue` + source-verified PSO cache, eliminated redundant `BGRA8` FX compile, fixed static `s_fx` pass-through reset & rollback.
   - Reduced live macOS GUI `footprint` by `-9 MB` (`Displays: 146 -> 137 MB`) and `-8 MB` (`Studio+ASCII: 165 -> 157 MB`); documented `137 MB` `pkg/ui` Metal runtime floor honestly.
2. **Pure-Blood Cross-Platform Autostart (`core/autostart.blood`, `core/autostart_tests.blood`, `app/main.blood`, `app/autostart_cli_tests.blood`, `bp_mac_process.m`)**:
   - Zero new C ABI; `bloodpaper autostart enable|disable|status`.
   - macOS `LaunchAgent` (`~/Library/LaunchAgents/io.bloodpaper.daemon.plist`, atomic `0644` write via `std.sys.AtomicFile`, strict XML escaping, canonical `realpath()` exe path, `daemon --foreground`, `KeepAlive SuccessfulExit=false`, best-effort `launchctl bootout` on disable).
   - Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Bloodpaper` via absolute `%SystemRoot%\System32\reg.exe`, MSVCRT quoting, parent-key query distinguishing missing value from `Access Denied`, verified E2E on Predator.
3. **Release Packaging & CI (`.github/workflows/release.yml`, `scripts/package-macos.sh`, `scripts/package-windows.ps1`, `packaging/*`)**:
   - macOS ad-hoc signed `.app`/`.dmg` (`xattr -crs` before `/Applications` symlink) + standalone re-signed `.tar.gz` (`--no-xattrs --no-mac-metadata`) + verified `SHA256SUMS.txt`.
   - Windows `.zip` + UTF-8/LF `SHA256SUMS.txt` + extracted `--version` verification; WinGet `1.6.0` (`winget validate` PASS), Scoop (`autoupdate` regex), Homebrew Cask (fail-closed SHA-256 template).
   - `release.yml` verifies per-platform checksums & `--version` before merging unified `SHA256SUMS.txt` and publishing GitHub Releases (`--prerelease` for `-rc*`).
4. **Version Bump, UI Polish & Full Docs Sync (`core/core.blood`, `app/gui*.blood`, `README.md`, `docs/wiki/*.md`)**:
   - Bumped to `1.0.0-rc1`; fixed `gui_build_set_params_request` for `open:shader-*-builtin` aliases; upgraded `lib_filter_blade` backing/ink to guarantee `>= 7:1` WCAG contrast across all 5 themes on black & white backgrounds.
   - Synced `README.md` and all 9 `docs/wiki/*.md` pages with actual measured G5 tables and zero stale `v0.1.x` placeholders.

## Hygiene & Residual Risks (Post-RC1 / `v1.0.0` GA)

- **Native LOC**: all 35 files under `host/native/` strictly `<= 350` LOC (max `350`: `bp_mac_daemon_cmd.m`, `bp_win_daemon.c`; `bp_mac_fx.m`: `349`).
- **License & Processes**: `0` `CC BY-NC-SA` assets, `0` Anthropic/Claude active routing, `0` `Co-Authored-By` trailers in Phase 5 commits, `0` empty `catch`, `0` stray `bloodpaper` processes on both OSes.
- **Residual items for `v1.0.0` GA**:
  - Hydrate real published `SHA256SUMS.txt` hashes into `packaging/{homebrew,winget,scoop}` after tagging `v1.0.0-rc1` on GitHub Releases.
  - Replace/remove `shader-nebula-builtin` placeholder entry in `core/catalog.blood` (not in `pkg/shader` library) and add `.icns` icon to macOS `.app` bundle.
  - Complete manual 72-hour soak, 10x real `explorer.exe` restart test, and multi-monitor hotplug hardware QA before tagging `v1.0.0` GA.
- **Next assignee**: **Gemini Neon** (tag `v1.0.0-rc1` release run verification + `v1.0.0` GA soak & manifest hydration).
