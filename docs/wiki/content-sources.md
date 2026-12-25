# Content Sources & Caching

> **Status: Locked by [ADR-0004](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md) and [ADR-0007](../adr/0007-we-2d-scenes-webview-sandbox-and-open-catalog.md) (MITNC-1.0, open high-quality sources only).**

## Supported Sources (`v1.0.0-rc1`)

Bloodpaper ships with a built-in curated offline catalog (`core/catalog.blood`, 12 entries) plus local folder/Workshop scanning and direct `import <dir>` CLI support:

| Source | How It Integrates | Status | Licensing / Technical Notes |
|---|---|---|---|
| **NASA SVS / Webb / Hubble** | 5 curated entries in `core/catalog.blood` (`https://` allowlisted hosts) | Shipped (`v1.0.0-rc1`) | Public Domain / `US-PD` (US gov works; preserve partner credits). |
| **Wikimedia Commons Featured Pictures** | 5 curated entries in `core/catalog.blood` with license & attribution fields | Shipped (`v1.0.0-rc1`) | `CC0-1.0` / `CC-BY-4.0` (preserve attribution metadata). |
| **Built-in Open WGSL Shaders** | 12 built-in shaders (`pkg/shader`) + 2 catalog shader entries (`builtin://`) | Shipped (`v1.0.0-rc1`) | `MIT`. Never bundle `CC BY-NC-SA` Shadertoy shaders inside the repository. |
| **User Local Files & Steam Workshop (`431960`)** | Local `.mp4`/`.mov`/`.png`/`.jpg`/`.wgsl`/`.pkg`/`.tex`/`.json` + `libraryfolders.vdf` scanner + `bloodpaper import <dir>` | Shipped (`v1.0.0-rc1`) | Never redistribute third-party `.pkg` files. Basic 2D layers/`.tex` supported; no `SceneScript`/QuickJS. |
| **External feeds (Unsplash / Wallhaven / Pexels / Pixabay)** | Optional user-supplied API keys or static permissive manifests | `(post-v1.0)` | Follow each source's API attribution terms; never embed private API keys in the binary. |
| **ISF / Shadertoy importers (`core/importers.blood`)** | User-side local import adapters | `(post-v1.0)` | Local import only; no bundled `CC BY-NC-SA` assets. |
| **Apple Aerial (macOS local cache)** | Reference locally cached macOS 14+ `.mov` assets without copying | `(post-v1.0)` | Copyrighted Apple media; local reference only, never redistributed. |

### Strict License & Host Whitelists (`core/catalog.blood`)

- `is_license_allowed` allows only: `Public Domain`, `US-PD`, `CC0-1.0`, `CC-BY-4.0`, `MIT`, `BSD-3-Clause`, `Apache-2.0`. All `CC BY-NC-SA`, `NC`, `ND`, proprietary, unknown, or empty tags are rejected.
- `is_open_host_allowed` restricts catalog URLs to `builtin://` (no slashes/traversal) or `https://` on official NASA/STScI/ESA Hubble/Wikimedia Commons hosts (rejects control bytes, userinfo `@`, backslashes, and spaces).

## Caching

- **Shipped (`v1.0.0-rc1`)**:
  - macOS: `~/Library/Caches/Bloodpaper/thumbs/` (async GUI thumbnails), `pso/` (`MTLBinaryArchive`); config in `~/Library/Application Support/Bloodpaper/`.
  - Windows: `%LOCALAPPDATA%\Bloodpaper\thumbs\`, `shader-cache\` (DXBC); config in `%APPDATA%\Bloodpaper\`.
- **Optional downloader & LRU `cache gc` `(post-v1.0)`**: pinned SHA-256 verification for remote catalog downloads, configurable 0.5–20 GiB quota (default 2 GiB), `index.json` tracking content hash, license, attribution, size, and `atime`.
