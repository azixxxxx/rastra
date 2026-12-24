# HANDOFF - 2026-12-24 - L2-1C portable lock + Windows G4

Target: `v0.1.3` | Branch: `feat/v0.1.3-ci-lock-win2025` | Base: `origin/main` | License: `MITNC-1.0` | Blood: `v0.0.19` (`2d107f137191b2c89b36998034017627a48fbf34`).
Status: branch pushed to `origin`. CI workflow and portable package fetches are implemented; independent L3 re-review reports no blocking findings.

## Root Cause and Fix

- Blood `0.0.19` hashes `len(rel) || rel || exec_bit || len(body) || body` with BLAKE3 derive-key `blood.pkg.tree.v1`.
- Only `pkg/ui` has executable Git entries: `build-shaders.sh`, `mac/build-metallib.sh`, `win/build-dxil.sh`.
- POSIX preserves `100755`; NTFS does not. CRLF is excluded by Blood's hardened Git export and upstream LF attributes.
- POSIX digest: `blake3:84fe0229f1c499e7d82c6bcb2eace217255bcaef76dc6e74a8d611dbf3e2dd1f`.
- Portable/NTFS digest committed in `package.lock`: `blake3:998f1368c098a44df71c70d736f761e5c2a4e892b7e0b238aa36de04d325c992`.
- `scripts/blood` / `scripts\blood.cmd` use an ignored project-local package cache. POSIX `BLOOD_GIT` points to `scripts/git-portable`, which normalizes only Blood's `checkout-index` export before hashing. Windows NTFS needs no mode shim.
- `.gitattributes` keeps text LF and Windows scripts CRLF. `README.md` and `docs/wiki/reproducible-builds.md` document the wrapper requirement.

## CI Changes

- Existing `macos-arm64`: portable fetch, check, test, lint (`warnings=0`), native build, Metal GPU + CPU PNG + headless GUI PNG, clean `git status`.
- Existing `windows-cross-ir`: portable fetch and Windows IR build retained; clean status asserted.
- New `windows-seed-ir`: verifies pinned source archive SHA-256 `aac3f00958fc688548b9e7a66cdfa21f4eee339b04891795dd5c960d8e649b3d`, emits 279 Windows IR shards, uploads a 138 MiB `tar.gz`.
- New `windows-2025` G4: bootstrap from seed IR, build compiler + `std-store`, portable fetch, check, test, lint (`warnings=0`), `scripts\build-windows.ps1`, offscreen/headless smoke, clean status and process hygiene.
- Before L2-1B, the exact known offscreen stub is allowed with mandatory CPU PNG. After L2-1B, success requires the real GPU output string and PNG; CPU fallback no longer passes as WARP.

## Verified Gates

| Check | Result |
|---|---|
| Mac clean clone `scripts/test-portable-fetch.sh` | PASS, includes `-C`, relative work-tree, prefix forms, absolute prefix, decoy safety |
| Mac `blood pkg fetch` via wrapper | PASS, 11 dependencies, portable `ui` hash |
| Mac `blood check --all-errors` | PASS, `ok: check` |
| Mac `blood test --all-errors` | PASS, 46/46, failed=0, refused=0 |
| Mac `blood lint --json` | PASS, warnings=0, advice=91 |
| Mac `scripts/build-macos.sh` | PASS |
| Mac GPU / CPU / GUI PNG | PASS, 88434 / 67528 / 1090170 bytes on earlier final-code run; PNGs visually inspected |
| Mac final clean clone | PASS, empty `git status`, unchanged `package.lock` |
| Windows Predator baseline native build | PASS on L3 working baseline, 3715072-byte EXE; check 46/46, lint warnings=0 |
| Windows Predator committed `blood.cmd` | PASS, `blood 0.0.19`; exit propagation, cache canonicalization, spaces and preset cache verified by L3 |
| YAML / shell / PowerShell parse | PASS locally and by Predator L3; final independent review: no blocking findings |
| Seed IR emission | PASS, 279 shards + `bootstrap.ps1`; archive 138 MiB |

## Boundaries and Integration Risks

- GitHub Actions `windows-2025` was not executed from this branch because no PR/workflow dispatch was requested. Native bootstrap remains to be proven by the first CI run.
- Predator's project checkout is a separate dirty `v0.1.2`/`v0.1.3` baseline, so L3 did not rebuild that tree against this branch. Final branch validation there was wrapper/parser-only.
- No runtime source, ABI, PNG/MP4/WGSL implementation, or daemon code changed in L2-1C. No daemon was started; process checks in CI cover `bloodpaper`, `blood`, and `blood0`.
- L2-1B must set `BP_CAP_OFFSCREEN_GPU` only when the Windows offscreen D3D11 path is real. The smoke script fails CPU fallback once the native stub is gone.
- Use `./scripts/blood` or `.\scripts\blood.cmd`, not raw `blood`, for package operations. Raw Blood uses the old user cache and the non-portable POSIX mode hash.

## L3 Threads

- Predator root-cause diagnosis and baseline gates: completed.
- Predator committed wrapper smoke: completed.
- Predator final wrapper recheck: completed.
- Independent CI review and final blocker recheck: completed, no blocking findings.

## Next Assignee

L2-1A/L2-1B integration owner: merge this branch, run PR CI, and confirm the first native `windows-2025` bootstrap and WARP smoke. StepFun peak check before any `stepfun-plan/*` routing: `TZ=Asia/Shanghai date "+%u %H:%M"`.
