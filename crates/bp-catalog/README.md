# `bp-catalog` — Legally-Clean 4K/8K Content Platform (`v2.4.1`)

Minimal-dependency Rust crate (`#![forbid(unsafe_code)]`, `std` + `lz4_flex`) implementing the Rastra
`MIT` content platform per `ADR-0006b`, `ADR-0009`, `ADR-0011`, `ADR-0012`, and `ADR-0013`:

- **Strict license policy** (`license`): whitelist `Public Domain`, `US-PD`, `CC0-1.0`, `CC-BY-4.0`,
  `MIT`, `BSD-3-Clause`, `Apache-2.0`; hard reject `CC-BY-SA*`, `CC BY-NC-SA*`, `NC`, `ND`.
  Pexels and Unsplash are rejected everywhere in the built-in catalog (ToS ban on standalone
  wallpaper apps). Community adapters (`Wallhaven`, `Konachan`, `Alpha Coders`, BYOK `Pixabay`)
  never enter built-in `catalog/v1/index.json` or `catalog/v2/`.
- **Catalog v1 & LZ4 Catalog v2** (`index`, `index_v2`):
  - `catalog/v1/index.json` (`rastra.catalog.v1`, `59` verified entries, `~72 KB`) zero-network
    offline fallback with canonical `sha256-digest` and pluggable `ed25519` `SignatureVerifier`.
  - `catalog/v2/` (`rastra.catalog.v2`, `lz4_flex`) two-tier compressed index (`index.lz4` +
    lazy `details-<NN>.lz4` shards) with atomic revision-pinned updates and rollback.
- **Precision smart search** (`search`, `dictionary`): 187 bilingual RU/EN concepts, resolution/aspect/luma/palette filters, fail-closed exact tag matching.
- **Connectors & `ContentPurity`** (`connectors`, `lib.rs`):
  - Built-in verified sources: hardened `SPACE` feeds (`space_feeds.rs`: ESA Webb, ESA Hubble, ESO, NASA, filtering out constellation charts, spectra plots, diagrams, white-paper graphs, and double-encoded HTML entities), Art Institute of Chicago IIIF (`CC0`), The Met Open Access (`CC0`), Wikimedia Commons Featured (`CC0`/`CC-BY-4.0`), Cleveland Museum of Art, NGA, SMK, Wellcome Collection, plus local read-only Apple Aerials (`entries.json`) and Steam Workshop `431960` scanners.
  - Community discovery: `WALLHAVEN` (enabled by default in the Library UI, infinite pagination + optional personal API key), `ANIME` (`konachan.net`/`konachan.com`), and `ALPHA` (Alpha Coders BYOK). `POLY` (Poly Haven) is removed from active Library tabs and discovery in `v2.3.1`.
  - Global **`ContentPurity`** (`SFW | SKETCHY | NSFW`) plus fail-closed **`FEED: ALL | ONLY NSFW`** mode (active only under `NSFW`: Wallhaven `purity=001` with API key, Konachan `rating:explicit`, AlphaCoders explicit filtering) govern `ANIME`, `WALLHAVEN`, and `ALPHA` with unconditional illegal-tag bans, 32-pass fail-closed `percent_decode_fixpoint_checked` query/URL sanitization, and synchronized downgrade purging (`commit_gate` + persisted `NonSfwLedger` in `bp-app`).
- **Transport** (`fetcher`): `HttpFetcher` trait wired in `bp-host` to `NSURLSession`/`WinHTTP`
  (zero `reqwest`/`tokio`/TLS crates), streaming SHA-256 verified downloads with atomic `.part`
  commit, `64 MiB` image / `256 MiB` video caps, and full API key redaction in logs/errors.
- **LRU disk cache & v2 buckets** (`cache`, `v2_cache`): default `2 GiB` (`512 MiB..20 GiB`),
  active-wallpaper pinning, streaming SHA-256 verification, atomic `.part` commit, plus bounded
  buckets (`manifest`, `search_response`, `tag_proof`, `thumbnail`).
- **Strict JSON** (`json`) and pure-Rust **SHA-256** (`sha256`) with size/depth caps for untrusted
  manifests and API payloads.

## CLI

```sh
cargo run -p bp-catalog --bin bp-catalog -- verify catalog/v1/index.json
cargo run -p bp-catalog --bin bp-catalog -- builtin
cargo run -p bp-catalog --bin bp-catalog -- status --root <dir> --quota-mib 2048
cargo run -p bp-catalog --bin bp-catalog -- gc --root <dir> --quota-mib 2048
cargo run -p bp-catalog --bin bp-catalog -- policy
```

## Tests

```sh
cargo test -p bp-catalog
cargo clippy -p bp-catalog --all-targets -- -D warnings
```
