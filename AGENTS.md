# Rastra Agent Guide

Cross-platform live wallpaper engine and real-time **ASCII Magic-style GPU Effects Studio** (`ADR-0004`, `ADR-0006`), licensed under **MIT** (`LICENSE`).
Core stack (`ADR-0006`): **Rust (`core` + `catalog` + `host` + `ui` + `app`, `naga` WGSL -> MSL/HLSL) + `clay.h` (0px Bauhaus Morning-Dew Liquid Glass UI on Metal/D3D11) + native C23/ObjC (`host/native/{macos,windows}/*`)**. Legacy Blood `v0.0.19` baseline is archived on git tag `v1.0.0-blood-rc1`.
Strict feature parity across **macOS 15+ Apple Silicon (`arm64` only)** and **Windows 11 `22H2/24H2+` (`x86_64` only; no Windows ARM64)**.
Current baseline, gate numbers, and active milestone live ONLY in `HANDOFF.md` (keep `AGENTS.md` stable for KV-cache reuse).

## Read Order (Stable-First -> Volatile-Last for KV Cache)

1. `AGENTS.md` (stable invariants & routing)
2. `docs/adr/0006-rust-core-clay-ui-and-extreme-optimization.md` (active `v1.0.0` Rust + `clay.h` architecture)
3. `docs/DESIGN.md` + `docs/design/01-studio-twilight.jpg`..`04-displays-blueprint.jpg` (mandatory for GUI/Effects/QA)
4. 1-2 task-specific pages from `docs/wiki/` + `docs/adr/0001`..`0005`
5. `HANDOFF.md` **LAST** (volatile milestone state; never read before stable docs)

## Hard Invariants

- **License & hygiene**: **MIT** (`LICENSE`). No `Co-Authored-By` trailers or third-party AI vendor authorship attribution in commits/code. Exclude `CC BY-NC-SA` and `CC-BY-SA` assets from bundled packs and preserve upstream dependency license notices.
- **Distribution & scope**: open channels only (GitHub Releases, Homebrew Cask, WinGet/Scoop; no Mac App Store, no paid signing certs). No `SceneScript`/QuickJS, no Windows ARM64, no audio-capture/desktop-click forwarding in `v1.0`.
- **Workspace & binary**: single Cargo workspace producing one release binary (`rastra` / `rastra.exe`, `<= 5.5 MiB` target, `<= 10 MiB` ceiling) with `daemon` subcommand and daemon-hosted system tray (`0.0 MiB` GUI when closed). Keep every native `.m`/`.c` file `<= 350` LOC.
- **FFI boundary**: C/ObjC lives ONLY in `host/native/` (including `host/native/ui/`). ABI changes to `host/native/bp_host.h` require an ADR in `docs/adr/` and **Gemini Neon** review.
- **Untrusted inputs**: `.pkg`, `.tex`, `project.json`, `scene.json`, catalog JSON, and Web props are parsed ONLY in Rust (`crates/bp-core`, `crates/bp-catalog`) with strict memory/size budgets (`256 MiB` total `.tex` cap, `64 MiB` image / `256 MiB` video download cap, streaming `SHA-256`, zero-copy `.pkg`, safe JSON escaping for `WKWebView`/WebView2).
- **Zero bloat dependencies**: prefer inbox OS APIs (`NSURLSession`/`WinHTTP`, `ImageIO`/`WIC`, `CommonCrypto`/`BCrypt`, `NSStatusItem`/`Shell_NotifyIconW`, `NSOpenPanel`/`IFileOpenDialog`) over heavy Rust crates (`reqwest`/`tokio`/`wgpu`/`egui`/`iced` are banned).
- **Error handling**: zero swallowed errors (`let _ = ...` on fallible I/O or empty error handlers must log or propagate typed `Result`).
- **Parallel agents & isolation**: enforce **1 agent = 1 `git worktree`** (`workspaceStrategy: { type: "worktree" }` or `isolation: "worktree"`) so parallel Cargo builds run concurrently with zero conflicts.
- **Daemon hygiene**: any live daemon invocation in tests MUST pass `--duration N`. Verify `pgrep -fl rastra` / `Get-Process rastra` returns empty afterwards.
- **No unasked commits/pushes**: during autonomous `/goal` runs or when explicitly authorized by the user, push only working branches `feat/*` / `fix/*`; merge to `main` only after G0-G7 pass.

## Commands

```sh
cargo check --workspace --all-targets                                  # G0: type/borrow check
cargo test --workspace                                                 # G1: all unit & golden tests
cargo clippy --workspace --all-targets -- -D warnings                  # G2: zero-warning static lint
cargo build --release -p bp-app                                        # G3 (Mac) / G4 (Win11)
./target/release/rastra smoke-render aurora /tmp/a.png --width 640 --height 360 --time 2.5
./target/release/rastra gui --headless-render /tmp/gui.png --frames 15
```

## Gates (full details: `docs/wiki/performance-and-qa.md` & `ADR-0006`)

| Gate | Requirement | Applies To |
|---|---|---|
| G0 | `cargo check --workspace --all-targets` green | Every PR |
| G1 | `cargo test --workspace` green (`>= 106` tests) | Every PR |
| G2 | `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings) | Every PR |
| G3 | macOS arm64 release build + Metal/CPU `smoke-render` + headless GUI PNG > 0 bytes + live IPC | Every PR |
| G4 | Predator Windows 11 x64 native build + `cargo test` + D3D11/DComp/HLSL/GUI headless PNG + CI | Every PR |
| G5 | Extreme perf budgets (`ADR-0006`: daemon `<= 28/35 MiB`, GUI `<= 45 MiB`, `0 B/s` preview SSD, `0.00%` static, `< 5.5 MiB` binary) | `gate:perf` & releases |
| G6 | Independent review: **DeepSeek V4.1 Flash** (all PRs) + **Gemini Neon** (all `.m`/`.c`, ABI, security, ADR) | Every PR (author != reviewer) |
| G7 | Visual QA of macOS + Win11 headless PNGs against `docs/DESIGN.md` & `docs/design/01..04.jpg` | GUI & renderer PRs |

## Model Routing & Ownership

| Model | Owns | Escalation / Constraints |
|---|---|---|
| **Gemini Neon** (`gemini-4-neon`, `high`/`xhigh`) | Root/Mega-Branch orchestration, `host/native/bp_host.h`, `crates/bp-host`, `docs/adr/*`, `docs/DESIGN.md`, architecture/security/G7 visual reviews | Architectural forks, ABI v3 changes, release sign-off, StepFun peak-hour heavy fallback. |
| **GPT-6.3 Astra** (`codex/gpt-6.3-astra`, `high`/`xhigh`) | Architecture Council, search/catalog connectors, hard systems debugging & cross-verification | Keep scope strictly inside assigned branch ownership. |
| **Gemini Carbon** (`antigravity/gemini-4-carbon`, `high`) | Architecture Council, systems/GPU/UX design & heavy implementation fallback | Ideal for architecture councils and cross-platform GPU/UI design alongside Neon/Astra/Opus. |
| **Claude Opus** (`claudeAgent`, when enabled in T3 Code) | Architecture Council & high-level adversarial design reviews | Optional council seat when provider is enabled in T3 Code settings. |
| **Gemini Helium** (`gemini-helium`, `high`/`xhigh`) | `crates/bp-ui` (`clay.h` views, 5 themes, `gui_motion` 120Hz springs, virtualized Library), WGSL shaders, tests, docs/wiki sync, StepFun peak-hour surge capacity | Always verify visually against `docs/DESIGN.md` and `docs/design/01..04.jpg`. |
| **Mistral 5 Flash** (`acpRegistry_mistral_vibe/mistral-5-0-flash`, `high`/`max`) | **Primary G6 Security / C / Win32 / ABI / Privacy Auditor**, `crates/bp-importers`, WGSL shaders, docs, fast peak-hour surge coding | Best used in `max` mode for adversarial C/Win32/SSRF/privacy G6 audits (mandatory on all Step 5 native C PRs). |
| **DeepSeek V4.1 Flash** (`stepfun-plan/deepseek-v4.1-flash`) | `crates/bp-core` (`.pkg`/`.tex`/`BC1-BC3`/`scene`/`naga` WGSL->MSL/HLSL, `effects`, `transition`, IPC), `crates/bp-catalog` (v2 10k catalog, LRU cache), unit/golden tests, **primary G6 integration & parser reviewer** | Keep chunks **`<= 250k` tokens**. **StepFun plan (`stepfun-plan/*`) is OFF-PEAK ONLY** (check `TZ=Asia/Shanghai date "+%u %H:%M"`). |
| **Step 5** (`stepfun-plan/step-5`) | `host/native/macos/*`, `host/native/windows/*`, `host/native/ui/{bp_ui_metal.m,bp_ui_d3d11.c,bp_ui_metal_preview.m}`, `scripts/*`, `.github/workflows/*`, Predator Windows 11 builds & runtime/frame QA | **OFF-PEAK ONLY (2x credits during peak)**. Run `TZ=Asia/Shanghai date "+%u %H:%M"` before every auto-selection. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK). Every Step 5 C/Win32 branch MUST pass **Mistral 5 Flash `max`** G6 audit + live target-OS build. |

## Mandatory Pre-Handoff Self-Review (All Workers)

No worker may report "done" without completing and attaching observed proof of:
1. G0-G2 (`cargo check`, `cargo test`, `cargo clippy -D warnings`) + native build (G3 Mac / G4 Predator Win11).
2. Live E2E check of every touched content type + error rollback + `--duration N` daemon + empty `pgrep`/`Get-Process`.
3. Invariants: every `.c`/`.m` file `<= 350` LOC, zero swallowed errors, proper JSON booleans, zero temp files.
4. Visual PNG inspection (`read_file`) against `docs/DESIGN.md` & `docs/design/01..04.jpg` for any UI/render change.

## Branching & Handoff Protocol

- Trunk-based: `main` protected; branches `feat/<area>-<slug>`, `fix/<id>`. Conventional Commits in English.
- Before ending any session, overwrite `HANDOFF.md` (`<= 80` lines) with exact gate outputs, measured facts, blockers, active worktrees, and next assignee.
