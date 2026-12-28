# Reproducible Builds & CI (`v2.4.0`)

## Cargo Workspace Determinism (`Cargo.toml` + `Cargo.lock`)

Rastra uses a single Cargo workspace (`MSRV 1.88`, Rust `edition = "2024"`) with a committed `Cargo.lock` and minimal, audited dependencies (`cc`, `image`, `lz4_flex`, `naga`, `serde`, `serde_json`). All network, TLS, image-scaling, and OS shell functionality uses inbox platform APIs (`NSURLSession`/`WinHTTP`, `ImageIO`/`WIC`, `CommonCrypto`/`BCrypt`).

### Standard Verification Commands

```sh
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release -p bp-app --locked
```

When running in offline worktrees or air-gapped verification steps, pass `--offline`:

```sh
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
```

### Release Build Profile (`Cargo.toml`)

```toml
[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
strip = true
```

- **macOS (`arm64`)**: `scripts/build-macos.sh` / `scripts/package-macos.sh` (`3.61 MiB` binary, ad-hoc signed `.app`/`.dmg` + `.tar.gz`).
- **Windows 11 (`x86_64`)**: `scripts/build-windows.ps1` / `scripts/package-windows.ps1` (`4.19 MiB` binary [MT #27 sweep], `/SUBSYSTEM:WINDOWS`, PerMonitorV2 `RT_MANIFEST #1`, 10 `/DELAYLOAD` DLLs, `0` MSVC `/W3` warnings).
- **Packaging manifests**: `scripts/update-manifests.py` updates Homebrew Cask, Scoop, and WinGet 1.6.0 manifests deterministically from `SHA256SUMS.txt` and validates consistency (also enforced by `packaging_manifests_are_self_consistent_and_current` in `crates/bp-app/tests/v20_video_ci.rs`).

## CI Jobs (`.github/workflows/ci.yml` & `release.yml`)

- **`ci.yml`**:
  1. `native-hygiene`: verifies `<= 350` LOC native C/ObjC invariant and repo hygiene.
  2. `macos-arm64`: runs G0–G3 (`cargo check`, `cargo test`, `cargo clippy -D warnings`, release build, Metal/CPU `smoke-render`, headless GUI PNG).
  3. `windows-2025`: runs G0–G2 + G4 release build and `scripts/windows-smoke.ps1` (PerMonitorV2 manifest extraction via `mt.exe`, CPU/GPU `smoke-render`, headless GUI PNG, `shader-qa`, resize self-test).
- **`release.yml`**:
  1. `version`: extracts and verifies release semver.
  2. `verified-artifacts`: invokes `ci.yml` to produce verified macOS and Windows archives.
  3. `release` (`ubuntu-latest`): builds unified `SHA256SUMS.txt`, validates checksums, and publishes the GitHub Release.

## Historical Archive Note (Blood `v0.0.19`)

The legacy `package.lock` BLAKE3 execute-bit normalization (`scripts/blood`, `scripts/blood.cmd`, and Windows seed-IR bootstrap) applied solely to the archived Blood `v0.0.19` codebase on git tag `v1.0.0-blood-rc1` and is no longer part of the active Rust workspace.
