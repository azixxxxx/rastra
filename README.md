<div align="center">

<img src="docs/showcase/hero-bauhaus.svg" width="100%" alt="Rastra v2.4.2 — Live Wallpaper Engine & Real-Time GPU Effects Studio">

<br/>

[![Release v2.4.2](https://img.shields.io/badge/RELEASE-v2.4.2-D95F43?style=flat-square&labelColor=1B1F26)](https://github.com/azixxxxx/rastra/releases/tag/v2.4.2)
[![License MIT](https://img.shields.io/badge/LICENSE-MIT-2653B8?style=flat-square&labelColor=1B1F26)](LICENSE)
[![macOS 15+ arm64](https://img.shields.io/badge/MACOS-15%2B%20ARM64%20%C2%B7%20METAL-343A43?style=flat-square&labelColor=1B1F26)](https://github.com/azixxxxx/rastra/releases/tag/v2.4.2)
[![Windows 11 x64](https://img.shields.io/badge/WIN11-22H2%2F26H2%20X64%20%C2%B7%20D3D11-343A43?style=flat-square&labelColor=1B1F26)](https://github.com/azixxxxx/rastra/releases/tag/v2.4.2)
[![Binary Size](https://img.shields.io/badge/BINARY-3.62%20MiB-857218?style=flat-square&labelColor=1B1F26)](docs/wiki/performance-and-qa.md)
[![Design System](https://img.shields.io/badge/UI-0PX%20BAUHAUS%20CLAY.H-C89B2B?style=flat-square&labelColor=1B1F26)](docs/DESIGN.md)

<br/>

**Open-source (`MIT`) live wallpaper engine and real-time GPU Effects Studio.**<br/>
Built in **Rust** (`naga` WGSL -> MSL / HLSL) + **`clay.h`** (`384 KiB` static arena, `0px` Morning-Dew Liquid Glass) + native **Metal & D3D11/DirectComposition**.<br/>
Strict feature parity across **macOS 15+ Apple Silicon (`arm64`)** and **Windows 11 `22H2/24H2+` (`x86_64`)**.

[Download `v2.4.2`](https://github.com/azixxxxx/rastra/releases/tag/v2.4.2) &nbsp;&middot;&nbsp; [Interface](#01--interface--0px-bauhaus-liquid-glass) &nbsp;&middot;&nbsp; [98 GPU FX](#02--real-time-gpu-effects-studio--95-wgsl-shaders) &nbsp;&middot;&nbsp; [Benchmarks](#03--measured-performance--stress-scorecard) &nbsp;&middot;&nbsp; [Install](#04--install--verification) &nbsp;&middot;&nbsp; [AI Council](#05--built-by--multi-model-ai-engineering-council) &nbsp;&middot;&nbsp; [Docs](docs/wiki/README.md)

</div>

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `01` &nbsp; INTERFACE &nbsp;/&nbsp; `0PX` BAUHAUS LIQUID GLASS

Zero docked sidebars. Zero rounded pills. Zero web-view chrome. The live wallpaper canvas fills the window edge-to-edge while translucent **Morning-Dew Liquid Glass** blades float over a pixel-snapped `1px` Swiss drafting grid with `+` registration marks.

<div align="center">
  <img src="docs/showcase/screen-studio-twilight.jpg" width="100%" alt="Rastra v2.4.2 Studio — Twilight Slate">
  <sub><code>STUDIO · 01 TWILIGHT SLATE</code> &nbsp;—&nbsp; Full-bleed Metal/D3D11 preview, unboxed Swiss index, collapsible <code>SAVED</code> drawer, <code>5×2</code> FX matrix with pinned <code>CLEAR</code> slot 0.</sub>
</div>

<br/>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/showcase/screen-library-celadon.jpg" width="100%" alt="Rastra v2.4.2 Library — Celadon Sage"><br/>
      <sub><code>01 / LIBRARY · CELADON SAGE</code> — 4-column virtualized masonry wall, 7 source tabs, 1-click <code>SFW|SKETCHY|NSFW</code> purity pill.</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/showcase/screen-displays-blueprint.jpg" width="100%" alt="Rastra v2.4.2 Displays — Blueprint Fog"><br/>
      <sub><code>02 / DISPLAYS · BLUEPRINT FOG</code> — Monitor topology, render scale, fullscreen/battery auto-pause, <code>LAUNCH AT LOGIN</code>, 5 themes.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/showcase/screen-studio-limestone.jpg" width="100%" alt="Rastra v2.4.2 Studio — Limestone Braun"><br/>
      <sub><code>03 / STUDIO · LIMESTONE BRAUN</code> — 1-to-1 light-theme layout invariance with WCAG AA contrast guardrails.</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/showcase/screen-library-twilight.jpg" width="100%" alt="Rastra v2.4.2 Library — Twilight Slate"><br/>
      <sub><code>04 / LIBRARY · TWILIGHT SLATE</code> — Dark architectural default with <code>GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS</code>.</sub>
    </td>
  </tr>
</table>

<br/>

<div align="center">
  <img src="docs/showcase/themes-bauhaus.svg" width="100%" alt="5 Built-in Bauhaus Architectural Themes">
  <sub>All 5 themes enforce <code>>= 7.0:1</code> primary ink, <code>>= 4.5:1</code> muted ink, and <code>>= 3.0:1</code> control contrast via <code>ensure_contrast_color</code> + optional <code>AUTO ADAPT TO WALLPAPER</code>.</sub>
</div>

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `02` &nbsp; REAL-TIME GPU EFFECTS STUDIO &amp; `95` WGSL SHADERS

Apply **98 SOTA anti-blur GPU effects** in real time over any 4K/8K image, video, 2D scene, or procedural shader — with 5-tap Catmull-Rom bicubic sampling, `1px` analytical AA, contextual retro palettes (`ORIG | 1-BIT | GB | CGA | PICO-8` + `.hex`/`.gpl`/`.pal` import), `[ A/B ]` split wipe, and `0` GPU local stack-array spills.

<div align="center">
  <img src="docs/showcase/fx-gallery-bauhaus.jpg" width="100%" alt="Rastra v2.4.2 — 8 Live Metal Renders from the 98 SOTA GPU Effects Suite">
</div>

<br/>

| Category | Representative Modes (`98` Active SOTA FX + Pinned `CLEAR`) | Pipeline Guarantee |
|---|---|---|
| **`GRID` &amp; `PRINT`** | `ASCII`, `Matrix`, `Braille`, `LED Matrix`, `Lego`, `Halftone`, `Risograph`, `CMYK Drops`, `Cyanotype`, `Woodblock`, `Mezzotint` | Bit-packed glyphs &amp; Morton Bayer8 (`0` `array<` spills) |
| **`GEO` &amp; `GLASS`** | `Iso Extrude`, `Topography`, `Hex Mosaic`, `Low Poly`, `Truchet`, `Fluted Glass`, `Prism`, `Vitrine`, `Glass Orb`, `Thin Film` | 5-tap Catmull-Rom bicubic &amp; analytical AA |
| **`LIGHT` &amp; `PAINT`** | `Edge Glow`, `Warpbloom`, `Beacon`, `Oil Paint`, `Watercolor`, `Flow Field`, `Pointillize`, `Crosshatch`, `Sketch`, `Warhol` | `fx_dark_guard` luminance safety, `0` NaN |
| **`GLITCH` &amp; `WARP`** | `Pixel Sort`, `Datamosh`, `Anaglyph 3D`, `Digital Distortion`, `Scanline`, `Waves`, `Ripple`, `Droste`, `Twirl`, `Polar` | Single-mode codegen (`~451–634 ms` Win11 cold FXC) |
| **`LIVE`** | `Living Scene` (3D depth-parallax + mist), `Water Flow`, `Particles`, `Snow`, `Rain`, `Matrix Rain` | Optional Tier-2 AI 2.5D depth maps (`depth-model`) |

<br/>

<div align="center">
  <img src="docs/showcase/shaders-strip-bauhaus.jpg" width="100%" alt="Rastra v2.4.2 — Built-in Procedural WGSL Shaders">
</div>

> **Importers (`crates/bp-importers`, `#![forbid(unsafe_code)]`)**: locally convert **ISF (`.fs`)** and **Shadertoy (`mainImage`)** shaders into validated WGSL via `naga`, or import Lospec `.hex` / GIMP `.gpl` / JASC `.pal` palettes.

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `03` &nbsp; MEASURED PERFORMANCE &amp; STRESS SCORECARD (`v2.4.2`)

Every release passes gates **`G0–G7`**: strict Rust `clippy -D warnings`, `0` MSVC `/W3` and `xcrun metal -Wall -Werror` warnings, `98/98` automated `fx-qa`, `59/59` live Win32 UI click-through suites, and multi-hour soak verification ([full QA reports](docs/wiki/performance-and-qa.md)).

| Metric | Target Budget | Measured (`v2.4.2` / Win11 4-Phase Soak) |
|---|---:|---|
| **Single Release Binary** (`rastra` / `rastra.exe`) | `<= 5.5 MiB` | **`3.62 MiB`** (`3,797,408 B`) macOS &nbsp;/&nbsp; **`4.19 MiB`** (`4,397,056 B`) Win11 |
| **Win11 Active Shader RAM** (`2880×1800` Intel Xe) | `<= 28 MiB` | **`2.73 – 3.29 MiB`** active &nbsp;/&nbsp; **`0.40 – 0.64 MiB`** occlusion auto-paused *(down from `152.7 MB`)* |
| **Win11 Static Wallpaper** (`26H2` raised `Progman`) | `0.00%` CPU/GPU | **`100%` DWM visible** (`STATIC_WARP_DCOMP`), **`0.20 – 0.84 MiB`** WSPriv, `igc64=False` |
| **GUI Closed Footprint** | `0.0 MiB` | **`0.0 MiB`** *(daemon-hosted native tray; verified over `107` open/close cycles)* |
| **Static CPU / GPU &amp; Preview SSD Writes** | `0.00%` / `0 B/s` | **`0.00%` CPU** &nbsp;/&nbsp; **`0.00%` GPU** &nbsp;/&nbsp; **`0 B/s`** SSD *(ABI v3 in-memory ring)* |
| **Occlusion Auto-Pause (Win11 `v2.4.2`)** | Instant | **Maximized (`mi.rcWork`), F11 in-place (`48–209 ms`), popup-safe**, `Win+D` desktop-safe |
| **Cold FXC Compile &amp; Warm Switch (Win11)** | `< 1 s` / `< 35 ms` | **`~451–634 ms`** cold FXC *(~20× faster than `10.6 s`)* &nbsp;/&nbsp; **`22.0 ms`** warm switch |
| **98-FX GPU Quality (`rastra fx-qa --all`)** | `98/98 PASS` | **`98/98 PASS`** on macOS Metal (`max_msl = 41,414 B`) &amp; Win11 D3D11 (`max_hlsl = 37,610 B`), `0` NaN |
| **Sustained `2880×1800` SOTA FX + 4-Phase Stress** | `0` crashes / leaks | **`120.43 min`** cumulative soak, **`57.17 FPS`** mean (`100,580` frames), `0` crashes / `0` handle leaks |
| **Workspace Tests &amp; Live UI Click-Through** | `0` failures | **`778`** macOS / **`762`** Win11 unit &amp; golden tests + **`59/59`** live Win32 UI checks |

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `04` &nbsp; INSTALL &amp; VERIFICATION

Rastra ships exclusively through open channels (`MIT`, no Mac App Store, no paid signing certificates). Download verified binaries from **[GitHub Releases `v2.4.2`](https://github.com/azixxxxx/rastra/releases/tag/v2.4.2)**.

<table>
  <tr>
    <th width="50%" align="left">macOS 15+ Apple Silicon (<code>arm64</code>)</th>
    <th width="50%" align="left">Windows 11 <code>22H2/24H2/26H2+</code> (<code>x86_64</code>)</th>
  </tr>
  <tr>
    <td valign="top">

Download `Rastra-2.4.2-macos-arm64.dmg` (or `rastra-2.4.2-macos-arm64.tar.gz`) and `SHA256SUMS.txt`:

```sh
shasum -a 256 -c SHA256SUMS.txt
```

Drag `Rastra.app` into `/Applications`, then clear quarantine on the ad-hoc signed bundle:

```sh
xattr -dr com.apple.quarantine /Applications/Rastra.app
```

Homebrew Cask manifest: [`packaging/homebrew/rastra.rb`](packaging/homebrew/rastra.rb)

</td>
    <td valign="top">

Download `rastra-2.4.2-windows-x64.zip` and `SHA256SUMS.txt`:

```powershell
Get-FileHash .\rastra-2.4.2-windows-x64.zip -Algorithm SHA256
```

Extract and launch the Studio GUI or background daemon:

```powershell
.\rastra.exe gui
.\rastra.exe autostart enable
```

Scoop &amp; WinGet 1.6.0 manifests: [`packaging/scoop/rastra.json`](packaging/scoop/rastra.json) &middot; [`packaging/winget/`](packaging/winget/)

</td>
  </tr>
</table>

> Windows ARM64 and Intel Mac are outside the maintained scope (community PRs welcome). Legacy Blood `v0.0.19` is archived on git tag `v1.0.0-blood-rc1`.

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `05` &nbsp; BUILT BY &nbsp;/&nbsp; MULTI-MODEL AI ENGINEERING COUNCIL

Rastra (`v0.1.1 -> v2.4.2`) was designed, engineered, stress-tested, and independently audited through a structured multi-model architecture (`1 agent = 1 git worktree`, strict `author != reviewer` G6 gates, zero `Co-Authored-By` trailers in code/commits):

| Model | Role &amp; Ownership Across `v0.1.1 -> v2.4.2` |
|---|---|
| **Gemini 4 Neon** | **Lead Architect &amp; Root Orchestrator** — mega-thread coordination, frozen ABI v3 (`host/native/bp_host.h`), `crates/bp-host`, `docs/adr/*`, `docs/DESIGN.md`, Win11 occlusion &amp; RAM diet (`v2.4.2`), FX GPU perf &amp; SOTA upgrades, G6/G7 security &amp; visual sign-off |
| **Gemini 4 Carbon** | **Architecture Council &amp; Systems/UX Lead** — Studio &amp; Library UX redesigns, Win11 hybrid `STATIC_DIB` / `STATIC_WARP_DCOMP` RAM diet, collapsible `SAVED` drawer, global purity UX &amp; cross-platform GPU parity |
| **Gemini Helium** | **UI Craft, Themes &amp; Shaders** — `crates/bp-ui` (`clay.h` views, 5 WCAG AA Bauhaus themes, `120Hz` springs, virtualized masonry Library), curated WGSL shaders, tests &amp; wiki documentation sync |
| **GPT-6.3 Astra** | **Architecture Council &amp; Discovery Systems** — catalog connectors (`Wallhaven`, `Webb/ESO`, `Konachan`, `AlphaCoders`), astrophotography space filter, global `ContentPurity` architecture &amp; independent release reviews |
| **Mistral 5 Flash** | **Primary Adversarial G6 Security &amp; C/Win32 Auditor (`max`)** — adversarial audits of all native C/ObjC/Win32/ABI/SSRF/privacy code, `crates/bp-importers` (`ISF` / `Shadertoy` / retro palettes) &amp; WGSL shaders |
| **DeepSeek V4.1 Flash** | **Rust Core &amp; Catalog Specialist** — `.pkg`/`.tex`/`BC1–BC3`/`.scene` parsers, Catalog v2 LZ4 shards, SOTA FX anti-blur optimization, unit/golden test suites &amp; G6 integration reviews |
| **Step 5** | **Native Host &amp; Platform QA Specialist** — `host/native/{macos,windows,ui}/*`, CI/packaging scripts, Predator Windows 11 native builds &amp; runtime/frame QA |
| **Claude Opus** | **Architecture Council &amp; Adversarial Design Reviewer** — high-level architectural council reviews &amp; adversarial design critique |

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `06` &nbsp; ARCHITECTURE, BUILD &amp; CLI REFERENCE

### Build From Source

Requires **Rust `1.88+`** (`Cargo.toml` MSRV), macOS 15+ Apple Silicon (Xcode Command Line Tools / Metal SDK) or Windows 11 `x86_64` (MSVC Build Tools + Windows 10/11 SDK):

```sh
cargo check --workspace --all-targets                    # G0: type/borrow check
cargo test --workspace                                   # G1: all unit & golden tests
cargo clippy --workspace --all-targets -- -D warnings    # G2: zero-warning lint
cargo build --release -p bp-app                          # G3/G4: single release binary
```

<details>
<summary><strong>Workspace &amp; Native Host Architecture Tree (<code>ADR-0006b .. ADR-0013</code>)</strong></summary>

```text
rastra/
├── AGENTS.md                 # Agent invariants, gates, model routing
├── HANDOFF.md                # Rolling session handoff snapshot (<= 80 lines)
├── LICENSE                   # MIT License
├── Cargo.toml                # Rust workspace manifest (v2.4.2, MSRV 1.88)
├── crates/
│   ├── bp-core/              # .pkg/.tex/scene/project parsers, naga WGSL->MSL/HLSL, 98 active FX + transitive pruner, depth engine, IPC v1
│   ├── bp-catalog/           # Catalog v1 + LZ4 v2, smart search (187 concepts), Wallhaven/Space/Anime/Alpha connectors, 32-pass URL hardening, ContentPurity, 2 GiB LRU cache
│   ├── bp-importers/         # ISF/Shadertoy -> WGSL converters, retro palette importer (#![forbid(unsafe_code)])
│   ├── bp-host/              # build.rs (cc) + safe FFI over host/native/bp_host.h (ABI v3)
│   ├── bp-ui/                # clay.h layout engine (384 KiB static arena), 120Hz springs, 5 WCAG AA Bauhaus themes
│   └── bp-app/               # Single release binary (rastra / rastra.exe)
├── shaders/
│   ├── *.wgsl                # Built-in curated WGSL shaders (95 total incl. community)
│   ├── community/*.wgsl      # 12 curated community architectural WGSL shaders
│   └── fx/                   # 69 modular WGSL FX modes (SOTA anti-blur) + tree-shaken stdlib (0 local array spills)
├── host/native/              # C23/ObjC native OS/GPU layer (70 files, <= 350 LOC/file)
│   ├── bp_host.h             # ABI v3 header (frozen)
│   ├── macos/*.m             # Metal, AVFoundation, WKWebView, NSStatusItem
│   ├── windows/*.c           # Hybrid STATIC_WARP_DCOMP + STATIC_DIB, /DELAYLOAD, bp_win_occlusion.c, D3D11 (BP_GRAPHICS_MAX_REUSE=48u), MediaFoundation, WebView2
│   └── ui/                   # clay.h presenters (bp_ui_metal.m, bp_ui_d3d11.c, bp_ui_d3d11_compiler.c)
├── docs/                     # Design system, showcase, wiki, QA/stress reports, and ADRs (0001..0013)
├── packaging/                # Homebrew Cask, WinGet 1.6.0, and Scoop manifests (2.4.2)
└── scripts/                  # Build, package, smoke, Win11 memory/FX/quality, 59/59 UI click-through & 4-phase stress harnesses
```

</details>

<details>
<summary><strong>Full CLI Commands &amp; Windows 11 QA/Stress Harnesses</strong></summary>

```sh
rastra [gui] [--headless-render <out.png> --frames N --view studio|library|displays --theme <id>]
rastra --version | help
rastra shaders                                 # List all 95 curated built-in & community shaders
rastra monitors | doctor                       # Inspect detected displays & host capabilities
rastra scan [dir]                              # Scan Steam Workshop (431960) or a custom folder
rastra catalog [--json|--verify]               # Inspect or verify curated open 4K/8K catalog
rastra cache status|gc [--quota-mib N]         # Inspect or prune catalog LRU cache
rastra import <dir|.fs|.glsl|.hex|.gpl|.pal>   # Import local wallpapers, ISF/Shadertoy shaders, or palettes
rastra depth-model install|status|remove       # Manage optional Tier-2 AI 2.5D depth model
rastra inspect <file.pkg|.tex|project.json|scene.json|dir>
rastra unpack <file.pkg> <out_dir> [--decode-tex]
rastra play <target> [--fx <mode>] [--fx-palette <pal>] [--monitor N|all] [--scale fill|fit|stretch] [--fps 30|60] [--render-scale 0.5..1.0] [--daemon]
rastra set|update-params|apply [target] [--fx <mode>] [--fx-density N] [--fx-scale X] [--fx-palette P]
rastra next | pause on|off | status | metrics | stop
rastra daemon [--foreground] [--no-restore] [--socket <path>] [--duration SEC]
rastra autostart enable|disable|status         # User-level LaunchAgent / HKCU Run
rastra smoke-render <shader-id|image|scene.json|.pkg> <out.png> [--width W] [--height H] [--time T] [--fx <mode>] [--cpu]
rastra fx-qa --all [--photo <in.png>] [--out-dir <dir>] [--json]
rastra shader-qa [--render-dir <dir>] [--json]
```

Windows 11 repeatable benchmark, UI click-through &amp; 4-phase stress soak scripts:

```powershell
.\scripts\windows-memory.ps1 -Strict -SoakCycles 10
.\scripts\windows-fx-perf.ps1 -Frames 5
.\scripts\windows-fx-quality.ps1
.\scripts\windows-ui-clickthrough.ps1 -Suite displays   # blade|library|filters|studio-saved|studio-fx|displays
.\scripts\windows-stress-phase1.ps1 -DurationMinutes 30 # phases 1..4 (120.43 min cumulative verified)
```

</details>

<img src="docs/showcase/divider-bauhaus.svg" width="100%" alt="">

## `07` &nbsp; DOCUMENTATION &amp; LICENSE

- **Design System**: [`docs/DESIGN.md`](docs/DESIGN.md)
- **Engineering Wiki**: [`docs/wiki/README.md`](docs/wiki/README.md)
- **Architecture Decision Records (`0001..0013`)**: [`docs/adr/README.md`](docs/adr/README.md)
- **QA &amp; Stress Reports**: [`docs/qa/`](docs/qa/)
- **License**: Licensed under the **[MIT License](LICENSE)** (`SPDX-License-Identifier: MIT`). Upstream dependencies retain their original licenses.
