# HANDOFF - 2026-12-26 - v1.1.0 GA G4/G6 Fixes Verified (macOS arm64)

Target: `v1.1.0` GA (`ADR-0009`, `ADR-0006`) | Branch: `origin/feat/v110-ga-integration` (fixes commit `57611e1` on top of `1b90be5`, from `origin/main` `a883e37`) | License: `MITNC-1.0` | MSRV: `1.88`.
Status: All 9 G4/G6 findings from **Mistral 5 Flash `max` (Predator Win11)** and **DeepSeek V4.1 Flash (macOS)** fixed and regression-tested:
- **Mistral P1-1** (`bp_win_http.c`): removed `WINHTTP_DISABLE_COOKIES` from `WinHttpOpenRequest` `dwFlags`, moved it to `WinHttpSetOption(request, WINHTTP_OPTION_DISABLE_FEATURE, ...)`, enforced checked `WINHTTP_OPTION_SECURE_PROTOCOLS` (TLS 1.3/1.2) + redirect policy on `session` before `WinHttpConnect`/`WinHttpOpenRequest`.
- **Mistral P1-2** (`catalog_runtime.rs`, `tests.rs`): extended exe-ancestor walk to 6 levels for deep Cargo build layouts and pinned `RASTRA_CATALOG_V2_DIR` in `catalog_search_cli_loads_v2`.
- **Mistral P2-1** (`wallhaven.rs`): propagate sanitized transport error details while redacting API keys and `X-API-Key`/`Authorization` headers.
- **DeepSeek P1-1** (`gui.rs`, `thumb_worker.rs`): eliminated synchronous network `details-*.lz4` fetches on GUI `sync_visible` (`host = None`); delegated missing shards to off-thread `ThumbWorker` (`ThumbV2DetailRef`) + regression tests.
- **DeepSeek P2-1** (`catalog_runtime.rs`): corrupt/unreadable local `details-*.lz4` logs warning and falls through to network fallback + regression test.
- **DeepSeek P2-2** (`clay.rs`, `bp_ui_clay.c`): restricted `UiBuilder::new`/`open`/`close`/`text`/`raw_*` to `pub(crate)` and guarded `bp_ui_clay_push_raw_cmd_z` with `if (!s_inited || !s_in_frame || !cmd) return;` + regression test.
- **DeepSeek P2-3** (`bp_ui_metal.m`, `tests.rs`): atomically clear Metal zero-readback `previewTexture` when slot `1` RGBA is uploaded via `bp_ui_presenter_upload_image` + macOS Metal pixel-verification regression test.
- **DeepSeek P2-5** (`apply_worker.rs`): transactional `DiskCache` pin/unpin commit only after download, SHA-256 verify, and daemon IPC apply succeed; prior pin preserved on error/cancel + regression tests.
- **DeepSeek P2-7** (`Cargo.toml`, `bp-core`, `bp-catalog`, `bp-ui`): bumped workspace version to `1.1.0` (`rastra --version` -> `rastra 1.1.0 (Rust + naga + clay.h)`).

## Observed Gate Verification (macOS arm64)

| Gate | Status | Observed Proof |
|---|---|---|
| **G0** `cargo check --workspace --all-targets` | PASS | 0 errors, 0 warnings |
| **G1** `cargo test --workspace` + live `audit_hardening` | PASS | **430 passed, 0 failed, 2 ignored** (21 suites) + **`audit_hardening --ignored` 1 passed** = **431 passed, 0 failed** |
| **G2** `cargo clippy --workspace --all-targets -- -D warnings` | PASS | 0 warnings |
| **G3 / G5** Release binary + live E2E | PASS | `target/release/rastra` = **`2,647,472 B` (`2.52 MiB` `<= 5.5 MiB`)**; `--version` = `rastra 1.1.0 (Rust + naga + clay.h)`; Metal `smoke-render aurora` (`42,851 B`); headless GUI Studio PNG (`1,225,606 B`, `clay=245,952/258,048 B`, `catalog=v2 items=5427`); live `daemon --no-restore --duration 3` exit `0`; `pgrep -fl rastra` empty |
| **G4** Predator Windows 11 x64 | READY FOR RE-RUN | Re-run native Win11 build, `cargo test`, `clippy -D warnings`, WinHTTP TLS 1.3/1.2 + D3D11/DComp E2E on `feat/v110-ga-integration` |
| **G6** Final Integration Sign-off | READY FOR RE-CHECK | Independent re-verification by Mistral 5 Flash `max` (Win11) + DeepSeek V4.1 Flash (macOS) |

## Hard Invariants Verified

- **Native LOC ceiling**: All **56** `.c`/`.m` files in `host/native/` `<= 350` LOC (max: **`350` LOC** on `host/native/windows/bp_win_media.c` & `host/native/macos/bp_mac_scene.m`; edited: `bp_win_http.c` = `251`, `bp_ui_clay.c` = `315`, `bp_ui_metal.m` = `343`).
- **License & hygiene**: `LicenseRef-MITNC-1.0`; zero AI trailers; zero background `rastra` processes; root checkout untouched.

## Next Action

- **Assignee**: Release Lead / Parent thread (`789c0105-6fd1-4907-9b3b-56cae59085d1`).
- Re-run **Predator Windows 11 x64 Gate G4** (verifying WinHTTP fix + deterministic `catalog_search_cli_loads_v2` + `1.1.0`) and **G6 re-check**, then merge `feat/v110-ga-integration` to `main` and tag `v1.1.0`.
