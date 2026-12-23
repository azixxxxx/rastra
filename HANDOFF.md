# HANDOFF - 2026-12-23 - v0.1.1 G6 Approved (Ready to Commit)

Target: `v0.1.1` | Branch: `fix/BP-v011-baseline-hygiene` | Base: `main` @ `a4ee0b5` | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19`.

Roadmap (`docs/wiki/model-routing-release.md`): `v0.1.1 -> v0.1.2 (Daemon/IPC/ABI v2) -> v0.1.3 (Win11 Real) -> v0.1.4 (ASCII Magic Studio) -> v0.1.5 (Open Content/WebView2) -> v0.2.0 (Alpha) -> v0.5.0 (Closed Beta) -> v1.0.0 (RC)`.

## Implemented (`v0.1.1`)

- CI & Hygiene: pinned Blood installer commit + SHA-256, headless GUI PNG CI check, `empty_catch_swallow=0`, `silent_catch=0`, `warnings=0`.
- `StopOutcome` & PID guards (X1/X3/W8): `StopOutcome` preserves `daemon.pid` on real errors; macOS/Windows reject self-kill, align `BP_OS_*` with `std.os.Os`, verify canonical paths; OS-scoped `is_foreign_pid_error` avoids macOS `-EIO` (`-5`) misclassification; Windows invalid/self-PID returns `-ERROR_BAD_ARGUMENTS`.
- Parsers C1-C4: `.tex` preflight 256 MiB total / 16384px cap + `@derive(Copy)` `TexMipMeta` + per-mip LZ4 cap check; zero-copy `parse_pkg_index` + 512 MiB `parse_pkg` cap; `scene.json` read from `scene.pkg`; Steam `libraryfolders.vdf` parser strips trailing separators before appending suffix.
- Native fixes: macOS M1 (1 Hz policy), M2 (display-bounds 95% overlap), M6 (validated/escaped JSON + transition-only WebView pause with retained fallback `NSScreen`); Windows W5 (desktop-class filter), W6 (checked HRESULTs + unified cleanup), W8 (`CommandLineToArgvW` backslash quoting + dynamic buffer).
- GUI: `.Rescan` releases prior `ui.ImageId`s; `.StopActive` keeps `match outcome` inside `try` so catch status is preserved.

## G6 Review Fixes Applied (Gemini Neon)

1. `bp_win11.c`: fixed `CommandLineToArgvW` escaping (`2*N+2` size, `2*N+1` backslashes before `"`) and non-colliding `-ERROR_BAD_ARGUMENTS`.
2. `bp_macos.m`: WebView `policyTimer` now guards `win.screen ?: target_screens[i]` and fires `evaluateJavaScript:` / visibility calls only on pause transitions.
3. `app/main.blood` + `app/app_tests.blood`: scoped foreign-PID mapping per OS via `is_foreign_pid_error`.
4. `app/gui.blood`: moved `match outcome` inside `try` in `.StopActive`.
5. `core/tex.blood`: added `@derive(Copy)` on `TexMipMeta` and per-mip `meta.expected_len > TEX_MAX_DECOMPRESSED` preflight check.
6. `core/project.blood`: stripped trailing `/` and `\` in `steam_workshop_root`.

## Verification Gates

- G0 `blood check --all-errors`: PASS (see final run in session log; updated on close)
- G1 `blood test --all-errors`: PASS `35/35`
- G2 `blood lint`: PASS exit 0 (`empty_catch_swallow=0`, `silent_catch=0`, `warnings=0`)
- G3 macOS build, `--version` (`0.1.1`), Metal/CPU smoke, headless GUI PNG (`2160x1400`): PASS
- Windows x64 IR (`--emit ir --target x86_64-pc-windows-msvc`): PASS
- Process hygiene (`pgrep -fl bloodpaper`): empty; `git diff --check`: clean

## Review Status & Open Limits

- **Gemini Neon Gate G6**: **APPROVED** (all 5 findings fixed and re-verified).
- **DeepSeek V4.1 Flash 1214 G6**: skipped/deferred due to exhausted quota limit.
- **Windows 11 native build/runtime**: not run on macOS host (Blood x64 IR verified only).
- **Git state**: uncommitted on `fix/BP-v011-baseline-hygiene`; split into 2 commits (`chore(license): switch to MITNC-1.0` + `feat(v0.1.1): ...`) when committing.

## Next Milestone (`v0.1.2`)

1. Lock `ADR-0005` (Daemon process model, `bp-ipc v1`, PID start-time validation, ABI v2 `pkg/abi` + `BpErr` + `bp_host_caps` + `display_id` + thread affinity).
2. Split `bp_macos.m` (`<= 350` LOC/file), implement `bp_mac_ipc.m`, `CAMetalDisplayLink`, `maximumDrawableCount=2`, `render_scale`, `MTLBinaryArchive`, hybrid pause, and async disk thumbnail cache.
3. Active worktrees: none. StepFun clock last checked Wed 2026-12-23 23:47 CST (off-peak).
