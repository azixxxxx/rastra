# Reproducible Blood package fetches

`package.lock` is portable across macOS, Linux, and Windows when Blood is invoked through `scripts/blood` (`scripts\blood.cmd` on Windows). The build scripts and CI already use these wrappers.

## Root cause in Blood 0.0.19

Blood hashes each regular file as `len(rel) || rel || exec_bit || len(body) || body` with BLAKE3 derive-key domain `blood.pkg.tree.v1`. The execute bit comes from the filesystem, not the Git tree. Upstream `pkg/ui` is the only locked package with executable files:

- `build-shaders.sh`
- `mac/build-metallib.sh`
- `win/build-dxil.sh`

POSIX preserves `100755`; NTFS does not. CRLF is not involved: Blood exports with `core.autocrlf=false`, `core.attributesFile=NUL`, and the upstream tree pins LF. The two valid digests for the same 232-file `pkg/ui` tree are:

| Filesystem mode | `pkg/ui` digest |
|---|---|
| POSIX execute bits present | `blake3:84fe0229f1c499e7d82c6bcb2eace217255bcaef76dc6e74a8d611dbf3e2dd1f` |
| Execute bits absent, including NTFS | `blake3:998f1368c098a44df71c70d736f761e5c2a4e892b7e0b238aa36de04d325c992` |

The committed lock uses the second digest.

## Normalization boundary

Blood exports dependencies with `git checkout-index`, not `git clone`, so Git hooks do not run. On POSIX, `scripts/blood` sets the documented absolute `BLOOD_GIT` override to `scripts/git-portable`. That wrapper delegates every command to the real Git and clears execute bits only after a successful `checkout-index` of `pkg/ui`, before Blood computes the digest. Windows needs no shim because NTFS already has the normalized mode.

The wrappers also use an ignored project-local `BLOOD_PKG_CACHE` (`.blood-pkg-cache/`). This avoids stale pre-migration entries in the user cache and keeps fetches reproducible. Set `BLOOD_BIN` to an absolute compiler path when Blood is not installed in the default location.

```sh
./scripts/blood pkg fetch
./scripts/blood check --all-errors
./scripts/blood test --all-errors
./scripts/blood lint --json
```

```powershell
$env:BLOOD_BIN = "C:\absolute\path\to\blood.exe"
.\scripts\blood.cmd pkg fetch
.\scripts\blood.cmd check --all-errors
.\scripts\blood.cmd test --all-errors
.\scripts\blood.cmd lint --json
```

## Windows compiler bootstrap in CI

Blood `v0.0.19` has no official Windows release archive. CI therefore verifies the pinned source archive at commit `2d107f137191b2c89b36998034017627a48fbf34` with SHA-256 `aac3f00958fc688548b9e7a66cdfa21f4eee339b04891795dd5c960d8e649b3d`, emits Windows seed IR on `macos-15`, and builds the compiler plus `std-store` on `windows-2025`. No step resolves `HEAD` or installs a newer Blood version.
