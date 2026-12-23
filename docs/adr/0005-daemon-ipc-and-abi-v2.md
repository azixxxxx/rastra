# ADR-0005: Persistent Daemon, Native IPC v1, and ABI v2 (`v0.1.2`)

- **Status**: Accepted (2026-12-23)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Chat
- **Supersedes / Extends**: Extends [ADR-0001](0001-three-packages-single-binary-native-ipc.md) with concrete `v0.1.2` wire formats, ABI v2 types, thread affinity, and native file split.

## Context

`v0.1.1` mitigated raw PID kills with canonical path checks (`StopOutcome`), eliminated all lint warnings, hardened `.tex`/`.pkg` parsers (`C1`-`C4`), and fixed macOS `M1`/`M2`/`M6` and Windows `W5`/`W6`/`W8`. However, the engine still relies on spawning one detached `bloodpaper play` process per Apply, carries a check-to-signal TOCTOU window, uses magic return codes (`-100`/`-101`), tracks unstable `monitor_index`, and keeps `bp_macos.m` at 930+ LOC.

## Decisions

### 1. Daemon Process Model & Lifecycle Ownership (`v0.1.2`)

- Keep the 3-package workspace (`core`, `host`, `app`) and single binary (`bloodpaper`) with a new `daemon [--foreground] [--socket <path>]` subcommand.
- One persistent per-session daemon owns all monitors, pause policies, and renderers. `bloodpaper play --daemon` and the GUI become thin IPC clients: if the socket is unavailable, the client spawns `bloodpaper daemon`, waits up to `2s` for readiness, and sends `apply`.
- **macOS single-instance & socket**: exclusive `flock(LOCK_EX | LOCK_NB)` on `~/Library/Application Support/Bloodpaper/daemon.lock` (FD held for daemon lifetime; OS releases on crash). Unix socket at `$TMPDIR/bloodpaper-$UID/ctl.sock` (`0700` dir, `0600` socket) with `LOCAL_PEERCRED` check (`cr_uid == geteuid()`).
- **Windows (`v0.1.3`)**: Named Mutex `Local\BloodpaperDaemon` + overlapped Named Pipe `\\.\pipe\bloodpaper-<SID>` with current-user SID DACL and `PIPE_REJECT_REMOTE_CLIENTS`.
- **Graceful stop vs `--force`**: normal `bloodpaper stop` sends IPC `stop` ONLY (zero OS signals; daemon releases Metal/AVPlayer/WKWebView/D3D11/COM and unlinks socket). Emergency `bloodpaper stop --force` reads JSON lock metadata (`{"v":1,"pid":...,"start_us":...,"exe":"..."}`) and validates BOTH canonical executable path AND process start time (`proc_pidinfo(PROC_PIDTBSDINFO)` on macOS; `GetProcessTimes` on Windows) before signalling.

### 2. Pure-Blood IPC Protocol `bp-ipc v1` (`core/ipc.blood`)

- Pure Blood, zero FFI, unit-tested. Wire format: UTF-8 **NDJSON** (`\n`-delimited, max frame `1 MiB`, client timeout `2s`).
- macOS server reads are attached to `dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, ..., dispatch_get_main_queue())` (zero polling).
- Requests (`{"v":1,"id":<u64>,"cmd":...}`): `apply`, `set_params`, `pause`, `status`, `metrics`, `reload_displays`, `stop`.
- Responses: `{"v":1,"id":<u64>,"ok":true,"data":{...}}` or `{"v":1,"id":<u64>,"ok":false,"error":{"code":"BP_ERR_...","msg":"..."}}`. Unknown `v != 1` returns `BP_ERR_UNSUPPORTED`.
- `apply` swaps the active renderer in-place without destroying the desktop window or causing a black flash.

### 3. ABI v2 (`host/native/bp_host.h` + `host/abi_types.blood`)

- Add `Dep { name: "abi", source: .Blood }` to `host/package.blood` (already locked in `package.lock`). Annotate shared C structs (`BpMonitorInfo`, `BpHostStatus`) with `@repr(C, nopad) @derive(abi.C)` (omit `Copy` on structs `> 64` bytes to avoid `large_copy_struct` advice) and assert sizes/offsets with `_Static_assert` in `bp_host.h`.
- **Capability bitmask (`uint64_t bp_host_caps(void)`)**:
  - `BP_CAP_LIVE_SHADERS (1u << 0)`
  - `BP_CAP_VIDEO_LOOP (1u << 1)`
  - `BP_CAP_WEBVIEW (1u << 2)`
  - `BP_CAP_GPU_COMPOSITOR (1u << 3)`
  - `BP_CAP_DISPLAY_LINK (1u << 4)`
  - `BP_CAP_IPC_NATIVE (1u << 5)`
  - `BP_CAP_OFFSCREEN_GPU (1u << 6)`
  - Retires magic return codes `-100` / `-101`.
- **Typed `BpErr` (`int32_t`)**: `BP_OK=0`, `BP_ERR_INVALID_ARG=-1`, `BP_ERR_UNSUPPORTED=-2`, `BP_ERR_NOT_FOUND=-3`, `BP_ERR_PERMISSION=-4`, `BP_ERR_IO=-5`, `BP_ERR_COMPILE_FAILED=-6`, `BP_ERR_DEVICE_LOST=-7`, `BP_ERR_IPC_BUSY=-8`, `BP_ERR_IPC_DISCONNECT=-9`, `BP_ERR_INTERNAL=-10`. Native calls must map OS `errno`/`GetLastError()` into `BpErr` instead of leaking raw OS codes.
- **Stable `char display_id[128]` in `BpMonitorInfo`**: macOS `CGDisplayCreateUUIDFromDisplayID` UUID string (fallback `cg-<uint32>` for virtual displays without UUID); Windows `v0.1.3` `DISPLAYCONFIG_TARGET_DEVICE_NAME.monitorDevicePath` (SHA-256 hex if `> 127` bytes). `WallpaperConfig` migrates from `monitor_index` to `display_id: str` (`"all"` or stable ID).
- **Thread-affinity tags** on every declaration in `bp_host.h`:
  - `[GUI-SAFE]`: safe inside GUI/CLI; never touches `[NSApp delegate]` or `[NSApp run]`.
  - `[DAEMON-MAIN-THREAD]`: daemon main OS thread only (windows, IPC server, `AVPlayer`, `WKWebView`, DComp).
  - `[DAEMON-RENDER-THREAD]`: `CAMetalDisplayLink` render callback only (never touches AppKit; reads atomic/locked parameter snapshot).

### 4. Native macOS Split (`<= 300-350` LOC per file)

Split `host/native/macos/bp_macos.m` via `host/package.blood` `c_sources` into:
- `bp_mac_internal.h` (private shared declarations/state)
- `bp_mac_query.m` (caps, monitors + UUID, fullscreen/battery, PNG helpers, exe path, force-stop start-time guard)
- `bp_mac_ipc.m` (`flock` lock metadata, `ctl.sock` `0700`/`0600` + `LOCAL_PEERCRED`, `dispatch_source` server, client request, detached daemon spawn)
- `bp_mac_metal.m` (`CAMetalDisplayLink`, `maximumDrawableCount=2`, `render_scale`, `MTLBinaryArchive` PSO cache, offscreen render)
- `bp_mac_media.m` (per-monitor `AVQueuePlayer`/`AVPlayerLooper`, safe `WKWebView` bridge + transition-only pause, static RGBA layer)
- `bp_mac_daemon.m` (`[NSApp run]` lifecycle, in-place renderer switching, hybrid pause, sleep/wake & display hotplug observers)

## Consequences

- Eliminates PID-reuse and TOCTOU risks in normal lifecycle management (`stop` uses IPC).
- Enables flash-free switching, live uniform updates, capability-driven GUI controls, and parallel agent work on small native files.
- Keeps `bp_win11.c` compiling cleanly for Blood `x86_64-pc-windows-msvc` LLVM IR via ABI v2 stubs (`bp_host_caps` without `BP_CAP_IPC_NATIVE` / `BP_CAP_LIVE_SHADERS` until `v0.1.3`).
