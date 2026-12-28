# Rastra v2.4.0 macOS arm64 Parity, Metal FX QA & GPT-6.3 Astra Medium Review (MT #28/30)

- **Branch**: `feat/v240-mt28-macos-parity-astra` (base `origin/feat/v240-win11-30mt-audit` @ `dcf0f4f`)
- **Host**: macOS Apple Silicon (`arm64`, Metal, Rust 1.95.0 toolchain)
- **Dual G6 Re-Audit Verdict**: **APPROVED (2/2 independent auditors — 0 open P0 / P1 / P2 across macOS & Windows 11)**

## 1. GPT-6.3 Astra Medium Consultation (`v2.4.0` Architectural & Release Readiness)

- **Thread**: [MT #28 Final Release Review (GPT-6.3 Astra Medium)](t3-thread://v2/873a16f3-9a1f-41f5-a81b-83ffc6061aba/thread:delegated-task:command%3Amcp%3A95634bda-e674-4c2c-9e84-220ca233cd93%3Adelegate-task%3A60e8ec97-df20-4fea-a040-fe45323e2343)
- **Audited Range**: `origin/main` (`6448392`) .. `dcf0f4f` (151 changed files, read-only)
- **Initial Verdict**: **`CHANGES_REQUESTED`** (`0` P0, `3` P1, `1` P2, `1` P3)
- **Architectural Assessment**: Confirmed ABI v3 (`bp_host.h` 0 diff), macOS native/Metal parity, D3D11 `BP_GRAPHICS_MAX_REUSE=48u`, WGSL pruner (`prune_wgsl_helpers`) MSL/HLSL parity, `InFlightApply` / `cfg.fx` sync, and URL/SSRF percent-decoding fixpoint hardening as sound.

### Astra Medium Findings Disposition

| Severity | Finding | Resolution in MT #28 |
|---|---|---|
| **P1 #1** | NSFW post-purge publish race (`gui.rs`, `apply_worker.rs`): downloaders could `rename_replace_retry` between disk/ledger deletion and worker cancellation. | **Fixed**. Added `commit_gate` to `MasterResolver` and `ThumbWorker` and `sync_commit_gate()` to `ApplyWorker` & `MasterResolver`; reordered `apply_purity_step_down_purge` and `purge_wallhaven_nsfw_on_key_cleared` to cancel & synchronize all downloaders strictly before file deletion and ledger removal. Added deterministic barrier test `v240_mt28_cancel_before_rename_blocks_nsfw_publish_deterministically`. |
| **P1 #2** | Corrupt `non_sfw_ratings.json` lost `corrupt_fail_closed` after recording a new non-SFW item and restarting (`gui.rs`). | **Fixed**. `NonSfwLedger::persist_to_cache_root` now unconditionally refuses to overwrite disk while `self.corrupt_fail_closed == true`. Added restart regression coverage in `v240_mt10_non_sfw_ledger_persists_and_fails_closed`. |
| **P1 #3** | Workspace & `Cargo.lock` remain at `2.3.2` (required to match `2.4.0` before tagging `v2.4.0` for `package-macos.sh:28` and `package-windows.ps1:157`). | **Tracked for MT #29/30 (Release Tagging)**. Verified via `v20_video_ci::packaging_manifests_are_self_consistent_and_current` that `Cargo.toml` cannot advance ahead of `packaging/{homebrew,scoop,winget}` manifests, which require real `v2.4.0` `.dmg`/`.zip` SHA-256 hashes. Must be bumped atomically with packaging manifests, `HANDOFF.md`, and `docs/DESIGN.md` (P3) during release packaging before tagging `v2.4.0`. |
| **P2** | Access errors (`PermissionDenied`) treated as absent via `!path.exists()` during purge (`gui.rs`). | **Fixed**. Added `is_confirmed_not_found()` (true only on `ErrorKind::NotFound` via `symlink_metadata`), hardened `remove_cache_bounded_file` (including broken symlinks), `has_existing_disk_file`, and `saved_items` purge paths. Added `#[cfg(unix)]` `v240_mt28_access_error_retains_ledger_entry_fail_closed`. |

## 2. Native macOS arm64 Parity Issues Found & Resolved

1. **Metal `xcrun metal -Wall -Werror` failure on `bloom` (`-Wunused-variable`)** — `crates/bp-core/src/effects.rs`:
   - `let base_thr = ...` was emitted unconditionally inside `if (bloom > 0.0001)` even when `mode == FxMode::Bloom` used `param_b`. Moved the binding into the `else` arm (`0` compiler warnings across all 98 modes).
2. **Metal dark-scene black-crush regression in `braille_led` (`mode == 5`)** — `crates/bp-core/src/effects.rs`:
   - `effects_v2_parity::legacy_29_fx_zero_black_crush_and_zero_nan_on_dark_and_bright_gpu` (macOS-only Metal test) caught `black_pct=64.66%` (`mean=0.0381`) caused by `pcb_gutter` base luminance `0.016 < 0.02`. Restored `pcb_gutter` base to `vec3<f32>(0.022, 0.024, 0.030)` and lifted low-luma LED activation (`dot_on = fx_sstep(0.03, 0.20, act)`), restoring `9/9 PASS` in `effects_v2_parity`.
3. **Rust 1.95.0 `clippy::nonminimal_bool` warnings** — `crates/bp-catalog/src/connectors/byok.rs` & `crates/bp-ui/src/state.rs`:
   - Simplified boolean filters via De Morgan equivalence (`0` warnings under `-D warnings`).
4. **Parallel Clay arena test race (`clay init: -8`)** — `crates/bp-app/src/tests.rs` & `crates/bp-app/src/gui.rs`:
   - Added cross-platform `APP_CLAY_TEST_LOCK` serializing `UiContext::init` across `presenter_upload_image_slot_one_clears_metal_preview_texture` (`#[cfg(target_os = "macos")]`) and `v232_headless_visual_qa_renders`.

## 3. Observed macOS arm64 Gate Verification (Post-Fix Tree)

| Gate / Check | Command | Observed Result | Status |
|---|---|---|---|
| **ABI / Native LOC** | `git diff origin/main -- host/native/bp_host.h` & LOC/col scan | `0` diff lines; `69` `.c`/`.m` files `<= 350` LOC & `<= 160` cols (`0` violations) | PASS |
| **G0** Type/borrow | `cargo check --workspace --all-targets` | `0` errors (`0.93s`) | PASS |
| **G2** Static lint | `cargo clippy --workspace --all-targets -- -D warnings` | `0` warnings (`1.37s`) | PASS |
| **G1** Workspace tests | `cargo test --workspace` | **`772 passed, 0 failed, 7 ignored`** (incl. `9/9` Metal `effects_v2_parity`, `5/5` `studio_fx_live`, `7/7` `v20_video_ci`) | PASS |
| **G3** Release build | `cargo build --release -p bp-app` | `0` Rust/Clang/ObjC warnings (`20.31s`), **`3,780,848` bytes (`3.606 MiB` <= `5.5 MiB`)** | PASS |
| **Metal FX QA** | `rastra fx-qa --all --photo /tmp/mt28-photo2.png --json` | **`98/98 PASS`** (`29` legacy + `69` modular), **`0` `xcrun metal -Wall -Werror` errors/warnings**, **`0` NaN**, **`max_msl = 41,414 B`** (`specimen`, avg `30,030 B`), **`max_hlsl = 37,610 B`** (`specimen`, avg `26,370 B`), `0` static drift across all `87/87` static-capable modes (`mae_static = 0.0`), all `80` animated/motion-capable modes animate (`mae_anim` up to `0.2988`; 11 always-animated legacy modes animate as designed) | PASS |
| **G7** Headless GUI | `rastra gui --headless-render` across `Library`/`Studio`/`Displays` (dark + light) | `4/4` PNGs rendered cleanly at `1280x760@2x` (`1.62–3.52 MiB`, Clay `245,824/393,216 B` = `62.5%`); visually verified against `docs/DESIGN.md` & `docs/design/01..04.jpg`: `0px` corners, crisp hairlines & `+` ticks, clear top blade, zero overlap/clipping | PASS |
| **Live Daemon IPC** | Isolated `HOME` + `--duration 10 --socket /tmp/rastra-mt28-ipc2.sock` | `status` returned healthy ABI v3 JSON (`monitor_count: 1`, `fps: 60`, `tray: true`); `stop` exited cleanly; `pgrep -fl rastra` empty | PASS |

## 4. Dual Independent G6 Re-Audit of MT #28 Fixes

| Auditor | Round 1 | Round 2 (Final) | Thread |
|---|---|---|---|
| **Gemini Neon (`high`)** | `CHANGES_REQUESTED` (caught `APP_CLAY_TEST_LOCK` stealing `#[cfg(target_os = "macos")]` in `tests.rs`) | **`APPROVED`** (0 open P0–P3) | [MT #28 G6 Re-Audit Round 2 (Gemini Neon High)](t3-thread://v2/873a16f3-9a1f-41f5-a81b-83ffc6061aba/thread:delegated-task:command%3Amcp%3A95634bda-e674-4c2c-9e84-220ca233cd93%3Adelegate-task%3A274f8601-60fe-490a-8c99-f6adb6572a96) |
| **Mistral 5 Flash (`max`)** | `CHANGES_REQUESTED` (same `cfg` bug + P2 empty-purge worker cancellation UX) | **`APPROVED`** (0 open P0/P1/P2) | [MT #28 G6 Re-Audit Round 2 (Mistral 5 Flash Max)](t3-thread://v2/873a16f3-9a1f-41f5-a81b-83ffc6061aba/thread:delegated-task:command%3Amcp%3A95634bda-e674-4c2c-9e84-220ca233cd93%3Adelegate-task%3A2cf99b66-aeae-485e-9e0c-a00de7eb379a) |

## 5. Pre-Tag Handoff Checklist for MT #29/30

1. Merge `feat/v240-mt28-macos-parity-astra` into the `v2.4.0` integration branch and re-run Predator Windows 11 `G0–G2` + `G4` build/test check on the 8 touched Rust files.
2. Bump `Cargo.toml` + `Cargo.lock` + `packaging/{homebrew,scoop,winget}` + `HANDOFF.md` + `docs/DESIGN.md` synchronously from `2.3.2` to `2.4.0` with real built macOS `.dmg` and Win11 `.zip` SHA-256 hashes, verifying `v20_video_ci::packaging_manifests_are_self_consistent_and_current` and `--version` on extracted release artifacts before tagging `v2.4.0`.
