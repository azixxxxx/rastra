# `bp-catalog` - Legally-Clean 4K/8K Content Platform (`v1.0.0`)

Zero-dependency Rust crate (`#![forbid(unsafe_code)]`, `std` only) implementing the Bloodpaper
`MITNC-1.0` content platform per `ADR-0006`:

- **Strict license policy** (`license`): whitelist `Public Domain`, `US-PD`, `CC0-1.0`, `CC-BY-4.0`,
  `MIT`, `BSD-3-Clause`, `Apache-2.0`; hard reject `CC-BY-SA*`, `CC BY-NC-SA*`, `NC`, `ND`.
  Pexels and Unsplash are rejected everywhere in the built-in catalog (ToS ban on standalone
  wallpaper apps). Pixabay and opt-in Wallhaven are BYOK-only and never enter `catalog/v1/index.json`.
- **Signed/verified index** (`index`): `catalog/v1/index.json` schema `bloodpaper.catalog.v1`,
  canonical SHA-256 digest signature (`sha256-digest`) with pluggable `ed25519` verification via
  `SignatureVerifier`, Cloudflare R2 / GitHub raw manifest loader with offline bundled fallback.
- **Connectors** (`connectors`): NASA Images/SVS/JWST/Hubble (`US-PD`), Art Institute of Chicago
  IIIF (`CC0`, mandatory `AIC-User-Agent`), The Met Open Access (`CC0`, object endpoint), Wikimedia
  Commons Featured (`CC0`/`CC-BY-4.0` strict filter), read-only macOS Apple Aerials scanner
  (`entries.json`, local-only, zero redistribution), community `bloodpaper-pack.json` taps, Steam
  Workshop `431960` scanner tagging SceneScript items `SCRIPTED/UNSUPPORTED`, BYOK Pixabay and
  off-by-default opt-in Wallhaven (`Unverified Community Source`).
- **Transport** (`fetcher`): `HttpFetcher` trait wired in `bp-host` to `NSURLSession`/`WinHTTP`
  (zero `reqwest`/`tokio`/TLS crates), streaming SHA-256 verified downloads with atomic `.part`
  commit, `64 MiB` image / `256 MiB` video caps.
- **LRU disk cache** (`cache`): default `2 GiB`, configurable `512 MiB..20 GiB`, active-wallpaper
  pinning, streaming SHA-256 verification, atomic `.part` commit, `status` / `gc`.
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
