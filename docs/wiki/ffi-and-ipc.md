# FFI ABI & IPC Protocol

## ABI v2 (`host/native/bp_host.h`)

All C/ObjC functions are prefixed `bp_host_*` and allowlisted in `host/package.blood` (`symbols: ["bp_host_*"]`). Shared layouts are declared with `@repr(C, nopad) @derive(abi.C)` in `host/abi_types.blood` and pinned by `_Static_assert(sizeof(...))` / `_Static_assert(offsetof(...))` in the header. Structs larger than 64 bytes are not `Copy`.

### Capabilities and errors

- `uint64_t bp_host_caps(void)` replaces the magic return codes `-100` / `-101`.
- Bits: `BP_CAP_LIVE_SHADERS=1<<0`, `BP_CAP_VIDEO_LOOP=1<<1`, `BP_CAP_WEBVIEW=1<<2`, `BP_CAP_GPU_COMPOSITOR=1<<3`, `BP_CAP_DISPLAY_LINK=1<<4`, `BP_CAP_IPC_NATIVE=1<<5`, `BP_CAP_OFFSCREEN_GPU=1<<6`.
- macOS advertises live shaders, video, WebView, GPU compositor, display link, native IPC, and offscreen GPU. Windows `v0.1.2` advertises video and GPU compositor only; live shaders, WebView, and native IPC remain `v0.1.3+`.
- `BpErr` is `int32_t`: `BP_OK=0`, `BP_ERR_INVALID_ARG=-1`, `BP_ERR_UNSUPPORTED=-2`, `BP_ERR_NOT_FOUND=-3`, `BP_ERR_PERMISSION=-4`, `BP_ERR_IO=-5`, `BP_ERR_COMPILE_FAILED=-6`, `BP_ERR_DEVICE_LOST=-7`, `BP_ERR_IPC_BUSY=-8`, `BP_ERR_IPC_DISCONNECT=-9`, `BP_ERR_INTERNAL=-10`.
- Native functions map `errno` / `GetLastError()` into `BpErr`. Detailed OS errors go to stderr or the IPC `error.msg`, never directly through FFI.
- `BP_OS_*` matches `std.os.Os`: `-1=Unknown`, `0=Linux`, `1=MacOs`, `2=Windows`, `3=Wasm`.

### Stable display identity and thread affinity

- `BpMonitorInfo.display_id[128]` contains a macOS UUID from `CGDisplayCreateUUIDFromDisplayID`, with `cg-<uint32>` fallback for virtual displays. `WallpaperConfig.display_id` stores `"all"` or that stable ID; old `monitor_index` values are migrated on read.
- Every header declaration carries one affinity tag:
  - `[GUI-SAFE]`: safe in the GUI/CLI process; never touches the daemon delegate or runs `NSApp`.
  - `[DAEMON-MAIN-THREAD]`: daemon main OS thread only; windows, IPC server, AVPlayer, WKWebView.
  - `[DAEMON-RENDER-THREAD]`: Metal display-link callback only; no AppKit, atomic or locked parameter snapshot.

## IPC Protocol `bp-ipc v1`

The schema lives in pure Blood `core/ipc.blood`, with zero FFI. Transport lives in native code because Blood `std.sys.Net` has no Unix sockets or Named Pipes.

- Wire format: UTF-8 NDJSON, one JSON object per `\n`-delimited frame.
- Every request and response has `"v":1`. A different version returns `BP_ERR_UNSUPPORTED`.
- Maximum frame: 1 MiB. Client timeout: 2 seconds.
- Request IDs are `u64`; responses echo the request ID.

```json
{"v":1,"id":1,"cmd":"apply","target":"shader:aurora","display":"all","scale":"fill","fps":60,"render_scale":0.75,"muted":true,"volume":50,"pause_fs":true,"pause_bat":true,"msl":"<compiled MSL>","params":{},"packed_params":[0,1,2,3]}
{"v":1,"id":2,"cmd":"set_params","display":"all","params":{"speed":0.8},"packed_params":[0,1,2,3]}
{"v":1,"id":3,"cmd":"pause","paused":true}
{"v":1,"id":4,"cmd":"status"}
{"v":1,"id":5,"cmd":"metrics"}
{"v":1,"id":6,"cmd":"reload_displays"}
{"v":1,"id":7,"cmd":"stop"}
```

`msl`, `params`, and `packed_params` are optional apply fields. `params` is always a JSON object: named shader controls for `set_params`, or Web properties for web apply. `packed_params` is always a byte array and carries shader uniform bytes. The native handler accepts a byte-array `params` only as a legacy fallback when `packed_params` is absent, and never rejects an object `params`. The Blood client compiles WGSL to MSL and packs uniforms because the native daemon has no WGSL compiler.

Response envelope:

```json
{"v":1,"id":1,"ok":true,"data":{}}
{"v":1,"id":2,"ok":false,"error":{"code":"BP_ERR_UNSUPPORTED","msg":"unsupported protocol version"}}
```

Commands are idempotent where possible. `apply` swaps the active renderer in place without destroying the desktop window or causing a black flash.

## macOS Transport and Lifecycle

- Single-instance lock: `flock(LOCK_EX | LOCK_NB)` on `~/Library/Application Support/Bloodpaper/daemon.lock`. The daemon holds the FD for its lifetime; the OS releases it on crash.
- Lock metadata: `{"v":1,"pid":...,"start_us":...,"exe":"..."}`.
- Socket: `$TMPDIR/bloodpaper-$UID/ctl.sock`, directory `0700`, socket `0600`.
- Accepted peers must pass `LOCAL_PEERCRED` with `cr_uid == geteuid()`.
- Reads use `dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, ..., dispatch_get_main_queue())`; no polling loop.
- `stop` sends IPC only. The daemon releases Metal, AVPlayer, and WKWebView, unlinks the socket, and exits `0`.
- `stop --force` reads lock metadata and validates both the canonical executable path and `proc_pidinfo(PROC_PIDTBSDINFO)` start time before sending `SIGTERM`. A reused PID or foreign process is not signalled.

## Windows Boundary (`v0.1.3`)

Windows `v0.1.2` keeps ABI-compatible stubs so x64 LLVM IR generation remains green. Named Mutex, overlapped Named Pipe with current-user SID DACL, `PIPE_REJECT_REMOTE_CLIENTS`, DirectComposition, and `IMFMediaEngineEx` are not implemented in this release.
