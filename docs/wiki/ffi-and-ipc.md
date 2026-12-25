# FFI ABI & IPC Protocol

## ABI v2 (`host/native/bp_host.h`)

All C/ObjC functions are prefixed `bp_host_*` and allowlisted in `host/package.blood` (`symbols: ["bp_host_*"]`). Shared layouts are declared with `@repr(C, nopad) @derive(abi.C)` in `host/abi_types.blood` and pinned by `_Static_assert(sizeof(...))` / `_Static_assert(offsetof(...))` in the header. Structs larger than 64 bytes are not `Copy`.

- `BP_HOST_ABI_VERSION == 2u`.
- Render modes: `BP_MODE_IDLE=0`, `BP_MODE_SHADER=1`, `BP_MODE_VIDEO=2`, `BP_MODE_WEB=3`, `BP_MODE_IMAGE=4`, `BP_MODE_SCENE=5`.

### Capabilities and errors

- `uint64_t bp_host_caps(void)` replaces legacy magic return codes.
- Bits: `BP_CAP_LIVE_SHADERS=1<<0`, `BP_CAP_VIDEO_LOOP=1<<1`, `BP_CAP_WEBVIEW=1<<2`, `BP_CAP_GPU_COMPOSITOR=1<<3`, `BP_CAP_DISPLAY_LINK=1<<4`, `BP_CAP_IPC_NATIVE=1<<5`, `BP_CAP_OFFSCREEN_GPU=1<<6`.
- **macOS 15+ (`arm64`)**: advertises all 7 bits (`caps = 127`).
- **Windows 11 (`x86_64`)**: advertises live shaders, video loop, WebView2, GPU compositor, native IPC, and offscreen GPU (`caps = 111`, no macOS `BP_CAP_DISPLAY_LINK`).
- `BpErr` is `int32_t`: `BP_OK=0`, `BP_ERR_INVALID_ARG=-1`, `BP_ERR_UNSUPPORTED=-2`, `BP_ERR_NOT_FOUND=-3`, `BP_ERR_PERMISSION=-4`, `BP_ERR_IO=-5`, `BP_ERR_COMPILE_FAILED=-6`, `BP_ERR_DEVICE_LOST=-7`, `BP_ERR_IPC_BUSY=-8`, `BP_ERR_IPC_DISCONNECT=-9`, `BP_ERR_INTERNAL=-10`.
- Native functions map `errno` / `GetLastError()` into `BpErr`. Detailed OS errors go to stderr or the IPC `error.msg`, never directly through FFI.
- `BP_OS_*` matches `std.os.Os`: `-1=Unknown`, `0=Linux`, `1=MacOs`, `2=Windows`, `3=Wasm`.

### Stable display identity and thread affinity

- `BpMonitorInfo.display_id[128]` contains a macOS UUID from `CGDisplayCreateUUIDFromDisplayID` (`cg-<uint32>` fallback for virtual displays) or Windows monitor device path. `WallpaperConfig.display_id` stores `"all"` or that stable ID; old `monitor_index` values are migrated on read.
- Every header declaration carries one affinity tag:
  - `[GUI-SAFE]`: safe in the GUI/CLI process; never touches the daemon delegate or runs `NSApp`.
  - `[DAEMON-MAIN-THREAD]`: daemon main OS thread only; windows, IPC server, media players, WebView.
  - `[DAEMON-RENDER-THREAD]`: render callback only; no AppKit/UI calls, atomic or locked parameter snapshot.

## IPC Protocol `bp-ipc v1`

The schema lives in pure Blood `core/ipc.blood`, with zero FFI. Transport lives in native code because Blood `std.sys.Net` has no Unix sockets or Named Pipes.

- Wire format: UTF-8 NDJSON, one JSON object per `\n`-delimited frame.
- Every request and response has `"v":1`. A different version returns `BP_ERR_UNSUPPORTED`.
- Maximum frame: 1 MiB. Client timeout: 2 seconds.
- Request IDs are `u64`; responses echo the request ID.

```json
{"v":1,"id":1,"cmd":"apply","target":"shader:aurora","display":"all","scale":"fill","fps":60,"render_scale":0.75,"muted":true,"volume":50,"pause_fs":true,"pause_bat":true,"msl":"<compiled MSL>","hlsl":"<compiled HLSL>","params":{},"packed_params":[0,1,2,3]}
{"v":1,"id":2,"cmd":"set_params","display":"all","params":{"speed":0.8},"packed_params":[0,1,2,3]}
{"v":1,"id":3,"cmd":"pause","paused":true}
{"v":1,"id":4,"cmd":"status"}
{"v":1,"id":5,"cmd":"metrics"}
{"v":1,"id":6,"cmd":"reload_displays"}
{"v":1,"id":7,"cmd":"stop"}
```

`msl`, `hlsl`, `params`, `packed_params`, and FX payload fields (`fx` / packed 64-byte `FxParams`) are optional. `params` is always a JSON object: named shader controls for `set_params`/`update_params`, or Web properties for web apply. `packed_params` is always a byte array and carries shader uniform bytes. The GUI resolves both `shader:<id>` and `open:shader-<id>-builtin` aliases via `gui_resolve_builtin_shader_id` before packing uniforms.

Response envelope:

```json
{"v":1,"id":1,"ok":true,"data":{}}
{"v":1,"id":2,"ok":false,"error":{"code":"BP_ERR_UNSUPPORTED","msg":"unsupported protocol version"}}
```

Commands are idempotent where possible. `apply` swaps the active renderer in place without destroying the desktop window or causing a black flash.

## Native Transport & Lifecycle

### macOS (`bp_mac_ipc.m`, `bp_mac_ipc_client.m`, `bp_mac_process.m`)

- Single-instance lock: `flock(LOCK_EX | LOCK_NB)` on `~/Library/Application Support/Bloodpaper/daemon.lock`. OS releases it on crash.
- Lock metadata: `{"v":1,"pid":...,"start_us":...,"exe":"..."}`.
- Socket: `$TMPDIR/bloodpaper-$UID/ctl.sock`, directory `0700`, socket `0600`.
- Accepted peers must pass `LOCAL_PEERCRED` with `cr_uid == geteuid()`.
- Reads use `dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, ..., dispatch_get_main_queue())`; no polling loop.
- `stop` sends IPC only. `stop --force` validates both the canonical executable path and `proc_pidinfo(PROC_PIDTBSDINFO)` start time before sending `SIGTERM`.

### Windows 11 (`bp_win_ipc.c`, `bp_win_ipc_client.c`, `bp_win_process.c`)

- Single-instance guard: per-user Named Mutex.
- Transport: overlapped Named Pipe configured with `PIPE_REJECT_REMOTE_CLIENTS` and a current-user SID DACL.
- Bare `--socket` names are normalized to `\\.\pipe\<name>` inside `bp_win_ipc_client.c`.
- `stop --force` uses `terminate_pid` with self-kill protection, `QueryFullProcessImageNameW` canonical path check, and process start-time validation.
