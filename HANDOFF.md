# HANDOFF - 2026-12-23 - Baseline Locked (`v0.1.0`, MIT)

Branch: `main` | License: **MIT** (`LICENSE`, zero third-party AI vendor attribution) | Toolchain: Blood `v0.0.19`.

## Gates (current baseline)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` |
| G1 `blood test --all-errors` | PASS | `21/21` (`core` 16, `host` 2, `app` 3) |
| G2 `blood lint` | WARN | exit 1: 68 wildcard `_ =>` catches outside tests (57 single-line, 6 empty `_ => {}`) |
| G3 macOS build + GPU/GUI smoke | PASS | `./dist/bloodpaper` 3.3 MB; Metal `aurora` & `liquid_metal` OK; headless GUI 1.06 ms |
| G4 Windows 11 native | NOT RUN | Blood `--emit ir --target x86_64-pc-windows-msvc` OK (128 shards); `bp_win11.c` untested on Win11 |
| G5 Perf baseline | MEASURED | macOS arm64, `Virtual 16:9` 2560x1440 (table below) |

## Verified Baseline Measurements (macOS arm64)

| Workload | Disk / Max RSS | Peak Footprint (phys + GPU) |
|---|---|---|
| `./dist/bloodpaper` binary | 3.3 MB disk (`.blood/` dev cache 294 MB) | - |
| CLI `--version` | 8.7 MiB RSS | 2.1 MiB |
| Offscreen Metal `aurora` 640x360 | 23.4 MiB RSS | 63.5 MiB |
| Live Metal daemon `aurora` 60fps 1440p (3s) | 43.6 MiB RSS | 118.2 MiB |
| Native GUI `1080x700@2x` (12 thumbs) | 60.2 MiB RSS | 140.0 MiB (0 MB after close) |

## Locked Decisions (`docs/adr/0004-product-vision-ascii-magic-effects-and-open-sources.md`)

1. **MIT License**, clean history with zero third-party AI vendor attribution; `v0.1.0` baseline committed to `origin/main`.
2. **Strict parity**: macOS + Windows 11 feature parity on every release (real Win11 24H2+ `x64` GPU test required before `v0.3`/`v1.0` sign-off).
3. **Targets**: macOS 15.0+ `arm64` only (no Intel); Windows 11 `22H2/24H2+` `x86_64` only (no Win10, no Windows ARM64).
4. **Effects Studio (`v0.4`)**: ASCII Magic-style real-time GPU effects (ASCII, Braille/LED, Halftone/CMYK, dithering, retro palettes, CRT, chromatic aberration, bloom, grain, glitch) over any 4K/8K image, video, or shader. No `SceneScript`/QuickJS/WE 3D particles.
5. **Open ultra-HD content (`v0.5`)**: NASA SVS/Webb/Hubble, Wikimedia Featured Pictures, open/user-key Unsplash/Wallhaven/Pexels/Pixabay, MIT/CC0 WGSL/ISF packs, local Workshop folders (no redistribution, no `CC BY-NC-SA` in MIT packs).
6. **Deferred post-`v1.0`**: audio reactivity and desktop click forwarding.
7. **Open distribution only (`v0.6`)**: GitHub Releases (`SHA256SUMS.txt`), Homebrew Cask, WinGet/Scoop. No MAS, no paid signing certs, user `LaunchAgent` / `HKCU Run` autostart.

## Done This Session

- Added `LICENSE` (MIT) and `docs/adr/0004-product-vision-ascii-magic-effects-and-open-sources.md`.
- Updated `AGENTS.md`, `HANDOFF.md`, `README.md`, `docs/wiki/{README,content-sources,platforms-and-shaders,model-routing-release}.md`, and `docs/adr/0001..0003`.
- Verified zero banned vendor attribution strings across the repo.

## Prioritized Backlog (ready to start `v0.1.1`)

1. **v0.1.1 Baseline (P0)**: pin Blood `install.sh` commit + SHA-256 in `.github/workflows/ci.yml` -> fix 6 empty catches (`app/main.blood:156,185,341,411`, `app/gui.blood:507,508`) -> align `BP_OS_*` with `std.os.Os` (X3) -> interim exe-path check before `kill`/`TerminateProcess` (X1) -> fix GUI `Rescan` GPU texture leak -> add `--headless-render` PNG>0 CI smoke test.
2. **v0.2 Daemon + IPC + macOS Opt**: `core/ipc.blood` (`v:1`), `bp_mac_ipc.m` (`flock` + `0600` socket), split `bp_macos.m` (<=300L), `CAMetalDisplayLink` + `maximumDrawableCount=2` + `render_scale` + `MTLBinaryArchive`, hybrid pause (M1-M5), safe `WKWebView` JSON & pause (M6), display UUID.
3. **v0.3 Windows 11 Real (parallel with v0.2)**: `windows-2025` CI job, supervisor HWND (W1), DirectComposition + D3D11 (ADR-0002), `IMFMediaEngineEx` (W2), Fill/Fit/Stretch & all monitors (W3/W4), foreground filter (W5), `D3DCompile` HRESULT + DXBC cache (W6), `core/shader_hlsl.blood` (ADR-0003), `libraryfolders.vdf` (C4).
4. **v0.4 ASCII Magic GPU Effects Studio & 2D Scenes**: WGSL -> MSL / HLSL stackable effects pipeline, zero-copy `.pkg` (C2), `.tex` 256 MiB total cap + lazy primary mip (C1), `scene.json` from `scene.pkg` (C3), 2D layer GPU compositor.
5. **v0.5 Open Content & WebView2**: open ultra-HD sources + LRU disk cache (`cache gc`) + optional Win11 WebView2.
6. **v0.6-v1.0**: GitHub Releases / Homebrew Cask / WinGet / Scoop, autostart, 72h soak test (RSS drift `<= 5%`).

## Next Assignee (`v0.1.1`)

- `core/` (`catch` cleanup, `BP_OS_*`, zero-copy `.pkg`, `.tex` cap) -> **DeepSeek V4.1 Flash 1214** (`<= 250k` ctx, prefix `blood-v0.0.19-quirks.md`).
- `.github/workflows/ci.yml` pin & `host/native/` split/fixes -> **Step 5** (run `TZ=Asia/Shanghai date "+%u %H:%M"` first; if peak Mon-Fri 09-12 / 14-18 CST, fallback to DeepSeek or Gemini Neon `high`).
- `bp_host.h` ABI v2 + `pkg/abi` + native/security review -> **Gemini Neon** (`xhigh`).
- Active worktrees: none (single checkout).
