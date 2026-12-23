# FFI ABI & IPC Protocol

## Current ABI v1 (`host/native/bp_host.h`)

All C/ObjC functions are prefixed `bp_host_*` and allowlisted in `host/package.blood` (`symbols: ["bp_host_*"]`).

- **Query / helper calls** (safe inside `pkg/ui` GUI process; must NEVER touch `[NSApp delegate]` or call `[NSApp run]`): `platform_os`, `monitor_count`, `monitor_info`, `is_fullscreen_active`, `is_on_battery`, `current_exe_path`, `render_shader_png`, `save_rgba_png`, `spawn_detached`, `terminate_pid`.
- **Daemon runner calls** (dedicated wallpaper process only): `run_video`, `run_shader_msl`, `run_web`, `run_rgba_image`.
- **Known v1 flaws and `v0.1.1` mitigations**:
  - `X1` (P0, mitigated in `v0.1.1`): `terminate_pid` verifies the target executable path, rejects self-kill, and returns distinct mismatch/error codes. `StopOutcome` stops GUI/CLI from reporting false success and clears only benign stale PID files. PID start-time validation (`stop --force`) and IPC replacement land in `v0.1.2` ([ADR-0005](../adr/0005-daemon-ipc-and-abi-v2.md)).
  - `X3` (P1, fixed in `v0.1.1`): `BP_OS_*` now matches `std.os.Os` (`-1=Unknown`, `0=Linux`, `1=MacOs`, `2=Windows`, `3=Wasm`).
  - `X4` (P1): `monitor_index` changes on hotplug/reboot.
  - `X5` (P1): magic return codes `-100` (non-Metal) / `-101` (no WebView2) instead of capability flags and typed errors.

## Target ABI v2 `(planned v0.1.2, ADR-0005)`

Changes to `host/native/bp_host.h` require an ADR and **Gemini Neon** review.

1. **Verified layouts via `pkg/abi`**: annotate shared C structs (`BpMonitorInfo`, `BpHostStatus`) in `host/abi_types.blood` with `@repr(C, nopad) @derive(abi.C)` (omit `Copy` above 64 bytes) and assert sizes/offsets with `_Static_assert`.
2. **Unified OS IDs** (implemented in `v0.1.1`): `BP_OS_*` matches `std.os.Os` (`-1=Unknown`, `0=Linux`, `1=MacOs`, `2=Windows`, `3=Wasm`).
3. **Capability bitmask**: add `uint64_t bp_host_caps(void)` (`BP_CAP_LIVE_SHADERS`, `BP_CAP_VIDEO_LOOP`, `BP_CAP_WEBVIEW`, `BP_CAP_GPU_COMPOSITOR`, `BP_CAP_DISPLAY_LINK`, `BP_CAP_IPC_NATIVE`, `BP_CAP_OFFSCREEN_GPU`) so GUI disables unsupported controls up front instead of reacting to `-100`/`-101`.
4. **Typed error enum (`BpErr`)**: `BP_OK=0`, `BP_ERR_INVALID_ARG=-1`, `BP_ERR_UNSUPPORTED=-2`, `BP_ERR_NOT_FOUND=-3`, `BP_ERR_PERMISSION=-4`, `BP_ERR_IO=-5`, `BP_ERR_COMPILE_FAILED=-6`, `BP_ERR_DEVICE_LOST=-7`, `BP_ERR_IPC_BUSY=-8`, `BP_ERR_IPC_DISCONNECT=-9`, `BP_ERR_INTERNAL=-10`.
5. **Stable `display_id[128]`**: `CGDisplayCreateUUIDFromDisplayID` string on macOS (fallback `cg-<uint32>`); `DisplayConfigGetDeviceInfo` monitor device path on Windows (`v0.1.3`).
6. **Thread affinity header contract**: mark every function in `bp_host.h` as `[GUI-SAFE]`, `[DAEMON-MAIN-THREAD]`, or `[DAEMON-RENDER-THREAD]`.

## IPC Protocol `bp-ipc v1` `(planned v0.1.2, ADR-0005)`

Schema lives in pure Blood `core/ipc.blood` (`@derive(Eq, Show, std.Json)`, zero FFI, unit-tested). Wire format is UTF-8 **JSON lines** (`\n`-delimited, max frame 1 MiB) with explicit version field `"v": 1` on every message:

```json
{"v":1,"id":1,"cmd":"apply","target":"shader:aurora","display":"all","scale":"fill","fps":60,"render_scale":0.75,"muted":true,"volume":50,"pause_fs":true,"pause_bat":true}
{"v":1,"id":2,"cmd":"set_params","display":"all","params":{"speed":0.8}}
{"v":1,"id":3,"cmd":"pause","paused":true}
{"v":1,"id":4,"cmd":"status"}
{"v":1,"id":5,"cmd":"metrics"}
{"v":1,"id":6,"cmd":"stop"}
```

Response envelope:

```json
{"v":1,"id":1,"ok":true,"data":{...}}
{"v":1,"id":2,"ok":false,"error":{"code":"ERR_UNSUPPORTED","msg":"..."}}
```

Commands must be idempotent where possible; `apply` swaps the active renderer in-place without destroying the desktop window or causing a black flash.

## Native IPC Transports & Security

Blood's `std.sys.Net` lacks Unix sockets and Named Pipes (`unix_listen` is `ENOSYS` on Windows), so transport lives in thin native files:

- **macOS (`host/native/macos/bp_mac_ipc.m`, planned `v0.1.2`)**:
  - Single-instance lock via `flock` on `~/Library/Application Support/Bloodpaper/daemon.lock` (keep config/state out of `~/.config` on macOS, cache in `~/Library/Caches/Bloodpaper`).
  - Unix domain socket at `$TMPDIR/bloodpaper-$UID/ctl.sock` with directory mode `0700`, socket mode `0600`, and `LOCAL_PEERCRED` UID check.
  - Read events attached to `dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, ..., dispatch_get_main_queue())` so commands wake `[NSApp run]` with zero polling.
- **Windows (`host/native/windows/bp_win_ipc.c`, planned `v0.1.3`)**:
  - Single-instance lock via Named Mutex `Local\BloodpaperDaemon`.
  - Overlapped Named Pipe `\\.\pipe\bloodpaper-<SID>` created with a **DACL granting access ONLY to the current user's SID** and **`PIPE_REJECT_REMOTE_CLIENTS`**.
  - Wait handle integrated into the Win32 supervisor loop via `MsgWaitForMultipleObjectsEx` (graceful shutdown unregisters windows and releases D3D11/COM cleanly).
- **`v0.1.1` interim guard (implemented)**: before `kill`/`TerminateProcess` in `terminate_pid`, verify the target executable path (`proc_pidpath` / `QueryFullProcessImageNameW`) and treat missing PID as benign only after confirming no matching process exists.
