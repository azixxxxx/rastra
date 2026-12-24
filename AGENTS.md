# Bloodpaper Agent Guide

Cross-platform live wallpaper engine written in **Blood `v0.0.19`** (`anomalyco/blood`), licensed under **MITNC-1.0** (`LICENSE`, `LicenseRef-MITNC-1.0`).
Strict feature parity across **macOS 15+ Apple Silicon (`arm64` only)** and **Windows 11 `22H2/24H2+` (`x86_64` only; no Windows ARM64)**.
Core direction (`ADR-0004`): real-time **ASCII Magic-style GPU Effects Studio** over open 4K/8K images, videos, and shaders, plus basic Wallpaper Engine `.pkg`/`.tex`/2D-layer compatibility.
Current baseline, gate numbers, and active milestone live ONLY in `HANDOFF.md` (keep `AGENTS.md` stable for KV-cache reuse).

## Read Order (Stable-First -> Volatile-Last for KV Cache)

1. `AGENTS.md` (stable invariants & routing)
2. `docs/wiki/blood-v0.0.19-quirks.md` (stable Blood cheat sheet; pin early in prefix)
3. `docs/wiki/architecture.md` (stable package/process map)
4. 1-2 task-specific pages from `docs/wiki/` + `docs/DESIGN.md` (for GUI/Effects/QA) + relevant `docs/adr/`
5. `HANDOFF.md` **LAST** (volatile milestone state; never read before stable docs)

## Hard Invariants

- **License & model boundary**: **MITNC-1.0** (`LICENSE`, `LicenseRef-MITNC-1.0`, source-available with Anthropic/Claude exclusion). Do **not** route Bloodpaper tasks, reviews, or prompts to Anthropic/Claude models; no `Co-Authored-By` trailers or third-party AI vendor authorship attribution in commits/code. Exclude `CC BY-NC-SA` assets from bundled packs and preserve upstream dependency license notices.
- **Distribution & scope**: open channels only (GitHub Releases, Homebrew Cask, WinGet/Scoop; no Mac App Store, no paid signing certs). No `SceneScript`/QuickJS, no Windows ARM64, no audio-capture/desktop-click forwarding in `v1.0`.
- **Toolchain**: pinned to Blood `0.0.19` (`workspace.blood`). Never edit `.blood/` or `dist/`.
- **Packages & binary**: keep 3 packages (`core`, `host`, `app`) and a single binary (`bloodpaper` with planned `daemon` subcommand). Keep split native `.m`/`.c` files `<= 300-350` LOC each.
- **FFI boundary**: C/ObjC lives ONLY in `host/native/`. ABI changes to `host/native/bp_host.h` require an ADR in `docs/adr/` and **Gemini Neon** review (`pkg/abi` layout check).
- **Untrusted inputs**: `.pkg`, `.tex`, `project.json`, `scene.json`, and Web props are parsed ONLY in `core/` with strict memory budgets (planned: 256 MiB total `.tex` cap, zero-copy `.pkg`, safe JSON escaping for `WKWebView`).
- **Dependencies**: no new external C/ObjC/DLL libraries without an ADR. Pin Blood installer by commit/tag + SHA-256 in CI (never `HEAD`).
- **Error handling**: no empty `catch { _ => {} }`. Every `catch` must map to a typed error or log explicitly.
- **Parallel agents & Blood store lock**: `.blood/store-main` uses exclusive locks during check/test/build. Enforce **1 agent = 1 `git worktree`** (separate `.blood/`), or serialize every `blood` command strictly one at a time.
- **Daemon hygiene**: any live daemon invocation in tests MUST pass `--duration N`. Verify `pgrep -fl bloodpaper` returns empty afterwards.
- **Context & KV-cache hygiene**: read stable docs before volatile `HANDOFF.md`; never read `.blood/` or `dist/` (use `blood map --sig` / `blood show`); filter verbose outputs (`blood lint`, logs) instead of dumping full stdout.
- **No unasked commits/pushes**: leave changes uncommitted unless the user explicitly asks to commit or push.

## Commands

```sh
export PATH="$HOME/.blood/bin:$PATH"
blood check --all-errors                                    # G0: type/ownership/effect check
blood test --all-errors                                     # G1: all workspace unit tests
blood lint                                                  # G2: static lint (warn/exit 1 until catch cleanup)
./scripts/build-macos.sh                                    # G3: build ./dist/bloodpaper (arm64)
./dist/bloodpaper smoke-render aurora /tmp/a.png --width 640 --height 360 --time 2.5
./dist/bloodpaper smoke-render aurora /tmp/c.png --width 320 --height 180 --time 2.0 --cpu
./dist/bloodpaper gui --headless-render /tmp/gui.png --frames 15
blood build bloodpaper.app.main --emit ir --target x86_64-pc-windows-msvc -o /tmp/bp_win_ir
```

## Gates (full details: `docs/wiki/performance-and-qa.md`)

| Gate | Requirement | Applies To |
|---|---|---|
| G0 | `blood check --all-errors` green | Every PR |
| G1 | `blood test --all-errors` green | Every PR |
| G2 | `blood lint` (0 `empty_catch_swallow` from v0.1.1; 0 `silent_catch` from v0.3) | Every PR (enforced from v0.1.1) |
| G3 | `scripts/build-macos.sh` + Metal GPU & CPU `smoke-render` + headless GUI PNG > 0 bytes | `host/`, `app/` PRs |
| G4 | `windows-2025` native build + `blood test` + WARP smoke (planned v0.3) | `host/native/windows/` PRs |
| G5 | Perf budgets check (steady RSS, peak footprint, GPU ms, CPU %, binary size) | `gate:perf` & releases |
| G6 | Review: **DeepSeek V4.1 1214** (all PRs) + **Gemini Neon** (all `.m`/`.c`, ABI, security, ADR) | Every PR (author != reviewer) |
| G7 | Visual QA of PNG/video captures (no tearing, black frames, clipping, wrong aspect) | GUI & renderer PRs |

## Model Routing & Ownership

| Model | Owns | Escalation / Constraints |
|---|---|---|
| **Gemini Neon** (`gemini-4-neon`, `high`/`xhigh`) | Root/Milestone orchestration, `host/native/bp_host.h`, `host/host.blood`, `docs/adr/*`, `docs/DESIGN.md`, architecture/security/G7 visual reviews | Architectural forks, Blood compiler/FFI bugs, ABI changes, release sign-off, StepFun peak-hour heavy fallback. |
| **Gemini Helium** (`gemini-helium`, `medium`/`high`) | Fast Tier-2/3 workers: `app/gui*.blood` (`pkg/ui` views/themes), WGSL effects shaders, tests, docs/wiki sync, StepFun peak-hour surge capacity | Always verify against `docs/DESIGN.md` and `docs/design/*.jpg`. |
| **DeepSeek V4.1 Flash** (`stepfun-plan/deepseek-v4.1-flash`; fallback `openkodo/deepseek-v4.1-flash-1214` when OpenKodo quota available) | `core/*` (formats, IPC schema, `shader_hlsl.blood`, WGSL/ASCII/Halftone/Dither passes), unit/property/golden tests, **all PR bug reviews (G6)** | Keep chunks **`<= 250k` tokens** (hard ceiling 400k). Prefix `docs/wiki/blood-v0.0.19-quirks.md` + 1 reference `.blood` file. Never pass `.blood/` or `dist/`. **StepFun plan (`stepfun-plan/*`) is OFF-PEAK ONLY** (check `TZ=Asia/Shanghai date "+%u %H:%M"`). |
| **Step 5** (`stepfun-plan/step-5`) | `host/native/macos/*`, `host/native/windows/*` (DirectComposition, `IMFMediaEngineEx`, Named Pipe IPC), `scripts/*`, `.github/workflows/*`, video/frame QA | **OFF-PEAK ONLY (2x credits during peak)**. Run `TZ=Asia/Shanghai date "+%u %H:%M"` before every auto-selection. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK). In peak hours, route to **Gemini Neon** / **Gemini Helium** (or `openkodo/deepseek-v4.1-flash-1214` once available). |
| **Excluded models** | — | Never route to Anthropic/Claude (`MITNC-1.0`) or Codex/Astra (no active token budget). |

## Escalation Rules

Escalate immediately to **Gemini Neon** for: any `bp_host.h` / ABI v2 edit; Blood effects/ownership error unresolved after 2 attempts; untrusted parser, IPC ACL, or `WKWebView` security changes; perf budget regression > 10%; reviewer disagreement. Escalate to the **user** for licensing, legal/ToS, spend, scope, or destructive git decisions.

## Branching & Handoff Protocol

- Trunk-based: `main` protected; branches `feat/<area>-<slug>`, `fix/<id>`, `agent/<model>/BP-<area>-<nnn>`. Conventional Commits in English.
- Before ending any session, overwrite `HANDOFF.md` (`<= 80` lines) with exact gate outputs, measured facts, blockers, active worktrees, and next assignee (including StepFun peak-hour status). Do not leave stale history in `HANDOFF.md`; git log holds history.
