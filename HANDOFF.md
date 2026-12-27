# HANDOFF - 2026-12-27 - Rastra v2.2.0 GA Released (macOS arm64 + Windows 11 x64)

Target: `v2.2.0` GA (`main`, tag `v2.2.0`) | License: `MIT` | MSRV: `1.88` (verified on `rustc 1.95.0` macOS & `rustc 1.100.1` Win11).

## Summary of Rastra v2.2.0 GA (15 Full-Codebase Audits `D01`-`D15` + 3h Soak `S01` + Predator Win11)

- **Native macOS & Windows 11 P0/P1 Hardening (Wave F1 + Win11 Final Fix)**:
  - **macOS Metal**: fixed `D12-P0-1` 24B `struct Blur` alignment, rendered `+` corner ticks (`BP_UI_CMD_TICKS`), dashed/negative lines, `F11`/`Cmd+Q/W/V` paste, 24x trackpad scroll, event coalescing, monitor disconnect safety, `depthTex` `texture(1)`, `v[52..57]`, and eliminated the `CGContextDrawImage`/`RIPImageCache` 4K RSS leak (30-switch 4K soak plateau: **`85.6 -> 87.75 MiB`**, dropping to **`59.25 MiB`** on shader vs `666 MiB` leak in `v2.1.0`).
  - **Windows 11 D3D11/WinHTTP/IPC**: closed `D14-P0-1` resize UAF, `D14-P0-2` D3D11 glass `3*scale` shift (0 px error across 5 views + HiDPI), `D04-P0-1` bounded HTTPS 302 redirect (`huggingface.co -> *.hf.co`) on WinHTTP & NSURLSession, WIC EXIF & `WorkerW`/tray/glyph fixes, and eliminated `BP_ERR_IPC_BUSY` via dedicated 4-slot `g_fx_cache` + 64-slot true-LRU `g_shader_cache` + `BP_WIN_IPC_TIMEOUT_MS=15000` (`0/30` busy, `fx_fs` compiled `1` time).
- **UI Clay/Views, Input, Studio 4K & Depth Engine (Wave F2)**:
  - Clay `abort_frame`/auto-close/10x `letterSpacing`+cache-key/`SCISSOR_END`, `color_filter`, Swiss Index wheel scroll, `640x420` overlay non-overlap, async `DaemonIpcWorker` (preserves `fps_limit`), Wallhaven API key draft/commit/focus/no-env-leak, `query+topic` & tab-switch page preservation, Win `ui_scale` `0.5..=8.0`, uniform aspect-preserving Studio 4K/5K preview (`2880x1620`), `.r8` depth cache key + `cancel_depth()` + retry backoff + honest `MultiScaleR8`.
- **Catalog, Workers, Untrusted Parsers & FX Parity (Wave F3 + F4)**:
  - `Query::matches_filters` -> `wallhaven_filters` (`dark`/`light`/`#cc0000`/`-tag`), Pixabay `pixabay.com/get/`, `space_feeds.rs` `O(n^2)` DoS fix + partial feed isolation, safe `std::fs::File::lock()` OS locks (0 `unsafe`), symlink-safe GC, atomic `resolved/` rename, POSIX `\` import stem guard (cross-platform), `naga` `SIGABRT` prefilter & `try_match_fn_signature` (`9.3s -> 225us`), `SCENE_MAX_OBJECTS=256`, `PixelArt`/`TiltShift` 64B/256B, `k11` `normalize(0)` + `pack.lz4`, macOS bundle `Contents/Resources/catalog/v2`.

## Observed Gate Verification (macOS arm64 + Predator Windows 11 x64)

| Gate | macOS arm64 | Predator Windows 11 x64 (`rustc 1.100.1`) |
|---|---|---|
| **G-LOC** (`native-hygiene`) | **PASS**: 63/63 `.c`/`.m` `<= 350` LOC & `<= 160` cols, 0 violations | Same HEAD |
| **G0 / G1 (`cargo test`)** | **PASS**: `602+` passed, **0 failed** | **PASS**: **586 passed, 0 failed, 7 ignored** |
| **G2 (`clippy -D warnings`)** | **PASS**: **0 warnings** | **PASS**: **0 warnings** |
| **G3 / G4 Release Binary** | **`rastra 2.2.0` (`2.9 MiB` <= 5.5 MiB)** | **`rastra.exe 2.2.0` (`3.368 MiB` <= 5.5 MiB, 0 warnings)** |
| **G6 Independent Audits** | Mistral 5 Flash `max` **`APPROVED`** + DeepSeek V4.1 Flash **`APPROVED`** | Delta `cd25d0f` Mistral 5 Flash `max` **`APPROVED`** |
| **G7 Visual QA + Live Depth + `shader-qa`** | PASS (`+` ticks, 24B Kawase, `4/4` resize, HF 302 `49.6 MiB` `ready`) | **CLOSED** (`D14-P0-2` 0 px shift, `D04-P0-1` `49.6 MiB` `ready`, **`95/95` shader-qa**) |
| **Live Soak / Stress** | **3h `S01` (`v2.1.0` baseline)**: `180.02m`, `900/900` sw (`0` fail), `900/900` IPC, `39` FDs, `0` crashes; **`v2.2.0` 30-sw 4K RSS**: plateau `85.6->87.75 MiB -> 59.25 MiB` (`1 ms` warm) | **`v2.2.0` 30-sw soak**: **`0/30` `BP_ERR_IPC_BUSY`**, `fx_fs` compiled **`1`x**, warm p50 **`90.55 ms`** (`last_switch_ms=5`), RSS plateau `233-236 -> 183 MiB`, `CLEAN_EXIT=True` |

## Process & Repo Hygiene

- `pgrep -fl rastra` (macOS) & `Get-Process rastra` (Win11): empty (`0` processes).
- MIT license preserved; zero AI attribution trailers; all merged `feat/v220-*` worktrees cleaned up.
- Next action: ready for `v2.2.0` GitHub Release / next milestone planning.
