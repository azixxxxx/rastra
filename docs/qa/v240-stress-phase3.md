# Rastra v2.4.0 — Windows 11 Aggressive Stress Test Phase 3 (30-Minute Soak Report)

- **Date (UTC):** 2026-12-28
- **Target Host:** Predator Windows 11 x64 (`2880x1800 @ 200% DPI`, `\\.\DISPLAY1`), Intel(R) Arc(TM) 140V GPU (`32.0.101.8826`, selected via `DXGI_GPU_PREFERENCE_MINIMUM_POWER`) + NVIDIA GeForce RTX 5070 Laptop GPU (`32.0.16.2140`)
- **Binary:** `target\release\rastra.exe` (`rastra 2.3.2`, Rust + `naga` + `clay.h`, `4,313,600` bytes / `4.11 MiB`)
- **Harness:** `scripts/windows-stress-phase3.ps1` (`-DurationMinutes 30 -SampleIntervalSec 30`)
- **Verdict:** **PASS (after P1 Win32 `ID3D11Device` generation-rotation fix in `host/native/windows/bp_win_graphics.c`)**

---

## 1. Isolation & Safety Disclosures

- **Live Desktop / Production Daemon Preservation:** Production daemon `PID 68808` (started `28.12.2026 10:58:49`, pipe `\\.\pipe\rastra-S-1-5-21-2773305925-2701615095-4145778299-1001`) already owned live `Progman` for the user's desktop session. To guarantee zero desktop interference, the entire 30-minute soak ran under `RASTRA_TEST_OFFSCREEN_HOST=1` with:
  - Isolated per-run `APPDATA` and `LOCALAPPDATA` directories injected into **every** daemon and CLI process (`%TEMP%\rastra-stress-p3-*`).
  - Unique custom named pipe (`\\.\pipe\rastra-stress-p3-*`) and `--duration 1980` fallback safety timer on the isolated test daemon (`PID 72172` post-fix; `PID 68212` pre-fix baseline).
  - Test daemon system tray disabled immediately after startup (`{"v":1,"id":1,"cmd":"tray","tray":false}`) to keep the user's taskbar clean.
  - Display/DPI/`TaskbarCreated` resilience tested by sending `WM_DISPLAYCHANGE`, `WM_DPICHANGED` (via synchronous `SendMessageTimeoutW` with `RECT` + `SMTO_ABORTIFHUNG` after G6 audit fix), and `RegisterWindowMessageW("TaskbarCreated")` **strictly to the isolated test daemon's `RastraSupervisor` HWND** (matched by `GetWindowThreadProcessId == $DaemonPid`), never via `HWND_BROADCAST` and never restarting `explorer.exe`.
- **Post-Run Verification:** `Get-Process -Name rastra` confirmed `0` lingering test processes and `PID 68808` running continuously with identical `StartTime` (`ProductionDaemonsUntouched = True`).

---

## 2. Executive Summary & P1 Root-Cause Fix

### P1 Finding Discovered & Fixed: Unbounded Intel Arc 140V UMD `PrivateBytes` Accumulation (`host/native/windows/bp_win_graphics.c`)

1. **Observed Failure in Pre-Fix 30-Minute Soak (`PID 68212`, `1801.78s`, 895 cycles):**
   - While `HandleCount` (`280–320`, `295–320` post-warmup, avg `305.95`), `GdiObjects` (`7`), `UserObjects` (`10`), and `ThreadCount` (`15–20`, avg `17.11`, start/end `18`) remained bounded, committed `PrivateBytes` climbed monotonically at **`+0.51 MiB/s`** from **`136.945 MiB`** (`t = 0m`) to **`1,049.688 MiB`** (`t = 30m`, **`+912.743 MiB`** unbounded growth).
   - Earlier Run 1 (`PID 75636`) proved that when the shared `ID3D11Device` (`g_current`) happened to stay at `refs == 0` past `RASTRA_GRAPHICS_GRACE_MS` (`2000 ms`) at `t = 900s`, `bp_win_graphics_expire()` destroyed `g_current` and `PrivateBytes` immediately dropped by **`-394.922 MiB`** (`635.059 MiB -> 240.137 MiB`).
   - An A/B control test adding `ID3D11DeviceContext_ClearState` + `Flush` on `bp_win_release_graphics` in `bp_win_dcomp.c` did **not** change the `+0.48 MiB/s` ramp (`297.82 MiB` at 3m vs `300.22 MiB` baseline), proving the committed pages live in the Intel Arc 140V DX11 UMD per-`ID3D11Device` pool across repeated `CreateSwapChainForComposition` / shader-object churn and are only reclaimed when the `ID3D11Device` itself is destroyed.

2. **Root-Cause Fix (`host/native/windows/bp_win_graphics.c`, `+8/-3` LOC net `+5`, `345` LOC `<= 350`, `MaxCol 103 <= 160`, zero `bp_host.h` ABI changes):**
   - Added bounded generation reuse (`#define BP_GRAPHICS_MAX_REUSE 48u`) tracked via `uint32_t uses` on `BpGraphics`.
   - Once a shared `ID3D11Device` generation reaches 48 display acquisitions, `bp_win_shared_device` marks it `invalidated` so the next display allocates a fresh generation; when the retiring generation's last display releases its reference (`refs == 0`), `bp_win_shared_device_release` destroys it immediately (`g->uses < BP_GRAPHICS_MAX_REUSE` gate) instead of holding it for the 2000ms grace period.
   - Normal desktop usage and warm-switch latency benchmarks (`< 48` consecutive switches) still reuse the warm `ID3D11Device` 100% of the time with zero regression, while sustained high-frequency switching is strictly bounded forever.

3. **Post-Fix 30-Minute Verification (`PID 72172`, `1801.24s` / `30.02 min`, 905 cycles):**
   - `PrivateBytes` remained flat after initial 30s warmup: **`234.246 MiB` (`30s`) -> `223.434 MiB` (`30m`)** (`-10.812 MiB` vs warmup, **`-826.254 MiB`** lower than pre-fix 30m end; OLS steady-state slope across `t >= 30s`, `n = 61`: **`+0.094 MiB/min`**, **`R² = 0.0015`**, `mean = 224.58 MiB`, `SD = 21.44 MiB` — statistically indistinguishable from zero).
   - `0` crashes, `0` IPC errors, `0` corrupt `config.json` files, `0` orphan `.tmp` files, `0` monotonic uptime violations.

### Additional Findings During Testing & G6 Audit

- **Harness PID-Reuse Hardening (`scripts/windows-stress-phase3.ps1`, fixed before final runs):** Initial 30-minute run tracked ~40k exited CLI PIDs in a `HashSet[int]`, causing an OS-recycled system PID to trigger `Access is denied` in `finally` cleanup. Fixed by tracking only active child PIDs in `$script:ActiveTrackedPids` (`Pid -> StartTime.Ticks`), unregistering exited children immediately, and verifying `ProcessName == "rastra"`, exact `StartTime.Ticks`, and `not PreExistingRastra` before any termination call.
- **Harness `WM_DPICHANGED` Synchronous Delivery Fix (caught by G6 Gemini Neon audit & verified live):** During the 30.02-minute soak, `PostMessageW(WM_DPICHANGED)` returned `FALSE` with Win32 `ERROR_MESSAGE_SYNC_ONLY (1159)` because `WM_DPICHANGED` carries a `RECT*` in `lParam`; thus the `1,056` delivered display events in the 30-min soak comprised `453` IPC `reload_displays` + `302` `WM_DISPLAYCHANGE` + `301` `TaskbarCreated` (`0/302` `WM_DPICHANGED`). Fixed in `scripts/windows-stress-phase3.ps1` by replacing `PostDpiChanged` with `SendDpiChanged` (`SendMessageTimeoutW` with a valid `RECT` and `SMTO_ABORTIFHUNG`) plus strict failure recording, and verified live in a 31.0s post-audit run (`PID 41248`, `13` cycles: **`20 / 20`** delivered = `5 WM_DISPLAYCHANGE` + **`4 / 4 WM_DPICHANGED`** + `4 TaskbarCreated` + `7 reload_displays`, `0` errors, `Failures = 0`).
- **Observation — `crates/bp-core/src/binary.rs::win_retry` Contention Ceiling (out of file ownership, non-corrupting):** During early harness calibration with an aggressive >80%-duty-cycle locker (`50–150 ms` `FileShare.Read` hold / `15–45 ms` gap), `win_retry`'s deterministic 8-attempt (`420 ms` total) window occasionally exhausted with `os error 5` (`ERROR_ACCESS_DENIED`), while `atomic_write_0600` cleanly deleted its temp file and preserved `config.json` uncorrupted. Under realistic aggressive `50–150 ms` `FileShare.Read` holds with `90–190 ms` gaps (~42% duty cycle, `5,679` locks across 30 min), `win_retry` achieved **`0` retry exhaustions** (`ConfigLockRetryExhausted = 0`) and **`1,813 / 1,813`** valid `config.json` reads.

---

## 3. Measured 30-Minute Time-Series (`0m` – `30m`)

Post-fix soak (`PID 72172`, `1801.24s` total, 62 samples at 30s cadence) alongside pre-fix baseline `PrivateBytes` (`PID 68212`, `1801.78s`) for direct before/after comparison:

| Checkpoint | Elapsed (s) | Pre-Fix `PrivateBytes` (MiB) | Post-Fix `PrivateBytes` (MiB) | `WorkingSetPrivate` (MiB) | `WorkingSet` (MiB) | `HandleCount` | `GdiObjects` | `UserObjects` | `ThreadCount` | `CpuSec` | `IpcSuccess` | `IpcErrors` | `RollbacksVerified` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **0m (start)** | 0.0 | 136.945 | **137.445** | 121.039 | 150.371 | 277 | 7 | 10 | 18 | 0.578 | 3 | 0 | 0 |
| **0.5m (warm)** | 30.0 | 218.668 | **234.246** | 162.070 | 196.328 | 304 | 7 | 10 | 20 | 6.453 | 527 | 0 | 225 |
| **5m** | 300.2 | 360.043 | **212.906** | 136.094 | 158.512 | 298 | 7 | 10 | 18 | 65.766 | 5,219 | 0 | 2,250 |
| **10m** | 600.1 | 496.844 | **205.223** | 125.191 | 167.250 | 309 | 7 | 9 | 10 | 131.922 | 10,429 | 0 | 4,500 |
| **15m** | 900.0 | 635.414 | **236.652** | 158.730 | 180.391 | 297 | 7 | 10 | 18 | 197.156 | 15,622 | 0 | 6,735 |
| **20m** | 1200.2 | 778.449 | **283.992** | 205.371 | 227.066 | 298 | 7 | 10 | 15 | 258.406 | 20,712 | 0 | 8,925 |
| **25m** | 1500.2 | 910.547 | **225.453** | 46.910 | 65.730 | 297 | 7 | 10 | 17 | 324.922 | 26,178 | 0 | 11,295 |
| **30m (end)** | 1800.7 | 1049.688 | **223.434** | 146.625 | 188.438 | 320 | 7 | 10 | 18 | 394.312 | 31,493 | 0 | 13,575 |

*Note on `WorkingSetPrivate` variance:* Because Axis E periodically toggles `pause on`/`pause off` and static image transitions trigger `bp_win_trim_working_set()` (`SetProcessWorkingSetSize(-1, -1)`), instantaneous resident `WorkingSetPrivate` oscillates cleanly between **`0.172 MiB`** (trimmed static idle) and **`205.371 MiB`** (mid-burst active shader + FX + device rotation overlap), averaging **`115.751 MiB`**.

---

## 4. Resource Bounds & Leak Analysis (Post-Fix 30.02-Min Soak)

| Metric | Start (`0.0s`) | Warmup (`30.0s`) | Min | Avg | Max | End (`1800.7s`) | Delta (`End - Start`) | Delta (`End - 30s Warm`) | Verdict |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **`PrivateBytes` (MiB)** | 137.445 | 234.246 | 104.371 | 223.177 | 283.992 | **223.434** | +85.989 | **-10.812** | **PASS (flat plateau)** |
| **`WorkingSetPrivate` (MiB)** | 121.039 | 162.070 | 0.172 | 115.751 | 205.371 | **146.625** | +25.586 | **-15.445** | **PASS (bounded)** |
| **`HandleCount`** | 277 | 304 | 277 | 304.00 | 323 | **320** | +43 | **+16** | **PASS (bounded `[277, 323]`)** |
| **`GdiObjects`** | 7 | 7 | 7 | 7.00 | 7 | **7** | **0** | **0** | **PASS (zero leak)** |
| **`UserObjects`** | 10 | 10 | 7 | 9.92 | 12 | **10** | **0** | **0** | **PASS (zero leak)** |
| **`ThreadCount`** | 18 | 20 | 4 | 16.40 | 21 | **18** | **0** | **-2** | **PASS (zero leak)** |

*HandleCount note:* The `+20..22` step between `298` and `320` corresponds strictly to whether the instantaneous sample landed during an active static-image WARP DComp presenter (`319–323` handles) vs a live hardware shader presenter (`297–298` handles); no monotonic handle drift occurred across 30.02 minutes.

---

## 5. Resilience Axes Executed (Post-Fix 30.02-Min Soak)

| Axis | Workload Exercised | Executed Ops | Errors / Failures | Outcome |
|---|---|---:|---:|---|
| **A. IPC Flood & Multi-Client Storm** | Parallel bursts of 8 / 12 / 16 concurrent CLI clients (`status`, `metrics`, `apply`, `set --fx`, `update-params`, `play --daemon`, `pause on/off`) + direct raw named-pipe fuzzing (invalid JSON, `>1 MiB` oversized frame, truncated no-newline frame, embedded NUL byte, bad protocol version `v:999`, unknown command, out-of-range params) | **31,493** IPC successes + **5,299** expected `config.json` optimistic CAS retries + **6,342 / 6,342** raw fuzz frames rejected | **0** IPC errors, **0** timeouts, **0** crashes | **PASS** |
| **B. Corrupt-Media & Rollback Torture** | Repeated CLI `apply` + direct raw-pipe `apply` of truncated PNG, 0-byte PNG, 100 MiB fake PNG (`>64 MiB` cap), 4 KiB random garbage PNG, nonexistent path, directory path, directory named `.png`, invalid `.wgsl` shader, and invalid raw HLSL interleaved with valid `aurora`, `nebula`, `valid_a.png`, `valid_b.png` | **13,575** corrupt-media rollbacks verified (100% preserved previous `renderer` & `target`) | **0** rollback breaches | **PASS** |
| **C. Win11 File-Lock / Sharing-Violation Torture** | Background `FileLockTorturer` thread holding `50–150 ms` `FileShare.Read` locks on isolated `config.json` (real `rastra.exe` `atomic_write_0600` + `win_retry` path) plus a synthetic harness overwrite-retry probe (`cache-probe.dat`) | **5,679** locks acquired (`3,786` real `config.json`, `1,893` synthetic `cache-probe.dat`), **1,813** `config.json` JSON/schema validations, **905** synthetic probe overwrites | **0** corrupt `config.json`, **0** retry exhaustions, **0** probe errors, **0** orphan `.tmp` | **PASS** |
| **D. Dual-Instance Canonical Mutex Torture** | Repeated duplicate daemon launches using both short pipe alias (`rastra-stress-p3-*`) and full `\\.\pipe\rastra-stress-p3-*` path | **1,810** duplicate daemons cleanly rejected with `BP_ERR_IPC_BUSY` (`-8`) | **0** mutex breaches, **0** hangs | **PASS** |
| **E. Display / DPI / Reattach & Controls** | Direct `WM_DISPLAYCHANGE` + `TaskbarCreated` to isolated `RastraSupervisor` HWND + IPC `reload_displays` during 30m soak (`WM_DPICHANGED` upgraded to `SendMessageTimeoutW` + verified live 4/4 in post-audit 31s run), `pause on/off`, FPS (`15/30/60`), scale (`fill/fit/stretch`), render scale (`0.5/0.75/1.0`), transitions (`none/dew/wipe/bayer`), monotonic `uptime_ms`, and offscreen frame heartbeat | **1,056** display/reattach events (`453` `reload_displays`, `302` `WM_DISPLAYCHANGE`, `301` `TaskbarCreated`; + `4/4` `WM_DPICHANGED` in post-audit verification), **905** pause/resume cycles, **905** param/transition switches, **47,436** rendered frames (`4 -> 47,436`), `uptime_ms` `793 -> 1,801,441` | **0** uptime monotonicity violations, **0** hangs | **PASS** |
| **Combined Counters (A–E)** | Sum of recorded checks/events across Axes A–E (`IPCok + CAS + Rollbacks + Fuzz + Mutex + Locks + DisplayMsgs + PauseRes + ParamSw`; note: `Rollbacks`, `PauseRes`, `ParamSw`, and `reload_displays` overlap `IPCok`) | **67,064** combined checks/events over **905** full cycles (`1801.24s` / `30.02m`) | **0** crashes, **0** failures | **PASS** |

---

## 6. Verification Gates & Reproducibility

- `cargo build --release -p bp-app`: **PASS** (`4,313,600` bytes / `4.11 MiB`)
- `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (`0` warnings)
- `cargo test --workspace`: **PASS** (`0` failed across all workspace crates)
- C file invariants: `host/native/windows/bp_win_graphics.c` = **`345` LOC (`<= 350`)**, max column width **`103` (`<= 160`)**, zero `host/native/bp_host.h` ABI changes.
- Reproduce full 30-minute soak:
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\windows-stress-phase3.ps1 -DurationMinutes 30 -SampleIntervalSec 30
  ```
