# ADR-0004: Product Vision, MITNC-1.0 License, ASCII Magic-Style GPU Effects, and Open Distribution

> **License Note**: Superseded on license by MIT commit `8c01708` (active license is MIT in `LICENSE`).

- **Status**: Accepted (2026-12-23)
- **Deciders**: Azim Sukhanov (Project Owner)

## Context

Before starting `v0.1.1` implementation and pushing the `v0.1.0` baseline, the project owner locked the license, platform scope, visual effects direction, content strategy, and distribution model.

## Decisions

1. **License & Baseline**: **MIT + NO CLAUDE License (`MITNC-1.0`)** (`LICENSE`, `SPDX-License-Identifier: LicenseRef-MITNC-1.0`, Copyright (c) 2026 Azim Sukhanov) from `the-shop/mitnc`. This is a source-available license (not OSI Open Source due to the Excluded Party clause for Anthropic, PBC and its affiliates/models/pipelines, plus TDM opt-out and flow-down). Never route Bloodpaper development or review tasks to Anthropic/Claude models; keep commit trailers free of `Co-Authored-By` vendor attribution and preserve upstream license notices on third-party dependencies. Baseline `v0.1.0` is committed on `origin/main` (`a4ee0b5`).
2. **Strict Feature Parity**: Every release targets **strict macOS + Windows 11 feature parity**. Platform-only capabilities must not silently ship ahead of the sibling OS without an explicit ADR. (Physical Windows 11 24H2+ `x64` hardware testing remains a required sign-off gate before `v0.3`/`v1.0`.)
3. **Target Architectures**: Lock **macOS 15.0+ Apple Silicon (`arm64` only, no Intel)** and **Windows 11 `22H2/24H2+` (`x86_64` only, no Windows 10, no Windows ARM64)**. Windows ARM64 is left to community forks and PRs. `MTLStorageModeShared` is permanently optimal for macOS unified memory.
4. **Effects Studio Scope (ASCII Magic-Style GPU Pipeline)**: Do **not** embed QuickJS, Wallpaper Engine `SceneScript`, or a proprietary WE 3D particle engine for `v1.0`. Retain basic `.pkg`/`.tex`/`project.json`/2D-layer compatibility and invest in Bloodpaper's own real-time GPU **Effects Studio inspired by `ascii-magic.com`**, stackable over any 4K/8K image, looping 4K video, or procedural WGSL shader:
   - Core stylization passes: ASCII character grid (glyph atlas + luminance/color ramp), Braille/LED matrix, Halftone dots / CMYK drops, Ordered Bayer (`2x2`/`4x4`/`8x8`) & blue-noise dithering, retro palette quantization (`1-bit Mono`, `Game Boy`, `CGA`, `C64`, `PICO-8`, custom), Pixel art / Cross-hatch.
   - Stackable post-processing passes: CRT curvature + scanlines, chromatic aberration, bloom, animated film grain, vignette, glitch, subtle ambient drift.
   - Unified WGSL -> MSL / HLSL SM 5.0 pipeline so every effect renders identically on macOS and Windows 11 with zero external DLLs.
5. **Open High-Quality Content Sources**: Prioritize open, permissive, ultra-high-resolution image and video sources: NASA SVS / Webb / Hubble (4K-8K Public Domain), Wikimedia Commons Featured Pictures, open/permissive Unsplash / Wallhaven / Pexels / Pixabay feeds (via curated static GitHub JSON index or user-supplied API keys), MIT/CC0 WGSL/ISF shader packs, plus user-supplied local files and local Steam Workshop `431960` folders without redistributing third-party `.pkg` assets. Exclude `CC BY-NC-SA` shaders from bundled packs.
6. **Audio Reactivity & Desktop Clicks**: **Deferred past `v1.0`** to avoid macOS TCC `ScreenCaptureKit`/CoreAudio permission prompts, Windows `WASAPI Loopback`, and `WS_EX_TRANSPARENT` click-forwarding complexity.
7. **Open Distribution Only**: Distribute exclusively via **GitHub Releases** (`DMG`/`.tar.gz`/`.zip` + `SHA256SUMS.txt`), **Homebrew Cask** (macOS), and **WinGet / Scoop** (Windows 11). No Mac App Store, no paid signing certificates ($0 spend; ad-hoc macOS signing + quarantine note in `README.md`), and open autostart (`LaunchAgent` plist / `HKCU\...\Run`).

## Consequences

- Keeps the codebase lightweight, dependency-free, and license-consistent under `MITNC-1.0`, focused on high-impact visual effects usable on any open 4K/8K artwork or video.
- GitHub displays `MITNC-1.0` as a custom (`Other`) source-available license rather than OSI-approved MIT.
- Drops QuickJS/SceneScript and audio-capture maintenance burdens from `v1.0`.
- Requires clear documentation of unsigned/ad-hoc binary installation steps (`xattr -d com.apple.quarantine` on macOS, SmartScreen prompt on Windows).
