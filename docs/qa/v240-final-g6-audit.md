# Rastra v2.4.0 Final Adversarial G6 Release Audit & Win11 Gate Sweep (MT #27/30)

- **Branch**: `feat/v240-mt27-final-g6-audit`
- **Audited Range**: `origin/main` (`64483921`) .. base `9fae205c` (Blocks 1-4, 26 completed mega-threads, 150 files changed, 120.43 min cumulative Win11 stress soaking across Phases 1-4) + MT #27 audit fixes (10 Rust source files)
- **Host**: Predator Windows 11 x64 (`2880x1800`, 2.0x DPI)
- **Overall G6 Verdict**: **APPROVED (3/3 independent auditors — 0 open P0 / P1 / P2)**

## 1. Repo-Wide Invariant Verification

| Invariant | Observed Result | Status |
|---|---|---|
| `host/native/bp_host.h` diff vs `origin/main` | `0` lines (ABI v3 frozen) | PASS |
| `host/native/**/*.{c,m}` LOC & width | `69` files, max `350` LOC (`0 > 350`), max `160` cols (`0 > 160`) | PASS |
| `scripts/windows-*.ps1` PowerShell AST | `9` files, `0` parse errors | PASS |
| `git log origin/main..HEAD` attribution hygiene | `0` `Co-Authored-By` / AI vendor trailers | PASS |
| Shader hazard scan (`shaders/fx`, `effects.rs`) | `0` raw `pow(` outside `fx_pow_safe`, `0` `smoothstep(`, `0` `textureSample(`, `0` `sin(dot(` | PASS |
| Production daemon (`PID 68808`) & `HKCU\...\Run\Rastra` | Verified identical before and after sweep (`C:\Users\Азим\AppData\Local\Rastra\rastra.exe`, `0` stray processes) | PASS |
| Temp directory hygiene | `0` leftover `rastra-ui-click-*` / `rastra_mt27_*` / `rastra_fx_qa_run_*` artifacts | PASS |

## 2. Triple Independent Adversarial G6 Audit Summary

All three auditors inspected the full `origin/main..HEAD` diff strictly read-only, followed by independent re-verification rounds over the working-tree fixes.

| Auditor | Scope | Round 1 | Final Round | Final Verdict |
|---|---|---|---|---|
| **Gemini Neon (`high`)** | Cross-MT integration (`bp-app`, `bp-ui`, `bp-host`), macOS parity, state races | 0 P0, 2 P1, 2 P2, 1 P3 | Round 3: 0 open P0/P1/P2 | **APPROVED** |
| **Mistral 5 Flash (`max`)** | Security, C/Win32/D3D11/DComp/WebView2/IPC, SSRF, purity, PowerShell | 0 P0, 1 P1, 1 P2, 5 P3 | Round 2: 0 open P0/P1/P2 | **APPROVED** |
| **DeepSeek V4.1 Flash (`high`)** | `bp-core`, `bp-catalog`, `bp-importers`, 71 WGSL shaders, tests | 0 P0, 0 P1, 2 P2, 4 P3 | Round 2: 0 open P0/P1/P2 | **APPROVED** |

### Findings Triaged & Resolved

1. **`[P1]` macOS `cargo test` failure on Windows-only path test (Neon G6-01)** — `crates/bp-app/src/catalog_runtime.rs`:
   - Gated `exe_ancestor_walk_handles_windows_verbatim_and_unc_paths` with `#[cfg(windows)]` and added `#[cfg(not(windows))]` POSIX ancestor test `exe_ancestor_walk_handles_posix_paths`.
2. **`[P1]` Fail-open `ContentPurity` bypass when Windows locks an NSFW/Sketchy cache file (Neon G6-02)** — `crates/bp-app/src/gui.rs`:
   - Switched `remove_cached_file_logged` / `remove_cache_bounded_file` / `delete_non_sfw_record_disk_files` to `catalog_runtime::remove_file_retry` returning `bool`.
   - Replaced `NonSfwLedger::drain_matching` with fail-closed `NonSfwLedger::purge_matching`, which deletes disk files FIRST and retains any ledger record whose deletion failed (plus `record_locked_saved_file` for locked disallowed `saved_items`) so `refresh_saved_items_with_ledger` never resurfaces locked non-SFW files as `SFW`.
3. **`[P1/P2]` 4-pass percent-decoding cap bypassed by 5+ encoding layers (Mistral P1, DeepSeek P2-2)** — `crates/bp-catalog/src/{url.rs,connectors/byok.rs,connectors/konachan.rs,connectors/wallhaven.rs,search/parse.rs}`:
   - Replaced 4-pass `percent_decode_fixpoint` with `percent_decode_fixpoint_checked` (`MAX_PERCENT_DECODE_PASSES = 32`, returning `(decoded, converged)`).
   - Wired all 6 security call sites (`path_has_traversal`, `redact_url_for_log`, `byok::marker_rating`, `konachan::contains_colon_or_encoded`, `wallhaven::sanitize_q_terms`, `search::parse::is_disallowed_selector_token`) to fail closed when `!converged`. Added L5/L6/L8 and 40-layer regression tests.
4. **`[P2]` Wrong Linux `aarch64` `O_NOFOLLOW` flag (`0x10000` = `O_DIRECT`) (DeepSeek P2-1)** — `crates/bp-catalog/src/fetcher.rs`, `crates/bp-app/src/catalog_runtime.rs`:
   - Corrected Linux `aarch64` `O_NOFOLLOW` to `0x8000` (`0o0100000`) in `configure_no_follow` and added matching `aarch64` flag in `catalog_runtime.rs`.
5. **`[P2]` `redact_urls_in_text` stopping at `)` / `]` before query strings (Mistral P2)** — `crates/bp-catalog/src/url.rs`:
   - Removed `)` and `]` from the stop-char set and stripped only trailing unmatched wrapper `)` / `]`, redacting paths with parentheses (`a(b)?apikey=...`), IPv6 literals (`[::1]/?key=...`), unbalanced `)` before queries, and outer wrappers `(https://...?key=...)`.
6. **`[P2]` `NonSfwLedger` swallowed I/O errors, unbounded growth & `refresh_saved_items` calls in `run_gui` (Neon G6-03)** — `crates/bp-app/src/gui.rs`:
   - Hardened `load_from_cache_root` (`is_regular_meta`) and `persist_to_cache_root` (`is_symlink_or_reparse`, `rename_replace_retry`, `remove_file_retry`, explicit `eprintln!` on every error, 4 MiB pre-write guard).
   - Added `MAX_NON_SFW_LEDGER_ENTRIES = 2048` + `prune_to_budget` (always preserving disk-backed records).
   - Switched all 3 `refresh_saved_items` calls inside `run_gui` to `refresh_saved_items_with_ledger(..., Some(&non_sfw_ledger))`.
7. **`[P2]` Async Apply signature & `SelectSavedAsset` / `cfg.fx` sync (Neon G6-04, G6-06)** — `crates/bp-app/src/gui.rs`:
   - Replaced `(target_display, fit_mode)` with `InFlightApply { sig: ApplySignature, applied_fx: PersistedFxConfig }` capturing `asset_id`, `target_display`, `fit_mode`, `render_scale`, `fps_limit`, `fx_speed`, `depth_ai_enabled`, `pause_fullscreen`, `pause_battery`, and `pack_fx_params_v2(&fx)` across all 8 `submit_apply_async` sites and all cancel/timeout paths.
   - Updated `cfg.fx = applied.applied_fx` on `outcome.ok` before `flush_config_or_toast(..., fx_touched && sig_still_current, ...)` so mid-flight edits preserve `applied_dirty = true` without overwriting `config.json` with stale startup FX.
   - Removed `state.applied_dirty` mutation from `HitAction::SelectSavedAsset`, matching `HitAction::SelectAsset`.
8. **`[P3]` Hardening items resolved alongside P1/P2 fixes**:
   - Added `6 -> g` and `8 -> b` leetspeak mappings + tests in `byok.rs` (DeepSeek P3-1).
   - Enforced `!root.is_empty() && Path::new(root).is_absolute()` on `SystemRoot` before running `tasklist.exe` in `depth_engine.rs` (DeepSeek P3-2).
   - Fixed overlapping drop-range cursor advancement (`else if end > cursor { cursor = end; }`) in `fx_pack.rs::prune_wgsl_helpers` (DeepSeek P3-3).
   - Returned total unique purged count from `apply_purity_step_down_purge` for status toast accuracy (Neon G6-05).

## 3. Final Windows 11 Release Gate Sweep (Post-Fix Tree)

| Gate / Check | Command | Observed Result | Status |
|---|---|---|---|
| **G0** Type/borrow | `cargo check --workspace --all-targets` | `0` errors (`0.13s`) | PASS |
| **G2** Static lint | `cargo clippy --workspace --all-targets -- -D warnings` | `0` warnings (`0.16s`) | PASS |
| **G1** Workspace tests | `cargo test --workspace` | **755 passed, 0 failed, 7 ignored** | PASS |
| **G4** Win11 release build | `cargo build --release -p bp-app` | `0` MSVC warnings (`59.40s`), **`4,388,352` bytes (`4.185 MiB` <= `5.5 MiB`)** | PASS |
| **FX QA** All 98 shaders | `target\release\rastra.exe fx-qa --all --json` | **98/98 PASS**, exit `0`, **`max_hlsl = 37,610 B`** (`specimen`, `<= 64,000 B`), **`0` FXC warnings**, **`0` NaN** | PASS |
| **UI** `displays` | `scripts\windows-ui-clickthrough.ps1 -Suite displays` | **10/10 PASS** (`16.7s`) | PASS |
| **UI** `studio-fx` | `scripts\windows-ui-clickthrough.ps1 -Suite studio-fx` | **9/9 PASS** (`31.5s`) | PASS |
| **UI** `studio-saved` | `scripts\windows-ui-clickthrough.ps1 -Suite studio-saved` | **11/11 PASS** (`35.8s`) | PASS |
| **UI** `filters` | `scripts\windows-ui-clickthrough.ps1 -Suite filters` | **8/8 PASS** (`31.4s`) | PASS |
| **UI** `library` | `scripts\windows-ui-clickthrough.ps1 -Suite library` | **10/10 PASS** (`40.1s`) | PASS |
| **UI** `blade` | `scripts\windows-ui-clickthrough.ps1 -Suite blade` | **11/11 PASS** (`16.7s`) | PASS |
| **UI Total** | All 6 suites sequential | **59/59 PASS** (`172.2s`) | PASS |
| **Stress Soak** | Phases 1-4 (Blocks 4, `v240-stress-phase1..4.md`) | **120.43 min cumulative** (`0` crashes, `0` leaks) | PASS |

## 4. Boundaries & Notes

- Native macOS (`G3`) compile/runtime was audited statically by independent Gemini Neon (`#[cfg(windows)]` / `#[cfg(not(windows))]` / `#ifdef _WIN32` / `bp_host.h` 0-diff) and must be verified natively on Apple Silicon during macOS release sign-off.
- Remaining non-blocking P3 observations from Round 1/2 (e.g., `bp_win_ipc.c:188` pre-existing IL-query fallback behind user-SID DACL, `bp_ui.h:286` single-threaded presenter assumption, `bp_win_web.c:340` PostThreadMessageW edge case, `fx_qa` extreme-slider/compat-ABI GPU parity expansion) do not block release and can be scheduled in follow-up hardening.
