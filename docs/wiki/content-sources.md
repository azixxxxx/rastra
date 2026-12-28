# Content Sources, Catalog v1/v2 & Caching (`v2.4.1`)

> **Status: `v2.4.1` specification (locked by [ADR-0004](../adr/0004-product-vision-ascii-magic-effects-and-open-sources.md), [ADR-0006b](../adr/0006-rust-core-clay-ui-and-extreme-optimization.md), [ADR-0007](../adr/0007-we-2d-scenes-webview-sandbox-and-open-catalog.md), [ADR-0009](../adr/0009-catalog-v2-precision-search-and-virtualized-library.md), [ADR-0011](../adr/0011-rastra-v21-fullres-wallhaven-adaptive-matrix-and-dual-living-photo.md), [ADR-0012](../adr/0012-rastra-v231-hybrid-static-dib-fx-perf-and-library-hygiene.md), and [ADR-0013](../adr/0013-win11-30mt-hardening-sota-98fx-and-2h-stress.md)). License: MIT.**

Rastra separates its built-in verified 4K/8K catalog (`catalog/v1/index.json` + LZ4 `catalog/v2/`) from optional local scanners and user-controlled community feeds. No copyrighted third-party packs, proprietary API keys, or restrictive-license assets ship inside the repository or release binaries.

## 1. Source Matrix (`v2.4.1`)

| Source | Integration & Access | Default State | License / Policy |
|---|---|---|---|
| **NASA SVS / JWST / ESA Hubble** | Built-in catalog via NASA Image and Video Library API (`images-api.nasa.gov`, `images-assets.nasa.gov`) plus SVS / STScI / ESA Hubble hosts; 4K/8K stills + 4K MP4 | Enabled (built-in) | `US-PD` / `Public Domain` (preserve partner credits). |
| **Art Institute of Chicago (AIC) IIIF** | Keyless IIIF image API (`api.artic.edu` / `www.artic.edu`) with required `AIC-User-Agent` header | Enabled (built-in) | `CC0-1.0` public domain works only; included only when true master passes `>= 3840x2160`. |
| **The Met Open Access** | Keyless object endpoint (`collectionapi.metmuseum.org/public/collection/v1/objects/<id>`); requires `isPublicDomain == true` | Enabled (built-in) | `CC0-1.0` (`images.metmuseum.org` redirects followed and verified). |
| **Wikimedia Commons** | MediaWiki API (`prop=imageinfo&iiprop=url|size|extmetadata&iiurlwidth=480`) with strict `extmetadata` license check and category curation | Enabled (built-in) | `CC0-1.0`, `Public Domain`, or `CC-BY-4.0` only; preserve author attribution. |
| **macOS Apple Aerials** | Read-only local scanner reading macOS `entries.json` and local cached video assets | Local scan only | Copyrighted Apple media; zero copying, zero redistribution. |
| **Community Open Pack Taps** | User-subscribed JSON manifests named `rastra-pack.json` validated through the same schema & whitelist | Opt-in per tap | Whitelist enforced on import; untrusted remote JSON parsed in Rust only. |
| **Steam Workshop (`431960`)** | Local `libraryfolders.vdf` scanner reading item `project.json` and `scene.json` metadata only (no asset copying) | Local scan only | Never redistribute Workshop items; `SceneScript` items are tagged `SCRIPTED/UNSUPPORTED` (no QuickJS). |
| **Pixabay (user-BYOK)** | Optional user-supplied API key stored locally by the user | Disabled by default | Excluded from built-in index; never embed API keys in binaries. |
| **Wallhaven** | Community discovery adapter (`WALLHAVEN` tab, infinite pagination + optional personal API key) labeled **Unverified Community Source** | Enabled by default in Library UI (governed by global `ContentPurity`) | Excluded from built-in MIT index; licenses are not guaranteed clean. |

### Excluded Sources

- **Pexels** and **Unsplash** are excluded from the default catalog and repository index per platform Terms of Service. Neither domain may appear anywhere in `catalog/v1/index.json`.
- **Pixabay** and **Wallhaven** must never appear in the built-in `catalog/v1/index.json`.

## 2. Strict License Whitelist

Every catalog entry must carry one exact tag from the allowlist:

- `Public Domain`
- `US-PD`
- `CC0-1.0`
- `CC-BY-4.0`
- `MIT`
- `BSD-3-Clause`
- `Apache-2.0`

Hard rejects: `CC-BY-SA*`, `CC BY-NC-SA*`, any `NC` (non-commercial), any `ND` (no-derivatives), proprietary, unknown, or empty license strings. All built-in entries use `https://` URLs only.

## 3. Catalog Index v1 Schema (`rastra.catalog.v1`)

Built-in index path: `catalog/v1/index.json` (hard ceiling `300 KB`).

```json
{
  "schema": "rastra.catalog.v1",
  "revision": 1,
  "generated_at": "2026-12-25T00:00:00Z",
  "signature": {
    "alg": "sha256-digest",
    "key_id": "catalog-v1",
    "value_hex": "<64 lowercase hex>"
  },
  "entries": [
    {
      "id": "met-436535-wheat-field-cypresses",
      "title": "Wheat Field with Cypresses",
      "source": "The Met Open Access",
      "collection": "Museum CC0",
      "kind": "image",
      "master_url": "https://...",
      "thumb_480_url": "https://...",
      "lqip_b64": "<base64 JPEG <= 512 chars, no data: prefix>",
      "sha256": "<64 lowercase hex of exact master_url bytes>",
      "dhash64": "<16 lowercase hex>",
      "width": 4000,
      "height": 3184,
      "luma": 0.4213,
      "license": "CC0-1.0",
      "attribution": "Vincent van Gogh, The Metropolitan Museum of Art (CC0)",
      "default_fx": "halftone"
    }
  ]
}
```

Field constraints:

- `id`: unique lowercase `[a-z0-9-]+`.
- `collection`: exactly one of `Swiss Concrete`, `Alpine Mist`, `Orbital 8K`, `Kinetic Silk`, `Museum CC0`.
- `kind`: `image`, `video`, or `shader`.
- `lqip_b64`: base64-encoded JPEG preview (no `data:` URI prefix), `<= 512` characters.
- `width`, `height`: integer pixel dimensions from the actual master decode (`width >= 3840` and `height >= 2160` for `image` and `video`).
- `luma`: mean relative luminance (`0.0..1.0`) computed from the 480px thumbnail after sRGB linearization (`0.2126*R + 0.7152*G + 0.0722*B`), rounded to 4 decimals.
- `default_fx`: one of `none`, `ascii`, `halftone`, `dither`, `crt`, `grain`, `chromatic`, `bloom`, `braille`.

### Canonical Digest Signature

Python (`scripts/curate-catalog.py`) and Rust (`crates/bp-catalog`) compute the exact same canonical SHA-256 digest:

1. Sort `entries` ascending by `id`.
2. For each entry, emit one compact JSON line (no spaces) with keys in this exact order and UTF-8 preserved (no `\uXXXX` escapes for non-ASCII characters):
   `{"id":...,"title":...,"source":...,"collection":...,"kind":...,"master_url":...,"thumb_480_url":...,"lqip_b64":...,"sha256":...,"dhash64":...,"width":<int>,"height":<int>,"luma":<4-decimal>,"license":...,"attribution":...,"default_fx":...}`
3. Format `luma` with exactly 4 fractional digits (`f"{luma:.4f}"` in Python, `format!("{:.4}", luma)` in Rust).
4. Join lines with `"\n"` with no trailing newline.
5. `value_hex` is the lowercase hex SHA-256 of the resulting UTF-8 byte sequence.

## 4. Curation Pipeline (`scripts/curate-catalog.py`)

Run with `office-py` (Python 3.12 with Pillow and NumPy):

```sh
office-py scripts/curate-catalog.py --refresh   # Fetch, verify, hash, and write catalog/v1/index.json
office-py scripts/curate-catalog.py --verify    # Offline verification (exits non-zero on any error)
```

Enforced quality and safety rules:

1. **Minimum coverage**: `>= 50` verified entries across 5 collections, with `>= 10` entries per collection (`Swiss Concrete`, `Alpine Mist`, `Orbital 8K`, `Kinetic Silk`, `Museum CC0`).
2. **Master verification**: every `master_url` and `thumb_480_url` must return HTTP `200` over `https://`. Master bytes are streamed into a temporary directory (deleted immediately after hashing) to compute exact `sha256` and decode real `(width, height)` (`>= 3840x2160`).
3. **Preview & metrics**: `thumb_480_url` produces `lqip_b64` (JPEG `<= 512` chars), 9x8 grayscale difference hash `dhash64` (16 lowercase hex chars), mean linearized sRGB `luma`, and mean OKLab chroma.
4. **Deduplication**: reject exact `sha256` duplicates and near-duplicates with `dhash64` Hamming distance `<= 6`.
5. **OKLab chroma guardrail**: accept only `0.02 <= mean_chroma <= 0.22` to keep textures balanced across dark and light UI glass themes without clipped neon or dead-flat noise.
6. **Determinism & size**: entries sorted by `id`, fixed `--generated-at` (default `2026-12-25T00:00:00Z`), final file `<= 300 KB`, zero large media committed to git.

## 5. LRU Disk Cache Policy

Downloaded masters are managed by the Rust catalog cache (`crates/bp-catalog`):

- **Locations**:
  - macOS: `~/Library/Caches/Rastra/catalog/` (content-addressed `objects/<sha256>` plus `index.json`).
  - Windows: `%LOCALAPPDATA%\Rastra\catalog\` (content-addressed `objects\<sha256>` plus `index.json`).
- **Quota**: `2 GiB` default, user-configurable from `512 MiB` to `20 GiB`.
- **Per-asset download caps**: `64 MiB` maximum for images, `256 MiB` maximum for videos.
- **Integrity & durability**: stream downloads directly into a SHA-256 hasher and a `<hash>.part` temporary file; atomically rename to final path only after HTTP completion, size cap check, and exact `sha256` match. Any mismatch deletes the `.part` file (cleanup failures are attached to the error, never swallowed) and returns a typed error.
- **Eviction & pinning**: LRU eviction based on last-access timestamp (`atime` tracked in cache metadata). Currently active wallpaper assets and user-pinned items are marked pinned and skipped during garbage collection. Metadata entries are keyed by entry id, shared objects are reference-counted by SHA-256, and a corrupt cached object is removed and re-downloaded on the next `put`.

## 6. CLI Surface (`bp-catalog`)

```sh
bp-catalog verify <index.json>
bp-catalog status --root <dir> --quota-mib <n>
bp-catalog gc --root <dir> --quota-mib <n>
```

- `verify`: validates JSON schema, license whitelist, URL host allowlist, `lqip_b64` limit, dimensions, unique ids, SHA-256 and dHash dedup invariants (Hamming `<= 6` rejected), and canonical `sha256-digest`.
- `status`: reports unique disk usage, entry count, pinned count, oldest access time, and `over_quota_mib` against `--quota-mib`.
- `gc`: evicts unpinned least-recently-used entries until disk usage is within `--quota-mib` and removes orphaned `.part` files.

## 7. Catalog v2 (`rastra.catalog.v2`, ADR-0009)

`v2.4.0` keeps `catalog/v1/index.json` (`71,956 B`, `59` items, `>= 3840x2160`, ceiling `300 KB`) as the zero-network first-launch fallback alongside the compressed external two-tier catalog in `catalog/v2/` with no embedded Base64 JPEGs:

| File | Role | Hard cap |
|---|---|---|
| `manifest.json` | Schema `rastra.catalog.v2`, monotonic `revision`, `entry_count <= 10_000`, SHA-256 sizes, `details_shards[]`, canonical `sha256-digest` signature | `256 KiB` |
| `index.lz4` | LZ4 block-compressed compact index (`lz4_flex`, raw length declared by manifest) | `2 MiB` compressed / `8 MiB` raw |
| `details-<NN>.lz4` | Lazily loaded shard: `master_url`, `thumb_480_url`, attribution, `license_url`, master `sha256`, `dhash64`, `default_fx` | `4 MiB` compressed / `8 MiB` raw per shard |
| `curation-report.json` | Reproducible breakdown by resolution, aspect, source, license, rejection reasons and dedup stats | text only |

- **Index layout (uncompressed, little-endian)**: header `32 B` (`RSTRC2IX`, version `1`, counts), string tables (`tags`, `licenses`, `sources`, `6 B` refs), fixed `42 B` entry records (`id`/`title` refs, `width`, `height`, `luma` as `u16`, `detail_index`, `shard_id`, `4` inline tag ids, dominant RGB, aspect code `16:9=0 / 16:10=1 / 21:9=2`, source/license codes, tag count), then one UTF-8 string blob.
- **Details layout (uncompressed)**: header `32 B` (`RSTRC2DT`), fixed `68 B` records (`master_url`/`thumb_url`/`attribution`/`license_url` refs, raw `32 B` master SHA-256, `dhash64`, `default_fx` code), UTF-8 string blob.
- **Aspect buckets** are verified from decoded master dimensions with exact integer math: `16:9` (`1.778 ± 1%`), `16:10` (`1.600 ± 1%`), `21:9` (`2.370 ± 3%`, covering `2560x1080` and `3440x1440`). Resolution tiers: `1080p+` (`>= 1920x1080`), `2K+` (`>= 2560x1440`, also `2560x1600`), `4K+` (`>= 3840x2160`).
- **Manifest digest**: SHA-256 over the canonical payload `rastra.catalog.v2\n` followed by `revision=`, `generated_at=`, `entry_count=`, `index_lz4_sha256=`, `index_lz4_bytes=`, `index_raw_bytes=` lines and one `shard=<id>:<file>:<sha256>:<lz4_bytes>:<raw_bytes>:<entry_count>` line per shard sorted by id (each line ends with `\n`). Both `crates/bp-catalog/src/index_v2.rs` and `scripts/curate-catalog.py --v2` compute it identically; `ed25519` signatures are verified through the same `SignatureVerifier` trait.
- **Atomic update & rollback**: `update_v2` fetches the manifest from R2 (optional) then GitHub Raw, rejects revisions older than the installed one, fetches `index.lz4` from the same base URL, verifies SHA-256/size/LZ4/schema, then commits the revision-pinned index first and replaces `v2/manifest.json` last. The previous manifest is kept as `v2/manifest.prev.json`; `load_installed_v2` falls back `last-known-good v2 -> previous manifest -> built-in v1` (`CatalogTier::V2 | V1`). Details shards are loaded lazily on demand, verified against the manifest SHA-256, and cached content-addressed.
- **Curator v2 pipeline**: `office-py scripts/curate-catalog.py --v2` (verify with `--v2 --verify`) scans open sources: Wikimedia Commons Featured/Quality/Valued (unrestricted and CC BY 4.0, split by width buckets to stay within the 10k search offset limit), The Met Open Access (`v1.1` search + `isPublicDomain` + Range dimension probe), Art Institute of Chicago IIIF (`sizes` allowlist), Cleveland Museum of Art CC0, National Gallery of Art open data (IIIF), Statens Museum for Kunst (SMK, public domain), Wellcome Collection (IIIF, `pdm`/`cc-0`/`cc-by 4.0` only), ESA/Hubble (`CC-BY-4.0`), and NASA Image and Video Library with **per-work license verification** (ESA/STScI/CSA credits preserved as `CC-BY-4.0`; copyright/Getty/Alamy/Shutterstock credits rejected, never blindly marked `US-PD`). It applies a fast 480px thumbnail sharpness + text-scan/document filter, 4x16-bit chunk-bucketed perceptual `dHash` dedup (exact Hamming `<= 6` via pigeonhole lookup), then verifies each master by bounded streamed download, SHA-256, PIL dimension decode, format check, and aspect recomputation. Wikimedia Commons masters use the standard 1920px cached render (originals only when exactly 1920 wide) and analysis runs on the verified master itself, keeping bulk curation inside the Wikimedia CDN bandwidth envelope; all other sources use their native 1080p/2K/4K assets.
- **DiskCache buckets (`crates/bp-catalog/src/cache.rs` + `v2_cache.rs`)**: beyond `CachePut`, dedicated bounded LRU buckets live under `<cache_root>/buckets/<name>/`: `manifest` (`16 MiB`/`64` items, revision-pinned indexes + lazy shards, keys persisted for pruning), `search_response` (`15m` TTL, `4 MiB`/`128` items, raw queries never persisted), `tag_proof` (`24h` TTL, `8 MiB`/`4096` items), and `thumbnail` (`64 MiB`/`2048` items, `2 MiB` per 480px file; SHA-256 computed post-bounded-download, origin tracked separately from the hashed key, single-owner batched metadata save via `flush()`).
- **Catalog host allowlist additions**: `images2.metmuseum.org` (Met image redirect target), `openaccess-cdn.clevelandart.org`, `api.nga.gov`, `iip.smk.dk`, `iiif.wellcomecollection.org`.

## 8. Extra Sources, `WEBB/ESO` Hardening & Global `ContentPurity` (`v2.1 -> v2.4.1`)

Rastra provides live-verified connectors behind a unified discovery facade (`ExtraSourceKind`, `SourcePage`, `ExtraSourceDiscovery` in `crates/bp-catalog/src/lib.rs`). All connectors enforce `#![forbid(unsafe_code)]`, zero network/HTTP crates, strict HTTPS CDN host allowlists, non-blocking rate limiting with mutex poison recovery, and secret redaction.

In **`v2.4.1`**:
- **7 Transparent Library Tabs**: `ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS` (`CURATED` renamed to `GALLERY`, `SPACE` renamed to `WEBB/ESO`; `POLY` removed in `v2.3.1`, code `4` tombstoned in `crates/bp-ui/src/state.rs`).
- **Bulletproof `WEBB/ESO` Astrophotography Filter (`space_feeds.rs`, cache `v2`)**: ESA/Webb, ESA/Hubble, and ESO RSS feeds require a positive celestial photography cue on every item and reject press-release banners, calendars, workshops, holiday cards, HR/career graphics, telescope hardware/engineer photos, constellation star charts, chemical-composition graphs, spectra plots, and diagrams. Legacy non-`v2` cached RSS files are purged automatically on startup (bounded strictly inside canonical `cache_root`).
- **Global `ContentPurity` (`SFW | SKETCHY | NSFW`), Fail-Closed `FEED: ALL | ONLY NSFW` & Ledger (`ADR-0013`, `v2.4.1`)**:
  - Controlled via the 1-click Library purity pill on the Filter Blade (the duplicated 3-way row was removed from `FILTERS` in `v2.4.1`).
  - When `ContentPurity` is `NSFW`, `FILTERS` exposes a fail-closed **`FEED: ALL | ONLY NSFW`** toggle wired across Library & Studio `SAVED` filtering, Wallhaven (`purity=001`, strictly requires personal API key), Konachan (`rating:explicit` on `konachan.com`), AlphaCoders, and GUI workers (with keyless Wallhaven / Space infinite-scroll guards); downgrading below `NSFW` immediately resets `nsfw_only` to `false`.
  - Governs `ANIME` (`konachan.net` for `SFW`, `konachan.com` for `SKETCHY`/`NSFW`, zero-key), `WALLHAVEN` (`SKETCHY` works without a key; `NSFW` / `ONLY NSFW` require a personal API key, degrading cleanly and showing a non-blocking `ADD KEY` hint when absent), and `ALPHA` (Alpha Coders BYOK).
  - Enforces unconditional illegal-tag bans (hardened with 32-pass fail-closed percent-decoding across all 6 security call sites: `percent_decode_fixpoint_checked` at 5 sites + 32-pass per-layer loop in `byok::marker_rating`).
  - Downgrading purity cancels and synchronizes all download workers via `commit_gate` (`ApplyWorker`, `MasterResolver`, `ThumbWorker`) strictly before deleting cache-bounded disk files and updating the fail-closed persistent **`NonSfwLedger`** (`non_sfw_ratings.json`, `MAX_NON_SFW_LEDGER_ENTRIES = 2048`, `is_confirmed_not_found`, `corrupt_fail_closed`), while purging grid rows, `filter_cache`, `GpuThumbLru`, and the Studio hero.

| Source | Module & Tier | Auth Model | Rate Limits & Headers | License & Policy | Verified Hosts |
|---|---|---|---|---|---|
| **Alpha Coders API v4.0** (`ALPHA`) | `connectors/alphacoders.rs` (BYOK Opt-In, never Built-in) | Free personal BYOK API key (`?auth=`, redacted in all logs/errors/`Debug`) | Free tier `<= 30 req/min`, `500 req/day`, `200` pages (`X-RateLimit-*`, `Retry-After` on HTTP 429) | `Alpha Coders Personal BYOK` (never Built-in MIT index). Follows global `ContentPurity` + illegal-tag bans; preserve submitter credit. | API: `api.alphacoders.com`; CDN: `images.alphacoders.com`, `images2..99.alphacoders.com`, `mfiles.alphacoders.com`, `wall.alphacoders.com`; Pages: `wall.alphacoders.com`, `alphacoders.com` |
| **Konachan** (`ANIME`) | `connectors/konachan.rs` (Community, never Built-in) | Zero-key | Fair-use non-blocking `1 req/s` (`5s` cooldown on HTTP 429/503) | `Konachan Unverified` (never Built-in MIT index). Follows global `ContentPurity` (`konachan.net` SFW / `konachan.com` SKETCHY & NSFW) with landscape (`>= 1920x1080`) + unconditional illegal-tag guards. | `konachan.net`, `konachan.com` |
| **ESA/Webb + ESA/Hubble + ESO + NASA** (`SPACE`) | `connectors/space_feeds.rs` (Built-in `Origin::Builtin`, MIT-safe) | Zero-key | Fair-use RSS 2.0 XML (`<= 2 MiB` pure-Rust parser) with 6h in-memory cache | **`CC-BY-4.0` / `US-PD`** (whitelisted built-in). Hardened in `v2.3.1` to reject charts, spectra, diagrams, graphs, and double-encoded HTML entities. Mandatory verbatim credits (`"ESA/Webb, NASA & CSA"`, `"ESA/Hubble & NASA"`, `"ESO"`). | Feeds/Pages: `esawebb.org`, `esahubble.org`, `www.eso.org`; CDN: `cdn.esawebb.org`, `cdn.esahubble.org`, `cdn.eso.org` |
| **Poly Haven API** *(Removed from active discovery in `v2.3.1`)* | `connectors/polyhaven.rs` (retained in crate, tombstoned code `4` in UI) | Zero-key | 6h cache | `CC0-1.0`. No longer exposed in Library tabs or active discovery as of `v2.3.1`. | API: `api.polyhaven.com`; CDN: `dl.polyhaven.org`, `cdn.polyhaven.org`, `cdn.polyhaven.com` |

### Security & Hygiene Guarantees

- **Zero credential leakage**: Wallhaven and Alpha Coders keys are redacted by `url::redact_url_for_log`, `url::redact_urls_in_text` (preserving query redaction across parenthesized paths and IPv6 literals), `FetchRequest::fmt`, `AlphaCodersClient::fmt`, `ExtraSourceConfig::fmt`, and `alphacoders::sanitize_error_text` (including case-transformed and URL-encoded copies).
- **Zero lock across I/O**: Rate-limiter mutexes in `alphacoders.rs` and `konachan.rs` are locked strictly for in-memory timestamp inspection/updates, released before any HTTP call, and recover cleanly from poison (`unwrap_or_else(|p| p.into_inner())`).
- **SSRF & malformed input safety**: Every returned image/thumbnail/page URL is verified against strict per-source HTTPS allowlists (`url::is_alphacoders_asset_url`, `url::is_konachan_asset_url`, `url::is_space_cdn_url`; legacy `url::is_polyhaven_asset_url` retained for module tests); all 6 URL/query security call sites enforce 32-pass fail-closed percent-decoding (`percent_decode_fixpoint_checked` at 5 sites + 32-pass per-layer loop in `byok::marker_rating`); Konachan strips query/tag injection tokens and `rating:*` overrides; `space_feeds.rs` parses RSS 2.0 XML in bounded pure Rust (`<= 2 MiB`, entity decoding, CDATA support, zero panics on corrupt XML).
