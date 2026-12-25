# Roadmap, Model Routing & Release Architecture

## Release Milestones (`v0.1.1 -> v1.0.0-rc1`, strict macOS + Win11 parity)

| Milestone | Scope | Status |
|---|---|---|
| **v0.1.1 Hardened Foundation** | CI Blood pin + SHA-256 + headless GUI smoke, zero-warning lint, `StopOutcome` & PID path guards, GUI `Rescan` texture release, `.tex`/`.pkg` hardening, `libraryfolders.vdf`, macOS/Windows bug fixes | Shipped |
| **v0.1.2 Daemon, IPC & ABI v2 (macOS)** | `core/ipc.blood` (`v:1`), `bp_mac_ipc.m` (`flock` + `0600` socket + `LOCAL_PEERCRED`), ABI v2 (`pkg/abi`, `bp_host_caps`, `BpErr`, `display_id`), split `bp_mac_*.m` (`<= 350` LOC), `CAMetalDisplayLink`, `render_scale`, `MTLBinaryArchive`, async thumbs | Shipped |
| **v0.1.3 Real Windows 11 Engine** | `windows-2025` CI job (G4), supervisor HWND + `TaskbarCreated`, DirectComposition + D3D11, `IMFMediaEngineEx`, `Fill`/`Fit`/`Stretch` & multi-monitor, DXBC cache, `core/shader_hlsl.blood`, Named Pipe IPC | Shipped |
| **v0.1.4 Studio UI (`docs/DESIGN.md`)** | Floating `0px` Bauhaus + Morning-Dew Liquid Glass Control Center across `STUDIO`, `LIBRARY`, `DISPLAYS` with 5 built-in themes + `AUTO ADAPT` | Shipped |
| **v0.1.5 ASCII Magic GPU Effects Studio** | Stackable WGSL -> MSL / HLSL SM 5.0 FX post-pass (`ascii`, `halftone`, `bayer_dither`, `retro_quantize`, retro palettes, `crt`, `chromatic`, `grain`, A/B split) over shaders, images, and video | Shipped |
| **v0.2.0 Scenes, WebView Sandbox & Open Catalog** | WE 2D parallax scenes (`core/scene.blood`, `bp_mac_scene.m`, `bp_win_scene.c`), hardened `WKWebView` & zero-DLL Windows WebView2 (`bp_win_web.c`), curated open 4K/8K catalog (`core/catalog.blood`), `catalog`/`import` CLI | Shipped |
| **v1.0.0-rc1 Release Candidate** | Version bump to `1.0.0-rc1`, `open:shader-*-builtin` alias fix, `lib_filter_blade` high-contrast scrim, autostart (`LaunchAgent` / `HKCU Run`, L2-5A), packaging manifests (Homebrew/WinGet/Scoop, L2-5B), `.github/workflows/release.yml`, full docs sync | Active RC1 |
| **v1.0.0 GA & Post-`v1.0`** | 72h soak test (`RSS drift <= 5%`), final signed hardware QA checklists, optional pinned-SHA256 catalog downloader & LRU `cache gc`, ISF/Shadertoy local importers | Post-RC1 |

## Model Routing Matrix

| Model | Owned Areas | Operational Rules |
|---|---|---|
| **Gemini Neon** (`gemini-4-neon`) | `host/native/bp_host.h`, `host/host.blood`, `docs/adr/*`, `docs/DESIGN.md`, architecture/security/G7 visual reviews | **Mandatory reviewer** for all `.m`/`.c` native code, ABI v2, security, and release sign-off. Use `xhigh` for ADR/security. |
| **Gemini Helium** (`gemini-helium`) | `app/gui*.blood`, WGSL effects shaders, tests, docs/wiki sync, `.github/workflows/release.yml`, StepFun peak-hour surge capacity | Always verify GUI against `docs/DESIGN.md` and `docs/design/*.jpg`. |
| **DeepSeek V4.1 Flash** (`stepfun-plan/deepseek-v4.1-flash`; fallback `openkodo/deepseek-v4.1-flash-1214`) | `core/*`, `core/shader_hlsl.blood`, unit/property/golden tests, **mandatory bug review of every PR (G6)** | Keep chunks **`<= 250k` tokens**. Prefix `docs/wiki/blood-v0.0.19-quirks.md`. **StepFun plan is OFF-PEAK ONLY** (check `TZ=Asia/Shanghai date "+%u %H:%M"`). |
| **Step 5** (`stepfun-plan/step-5`) | `host/native/macos/*`, `host/native/windows/*`, `scripts/*`, `.github/workflows/*`, video/frame QA | **OFF-PEAK ONLY (2x credits during peak)**. Peak: Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK). In peak hours, route to **Gemini Neon** / **Gemini Helium**. |

**Universal concurrency rule**: **1 agent = 1 `git worktree`** (separate `.blood/` store), author != reviewer, and every `.m`/`.c` change requires Gemini Neon review before merge. Under **`MITNC-1.0`** (`LICENSE`), **Anthropic/Claude models are strictly excluded** from Bloodpaper routing and reviews.

## GitHub Repository & Release Architecture

- **Branching**: trunk-based; `main` protected (requires G0-G4 + review). Short branches: `feat/<area>-<slug>`, `fix/<id>`, `agent/<model>/BP-<area>-<nnn>`. Conventional Commits in English.
- **Workflows**:
  - `.github/workflows/ci.yml`: pinned Blood `0.0.19` installer/source archive SHA-256 verification; 4 jobs (`macos-arm64`, `windows-cross-ir`, `windows-seed-ir`, `windows-2025` with G4 WARP & headless GUI smoke).
  - `.github/workflows/release.yml`: triggered on `push.tags: ['v*']` and `workflow_dispatch` (optional `version` input); runs `macos-arm64` (`./scripts/package-macos.sh`, signature/checksum verify), `windows-x64` (`.\scripts\package-windows.ps1`, checksum + extracted `--version` verify), and `release` (`ubuntu-latest`, merges unified `SHA256SUMS.txt`, verifies via `sha256sum -c`, strips stray OS metadata, publishes GitHub Release with automatic `--prerelease` for `-rc`/`-alpha`/`-beta` tags and unsigned quarantine/SmartScreen notes).
- **Distribution channels**: GitHub Releases, Homebrew Cask (`packaging/homebrew/bloodpaper.rb`), WinGet (`packaging/winget/`), Scoop (`packaging/scoop/bloodpaper.json`). Open distribution only — no Mac App Store and no paid code-signing certificates.
- **Wiki hosting**: lives inside `docs/wiki/` versioned with code.
