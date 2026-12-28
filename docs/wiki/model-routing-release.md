# Roadmap, Model Routing & Release Architecture (`v2.3.2`)

## Release Milestones (`v0.1.1 -> v2.3.2`, strict macOS + Win11 parity)

| Milestone | Scope | Status |
|---|---|---|
| **v0.1.1 – v0.2.0 (Blood baseline)** | Daemon + IPC v1, ABI v2, macOS Metal & Win11 DirectComposition/D3D11/MediaEngine, 0px Bauhaus UI, initial FX post-pass, 2D scenes, hardened WebView, open catalog | Archived (`v1.0.0-blood-rc1`) |
| **v1.0.0 GA (`ADR-0006b`, `ADR-0008`)** | Full rewrite to single Cargo workspace (`bp-core`, `bp-catalog`, `bp-importers`, `bp-host`, `bp-ui`, `bp-app`), `naga` WGSL -> MSL/HLSL, `clay.h` 0px UI, ABI v3, ISF/Shadertoy/palette importers | Shipped |
| **v1.1.0 (`ADR-0009`)** | Catalog v2 compressed LZ4 shards, 187-concept bilingual RU/EN precision search, virtualized Library, Wallhaven session worker | Shipped |
| **v2.0.0 – v2.2.x (`ADR-0010`, `ADR-0011`)** | Full-res HiDPI Studio (`render_scale = 1.0`), 95 curated shaders, infinite Wallhaven + API key, extra discovery connectors, Living Photo Tier-1 & Tier-2 depth engine, community video pipeline | Shipped |
| **v2.3.0** | 69 modular WGSL FX (`shaders/fx/`, `fx_pack`, `fx-qa`), 256-byte `FxParams` v2, 5×2 Studio category matrix | Shipped |
| **v2.3.1 (`ADR-0012`)** | Win11 hybrid `STATIC_DIB` & 10 `/DELAYLOAD` DLLs, 69-FX GPU optimization (`D3DCompile /O1`, 0 `array<` spills, `58.2+ FPS` `@ 2880×1800`), 7 Library tabs (`POLY` removed), global `ContentPurity` + instant purge, Studio/Displays polish (`LAUNCH AT LOGIN`, `384 KiB` Clay arena) | Shipped |
| **v2.3.2** | Win11 `24H2/26H2` raised `Progman` static WARP DirectComposition presenter (`bp_win_static_dcomp.c`: 100% DWM-visible static images & static FX, `0.20 MiB` WSPriv, `igc64=False`), 1-click rapid FX switching (`preview_pending` + coalescing DXBC/Metal compile queues + locked wake), calm Command Blade `SAVING` indicator, transparent `GALLERY`/`WEBB/ESO` tabs + bulletproof astrophotography filter (`space_feeds` v2), collapsible Studio left `SAVED` drawer, legacy `X4000` fix | **Active (`2.3.2`)** |

## Model Routing Matrix (Mirrors `AGENTS.md`)

| Model | Owned Areas | Operational Rules |
|---|---|---|
| **Gemini Neon** (`gemini-4-neon`, `high`/`xhigh`) | Root/Mega-Branch orchestration, `host/native/bp_host.h`, `crates/bp-host`, `docs/adr/*`, `docs/DESIGN.md`, architecture/security/G7 visual reviews | Architectural forks, ABI v3 changes, release sign-off, StepFun peak-hour heavy fallback. |
| **GPT-6.3 Astra** (`codex/gpt-6.3-astra`, `high`/`xhigh`) | Architecture Council, search/catalog connectors, hard systems debugging & cross-verification | Keep scope strictly inside assigned branch ownership. |
| **Gemini Carbon** (`antigravity/gemini-4-carbon`, `high`) | Architecture Council, systems/GPU/UX design & heavy implementation fallback | Cross-platform GPU/UI design and architecture councils. |
| **Claude Opus** (`claudeAgent`, when enabled) | Architecture Council & high-level adversarial design reviews | Optional council seat when provider is enabled. |
| **Gemini Helium** (`gemini-helium`, `high`/`xhigh`) | `crates/bp-ui` (`clay.h` views, 5 themes, `gui_motion`, virtualized Library), WGSL shaders, tests, docs/wiki sync, peak-hour surge | Always verify GUI visually against `docs/DESIGN.md`. |
| **Mistral 5 Flash** (`acpRegistry_mistral_vibe/mistral-5-0-flash`, `high`/`max`) | **Primary G6 Security / C / Win32 / ABI / Privacy Auditor**, `crates/bp-importers`, WGSL shaders, docs, fast peak-hour surge | Mandatory `max` audit on all native C/Win32 PRs. |
| **DeepSeek V4.1 Flash** (`stepfun-plan/deepseek-v4.1-flash`) | `crates/bp-core`, `crates/bp-catalog`, unit/golden tests, **primary G6 integration & parser reviewer** | Keep chunks `<= 250k` tokens. **OFF-PEAK ONLY** (check `TZ=Asia/Shanghai date "+%u %H:%M"`). |
| **Step 5** (`stepfun-plan/step-5`) | `host/native/macos/*`, `host/native/windows/*`, `host/native/ui/*`, `scripts/*`, `.github/workflows/*`, Predator Win11 builds & runtime QA | **OFF-PEAK ONLY (2× credits during peak)**: Mon–Fri `09:00–12:00` & `14:00–18:00` CST (`04:00–07:00` & `09:00–13:00` MSK). Every C/Win32 branch requires Mistral 5 Flash `max` G6 audit + live target-OS build. |

**Universal concurrency rule**: **1 agent = 1 `git worktree`** (so parallel Cargo builds run concurrently with zero lock conflicts), author != reviewer, and Rastra is licensed under standard **MIT** (`LICENSE`). Keep commit messages free of `Co-Authored-By` AI vendor trailers.

## GitHub Repository & Release Architecture

- **Branching**: trunk-based; `main` protected (requires G0–G4 + review). Short branches: `feat/<area>-<slug>`, `fix/<id>`. Conventional Commits in English.
- **Workflows**:
  - `.github/workflows/ci.yml`: 3 Cargo-based jobs — `native-hygiene` (C/ObjC LOC/style & manifest checks), `macos-arm64` (G0–G3 release build, `cargo test`, `cargo clippy -D warnings`, Metal/CPU `smoke-render`, headless GUI PNG), and `windows-2025` (G0–G2 + G4 release build, `scripts/windows-smoke.ps1`, PerMonitorV2 manifest check, headless D3D11 GUI PNG).
  - `.github/workflows/release.yml`: triggered on `push.tags: ['v*']` and `workflow_dispatch`; runs 3 jobs — `version` (validates tag/semver), `verified-artifacts` (reuses `ci.yml` to build & verify macOS arm64 + Windows x64 packages), and `release` (`ubuntu-latest`, assembles & verifies unified `SHA256SUMS.txt`, publishes GitHub Release with unsigned quarantine/SmartScreen guidance).
- **Distribution channels**: GitHub Releases, Homebrew Cask (`packaging/homebrew/rastra.rb`), WinGet 1.6.0 (`packaging/winget/`), Scoop (`packaging/scoop/rastra.json`). Open distribution only — no Mac App Store and no paid code-signing certificates.
- **Wiki hosting**: lives inside `docs/wiki/` versioned with code.
