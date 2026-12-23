## Summary

- What changed and why:
- Related issue / task ID (`BP-<area>-<nnn>`):
- Linked ADR (required for ABI, deps, or native architecture changes):

## Author & Review Routing

- Author model / human:
- Worktree used:
- Reviewer(s): (author != reviewer; DeepSeek V4.1 1214 reviews all PRs; Gemini Neon reviews all `.m`/`.c`, ABI, security, ADRs)
- StepFun peak-hour check (if Step 5 used): `TZ=Asia/Shanghai date "+%u %H:%M"` ->

## Gates Checklist

- [ ] **G0**: `blood check --all-errors` passed
- [ ] **G1**: `blood test --all-errors` passed (exact counts pasted below)
- [ ] **G2**: `blood lint` (no new `empty_catch_swallow` / `silent_catch`)
- [ ] **G3**: `./scripts/build-macos.sh` + `smoke-render aurora` (GPU & `--cpu`) + `--headless-render` PNG > 0 bytes
- [ ] **G4**: Windows `windows-2025` build + `blood test` + WARP smoke (if `host/native/windows/` touched)
- [ ] **G5**: Perf budgets checked (if `gate:perf` or release)
- [ ] **G7**: Visual QA screenshots attached (if GUI or renderer touched)
- [ ] **Hygiene**: live daemon tests passed `--duration N`; `pgrep -fl bloodpaper` returned empty
- [ ] **Docs**: `HANDOFF.md` and matching `docs/wiki/` page updated if ABI/IPC/CLI/budgets changed

## Verification Output (compact tail)

```text

```
