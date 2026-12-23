# Content Sources & Caching

> **Status: Locked by [ADR-0004](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md) (MITNC-1.0, open high-quality sources only).**

## Supported Open Sources

Bloodpaper aims to give users instant access to **open, permissive, ultra-high-resolution (4K-8K) imagery and looping video** to pair with Bloodpaper's real-time GPU Effects Studio:

| Source | How It Integrates | Footprint | Licensing / Technical Notes |
|---|---|---|---|
| **NASA SVS / Webb / Hubble** | Curated open JSON catalog pointing directly to official Public Domain 4K-8K images and loops | 5-150 MB per asset | Public Domain (US gov works, check individual credit notices for partner agencies). |
| **Wikimedia Commons Featured Pictures** | Curated static GitHub JSON index with direct URLs and license tags | 2-20 MB per image | CC0 / Public Domain / CC BY / CC BY-SA (preserve attribution metadata in `index.json`). |
| **Unsplash / Wallhaven / Pexels / Pixabay** | Open feeds via user-supplied API keys or curated static permissive GitHub JSON manifest (no baked secret keys in binary) | 2-100 MB per asset | Follow each source's API attribution terms; never embed private API keys in the distributed binary. |
| **Open WGSL / ISF Shader Packs** | 12 built-in shaders (`pkg/shader`) + MIT/CC0 community packs & `core/importers.blood` `(planned v0.5)` for ISF and permissive shaders | 2-10 KB per shader | **Do NOT bundle `CC BY-NC-SA` Shadertoy shaders** inside the repository; user-side local import only. |
| **User Local Files & Steam Workshop (`431960`)** | Local `.mp4`/`.mov`/`.png`/`.jpg`/`.wgsl`/`.pkg`/`.tex` + `libraryfolders.vdf` scanner (or user's own `steamcmd` login) | User-managed | Never redistribute third-party `.pkg` files. Basic 2D layers/`.tex` supported; no `SceneScript`/QuickJS. |
| **Apple Aerial (macOS local cache)** | Reference locally cached macOS 14+ `.mov` assets in `/Library/Application Support/com.apple.idleassetsd/Customer/` without copying | 0 MB extra disk | Copyrighted Apple media; local macOS reference only, never bundled or redistributed. |

## Disk LRU Cache Design `(planned v0.5)`

- **Paths**:
  - macOS: `~/Library/Caches/Bloodpaper/` (config/state in `~/Library/Application Support/Bloodpaper/`).
  - Windows: `%LOCALAPPDATA%\Bloodpaper\cache\` (config in `%APPDATA%\Bloodpaper\`).
  - Linux: `~/.cache/bloodpaper/` (config in `~/.config/bloodpaper/`).
- **Subdirectories**: `thumbs/` (256x144 PNG/JPEG, `<= 40 KiB`), `pso/` (compiled `MTLBinaryArchive` / DXBC keyed by `sh.key`), `downloads/` (content-addressed media), `index.json` (content hash, source URL, **license & attribution**, byte size, `atime`).
- **Quota & eviction**: default 2 GiB (configurable 0.5-20 GiB), evict oldest `atime` entries on write, never evict active wallpaper. Expose `bloodpaper cache gc` CLI command.
