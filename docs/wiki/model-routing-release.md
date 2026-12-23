# Roadmap, Model Routing & Release Architecture

## Production Roadmap (`v0.1.1 -> v1.0`, strict macOS + Win11 parity)

Critical path: **Baseline commit -> Daemon + IPC -> Real Windows 11 bring-up (parallel with v0.2) -> HLSL emitter -> ASCII Magic GPU Effects Studio -> Open Ultra-HD Content Catalog -> Open Distribution**.

| Milestone | Scope | Exit Criterion | Est. |
|---|---|---|---|
| **v0.1.1 Baseline** | Pin Blood `install.sh` commit + SHA-256 in CI, fix 6 empty catches, align `BP_OS_*` (X3), interim exe-path check before `kill` (X1), fix GUI `Rescan` texture leak, CI `--headless-render` PNG > 0 check | G0, G1, G3 green; `grep 'catch { _ => {} }'` = 0 | 2-5 d |
| **v0.2 Daemon & IPC** | `core/ipc.blood` (`v:1`), `bp_mac_ipc.m` (`flock` + `0600` socket), split `bp_macos.m`, `CAMetalDisplayLink`, `maximumDrawableCount=2`, `render_scale`, `MTLBinaryArchive`, hybrid pause (M1-M5), safe `WKWebView` JSON & pause (M6), display UUID, async disk-cached thumbs | macOS v0.3 budgets met; manual hotplug & sleep/wake checklist green | 2-3 w |
| **v0.3 Windows 11 Real** *(parallel with v0.2)* | `windows-2025` CI job, supervisor HWND (W1), unified DirectComposition + D3D11 (ADR-0002), `IMFMediaEngineEx` (W2), Fill/Fit/Stretch & all monitors (W3/W4), foreground filter (W5), `D3DCompile` HRESULT + DXBC cache (W6), `core/shader_hlsl.blood` (ADR-0003), `libraryfolders.vdf` (C4) | G4 green; 10x Explorer restarts on real Win11 24H2+ `x64` without losing wallpaper | 3-5 w |
| **v0.4 ASCII Magic Effects Studio & 2D Scenes** | Stackable WGSL -> MSL / HLSL GPU effects (ASCII glyph atlas, Braille/LED, Halftone/CMYK, Bayer/blue-noise dither, retro palettes, Pixel/Cross-hatch + CRT/scanlines/chromatic aberration/bloom/grain/vignette/glitch), zero-copy `.pkg` (C2), `.tex` 256 MiB total cap + lazy primary mip (C1), `scene.json` from `scene.pkg` (C3), 2D layer GPU compositor | Identical effect presets render on macOS Metal and Windows D3D11 (`SSIM >= 0.9`) | 4-6 w |
| **v0.5 Open Content & WebView2** | Open ultra-HD catalog (NASA SVS/Webb/Hubble, Wikimedia Featured, open/user-key Unsplash/Wallhaven/Pexels/Pixabay, MIT/CC0 shader packs), LRU disk cache (`cache gc`), Windows WebView2 (deferred from v0.3) | Import smoke test per open source with license & attribution metadata preserved | 3-4 w |
| **v0.6 Open Distribution** | GitHub Releases (`DMG`/`.tar.gz`/`.zip` + `SHA256SUMS.txt`), Homebrew Cask, WinGet/Scoop, ad-hoc macOS signing + quarantine note, open autostart (`LaunchAgent` plist / `HKCU Run`), ru/en localization | Clean-profile install via open channels; strict parity across macOS & Win11 | 2-3 w |
| **v1.0** | Full budget sign-off, 72h soak test, zero open P0/P1 | RSS drift `<= 5%` over 72h; macOS + Win11 hardware checklists signed off | - |

Estimates assume Blood's experimental Windows target compiles cleanly; budget 1.5-2x buffer if compiler issues emerge.

## 4-Model Routing Matrix

| Model | Specs (Dec 2026) | Owned Areas | Operational Rules |
|---|---|---|---|
| **Gemini Neon** (`gemini-4-neon`) | Frontier reasoning (`low/medium/high/xhigh`) | `host/native/bp_host.h`, `host/host.blood`, `docs/adr/*`, architecture/security audits, Blood compiler/FFI bugs | **Mandatory reviewer** for all `.m`/`.c` native code, ABI v2, security, and release sign-off. Use `xhigh` for ADR/security. |
| **Step 5** (`stepfun-plan/step-5`) | 600B MoE (27B active), 1M ctx, multimodal (text/image/video), Terminal-Bench 4.1 44.4% | `host/native/macos/*`, `host/native/windows/*`, `scripts/*`, `.github/workflows/*`, video/frame playback QA | **Check clock first**: `TZ=Asia/Shanghai date "+%u %H:%M"`. Peak (2x credits, **NO auto-routing**): Mon-Fri `09:00-12:00` & `14:00-18:00` CST (`04:00-07:00` & `09:00-13:00` MSK). Fallback in peak: DeepSeek (C/scripts/CI) or Neon `high` (ObjC/Win32/QA). Do not start jobs that cross into peak without checkpointing `HANDOFF.md`. |
| **DeepSeek V4.1 Flash 1214** (`openkodo/deepseek-v4.1-flash-1214`) | 552B MoE (~8B read / ~16B write active), 1M ctx, cheap compressed KV cache, parallel tool calls | `core/*`, `core/shader_hlsl.blood`, catch cleanup, unit/property tests, **mandatory bug review of every PR** | Keep chunks **`<= 250k` tokens** (drift > 400k). Pin `docs/wiki/blood-v0.0.19-quirks.md` + 1 reference `.blood` file in KV-cached prefix. Never feed `.blood/` or `dist/`. |
| **Mistral 5 Flash** | 422B MoE (24.1B active), 1M ctx, multimodal (text+image), 77.2% monorepo PR first-try | `app/gui.blood` / `gui_views.blood`, WGSL shaders, Shadertoy/ISF importers, screenshot QA | **Not configured in local T3 Code yet.** Explicit fallback: GUI/visual QA/shader math -> Gemini Neon (`medium`/`high`); ISF/Shadertoy parsers -> DeepSeek V4.1 1214. |

**Universal concurrency rule**: **1 agent = 1 `git worktree`** (separate `.blood/` store), author != reviewer, and every `.m`/`.c` change requires Gemini Neon review before merge.

## GitHub Repository & Release Architecture

- **Branching**: trunk-based; `main` protected (requires G0-G3 + 1 review). Short branches: `feat/<area>-<slug>`, `fix/<id>`, `agent/<model>/BP-<area>-<nnn>`. Squash-merge, Conventional Commits in English. `release/0.x` branches only from `v0.6`.
- **Labels**: `area:{core,host-mac,host-win,gui,shader,library,docs}`, `model:{neon,step5,mistral,deepseek}`, `P0..P2`, `gate:perf`, `needs-hw:win11`.
- **Workflows**:
  - `ci.yml` (existing, tighten in `v0.1.1`): pin Blood `0.0.19` installer commit + SHA-256; macOS G0-G3 (including `--headless-render` PNG > 0 bytes); Windows x64 `--emit ir`.
  - `windows.yml` `(planned v0.3)`: `windows-2025` native build, `blood test`, WARP smoke.
  - `release.yml` `(planned v0.6)`: tag `v*` -> open-channel artifacts (`Bloodpaper-<v>-macos-arm64.dmg` ad-hoc signed, `bloodpaper-<v>-windows-x64.zip` unsigned, `SHA256SUMS.txt`) for GitHub Releases, Homebrew Cask, and WinGet/Scoop (no Mac App Store, no paid signing certs). Strip document/bundle metadata on release copies.
- **Wiki hosting**: lives inside `docs/wiki/` versioned with code (never drift into an unversioned external wiki).
