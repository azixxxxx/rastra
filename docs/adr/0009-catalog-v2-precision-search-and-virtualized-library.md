# ADR-0009: Rastra v1.1.0 — 10k Catalog v2, Precision Smart Search, Wallhaven Live Connector & Virtualized Library

> **License Note**: Superseded on license by MIT commit `8c01708` (active license is MIT in `LICENSE`).

- **Status**: Accepted (`2026-12-26`, reviewed by Gemini Neon + GPT-6.3 Astra Architecture Council)
- **Baseline**: `main` @ `52b93f5` (`v1.0.0` GA, `355` macOS / `347` Win11 tests, `rastra` `2.33 MiB` / `rastra.exe` `2.60 MiB`)
- **License**: `LicenseRef-MITNC-1.0` (strictly excluding Anthropic/Claude; zero `CC BY-NC-SA`/`CC-BY-SA` in bundled or curated packs)

## Context

`v1.0.0` shipped 88 built-in items (`28` live WGSL shaders + `60` verified 4K/8K images in `catalog/v1/index.json`, `83,473 B` embedded via `include_str!`). Users need:
1. **5,000–10,000+ high-quality curated wallpapers** across **`1080p`**, **`2K` (`2560x1440`/`2560x1600`)**, and **`4K+`**, with explicit **`16:9`**, **`16:10`**, and **`21:9`** aspect-ratio support, while keeping the single release binary **`<= 5.5 MiB`**.
2. **Precision Smart Search (RU + EN, zero garbage)**: searching `"гоку"` MUST return ONLY verified Goku wallpapers (never `Goku Black`, `Goku Jr.`, landscapes, or museum art); searching `"аниме"` MUST return ONLY verified Anime wallpapers; missing evidence MUST yield an honest empty state (`NO EXACT MATCHES`) rather than unrelated fallback padding.
3. **Virtualized `clay.h` Library** supporting `10,000+` items inside the fixed `252 KiB` Clay arena and byte-budgeted 127-slot LRU GPU thumbnail cache, plus optional zero-readback macOS Studio preview to reduce Studio GUI CPU (`18.4% -> < 4%`).

## Decisions

### 1. Two-Tier Catalog (`rastra.catalog.v1` Offline + `rastra.catalog.v2` Compressed External)
- **Built-in v1 (`catalog/v1/index.json`, `83 KB`, 60 items)**: kept unchanged as zero-network first-launch fallback. Existing v1 schema caps (`5,000` entries, `4 MiB`, `>= 3840x2160`) remain intact for backward compatibility.
- **External v2 (`catalog/v2/`)**: delivered via GitHub Raw / Releases into `DiskCache` with atomic update & rollback (last-known-good v2 -> built-in v1):
  - `manifest.json`: `schema: "rastra.catalog.v2"`, `revision` (monotonic rollback protection), `entry_count` (cap `10,000`), `index_lz4_sha256`, `index_lz4_bytes` (cap `2 MiB`), `index_raw_bytes` (cap `8 MiB`), `details_shards[]` (each with `sha256` & size cap), and release-pinned integrity signature/digest.
  - `index.lz4`: compact binary/tabled index compressed via `lz4_flex` (string interning tables, tag IDs, width/height, aspect bucket, color/luma, source/license code, shard ref — targeting `<= 1.5 MiB` compressed for `10,000` items, zero embedded Base64 JPEGs).
  - `details-<shard>.lz4`: lazily loaded master/thumbnail URLs, full attribution, license URL, and master SHA-256.
- **Resolution & Aspect Filters**:
  - `1080p+`: `width >= 1920 && height >= 1080`
  - `2K+`: `width >= 2560 && height >= 1440` (also matches `2560x1600` 16:10)
  - `4K+`: `width >= 3840 && height >= 2160`
  - Aspect ratios verified from actual dimensions: `16:9` (`1.778 ± 1%`), `16:10` (`1.600 ± 1%`), `21:9` (`2.370 ± 3%`, covering `2560x1080` and `3440x1440`).
- **Curator v2 Pipeline (`scripts/curate-catalog.py --v2`)**:
  - Sources: Wikimedia Commons Featured/Quality/Valued Images, The Met Open Access, Art Institute of Chicago, Cleveland Museum / Smithsonian CC0, NASA/ESA (per-work license verification — never blindly assign `US-PD` to third-party NASA assets; preserve ESA `CC-BY-4.0` attribution). Apple Aerials stay local-only (`aerials.rs`).
  - Fast pre-filter: license check, orientation (`w > h`), dimensions (`>= 1920x1080`), 480px thumbnail sharpness/text-scan filter, bucketed/BK-tree perceptual `dHash` dedup (`Hamming <= 6`, avoiding `O(N^2)` 50M comparisons), then master verification and reproducible curation report.
- **DiskCache Metadata & Unverified Resource Policy (`crates/bp-catalog/src/cache.rs`)**:
  - Extend `DiskCache` beyond `CachePut` (which requires pre-known SHA-256 and only `image`/`video`) with dedicated bounded buckets for `manifest`, `search_response` (15m TTL), `tag_proof` (24h TTL), and `thumbnail` (480px compressed files; SHA-256 computed post-bounded-download, origin tracked separately, single-owner batched metadata persistence).

### 2. Wallhaven Live Search Connector (`crates/bp-catalog/src/connectors/wallhaven.rs`)
- Live on-demand search ONLY (`https://wallhaven.cc/api/v1/search`, `/api/v1/w/{id}`, `/api/v1/tag/{id}`); **NEVER** scrape or bundle Wallhaven items into `catalog/v2`.
- Explicit user opt-in / source badge: `Unverified Community Source`.
- Verified live API facts (`2026-12-26`): `/api/v1/search` returns 24 items/page **without `tags` or `title` fields**; exact tag search `q=id:<tagId>` returns `meta.query = { id, tag }` (e.g., `id:17286` = `Son Goku` [522 results], `id:1` = `anime` [37,677 results]).
- Strict polite rate limiter shared across `/search`, `/w`, `/tag`: `>= 1500 ms` spacing, `<= 45 req/min` rolling ceiling, `350 ms` UI debounce, request deduplication & stale cancellation, honor `Retry-After` on `429`, disable authenticated mode cleanly on `401` without retry storms.
- `purity=100` (SFW) by default; `Sketchy`/`NSFW` require explicit opt-in + user `X-API-Key` header (NEVER in query string, logs, or cache keys; NEVER sent to CDN thumbnail/master hosts).

### 3. Additive Native HTTP ABI (`bp_host_http_download_ex`, ABI v3.1)
- Existing `bp_host_http_download` ignores custom request headers and loses HTTP status codes (`401`/`429`) and `Retry-After`.
- Add an **additive** C FFI function in `host/native/bp_host.h` (keeping `bp_host_http_download` 100% backward-compatible):
  ```c
  typedef struct BpHttpHeader {
      const char *name;
      const char *value;
  } BpHttpHeader;

  typedef struct BpHttpResult {
      int32_t  err_code;
      uint16_t http_status;
      uint32_t retry_after_sec;
      uint64_t bytes_written;
      char     sha256_hex[65];
  } BpHttpResult;

  int32_t bp_host_http_download_ex(
      const char *url,
      const char *dest_path,
      uint64_t max_bytes,
      uint32_t timeout_ms,
      const char *expected_sha256,
      const BpHttpHeader *headers,
      uint32_t header_count,
      BpHttpResult *out_result
  );
  ```
- **Security invariants**: strict header allowlist (`Accept`, `User-Agent`, `AIC-User-Agent`, `X-API-Key`), `X-API-Key` permitted ONLY for exact host `wallhaven.cc` over HTTPS (rejected on any other host / CDN), redirect policy remains `NEVER` (anti-SSRF), zero secret logging, every `.c`/`.m` file stays `<= 350` LOC.

### 4. Precision Smart Search Engine (`crates/bp-catalog/src/search.rs`)
- **Core Rule: Admission != Ranking.** Ranking NEVER compensates for a missing required entity, tag, or hard filter.
- **Pipeline**:
  1. Unicode lowercase + `ё -> е` normalization, preserving aspect (`16:9`, `16:10`, `21:9`) and resolution (`1080p`, `2k`/`2к`, `4k`/`4к`) tokens.
  2. Extract hard constraints: resolution (`1080p+`/`2K+`/`4K+`), aspect (`16:9`/`16:10`/`21:9`), luma (`тёмные`/`dark`, `светлые`/`light`), color hex/name, content kind (`шейдер`/`shader`, `видео`/`video`, `сцена`/`scene`), category (`аниме`/`anime`).
  3. Static sorted Rust dictionary (`150+` RU/EN wallpaper concepts with explicit word forms & longest-match priority) + verified entity table (`гоку`/`goku`/`son goku` -> `Son Goku` + Wallhaven `id:17286`; `аниме`/`anime` -> `anime` + `id:1`; plus Naruto, Berserk, Gojo, Luffy, Sasuke, Ichigo, Miku, Evangelion, Zelda, etc.; never fabricate unverified numeric tag IDs).
  4. Deterministic Cyrillic -> Latin transliteration for unknown entity tokens; every unrecognized meaningful token remains **mandatory**.
- **Zero-Garbage Precision Gates**:
  - Single known entity (`гоку`): local catalog requires verified entity tag; Wallhaven queries `q=id:17286` and verifies `meta.query.id == 17286`.
  - Pure category (`аниме`): Wallhaven enforces `categories=010&q=id:1` and verifies each returned item's `category == "anime"`.
  - Multi-tag or unknown entity (`гоку аниме`, unknown character): query most specific anchor first, then progressively verify visible cards via `/api/v1/w/{id}` (cached 24h) before admitting; reject false partial matches (`Goku Black`, `Goku Jr.`, generic `Dragon Ball` without `Son Goku`).
  - Empty verified result -> `NO EXACT MATCHES` (if Wallhaven is disabled, show inline action to enable it; NEVER pad with unrelated wallpapers).

### 5. Virtualized `clay.h` Library, Async Thumbnails & Optional Zero-Readback Studio
- **Virtualization**: compute 4-column masonry layout with cumulative Y offsets once per query/resize; binary-search visible range per column to build a single `VisibleWindow` (`24–32` cards) shared by render, hover, hit-test, and thumbnail scheduling. Address cards by stable `AssetId`. Keep fixed `252 KiB` Clay arena and command caps (`<= 256` elements, `<= 512` raw cmds, `<= 2048` final cmds).
- **Async Thumbnail Worker**: priority queue driven by `VisibleWindow` -> `DiskCache`/HTTPS -> `bp_host_decode_scaled_rgba` -> bounded RGBA channel (max 2 ready frames) -> UI thread upload. Slot `1` = Studio hero; slots `2..=128` = LRU pool governed by an explicit **GPU byte budget** (default `<= 24 MiB`, ~48 resident `384x216` RGBA thumbs; visible cards pinned; stale loads dropped via `generation` + `AssetId`).
- **Filter Blade UI (`docs/DESIGN.md` faithful)**: keep single 40px bottom floating blade (`24px` inset, 0px corners, `+` ticks):
  `ALL | CURATED | WALLHAVEN | SHADERS | FILTERS | SEARCH | + IMPORT`
  Clicking `FILTERS` opens a compact floating frosted glass popover above the blade for `1080p / 2K / 4K`, `16:9 / 16:10 / 21:9`, content kind (`VIDEO / IMAGES / SCENES`), and Wallhaven category/purity toggle.
- **macOS Zero-Readback Studio Preview (Optional / Non-Blocking)**: isolated new file `host/native/ui/bp_ui_metal_preview.m` (`<= 350` LOC) rendering Studio WGSL/MSL directly into a private Metal texture bound to slot `1` on the UI queue, with throttled 8x8 luma reduction; keep RGBA path for headless/Windows/fallback.

## Parallel Mega-Thread Ownership (Zero File Conflicts)

All 4 worktree branches fork from this committed `ADR-0009` base on `origin/main`. Shared files (`Cargo.toml`, `Cargo.lock`, `crates/bp-catalog/src/lib.rs`, `crates/bp-catalog/src/connectors/mod.rs`, `AGENTS.md`, `HANDOFF.md`) are owned exclusively by the Integration Lead (`Gemini Neon`).

| Branch | Lead Model | Exclusive Ownership |
|---|---|---|
| `feat/v110-catalog-v2` | **DeepSeek V4.1 Flash** (`high`) | `crates/bp-catalog/src/{index.rs,index_v2.rs,cache.rs,fetcher.rs,url.rs}`, `scripts/curate-catalog.py`, `catalog/v2/**`, `docs/wiki/content-sources.md` |
| `feat/v110-precision-search` | **GPT-6.3 Astra** (`high`) | `crates/bp-catalog/src/search.rs`, `crates/bp-catalog/src/search/**`, `crates/bp-catalog/src/connectors/{wallhaven.rs,byok.rs}`, search fixtures & tests |
| `feat/v110-library` | **Gemini Helium** (`xhigh`) | `crates/bp-ui/src/{state.rs,views.rs,clay.rs,motion.rs,virtual_grid.rs}`, `crates/bp-app/src/gui.rs`, `crates/bp-app/src/gui/**`, UI tests & G7 renders |
| `feat/v110-native-transport-preview` | **Step 5** (`high`) | `host/native/bp_host.h`, `host/native/macos/bp_mac_http.m`, `host/native/windows/bp_win_http.c`, `host/native/ui/bp_ui_metal_preview.m`, `crates/bp-host/**`, `crates/bp-ui/src/{ffi.rs,lib.rs}`, `crates/bp-ui/build.rs`, native + Predator Win11 QA |

**Mandatory Independent G6 Cross-Reviews**:
- `feat/v110-native-transport-preview` (Step 5) -> **Mistral 5 Flash (`max`)** (C/Win32/SSRF/header security) + **Gemini Neon** (ABI).
- `feat/v110-catalog-v2` (DeepSeek) -> **Mistral 5 Flash (`max`)** (security/licensing/privacy).
- `feat/v110-precision-search` (Astra 6.3) -> **DeepSeek V4.1 Flash (`high`)** (edge-case/parser/negative-test audit).
- `feat/v110-library` (Helium) -> **DeepSeek V4.1 Flash (`high`)** + **Gemini Neon** (G7 visual QA).
