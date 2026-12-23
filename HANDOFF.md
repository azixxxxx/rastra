# HANDOFF - 2026-12-23 - Start v0.1.2 Daemon, IPC, ABI v2 & macOS Metal Opt

Target: `v0.1.2` | Base: `main` (post-`v0.1.1` merge `8e4c6b3`) | License: `MITNC-1.0` | Toolchain: Blood `v0.0.19` | Spec: `docs/adr/0005-daemon-ipc-and-abi-v2.md`.

Scope boundary: `v0.1.2` implements persistent daemon, `bp-ipc v1`, ABI v2, macOS native split, Metal/power optimizations, and GUI upgrade. Do NOT implement `v0.1.3` Windows DirectComposition/HLSL here (keep `bp_win11.c` compiling cleanly for x64 LLVM IR via ABI v2 stubs).

## Baseline Gates (`v0.1.1`, verified)

| Gate | Status | Observed Output |
|---|---|---|
| G0 `blood check --all-errors` | PASS | `ok: check` |
| G1 `blood test --all-errors` | PASS | `35/35` passed, `failed=0`, `refused=0` |
| G2 `blood lint` | PASS | `exit 0`; `empty_catch_swallow=0`, `silent_catch=0`, `warnings=0`, `advice=92` |
| G3 macOS build + smoke | PASS | `bloodpaper 0.1.1`; GPU `640x360` (326K), CPU `320x180` (66K), GUI `2160x1400` (1.2M, `2697 us`) |
| G4 Windows x64 IR | PASS | `emit-ir: 127 shards` (Win11 native untested on macOS host) |
| G5 Metal daemon baseline | MEASURED | `aurora` 60fps 1440p (3s): `43.22 MiB RSS`, `110.97 MiB peak footprint`, `0.10s user / 0.09s sys` |

## v0.1.2 Checklist (`ADR-0005`)

1. **ABI v2 (`host/native/bp_host.h`, `host/abi_types.blood`)**: add `Dep { name: "abi", source: .Blood }` to `host/package.blood`; `@repr(C, nopad) @derive(abi.C)` structs (no `Copy` > 64B) + `_Static_assert`; `bp_host_caps()` bitmask (retire `-100`/`-101`); typed `BpErr` enum; `display_id[128]`; `[GUI-SAFE]` / `[DAEMON-MAIN-THREAD]` / `[DAEMON-RENDER-THREAD]` header tags; update `bp_win11.c` stubs so x64 IR stays green.
2. **Pure-Blood `core/ipc.blood` (`bp-ipc v1`)**: NDJSON schema (`\n`, `1 MiB` max, `"v": 1`, commands: `apply`, `set_params`, `pause`, `status`, `metrics`, `reload_displays`, `stop`), `WallpaperConfig.display_id` migration from `monitor_index`, unit tests.
3. **macOS native split (`<= 300-350` LOC/file)**: split `bp_macos.m` via `host/package.blood` `c_sources` into `bp_mac_internal.h`, `bp_mac_query.m`, `bp_mac_ipc.m`, `bp_mac_metal.m`, `bp_mac_media.m`, `bp_mac_daemon.m`.
4. **Daemon & IPC (`bloodpaper daemon`)**: `flock` `~/Library/Application Support/Bloodpaper/daemon.lock` (JSON `pid`/`start_us`/`exe`), `$TMPDIR/bloodpaper-$UID/ctl.sock` (`0700`/`0600` + `LOCAL_PEERCRED`), `dispatch_source`, thin IPC CLI/GUI, `stop` via IPC only, `stop --force` validates canonical exe path + `proc_pidinfo(PROC_PIDTBSDINFO)` start time.
5. **macOS GPU & power optimization**: `CAMetalDisplayLink` (macOS 15+), `maximumDrawableCount = 2`, `render_scale` (`0.5..1.0`), `MTLBinaryArchive` PSO cache (`~/Library/Caches/Bloodpaper/pso/`), hybrid event-driven pause (occlusion + Low Power Mode + sleep/wake + hotplug).
6. **GUI upgrade**: split `app/gui_views.blood`, async/disk-cached thumbnails (`~/Library/Caches/Bloodpaper/thumbs/`), capability-driven controls via `bp_host_caps()`, live `set_params` / `apply` / `stop` over IPC.
7. **Release hygiene**: bump `core/core.blood` `version()` to `"0.1.2"`, sync wiki + `HANDOFF.md` (`<= 80`L), run G0-G3 + G5 before/after comparison + Win x64 IR + `pgrep -fl bloodpaper`.

## Known Notes & Routing

- **Blood `blood test` worker quirk**: check `ps` after test runs for orphaned `blood --internal-arm64-test-worker` (`PPID=1`) and kill if present.
- **License**: `MITNC-1.0` (NEVER route to Anthropic/Claude models; no `Co-Authored-By` trailers).
- **Routing**: Step 5 off-peak ONLY (last checked Wed `23:52` CST = off-peak; re-check `TZ=Asia/Shanghai date "+%u %H:%M"` before starting); mandatory **Gemini Neon G6** review on `bp_host.h` and all `.m`/`.c` files.
- **Concurrency & Git**: create branch `feat/BP-v012-daemon-ipc-abi-v2`; do NOT commit/push without explicit user ask; active worktrees: none.
